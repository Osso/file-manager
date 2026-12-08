//! Win32 batched directory enumeration and recursive traversal.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::{DiskScanEvent, TempNode, WalkCounters, round_up_cluster};
use crate::tree::NodeFlags;
use rayon::prelude::*;

#[cfg(target_os = "windows")]
struct DirBatchResult {
    files: Vec<TempNode>,
    subdirs: Vec<(String, PathBuf, i64, NodeFlags)>,
    local_files: u64,
    local_bytes: u64,
    local_dirs: u64,
    access_denied: bool,
}

#[cfg(target_os = "windows")]
pub(super) fn walk_dir_recursive<F>(
    dir_path: &Path,
    cluster_size: u64,
    cancel: &Arc<AtomicBool>,
    counters: &Arc<WalkCounters>,
    started: Instant,
    on_event: &Arc<F>,
    depth: u16,
) -> (Vec<TempNode>, bool)
where
    F: Fn(DiskScanEvent) + Send + Sync + 'static,
{
    if cancel.load(Ordering::Relaxed) || depth > 128 {
        return (Vec::new(), false);
    }

    // Read directory entries and close the directory handle + drop the 64 KiB batch buffer
    // BEFORE recursing so total memory stays strictly O(threads * 64 KiB) even on deep trees.
    let batch = read_dir_full_info_batch(dir_path, cluster_size, cancel);
    if batch.access_denied {
        counters.denied.fetch_add(1, Ordering::Relaxed);
        return (Vec::new(), true);
    }

    if batch.local_files > 0 {
        counters
            .files
            .fetch_add(batch.local_files, Ordering::Relaxed);
        counters
            .bytes
            .fetch_add(batch.local_bytes, Ordering::Relaxed);
    }
    if batch.local_dirs > 0 {
        counters.dirs.fetch_add(batch.local_dirs, Ordering::Relaxed);
    }
    counters.maybe_report(started, on_event.as_ref(), Some(dir_path));

    let mut files = batch.files;
    let subdirs = batch.subdirs;

    let scanned_subdirs: Vec<TempNode> = if subdirs.len() >= 2 && depth < 64 {
        subdirs
            .into_par_iter()
            .map(|(name, child_path, modified_ts, mut flags)| {
                let (children, denied) = walk_dir_recursive(
                    &child_path,
                    cluster_size,
                    cancel,
                    counters,
                    started,
                    on_event,
                    depth + 1,
                );
                if denied {
                    flags |= NodeFlags::ACCESS_DENIED;
                }
                TempNode {
                    name,
                    logical_size: 0,
                    allocated_size: 0,
                    modified_ts,
                    flags,
                    children,
                }
            })
            .collect()
    } else {
        subdirs
            .into_iter()
            .map(|(name, child_path, modified_ts, mut flags)| {
                let (children, denied) = walk_dir_recursive(
                    &child_path,
                    cluster_size,
                    cancel,
                    counters,
                    started,
                    on_event,
                    depth + 1,
                );
                if denied {
                    flags |= NodeFlags::ACCESS_DENIED;
                }
                TempNode {
                    name,
                    logical_size: 0,
                    allocated_size: 0,
                    modified_ts,
                    flags,
                    children,
                }
            })
            .collect()
    };

    files.extend(scanned_subdirs);
    (files, false)
}

