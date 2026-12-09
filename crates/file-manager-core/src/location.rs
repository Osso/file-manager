use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Scope for virtual search queries.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchScope {
    /// Search across all indexed local volumes.
    Global,
    /// Search within a specific local directory subtree.
    Folder(PathBuf),
}

/// Unified navigable location across local directories, Home dashboard,
/// virtual archive interiors, and search results.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Location {
    /// "This PC" / Home overview showing quick access, pinned folders, and drives.
    #[default]
    Home,
    /// Native filesystem path (local drive, UNC share, or WSL path).
    Local(PathBuf),
    /// Virtual path inside an archive file (`.zip`, `.7z`, `.tar`).
    Archive {
        archive_path: PathBuf,
        /// Forward-slash normalized inner path without leading slash.
        inner_path: String,
    },
    /// Virtual search results view.
    Search { query: String, scope: SearchScope },
    /// Built-in Disk Space Analyzer tool view (Tree-Table, GPU Treemap, Top Files, Extensions).
    DiskAnalyzer,
    /// Native OS Trash / Recycle Bin view with item restore and permanent purge.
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
        Self::Local(normalize_local_path(&path.into()))
    }

    /// Constructs a normalized archive location.
    pub fn archive(archive_path: impl Into<PathBuf>, inner_path: impl AsRef<str>) -> Self {
        Self::Archive {
            archive_path: normalize_local_path(&archive_path.into()),
            inner_path: normalize_archive_inner(inner_path.as_ref()),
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
            Self::Home => "Home".to_string(),
            Self::Local(p) => p.to_string_lossy().into_owned(),
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                if inner_path.is_empty() {
                    archive_path.to_string_lossy().into_owned()
                } else if cfg!(target_os = "windows") {
                    format!(
                        "{}\\{}",
                        archive_path.display(),
                        inner_path.replace('/', "\\")
                    )
                } else {
                    format!("{}/{}", archive_path.display(), inner_path)
                }
            }
            Self::Search { query, scope } => match scope {
                SearchScope::Global => format!("search://{query}"),
                SearchScope::Folder(dir) => format!("search://{}?in={}", query, dir.display()),
            },
            Self::DiskAnalyzer => "Disk Space Analyzer".to_string(),
            Self::Trash => {
                if cfg!(target_os = "windows") {
                    "Recycle Bin".to_string()
                } else {
                    "Trash".to_string()
                }
            }
        }
    }

    /// Returns a concise label suitable for a browser tab title.
    pub fn tab_title(&self) -> String {
        match self {
            Self::Home => "Home".to_string(),
            Self::Local(path) => {
                if let Some(name) = path.file_name().and_then(|n| n.to_str())
                    && !name.is_empty()
                {
                    return name.to_string();
                }
                let raw = path.to_string_lossy();
                let trimmed = raw.trim_end_matches(['\\', '/']);
                if trimmed.is_empty() {
                    raw.into_owned()
                } else {
                    trimmed.to_string()
                }
            }
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                if let Some(last) = inner_path.rsplit('/').next()
                    && !last.is_empty()
                {
                    return last.to_string();
                }
                archive_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Archive")
                    .to_string()
            }
            Self::Search { query, .. } => {
                if query.trim().is_empty() {
                    "Search".to_string()
                } else {
                    format!("Search: {}", query.trim())
                }
            }
            Self::DiskAnalyzer => "Disk Space Analyzer".to_string(),
            Self::Trash => {
                if cfg!(target_os = "windows") {
                    "Recycle Bin".to_string()
                } else {
                    "Trash".to_string()
                }
            }
        }
    }

    /// Computes the parent location when navigating "Up" (`Alt+Up`).
    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Home => None,
            Self::Local(path) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                    && parent != path
                {
                    return Some(Self::local(parent));
                }
                Some(Self::Home)
            }
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                if inner_path.is_empty() {
                    archive_path.parent().map(Self::local).or(Some(Self::Home))
                } else if let Some((head, _)) = inner_path.rsplit_once('/') {
                    Some(Self::archive(archive_path.clone(), head))
                } else {
                    Some(Self::archive(archive_path.clone(), ""))
                }
            }
            Self::Search { scope, .. } => match scope {
                SearchScope::Global => Some(Self::Home),
                SearchScope::Folder(dir) => Some(Self::local(dir)),
            },
            Self::DiskAnalyzer => Some(Self::Home),
            Self::Trash => Some(Self::Home),
        }
    }

    /// Builds clickable breadcrumb segments for the address bar.
    pub fn breadcrumbs(&self) -> Vec<BreadcrumbSegment> {
        self.breadcrumbs_with_home(dirs::home_dir().as_deref())
    }

    /// Breadcrumb segments where a path inside `home` starts at a "Home" crumb for that
    /// directory (`Home > Downloads`); other paths start at their root (`/ > mnt`).
    fn breadcrumbs_with_home(&self, home: Option<&Path>) -> Vec<BreadcrumbSegment> {
        let dashboard = BreadcrumbSegment {
            label: "Home".to_string(),
            target: Self::Home,
        };
        match self {
            Self::Home => vec![dashboard],
            Self::Local(path) => local_breadcrumbs(path, home),
            Self::Archive {
                archive_path,
                inner_path,
            } => {
                let mut out = local_breadcrumbs(archive_path, home);
                if let Some(last) = out.last_mut() {
                    last.target = Self::archive(archive_path.clone(), "");
                }
                let mut acc = String::new();
                for part in inner_path.split('/').filter(|s| !s.is_empty()) {
                    if !acc.is_empty() {
                        acc.push('/');
                    }
                    acc.push_str(part);
                    out.push(BreadcrumbSegment {
                        label: part.to_string(),
                        target: Self::archive(archive_path.clone(), &acc),
                    });
                }
                out
            }
            Self::Search { query, .. } => vec![
                dashboard,
                BreadcrumbSegment {
                    label: format!("Search: {query}"),
                    target: self.clone(),
                },
            ],
            Self::DiskAnalyzer | Self::Trash => vec![
                dashboard,
                BreadcrumbSegment {
                    label: self.display_path(),
                    target: self.clone(),
                },
            ],
        }
    }

    /// Parses user-entered text from the editable address bar into a `Location`.
    /// Supports `Home`, `This PC`, environment variables (`%USERPROFILE%`, `~`),
    /// bare drive letters (`C:`), and standard local/UNC paths.
    pub fn parse_user_input(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.eq_ignore_ascii_case("home") || trimmed.eq_ignore_ascii_case("this pc") {
            return Some(Self::Home);
        }
        if trimmed.eq_ignore_ascii_case("trash")
            || trimmed.eq_ignore_ascii_case("trash://")
            || trimmed.eq_ignore_ascii_case("recycle bin")
        {
            return Some(Self::Trash);
        }
        let expanded = expand_path_shortcuts(trimmed);
        if expanded.len() == 2 && expanded.as_bytes()[1] == b':' {
            return Some(Self::local(format!("{expanded}\\")));
        }
        Some(Self::local(expanded))
    }
}

