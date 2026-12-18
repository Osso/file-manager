use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::location::Location;

/// Unix seconds, rounded down so half a second before 1970 is -1, not 0.
pub fn unix_secs(time: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    match time.ok()?.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(before) => {
            let before = before.duration();
            let secs = before.as_secs() + u64::from(before.subsec_nanos() > 0);
            i64::try_from(secs).ok().map(|secs| -secs)
        }
    }
}

bitflags! {
    /// Compact metadata flags for filesystem entries.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct EntryFlags: u8 {
        const IS_DIR     = 1 << 0;
        const IS_HIDDEN  = 1 << 1;
        const IS_SYMLINK = 1 << 2;
        /// The folder size is a lower bound: some subfolders could not be read.
        const SIZE_PARTIAL = 1 << 3;
    }
}

/// High-level semantic category used for icons, badges, and preview dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileKind {
    Folder,
    Image,
    Video,
    Audio,
    Code,
    Document,
    Archive,
    Executable,
    Symlink,
    Other,
}

/// The file backing a preview: a local file, link target or containing archive.
/// Its change time distinguishes in-place edits that preserve size and mtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PreviewStamp {
    pub modified_secs: i64,
    pub modified_nanos: i64,
    pub bytes: u64,
    pub changed_secs: i64,
    pub changed_nanos: i64,
    pub inode: u64,
}

/// Single row or grid tile representing an item in a directory, archive, or search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub extension: String,
    pub location: Location,
    /// File size in bytes. Folders start as `None` until resolved in the background.
    pub size: Option<u64>,
    pub modified_secs: i64,
    pub created_secs: i64,
    pub flags: EntryFlags,
    pub kind: FileKind,
    pub type_label: String,
    /// Stamp of the previewed content (the link target for a symlink), not
    /// the displayed metadata; folder-size updates do not change it.
    pub preview_stamp: PreviewStamp,
}

impl FileEntry {
    #[inline]
    pub fn is_dir(&self) -> bool {
        self.flags.contains(EntryFlags::IS_DIR)
    }

    #[inline]
    pub fn is_hidden(&self) -> bool {
        self.flags.contains(EntryFlags::IS_HIDDEN)
    }

    #[inline]
    pub fn is_symlink(&self) -> bool {
        self.flags.contains(EntryFlags::IS_SYMLINK)
    }

    #[inline]
    pub fn is_size_partial(&self) -> bool {
        self.flags.contains(EntryFlags::SIZE_PARTIAL)
    }
}

/// Display layout mode for a file pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    #[serde(alias = "columns")]
    Columns,
    #[serde(alias = "details", alias = "list")]
    Details,
    #[serde(alias = "grid")]
    Grid,
    #[serde(alias = "compact")]
    Compact,
}

impl ViewMode {
    pub fn for_location(self, location: &Location) -> Self {
        if self == Self::Columns && !matches!(location, Location::Local(_)) {
            Self::Details
        } else {
            self
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Columns => "Columns",
            Self::Details => "Details",
            Self::Grid => "Grid",
            Self::Compact => "Compact",
        }
    }

    pub fn as_toml_str(self) -> &'static str {
        match self {
            Self::Columns => "columns",
            Self::Details => "details",
            Self::Grid => "grid",
            Self::Compact => "compact",
        }
    }
}

/// Active sort column for file listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortColumn {
    #[default]
    Name,
    Modified,
    Type,
    Size,
}

/// Sort specification applied to a pane's entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub column: SortColumn,
    pub descending: bool,
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            column: SortColumn::Name,
            descending: false,
            folders_first: true,
        }
    }
}

impl SortSpec {
    /// Toggles direction when clicking the same column, or switches to a new column.
    pub fn toggle_column(&mut self, column: SortColumn) {
        if self.column == column {
            self.descending = !self.descending;
        } else {
            self.column = column;
            self.descending = matches!(column, SortColumn::Modified | SortColumn::Size);
        }
    }
}

/// Storage device category reported by the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
}

/// Mounted storage volume displayed in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub root_path: PathBuf,
    pub short_name: String,
    pub label: String,
    pub file_system: String,
    pub kind: DriveKind,
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Unmount and Eject can act on it: a block device (they go through udisksctl), not `/`.
    /// Network and FUSE mounts are not.
    pub can_unmount: bool,
}

impl VolumeInfo {
    #[inline]
    pub fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.free_bytes)
    }

    #[inline]
    pub fn used_fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes() as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }

    pub fn display_name(&self) -> String {
        if self.label.is_empty() {
            format!("Local Disk ({})", self.short_name)
        } else {
            format!("{} ({})", self.label, self.short_name)
        }
    }
}

