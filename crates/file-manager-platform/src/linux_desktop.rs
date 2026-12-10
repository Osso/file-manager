//! Linux Freedesktop desktop integration: icon theme lookup (`index.theme` + `Inherits`),
//! Freedesktop thumbnail cache / direct image thumbnails, and shared GTK3/GTK4 bookmarks.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::shell_worker::{RawBgraImage, SystemIconRequest};

type ThemePathCache = HashMap<(String, String, i32), Option<PathBuf>>;

static ACTIVE_ICON_THEME: OnceLock<Mutex<String>> = OnceLock::new();
static THEME_PATH_CACHE: OnceLock<Mutex<ThemePathCache>> = OnceLock::new();

fn active_theme_lock() -> &'static Mutex<String> {
    ACTIVE_ICON_THEME.get_or_init(|| Mutex::new("auto".to_string()))
}

fn path_cache_lock() -> &'static Mutex<ThemePathCache> {
    THEME_PATH_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Updates the active Linux Freedesktop icon theme (`"auto"` or an explicit theme name like
/// `"Papirus-Dark"`, `"Tela"`, `"Adwaita"`) and clears the resolved icon-path cache.
pub fn set_linux_icon_theme(theme_name: &str) {
    let normalized = if theme_name.trim().is_empty() {
        "auto".to_string()
    } else {
        theme_name.trim().to_string()
    };
    if let Ok(mut guard) = active_theme_lock().lock()
        && *guard != normalized
    {
        *guard = normalized;
        if let Ok(mut cache) = path_cache_lock().lock() {
            cache.clear();
        }
    }
}

/// Parses `Inherits=...` from an `index.theme` file body.
pub fn parse_index_theme_inherits(raw: &str) -> Vec<String> {
    let mut in_icon_theme = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_icon_theme = trimmed == "[Icon Theme]";
            continue;
        }
        if in_icon_theme && let Some(rest) = trimmed.strip_prefix("Inherits=") {
            return rest
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
        }
    }
    Vec::new()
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
    let mut in_icons = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_icons = trimmed == "[Icons]";
            continue;
        }
        if in_icons && let Some(val) = trimmed.strip_prefix("Theme=") {
            let name = val.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// Parses GTK3/GTK4 bookmarks format (`file:///path/to/dir Optional Label`).
pub fn parse_gtk_bookmarks_str(raw: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (uri, custom_label) = match trimmed.split_once(' ') {
            Some((u, l)) => (u.trim(), Some(l.trim().to_string())),
            None => (trimmed, None),
        };
        let Some(path) = file_uri_to_path(uri) else {
            continue;
        };
        if !seen.insert(path.clone()) {
            continue;
        }
        let label = custom_label
            .filter(|l| !l.is_empty())
            .or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| path.display().to_string());
        out.push((label, path));
    }
    out
}

/// Reads shared Linux GTK3/GTK4 bookmarks (`~/.config/gtk-3.0/bookmarks`, `gtk-4.0/bookmarks`)
/// returning existing local directories, and why a bookmarks file that exists could not be read.
pub fn list_gtk_bookmarks() -> (Vec<(String, PathBuf)>, Option<String>) {
    let Some(cfg) = dirs::config_dir() else {
        return (Vec::new(), None);
    };
    let mut results = Vec::new();
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    for rel in ["gtk-3.0/bookmarks", "gtk-4.0/bookmarks"] {
        let file = cfg.join(rel);
        let raw = match std::fs::read_to_string(&file) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                errors.push(format!(
                    "Cannot read GTK bookmarks {}: {err}",
                    file.display()
                ));
                continue;
            }
        };
        for (label, path) in parse_gtk_bookmarks_str(&raw) {
            if path.is_dir() && seen.insert(path.clone()) {
                results.push((label, path));
            }
        }
    }
    (results, (!errors.is_empty()).then(|| errors.join("\n")))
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

/// Decodes a local PNG/image file into a `RawBgraImage`, resizing down to `max_px` preserving aspect.
pub fn decode_image_file_to_bgra(path: &Path, max_px: u32) -> Option<RawBgraImage> {
    let img = image::open(path).ok()?;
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
    roots.push(PathBuf::from("/usr/share/pixmaps"));
    roots
}

fn collect_theme_chain(start_theme: &str, roots: &[PathBuf]) -> Vec<String> {
    let mut chain = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    let mut visited = HashSet::new();
    queue.push_back(start_theme.to_string());

    while let Some(theme) = queue.pop_front() {
        if !visited.insert(theme.clone()) {
            continue;
        }
        chain.push(theme.clone());
        let parents = theme_parents(&theme, roots);
        queue.extend(
            parents
                .into_iter()
                .filter(|parent| !visited.contains(parent)),
        );
    }

    for fallback in ["Adwaita", "breeze-dark", "breeze", "Papirus", "hicolor"] {
        if visited.insert(fallback.to_string()) {
            chain.push(fallback.to_string());
        }
    }
    chain
}

