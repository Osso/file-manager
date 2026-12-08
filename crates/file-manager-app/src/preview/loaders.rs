//! Local and archived preview loading, text and folder summaries.

use super::{
    images::{MAX_ANIMATED_DIM, render_static_image},
    *,
};

const RASTER_PREVIEW_MAX_DIM: u32 = 1280;
const ARCHIVE_DOCUMENT_MAX_BYTES: usize = 16 * 1024 * 1024;
const TEXT_PREVIEW_MAX_BYTES: usize = 192 * 1024;
const PLAIN_TEXT_MAX_BYTES: usize = 64 * 1024;
const CODE_PREVIEW_MAX_LINES: usize = 450;
const PLAIN_TEXT_MAX_LINES: usize = 300;
const SHELL_PREVIEW_MAX_DIM: u32 = 384;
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

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // 1. Direct local raster image decoding for crisp full-resolution preview (and animated GIF/WebP).
    if is_raster_extension(&ext)
        && let Some((image, orig_width, orig_height, frame_count)) =
            decode_local_image(&path, RASTER_PREVIEW_MAX_DIM)
    {
        return PreviewPayload::Image {
            image,
            orig_width,
            orig_height,
            frame_count,
        };
    }

    // 1b. Native Windows WinRT PDF rendering (multi-page capable in QuickLook).
    if ext == "pdf" {
        match decode_pdf_page_from_path(&path, 0, PDF_PREVIEW_MAX_DIM) {
            Ok(payload) => return payload,
            Err(reason) => return PreviewPayload::Unsupported { reason },
        }
    }

    // 2. Markdown documents rendered via GPUI `TextView::markdown`.
    if matches!(ext.as_str(), "md" | "markdown")
        && let Some((text, truncated)) = read_utf8_preview(&path, TEXT_PREVIEW_MAX_BYTES)
    {
        return PreviewPayload::Markdown {
            source: text,
            truncated,
        };
    }

    // 3. Text & source code with lightweight, zero-latency syntax highlighting.
    if is_text_or_code_extension(&ext)
        && let Some((text, truncated)) = read_utf8_preview(&path, TEXT_PREVIEW_MAX_BYTES)
    {
        let language = language_label(&ext);
        let lines = highlight_code_lines(&text, &ext, CODE_PREVIEW_MAX_LINES, palette);
        return PreviewPayload::Code {
            language,
            lines,
            truncated,
        };
    }

    // 4. Native Windows Shell high-resolution thumbnail (videos, PDFs, Office docs, EXEs, SVGs, etc.).
    if let Some(payload) = load_shell_thumbnail(path.clone(), &ext, &shell_worker) {
        return payload;
    }

    // 5. Fallback heuristic: attempt UTF-8 text preview for extensionless small text files (e.g. LICENSE, Dockerfile).
    if let Some((text, truncated)) = read_utf8_preview(&path, PLAIN_TEXT_MAX_BYTES) {
        let lines = highlight_code_lines(&text, "", PLAIN_TEXT_MAX_LINES, palette);
        return PreviewPayload::Code {
            language: "Plain Text",
            lines,
            truncated,
        };
    }

    PreviewPayload::Unsupported {
        reason: "Binary file — no inline preview available.".to_string(),
    }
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
            "Windows Shell Preview".to_string()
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

    if is_raster_extension(&ext)
        && let Some(payload) = load_archive_image(&archive_path, &inner_path, &ext)
    {
        return payload;
    }
    if ext == "pdf"
        && let Some(payload) = load_archive_pdf(&archive_path, &inner_path)
    {
        return payload;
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
                files,
                folders,
                immediate_bytes,
            }
        }
        Err(err) => PreviewPayload::Unsupported { reason: err },
    }
}

fn load_archive_image(archive_path: &Path, inner_path: &str, ext: &str) -> Option<PreviewPayload> {
    match file_manager_vfs::archive::read_archive_entry_bytes(
        archive_path,
        inner_path,
        ARCHIVE_DOCUMENT_MAX_BYTES,
    ) {
        Ok((bytes, false)) => decode_archive_image(&bytes, ext),
        Err(err) if file_manager_vfs::archive::is_archive_password_error(&err) => {
            Some(PreviewPayload::Unsupported { reason: err })
        }
        _ => None,
    }
}

fn decode_archive_image(bytes: &[u8], ext: &str) -> Option<PreviewPayload> {
    let animated = match ext {
        "gif" => decode_animated_gif_bytes(bytes, MAX_ANIMATED_DIM),
        "webp" => decode_animated_webp_bytes(bytes, MAX_ANIMATED_DIM),
        _ => None,
    };
    let (image, orig_width, orig_height, frame_count) = match animated {
        Some(result) => result,
        None => render_static_image(image::load_from_memory(bytes).ok()?, RASTER_PREVIEW_MAX_DIM),
    };
    Some(PreviewPayload::Image {
        image,
        orig_width,
        orig_height,
        frame_count,
    })
}

fn load_archive_pdf(archive_path: &Path, inner_path: &str) -> Option<PreviewPayload> {
    match file_manager_vfs::archive::read_archive_entry_bytes(
        archive_path,
        inner_path,
        ARCHIVE_DOCUMENT_MAX_BYTES,
    ) {
        Ok((bytes, false)) => Some(
            match decode_pdf_page_from_bytes(&bytes, 0, PDF_PREVIEW_MAX_DIM) {
                Ok(payload) => payload,
                Err(reason) => PreviewPayload::Unsupported { reason },
            },
        ),
        Err(err) if file_manager_vfs::archive::is_archive_password_error(&err) => {
            Some(PreviewPayload::Unsupported { reason: err })
        }
        _ => None,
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
        Err(err) if file_manager_vfs::archive::is_archive_password_error(&err) => {
            return Some(PreviewPayload::Unsupported { reason: err });
        }
        Err(_) => return None,
    };
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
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
    let lines = highlight_code_lines(&text, ext, CODE_PREVIEW_MAX_LINES, palette);
    Some(PreviewPayload::Code {
        language,
        lines,
        truncated,
    })
}

fn is_raster_extension(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico")
}

fn load_folder_summary(path: &Path) -> PreviewPayload {
    let Ok(rd) = std::fs::read_dir(path) else {
        return PreviewPayload::Unsupported {
            reason: "Unable to read folder contents.".to_string(),
        };
    };
    let mut files = 0usize;
    let mut folders = 0usize;
    let mut immediate_bytes = 0u64;
    for entry in rd.flatten().take(FOLDER_SUMMARY_MAX_ENTRIES) {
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
        files,
        folders,
        immediate_bytes,
    }
}

fn read_utf8_preview(path: &Path, max_bytes: usize) -> Option<(String, bool)> {
    let mut file = File::open(path).ok()?;
    let meta_len = file.metadata().ok().map(|m| m.len()).unwrap_or(0);
    let mut buf = vec![0u8; max_bytes.min(meta_len as usize).max(1)];
    let read = file.read(&mut buf).ok()?;
    buf.truncate(read);

    // Reject binary files containing NUL bytes in the sampled prefix.
    if buf.contains(&0) {
        return None;
    }

    let text = String::from_utf8(buf).ok()?;
    let truncated = (meta_len as usize) > read;
    Some((text, truncated))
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
        "tsx" | "jsx" => "React TSX",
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