/// Standard OS user folder category for the sidebar Quick Access section; lowercase in
/// `config.toml` (`"desktop"`), like the other lists there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownFolderKind {
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
}

/// Resolved standard OS folder entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownFolder {
    pub kind: KnownFolderKind,
    pub name: String,
    pub path: PathBuf,
}

/// Known extensions (lowercase), with their kind and type label.
const EXTENSION_TYPES: &[(&[&str], FileKind, &str)] = &[
    (&["png"], FileKind::Image, "PNG Image"),
    (&["jpg", "jpeg"], FileKind::Image, "JPEG Image"),
    (&["webp"], FileKind::Image, "WebP Image"),
    (&["gif"], FileKind::Image, "GIF Image"),
    (&["bmp"], FileKind::Image, "BMP Image"),
    (&["svg"], FileKind::Image, "SVG Vector"),
    (&["ico"], FileKind::Image, "Icon File"),
    (
        &["avif", "heic", "tiff", "tif"],
        FileKind::Image,
        "Image File",
    ),
    (
        &["mp4", "mkv", "mov", "avi", "webm", "wmv", "flv"],
        FileKind::Video,
        "Video File",
    ),
    (
        &["mp3", "wav", "flac", "ogg", "m4a", "aac", "opus"],
        FileKind::Audio,
        "Audio File",
    ),
    (&["rs"], FileKind::Code, "Rust Source"),
    (&["toml"], FileKind::Code, "TOML Config"),
    (&["json", "jsonc"], FileKind::Code, "JSON File"),
    (&["yaml", "yml"], FileKind::Code, "YAML File"),
    (&["js", "mjs", "cjs"], FileKind::Code, "JavaScript"),
    (&["ts", "mts"], FileKind::Code, "TypeScript"),
    (&["tsx", "jsx"], FileKind::Code, "React Source"),
    (&["py"], FileKind::Code, "Python Script"),
    (&["c", "h"], FileKind::Code, "C Source"),
    (&["cpp", "cc", "cxx", "hpp"], FileKind::Code, "C++ Source"),
    (&["cs"], FileKind::Code, "C# Source"),
    (&["go"], FileKind::Code, "Go Source"),
    (&["java"], FileKind::Code, "Java Source"),
    (&["html", "htm"], FileKind::Code, "HTML Document"),
    (&["css", "scss"], FileKind::Code, "Stylesheet"),
    (&["sql"], FileKind::Code, "SQL Script"),
    (
        &["sh", "bash", "zsh", "ps1", "bat", "cmd"],
        FileKind::Code,
        "Shell Script",
    ),
    (
        &["xml", "ini", "cfg", "conf", "env"],
        FileKind::Code,
        "Config File",
    ),
    (
        &["lua", "zig", "rb", "php", "swift", "kt"],
        FileKind::Code,
        "Source Code",
    ),
    (&["md", "markdown"], FileKind::Document, "Markdown"),
    (&["txt", "log", "csv"], FileKind::Document, "Text Document"),
    (&["pdf"], FileKind::Document, "PDF Document"),
    (&["doc", "docx"], FileKind::Document, "Word Document"),
    (&["xls", "xlsx"], FileKind::Document, "Spreadsheet"),
    (&["ppt", "pptx"], FileKind::Document, "Presentation"),
    (&["zip"], FileKind::Archive, "ZIP Archive"),
    (&["7z"], FileKind::Archive, "7-Zip Archive"),
    (
        &["tar", "gz", "tgz", "bz2", "xz", "zst"],
        FileKind::Archive,
        "TAR Archive",
    ),
    (&["rar"], FileKind::Archive, "RAR Archive"),
    (&["iso"], FileKind::Archive, "Disk Image"),
    (&["exe"], FileKind::Executable, "Application"),
    (&["msi", "msix"], FileKind::Executable, "Installer"),
    (&["dll", "sys"], FileKind::Executable, "System Library"),
    (&["lnk"], FileKind::Symlink, "Shortcut"),
];

