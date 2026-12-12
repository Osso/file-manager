//! Freedesktop icon themes (`index.theme` + `Inherits`, GTK and KDE settings) and file
//! thumbnails (direct image decode, the thumbnail cache, or the themed icon).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::shell_worker::{RawBgraImage, SystemIconRequest};

use super::icon_theme::ThemeIndex;
use super::{file_uri, key_file_entries};

/// Each lookup keeps its own snapshot. Refresh can replace it without waiting
/// for gsettings or letting a pending lookup repopulate the new caches.
struct IconTheme {
    configured: String,
    detected: OnceLock<String>,
    index: ThemeIndex,
    paths: Mutex<HashMap<(String, i32), Option<PathBuf>>>,
}

impl IconTheme {
    fn new(configured: &str) -> Self {
        Self {
            configured: configured.to_owned(),
            detected: OnceLock::new(),
            index: ThemeIndex::default(),
            paths: Mutex::default(),
        }
    }

    fn name(&self, detect: impl FnOnce() -> String) -> &str {
        if self.configured.eq_ignore_ascii_case("auto") {
            self.detected.get_or_init(detect)
        } else {
            &self.configured
        }
    }

    fn resolve(&self, icon_name: &str, size_px: i32) -> Option<PathBuf> {
        let key = (icon_name.to_owned(), size_px);
        let paths = || self.paths.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = paths().get(&key).cloned() {
            return hit;
        }
        let name = self.name(detect_system_icon_theme);
        let roots = linux_icon_search_roots();
        let found = self
            .index
            .find_themed_icon(name, icon_name, size_px, &roots)
            .or_else(|| {
                let pixmap = PathBuf::from("/usr/share/pixmaps").join(format!("{icon_name}.png"));
                pixmap.is_file().then_some(pixmap)
            });
        let mut cache = paths();
        if cache.len() > 1024 {
            cache.clear();
        }
        cache.insert(key, found.clone());
        found
    }
}

static ACTIVE_ICON_THEME: LazyLock<Mutex<Arc<IconTheme>>> =
    LazyLock::new(|| Mutex::new(Arc::new(IconTheme::new("auto"))));

fn active_theme() -> MutexGuard<'static, Arc<IconTheme>> {
    ACTIVE_ICON_THEME
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Selects the system theme (auto) or an explicit Freedesktop theme.
pub fn set_linux_icon_theme(theme_name: &str) {
    let name = match theme_name.trim() {
        "" => "auto",
        name => name,
    };
    let mut theme = active_theme();
    if theme.configured != name {
        *theme = Arc::new(IconTheme::new(name));
    }
}

/// Re-read the desktop choice, theme indexes and icon paths on the next lookup.
pub fn redetect_system_icon_theme() {
    let mut theme = active_theme();
    *theme = Arc::new(IconTheme::new(&theme.configured));
}

