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

    /// Deleting the path that carries a hard link's size used to leave every surviving
    /// link at 0 B: the size moves to a survivor instead, and leaves the tree only
    /// with the last link.
    #[test]
    fn a_removed_charged_hard_link_passes_its_size_to_a_survivor() {
        const LINK_SIZE: u64 = 32_768;
        let root =
            std::env::temp_dir().join(format!("fm_disk_hardlink_promote_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["a", "b", "c"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join("charged.bin"), vec![7u8; LINK_SIZE as usize]).unwrap();
        std::fs::hard_link(root.join("charged.bin"), root.join("a/first.txt")).unwrap();
        std::fs::hard_link(root.join("charged.bin"), root.join("b/second.log")).unwrap();
        std::fs::hard_link(root.join("charged.bin"), root.join("c/third.md")).unwrap();
        std::fs::write(root.join("own.dat"), vec![3u8; 100]).unwrap();

        let mut tree = scan_folder(&root, false);
        let remove_gone = |tree: &mut DiskTree| {
            let id = tree.root;
            tree.remove_missing(id, &|p: &Path| crate::tree::disk_modified(p))
        };
        let ext_tuples = |tree: &DiskTree| {
            tree.extension_stats(true)
                .iter()
                .map(|s| {
                    (
                        s.ext.clone(),
                        s.logical_size,
                        s.allocated_size,
                        s.file_count,
                    )
                })
                .collect::<Vec<_>>()
        };
        let ext_sizes = |tree: &DiskTree| {
            let mut sizes: Vec<(u64, u64, u64)> = tree
                .extension_stats(true)
                .iter()
                .map(|s| (s.logical_size, s.allocated_size, s.file_count))
                .collect();
            sizes.sort_unstable();
            sizes
        };

        let charged = tree.find_path(&root.join("charged.bin")).unwrap();
        let first = tree.find_path(&root.join("a/first.txt")).unwrap();
        let second = tree.find_path(&root.join("b/second.log")).unwrap();
        let third = tree.find_path(&root.join("c/third.md")).unwrap();
        let own = tree.find_path(&root.join("own.dat")).unwrap();
        // The link at the root is the one the scan charges.
        assert_eq!(tree.get(charged).unwrap().logical_size, LINK_SIZE);
        let charged_alloc = tree.get(charged).unwrap().allocated_size;
        let own_alloc = tree.get(own).unwrap().allocated_size;
        for survivor in [first, second, third] {
            assert_eq!(tree.get(survivor).unwrap().logical_size, 0);
            assert_eq!(tree.get(survivor).unwrap().allocated_size, 0);
        }
        let initial_alloc = tree.get(tree.root).unwrap().allocated_size;
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.get(tree.root).unwrap().file_count, 5);
        assert_eq!(tree.total_files, 5);
        assert_eq!(tree.total_dirs, 3);

        // Removing an uncharged link first changes no sizes, only its folder's count.
        std::fs::remove_file(root.join("a/first.txt")).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(first).unwrap().removed);
        assert_eq!(tree.get(charged).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, initial_alloc);
        assert_eq!(tree.get(tree.root).unwrap().file_count, 4);
        assert_eq!(tree.total_files, 4);
        let dir_a = tree.find_path(&root.join("a")).unwrap();
        assert_eq!(tree.get(dir_a).unwrap().logical_size, 0);
        assert_eq!(tree.get(dir_a).unwrap().file_count, 0);
        let fresh = scan_folder(&root, false);
        assert_eq!(ext_tuples(&tree), ext_tuples(&fresh));

        // Removing the charged link passes its size to exactly one survivor; which one
        // a parallel scan charges next is not fixed, only that exactly one carries it.
        std::fs::remove_file(root.join("charged.bin")).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(charged).unwrap().removed);
        let promoted = [second, third]
            .into_iter()
            .find(|&id| tree.get(id).unwrap().logical_size == LINK_SIZE)
            .expect("a survivor carries the size");
        let other = if promoted == second { third } else { second };
        assert_eq!(tree.get(other).unwrap().logical_size, 0);
        assert_eq!(tree.get(other).unwrap().allocated_size, 0);
        assert_eq!(tree.get(promoted).unwrap().allocated_size, charged_alloc);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, initial_alloc);
        assert_eq!(tree.get(tree.root).unwrap().file_count, 3);
        assert_eq!(tree.total_files, 3);
        let promoted_dir = tree.get(promoted).unwrap().parent.unwrap();
        let other_dir = tree.get(other).unwrap().parent.unwrap();
        assert_eq!(tree.get(promoted_dir).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(promoted_dir).unwrap().file_count, 1);
        assert_eq!(tree.get(other_dir).unwrap().logical_size, 0);
        let top = tree.top_files(10, true, "", None, false);
        assert_eq!(top.first(), Some(&promoted));
        assert!(!top.contains(&charged));
        assert!(!top.contains(&first));
        let promoted_ext = format!(".{}", tree.ext_str(promoted));
        let other_ext = format!(".{}", tree.ext_str(other));
        let stats = tree.extension_stats(true);
        let promoted_stat = stats.iter().find(|s| s.ext == promoted_ext).unwrap();
        assert_eq!(
            (
                promoted_stat.logical_size,
                promoted_stat.allocated_size,
                promoted_stat.file_count
            ),
            (LINK_SIZE, charged_alloc, 1)
        );
        let other_stat = stats.iter().find(|s| s.ext == other_ext).unwrap();
        assert_eq!(
            (
                other_stat.logical_size,
                other_stat.allocated_size,
                other_stat.file_count
            ),
            (0, 0, 1)
        );
        assert!(stats.iter().all(|s| s.ext != ".bin" && s.ext != ".txt"));
        let fresh = scan_folder(&root, false);
        assert_eq!(
            tree.get(tree.root).unwrap().logical_size,
            fresh.get(fresh.root).unwrap().logical_size
        );
        assert_eq!(
            tree.get(tree.root).unwrap().allocated_size,
            fresh.get(fresh.root).unwrap().allocated_size
        );
        assert_eq!(ext_sizes(&tree), ext_sizes(&fresh));

        // Removing the promoted link passes the size on to the last survivor.
        let promoted_path = tree.full_path(promoted).unwrap();
        std::fs::remove_file(&promoted_path).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(promoted).unwrap().removed);
        assert_eq!(tree.get(other).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(other).unwrap().allocated_size, charged_alloc);
        assert_eq!(tree.get(other_dir).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(promoted_dir).unwrap().logical_size, 0);
        assert_eq!(tree.get(promoted_dir).unwrap().file_count, 0);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, initial_alloc);
        assert_eq!(tree.total_files, 2);
        let top = tree.top_files(10, true, "", None, false);
        assert_eq!(top.first(), Some(&other));
        let fresh = scan_folder(&root, false);
        assert_eq!(ext_tuples(&tree), ext_tuples(&fresh));

        // Removing the last link finally takes the size out of the tree.
        let last_path = tree.full_path(other).unwrap();
        std::fs::remove_file(&last_path).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(other).unwrap().removed);
        assert_eq!(tree.get(other_dir).unwrap().logical_size, 0);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, own_alloc);
        assert_eq!(tree.get(tree.root).unwrap().file_count, 1);
        assert_eq!(tree.total_files, 1);
        assert_eq!(tree.total_dirs, 3);
        assert_eq!(tree.top_files(10, true, "", None, false), vec![own]);
        let fresh = scan_folder(&root, false);
        assert_eq!(ext_tuples(&tree), ext_tuples(&fresh));

        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Removing the whole folder that carries a hard link's size passes that size to a
    /// survivor outside the folder, as removing the link itself does.
    #[test]
    fn removing_a_folder_with_the_charged_hard_link_passes_its_size_to_a_survivor() {
        const LINK_SIZE: u64 = 32_768;
        let root =
            std::env::temp_dir().join(format!("fm_disk_hardlink_subtree_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["a", "b", "c"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join("a/alpha.txt"), vec![9u8; LINK_SIZE as usize]).unwrap();
        std::fs::hard_link(root.join("a/alpha.txt"), root.join("b/bravo.log")).unwrap();
        std::fs::hard_link(root.join("a/alpha.txt"), root.join("c/charlie.md")).unwrap();
        std::fs::write(root.join("own.dat"), vec![4u8; 100]).unwrap();

        let mut tree = scan_folder(&root, false);
        let remove_gone = |tree: &mut DiskTree| {
            let id = tree.root;
            tree.remove_missing(id, &|p: &Path| crate::tree::disk_modified(p))
        };
        let ext_tuples = |tree: &DiskTree| {
            tree.extension_stats(true)
                .iter()
                .map(|s| {
                    (
                        s.ext.clone(),
                        s.logical_size,
                        s.allocated_size,
                        s.file_count,
                    )
                })
                .collect::<Vec<_>>()
        };

        let own = tree.find_path(&root.join("own.dat")).unwrap();
        let own_alloc = tree.get(own).unwrap().allocated_size;
        let links: Vec<_> = ["a/alpha.txt", "b/bravo.log", "c/charlie.md"]
            .iter()
            .map(|p| tree.find_path(&root.join(*p)).unwrap())
            .collect();
        let mut sizes: Vec<u64> = links
            .iter()
            .map(|&id| tree.get(id).unwrap().logical_size)
            .collect();
        sizes.sort_unstable();
        assert_eq!(sizes, vec![0, 0, LINK_SIZE]);
        let charged = links
            .iter()
            .copied()
            .find(|&id| tree.get(id).unwrap().logical_size == LINK_SIZE)
            .unwrap();
        let charged_alloc = tree.get(charged).unwrap().allocated_size;
        let charged_ext = format!(".{}", tree.ext_str(charged));
        let initial_alloc = tree.get(tree.root).unwrap().allocated_size;
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.total_files, 4);
        assert_eq!(tree.total_dirs, 3);

        // Removing a folder holding only an uncharged link changes no sizes.
        let uncharged = links.iter().copied().find(|&id| id != charged).unwrap();
        let uncharged_dir = tree.get(uncharged).unwrap().parent.unwrap();
        let uncharged_dir_path = tree.full_path(uncharged_dir).unwrap();
        let uncharged_ext = format!(".{}", tree.ext_str(uncharged));
        std::fs::remove_dir_all(&uncharged_dir_path).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(uncharged_dir).unwrap().removed);
        assert!(tree.get(uncharged).unwrap().removed);
        assert_eq!(tree.get(charged).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, initial_alloc);
        assert_eq!(tree.total_files, 3);
        assert_eq!(tree.total_dirs, 2);
        let stats = tree.extension_stats(true);
        let charged_stat = stats.iter().find(|s| s.ext == charged_ext).unwrap();
        assert_eq!(
            (
                charged_stat.logical_size,
                charged_stat.allocated_size,
                charged_stat.file_count
            ),
            (LINK_SIZE, charged_alloc, 1)
        );
        assert!(stats.iter().all(|s| s.ext != uncharged_ext));

        let survivor = links
            .iter()
            .copied()
            .find(|&id| id != charged && id != uncharged)
            .unwrap();
        assert_eq!(tree.get(survivor).unwrap().logical_size, 0);
        let survivor_dir = tree.get(survivor).unwrap().parent.unwrap();

        // Removing the folder carrying the size passes it to the surviving folder.
        let charged_dir = tree.get(charged).unwrap().parent.unwrap();
        let charged_dir_path = tree.full_path(charged_dir).unwrap();
        std::fs::remove_dir_all(&charged_dir_path).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(charged_dir).unwrap().removed);
        assert!(tree.get(charged).unwrap().removed);
        assert_eq!(tree.get(survivor).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(survivor).unwrap().allocated_size, charged_alloc);
        assert_eq!(tree.get(survivor_dir).unwrap().logical_size, LINK_SIZE);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, LINK_SIZE + 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, initial_alloc);
        assert_eq!(tree.total_files, 2);
        assert_eq!(tree.total_dirs, 1);
        assert_eq!(
            tree.top_files(10, true, "", None, false).first(),
            Some(&survivor)
        );
        let fresh = scan_folder(&root, false);
        assert_eq!(ext_tuples(&tree), ext_tuples(&fresh));
        assert_eq!(
            tree.get(tree.root).unwrap().allocated_size,
            fresh.get(fresh.root).unwrap().allocated_size
        );

        // Removing the last surviving folder takes the size out of the tree.
        let survivor_dir_path = tree.full_path(survivor_dir).unwrap();
        std::fs::remove_dir_all(&survivor_dir_path).unwrap();
        assert!(remove_gone(&mut tree));
        assert!(tree.get(survivor).unwrap().removed);
        assert_eq!(tree.get(tree.root).unwrap().logical_size, 100);
        assert_eq!(tree.get(tree.root).unwrap().allocated_size, own_alloc);
        assert_eq!(tree.total_files, 1);
        assert_eq!(tree.total_dirs, 0);
        assert_eq!(tree.top_files(10, true, "", None, false), vec![own]);
        let fresh = scan_folder(&root, false);
        assert_eq!(ext_tuples(&tree), ext_tuples(&fresh));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