/// The themes `theme` inherits from, read from the first of `roots` that has its `index.theme`.
fn theme_parents(theme: &str, roots: &[PathBuf]) -> Vec<String> {
    roots
        .iter()
        .find_map(|root| std::fs::read_to_string(root.join(theme).join("index.theme")).ok())
        .map(|raw| parse_index_theme_inherits(&raw))
        .unwrap_or_default()
}

fn find_icon_png_in_theme(theme_dir: &Path, icon_name: &str, size_px: i32) -> Option<PathBuf> {
    let sizes: &[&str] = if size_px > 36 {
        &[
            "48x48", "64x64", "32x32", "128x128", "48", "64", "32", "24x24",
        ]
    } else {
        &[
            "32x32", "24x24", "48x48", "22x22", "16x16", "32", "24", "48", "64x64",
        ]
    };
    let categories = [
        "mimetypes",
        "places",
        "apps",
        "status",
        "devices",
        "actions",
    ];
    let png_name = format!("{icon_name}.png");

    for sz in sizes {
        for cat in categories {
            let p1 = theme_dir.join(sz).join(cat).join(&png_name);
            if p1.is_file() {
                return Some(p1);
            }
            let p2 = theme_dir.join(cat).join(sz).join(&png_name);
            if p2.is_file() {
                return Some(p2);
            }
        }
    }
    None
}

fn resolve_linux_icon_file(icon_name: &str, size_px: i32) -> Option<PathBuf> {
    let configured = active_theme_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| "auto".to_string());
    let effective_theme = if configured.eq_ignore_ascii_case("auto") {
        detect_system_icon_theme()
    } else {
        configured
    };

    let cache_key = (effective_theme.clone(), icon_name.to_string(), size_px);
    if let Ok(cache) = path_cache_lock().lock()
        && let Some(hit) = cache.get(&cache_key)
    {
        return hit.clone();
    }

    let roots = linux_icon_search_roots();
    let themes = collect_theme_chain(&effective_theme, &roots);
    let mut found = None;

    'outer: for theme in &themes {
        for root in &roots {
            let theme_dir = root.join(theme);
            if theme_dir.is_dir()
                && let Some(hit) = find_icon_png_in_theme(&theme_dir, icon_name, size_px)
            {
                found = Some(hit);
                break 'outer;
            }
        }
    }

    if found.is_none() {
        let pixmap = PathBuf::from("/usr/share/pixmaps").join(format!("{icon_name}.png"));
        if pixmap.is_file() {
            found = Some(pixmap);
        }
    }

    if let Ok(mut cache) = path_cache_lock().lock() {
        if cache.len() > 1024 {
            cache.clear();
        }
        cache.insert(cache_key, found.clone());
    }
    found
}

/// Resolves a Linux Freedesktop icon theme PNG into `RawBgraImage`.
pub fn extract_linux_system_icon(target: &SystemIconRequest, size_px: i32) -> Option<RawBgraImage> {
    let max_px = size_px.clamp(16, 128) as u32;
    for candidate in freedesktop_icon_candidates(target) {
        if let Some(icon_path) = resolve_linux_icon_file(candidate, size_px)
            && let Some(img) = decode_image_file_to_bgra(&icon_path, max_px)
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

    if allow_icon_fallback {
        return extract_linux_system_icon(&SystemIconRequest::Path(path.to_path_buf()), size_px);
    }
    None
}

/// Parsed Freedesktop `.desktop` application descriptor for Linux "Open With...".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAppEntry {
    pub desktop_id: String,
    /// The `.desktop` file, for the `%k` field code.
    pub location: PathBuf,
    pub name: String,
    /// The `Icon` key, for the `%i` field code.
    pub icon: Option<String>,
    pub exec: String,
    pub mime_types: Vec<String>,
    pub terminal: bool,
}

/// Parses a Freedesktop `.desktop` file into a `DesktopAppEntry` if it is a launchable Application.
pub fn parse_desktop_entry(
    desktop_id: &str,
    location: &Path,
    content: &str,
) -> Option<DesktopAppEntry> {
    let mut in_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut icon = None;
    let mut exec = String::new();
    let mut mime_types = Vec::new();
    let mut terminal = false;
    let mut no_display = false;
    let mut hidden = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Type" => entry_type = val.to_string(),
            "Name" if name.is_empty() => name = val.to_string(),
            "Icon" if !val.is_empty() => icon = Some(val.to_string()),
            "Exec" => exec = val.to_string(),
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "MimeType" => {
                for mt in val.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                    mime_types.push(mt.to_ascii_lowercase());
                }
            }
            _ => {}
        }
    }

    if entry_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }

    Some(DesktopAppEntry {
        desktop_id: desktop_id.to_string(),
        location: location.to_path_buf(),
        name,
        icon,
        exec,
        mime_types,
        terminal,
    })
}