/// Parses `Inherits=...` from an `index.theme` file body.
pub fn parse_index_theme_inherits(raw: &str) -> Vec<String> {
    key_file_entries(raw)
        .find(|&(section, key, _)| section == "[Icon Theme]" && key == "Inherits")
        .map(|(_, _, value)| {
            value
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Parses `gtk-icon-theme-name=...` from GTK3/GTK4 `settings.ini`.
pub fn parse_gtk_settings_icon_theme(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("gtk-icon-theme-name")
            && let Some((_, val)) = rest.split_once('=')
        {
            let name = val.trim().trim_matches('"').trim_matches('\'');
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// Parses `Theme=...` under `[Icons]` in KDE `kdeglobals`.
pub fn parse_kde_icon_theme(raw: &str) -> Option<String> {
    key_file_entries(raw)
        .filter(|&(section, key, _)| section == "[Icons]" && key == "Theme")
        .map(|(_, _, value)| value.trim())
        .find(|name| !name.is_empty())
        .map(str::to_string)
}

/// Maps a file extension or folder request to ordered Freedesktop icon names.
pub fn freedesktop_icon_candidates(target: &SystemIconRequest) -> Vec<&'static str> {
    match target {
        SystemIconRequest::GenericFolder => vec!["folder", "inode-directory"],
        SystemIconRequest::Path(path) if path.is_dir() => vec!["folder", "inode-directory"],
        SystemIconRequest::Path(path) => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            icon_names_for_extension(&ext)
        }
        SystemIconRequest::Extension(ext) => {
            icon_names_for_extension(&ext.trim().trim_start_matches('.').to_ascii_lowercase())
        }
    }
}

fn icon_names_for_extension(ext: &str) -> Vec<&'static str> {
    match ext {
        "rs" => vec![
            "text-rust",
            "text-x-rust",
            "text-x-script",
            "text-x-generic",
        ],
        "py" => vec!["text-x-python", "text-x-script", "text-x-generic"],
        "js" | "mjs" | "cjs" => vec![
            "text-x-javascript",
            "application-javascript",
            "text-x-script",
        ],
        "ts" | "tsx" => vec!["text-x-typescript", "text-x-javascript", "text-x-script"],
        "c" | "h" => vec!["text-x-csrc", "text-x-c", "text-x-script"],
        "cpp" | "cc" | "cxx" | "hpp" => vec!["text-x-c++src", "text-x-c++", "text-x-script"],
        "sh" | "bash" | "zsh" | "fish" => vec!["application-x-shellscript", "text-x-script"],
        "json" => vec!["application-json", "text-x-script", "text-x-generic"],
        "toml" | "yaml" | "yml" | "ini" | "conf" => vec!["text-x-generic", "preferences-system"],
        "html" | "htm" => vec!["text-html", "text-x-generic"],
        "css" | "scss" => vec!["text-css", "text-x-generic"],
        "md" | "markdown" => vec!["text-x-markdown", "text-markdown", "text-x-generic"],
        "txt" | "log" => vec!["text-x-generic", "text-plain"],
        "pdf" => vec!["application-pdf", "x-office-document"],
        "doc" | "docx" | "odt" | "rtf" => vec!["x-office-document", "application-msword"],
        "xls" | "xlsx" | "ods" | "csv" => vec!["x-office-spreadsheet", "text-csv"],
        "ppt" | "pptx" | "odp" => vec!["x-office-presentation", "x-office-document"],
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" => {
            vec!["image-x-generic", "image-png"]
        }
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "wmv" => vec!["video-x-generic"],
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => vec!["audio-x-generic"],
        "zip" | "7z" | "tar" | "gz" | "tgz" | "xz" | "zst" | "rar" | "bz2" => {
            vec![
                "package-x-generic",
                "application-x-archive",
                "application-zip",
            ]
        }
        "deb" | "rpm" | "pkg" | "appimage" => {
            vec![
                "application-x-deb",
                "package-x-generic",
                "application-x-executable",
            ]
        }
        "iso" | "img" => vec!["application-x-cd-image", "media-optical"],
        "exe" | "msi" | "bin" | "elf" | "so" | "dll" => {
            vec!["application-x-executable", "application-octet-stream"]
        }
        _ => vec!["text-x-generic", "application-octet-stream", "unknown"],
    }
}

/// The image in `path`, its format read from the content (a WebP saved as `.png` still
/// decodes), turned upright by its EXIF orientation as image viewers show it. As
/// `ImageReader::decode`, an image larger than the default memory limit (512 MiB) is refused.
pub fn decode_oriented_image(path: &Path) -> image::ImageResult<image::DynamicImage> {
    use image::ImageDecoder as _;
    let mut decoder = image::ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    image::Limits::default().reserve(decoder.total_bytes())?;
    let orientation = decoder.orientation()?;
    let mut img = image::DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Decodes a local PNG/image file into a `RawBgraImage`, resizing down to `max_px` preserving aspect.
pub fn decode_image_file_to_bgra(path: &Path, max_px: u32) -> Option<RawBgraImage> {
    let img = decode_oriented_image(path).ok()?;
    let resized = if img.width() > max_px || img.height() > max_px {
        img.thumbnail(max_px.max(16), max_px.max(16))
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    let mut bgra = rgba.into_raw();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Some(RawBgraImage {
        width,
        height,
        bgra,
    })
}

fn detect_system_icon_theme() -> String {
    if let Some(cfg) = dirs::config_dir() {
        for rel in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
            if let Ok(raw) = std::fs::read_to_string(cfg.join(rel))
                && let Some(name) = parse_gtk_settings_icon_theme(&raw)
            {
                return name;
            }
        }
        if let Ok(raw) = std::fs::read_to_string(cfg.join("kdeglobals"))
            && let Some(name) = parse_kde_icon_theme(&raw)
        {
            return name;
        }
    }
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
        && out.status.success()
    {
        let raw = String::from_utf8_lossy(&out.stdout);
        let cleaned = raw.trim().trim_matches('\'').trim_matches('"');
        if !cleaned.is_empty() {
            return cleaned.to_string();
        }
    }
    "Adwaita".to_string()
}

fn linux_icon_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".icons"));
    }
    if let Some(data_dir) = dirs::data_dir() {
        roots.push(data_dir.join("icons"));
    }
    if let Ok(xdg_dirs) = std::env::var("XDG_DATA_DIRS") {
        for entry in xdg_dirs.split(':').filter(|s| !s.is_empty()) {
            roots.push(PathBuf::from(entry).join("icons"));
        }
    } else {
        roots.push(PathBuf::from("/usr/local/share/icons"));
        roots.push(PathBuf::from("/usr/share/icons"));
    }
    roots
}

