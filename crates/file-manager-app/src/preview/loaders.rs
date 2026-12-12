//! Local and archived preview loading, text and folder summaries.

use super::{
    images::{MAX_ANIMATED_DIM, render_static_image, svg_image},
    *,
};

const RASTER_PREVIEW_MAX_DIM: u32 = 1280;
const TEXT_PREVIEW_MAX_BYTES: usize = 192 * 1024;
const PLAIN_TEXT_MAX_BYTES: usize = 64 * 1024;
const CODE_PREVIEW_MAX_LINES: usize = 450;
const PLAIN_TEXT_MAX_LINES: usize = 300;
const SHELL_PREVIEW_MAX_DIM: i32 = 384;
const FOLDER_SUMMARY_MAX_ENTRIES: usize = 10_000;

/// Loads a preview payload for `path` on a background worker thread.
pub fn load_preview_blocking(
    path: PathBuf,
    kind: FileKind,
    shell_worker: ShellWorker,
    palette: Palette,
) -> PreviewPayload {
    if path.is_dir() || kind == FileKind::Folder {
        return load_folder_summary(&path);
    }
    let head = match read_file_head(&path) {
        Ok(Some(head)) => head,
        Ok(None) => {
            return PreviewPayload::Unsupported {
                reason: "Pipes, sockets and devices have no preview.".to_string(),
            };
        }
        Err(err) => {
            return PreviewPayload::ReadError {
                reason: format!("Cannot read file: {err}"),
            };
        }
    };

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // 1. Direct local raster image decoding for crisp full-resolution preview (and animated GIF/WebP).
    if is_raster_extension(&ext) {
        return local_image_payload(&path);
    }
    if is_svg_extension(&ext) {
        let drawn = file_manager_platform::render_svg_file(&path, RASTER_PREVIEW_MAX_DIM);
        return image_payload(svg_image(drawn));
    }

    // 1b. PDF page rendering (multi-page capable in QuickLook).
    if ext == "pdf" {
        return decode_pdf_page_from_path(&path, 0)
            .unwrap_or_else(|reason| PreviewPayload::Unsupported { reason });
    }

    // 2–4. Markdown, then text and source code, then text in a file of any other type.
    if let Some(payload) = local_text_payload(&head, &ext, kind, palette) {
        return payload;
    }

    // 5. Freedesktop cached thumbnail or themed icon.
    if let Some(payload) = load_shell_thumbnail(path.clone(), &ext, &shell_worker) {
        return payload;
    }

    PreviewPayload::Unsupported {
        reason: "Binary file — no inline preview available.".to_string(),
    }
}

/// The decoded raster image at `path` (all frames of an animated GIF/WebP), at most
/// `RASTER_PREVIEW_MAX_DIM` on a side.
fn local_image_payload(path: &Path) -> PreviewPayload {
    image_payload(decode_local_image(path, RASTER_PREVIEW_MAX_DIM))
}

/// The preview of a decoded image, or the reason it could not be decoded.
fn image_payload(decoded: Result<(Arc<RenderImage>, u32, u32, usize), String>) -> PreviewPayload {
    match decoded {
        Ok((image, orig_width, orig_height, frame_count)) => PreviewPayload::Image {
            image,
            orig_width,
            orig_height,
            frame_count,
        },
        Err(reason) => PreviewPayload::Unsupported { reason },
    }
}

/// The text preview of a file whose first bytes are `head`: Markdown, highlighted code, or
/// plain text; `None` when `head` is binary. A text or code file (by extension or kind) that
/// is not UTF-8 previews lossily, with the replacement characters the UI notes.
fn local_text_payload(
    head: &[u8],
    ext: &str,
    kind: FileKind,
    palette: Palette,
) -> Option<PreviewPayload> {
    let lossy_allowed =
        is_text_or_code_extension(ext) || matches!(kind, FileKind::Code | FileKind::Document);
    markdown_payload(head, ext, lossy_allowed)
        .or_else(|| source_code_payload(head, ext, lossy_allowed, palette))
        .or_else(|| plain_text_payload(head, lossy_allowed, palette))
}

/// Step 2: a Markdown document, rendered via GPUI `TextView::markdown`.
fn markdown_payload(head: &[u8], ext: &str, lossy_allowed: bool) -> Option<PreviewPayload> {
    if !matches!(ext, "md" | "markdown") {
        return None;
    }
    let (decoded, truncated) = preview_prefix(head, TEXT_PREVIEW_MAX_BYTES, lossy_allowed)?;
    Some(PreviewPayload::Markdown {
        source: decoded.text,
        truncated,
        not_utf8: decoded.lossy,
    })
}

