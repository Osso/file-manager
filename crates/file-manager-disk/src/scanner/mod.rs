//! Scan targets and background scan orchestration.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use file_manager_core::VolumeInfo;
use file_manager_mft::mft_raw::scan_volume_mft_entries;
use file_manager_platform::is_elevated;

use crate::tree::{DiskTree, ScanEngineKind};

mod aggregate;
mod mft;
mod progress;
mod walk;

use aggregate::scan_all_fixed_drives;
use mft::{build_tree_from_mft_service, build_tree_from_raw_mft, try_fast_mft_volume};
pub use progress::{DiskScanEvent, DiskScanProgress};
use walk::scan_directory_parallel;

/// Target chosen by the user for Disk Space Analyzer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskScanTarget {
    /// Scan all fixed local drives into a unified "This PC" root.
    AllFixedDrives,
    /// Scan one mounted storage volume (`C:\`, `D:\`, ...).
    Volume(VolumeInfo),
    /// Scan an arbitrary local folder path.
    Folder(PathBuf),
}

impl DiskScanTarget {
    pub fn label(&self) -> String {
        match self {
            Self::AllFixedDrives => "All Drives (This PC)".to_string(),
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

/// Queries the NTFS/filesystem cluster size (bytes per allocation unit) for `path`, defaulting to 4096.
pub fn cluster_size_for_path(path: &Path) -> u64 {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceW;

        let root_str = drive_letter_from_path(path)
            .map(|c| format!("{c}:\\"))
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let wide: Vec<u16> = std::ffi::OsStr::new(&root_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut sectors_per_cluster: u32 = 0;
        let mut bytes_per_sector: u32 = 0;
        let mut free_clusters: u32 = 0;
        let mut total_clusters: u32 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceW(
                wide.as_ptr(),
                &mut sectors_per_cluster,
                &mut bytes_per_sector,
                &mut free_clusters,
                &mut total_clusters,
            )
        };
        if ok != 0 && sectors_per_cluster > 0 && bytes_per_sector > 0 {
            return u64::from(sectors_per_cluster).saturating_mul(u64::from(bytes_per_sector));
        }
        4096
    }
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        if let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) {
            let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
            if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } == 0 {
                let unit = if st.f_frsize > 0 {
                    st.f_frsize as u64
                } else {
                    st.f_bsize as u64
                };
                if unit > 0 {
                    return unit;
                }
            }
        }
        4096
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "linux")))]
    {
        let _ = path;
        4096
    }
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
    std::thread::Builder::new()
        .name("file-manager-disk-scan".to_string())
        .spawn(move || {
            let started = Instant::now();
            let result = match target {
                DiskScanTarget::AllFixedDrives => {
                    scan_all_fixed_drives(&volumes, &cancel, started, &callback)
                }
                DiskScanTarget::Volume(vol) => {
                    scan_single_volume(&vol, &cancel, started, &callback)
                }
                DiskScanTarget::Folder(path) => {
                    scan_folder_target(&path, &cancel, started, &callback)
                }
            };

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
        })
        .expect("failed to spawn disk scan thread");
}

fn scan_folder_target<F>(
    path: &Path,
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Result<DiskTree, String>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    // 1. If the folder is on a Windows drive letter, try instant scoped export from MFT Service!
    if let Some(drive_letter) = drive_letter_from_path(path) {
        let scope = if is_drive_root(path).is_some() {
            None
        } else {
            Some(path.to_string_lossy().into_owned())
        };
        let root_name = folder_display_name(path);
        if let Ok(tree) = build_tree_from_mft_service(
            path,
            root_name,
            drive_letter,
            scope.clone(),
            cancel,
            started,
            on_event,
        ) {
            return Ok(tree);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Scan cancelled.".to_string());
        }

        // 2. If targeting a full drive root while elevated, fall back to direct $MFT parsing.
        if scope.is_none() && is_elevated() {
            on_event(DiskScanEvent::Progress(DiskScanProgress {
                engine: ScanEngineKind::NtfsMft,
                files_scanned: 0,
                dirs_scanned: 0,
                bytes_scanned: 0,
                denied_count: 0,
                current_path: format!("Reading {drive_letter}:\\ $MFT directly..."),
                elapsed_ms: started.elapsed().as_millis() as u64,
            }));
            if let Ok(entries) = scan_volume_mft_entries(drive_letter, cancel) {
                return Ok(build_tree_from_raw_mft(path, drive_letter, entries));
            }
        }
    }

    scan_directory_parallel(path, cancel, started, on_event)
}

fn scan_single_volume<F>(
    vol: &VolumeInfo,
    cancel: &Arc<AtomicBool>,
    started: Instant,
    on_event: &Arc<F>,
) -> Result<DiskTree, String>
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    let is_ntfs = vol.file_system.is_empty() || vol.file_system.eq_ignore_ascii_case("NTFS");
    if is_ntfs
        && let Some(drive_letter) = drive_letter_from_path(&vol.root_path)
        && let Some(tree) = try_fast_mft_volume(vol, drive_letter, cancel, started, on_event)
    {
        return Ok(tree);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".to_string());
    }
    scan_directory_parallel(&vol.root_path, cancel, started, on_event)
}

fn folder_display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn drive_letter_from_path(path: &Path) -> Option<char> {
    let s = path.to_string_lossy();
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && (b[0] as char).is_ascii_alphabetic() {
        Some((b[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

fn is_drive_root(path: &Path) -> Option<char> {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    let b = trimmed.as_bytes();
    if b.len() == 2 && b[1] == b':' && (b[0] as char).is_ascii_alphabetic() {
        Some((b[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