/// Whether `path` names an SVG file.
fn has_svg_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

/// The icon file at `path` as BGRA: an SVG is drawn at `max_px`, another image decoded to it.
fn decode_icon_file(path: &Path, max_px: u32) -> Option<RawBgraImage> {
    if has_svg_extension(path) {
        svg_thumbnail(path, max_px)
    } else {
        decode_image_file_to_bgra(path, max_px)
    }
}

/// Resolves a Linux Freedesktop icon theme file into `RawBgraImage` (an SVG is drawn at the
/// requested size).
pub fn extract_linux_system_icon(target: &SystemIconRequest, size_px: i32) -> Option<RawBgraImage> {
    let max_px = size_px.clamp(16, 128) as u32;
    let theme = active_theme().clone();
    for candidate in freedesktop_icon_candidates(target) {
        if let Some(icon_path) = theme.resolve(candidate, size_px)
            && let Some(img) = decode_icon_file(&icon_path, max_px)
        {
            return Some(img);
        }
    }
    None
}

/// Computes the Freedesktop Thumbnail Managing Standard cache path (`~/.cache/thumbnails/{large,normal}/<md5>.png`).
fn freedesktop_cached_thumbnail(path: &Path, size_px: i32) -> Option<PathBuf> {
    use md5::{Digest, Md5};

    let cache_dir = dirs::cache_dir()?.join("thumbnails");
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let encoded = file_uri(&canonical);
    let digest = format!("{:x}", Md5::digest(encoded.as_bytes()));
    let buckets: &[&str] = if size_px > 128 {
        &["large", "normal"]
    } else {
        &["normal", "large"]
    };
    // A thumbnail made before the file last changed is stale (Thumb::MTime, as the spec asks).
    let mtime = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs()
        .to_string();
    buckets
        .iter()
        .map(|bucket| cache_dir.join(bucket).join(format!("{digest}.png")))
        .find(|candidate| {
            std::fs::read(candidate)
                .is_ok_and(|png| png_text(&png, "Thumb::MTime") == Some(mtime.as_str()))
        })
}

