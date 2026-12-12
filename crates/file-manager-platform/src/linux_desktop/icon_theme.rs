//! Freedesktop icon theme lookup: parse `index.theme`, follow `Inherits`, pick the
//! closest-sized PNG or SVG icon file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::key_file_entries;

/// How an icon directory's `Size` relates to the requested size, from its `Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconDirType {
    Fixed,
    Scalable,
    Threshold,
}

/// One directory of an icon theme, from its `[<relative path>]` section in `index.theme`.
#[derive(Clone, Debug)]
pub(super) struct IconThemeDir {
    relative: String,
    size: i32,
    scale: i32,
    min_size: i32,
    max_size: i32,
    threshold: i32,
    kind: IconDirType,
}

/// A parsed `index.theme`: the names it inherits and its sized directories.
#[derive(Clone, Debug, Default)]
pub(super) struct ParsedIconTheme {
    pub(super) inherits: Vec<String>,
    pub(super) dirs: Vec<IconThemeDir>,
}

/// Parsed `index.theme` files for one active-theme snapshot; replacing the snapshot
/// drops them.
#[derive(Default)]
pub(super) struct ThemeIndex {
    cache: Mutex<HashMap<String, Arc<ParsedIconTheme>>>,
}

fn icon_theme_cache_key(theme: &str, roots: &[PathBuf]) -> String {
    let mut key = theme.to_string();
    for root in roots {
        key.push('\0');
        key.push_str(&root.display().to_string());
    }
    key
}

/// `theme`'s `index.theme` from the first root having it; an unreadable one is reported and
/// the next root tried.
fn read_icon_theme(theme: &str, roots: &[PathBuf]) -> ParsedIconTheme {
    for root in roots {
        let path = root.join(theme).join("index.theme");
        if !path.is_file() {
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(raw) => return parse_index_theme(&raw),
            Err(e) => {
                eprintln!(
                    "file-manager: cannot read icon theme {}: {e}",
                    path.display()
                )
            }
        }
    }
    ParsedIconTheme::default()
}