/// Fast Win32 directory reader using `GetFileInformationByHandleEx(FileFullDirectoryInfo)` with a
/// 64 KiB aligned buffer. Retrieves `EndOfFile` + real `AllocationSize` in bulk with zero per-file
/// `CreateFile`/`GetCompressedFileSizeW` calls, falling back to `FindFirstFileExW` on virtual/FUSE
/// drives that do not implement `FileFullDirectoryInfo`.
#[cfg(target_os = "windows")]
fn read_dir_full_info_batch(
    dir_path: &Path,
    cluster_size: u64,
    cancel: &Arc<AtomicBool>,
) -> DirBatchResult {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER,
        ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FileFullDirectoryInfo, GetFileInformationByHandleEx,
        OPEN_EXISTING,
    };

    let extended_dir = make_win32_extended_path(dir_path);
    let mut wide_dir: Vec<u16> = extended_dir.encode_utf16().collect();
    wide_dir.push(0);

    let handle = unsafe {
        CreateFileW(
            wide_dir.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return DirBatchResult {
                files: Vec::new(),
                subdirs: Vec::new(),
                local_files: 0,
                local_bytes: 0,
                local_dirs: 0,
                access_denied: true,
            };
        }
        return read_dir_find_first_fallback(dir_path, cluster_size, cancel);
    }

    // 64 KiB buffer aligned to 8 bytes so casting to `FILE_FULL_DIR_INFO` is strictly aligned.
    let mut buf_u64 = vec![0u64; 8192];
    let buf_byte_len = buf_u64.len() * std::mem::size_of::<u64>();
    let name_field_offset = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName);

    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    let mut local_files = 0u64;
    let mut local_bytes = 0u64;
    let mut local_dirs = 0u64;
    let mut first_batch = true;

    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileFullDirectoryInfo,
                buf_u64.as_mut_ptr() as *mut core::ffi::c_void,
                buf_byte_len as u32,
            )
        };

        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_FILES {
                break;
            }
            if first_batch
                && matches!(
                    err,
                    ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_INVALID_PARAMETER
                )
            {
                unsafe {
                    CloseHandle(handle);
                }
                drop(buf_u64);
                return read_dir_find_first_fallback(dir_path, cluster_size, cancel);
            }
            break;
        }
        first_batch = false;

        let base_ptr = buf_u64.as_ptr() as *const u8;
        let mut offset = 0usize;
        loop {
            if offset + name_field_offset > buf_byte_len {
                break;
            }
            let info = unsafe { &*(base_ptr.add(offset) as *const FILE_FULL_DIR_INFO) };
            let name_u16_len = (info.FileNameLength as usize) / 2;
            if offset + name_field_offset + name_u16_len * 2 > buf_byte_len {
                break;
            }

            let name_slice =
                unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), name_u16_len) };
            let is_dot = (name_u16_len == 1 && name_slice[0] == b'.' as u16)
                || (name_u16_len == 2
                    && name_slice[0] == b'.' as u16
                    && name_slice[1] == b'.' as u16);

            if !is_dot && name_u16_len > 0 {
                let name = OsString::from_wide(name_slice)
                    .to_string_lossy()
                    .into_owned();
                let attrs = info.FileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                let is_wof = !is_dir && is_reparse && info.EaSize == IO_REPARSE_TAG_WOF;
                let is_cloud_placeholder = (attrs
                    & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN))
                    != 0;

                let mut flags = NodeFlags::empty();
                if is_dir {
                    flags |= NodeFlags::DIR;
                }
                if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
                    flags |= NodeFlags::HIDDEN;
                }
                if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
                    flags |= NodeFlags::SYSTEM;
                }
                if is_reparse && !is_wof {
                    flags |= NodeFlags::REPARSE | NodeFlags::SYMLINK;
                }
                if (attrs & FILE_ATTRIBUTE_COMPRESSED) != 0 || is_wof {
                    flags |= NodeFlags::COMPRESSED;
                }
                if (attrs & FILE_ATTRIBUTE_SPARSE_FILE) != 0 {
                    flags |= NodeFlags::SPARSE;
                }

                let modified_ts = i64_filetime_to_unix_secs(info.LastWriteTime);

                if is_dir {
                    local_dirs += 1;
                    if is_reparse {
                        files.push(TempNode {
                            name,
                            logical_size: 0,
                            allocated_size: 0,
                            modified_ts,
                            flags,
                            children: Vec::new(),
                        });
                    } else {
                        let child_path = dir_path.join(&name);
                        subdirs.push((name, child_path, modified_ts, flags));
                    }
                } else {
                    let logical_size = info.EndOfFile.max(0) as u64;
                    let raw_alloc = info.AllocationSize.max(0) as u64;
                    let allocated_size =
                        if logical_size == 0 || is_cloud_placeholder || (is_reparse && !is_wof) {
                            0
                        } else if is_wof
                            || flags.intersects(NodeFlags::COMPRESSED | NodeFlags::SPARSE)
                        {
                            get_compressed_file_size_on_disk(&dir_path.join(&name)).unwrap_or_else(
                                || {
                                    if raw_alloc > 0 {
                                        raw_alloc
                                    } else {
                                        round_up_cluster(logical_size, cluster_size)
                                    }
                                },
                            )
                        } else if raw_alloc > 0 {
                            raw_alloc
                        } else if logical_size >= cluster_size {
                            round_up_cluster(logical_size, cluster_size)
                        } else {
                            0
                        };

                    local_files += 1;
                    local_bytes = local_bytes.saturating_add(logical_size);
                    files.push(TempNode {
                        name,
                        logical_size,
                        allocated_size,
                        modified_ts,
                        flags,
                        children: Vec::new(),
                    });
                }
            }

            if info.NextEntryOffset == 0 {
                break;
            }
            offset = offset.saturating_add(info.NextEntryOffset as usize);
        }
    }

    unsafe {
        CloseHandle(handle);
    }

    DirBatchResult {
        files,
        subdirs,
        local_files,
        local_bytes,
        local_dirs,
        access_denied: false,
    }
}