/// The value of the PNG `tEXt` chunk named `key`.
fn png_text<'a>(png: &'a [u8], key: &str) -> Option<&'a str> {
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().ok()?) as usize;
        let kind = &rest[4..8];
        let data = rest.get(8..8 + len)?;
        if kind == b"tEXt"
            && let Some((name, value)) = data.split_at_checked(key.len())
            && name == key.as_bytes()
        {
            return std::str::from_utf8(value.strip_prefix(b"\0")?).ok();
        }
        rest = rest.get(8 + len + 4..)?;
    }
    None
}

/// The SVG at `path` drawn `max_px` on its longer side; a file it cannot draw is reported.
fn svg_thumbnail(path: &Path, max_px: u32) -> Option<RawBgraImage> {
    // Opening a FIFO named like an image would wait for a writer and stall every thumbnail.
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    match crate::svg::render_svg_file(path, max_px) {
        Ok((img, ..)) => Some(img),
        Err(e) => {
            eprintln!("file-manager: cannot draw {}: {e}", path.display());
            None
        }
    }
}

/// Resolves a Linux file thumbnail (direct image decode, Freedesktop cache, or themed icon fallback).
pub fn extract_linux_thumbnail(
    path: &Path,
    size_px: i32,
    allow_icon_fallback: bool,
) -> Option<RawBgraImage> {
    let max_px = size_px.clamp(32, 256) as u32;

    if let Some(cached) = freedesktop_cached_thumbnail(path, size_px)
        && let Some(img) = decode_image_file_to_bgra(&cached, max_px)
    {
        return Some(img);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    ) && std::fs::metadata(path)
        // Opening a FIFO named like an image would wait for a writer and stall every thumbnail.
        .is_ok_and(|m| m.is_file() && m.len() <= 24 * 1024 * 1024)
        && let Some(img) = decode_image_file_to_bgra(path, max_px)
    {
        return Some(img);
    }
    if matches!(ext.as_str(), "svg" | "svgz")
        && let Some(img) = svg_thumbnail(path, max_px)
    {
        return Some(img);
    }

    if allow_icon_fallback {
        return extract_linux_system_icon(&SystemIconRequest::Path(path.to_path_buf()), size_px);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grid showed the generic image icon for an SVG.
    #[test]
    fn an_svg_gets_a_drawn_thumbnail() {
        let dir = std::env::temp_dir().join(format!("fm-svg-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wide.svg");
        std::fs::write(
            &path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200"/>"#,
        )
        .unwrap();
        let thumb = extract_linux_thumbnail(&path, 128, false).map(|t| (t.width, t.height));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(thumb, Some((128, 64)));
    }

    #[test]
    fn a_refresh_during_detection_keeps_the_new_system_theme() {
        redetect_system_icon_theme();
        let pending = active_theme().clone();
        let old = pending.name(|| {
            redetect_system_icon_theme();
            "Before".to_owned()
        });
        assert_eq!(old, "Before");
        let refreshed = active_theme().clone();
        assert_eq!(refreshed.name(|| "After".to_owned()), "After");
        assert_eq!(refreshed.name(|| "Another".to_owned()), "After");
        redetect_system_icon_theme();
    }

    #[test]
    fn reads_a_png_text_chunk_by_name() {
        fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]);
            out
        }
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"IHDR", &[0; 13]));
        png.extend(chunk(b"tEXt", b"Thumb::URI\0file:///tmp/a.png"));
        png.extend(chunk(b"IDAT", &[1, 2, 3]));
        png.extend(chunk(b"tEXt", b"Thumb::MTime\x001733800000"));
        png.extend(chunk(b"IEND", &[]));
        assert_eq!(png_text(&png, "Thumb::MTime"), Some("1733800000"));
        assert_eq!(png_text(&png, "Thumb::URI"), Some("file:///tmp/a.png"));
        assert_eq!(png_text(&png, "Thumb::Size"), None);
        assert_eq!(png_text(&png[..40], "Thumb::MTime"), None);
    }

    #[test]
    fn parses_freedesktop_index_theme_and_gtk_kde_settings() {
        let index = "[Icon Theme]\nName=Papirus-Dark\nInherits=Papirus,breeze-dark,hicolor\n";
        assert_eq!(
            parse_index_theme_inherits(index),
            vec!["Papirus", "breeze-dark", "hicolor"]
        );

        let gtk = "[Settings]\ngtk-icon-theme-name=Tela-circle-dark\n";
        assert_eq!(
            parse_gtk_settings_icon_theme(gtk).as_deref(),
            Some("Tela-circle-dark")
        );

        let kde = "[General]\nName=KDE\n[Icons]\nTheme=breeze-dark\n";
        assert_eq!(parse_kde_icon_theme(kde).as_deref(), Some("breeze-dark"));
    }

    /// A 4x2 JPEG whose EXIF says "rotate 90 degrees clockwise" (orientation 6), saved with
    /// a `.png` name.
    fn write_rotated_jpeg_named_png(path: &Path) {
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(4, 2, image::Rgb([200, 10, 10]))
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        // APP1 "Exif": little-endian TIFF, one IFD entry 0x0112 (Orientation) SHORT = 6.
        let tiff: [u8; 26] = [
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0,
            0,
        ];
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let len = (app1.len() + 2) as u16;
        let mut bytes = jpeg[..2].to_vec();
        bytes.extend_from_slice(&[0xFF, 0xE1]);
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(&app1);
        bytes.extend_from_slice(&jpeg[2..]);
        std::fs::write(path, bytes).unwrap();
    }

    /// A phone photo turned by its EXIF tag is drawn upright, and a file whose name lies
    /// about its format still decodes.
    #[test]
    fn a_thumbnail_follows_exif_orientation_and_the_real_format() {
        let dir = std::env::temp_dir().join(format!("fm-exif-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("photo.png");
        write_rotated_jpeg_named_png(&path);
        let size = decode_image_file_to_bgra(&path, 64).map(|img| (img.width, img.height));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(size, Some((2, 4)));
    }

    /// An index.theme with Fixed 16/48, Scalable and Threshold dirs under `root/<theme>`.
    fn write_icon_theme_fixture(root: &Path, theme: &str, inherits: &str) {
        let theme_dir = root.join(theme);
        std::fs::create_dir_all(&theme_dir).unwrap();
        std::fs::write(
            theme_dir.join("index.theme"),
            format!(
                "[Icon Theme]\nName={theme}\nInherits={inherits}\n\
                 Directories=16x16/places,48x48/places,scalable/places,32x32/places\n\
                 [16x16/places]\nSize=16\nType=Fixed\n\
                 [48x48/places]\nSize=48\nType=Fixed\n\
                 [scalable/places]\nSize=128\nMinSize=64\nMaxSize=512\nType=Scalable\n\
                 [32x32/places]\nSize=32\nThreshold=4\nType=Threshold\n"
            ),
        )
        .unwrap();
        for (subdir, name) in [
            ("16x16/places", "folder.png"),
            ("48x48/places", "folder.png"),
            ("scalable/places", "folder.svg"),
            ("32x32/places", "folder.png"),
        ] {
            let dir = theme_dir.join(subdir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(name), b"icon").unwrap();
        }
    }

    /// A temp icon root holding `Child` (inheriting `Parent`, plus `hicolor`) and `Parent`.
    fn icon_theme_fixture_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("fm-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        write_icon_theme_fixture(&root, "Child", "Parent");
        write_icon_theme_fixture(&root, "Parent", "hicolor");
        write_icon_theme_fixture(&root, "hicolor", "");
        root
    }

    /// Fixed dirs at 16/48, a Scalable dir and a Threshold dir: exact and closest matches.
    #[test]
    fn finds_the_exact_and_closest_directory_per_the_spec() {
        let root = icon_theme_fixture_root("spec-lookup");
        let roots = vec![root.clone()];
        let index = ThemeIndex::default();
        let found = |icon, size| index.find_themed_icon("Child", icon, size, &roots);
        let show = |icon, size| {
            found(icon, size)
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };
        assert!(
            show("folder", 48).ends_with("Child/48x48/places/folder.png"),
            "{}",
            show("folder", 48)
        );
        assert!(
            show("folder", 16).ends_with("Child/16x16/places/folder.png"),
            "{}",
            show("folder", 16)
        );
        assert!(
            show("folder", 128).ends_with("Child/scalable/places/folder.svg"),
            "{}",
            show("folder", 128)
        );
        assert!(
            show("folder", 17).ends_with("Child/16x16/places/folder.png"),
            "{}",
            show("folder", 17)
        );
        assert!(
            show("folder", 30).ends_with("Child/32x32/places/folder.png"),
            "{}",
            show("folder", 30)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A matching name in the active theme takes priority over a parent's exact size.
    #[test]
    fn active_theme_beats_an_exact_size_in_the_parent() {
        let root = icon_theme_fixture_root("theme-priority");
        let child = root.join("Child/16x16/places/archive.png");
        let parent = root.join("Parent/48x48/places/archive.png");
        std::fs::write(&child, b"small").unwrap();
        std::fs::write(&parent, b"exact").unwrap();
        let index = ThemeIndex::default();
        let roots = std::slice::from_ref(&root);
        let found = index.find_themed_icon("Child", "archive", 48, roots);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, Some(child));
    }

    /// At equal distance a later PNG beats an earlier SVG; a closer SVG still wins.
    #[test]
    fn a_later_png_at_equal_distance_beats_an_earlier_svg() {
        let root = icon_theme_fixture_root("svg-png-tie");
        let svg = root.join("Child/16x16/places/tiebreak.svg");
        let png = root.join("Child/32x32/places/tiebreak.png");
        std::fs::write(&svg, b"svg").unwrap();
        std::fs::write(&png, b"png").unwrap();
        let index = ThemeIndex::default();
        let roots = std::slice::from_ref(&root);
        let found_tie = index.find_themed_icon("Child", "tiebreak", 22, roots);
        let found_closer = index.find_themed_icon("Child", "tiebreak", 17, roots);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found_tie, Some(png));
        assert_eq!(found_closer, Some(svg));
    }

    /// An icon only the parent theme has is found through Inherits, and through hicolor last.
    #[test]
    fn inherits_reaches_parent_and_then_hicolor() {
        let root = icon_theme_fixture_root("inherits-lookup");
        let roots = vec![root.clone()];
        let parent_only = roots[0].join("Parent/48x48/places/parentonly.png");
        std::fs::create_dir_all(parent_only.parent().unwrap()).unwrap();
        std::fs::write(&parent_only, b"icon").unwrap();
        let hicolor_only = roots[0].join("hicolor/48x48/places/hiconly.png");
        std::fs::create_dir_all(hicolor_only.parent().unwrap()).unwrap();
        std::fs::write(&hicolor_only, b"icon").unwrap();
        let index = ThemeIndex::default();
        let found_parent = index.find_themed_icon("Child", "parentonly", 48, &roots);
        let found_hicolor = index.find_themed_icon("Child", "hiconly", 48, &roots);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found_parent, Some(parent_only));
        assert_eq!(found_hicolor, Some(hicolor_only));
    }

    /// An SVG icon file is drawn at the requested size, like a PNG icon is decoded to it.
    #[test]
    fn an_svg_icon_file_is_drawn_at_the_requested_size() {
        let dir = std::env::temp_dir().join(format!("fm-svg-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("folder.svg");
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="24"><rect width="48" height="24" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let drawn = decode_icon_file(&path, 96).map(|img| (img.width, img.height));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(drawn, Some((96, 48)));
    }
}
