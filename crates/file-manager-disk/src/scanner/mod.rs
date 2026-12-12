//! Scan targets and background scan orchestration.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use file_manager_core::VolumeInfo;

mod aggregate;
mod progress;
mod walk;

use aggregate::scan_all_fixed_drives;
pub use progress::{DiskScanEvent, DiskScanProgress};
use walk::scan_directory_parallel;

/// Target chosen by the user for Disk Space Analyzer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskScanTarget {
    /// Scan all fixed local drives into a unified "All Drives" root.
    AllFixedDrives,
    /// Scan one mounted storage volume (`/`, `/mnt/data`, ...).
    Volume(VolumeInfo),
    /// Scan an arbitrary local folder path.
    Folder(PathBuf),
}

impl DiskScanTarget {
    pub fn label(&self) -> String {
        match self {
            Self::AllFixedDrives => "All Drives".to_string(),
            Self::Volume(v) => v.display_name(),
            Self::Folder(p) => p.to_string_lossy().into_owned(),
        }
    }

    pub fn is_same_volume(&self, root_path: &Path) -> bool {
        match self {
            Self::Volume(v) => v.root_path == root_path,
            _ => false,
        }
    }
}

/// Dedicated high-concurrency I/O thread pool sized for NVMe/SSD cold-cache metadata queues
/// (`2x` logical cores, clamped to `8..=32`) so parallel walks saturate disk queues cleanly.
fn scan_io_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);
        let threads = (cores.saturating_mul(2)).clamp(8, 32);
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("file-manager-disk-io-{i}"))
            .build()
            .expect("failed creating disk scan IO thread pool")
    })
}

/// Spawns a background scan thread for `target` and streams `DiskScanEvent` updates via `on_event`.
pub fn spawn_disk_scan<F>(
    target: DiskScanTarget,
    volumes: Vec<VolumeInfo>,
    cancel: Arc<AtomicBool>,
    on_event: F,
) where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let callback = Arc::new(on_event);
    let on_spawn_error = Arc::clone(&callback);
    let spawned = std::thread::Builder::new()
        .name("file-manager-disk-scan".to_string())
        .spawn(move || {
            let started = Instant::now();
            let result = match target {
                DiskScanTarget::AllFixedDrives => {
                    scan_all_fixed_drives(&volumes, &cancel, started, &callback)
                }
                DiskScanTarget::Volume(vol) => {
                    scan_directory_parallel(&vol.root_path, true, &cancel, started, &callback)
                }
                DiskScanTarget::Folder(path) => {
                    // A folder scan of `/` stays on the root filesystem, as a volume scan does.
                    let one_filesystem = path == Path::new("/");
                    scan_directory_parallel(&path, one_filesystem, &cancel, started, &callback)
                }
            };
            report_scan_end(result, &cancel, started, &*callback);
        });
    if let Err(err) = spawned {
        on_spawn_error(DiskScanEvent::Failed(format!(
            "Cannot start the disk scan: {err}"
        )));
    }
}

/// Sends how the scan ended: `Cancelled` when `cancel` is set (checked again after a failure,
/// which a cancel can cause), else `Finished` with the tree or `Failed`.
fn report_scan_end<F: Fn(DiskScanEvent)>(
    result: Result<crate::DiskTree, String>,
    cancel: &AtomicBool,
    started: Instant,
    callback: &F,
) {
    if cancel.load(Ordering::Relaxed) {
        callback(DiskScanEvent::Cancelled);
        return;
    }
    match result {
        Ok(tree) => callback(DiskScanEvent::Finished {
            tree: Arc::new(tree),
            elapsed_ms: started.elapsed().as_millis() as u64,
        }),
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                callback(DiskScanEvent::Cancelled);
            } else {
                callback(DiskScanEvent::Failed(err));
            }
        }
    }
}