/// Replaces the field codes in one `Exec` argument: `%f`/`%F` with `path`, `%u`/`%U` with
/// `uri`, `%c` with the app name, `%k` with its `.desktop` file, `%%` with `%`; the deprecated
/// codes expand to nothing. `%i` stands alone and is handled by the caller. An argument that
/// was only an empty code is dropped (`None`); `""` stays an empty argument. Sets
/// `used_target` when the file was inserted.
fn expand_field_codes(
    tok: &str,
    app: &DesktopAppEntry,
    path: &Path,
    uri: &str,
    used_target: &mut bool,
) -> Option<OsString> {
    let mut out = OsString::with_capacity(tok.len());
    let mut buf = [0u8; 4];
    let mut emptied_by_code = false;
    let mut chars = tok.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch.encode_utf8(&mut buf));
            continue;
        }
        match chars.next() {
            Some('f' | 'F') => {
                out.push(path);
                *used_target = true;
            }
            Some('u' | 'U') => {
                out.push(uri);
                *used_target = true;
            }
            Some('c') => out.push(&app.name),
            Some('k') => out.push(&app.location),
            Some('%') => out.push("%"),
            Some('i' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm') => emptied_by_code = true,
            Some(other) => {
                out.push("%");
                out.push(other.encode_utf8(&mut buf));
            }
            None => out.push("%"),
        }
    }
    (!(out.is_empty() && emptied_by_code)).then_some(out)
}

/// Splits an `Exec` value into arguments the way GLib does (`g_shell_parse_argv`): double and
/// single quotes group, a backslash escapes the next character outside single quotes, and a
/// quoted empty string is an empty argument.
pub(crate) fn split_exec(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = exec.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
                in_token = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                in_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                in_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            other => {
                current.push(other);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

/// The `file://` URI of `path` with every byte outside `A-Za-z0-9-._~/` percent-encoded: the
/// form apps expect for `%u` and the one freedesktop thumbnail names are hashed from.
pub(crate) fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~')
        .remove(b'/');
    let encoded = percent_encoding::percent_encode(path.as_os_str().as_bytes(), ESCAPE);
    format!("file://{encoded}")
}

/// The local path a file URI names (`file:///…`, `file://localhost/…`, or `file:/…` without an
/// authority, as RFC 8089 allows and Java writes), or `None` for another scheme or host, a query
/// or fragment, a bad `%` escape or a NUL byte. Inverse of [`file_uri`]; the bytes are kept as
/// they are, so non-UTF-8 names survive.
pub(crate) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let (scheme, rest) = uri.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let (host, path) = match rest.strip_prefix("//") {
        Some(authority_and_path) => authority_and_path.split_once('/')?,
        None => ("", rest.strip_prefix('/')?),
    };
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    if path.contains(['?', '#']) || !valid_percent_escapes(path) {
        return None;
    }
    let mut bytes = vec![b'/'];
    bytes.extend(percent_encoding::percent_decode_str(path));
    if bytes.contains(&0) {
        return None;
    }
    use std::os::unix::ffi::OsStringExt as _;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn valid_percent_escapes(path: &str) -> bool {
    path.split('%').skip(1).all(|encoded| {
        encoded
            .as_bytes()
            .get(..2)
            .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

/// The argv that opens `file_path` with `app`: its `Exec` split into arguments with the field
/// codes expanded, and the file appended when `Exec` has no file code.
pub fn expand_desktop_exec(app: &DesktopAppEntry, file_path: &Path) -> Vec<OsString> {
    let uri_str = file_uri(file_path);
    let mut used_target = false;
    let mut expanded: Vec<OsString> = Vec::new();
    for tok in split_exec(&app.exec) {
        // `%i` is two arguments, `--icon <Icon>`, or none without an icon.
        if tok == "%i" {
            if let Some(icon) = &app.icon {
                expanded.push("--icon".into());
                expanded.push(icon.into());
            }
            continue;
        }
        expanded.extend(expand_field_codes(
            &tok,
            app,
            file_path,
            &uri_str,
            &mut used_target,
        ));
    }

    if !used_target && !expanded.is_empty() {
        expanded.push(file_path.into());
    }
    expanded
}

/// The MIME type shared-mime-info gives `path` by its name, as xdg-open and GIO do: the best
/// match among the `mime/globs2` patterns of the XDG data folders. A folder is
/// `inode/directory`; a name no pattern matches is `application/octet-stream`.
pub fn mime_type_for_path(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".to_string();
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let data_dirs = xdg_dirs(
        dirs::data_dir(),
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    );
    let globs: Vec<String> = data_dirs
        .iter()
        .filter_map(|dir| std::fs::read_to_string(dir.join("mime/globs2")).ok())
        .collect();
    let rules = parse_globs2(globs.iter().map(String::as_str));
    best_glob_match(&rules, &name)
        .unwrap_or("application/octet-stream")
        .to_string()
}

/// One `globs2` line: `weight:type:pattern[:flags]`.
struct GlobRule<'a> {
    weight: u32,
    mime: &'a str,
    pattern: glob::Pattern,
    /// Flagged `cs`: the pattern never matches ignoring case.
    case_sensitive: bool,
}

/// The rules of `files` in order. A pattern listed again for the same type keeps its first line,
/// as in xdgmime: update-mime-database repeats each `cs` line without the flag for old readers.
fn parse_globs2<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<GlobRule<'a>> {
    let mut seen = HashSet::new();
    let mut rules = Vec::new();
    for line in files.into_iter().flat_map(str::lines) {
        let mut fields = line.split(':');
        // Comment lines (`#`) have no number first.
        let (Some(Ok(weight)), Some(mime), Some(pattern)) = (
            fields.next().map(str::parse::<u32>),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        // A pattern the glob syntax rejects cannot match any name.
        let Ok(compiled) = glob::Pattern::new(pattern) else {
            continue;
        };
        if !seen.insert((mime, pattern)) {
            continue;
        }
        let case_sensitive = fields
            .next()
            .is_some_and(|flags| flags.split(',').any(|f| f == "cs"));
        rules.push(GlobRule {
            weight,
            mime,
            pattern: compiled,
            case_sensitive,
        });
    }
    rules
}

/// The type xdgmime gives `name`: a literal pattern (no wildcard) that equals it wins at once.
/// Otherwise the glob that matches with the highest weight, then the longest pattern (the
/// first such rule on a tie). Each is tried first with the name as written and, only when
/// nothing matches, with the name lower-cased against the rules not flagged `cs` (patterns are
/// compared as written, as xdgmime does), so `x.c` is C, not the C++ `*.C`.
fn best_glob_match<'a>(rules: &[GlobRule<'a>], name: &str) -> Option<&'a str> {
    let lower = name.to_lowercase();
    let matching = |literal: bool, folded: bool| {
        let candidate = if folded { lower.as_str() } else { name };
        rules.iter().filter(move |rule| {
            is_literal_pattern(rule.pattern.as_str()) == literal
                && !(folded && rule.case_sensitive)
                && rule.pattern.matches(candidate)
        })
    };
    let literal = |folded| matching(true, folded).next();
    let best_glob = |folded| {
        matching(false, folded)
            // `max_by_key` keeps the last of equals; the reversed scan makes that the first.
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .max_by_key(|rule| (rule.weight, rule.pattern.as_str().len()))
    };
    literal(false)
        .or_else(|| literal(true))
        .or_else(|| best_glob(false))
        .or_else(|| best_glob(true))
        .map(|rule| rule.mime)
}