/// Step 3: text and source code, with lightweight, zero-latency syntax highlighting.
fn source_code_payload(
    head: &[u8],
    ext: &str,
    lossy_allowed: bool,
    palette: Palette,
) -> Option<PreviewPayload> {
    if !is_text_or_code_extension(ext) {
        return None;
    }
    let (decoded, truncated) = preview_prefix(head, TEXT_PREVIEW_MAX_BYTES, lossy_allowed)?;
    Some(code_payload(
        language_label(ext),
        &decoded.text,
        ext,
        CODE_PREVIEW_MAX_LINES,
        truncated,
        decoded.lossy,
        palette,
    ))
}

/// Step 4: text in a file of any other type (e.g. LICENSE, Dockerfile). Before the themed icon,
/// which every file has.
fn plain_text_payload(
    head: &[u8],
    lossy_allowed: bool,
    palette: Palette,
) -> Option<PreviewPayload> {
    let (decoded, truncated) = preview_prefix(head, PLAIN_TEXT_MAX_BYTES, lossy_allowed)?;
    Some(code_payload(
        "Plain Text",
        &decoded.text,
        "",
        PLAIN_TEXT_MAX_LINES,
        truncated,
        decoded.lossy,
        palette,
    ))
}

/// The first bytes of `path` for the text previews. Opening a FIFO waits for a writer, and a
/// device can be endless: only regular files are read.
fn read_file_head(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    if !std::fs::metadata(path)?.is_file() {
        return Ok(None);
    }
    read_head(path, TEXT_PREVIEW_MAX_BYTES).map(Some)
}

fn load_shell_thumbnail(
    path: PathBuf,
    ext: &str,
    shell_worker: &ShellWorker,
) -> Option<PreviewPayload> {
    let (tx, rx) = mpsc::channel();
    shell_worker.request_thumbnail(path, SHELL_PREVIEW_MAX_DIM, true, move |raw| {
        let _ = tx.send(raw);
    });
    if let Ok(Some(raw)) = rx.recv()
        && let Some(image) = raw_bgra_to_render_image(raw)
    {
        let subtitle = if ext.is_empty() {
            "Preview".to_string()
        } else {
            format!("{} Preview", ext.to_ascii_uppercase())
        };
        return Some(PreviewPayload::ShellThumbnail { image, subtitle });
    }

    None
}

/// Loads an inline preview directly from an entry inside a `.zip`/`.7z`/`.tar`/`.tar.gz` archive
/// without extracting anything to disk.
pub fn load_archive_entry_preview_blocking(
    archive_path: PathBuf,
    inner_path: file_manager_core::ArchivePath,
    kind: FileKind,
    palette: Palette,
) -> PreviewPayload {
    if kind == FileKind::Folder {
        return load_archive_folder_summary(&archive_path, inner_path.as_path());
    }

    let ext = inner_path
        .as_path()
        .to_string_lossy()
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    if is_raster_extension(&ext) {
        return match read_archive_document(&archive_path, &inner_path) {
            Ok(bytes) => decode_archive_image(&bytes, &ext),
            Err(payload) => payload,
        };
    }
    if is_svg_extension(&ext) {
        return match read_archive_document(&archive_path, &inner_path) {
            Ok(bytes) => {
                let drawn = file_manager_platform::render_svg(&bytes, None, RASTER_PREVIEW_MAX_DIM);
                image_payload(svg_image(drawn))
            }
            Err(payload) => payload,
        };
    }
    if ext == "pdf" {
        return match read_archive_document(&archive_path, &inner_path) {
            Ok(bytes) => decode_pdf_page_from_bytes(&bytes, 0)
                .unwrap_or_else(|reason| PreviewPayload::Unsupported { reason }),
            Err(payload) => payload,
        };
    }
    if let Some(payload) = load_archive_text(&archive_path, &inner_path, &ext, palette) {
        return payload;
    }

    PreviewPayload::Unsupported {
        reason: "Binary archive entry — extract to open natively.".to_string(),
    }
}

fn load_archive_folder_summary(archive_path: &Path, inner_path: &Path) -> PreviewPayload {
    match file_manager_vfs::archive::list_archive_dir(archive_path, inner_path) {
        Ok(entries) => {
            let folders = entries.iter().filter(|e| e.is_dir()).count();
            let files = entries.len().saturating_sub(folders);
            let immediate_bytes = entries.iter().filter_map(|e| e.size).sum();
            PreviewPayload::FolderSummary {
                total_items: entries.len(),
                more: false,
                files,
                folders,
                immediate_bytes,
            }
        }
        Err(err) => PreviewPayload::Unsupported { reason: err },
    }
}