/// Classifies a lowercase file extension into a semantic `FileKind` and human-readable type label.
pub fn classify_extension(ext: &str, is_dir: bool, is_symlink: bool) -> (FileKind, String) {
    if is_dir {
        let label = if is_symlink {
            "Folder Link"
        } else {
            "File Folder"
        };
        return (FileKind::Folder, label.to_string());
    }
    let lower = ext.to_ascii_lowercase();
    let known = EXTENSION_TYPES
        .iter()
        .find(|(exts, _, _)| exts.contains(&lower.as_str()));
    let (kind, label) = match known {
        Some(&(_, kind, label)) => (kind, label.to_string()),
        None if lower.is_empty() => (FileKind::Other, "File".to_string()),
        None => (
            FileKind::Other,
            format!("{} File", lower.to_ascii_uppercase()),
        ),
    };
    if is_symlink && kind == FileKind::Other {
        (FileKind::Symlink, label)
    } else {
        (kind, label)
    }
}

/// `text` as the quick filter matches it: lowercased, with accents removed as the name
/// sort removes them (`Été` → `ete`).
pub fn match_key(text: &str) -> String {
    let mut key = String::with_capacity(text.len());
    write_match_key(text, &mut key);
    key
}

/// Reuse the same buffer for successive names in a quick-filter pass.
pub(crate) fn write_match_key(text: &str, key: &mut String) {
    key.clear();
    if text.is_ascii() {
        key.push_str(text);
        key.make_ascii_lowercase();
    } else {
        key.extend(folded_chars(text));
    }
}

fn folded_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
}

/// The name as sorting sees it: accents removed and letters lowercased (`Été` → `ete`), so
/// accented names sort with their base letter. ASCII names stay as they are, without
/// allocating; the natural comparison already ignores ASCII case.
fn name_sort_key(name: &str) -> std::borrow::Cow<'_, str> {
    if name.is_ascii() {
        std::borrow::Cow::Borrowed(name)
    } else {
        std::borrow::Cow::Owned(match_key(name))
    }
}

/// Name order: natural (`file2` < `file10`), case- and accent-insensitive; names equal after
/// folding (`Été`, `ete`) are ordered by their exact text, so the order is stable.
pub fn cmp_names(a: &str, b: &str) -> Ordering {
    // Filtered results can contain the same name in many different folders.
    if a == b {
        return Ordering::Equal;
    }
    compare_name_keys(a, b, &name_sort_key(a), &name_sort_key(b))
}

fn compare_name_keys(a: &str, b: &str, key_a: &str, key_b: &str) -> Ordering {
    natural_cmp_ignore_ascii_case(key_a, key_b)
        .then_with(|| natural_cmp_ignore_ascii_case(a, b))
        .then_with(|| a.cmp(b))
}

/// Natural case-insensitive comparison (`file2.txt` < `file10.txt`).
pub fn natural_cmp_ignore_ascii_case(a: &str, b: &str) -> Ordering {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < ab.len() && j < bb.len() {
        let (ca, cb) = (ab[i], bb[j]);
        let cmp = if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let (end_a, end_b) = (digit_run_end(ab, i), digit_run_end(bb, j));
            let cmp = cmp_numbers(&ab[i..end_a], &bb[j..end_b]);
            (i, j) = (end_a, end_b);
            cmp
        } else {
            (i, j) = (i + 1, j + 1);
            ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase())
        };
        if cmp != Ordering::Equal {
            return cmp;
        }
    }
    ab.len().cmp(&bb.len())
}

/// Where the run of ASCII digits starting at `start` ends.
fn digit_run_end(bytes: &[u8], start: usize) -> usize {
    start
        + bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
}

/// Two runs of digits by value, then the one with fewer leading zeros first.
fn cmp_numbers(a: &[u8], b: &[u8]) -> Ordering {
    let (trimmed_a, trimmed_b) = (trim_leading_zeros(a), trim_leading_zeros(b));
    trimmed_a
        .len()
        .cmp(&trimmed_b.len())
        .then_with(|| trimmed_a.cmp(trimmed_b))
        .then_with(|| a.len().cmp(&b.len()))
}

fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let first_non_zero = digits
        .iter()
        .position(|&b| b != b'0')
        .unwrap_or(digits.len().saturating_sub(1));
    &digits[first_non_zero..]
}

/// Zero-allocation ASCII case-insensitive string comparator for fast sorting of 100k+ rows.
#[inline]
pub fn cmp_ignore_ascii_case(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    for (&ca, &cb) in ab.iter().zip(bb.iter()) {
        let la = ca.to_ascii_lowercase();
        let lb = cb.to_ascii_lowercase();
        if la != lb {
            return la.cmp(&lb);
        }
    }
    ab.len().cmp(&bb.len())
}