/// A pattern without `*`, `?` or `[`: it matches only the name it spells.
fn is_literal_pattern(pattern: &str) -> bool {
    !pattern.contains(['*', '?', '['])
}

/// The `.desktop` IDs one `mimeapps.list` file associates with a MIME type.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MimeAssociations {
    /// `[Default Applications]`.
    pub defaults: Vec<String>,
    /// `[Added Associations]`.
    pub added: Vec<String>,
    /// `[Removed Associations]`.
    pub removed: Vec<String>,
}

/// Extracts the `.desktop` IDs associated with `mime` from a `mimeapps.list` file.
pub fn parse_mimeapps(content: &str, mime: &str) -> MimeAssociations {
    let mut section = "";
    let mut found = MimeAssociations::default();
    let target = mime.to_ascii_lowercase();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        let list = match section {
            "[Default Applications]" => &mut found.defaults,
            "[Added Associations]" => &mut found.added,
            "[Removed Associations]" => &mut found.removed,
            _ => continue,
        };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim().to_ascii_lowercase() == target {
            for id in v.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                if !list.iter().any(|existing| existing == id) {
                    list.push(id.to_string());
                }
            }
        }
    }
    found
}

/// `home` followed by the folders in the `var` search path (`default` when it is unset or
/// empty), per the XDG Base Directory spec; relative entries are ignored, as it requires.
fn xdg_dirs(home: Option<PathBuf>, var: &str, default: &str) -> Vec<PathBuf> {
    let listed = std::env::var(var)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_string());
    home.into_iter()
        .chain(listed.split(':').map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .collect()
}

/// One `mimeapps.list` file in lookup order.
#[derive(Debug, PartialEq, Eq)]
struct MimeappsFile {
    path: PathBuf,
    /// The application folder the file belongs to (an index into them; 0 for config
    /// folders). Its added and removed associations apply to desktop files found in this
    /// folder or a later one.
    level: usize,
    /// A `<desktop>-mimeapps.list`: only its defaults count.
    desktop_specific: bool,
}

