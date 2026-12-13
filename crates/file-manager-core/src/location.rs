use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Archive folders use normalized paths. File rows also keep a member key because
/// `sub/note.txt` and `sub\note.txt` can have different contents. Sessions save folders.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ArchivePath {
    path: PathBuf,
    #[serde(skip)]
    file_key: Option<Box<[u8]>>,
}

impl ArchivePath {
    /// An archive folder: the normalized path with no byte key.
    pub fn folder(path: impl AsRef<Path>) -> Self {
        Self {
            path: normalize_archive_inner(path),
            file_key: None,
        }
    }

    /// A file row with the key supplied by its archive reader.
    pub fn file(path: impl AsRef<Path>, key: &[u8]) -> Self {
        Self {
            path: normalize_archive_inner(path),
            file_key: Some(key.into()),
        }
    }

    /// The normalized path.
    pub fn as_path(&self) -> &Path {
        &self.path
    }

    /// The archive reader's file key, or `None` for a folder.
    pub fn file_key(&self) -> Option<&[u8]> {
        self.file_key.as_deref()
    }
}

/// Scope for virtual search queries.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchScope {
    /// Search across all indexed local volumes.
    Global,
    /// Search within a specific local directory subtree.
    Folder(PathBuf),
}

/// Unified navigable location across local directories,
/// virtual archive interiors, and search results.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Location {
    /// Native filesystem path.
    Local(PathBuf),
    /// Virtual path inside an archive file (`.zip`, `.7z`, `.tar`).
    Archive {
        archive_path: PathBuf,
        /// Normalized inner path without leading slash, plus the exact stored-name
        /// bytes when this location is a file inside the archive.
        inner_path: ArchivePath,
    },
    /// Virtual search results view.
    Search { query: String, scope: SearchScope },
    /// Built-in Disk Space Analyzer tool view (Tree-Table, GPU Treemap, Top Files, Extensions).
    DiskAnalyzer,
    /// Trash view with item restore and permanent purge.
    Trash,
}

/// Clickable segment displayed in the pane breadcrumb bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreadcrumbSegment {
    pub label: String,
    pub target: Location,
}

impl Location {
    /// Constructs a normalized local location.
    pub fn local(path: impl Into<PathBuf>) -> Self {
        Self::Local(normalize_local_path(path))
    }

    /// The user's home folder; the filesystem root when the platform reports no home.
    pub fn home() -> Self {
        Self::local(
            dirs::home_dir().unwrap_or_else(|| PathBuf::from(std::path::MAIN_SEPARATOR_STR)),
        )
    }

    /// Constructs a normalized archive location.
    pub fn archive(archive_path: impl Into<PathBuf>, inner_path: impl AsRef<Path>) -> Self {
        Self::Archive {
            archive_path: normalize_local_path(archive_path),
            inner_path: ArchivePath::folder(inner_path),
        }
    }

    /// Returns the underlying local path when this location points directly to disk.
    pub fn as_local_path(&self) -> Option<&Path> {
        match self {
            Self::Local(p) => Some(p.as_path()),
            _ => None,
        }
    }