/// Sorts file entries in place according to `spec`.
///
/// When sorting by `SortColumn::Modified`, folders and files are ordered strictly chronologically
/// together so newly created/downloaded files are never buried beneath older folders.
pub fn sort_entries(entries: &mut [FileEntry], spec: SortSpec) {
    let keys: Vec<_> = entries.iter().map(|e| name_sort_key(&e.name)).collect();
    let mut order: Vec<_> = (0..entries.len()).collect();
    order.sort_by(|&i, &j| {
        let (a, b) = (&entries[i], &entries[j]);
        if spec.folders_first && spec.column != SortColumn::Modified && a.is_dir() != b.is_dir() {
            return b.is_dir().cmp(&a.is_dir());
        }
        let names = || compare_name_keys(&a.name, &b.name, &keys[i], &keys[j]);
        let primary = match spec.column {
            SortColumn::Name => names(),
            SortColumn::Modified => a.modified_secs.cmp(&b.modified_secs),
            SortColumn::Type => cmp_ignore_ascii_case(&a.type_label, &b.type_label),
            SortColumn::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
        };
        let ordered = if spec.descending {
            primary.reverse()
        } else {
            primary
        };
        if spec.column == SortColumn::Name {
            ordered
        } else {
            ordered.then_with(names)
        }
    });
    apply_order(entries, &mut order);
}

/// Follow each cycle of source indices, marking settled positions as fixed points.
fn apply_order(entries: &mut [FileEntry], order: &mut [usize]) {
    for start in 0..order.len() {
        let mut dest = start;
        while order[dest] != start {
            let source = order[dest];
            entries.swap(dest, source);
            order[dest] = dest;
            dest = source;
        }
        order[dest] = dest;
    }
}

/// The longest name Linux file systems take, in bytes (`NAME_MAX`).
const NAME_MAX: usize = 255;

/// True when `target` reaches the very entry `source` names only because the filesystem ignores
/// case (`a.txt` -> `A.txt` on vfat or exfat): the same inode, and no entry in the folder is
/// spelled exactly as `target`. A hard link to `source` is an entry of its own, so it is not.
pub fn is_case_alias(source: &Path, target: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(a), Ok(b)) = (source.symlink_metadata(), target.symlink_metadata()) else {
        return false;
    };
    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
        return false;
    };
    // A folder that cannot be listed counts the target as taken.
    (a.dev(), a.ino()) == (b.dev(), b.ino())
        && std::fs::read_dir(parent)
            .is_ok_and(|mut entries| !entries.any(|e| e.is_ok_and(|e| e.file_name() == name)))
}

/// Claim a free destination in the rename itself. Never retry a failed claim with rename(2).
pub fn rename_no_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE)?;
    Ok(())
}

