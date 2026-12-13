//! Background folder sizes: parallel `rayon` directory summation with symlink/junction loop
//! protection and cooperative cancellation.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;

use crate::search::is_linux_virtual_pseudo_dir;

/// Recursive size of one folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderSize {
    pub bytes: u64,
    /// Some subfolders could not be read, so `bytes` is a lower bound.
    pub partial: bool,
}

/// Resolves recursive byte sizes for a batch of folder paths, in input order. Folders that
/// cannot be read, or are not reached before `cancel`, are left out. An unreadable mount
/// table leaves all sizes unknown.
pub fn resolve_folder_sizes(
    folders: Vec<PathBuf>,
    cancel: &AtomicBool,
) -> Vec<(PathBuf, FolderSize)> {
    let Some(mounts) = read_mount_points() else {
        return Vec::new();
    };
    folders
        .into_par_iter()
        .filter_map(|dir| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let size = compute_with_mounts(&dir, cancel, &mounts)?;
            Some((dir, size))
        })
        .collect()
}

/// Counts links without following them and skips nested mounts and kernel trees.
/// Returns `None` for a kernel tree, cancellation, or an unreadable root or mount table.
pub fn compute_folder_size_blocking(root: &Path, cancel: &AtomicBool) -> Option<FolderSize> {
    compute_with_mounts(root, cancel, &read_mount_points()?)
}

// Look up mounts once per directory, without building a full path for every file.
type Mounts = HashMap<PathBuf, HashSet<OsString>>;

fn group_mounts(points: impl IntoIterator<Item = PathBuf>) -> Mounts {
    let mut mounts = Mounts::new();
    for point in points {
        if let (Some(parent), Some(name)) = (point.parent(), point.file_name()) {
            mounts
                .entry(parent.to_owned())
                .or_default()
                .insert(name.to_owned());
        }
    }
    mounts
}

/// `compute_folder_size_blocking` against an already-read mount set.
fn compute_with_mounts(root: &Path, cancel: &AtomicBool, mounts: &Mounts) -> Option<FolderSize> {
    // Match the kernel's mount paths even when the pane reached this folder
    // through a symlink. Descendant links are counted, never followed.
    let root = root.canonicalize().ok()?;
    if is_linux_virtual_pseudo_dir(&root) {
        return None;
    }
    let mut tally = SizeTally::default();
    tally.first_visit(&std::fs::metadata(&root).ok()?);
    tally.walk(root, mounts, cancel)?;
    Some(FolderSize {
        bytes: tally.bytes,
        partial: tally.partial,
    })
}

/// Without mount boundaries a walk could overcount, not even give a lower bound.
fn read_mount_points() -> Option<Mounts> {
    match file_manager_core::mount_table::mount_points() {
        Ok(mounts) => Some(group_mounts(mounts)),
        Err(err) => {
            eprintln!("file-manager: cannot read /proc/self/mounts for folder sizes: {err}");
            None
        }
    }
}

/// The running total of a folder size walk.
#[derive(Default)]
struct SizeTally {
    bytes: u64,
    /// Something could not be read.
    partial: bool,
    /// `(device, inode)` of files with more than one name, so each counts once, as with `du`.
    linked_files: HashSet<(u64, u64)>,
    /// `(device, inode)` of each folder walked: a bind mount shows a folder again under
    /// another path (or inside itself), and it counts once, as with `du`.
    seen_dirs: HashSet<(u64, u64)>,
}

impl SizeTally {
    /// Whether the folder `meta` describes is walked for the first time (see `seen_dirs`).
    fn first_visit(&mut self, meta: &std::fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt as _;
        self.seen_dirs.insert((meta.dev(), meta.ino()))
    }

