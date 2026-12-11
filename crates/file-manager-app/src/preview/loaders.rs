//! Local and archived preview loading, text and folder summaries.

use super::{
    images::{MAX_ANIMATED_DIM, decode_svg, render_static_image},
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
        Ok(head) => head,
        Err(reason) => return PreviewPayload::Unsupported { reason },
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
        let drawn = std::fs::read(&path)
            .map_err(|e| format!("Cannot read file: {e}"))
            .and_then(|bytes| decode_svg(&bytes, path.parent(), RASTER_PREVIEW_MAX_DIM));
        return image_payload(drawn);
    }

    // 1b. PDF page rendering (multi-page capable in QuickLook).
    if ext == "pdf" {
        return decode_pdf_page_from_path(&path, 0)
            .unwrap_or_else(|reason| PreviewPayload::Unsupported { reason });
    }

    // 2–4. Markdown, then text and source code, then text in a file of any other type.
    if let Some(payload) = local_text_payload(&head, &ext, palette) {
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
/// plain text; `None` when `head` is not UTF-8 text.
fn local_text_payload(head: &[u8], ext: &str, palette: Palette) -> Option<PreviewPayload> {
    // 2. Markdown documents rendered via GPUI `TextView::markdown`.
    if matches!(ext, "md" | "markdown")
        && let Some((text, truncated)) = utf8_prefix(head, TEXT_PREVIEW_MAX_BYTES)
    {
        return Some(PreviewPayload::Markdown {
            source: text,
            truncated,
        });
    }

    // 3. Text & source code with lightweight, zero-latency syntax highlighting.
    if is_text_or_code_extension(ext)
        && let Some((text, truncated)) = utf8_prefix(head, TEXT_PREVIEW_MAX_BYTES)
    {
        let language = language_label(ext);
        return Some(code_payload(
            language,
            &text,
            ext,
            CODE_PREVIEW_MAX_LINES,
            truncated,
            palette,
        ));
    }

    // 4. Text in a file of any other type (e.g. LICENSE, Dockerfile). Before the themed icon,
    // which every file has.
    if let Some((text, truncated)) = utf8_prefix(head, PLAIN_TEXT_MAX_BYTES) {
        return Some(code_payload(
            "Plain Text",
            &text,
            "",
            PLAIN_TEXT_MAX_LINES,
            truncated,
            palette,
        ));
    }
    None
}

/// The first bytes of `path` for the text previews. Opening a FIFO waits for a writer, and a
/// device can be endless: only regular files are read.
fn read_file_head(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|err| format!("Cannot read file: {err}"))?;
    if !meta.is_file() {
        return Err("Pipes, sockets and devices have no preview.".to_string());
    }
    read_head(path, TEXT_PREVIEW_MAX_BYTES).map_err(|err| format!("Cannot read file: {err}"))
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
    inner_path: String,
    kind: FileKind,
    palette: Palette,
) -> PreviewPayload {
    if kind == FileKind::Folder {
        return load_archive_folder_summary(&archive_path, &inner_path);
    }

    let ext = inner_path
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
            Ok(bytes) => image_payload(decode_svg(&bytes, None, RASTER_PREVIEW_MAX_DIM)),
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

fn load_archive_folder_summary(archive_path: &Path, inner_path: &str) -> PreviewPayload {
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
fn read_archive_document(archive_path: &Path, inner_path: &str) -> Result<Vec<u8>, PreviewPayload> {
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
    inner_path: &str,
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
    let text = utf8_text(&bytes, truncated)?;
    if matches!(ext, "md" | "markdown") {
        return Some(PreviewPayload::Markdown {
            source: text,
            truncated,
        });
    }
    let language = if is_text_or_code_extension(ext) {
        language_label(ext)
    } else {
        "Plain Text"
    };
    Some(code_payload(
        language,
        &text,
        ext,
        CODE_PREVIEW_MAX_LINES,
        truncated,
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
    palette: Palette,
) -> PreviewPayload {
    let lines = highlight_code_lines(text, ext, max_lines, palette);
    PreviewPayload::Code {
        language,
        truncated: truncated || text.lines().nth(lines.len()).is_some(),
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
    let rd = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(e) => {
            return PreviewPayload::Unsupported {
                reason: format!("Cannot read folder: {e}"),
            };
        }
    };
    let mut files = 0usize;
    let mut folders = 0usize;
    let mut immediate_bytes = 0u64;
    let mut entries = rd.flatten();
    for entry in entries.by_ref().take(FOLDER_SUMMARY_MAX_ENTRIES) {
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                folders += 1;
            } else {
                files += 1;
                immediate_bytes = immediate_bytes.saturating_add(meta.len());
            }
        }
    }
    PreviewPayload::FolderSummary {
        total_items: files + folders,
        more: entries.next().is_some(),
        files,
        folders,
        immediate_bytes,
    }
}

/// The first `max_bytes + 1` bytes of `path` (one extra byte shows whether the file is longer).
fn read_head(path: &Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut head)?;
    Ok(head)
}

/// The first `max_bytes` of `head` as text and whether the file is longer, or `None` for binary
/// (NUL byte) or non-UTF-8 content.
fn utf8_prefix(head: &[u8], max_bytes: usize) -> Option<(String, bool)> {
    let truncated = head.len() > max_bytes;
    let text = utf8_text(&head[..head.len().min(max_bytes)], truncated)?;
    Some((text, truncated))
}

/// `bytes` as text, or `None` for binary (NUL byte) or non-UTF-8 content. When `truncated`, the
/// cut may split the last character; the text before it is kept.
fn utf8_text(bytes: &[u8], truncated: bool) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    match String::from_utf8(bytes.to_vec()) {
        Ok(text) => Some(text),
        Err(err) if truncated && err.utf8_error().error_len().is_none() => {
            let valid = err.utf8_error().valid_up_to();
            let mut bytes = err.into_bytes();
            bytes.truncate(valid);
            String::from_utf8(bytes).ok()
        }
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

    /// An SVG was shown as its XML text instead of the picture.
    #[test]
    fn an_svg_is_drawn_at_preview_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
            <rect width="20" height="20" fill="#ff0000"/></svg>"##;
        let (image, width, height, frames) = decode_svg(svg, None, RASTER_PREVIEW_MAX_DIM).unwrap();
        assert_eq!((width, height, frames), (40, 20, 1));
        let frame = image.as_bytes(0).unwrap();
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (1280, 640));
        let pixel = |x: usize, y: usize| &frame[(y * 1280 + x) * 4..][..4];
        assert_eq!(pixel(100, 100), [0, 0, 255, 255], "left half: red, as BGRA");
        assert_eq!(pixel(1000, 100), [0, 0, 0, 0], "right half: empty");
        assert!(decode_svg(b"<svg", None, RASTER_PREVIEW_MAX_DIM).is_err());
    }

    /// An SVGZ was unpacked with no limit, so a small file could take gigabytes.
    #[test]
    fn svgz_is_unpacked_within_the_limit() {
        use std::io::Write;
        let gzip = |data: &[u8]| {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            gz.write_all(data).unwrap();
            gz.finish().unwrap()
        };
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#;
        let (_, width, height, _) = decode_svg(&gzip(svg), None, 100).unwrap();
        assert_eq!((width, height), (10, 10));

        let mut huge = svg.to_vec();
        huge.resize(33 * 1024 * 1024, b' ');
        let packed = gzip(&huge);
        assert!(packed.len() < 1024 * 1024);
        assert_eq!(
            decode_svg(&packed, None, 100).unwrap_err(),
            "SVG larger than 32 MB."
        );
    }

    /// Text in a generic font family was dropped: fontdb asks for Arial, which few Linux
    /// systems have.
    #[test]
    fn svg_text_in_a_generic_family_is_drawn() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40">
            <text x="0" y="30" font-size="30" font-family="sans-serif">Hi</text></svg>"#;
        let (image, ..) = decode_svg(svg, None, 100).unwrap();
        let alpha = image
            .as_bytes(0)
            .unwrap()
            .chunks(4)
            .filter(|px| px[3] > 0)
            .count();
        assert!(alpha > 50, "only {alpha} pixels drawn");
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
    fn utf8_prefix_keeps_text_when_the_limit_splits_a_character() {
        // 'é' is two bytes; the 10-byte limit falls between them.
        let text = "aaaaaaaaaé and more".as_bytes();
        assert_eq!(utf8_prefix(text, 10), Some(("aaaaaaaaa".to_string(), true)));
        assert_eq!(
            utf8_prefix(text, 100),
            Some(("aaaaaaaaaé and more".to_string(), false))
        );
        assert_eq!(utf8_prefix(b"ab\0cd", 100), None);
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
        let payload = load_archive_text(&zip, "long.txt", "txt", palette);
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
        let err = read_head(&path, 100).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