/// What one `mimeapps.list` file says about the MIME type being opened.
struct MimeappsList {
    level: usize,
    found: MimeAssociations,
}

/// Reads `files` for `mime`. A missing or unreadable file counts as empty, as the spec says;
/// a desktop-specific file keeps only its defaults.
fn read_mimeapps(files: &[MimeappsFile], mime: &str) -> Vec<MimeappsList> {
    files
        .iter()
        .filter_map(|file| {
            let raw = std::fs::read_to_string(&file.path).ok()?;
            let mut found = parse_mimeapps(&raw, mime);
            if file.desktop_specific {
                found.added.clear();
                found.removed.clear();
            }
            Some(MimeappsList {
                level: file.level,
                found,
            })
        })
        .collect()
}

/// Where the app `id`, found in application folder `level`, comes in the Open With list:
/// defaults first (by file, then by place in the list); then the associated apps in the
/// spec's order, folder by folder, each folder's added associations before its own desktop
/// files that list the type; then apps that list the type's family (`text/*`); then the
/// rest. Added and removed associations count only from files of the app's folder or an
/// earlier one, and the first such file that names the app decides; a removed app goes with
/// the rest. A default counts whether or not the app lists the type, unless it was removed.
fn handler_rank(
    lists: &[MimeappsList],
    id: &str,
    level: usize,
    lists_type: bool,
    lists_family: bool,
) -> (u8, usize, usize, usize) {
    let listed = lists
        .iter()
        .enumerate()
        .filter(|(_, list)| list.level <= level)
        .find_map(|(file, list)| {
            if let Some(pos) = list.found.added.iter().position(|a| a == id) {
                Some(Some((file, pos)))
            } else {
                list.found.removed.iter().any(|r| r == id).then_some(None)
            }
        });
    let default = || {
        lists.iter().enumerate().find_map(|(file, list)| {
            let pos = list.found.defaults.iter().position(|d| d == id)?;
            Some((file, pos))
        })
    };
    match listed {
        Some(None) => (3, 0, 0, 0),
        _ if let Some((file, pos)) = default() => (0, file, pos, 0),
        Some(Some((file, pos))) => (1, lists[file].level, file, pos),
        // After every list of its folder.
        None if lists_type => (1, level, usize::MAX, 0),
        None if lists_family => (2, 0, 0, 0),
        None => (3, 0, 0, 0),
    }
}

/// The `mimeapps.list` files in spec lookup order: in each config folder, then each application
/// folder, `<desktop>-mimeapps.list` for every desktop in `current_desktop` (the
/// `$XDG_CURRENT_DESKTOP` list), then `mimeapps.list`.
fn mimeapps_files(
    config_dirs: &[PathBuf],
    app_dirs: &[PathBuf],
    current_desktop: &str,
) -> Vec<MimeappsFile> {
    let desktops: Vec<String> = current_desktop
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| format!("{}-mimeapps.list", d.to_ascii_lowercase()))
        .collect();
    let dirs = config_dirs
        .iter()
        .map(|dir| (dir, 0))
        .chain(app_dirs.iter().enumerate().map(|(level, dir)| (dir, level)));
    dirs.flat_map(|(dir, level)| {
        let specific = desktops.iter().map(move |name| MimeappsFile {
            path: dir.join(name),
            level,
            desktop_specific: true,
        });
        specific.chain([MimeappsFile {
            path: dir.join("mimeapps.list"),
            level,
            desktop_specific: false,
        }])
    })
    .collect()
}

/// Lists Linux `.desktop` applications capable of opening `path`, ordered by `mimeapps.list`
/// defaults and MIME matches first. Returns an empty list on non-Linux platforms.
/// Every app in `app_dirs` and the Flatpak export folders, each with the index of the folder
/// it was found in; the first folder holding an id wins.
fn installed_apps(app_dirs: Vec<PathBuf>) -> Vec<(usize, DesktopAppEntry)> {
    // Flatpak's profile script adds its exports to XDG_DATA_DIRS; a session started without
    // it still finds the installed apps.
    let mut search_dirs = app_dirs;
    if let Some(data_dir) = dirs::data_dir() {
        search_dirs.push(data_dir.join("flatpak/exports/share/applications"));
    }
    search_dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));

    let mut by_id: HashMap<String, (usize, DesktopAppEntry)> = HashMap::new();
    for (level, dir) in search_dirs.into_iter().enumerate() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry_path in read_dir.flatten().map(|entry| entry.path()) {
            let Some(id) = desktop_file_id(&entry_path) else {
                continue;
            };
            if by_id.contains_key(&id) {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(&entry_path)
                && let Some(app) = parse_desktop_entry(&id, &entry_path, &content)
            {
                by_id.insert(id, (level, app));
            }
        }
    }
    by_id.into_values().collect()
}