/// Normalizes a filesystem path by removing redundant trailing separators (except drive roots).
pub fn normalize_local_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    #[cfg(target_os = "windows")]
    let raw = raw.replace('/', "\\");

    // Preserve drive roots such as `C:\` and UNC prefixes.
    let bytes = raw.as_bytes();
    if bytes.len() == 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        return PathBuf::from(format!("{drive}:\\"));
    }
    if bytes.len() == 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        return PathBuf::from(format!("{drive}:\\"));
    }

    let trimmed = if raw.starts_with(r"\\") {
        let rest = raw.trim_end_matches('\\');
        if rest.len() <= 2 {
            raw.to_string()
        } else {
            rest.to_string()
        }
    } else if raw.len() > 1 {
        let s = raw.trim_end_matches(['\\', '/']).to_string();
        if s.is_empty() && raw.starts_with('/') {
            "/".to_string()
        } else {
            s
        }
    } else {
        raw.to_string()
    };

    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        let drive = (trimmed.as_bytes()[0] as char).to_ascii_uppercase();
        return PathBuf::from(format!("{drive}:\\"));
    }

    // Uppercase Windows drive letter for consistent cache keys and display.
    let mut chars = trimmed.chars();
    if let (Some(first), Some(':')) = (chars.next(), chars.next())
        && first.is_ascii_alphabetic()
    {
        let mut normalized = String::with_capacity(trimmed.len());
        normalized.push(first.to_ascii_uppercase());
        normalized.push(':');
        normalized.push_str(chars.as_str());
        return PathBuf::from(normalized);
    }

    PathBuf::from(trimmed)
}