    /// Returns the human-readable path string for the editable address bar.
    pub fn display_path(&self) -> String {
        match self {
            Self::Local(p) => p.to_string_lossy().into_owned(),
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                if inner_path.as_path().as_os_str().is_empty() {
                    archive_path.to_string_lossy().into_owned()
                } else {
                    format!(
                        "{}/{}",
                        archive_path.display(),
                        inner_path.as_path().display()
                    )
                }
            }
            Self::Search { query, scope } => match scope {
                SearchScope::Global => format!("search://{query}"),
                SearchScope::Folder(dir) => format!("search://{}?in={}", query, dir.display()),
            },
            Self::DiskAnalyzer => "Disk Space Analyzer".to_string(),
            Self::Trash => "Trash".to_string(),
        }
    }

    /// Returns a concise label suitable for a browser tab title.
    pub fn tab_title(&self) -> String {
        self.tab_title_with_home(dirs::home_dir().as_deref())
    }

    /// The tab title: a local folder's last breadcrumb, so the home folder reads "Home" as in
    /// the path bar.
    fn tab_title_with_home(&self, home: Option<&Path>) -> String {
        match self {
            Self::Local(path) if home == Some(path.as_path()) => "Home".to_string(),
            Self::Local(path) => {
                if let Some(name) = path.file_name() {
                    return name.to_string_lossy().into_owned();
                }
                local_breadcrumbs(path, home)
                    .pop()
                    .map_or_else(|| path.to_string_lossy().into_owned(), |crumb| crumb.label)
            }
            Self::Archive {
                archive_path,
                inner_path,
            } => inner_path
                .as_path()
                .iter()
                .next_back()
                .or_else(|| archive_path.file_name())
                .map_or_else(
                    || "Archive".to_string(),
                    |name| name.to_string_lossy().into_owned(),
                ),
            Self::Search { query, .. } => {
                if query.trim().is_empty() {
                    "Search".to_string()
                } else {
                    format!("Search: {}", query.trim())
                }
            }
            Self::DiskAnalyzer => "Disk Space Analyzer".to_string(),
            Self::Trash => "Trash".to_string(),
        }
    }

    /// The item to highlight after going up. An archive root is a local file in its parent.
    pub(crate) fn item_in_parent(&self) -> Option<Self> {
        match self {
            Self::Archive {
                archive_path,
                inner_path,
            } if inner_path.as_path().as_os_str().is_empty() => Some(Self::local(archive_path)),
            Self::Local(_) | Self::Archive { .. } => Some(self.clone()),
            _ => None,
        }
    }

    /// Computes the parent location when navigating "Up" (`Alt+Up`).
    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Local(path) => path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty() && parent != path)
                .map(Self::local),
            Self::Archive {
                archive_path,
                inner_path,
            } => match inner_path.as_path().parent() {
                Some(parent) => Some(Self::archive(archive_path, parent)),
                None => archive_path.parent().map(Self::local),
            },
            Self::Search { scope, .. } => match scope {
                SearchScope::Global => Some(Self::home()),
                SearchScope::Folder(dir) => Some(Self::local(dir)),
            },
            Self::Trash => Some(Self::home()),
            // The analyzer is a tab of its own (user decision 2026-12-11): Up never leaves it.
            Self::DiskAnalyzer => None,
        }
    }

    /// Builds clickable breadcrumb segments for the address bar.
    pub fn breadcrumbs(&self) -> Vec<BreadcrumbSegment> {
        self.breadcrumbs_with_home(dirs::home_dir().as_deref())
    }

    /// Breadcrumb segments where a path inside `home` starts at a "Home" crumb for that
    /// directory (`Home > Downloads`); other paths start at their root (`/ > mnt`).
    fn breadcrumbs_with_home(&self, home: Option<&Path>) -> Vec<BreadcrumbSegment> {
        match self {
            Self::Local(path) => local_breadcrumbs(path, home),
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                let mut out = local_breadcrumbs(archive_path, home);
                if let Some(last) = out.last_mut() {
                    last.target = Self::archive(archive_path.clone(), "");
                }
                let mut acc = PathBuf::new();
                for part in inner_path.as_path().iter() {
                    acc.push(part);
                    out.push(BreadcrumbSegment {
                        label: part.to_string_lossy().into_owned(),
                        target: Self::archive(archive_path.clone(), &acc),
                    });
                }
                out
            }
            Self::Search { query, .. } => vec![BreadcrumbSegment {
                label: format!("Search: {query}"),
                target: self.clone(),
            }],
            Self::DiskAnalyzer | Self::Trash => vec![BreadcrumbSegment {
                label: self.display_path(),
                target: self.clone(),
            }],
        }
    }

    /// Parses user-entered text from the editable address bar into a `Location`.
    /// Supports `Home`, `Trash`, `~` and absolute paths, and paths relative to `current` (the
    /// folder shown), as `cd` does; `.` and `..` are resolved in the text. `None` for empty
    /// text, or a relative path with no `current`.
    pub fn parse_user_input(raw: &str, current: Option<&Path>) -> Option<Self> {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.eq_ignore_ascii_case("home") {
            return Some(Self::home());
        }
        if trimmed.eq_ignore_ascii_case("trash") || trimmed.eq_ignore_ascii_case("trash://") {
            return Some(Self::Trash);
        }
        let path = expand_home(trimmed);
        let absolute = if path.is_absolute() {
            path
        } else {
            current?.join(path)
        };
        Some(Self::local(resolve_dots(&absolute)))
    }
}