/// Reads a whole image or PDF entry: a read error (including a password request) or an entry
/// over `ARCHIVE_DOCUMENT_MAX_BYTES` is the preview's reason.
fn read_archive_document(
    archive_path: &Path,
    inner_path: &file_manager_core::ArchivePath,
) -> Result<Vec<u8>, PreviewPayload> {
    match file_manager_vfs::archive::read_archive_entry_bytes(
        archive_path,
        inner_path,
        ARCHIVE_DOCUMENT_MAX_BYTES,
    ) {
        Ok((bytes, false)) => Ok(bytes),
        Ok((_, true)) => Err(PreviewPayload::Unsupported {
            reason: format!(
                "Larger than {} MB — extract to preview.",
                ARCHIVE_DOCUMENT_MAX_BYTES / (1024 * 1024)
            ),
        }),
        Err(reason) => Err(PreviewPayload::Unsupported { reason }),
    }
}

fn decode_archive_image(bytes: &[u8], ext: &str) -> PreviewPayload {
    let animated = match ext {
        "gif" => decode_animated_gif_bytes(bytes, MAX_ANIMATED_DIM),
        "webp" => decode_animated_webp_bytes(bytes, MAX_ANIMATED_DIM),
        _ => None,
    };
    let decoded = match animated {
        Some(result) => Ok(result),
        None => image::load_from_memory(bytes)
            .map(|image| render_static_image(image, RASTER_PREVIEW_MAX_DIM)),
    };
    let (image, orig_width, orig_height, frame_count) = match decoded {
        Ok(result) => result,
        Err(e) => {
            return PreviewPayload::Unsupported {
                reason: format!("Cannot decode image: {e}"),
            };
        }
    };
    PreviewPayload::Image {
        image,
        orig_width,
        orig_height,
        frame_count,
    }
}

fn load_archive_text(
    archive_path: &Path,
    inner_path: &file_manager_core::ArchivePath,
    ext: &str,
    palette: Palette,
) -> Option<PreviewPayload> {
    let (bytes, truncated) = match file_manager_vfs::archive::read_archive_entry_bytes(
        archive_path,
        inner_path,
        TEXT_PREVIEW_MAX_BYTES,
    ) {
        Ok(result) => result,
        Err(reason) => return Some(PreviewPayload::Unsupported { reason }),
    };
    let lossy_allowed = is_text_or_code_extension(ext) || matches!(ext, "md" | "markdown");
    let decoded = preview_text(&bytes, truncated, lossy_allowed)?;
    if matches!(ext, "md" | "markdown") {
        return Some(PreviewPayload::Markdown {
            source: decoded.text,
            truncated,
            not_utf8: decoded.lossy,
        });
    }
    let language = if is_text_or_code_extension(ext) {
        language_label(ext)
    } else {
        "Plain Text"
    };
    Some(code_payload(
        language,
        &decoded.text,
        ext,
        CODE_PREVIEW_MAX_LINES,
        truncated,
        decoded.lossy,
        palette,
    ))
}

/// The first `max_lines` of `text`, highlighted for `ext`; truncated when `text` was cut
/// (`truncated`) or has more lines.
fn code_payload(
    language: &'static str,
    text: &str,
    ext: &str,
    max_lines: usize,
    truncated: bool,
    not_utf8: bool,
    palette: Palette,
) -> PreviewPayload {
    let lines = highlight_code_lines(text, ext, max_lines, palette);
    PreviewPayload::Code {
        language,
        truncated: truncated || text.lines().nth(lines.len()).is_some(),
        not_utf8,
        lines,
    }
}

fn is_svg_extension(ext: &str) -> bool {
    matches!(ext, "svg" | "svgz")
}

fn is_raster_extension(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico")
}

fn load_folder_summary(path: &Path) -> PreviewPayload {
    read_folder_summary(path).unwrap_or_else(|e| PreviewPayload::ReadError {
        reason: format!("Cannot read folder \"{}\": {e}", path.display()),
    })
}

fn read_folder_summary(path: &Path) -> std::io::Result<PreviewPayload> {
    let mut entries = std::fs::read_dir(path)?;
    let mut files = 0usize;
    let mut folders = 0usize;
    let mut immediate_bytes = 0u64;
    for entry in entries.by_ref().take(FOLDER_SUMMARY_MAX_ENTRIES) {
        let meta = entry?.metadata()?;
        if meta.is_dir() {
            folders += 1;
        } else {
            files += 1;
            immediate_bytes = immediate_bytes.saturating_add(meta.len());
        }
    }
    Ok(PreviewPayload::FolderSummary {
        total_items: files + folders,
        more: entries.next().transpose()?.is_some(),
        files,
        folders,
        immediate_bytes,
    })
}