/// Fallback Win32 directory enumerator for virtual/FUSE filesystems that do not support
/// `GetFileInformationByHandleEx(FileFullDirectoryInfo)`.
#[cfg(target_os = "windows")]
fn read_dir_find_first_fallback(
    dir_path: &Path,
    cluster_size: u64,
    cancel: &Arc<AtomicBool>,
) -> DirBatchResult {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
        FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch,
        FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW,
    };

    let pattern = format!(r"{}\*", make_win32_extended_path(dir_path));
    let mut wide: Vec<u16> = pattern.encode_utf16().collect();
    wide.push(0);

    let mut find_data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            &mut find_data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let denied = unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
        return DirBatchResult {
            files: Vec::new(),
            subdirs: Vec::new(),
            local_files: 0,
            local_bytes: 0,
            local_dirs: 0,
            access_denied: denied,
        };
    }

    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    let mut local_files = 0u64;
    let mut local_bytes = 0u64;
    let mut local_dirs = 0u64;

    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let name_len = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let name_slice = &find_data.cFileName[..name_len];

        let is_dot = (name_len == 1 && name_slice[0] == b'.' as u16)
            || (name_len == 2 && name_slice[0] == b'.' as u16 && name_slice[1] == b'.' as u16);

        if !is_dot && name_len > 0 {
            let name = OsString::from_wide(name_slice)
                .to_string_lossy()
                .into_owned();
            let attrs = find_data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            let is_wof = !is_dir && is_reparse && find_data.dwReserved0 == IO_REPARSE_TAG_WOF;
            let is_cloud_placeholder = (attrs
                & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN))
                != 0;

            let mut flags = NodeFlags::empty();
            if is_dir {
                flags |= NodeFlags::DIR;
            }
            if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
                flags |= NodeFlags::HIDDEN;
            }
            if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
                flags |= NodeFlags::SYSTEM;
            }
            if is_reparse && !is_wof {
                flags |= NodeFlags::REPARSE | NodeFlags::SYMLINK;
            }
            if (attrs & FILE_ATTRIBUTE_COMPRESSED) != 0 || is_wof {
                flags |= NodeFlags::COMPRESSED;
            }
            if (attrs & FILE_ATTRIBUTE_SPARSE_FILE) != 0 {
                flags |= NodeFlags::SPARSE;
            }

            let modified_ts = filetime_to_unix_secs(
                find_data.ftLastWriteTime.dwLowDateTime,
                find_data.ftLastWriteTime.dwHighDateTime,
            );

            if is_dir {
                local_dirs += 1;
                if is_reparse {
                    files.push(TempNode {
                        name,
                        logical_size: 0,
                        allocated_size: 0,
                        modified_ts,
                        flags,
                        children: Vec::new(),
                    });
                } else {
                    let child_path = dir_path.join(&name);
                    subdirs.push((name, child_path, modified_ts, flags));
                }
            } else {
                let logical_size = ((u64::from(find_data.nFileSizeHigh)) << 32)
                    | u64::from(find_data.nFileSizeLow);
                let allocated_size =
                    if logical_size == 0 || is_cloud_placeholder || (is_reparse && !is_wof) {
                        0
                    } else if is_wof || flags.intersects(NodeFlags::COMPRESSED | NodeFlags::SPARSE)
                    {
                        get_compressed_file_size_on_disk(&dir_path.join(&name))
                            .unwrap_or_else(|| round_up_cluster(logical_size, cluster_size))
                    } else {
                        round_up_cluster(logical_size, cluster_size)
                    };

                local_files += 1;
                local_bytes = local_bytes.saturating_add(logical_size);
                files.push(TempNode {
                    name,
                    logical_size,
                    allocated_size,
                    modified_ts,
                    flags,
                    children: Vec::new(),
                });
            }
        }

        if unsafe { FindNextFileW(handle, &mut find_data) } == 0 {
            break;
        }
    }

    unsafe {
        FindClose(handle);
    }

    DirBatchResult {
        files,
        subdirs,
        local_files,
        local_bytes,
        local_dirs,
        access_denied: false,
    }
}

#[cfg(target_os = "windows")]
const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;

#[cfg(target_os = "windows")]
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;

#[cfg(target_os = "windows")]
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Queries the true physical byte size occupied on disk via `GetCompressedFileSizeW`.
/// Only called on files flagged as NTFS-compressed, sparse, or WOF/CompactOS so normal
/// file enumeration stays zero-syscall per file.
#[cfg(target_os = "windows")]
fn get_compressed_file_size_on_disk(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};

    let extended = make_win32_extended_path(path);
    let mut wide: Vec<u16> = extended.encode_utf16().collect();
    wide.push(0);
    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE {
        let err = unsafe { GetLastError() };
        if err != ERROR_SUCCESS {
            return None;
        }
    }
    Some((u64::from(high) << 32) | u64::from(low))
}

#[cfg(target_os = "windows")]
fn make_win32_extended_path(dir: &Path) -> String {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim_end_matches(['\\', '/']);
    let base = if trimmed.starts_with(r"\\?\") {
        trimmed.to_string()
    } else if let Some(unc) = trimmed.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else {
        format!(r"\\?\{trimmed}")
    };
    // Drive roots like `\\?\C:` require a trailing backslash for CreateFileW.
    if base.len() == 6 && base.as_bytes()[5] == b':' {
        format!(r"{base}\")
    } else {
        base
    }
}

#[cfg(target_os = "windows")]
#[inline]
fn filetime_to_unix_secs(low: u32, high: u32) -> i64 {
    const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
    let ticks = ((u64::from(high)) << 32) | u64::from(low);
    if ticks == 0 {
        return 0;
    }
    ((ticks / 10_000_000) as i64).saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
}

#[cfg(target_os = "windows")]
#[inline]
fn i64_filetime_to_unix_secs(ticks: i64) -> i64 {
    const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
    if ticks <= 0 {
        return 0;
    }
    (ticks / 10_000_000).saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
}