/// `path` with its `.` and `..` parts resolved in the text (`..` at the root stays at the root).
pub(crate) fn resolve_dots(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Normalizes a filesystem path by removing redundant trailing separators (except the root).
/// Works on the raw bytes, so names that are not valid UTF-8 keep their exact bytes.
pub fn normalize_local_path(path: impl Into<PathBuf>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let mut raw = path.into().into_os_string().into_vec();
    while raw.len() > 1 && raw.last() == Some(&b'/') {
        raw.pop();
    }
    std::ffi::OsString::from_vec(raw).into()
}

/// Normalizes an archive inner path: splits on `/` and `\`, skips empty and `.` parts, and
/// preserves `..` and every other byte, including names that are not valid UTF-8.
pub fn normalize_archive_inner(inner: impl AsRef<Path>) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    let raw = inner.as_ref().as_os_str().as_bytes();
    let mut out = PathBuf::new();
    for part in raw.split(|&b| b == b'/' || b == b'\\') {
        if part.is_empty() || part == b"." {
            continue;
        }
        out.push(std::ffi::OsStr::from_bytes(part));
    }
    out
}

/// Breadcrumbs of a local directory: "Home" plus the folders below it when `path` is inside
/// `home`, otherwise one crumb per component from the root.
fn local_breadcrumbs(path: &Path, home: Option<&Path>) -> Vec<BreadcrumbSegment> {
    let mut out = Vec::new();
    let (mut acc, rest) = match home.and_then(|home| Some((home, path.strip_prefix(home).ok()?))) {
        Some((home, rest)) => {
            out.push(BreadcrumbSegment {
                label: "Home".to_string(),
                target: Location::local(home),
            });
            (home.to_path_buf(), rest)
        }
        None => (PathBuf::new(), path),
    };
    for comp in rest.components() {
        let label = match comp {
            Component::RootDir if out.is_empty() => "/".to_string(),
            Component::Normal(part) => part.to_string_lossy().into_owned(),
            Component::RootDir => {
                acc.push(comp.as_os_str());
                continue;
            }
            Component::Prefix(_) | Component::CurDir | Component::ParentDir => continue,
        };
        acc.push(comp.as_os_str());
        out.push(BreadcrumbSegment {
            label,
            target: Location::local(&acc),
        });
    }
    out
}