/// The desktop id (file name) of a `.desktop` file; `None` for other files.
fn desktop_file_id(path: &Path) -> Option<String> {
    if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
        return None;
    }
    Some(path.file_name()?.to_str()?.to_string())
}

pub fn list_open_with_apps(path: &Path) -> Vec<DesktopAppEntry> {
    let mime = mime_type_for_path(path);
    let mime = mime.as_str();
    let mime_prefix = mime.split('/').next().unwrap_or("");
    let wildcard_mime = format!("{mime_prefix}/*");

    // The mimeapps.list lookup order of the MIME Applications Associations spec.
    let config_dirs = xdg_dirs(dirs::config_dir(), "XDG_CONFIG_DIRS", "/etc/xdg");
    let data_dirs = xdg_dirs(
        dirs::data_dir(),
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    );
    let app_dirs: Vec<PathBuf> = data_dirs.iter().map(|d| d.join("applications")).collect();
    let current_desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let lists = read_mimeapps(
        &mimeapps_files(&config_dirs, &app_dirs, &current_desktop),
        mime,
    );

    let mut apps = installed_apps(app_dirs);
    apps.sort_by_cached_key(|(level, app)| {
        let lists_type = app.mime_types.iter().any(|m| m == mime);
        let lists_family = app.mime_types.iter().any(|m| {
            *m == wildcard_mime
                // Every text/* type is a kind of text/plain, so a plain-text editor fits it.
                || (mime.starts_with("text/") && m == "text/plain")
                || (mime == "text/plain" && m.starts_with("text/"))
        });
        let rank = handler_rank(&lists, &app.desktop_id, *level, lists_type, lists_family);
        (rank, app.name.to_ascii_lowercase())
    });
    apps.into_iter().take(40).map(|(_, app)| app).collect()
}