/// The first `max_bytes + 1` bytes of `path` (one extra byte shows whether the file is longer).
fn read_head(path: &Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut head)?;
    Ok(head)
}

/// `bytes` read as UTF-8 text for a preview: the text and whether invalid bytes were replaced
/// with U+FFFD (`lossy`).
struct PreviewDecodedText {
    text: String,
    lossy: bool,
}

/// The first `max_bytes` of `head` as preview text and whether the file is longer, or `None`
/// for binary (NUL byte) or — when `allow_lossy` is false — non-UTF-8 content.
fn preview_prefix(
    head: &[u8],
    max_bytes: usize,
    allow_lossy: bool,
) -> Option<(PreviewDecodedText, bool)> {
    let truncated = head.len() > max_bytes;
    let slice = &head[..head.len().min(max_bytes)];
    let decoded = preview_text(slice, truncated, allow_lossy)?;
    Some((decoded, truncated))
}

/// `bytes` as preview text, or `None` for binary (NUL byte) content. Non-UTF-8 bytes become
/// U+FFFD when `allow_lossy`; otherwise they are `None` too. When `truncated`, the cut may
/// split the last character; the complete text before it is kept and is not lossy.
fn preview_text(bytes: &[u8], truncated: bool, allow_lossy: bool) -> Option<PreviewDecodedText> {
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(PreviewDecodedText {
            text: text.to_string(),
            lossy: false,
        }),
        Err(err) if truncated && err.error_len().is_none() => {
            let valid_up_to = err.valid_up_to();
            let text = String::from_utf8_lossy(&bytes[..valid_up_to]).into_owned();
            Some(PreviewDecodedText { text, lossy: false })
        }
        Err(_) if allow_lossy => Some(PreviewDecodedText {
            text: String::from_utf8_lossy(bytes).into_owned(),
            lossy: true,
        }),
        Err(_) => None,
    }
}

fn is_text_or_code_extension(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "toml"
            | "json"
            | "jsonc"
            | "yaml"
            | "yml"
            | "js"
            | "mjs"
            | "cjs"
            | "ts"
            | "mts"
            | "tsx"
            | "jsx"
            | "py"
            | "c"
            | "h"
            | "cpp"
            | "cc"
            | "cxx"
            | "hpp"
            | "cs"
            | "go"
            | "java"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "sql"
            | "sh"
            | "bash"
            | "zsh"
            | "ps1"
            | "bat"
            | "cmd"
            | "xml"
            | "ini"
            | "cfg"
            | "conf"
            | "env"
            | "lua"
            | "zig"
            | "rb"
            | "php"
            | "swift"
            | "kt"
            | "txt"
            | "log"
            | "csv"
            | "iss"
            | "gitignore"
            | "gitattributes"
    )
}