fn expand_home(input: &str) -> PathBuf {
    if (input == "~" || input.starts_with("~/"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(input[1..].trim_start_matches('/'));
    }
    PathBuf::from(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizing_keeps_bytes_that_are_not_utf8() {
        use std::os::unix::ffi::OsStrExt;
        let raw = std::ffi::OsStr::from_bytes(b"/tmp/bad\xffname//");
        let normalized = normalize_local_path(Path::new(raw));
        assert_eq!(normalized.as_os_str().as_bytes(), b"/tmp/bad\xffname");
        assert_eq!(normalize_local_path(Path::new("///")), PathBuf::from("/"));
        assert_eq!(
            normalize_local_path(Path::new("rel/dir/")),
            PathBuf::from("rel/dir")
        );
    }

    #[test]
    fn normalizes_trailing_separators_and_root() {
        assert_eq!(
            normalize_local_path(Path::new("/home/demo/Projects/")),
            PathBuf::from("/home/demo/Projects")
        );
        assert_eq!(normalize_local_path(Path::new("/")), PathBuf::from("/"));
        assert_eq!(normalize_local_path("///").as_os_str(), "/");
        assert_eq!(normalize_local_path("").as_os_str(), "");
        assert_eq!(normalize_local_path("a//b///").as_os_str(), "a//b");
    }

    #[test]
    fn builds_breadcrumbs_and_parents() {
        let loc = Location::local("/home/demo/Projects/File Manager");
        assert_eq!(loc.tab_title(), "File Manager");
        let home = Some(Path::new("/home/demo"));
        assert_eq!(
            Location::local("/home/demo").tab_title_with_home(home),
            "Home"
        );
        assert_eq!(loc.tab_title_with_home(home), "File Manager");
        assert_eq!(Location::local("/").tab_title_with_home(home), "/");

        assert_eq!(loc.parent(), Some(Location::local("/home/demo/Projects")));
        assert_eq!(Location::local("/").parent(), None);
        assert_eq!(Location::Trash.parent(), Some(Location::home()));
        assert_eq!(Location::DiskAnalyzer.parent(), None);
    }

    #[test]
    fn breadcrumbs_start_at_home_inside_the_home_directory() {
        let home = Some(Path::new("/home/osso"));
        let labels = |loc: &Location| -> Vec<String> {
            loc.breadcrumbs_with_home(home)
                .into_iter()
                .map(|c| c.label)
                .collect()
        };

        let downloads = Location::local("/home/osso/Downloads").breadcrumbs_with_home(home);
        assert_eq!(
            downloads,
            [
                BreadcrumbSegment {
                    label: "Home".into(),
                    target: Location::local("/home/osso"),
                },
                BreadcrumbSegment {
                    label: "Downloads".into(),
                    target: Location::local("/home/osso/Downloads"),
                },
            ]
        );
        assert_eq!(labels(&Location::local("/home/osso")), ["Home"]);
        assert_eq!(
            labels(&Location::local("/home/osso/.local/state")),
            ["Home", ".local", "state"]
        );
        // Outside home: the absolute path from the root, without a Home crumb.
        let mnt = Location::local("/mnt/data").breadcrumbs_with_home(home);
        assert_eq!(
            mnt.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["/", "mnt", "data"]
        );
        assert_eq!(mnt[0].target, Location::local("/"));
        assert_eq!(
            labels(&Location::local("/home/ossox")),
            ["/", "home", "ossox"]
        );
        assert_eq!(labels(&Location::local("/")), ["/"]);
        // Archives continue the path of the archive file; virtual views have one crumb.
        let arch = Location::archive("/home/osso/a.zip", "src/ui").breadcrumbs_with_home(home);
        assert_eq!(
            arch.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["Home", "a.zip", "src", "ui"]
        );
        assert_eq!(arch[1].target, Location::archive("/home/osso/a.zip", ""));
        assert_eq!(labels(&Location::Trash), ["Trash"]);
    }

    #[test]
    fn normalizes_archive_locations_and_parents() {
        let (archive_file, parent_dir) = ("/tmp/bundle.zip", "/tmp");

        let arch = Location::archive(archive_file, r"\src\ui\mod.rs\");
        assert_eq!(arch.tab_title(), "mod.rs");
        assert_eq!(
            arch.parent(),
            Some(Location::archive(archive_file, "src/ui"))
        );
        let root_arch = Location::archive(archive_file, "");
        assert_eq!(root_arch.parent(), Some(Location::local(parent_dir)));
    }

    #[test]
    fn archive_inner_paths_keep_non_utf8_bytes_distinct() {
        use std::os::unix::ffi::OsStrExt;
        fn inner(raw: &[u8]) -> &Path {
            Path::new(std::ffi::OsStr::from_bytes(raw))
        }
        let normalized = normalize_archive_inner(inner(b"\\a\\b\xff//./../c\\"));
        assert_eq!(normalized.as_os_str().as_bytes(), b"a/b\xff/../c");

        let archive_file = inner(b"/tmp/pack-\xff.tar");
        let root = Location::archive(archive_file, "");
        assert_eq!(root.tab_title(), "pack-�.tar");
        assert_eq!(root.item_in_parent(), Some(Location::local(archive_file)));
        // Parent and breadcrumb targets stay byte-exact; labels and the tab title are lossy.
        let child = Location::archive(archive_file, inner(b"dir-\x81/note-\x80.txt"));
        assert_eq!(
            child.parent(),
            Some(Location::archive(archive_file, inner(b"dir-\x81")))
        );
        assert_eq!(child.tab_title(), "note-�.txt");
        let crumbs = child.breadcrumbs_with_home(Some(Path::new("/tmp")));
        assert_eq!(
            crumbs.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["Home", "pack-�.tar", "dir-�", "note-�.txt"]
        );
        assert_eq!(
            crumbs[2].target,
            Location::archive(archive_file, inner(b"dir-\x81"))
        );
        assert_eq!(crumbs[3].target, child);
        assert_eq!(child.display_path(), "/tmp/pack-�.tar/dir-�/note-�.txt");
    }

    #[test]
    fn parses_user_address_bar_input() {
        let parse = |raw| Location::parse_user_input(raw, None);
        assert_eq!(parse("Home"), Some(Location::home()));
        assert_eq!(
            parse("~/Downloads/"),
            Some(Location::local(dirs::home_dir().unwrap().join("Downloads")))
        );
        assert_eq!(parse("   "), None);
    }

    /// A relative path was taken from the process's start folder and kept relative, so the file
    /// picker could return `sub/file.txt`.
    #[test]
    fn a_relative_address_is_read_from_the_folder_shown() {
        let parse = |raw, current| Location::parse_user_input(raw, current);
        let shown = Some(Path::new("/tmp/a/b"));
        assert_eq!(parse("sub", shown), Some(Location::local("/tmp/a/b/sub")));
        assert_eq!(
            parse("../x/./y/", shown),
            Some(Location::local("/tmp/a/x/y"))
        );
        assert_eq!(parse("/c/../d", shown), Some(Location::local("/d")));
        assert_eq!(parse("/../..", shown), Some(Location::local("/")));
        assert_eq!(parse("sub", None), None);
    }

    #[test]
    fn an_archive_selection_survives_a_reordered_reload_when_displayed_paths_match() {
        use crate::entry::{EntryFlags, FileEntry, FileKind, ViewMode};
        use crate::workspace_model::PaneModel;

        let entry = |key: &[u8]| FileEntry {
            name: "note.txt".into(),
            extension: String::new(),
            location: Location::Archive {
                archive_path: "/tmp/pack.zip".into(),
                inner_path: ArchivePath::file(r"sub\note.txt", key),
            },
            size: Some(1),
            modified_secs: 0,
            created_secs: 0,
            flags: EntryFlags::empty(),
            kind: FileKind::Other,
            type_label: "File".into(),
            preview_stamp: Default::default(),
        };
        let (first, second) = (entry(b"sub\\note.txt"), entry(b"sub/note.txt"));
        assert_eq!(
            first.location.display_path(),
            second.location.display_path()
        );

        let parent = Location::archive("/tmp/pack.zip", "sub");
        let mut pane = PaneModel::new(parent, ViewMode::Details, false);
        pane.set_presorted_entries(vec![first.clone(), second.clone()]);
        pane.selection.select_only(1);
        pane.set_presorted_entries(vec![second.clone(), first]);
        assert_eq!(pane.selected_entries(), [&second]);
        assert_eq!(pane.selection.cursor, Some(0));
    }
}