    /// Adds every entry under `root`, at most 64 folders deep (deeper makes the size
    /// partial); `None` on cancellation or when the root cannot be read.
    fn walk(&mut self, root: PathBuf, mounts: &Mounts, cancel: &AtomicBool) -> Option<()> {
        let mut stack: Vec<(PathBuf, u16)> = vec![(root, 0)];
        while let Some((dir, depth)) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if depth > 64 {
                self.partial = true;
                continue;
            }
            let mounted = mounts.get(&dir);
            let rd = match std::fs::read_dir(dir) {
                Ok(rd) => rd,
                Err(_) if depth == 0 => return None,
                Err(err) => {
                    self.partial |= err.kind() != std::io::ErrorKind::NotFound;
                    continue;
                }
            };
            for item in rd {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                if let Some(folder) = self.add(item, mounted) {
                    stack.push((folder, depth + 1));
                }
            }
        }
        Some(())
    }

    /// Counts one folder entry; returns it when it is a folder to walk. A link counts its own
    /// length, as listed; what it leads to is not walked. An entry removed since it was listed
    /// is left out without making the size partial.
    fn add(
        &mut self,
        item: std::io::Result<std::fs::DirEntry>,
        mounted: Option<&HashSet<OsString>>,
    ) -> Option<PathBuf> {
        use std::os::unix::fs::MetadataExt as _;
        let Ok(entry) = item else {
            self.partial = true;
            return None;
        };
        if mounted.is_some_and(|names| names.contains(&entry.file_name())) {
            return None;
        }
        // Query relative to the open directory: the full file path may exceed PATH_MAX.
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                self.partial |= err.kind() != std::io::ErrorKind::NotFound;
                return None;
            }
        };
        if meta.is_dir() {
            let path = entry.path();
            return (!is_linux_virtual_pseudo_dir(&path) && self.first_visit(&meta))
                .then_some(path);
        }
        if meta.nlink() < 2 || self.linked_files.insert((meta.dev(), meta.ino())) {
            self.bytes = self.bytes.saturating_add(meta.len());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file and its hard link are 1000 bytes, not 2000; a link counts its own length and
    /// its target (outside) is not added.
    #[test]
    fn hard_links_count_once_and_links_by_their_own_length() {
        let root =
            std::env::temp_dir().join(format!("file_manager_fsize_links_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("in/sub")).unwrap();
        std::fs::write(root.join("in/a.bin"), vec![0u8; 1000]).unwrap();
        std::fs::hard_link(root.join("in/a.bin"), root.join("in/sub/b.bin")).unwrap();
        std::fs::write(root.join("big.bin"), vec![0u8; 5000]).unwrap();
        let target = root.join("big.bin");
        std::os::unix::fs::symlink(&target, root.join("in/link")).unwrap();
        let size = compute_folder_size_blocking(&root.join("in"), &AtomicBool::new(false));
        std::fs::remove_dir_all(&root).unwrap();
        let link_len = target.as_os_str().len() as u64;
        assert_eq!(
            size,
            Some(FolderSize {
                bytes: 1000 + link_len,
                partial: false
            })
        );
    }

    #[test]
    fn lists_finds_and_counts_files_beyond_the_absolute_path_limit() {
        use file_manager_core::SearchScope;
        use std::os::fd::AsRawFd;
        let root = std::env::temp_dir().join(format!("fm-long-size-{}", std::process::id()));
        let mut parent = root.clone();
        while parent.as_os_str().len() < 3860 {
            parent.push("d".repeat(100));
        }
        std::fs::create_dir_all(&parent).unwrap();
        let name = "f".repeat(250);
        let dir = std::fs::File::open(&parent).unwrap();
        std::fs::write(format!("/proc/self/fd/{}/{name}", dir.as_raw_fd()), b"data").unwrap();
        let cancel = AtomicBool::new(false);
        let size = compute_folder_size_blocking(&root, &cancel);
        let listing = crate::local::list_local_dir(&parent).unwrap();
        let scope = SearchScope::Folder(root.clone());
        let found = crate::search::execute_search("fff", &scope, 10, &cancel).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(
            size,
            Some(FolderSize {
                bytes: 4,
                partial: false
            })
        );
        assert_eq!(
            (listing.len(), found.entries.len(), found.unreadable_note()),
            (1, 1, None)
        );
        assert_eq!(
            listing[0].location.as_local_path(),
            Some(parent.join(name).as_path())
        );
        assert_eq!(listing[0].size, Some(4));
        assert_eq!(found.entries, listing);
    }

    #[test]
    fn computes_recursive_folder_sizes() {
        let root =
            std::env::temp_dir().join(format!("file_manager_fsize_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir_a = root.join("A");
        let dir_a_sub = dir_a.join("Sub");
        let dir_b = root.join("B");
        std::fs::create_dir_all(&dir_a_sub).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        std::fs::write(dir_a.join("one.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir_a_sub.join("two.bin"), vec![0u8; 2500]).unwrap();
        std::fs::write(dir_b.join("three.bin"), vec![0u8; 400]).unwrap();

        let cancel = AtomicBool::new(false);
        let sizes = resolve_folder_sizes(vec![dir_a.clone(), dir_b.clone()], &cancel);
        let complete = |bytes| FolderSize {
            bytes,
            partial: false,
        };
        assert_eq!(sizes, vec![(dir_a, complete(3500)), (dir_b, complete(400))]);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_folder_has_no_size_instead_of_zero() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_fsize_locked_{}", std::process::id()));
        let locked = root.join("locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(locked.join("data.bin"), vec![0u8; 100]).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root can read any folder; the case does not exist then.
        let readable_anyway = std::fs::read_dir(&locked).is_ok();

        let sizes = resolve_folder_sizes(vec![locked.clone()], &AtomicBool::new(false));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        if !readable_anyway {
            assert_eq!(sizes, vec![]);
        }
    }

    #[test]
    fn a_folder_with_an_unreadable_subfolder_has_a_partial_size() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_fsize_partial_{}", std::process::id()));
        let locked = root.join("locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(root.join("seen.bin"), vec![0u8; 300]).unwrap();
        std::fs::write(locked.join("hidden.bin"), vec![0u8; 100]).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root can read any folder; the case does not exist then.
        let readable_anyway = std::fs::read_dir(&locked).is_ok();

        let size = compute_folder_size_blocking(&root, &AtomicBool::new(false));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        if !readable_anyway {
            assert_eq!(
                size,
                Some(FolderSize {
                    bytes: 300,
                    partial: true
                })
            );
        }
    }

    /// The kernel trees have no size: `/proc` alone lists a 128 TiB `kcore`.
    #[test]
    fn kernel_trees_are_not_sized() {
        let cancel = AtomicBool::new(false);
        for tree in ["/proc", "/sys"] {
            assert_eq!(
                compute_folder_size_blocking(Path::new(tree), &cancel),
                None,
                "{tree}"
            );
        }
    }

    /// Sizing `/` leaves the kernel trees out but walks the other folders.
    #[test]
    fn a_walk_of_the_root_skips_the_kernel_trees() {
        let mut tally = SizeTally::default();
        let walked: Vec<String> = std::fs::read_dir("/")
            .unwrap()
            .filter_map(|item| tally.add(item, None))
            .map(|path| path.display().to_string())
            .collect();
        for tree in ["/proc", "/sys", "/dev", "/run"] {
            assert!(!walked.iter().any(|p| p == tree), "{tree} was walked");
        }
        assert!(walked.iter().any(|p| p == "/usr"), "{walked:?}");
    }

    /// Builds `root` with `own.bin` (300 B), `mounted/inner.bin` (900 B) and
    /// `sibling/inner.bin` (200 B); returns the root.
    fn mount_test_tree(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("file_manager_fsize_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("mounted")).unwrap();
        std::fs::create_dir_all(root.join("sibling")).unwrap();
        std::fs::write(root.join("own.bin"), vec![0u8; 300]).unwrap();
        std::fs::write(root.join("mounted/inner.bin"), vec![0u8; 900]).unwrap();
        std::fs::write(root.join("sibling/inner.bin"), vec![0u8; 200]).unwrap();
        root
    }

    /// A subfolder listed as a mount point is not counted (and not partial); its sibling is.
    #[test]
    fn a_subfolder_on_the_mount_list_is_not_counted_but_its_sibling_is() {
        let root = mount_test_tree("mountstop");
        let mounts = group_mounts([root.join("mounted")]);
        let size = compute_with_mounts(&root, &AtomicBool::new(false), &mounts);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            size,
            Some(FolderSize {
                bytes: 500,
                partial: false
            })
        );
    }

    /// Sizing the mount point's own folder still sizes it.
    #[test]
    fn sizing_a_mount_point_itself_still_counts_it() {
        let root = mount_test_tree("mountroot");
        let mounts = group_mounts([root.join("mounted")]);
        let size = compute_with_mounts(&root.join("mounted"), &AtomicBool::new(false), &mounts);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            size,
            Some(FolderSize {
                bytes: 900,
                partial: false
            })
        );
    }

    fn run_mount_command(command: &str, args: &[&str], path: &Path) {
        assert!(
            std::process::Command::new(command)
                .args(args)
                .arg(path)
                .status()
                .unwrap()
                .success()
        );
    }

    fn check_mount_through_alias() {
        let root = mount_test_tree("realmount");
        let alias = root.with_extension("alias");
        std::os::unix::fs::symlink(root.parent().unwrap(), &alias).unwrap();
        let shown = alias.join(root.file_name().unwrap());
        let dir = root.join("mounted");
        run_mount_command("mount", &["-t", "tmpfs", "none"], &dir);
        std::fs::write(root.join("mounted/inner.bin"), vec![0u8; 900]).unwrap();
        let file = root.join("own.bin");
        assert!(
            std::process::Command::new("mount")
                .arg("--bind")
                .arg(root.join("sibling/inner.bin"))
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
        let mount = shown.join("mounted");
        let folders = vec![root.clone(), shown.clone(), mount.clone()];
        let sizes = resolve_folder_sizes(folders, &AtomicBool::new(false));
        run_mount_command("umount", &[], &file);
        run_mount_command("umount", &[], &dir);
        std::fs::remove_file(alias).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let full = |bytes| FolderSize {
            bytes,
            partial: false,
        };
        assert_eq!(
            sizes,
            [(root, full(200)), (shown, full(200)), (mount, full(900))]
        );
    }

    #[test]
    fn missing_mount_table_leaves_folder_sizes_unknown() {
        if std::env::var_os("FM_SIZE_NO_PROC").is_some() {
            return size_without_proc();
        }
        let root = mount_test_tree("missing_table");
        let out = std::process::Command::new("unshare")
            .arg("-r")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "folder_size::tests::missing_mount_table_leaves_folder_sizes_unknown",
                "--nocapture",
            ])
            .current_dir(&root)
            .env("FM_SIZE_NO_PROC", "1")
            .output()
            .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{errors}"
        );
        assert!(errors.contains("cannot read /proc/self/mounts"), "{errors}");
    }

    fn size_without_proc() {
        std::os::unix::fs::chroot(".").unwrap();
        let dir = Path::new("/sibling");
        assert_eq!(std::fs::metadata(dir.join("inner.bin")).unwrap().len(), 200);
        let cancel = AtomicBool::new(false);
        assert_eq!(compute_folder_size_blocking(dir, &cancel), None);
        assert!(resolve_folder_sizes(vec![dir.to_owned()], &cancel).is_empty());
    }

    /// The batch must exclude a private tmpfs and file bind under both spellings, returning
    /// the paths the pane uses as its cache keys.
    #[test]
    fn a_real_mount_inside_the_folder_is_not_counted() {
        if std::env::var_os("FM_FSIZE_MOUNT_CHILD").is_some() {
            return check_mount_through_alias();
        }
        let out = std::process::Command::new("unshare")
            .args(["-rm"])
            .env("FM_FSIZE_MOUNT_CHILD", "1")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "folder_size::tests::a_real_mount_inside_the_folder_is_not_counted",
                "--nocapture",
            ])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