fn folder_display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiskTree;
    use std::sync::mpsc;

    #[test]
    fn scans_temp_directory_accurately() {
        let root = std::env::temp_dir().join(format!(
            "file_manager_disk_scan_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("alpha/beta")).unwrap();
        std::fs::write(root.join("top.bin"), vec![0u8; 2_500]).unwrap();
        std::fs::write(root.join("alpha/beta/code.rs"), vec![b'a'; 1_200]).unwrap();

        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        spawn_disk_scan(
            DiskScanTarget::Folder(root.clone()),
            Vec::new(),
            cancel,
            move |ev| {
                let _ = tx.send(ev);
            },
        );

        let mut finished_tree = None;
        for ev in rx {
            if let DiskScanEvent::Finished { tree, .. } = ev {
                finished_tree = Some(tree);
                break;
            }
        }

        let tree = finished_tree.expect("scan should finish");
        assert_eq!(tree.get(tree.root).unwrap().logical_size, 3_700);
        assert_eq!(tree.total_files, 2);
        assert_eq!(tree.total_dirs, 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    fn scan_folder(path: &Path, one_filesystem: bool) -> DiskTree {
        let cancel = Arc::new(AtomicBool::new(false));
        walk::scan_directory_parallel(
            path,
            one_filesystem,
            &cancel,
            Instant::now(),
            &Arc::new(|_| {}),
        )
        .unwrap()
    }

    /// A folder opened through a link is scanned and shown by the link path, but the Trash
    /// restores to the real path, so the scan must cover that too.
    #[test]
    fn a_folder_scan_opened_through_a_link_covers_the_real_paths_too() {
        let base = std::env::temp_dir().join(format!("fm_disk_link_root_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let real = base.join("real");
        std::fs::create_dir_all(real.join("sub")).unwrap();
        std::fs::write(real.join("sub/kept.bin"), "x").unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let tree = scan_folder(&link, false);
        assert_eq!(tree.full_path(tree.root), Some(link.clone()));
        assert!(tree.covers_change(&link.join("sub/restored.bin")));
        assert!(tree.covers_change(&real.join("sub/restored.bin")));
        assert!(tree.covers_change(&real.join("sub/kept.bin")));
        assert!(!tree.covers_change(&base.join("elsewhere.bin")));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// `/dev/shm` is its own filesystem (tmpfs) mounted inside `/dev` (devtmpfs).
    #[test]
    fn a_volume_scan_leaves_out_filesystems_mounted_below_it() {
        use std::os::unix::fs::MetadataExt;
        let dev = |path: &str| std::fs::metadata(path).unwrap().dev();
        assert_ne!(
            dev("/dev"),
            dev("/dev/shm"),
            "test needs /dev/shm as a separate mount"
        );
        let folder = scan_folder(Path::new("/dev"), false);
        let volume = scan_folder(Path::new("/dev"), true);
        let names = |tree: &DiskTree| {
            tree.children(tree.root)
                .map(|id| tree.get(id).unwrap().name.to_string())
                .collect::<Vec<_>>()
        };
        assert!(names(&folder).iter().any(|n| n == "shm"));
        assert!(!names(&volume).iter().any(|n| n == "shm"));

        // A change on the excluded filesystem cannot stale the volume scan, but the
        // folder scan walked it, so the same change covers the folder scan.
        assert!(!volume.covers_change(Path::new("/dev/shm/anything.bin")));
        assert!(folder.covers_change(Path::new("/dev/shm/anything.bin")));
    }

    /// A root that lists but whose entries cannot be read (mode 0400) showed as a clean, empty
    /// folder.
    #[test]
    fn a_root_whose_entries_cannot_be_read_is_marked_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("fm_disk_0400_{}", std::process::id()));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("f.txt"), "x").unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o400)).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let result =
            walk::scan_directory_parallel(&root, false, &cancel, Instant::now(), &Arc::new(|_| {}));
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let tree = result.unwrap();
        assert!(tree.get(tree.root).unwrap().is_access_denied());
        assert_eq!(tree.total_denied, 1);
    }

    /// A folder bind-mounted below the scan root (on the same filesystem) was walked again and
    /// its files counted twice, in folder and volume scans. Runs itself again in a user and
    /// mount namespace (`unshare -rm`) that holds the mounts.
    #[test]
    fn a_bind_mounted_folder_is_counted_once() {
        let name = "scanner::tests::a_bind_mounted_folder_is_counted_once";
        if let Some(root) = std::env::var_os("FM_DISK_BIND_ROOT") {
            let root = PathBuf::from(root);
            for one_filesystem in [false, true] {
                let cancel = Arc::new(AtomicBool::new(false));
                let tree = walk::scan_directory_parallel(
                    &root,
                    one_filesystem,
                    &cancel,
                    Instant::now(),
                    &Arc::new(|_| {}),
                )
                .unwrap();
                let root_node = tree.get(tree.root).unwrap();
                assert_eq!((root_node.logical_size, tree.total_files), (4096, 1));
                // The first of the two paths in the listing is walked; the other lists empty.
                let walked: Vec<usize> = ["real", "mirror", "loop"]
                    .map(|dir| {
                        tree.children(tree.find_path(&root.join(dir)).unwrap())
                            .count()
                    })
                    .into();
                assert!(walked == [1, 0, 0] || walked == [0, 1, 0], "{walked:?}");
            }
            return;
        }
        let root = std::env::temp_dir().join(format!("fm-disk-bind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["real", "mirror", "loop"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join("real/blob.bin"), vec![0u8; 4096]).unwrap();
        let out = std::process::Command::new("unshare")
            .args([
                "-rm",
                "sh",
                "-c",
                r#"mount --bind "$1/real" "$1/mirror" && mount --bind "$1" "$1/loop" && exec "$2" --exact "$3""#,
                "sh",
            ])
            .arg(&root)
            .arg(std::env::current_exe().unwrap())
            .arg(name)
            .env("FM_DISK_BIND_ROOT", &root)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A scan that finished within the progress throttle never sent its counts, so the All
    /// Drives sum missed that drive until the whole scan ended.
    #[test]
    fn a_scan_sends_its_final_counts() {
        let root = std::env::temp_dir().join(format!("fm_disk_final_{}", std::process::id()));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        for name in ["a", "b", "sub/c"] {
            std::fs::write(root.join(name), "xy").unwrap();
        }
        let last = Arc::new(std::sync::Mutex::new(None));
        let sink = {
            let last = Arc::clone(&last);
            Arc::new(move |event| {
                if let DiskScanEvent::Progress(p) = event {
                    *last.lock().unwrap() =
                        Some((p.files_scanned, p.dirs_scanned, p.bytes_scanned));
                }
            })
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let result = walk::scan_directory_parallel(&root, false, &cancel, Instant::now(), &sink);
        std::fs::remove_dir_all(&root).unwrap();
        result.unwrap();
        assert_eq!(*last.lock().unwrap(), Some((3, 1, 6)));
    }

    /// The root showed only the newest time of its contents: no time for an empty folder.
    #[test]
    fn an_empty_root_shows_its_own_time() {
        let root = std::env::temp_dir().join(format!("fm_disk_root_time_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let own = std::fs::metadata(&root).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let result =
            walk::scan_directory_parallel(&root, false, &cancel, Instant::now(), &Arc::new(|_| {}));
        std::fs::remove_dir(&root).unwrap();
        let tree = result.unwrap();
        assert!(crate::tree::modified_secs(&own) > 0);
        assert_eq!(
            tree.get(tree.root).unwrap().modified_ts,
            crate::tree::modified_secs(&own)
        );
    }

    #[test]
    fn a_folder_that_cannot_be_listed_fails_the_scan() {
        let cancel = Arc::new(AtomicBool::new(false));
        let missing = std::env::temp_dir().join(format!("fm_disk_gone_{}", std::process::id()));
        let result = walk::scan_directory_parallel(
            &missing,
            false,
            &cancel,
            Instant::now(),
            &Arc::new(|_| {}),
        );
        let err = result.expect_err("a missing folder is an error");
        assert!(
            err.starts_with(&format!("Cannot read {}", missing.display())),
            "{err}"
        );
    }

    #[test]
    fn a_name_that_is_not_utf8_gives_its_real_path() {
        use std::os::unix::ffi::OsStrExt as _;
        let root = std::env::temp_dir().join(format!("fm_disk_bytes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let odd_dir = root.join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        std::fs::create_dir_all(&odd_dir).unwrap();
        let odd_file = odd_dir.join(std::ffi::OsStr::from_bytes(b"r\xe9sum\xe9.txt"));
        std::fs::write(&odd_file, b"x").unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        let tree =
            walk::scan_directory_parallel(&root, false, &cancel, Instant::now(), &Arc::new(|_| {}))
                .unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let file = (0..tree.nodes.len() as crate::NodeId)
            .find(|&id| {
                tree.get(id)
                    .is_some_and(|n| &*n.name == "r\u{fffd}sum\u{fffd}.txt")
            })
            .expect("file listed with a readable name");
        assert_eq!(tree.full_path(file), Some(odd_file));
    }

    #[test]
    fn a_hard_linked_file_counts_its_size_on_one_path_only() {
        let root = std::env::temp_dir().join(format!("fm_disk_hardlink_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        std::fs::write(root.join("a/data.bin"), vec![1u8; 10_000]).unwrap();
        std::fs::hard_link(root.join("a/data.bin"), root.join("b/data.bin")).unwrap();
        std::fs::write(root.join("b/own.bin"), vec![2u8; 300]).unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        let tree =
            walk::scan_directory_parallel(&root, false, &cancel, Instant::now(), &Arc::new(|_| {}))
                .unwrap();
        std::fs::remove_dir_all(&root).unwrap();

        let root_node = tree.get(tree.root).unwrap();
        assert_eq!(root_node.logical_size, 10_300);
        let sizes: Vec<u64> = tree
            .children(tree.root)
            .flat_map(|dir| tree.children(dir).collect::<Vec<_>>())
            .filter(|&id| tree.get(id).unwrap().name.as_ref() == "data.bin")
            .map(|id| tree.get(id).unwrap().logical_size)
            .collect();
        let mut sorted = sizes.clone();
        sorted.sort();
        assert_eq!(sorted, vec![0, 10_000]);
    }

    fn assert_link_totals(tree: &DiskTree, owner: &Path, files: u64, bytes: u64) {
        let id = tree.find_path(owner).unwrap();
        let node = tree.get(id).unwrap();
        let root = tree.get(tree.root).unwrap();
        let parent = tree.get(node.parent.unwrap()).unwrap();
        assert_eq!(tree.total_files, files);
        assert_eq!(u64::from(root.file_count), files);
        assert_eq!(tree.top_files(1, true, "", None, false), [id]);
        for item in [node, parent, root] {
            assert_eq!(item.logical_size, 32_768);
            assert_eq!(item.allocated_size, bytes);
        }
        let stats = tree.extension_stats(true);
        assert_eq!(stats[0].ext, format!(".{}", tree.ext_str(id)));
        assert_eq!(
            (stats[0].logical_size, stats[0].allocated_size),
            (32_768, bytes)
        );
        assert!(
            stats[1..]
                .iter()
                .all(|s| s.logical_size == 0 && s.allocated_size == 0)
        );
    }

    #[test]
    fn removing_hard_links_counts_bytes_until_the_last_path_disappears() {
        let root = std::env::temp_dir().join(format!("fm-link-count-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir_all(root.join("a/b/c")).unwrap();
        // Files are counted before descent. Nest the links to fix discovery order.
        let paths =
            ["first.bin", "a/skip.txt", "a/b/next.log", "a/b/c/last.md"].map(|p| root.join(p));
        std::fs::write(&paths[0], [7u8; 32_768]).unwrap();
        for path in &paths[1..] {
            std::fs::hard_link(&paths[0], path).unwrap();
        }
        let mut tree = scan_folder(&root, false);
        let allocated = tree.get(tree.root).unwrap().allocated_size;
        for (removed, owner, files) in [(1, 0, 3), (0, 2, 2), (2, 3, 1)] {
            std::fs::remove_file(&paths[removed]).unwrap();
            assert!(tree.remove_missing(tree.root, &crate::disk_modified));
            assert_link_totals(&tree, &paths[owner], files, allocated);
        }
        std::fs::remove_file(&paths[3]).unwrap();
        assert!(tree.remove_missing(tree.root, &crate::disk_modified));
        let remaining = tree.get(tree.root).unwrap();
        assert_eq!(
            (
                remaining.logical_size,
                remaining.allocated_size,
                tree.total_files
            ),
            (0, 0, 0)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removing_a_folder_with_two_hard_links_matches_a_rescan() {
        let root = std::env::temp_dir().join(format!("fm-link-subtree-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let original = root.join("a/first.bin");
        for dir in ["a", "b"] {
            std::fs::create_dir_all(root.join(dir).join("nested")).unwrap();
        }
        std::fs::write(&original, [9u8; 32_768]).unwrap();
        for name in ["a/nested/second.txt", "b/third.log", "b/nested/fourth.md"] {
            std::fs::hard_link(&original, root.join(name)).unwrap();
        }
        let mut tree = scan_folder(&root, false);
        let owner = tree.top_files(1, true, "", None, false)[0];
        let folder = tree.get(owner).unwrap().parent.unwrap();
        std::fs::remove_dir_all(tree.full_path(folder).unwrap()).unwrap();
        assert!(tree.remove_missing(folder, &crate::disk_modified));
        let fresh = scan_folder(&root, false);
        let remaining = fresh.top_files(1, true, "", None, false)[0];
        let allocated = fresh.get(remaining).unwrap().allocated_size;
        assert_link_totals(&tree, &fresh.full_path(remaining).unwrap(), 2, allocated);
        assert_eq!(tree.total_dirs, 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Byte suffixes FF/FE stay apart from U+FFFD and from the literal `\xff` label, in a
    /// scan and in the combined All Drives tree.
    #[test]
    fn invalid_byte_suffixes_group_by_raw_bytes_not_labels() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;
        let root = std::env::temp_dir().join(format!("fm_ext_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ff = root.join(OsStr::from_bytes(b"a.\xff"));
        let fe = root.join(OsStr::from_bytes(b"b.\xfe"));
        let repl = root.join("c.\u{fffd}");
        let mixed = root.join(OsStr::from_bytes(b"base\xff.TXT"));
        let lit = root.join(r"e.\xff");
        let paths = [&ff, &fe, &repl, &mixed, &lit];
        for (path, size) in paths.iter().zip([60, 50, 40, 30, 20]) {
            std::fs::write(path, vec![0u8; size]).unwrap();
        }
        let tree = scan_folder(&root, false);
        let mut all = DiskTree::new_root("All Drives", PathBuf::new(), true);
        let drive_root = all.root;
        super::aggregate::attach_subtree(&mut all, drive_root, &root.to_string_lossy(), &tree);
        all.finalize_rollups();
        std::fs::remove_dir_all(&root).unwrap();
        let groups = |t: &DiskTree| t.extension_stats(true).into_iter().collect::<Vec<_>>();
        let stats = groups(&tree);
        assert_eq!(stats.len(), 5);
        assert_eq!(stats[0].ext, ".\\xff");
        assert_eq!(stats[1].ext, ".\\xfe");
        assert_eq!(stats[2].ext, ".\u{fffd}");
        assert_eq!(stats[3].ext, ".txt");
        assert_eq!(stats[4].ext, "(no extension)");
        assert_eq!((stats[0].logical_size, stats[0].file_count), (60, 1));
        assert_eq!((stats[1].logical_size, stats[1].file_count), (50, 1));
        assert_eq!((stats[2].logical_size, stats[2].file_count), (40, 1));
        assert_eq!((stats[3].logical_size, stats[3].file_count), (30, 1));
        assert_eq!((stats[4].logical_size, stats[4].file_count), (20, 1));
        let raw = |s: &crate::tree::ExtensionStat| {
            s.filter_key().map(|k| k.as_os_str().as_bytes().to_vec())
        };
        assert_eq!(raw(&stats[0]).unwrap(), b"\xff");
        assert_eq!(raw(&stats[1]).unwrap(), b"\xfe");
        assert_eq!(raw(&stats[2]).unwrap(), b"\xef\xbf\xbd");
        assert_eq!(stats[4].filter_key(), None);
        let all_stats = groups(&all);
        assert_eq!(all_stats.len(), 5);
        assert_eq!(
            all_stats.iter().zip(&stats).all(|(a, b)| (a.ext == b.ext)
                && (a.logical_size == b.logical_size)
                && (a.file_count == b.file_count)
                && (a.filter_key() == b.filter_key())),
            true
        );
        for (path, i) in [(ff.clone(), 0), (fe.clone(), 1)] {
            let k = stats[i].filter_key();
            let id = tree.find_path(&path).unwrap();
            assert_eq!(tree.full_path(id), Some(path.clone()));
            assert_eq!(tree.top_files(10, true, "", k.as_deref(), false), [id]);
            let cid = all.find_path(&path).unwrap();
            assert_eq!(all.full_path(cid), Some(path));
            assert_eq!(all.top_files(10, true, "", k.as_deref(), false), [cid]);
        }
        assert!(
            tree.top_files(10, true, "", Some(OsStr::from_bytes(b"\\xff")), false)
                .is_empty()
        );
        for path in [&mixed, &lit] {
            assert_eq!(
                tree.full_path(tree.find_path(path).unwrap()),
                Some(path.clone())
            );
        }
    }
}