/// Normalizes an archive inner path to use `/` separators with no leading/trailing slash.
pub fn normalize_archive_inner(inner: &str) -> String {
    inner
        .replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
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
        match comp {
            Component::Prefix(prefix) => {
                acc.push(prefix.as_os_str());
                let mut target = acc.clone();
                target.push(std::path::MAIN_SEPARATOR_STR);
                out.push(BreadcrumbSegment {
                    label: prefix
                        .as_os_str()
                        .to_string_lossy()
                        .trim_end_matches(['\\', '/'])
                        .to_string(),
                    target: Location::local(target),
                });
            }
            Component::RootDir => {
                acc.push(comp.as_os_str());
                if out.is_empty() {
                    out.push(BreadcrumbSegment {
                        label: "/".to_string(),
                        target: Location::local(&acc),
                    });
                }
            }
            Component::Normal(part) => {
                acc.push(part);
                out.push(BreadcrumbSegment {
                    label: part.to_string_lossy().into_owned(),
                    target: Location::local(&acc),
                });
            }
            Component::CurDir | Component::ParentDir => {}
        }
    }
    out
}

fn expand_path_shortcuts(input: &str) -> String {
    if (input == "~" || input.starts_with("~/") || input.starts_with("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        let suffix = input
            .trim_start_matches('~')
            .trim_start_matches(['/', '\\']);
        return if suffix.is_empty() {
            home.to_string_lossy().into_owned()
        } else {
            home.join(suffix).to_string_lossy().into_owned()
        };
    }

    // Expand Windows-style %VAR% placeholders when present.
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var_name = &after[..end];
            if !var_name.is_empty()
                && let Ok(val) = std::env::var(var_name)
            {
                out.push_str(&val);
                rest = &after[end + 1..];
                continue;
            }
            out.push('%');
            out.push_str(var_name);
            out.push('%');
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
            break;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_windows_paths_and_drive_roots() {
        assert_eq!(normalize_local_path(Path::new("c:")), PathBuf::from("C:\\"));
        assert_eq!(
            normalize_local_path(Path::new("x:\\File Manager\\")),
            PathBuf::from("X:\\File Manager")
        );
        #[cfg(target_os = "windows")]
        assert_eq!(
            normalize_local_path(Path::new("d:/Projects/Rust/")),
            PathBuf::from("D:\\Projects\\Rust")
        );
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                normalize_local_path(Path::new("/home/demo/Projects/")),
                PathBuf::from("/home/demo/Projects")
            );
            assert_eq!(normalize_local_path(Path::new("/")), PathBuf::from("/"));
            assert_eq!(normalize_local_path(Path::new("///")), PathBuf::from("/"));
        }
    }

    #[test]
    fn builds_breadcrumbs_and_parents() {
        #[cfg(target_os = "windows")]
        {
            let loc = Location::local(r"X:\Projects\File Manager");
            assert_eq!(loc.tab_title(), "File Manager");

            let crumbs = loc.breadcrumbs_with_home(None);
            let labels: Vec<_> = crumbs.iter().map(|c| c.label.as_str()).collect();
            assert_eq!(labels, ["X:", "Projects", "File Manager"]);
            assert_eq!(crumbs[0].target, Location::local(r"X:\"));

            assert_eq!(loc.parent(), Some(Location::local(r"X:\Projects")));
            assert_eq!(Location::local(r"X:\").parent(), Some(Location::Home));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let loc = Location::local("/home/demo/Projects/File Manager");
            assert_eq!(loc.tab_title(), "File Manager");

            assert_eq!(loc.parent(), Some(Location::local("/home/demo/Projects")));
            assert_eq!(Location::local("/").parent(), Some(Location::Home));
        }
        assert_eq!(Location::Home.parent(), None);
    }

    #[cfg(not(target_os = "windows"))]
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
        // Archives continue the path of the archive file; virtual views keep the dashboard.
        let arch = Location::archive("/home/osso/a.zip", "src/ui").breadcrumbs_with_home(home);
        assert_eq!(
            arch.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["Home", "a.zip", "src", "ui"]
        );
        assert_eq!(arch[1].target, Location::archive("/home/osso/a.zip", ""));
        assert_eq!(labels(&Location::Trash), ["Home", "Trash"]);
        assert_eq!(labels(&Location::Home), ["Home"]);
    }

    #[test]
    fn normalizes_archive_locations_and_parents() {
        #[cfg(target_os = "windows")]
        let (archive_file, parent_dir) = (r"X:\bundle.zip", r"X:\");
        #[cfg(not(target_os = "windows"))]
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
    fn parses_user_address_bar_input() {
        assert_eq!(Location::parse_user_input("Home"), Some(Location::Home));
        assert_eq!(Location::parse_user_input("this pc"), Some(Location::Home));
        assert_eq!(
            Location::parse_user_input("c:"),
            Some(Location::local(r"C:\"))
        );
        assert_eq!(Location::parse_user_input("   "), None);
    }
}