fn language_label(ext: &str) -> &'static str {
    match ext {
        "rs" => "Rust",
        "toml" => "TOML",
        "json" | "jsonc" => "JSON",
        "yaml" | "yml" => "YAML",
        "js" | "mjs" | "cjs" => "JavaScript",
        "ts" | "mts" => "TypeScript",
        "tsx" => "React TSX",
        "jsx" => "React JSX",
        "py" => "Python",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" => "C++",
        "cs" => "C#",
        "go" => "Go",
        "java" => "Java",
        "html" | "htm" => "HTML",
        "css" | "scss" => "CSS",
        "sql" => "SQL",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" => "PowerShell",
        "bat" | "cmd" => "Batch",
        "xml" => "XML",
        "lua" => "Lua",
        "zig" => "Zig",
        "iss" => "Inno Setup",
        "csv" => "CSV",
        "log" => "Log",
        _ => "Plain Text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::ArchivePath;

    #[test]
    fn a_folder_with_inaccessible_children_is_not_reported_as_empty() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("fm-no-search-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let child = dir.join("one.txt");
        std::fs::write(&child, "one").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o400)).unwrap();
        let error = child.metadata().unwrap_err();
        let preview = load_folder_summary(&dir);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        let PreviewPayload::ReadError { reason } = preview else {
            panic!("expected a folder read error, not a count");
        };
        assert!(reason.contains(&error.to_string()), "{reason}");
    }

    /// A folder over the counting limit was summarised with exact-looking counts.
    #[test]
    fn a_folder_over_the_limit_is_summarised_as_partial() {
        let dir = std::env::temp_dir().join(format!("fm_big_folder_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..FOLDER_SUMMARY_MAX_ENTRIES {
            std::fs::File::create(dir.join(i.to_string())).unwrap();
        }
        let summary = |dir| match load_folder_summary(dir) {
            PreviewPayload::FolderSummary {
                total_items, more, ..
            } => (total_items, more),
            _ => panic!("no folder summary"),
        };
        assert_eq!(summary(&dir), (FOLDER_SUMMARY_MAX_ENTRIES, false));

        std::fs::File::create(dir.join("one-more")).unwrap();
        assert_eq!(summary(&dir), (FOLDER_SUMMARY_MAX_ENTRIES, true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn preview_prefix_keeps_text_when_the_limit_splits_a_character() {
        // 'é' is two bytes; the 10-byte limit falls between them.
        let text = "aaaaaaaaaé and more".as_bytes();
        let (decoded, truncated) = preview_prefix(text, 10, false).unwrap();
        assert_eq!(decoded.text, "aaaaaaaaa");
        assert!(!decoded.lossy);
        assert!(truncated);

        let (decoded, truncated) = preview_prefix(text, 100, false).unwrap();
        assert_eq!(decoded.text, "aaaaaaaaaé and more");
        assert!(!decoded.lossy);
        assert!(!truncated);

        assert!(preview_prefix(b"ab\0cd", 100, true).is_none());
    }

    #[test]
    fn valid_utf8_is_unchanged_and_not_lossy() {
        let decoded = preview_text("café au lait".as_bytes(), false, true).unwrap();
        assert_eq!(decoded.text, "café au lait");
        assert!(!decoded.lossy);
    }

    #[test]
    fn latin1_bytes_become_lossy_text_only_when_allowed() {
        let decoded = preview_text(b"caf\xe9", false, true).unwrap();
        assert_eq!(decoded.text, "caf\u{fffd}");
        assert!(decoded.lossy);
        assert!(preview_text(b"caf\xe9", false, false).is_none());
    }

    #[test]
    fn a_binary_sample_is_not_text_even_when_lossy_is_allowed() {
        assert!(preview_text(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR", false, true).is_none());
        assert!(preview_text(b"ab\0cd", false, true).is_none());
    }

    #[test]
    fn a_latin1_txt_previews_as_lossy_code_with_the_note_flag() {
        let palette = crate::theme::resolve_palette(
            file_manager_core::ThemePreset::FilesDark,
            file_manager_core::AccentPreset::default(),
            true,
        );
        let payload = local_text_payload(b"caf\xe9\nth\xe9", "txt", FileKind::Document, palette)
            .expect("a text preview");
        let PreviewPayload::Code {
            lines, not_utf8, ..
        } = payload
        else {
            panic!("a code preview, not the generic icon");
        };
        assert!(not_utf8, "the not-UTF-8 note flag is set");
        assert_eq!(lines[0].text, "caf\u{fffd}");
        assert_eq!(lines[1].text, "th\u{fffd}");

        let payload = local_text_payload(b"caf\xc3\xa9", "txt", FileKind::Document, palette)
            .expect("a text preview");
        let PreviewPayload::Code {
            lines, not_utf8, ..
        } = payload
        else {
            panic!("a code preview, not the generic icon");
        };
        assert!(!not_utf8, "valid UTF-8 needs no note");
        assert_eq!(lines[0].text, "café");
    }

    #[test]
    fn archive_text_cut_inside_a_character_is_text() {
        let dir = std::env::temp_dir().join(format!("fm-archive-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 'é' is two bytes; the preview limit falls between them.
        let mut text = "a".repeat(TEXT_PREVIEW_MAX_BYTES - 1);
        text.push_str("é and more");
        let file = dir.join("long.txt");
        std::fs::write(&file, &text).unwrap();
        let zip = dir.join("t.zip");
        file_manager_vfs::archive::compress_to_zip(&[file], &zip).unwrap();
        let palette = crate::theme::resolve_palette(
            file_manager_core::ThemePreset::FilesDark,
            file_manager_core::AccentPreset::default(),
            true,
        );
        let payload = load_archive_text(
            &zip,
            &ArchivePath::file("long.txt", b"long.txt"),
            "txt",
            palette,
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            matches!(
                payload,
                Some(PreviewPayload::Code {
                    truncated: true,
                    ..
                })
            ),
            "a text preview, not binary"
        );
    }

    #[test]
    fn an_unreadable_file_reports_why_instead_of_binary() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("fm-unreadable-{}.txt", std::process::id()));
        std::fs::write(&path, "secret").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let err = read_file_head(&path).unwrap_err();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let bytes = read_file_head(&path).unwrap().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(bytes, b"secret");
    }
}