/// The comma-separated values of `key_name` under `section`, trimmed and without empties.
fn csv_key_value(
    entries: &[(String, String, String)],
    section: &str,
    key_name: &str,
) -> Vec<String> {
    entries
        .iter()
        .find(|(s, k, _)| s == section && k == key_name)
        .map(|(_, _, v)| {
            v.split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The `[Icon Theme]` lists and per-directory sections of an `index.theme` body.
fn parse_index_theme(raw: &str) -> ParsedIconTheme {
    let entries: Vec<(String, String, String)> = key_file_entries(raw)
        .map(|(s, k, v)| (s.to_string(), k.to_string(), v.to_string()))
        .collect();
    let mut dirs = Vec::new();
    let mut names = csv_key_value(&entries, "[Icon Theme]", "Directories");
    names.extend(csv_key_value(&entries, "[Icon Theme]", "ScaledDirectories"));
    for name in names {
        if let Some(dir) = icon_theme_dir(&name, &entries) {
            dirs.push(dir);
        }
    }
    ParsedIconTheme {
        inherits: csv_key_value(&entries, "[Icon Theme]", "Inherits"),
        dirs,
    }
}

/// The `[name]` section of `entries` as a sized directory; a directory without a usable
/// `Size` is not one anything can be matched against.
fn icon_theme_dir(name: &str, entries: &[(String, String, String)]) -> Option<IconThemeDir> {
    let section = format!("[{name}]");
    let value = |key: &str| {
        entries
            .iter()
            .find(|(s, k, _)| s == &section && k == key)
            .map(|(_, _, v)| v.clone())
    };
    let size: i32 = value("Size")?.trim().parse().ok()?;
    if size <= 0 {
        return None;
    }
    let number = |key: &str, default: i32| {
        value(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(default)
    };
    let kind = match value("Type").as_deref().map(str::trim) {
        Some("Scalable") => IconDirType::Scalable,
        Some("Fixed") => IconDirType::Fixed,
        _ => IconDirType::Threshold,
    };
    Some(IconThemeDir {
        relative: name.to_string(),
        scale: number("Scale", 1).max(1),
        min_size: number("MinSize", size),
        max_size: number("MaxSize", size),
        threshold: number("Threshold", 2),
        size,
        kind,
    })
}

/// How far `dir`'s size is from `size_px`, per the icon theme spec's DirectorySizeDistance;
/// a directory at another scale is never the closest for an unscaled request.
fn directory_size_distance(dir: &IconThemeDir, size_px: i32) -> i32 {
    if dir.scale != 1 {
        return 1_000_000;
    }
    match dir.kind {
        IconDirType::Fixed => (dir.size - size_px).abs(),
        IconDirType::Scalable => {
            if size_px < dir.min_size {
                dir.min_size - size_px
            } else if size_px > dir.max_size {
                size_px - dir.max_size
            } else {
                0
            }
        }
        IconDirType::Threshold => {
            let low = dir.size - dir.threshold;
            let high = dir.size + dir.threshold;
            if size_px < low {
                low - size_px
            } else if size_px > high {
                size_px - high
            } else {
                0
            }
        }
    }
}

/// The `icon_name` file in `theme_dir`/`dir`, PNG preferred over SVG when both exist.
fn icon_file_in_dir(theme_dir: &Path, dir: &str, icon_name: &str) -> Option<PathBuf> {
    for extension in ["png", "svg"] {
        let path = theme_dir.join(dir).join(format!("{icon_name}.{extension}"));
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Whether `(distance, is_svg)` beats `best`.
fn icon_choice_is_better(distance: i32, is_svg: bool, best: &Option<(i32, bool, PathBuf)>) -> bool {
    best.as_ref()
        .is_none_or(|(d, svg, _)| (distance, is_svg) < (*d, *svg))
}

/// The `icon_name` file closest to `size_px` in `theme_dir`.
fn find_icon_in_theme_dir(
    theme_dir: &Path,
    theme: &ParsedIconTheme,
    icon_name: &str,
    size_px: i32,
) -> Option<PathBuf> {
    let mut best: Option<(i32, bool, PathBuf)> = None;
    for dir in &theme.dirs {
        let distance = directory_size_distance(dir, size_px);
        if distance >= 1_000_000 {
            continue;
        }
        if let Some(path) = icon_file_in_dir(theme_dir, &dir.relative, icon_name) {
            let is_svg = has_svg_extension(&path);
            if icon_choice_is_better(distance, is_svg, &best) {
                best = Some((distance, is_svg, path));
            }
        }
    }
    best.map(|(_, _, path)| path)
}

/// Whether `path` names an SVG file.
fn has_svg_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

impl ThemeIndex {
    /// The parsed `index.theme` for `theme` under the first root that has one, cached per roots.
    fn parsed_icon_theme(&self, theme: &str, roots: &[PathBuf]) -> Arc<ParsedIconTheme> {
        let key = icon_theme_cache_key(theme, roots);
        let cache = || self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = cache().get(&key).cloned() {
            return hit;
        }
        let parsed = Arc::new(read_icon_theme(theme, roots));
        cache().insert(key, parsed.clone());
        parsed
    }

    /// `start_theme`, the themes it inherits (breadth-first, each once), then `hicolor`.
    fn collect_theme_chain(&self, start_theme: &str, roots: &[PathBuf]) -> Vec<String> {
        let mut chain = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back(start_theme.to_string());

        while let Some(theme) = queue.pop_front() {
            if !visited.insert(theme.clone()) {
                continue;
            }
            chain.push(theme.clone());
            let parents = self.parsed_icon_theme(&theme, roots).inherits.clone();
            queue.extend(
                parents
                    .into_iter()
                    .filter(|parent| !visited.contains(parent)),
            );
        }

        if visited.insert("hicolor".to_string()) {
            chain.push("hicolor".to_string());
        }
        chain
    }

    /// The icon file for `icon_name` at `size_px` in `theme`, then the themes it inherits and
    /// `hicolor`, each tried under every root in turn.
    pub(super) fn find_themed_icon(
        &self,
        theme: &str,
        icon_name: &str,
        size_px: i32,
        roots: &[PathBuf],
    ) -> Option<PathBuf> {
        for theme_name in self.collect_theme_chain(theme, roots) {
            let parsed = self.parsed_icon_theme(&theme_name, roots);
            if parsed.dirs.is_empty() {
                continue;
            }
            for root in roots {
                let theme_dir = root.join(&theme_name);
                if let Some(found) = find_icon_in_theme_dir(&theme_dir, &parsed, icon_name, size_px)
                {
                    return Some(found);
                }
            }
        }
        None
    }
}