/// Launches `path` using a selected Freedesktop `DesktopAppEntry`; a `Terminal=true` app runs in
/// the terminal chosen by `launch::spawn_in_terminal`.
pub fn launch_with_desktop_app(
    app: &DesktopAppEntry,
    path: &Path,
    terminal_command: &str,
) -> Result<(), String> {
    let args = expand_desktop_exec(app, path);
    if args.is_empty() {
        return Err(format!(
            "Application \"{}\" has an empty Exec command.",
            app.name
        ));
    }
    let configure = |cmd: &mut std::process::Command| {
        if let Some(parent) = path.parent()
            && parent.is_dir()
        {
            cmd.current_dir(parent);
        }
    };
    if app.terminal {
        return crate::launch::spawn_in_terminal(terminal_command, &args, configure);
    }
    let mut cmd = std::process::Command::new(&args[0]);
    cmd.args(&args[1..]);
    configure(&mut cmd);
    crate::launch::spawn_detached(&mut cmd)
        .map_err(|e| format!("Failed launching \"{}\": {e}", app.name))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn parses_desktop_entries_exec_and_mimeapps() {
        let desktop = r#"
[Desktop Entry]
Type=Application
Name=Neovim
Exec=nvim %F
Terminal=true
MimeType=text/plain;text/x-rust;application/json;
"#;
        let app =
            parse_desktop_entry("nvim.desktop", Path::new("/a/nvim.desktop"), desktop).unwrap();
        assert_eq!(app.name, "Neovim");
        assert!(app.terminal);
        assert!(app.mime_types.contains(&"text/plain".to_string()));

        let expanded = expand_desktop_exec(&app, Path::new("/tmp/hello world.rs"));
        assert_eq!(expanded, vec!["nvim", "/tmp/hello world.rs"]);

        let mimeapps = concat!(
            "[Default Applications]\ntext/plain=code.desktop;nvim.desktop;\n",
            "[Removed Associations]\ntext/plain=gedit.desktop;\n",
        );
        assert_eq!(
            parse_mimeapps(mimeapps, "text/plain"),
            MimeAssociations {
                defaults: vec!["code.desktop".into(), "nvim.desktop".into()],
                added: Vec::new(),
                removed: vec!["gedit.desktop".into()],
            }
        );
    }

    #[test]
    fn mimeapps_rank_follows_the_spec_levels() {
        let dir = std::env::temp_dir().join(format!("fm-mimeapps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, raw: &str| {
            std::fs::write(dir.join(name), raw).unwrap();
            dir.join(name)
        };
        let file = |path, level, desktop_specific| MimeappsFile {
            path,
            level,
            desktop_specific,
        };
        let files = [
            // A desktop-specific list: only its defaults count.
            file(
                write(
                    "niri.list",
                    "[Default Applications]\ntext/plain=zed.desktop;\n\
                     [Removed Associations]\ntext/plain=kate.desktop;\n",
                ),
                0,
                true,
            ),
            file(
                write(
                    "user.list",
                    "[Added Associations]\ntext/plain=kate.desktop;\n\
                     [Removed Associations]\ntext/plain=gedit.desktop;\n",
                ),
                0,
                false,
            ),
            file(
                write(
                    "system.list",
                    "[Default Applications]\ntext/plain=gedit.desktop;nano.desktop;\n\
                     [Added Associations]\ntext/plain=mousepad.desktop;\n\
                     [Removed Associations]\ntext/plain=vim.desktop;\n",
                ),
                1,
                false,
            ),
            file(dir.join("missing.list"), 1, false),
        ];
        let lists = read_mimeapps(&files, "text/plain");
        std::fs::remove_dir_all(&dir).unwrap();
        let rank = |id, level, lists_type| handler_rank(&lists, id, level, lists_type, false);

        assert_eq!(
            rank("zed.desktop", 1, false),
            (0, 0, 0, 0),
            "desktop-specific default"
        );
        assert_eq!(
            rank("nano.desktop", 1, false),
            (0, 2, 1, 0),
            "lower default before added"
        );
        assert_eq!(
            rank("kate.desktop", 1, false),
            (1, 0, 1, 0),
            "not removed by niri.list"
        );
        assert_eq!(
            rank("gedit.desktop", 1, true),
            (3, 0, 0, 0),
            "user removal beats a default"
        );
        // The system list applies to apps in its folder or a later one only.
        assert_eq!(rank("vim.desktop", 1, true), (3, 0, 0, 0));
        assert_eq!(
            rank("vim.desktop", 0, true),
            (1, 0, usize::MAX, 0),
            "a user copy"
        );
        assert_eq!(rank("mousepad.desktop", 1, false), (1, 1, 2, 0));
        assert_eq!(
            rank("mousepad.desktop", 0, false),
            (3, 0, 0, 0),
            "a user copy shadows it"
        );
        // Folder order: a user app that lists the type comes before a system addition, which
        // comes before a system app that lists the type.
        let user_native = rank("user-editor.desktop", 0, true);
        assert!(user_native < rank("mousepad.desktop", 1, false));
        assert!(rank("mousepad.desktop", 1, false) < rank("system-editor.desktop", 1, true));
    }

    #[test]
    fn mimeapps_files_put_desktop_specific_lists_first_in_each_folder() {
        let files = mimeapps_files(
            &[PathBuf::from("/c")],
            &[PathBuf::from("/a"), PathBuf::from("/b")],
            "niri:GNOME",
        );
        let names: Vec<(String, usize, bool)> = files
            .into_iter()
            .map(|f| (f.path.display().to_string(), f.level, f.desktop_specific))
            .collect();
        let expect = |p: &str, level, specific| (p.to_string(), level, specific);
        assert_eq!(
            names,
            vec![
                expect("/c/niri-mimeapps.list", 0, true),
                expect("/c/gnome-mimeapps.list", 0, true),
                expect("/c/mimeapps.list", 0, false),
                expect("/a/niri-mimeapps.list", 0, true),
                expect("/a/gnome-mimeapps.list", 0, true),
                expect("/a/mimeapps.list", 0, false),
                expect("/b/niri-mimeapps.list", 1, true),
                expect("/b/gnome-mimeapps.list", 1, true),
                expect("/b/mimeapps.list", 1, false),
            ]
        );
    }

    #[test]
    fn exec_field_codes_encode_uris_and_unescape_percent() {
        let file = Path::new("/tmp/my file#1.mp4");
        let app = |exec: &str, icon: Option<&str>| DesktopAppEntry {
            desktop_id: "app.desktop".into(),
            location: "/usr/share/applications/app.desktop".into(),
            name: "My App".into(),
            icon: icon.map(String::from),
            exec: exec.into(),
            mime_types: Vec::new(),
            terminal: false,
        };
        let expand = |exec: &str| expand_desktop_exec(&app(exec, Some("app-icon")), file);
        assert_eq!(
            expand("vlc --started-from-file %U"),
            vec![
                "vlc",
                "--started-from-file",
                "file:///tmp/my%20file%231.mp4"
            ]
        );
        // %i is `--icon <Icon>` (nothing without one), %c the name, %k the .desktop file.
        assert_eq!(
            expand("app %i --title=%c -k %k %f"),
            vec![
                "app",
                "--icon",
                "app-icon",
                "--title=My App",
                "-k",
                "/usr/share/applications/app.desktop",
                "/tmp/my file#1.mp4"
            ]
        );
        assert_eq!(
            expand_desktop_exec(&app("app %i %f", None), file),
            vec!["app", "/tmp/my file#1.mp4"]
        );
        assert_eq!(
            expand("sh -c 'echo 100%%'"),
            vec!["sh", "-c", "echo 100%", "/tmp/my file#1.mp4"]
        );
        // A backslash escapes outside quotes too; a quoted empty string is an argument.
        assert_eq!(
            expand(r#"app a\ b "" "x\"y" %f"#),
            vec!["app", "a b", "", "x\"y", "/tmp/my file#1.mp4"]
        ); // The thumbnail-spec form: unchanged so existing ~/.cache/thumbnails names still match.
        use std::os::unix::ffi::OsStrExt as _;
        let latin1 = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9.txt"));
        let args = expand_desktop_exec(&app("app --file=%f", None), latin1);
        assert_eq!(
            args[1].as_bytes(),
            b"--file=/tmp/caf\xe9.txt",
            "a name that is not UTF-8 reaches the app unchanged"
        );
        assert_eq!(
            file_uri(Path::new("/home/a b/é~x.png")),
            "file:///home/a%20b/%C3%A9~x.png"
        );
    }

    #[test]
    fn parses_gtk_bookmarks_with_percent_encoding_and_labels() {
        let raw = r#"
file:///home/arch/Projects/file-manager
file:///home/arch/My%20Docs Personal Docs
file://localhost/mnt/data Data Drive
sftp://user@host/srv IgnoredRemote
file://otherhost/srv OtherHost
"#;
        let parsed = parse_gtk_bookmarks_str(raw);
        assert_eq!(parsed.len(), 3);
        assert_eq!(
            parsed[0],
            (
                "file-manager".to_string(),
                PathBuf::from("/home/arch/Projects/file-manager")
            )
        );
        assert_eq!(
            parsed[1],
            (
                "Personal Docs".to_string(),
                PathBuf::from("/home/arch/My Docs")
            )
        );
        assert_eq!(
            parsed[2],
            ("Data Drive".to_string(), PathBuf::from("/mnt/data"))
        );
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

    /// Lines as /usr/share/mime/globs2 has them (update-mime-database 2.4).
    const GLOBS2: &str = "# This file was automatically generated\n\
        50:text/rust:*.rs\n\
        50:text/markdown:*.md\n\
        50:application/gzip:*.gz\n\
        50:application/vnd.oasis.opendocument.text:*.odt\n\
        50:application/x-compressed-tar:*.tar.gz\n\
        50:text/x-c++src:*.C:cs\n\
        50:text/x-c++src:*.C\n\
        50:text/x-csrc:*.c:cs\n\
        50:text/x-csrc:*.c\n\
        50:application/x-core:core:cs\n\
        50:application/x-core:core\n\
        10:application/x-genesis-rom:*.md\n\
        10:text/x-readme:readme*\n";

    fn glob_type(name: &str) -> Option<&'static str> {
        best_glob_match(&parse_globs2([GLOBS2]), name)
    }

    /// Open With looks types up as xdg-open does; a fixed table of 40 extensions made an
    /// .odt (or any other unlisted type) application/octet-stream, so its defaults were missed.
    #[test]
    fn file_names_get_the_shared_mime_info_type() {
        assert_eq!(
            glob_type("Report.ODT"),
            Some("application/vnd.oasis.opendocument.text")
        );
        assert_eq!(glob_type("main.rs"), Some("text/rust"));
        // The higher weight wins over the shorter rule; the longer pattern on equal weight.
        assert_eq!(glob_type("README.md"), Some("text/markdown"));
        assert_eq!(glob_type("a.tar.gz"), Some("application/x-compressed-tar"));
        assert_eq!(glob_type("readme"), Some("text/x-readme"));
        assert_eq!(glob_type("photo.zzqq"), None);
    }

    /// A pattern as written goes first, so `x.c` is C and `x.C` C++; a `cs` pattern never
    /// matches ignoring case, even though the file repeats it without the flag.
    #[test]
    fn case_sensitive_patterns_match_only_as_written() {
        assert_eq!(glob_type("x.c"), Some("text/x-csrc"));
        assert_eq!(glob_type("x.C"), Some("text/x-c++src"));
        assert_eq!(glob_type("core"), Some("application/x-core"));
        assert_eq!(glob_type("CORE"), None);
    }

    /// A literal file name pattern wins over any glob, whatever the weights (xdgmime checks
    /// literals first).
    #[test]
    fn a_literal_name_pattern_wins_over_globs() {
        let globs = "50:text/markdown:*.md\n10:text/x-readme:README.md\n\
                     50:text/x-makefile:makefile\n50:text/x-other:Makefile:cs\n";
        let rules = parse_globs2([globs]);
        assert_eq!(best_glob_match(&rules, "README.md"), Some("text/x-readme"));
        // As in xdgmime, only the name is lower-cased: `README.md` does not match `readme.md`.
        assert_eq!(best_glob_match(&rules, "readme.MD"), Some("text/markdown"));
        assert_eq!(best_glob_match(&rules, "notes.md"), Some("text/markdown"));
        assert_eq!(best_glob_match(&rules, "Makefile"), Some("text/x-other"));
        assert_eq!(best_glob_match(&rules, "MAKEFILE"), Some("text/x-makefile"));
    }
}