/// On a case-insensitive volume a case-only rename must first vacate the shared name.
pub fn rename_entry(source: &Path, target: &Path) -> std::io::Result<()> {
    match rename_no_replace(source, target) {
        Err(err)
            if err.kind() == std::io::ErrorKind::AlreadyExists && is_case_alias(source, target) => {
        }
        result => return result,
    }
    let staged = source.with_file_name(format!(
        ".file_manager_ren_{}",
        uuid::Uuid::new_v4().simple()
    ));
    rename_no_replace(source, &staged)?;
    if let Err(error) = rename_no_replace(&staged, target) {
        if let Err(restore) = rename_no_replace(&staged, source) {
            return Err(std::io::Error::other(format!(
                "{error}; could not restore \"{}\" from \"{}\": {restore}",
                source.display(),
                staged.display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

/// Checks a new file or folder name and returns it without surrounding spaces: not empty, not
/// `.` or `..`, no `/` or control characters, at most 255 bytes.
pub fn validate_entry_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("Name cannot be empty or relative.".to_string());
    }
    if trimmed.chars().any(|c| c == '/' || c.is_control()) {
        return Err("Name cannot contain \"/\" or control characters.".to_string());
    }
    if trimmed.len() > NAME_MAX {
        return Err(format!(
            "Name is {} bytes long; the most is {NAME_MAX}.",
            trimmed.len()
        ));
    }
    Ok(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_filenames() {
        assert!(validate_entry_name("").is_err());
        assert!(validate_entry_name("..").is_err());
        assert!(validate_entry_name("bad/name").is_err());
        assert!(validate_entry_name("tab\tname").is_err());
        assert_eq!(validate_entry_name("a: b?*.txt").unwrap(), "a: b?*.txt");
        assert_eq!(validate_entry_name("  Cargo.toml  ").unwrap(), "Cargo.toml");
        // Bytes are counted, not letters: 255 bytes fit (é is 2, € is 3), 258 do not.
        assert!(validate_entry_name(&"é€".repeat(51)).is_ok());
        assert_eq!(
            validate_entry_name(&"€".repeat(86)),
            Err("Name is 258 bytes long; the most is 255.".to_string())
        );
    }

    fn dummy_entry(name: &str, is_dir: bool, size: Option<u64>, mtime: i64) -> FileEntry {
        let ext = if is_dir {
            String::new()
        } else {
            name.rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default()
        };
        let (kind, type_label) = classify_extension(&ext, is_dir, false);
        FileEntry {
            name: name.to_string(),
            extension: ext,
            location: Location::local(format!("/data/{name}")),
            size,
            modified_secs: mtime,
            created_secs: mtime,
            flags: if is_dir {
                EntryFlags::IS_DIR
            } else {
                EntryFlags::empty()
            },
            kind,
            type_label,
            preview_stamp: Default::default(),
        }
    }

    #[test]
    fn natural_sort_places_folders_first_and_orders_numbers() {
        let mut items = vec![
            dummy_entry("file10.txt", false, Some(10), 100),
            dummy_entry("file2.txt", false, Some(20), 200),
            dummy_entry("Zeta", true, None, 50),
            dummy_entry("alpha", true, None, 60),
        ];

        sort_entries(&mut items, SortSpec::default());
        let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "Zeta", "file2.txt", "file10.txt"]);
    }

    #[test]
    fn sorts_by_size_descending() {
        let mut items = vec![
            dummy_entry("small.bin", false, Some(100), 1),
            dummy_entry("huge.bin", false, Some(9999), 2),
            dummy_entry("folder", true, None, 3),
        ];
        let mut spec = SortSpec::default();
        spec.toggle_column(SortColumn::Size);
        assert!(spec.descending);

        sort_entries(&mut items, spec);
        let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["folder", "huge.bin", "small.bin"]);
    }

    #[test]
    fn sorts_by_date_modified_chronologically_across_folders_and_files() {
        let mut items = vec![
            dummy_entry("old_folder", true, None, 100),
            dummy_entry("newest_file.zip", false, Some(50), 500),
            dummy_entry("mid_folder", true, None, 300),
            dummy_entry("oldest_file.txt", false, Some(10), 50),
        ];
        let mut spec = SortSpec::default();
        spec.toggle_column(SortColumn::Modified);
        assert!(spec.descending);

        sort_entries(&mut items, spec);
        let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "newest_file.zip",
                "mid_folder",
                "old_folder",
                "oldest_file.txt"
            ]
        );

        // Ascending mixes oldest first too.
        spec.toggle_column(SortColumn::Modified);
        assert!(!spec.descending);
        sort_entries(&mut items, spec);
        let asc_names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            asc_names,
            vec![
                "oldest_file.txt",
                "old_folder",
                "mid_folder",
                "newest_file.zip"
            ]
        );
    }

    #[test]
    fn descending_name_sort_keeps_exact_duplicates_in_input_order() {
        let mut items = ["Été", "file2", "ete", "Été", "file02", "ETE"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| dummy_entry(name, false, Some(i as u64), 0))
            .collect::<Vec<_>>();
        let spec = SortSpec {
            descending: true,
            ..SortSpec::default()
        };
        sort_entries(&mut items, spec);
        let order: Vec<_> = items.iter().map(|item| item.size.unwrap()).collect();
        assert_eq!(order, [4, 1, 0, 3, 2, 5]);
    }

    #[test]
    fn descending_metadata_ties_keep_ascending_natural_name_order() {
        for column in [SortColumn::Size, SortColumn::Modified, SortColumn::Type] {
            let mut items = ["É10", "é2", "e02", "E2", "漫画10", "漫画2"]
                .map(|name| dummy_entry(name, false, Some(1), 0));
            sort_entries(
                &mut items,
                SortSpec {
                    column,
                    descending: true,
                    folders_first: false,
                },
            );
            assert_eq!(
                items.map(|e| e.name),
                ["E2", "é2", "e02", "É10", "漫画2", "漫画10"]
            );
        }
    }

    #[test]
    fn accented_names_sort_with_their_base_letter() {
        let mut items = ["zeta", "étude", "alpha", "Été", "ete", "file10", "file2"]
            .map(|name| dummy_entry(name, false, Some(1), 0))
            .to_vec();
        sort_entries(&mut items, SortSpec::default());
        let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["alpha", "ete", "Été", "étude", "file2", "file10", "zeta"]
        );
    }
}
