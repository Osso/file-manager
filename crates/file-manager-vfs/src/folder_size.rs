//! Background folder sizes: parallel `rayon` directory summation with symlink/junction loop
//! protection and cooperative cancellation.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;

/// Resolves recursive byte sizes for a batch of folder paths, in input order. Folders that
/// cannot be read, or are not reached before `cancel`, are left out.
pub fn resolve_folder_sizes(folders: &[PathBuf], cancel: &AtomicBool) -> Vec<(PathBuf, u64)> {
    folders
        .par_iter()
        .filter_map(|dir| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            Some((dir.clone(), compute_folder_size_blocking(dir, cancel)?))
        })
        .collect()
}

/// Computes the recursive logical size of `root` while skipping symlinks/reparse junctions.
/// `None` when `root` itself cannot be read (no size is known, so none is shown).
pub fn compute_folder_size_blocking(root: &Path, cancel: &AtomicBool) -> Option<u64> {
    std::fs::read_dir(root).ok()?;
    let mut total = 0u64;
    let mut stack: Vec<(PathBuf, u16)> = vec![(root.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if depth > 64 {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let path = item.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push((path, depth + 1));
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let sizes = resolve_folder_sizes(&[dir_a.clone(), dir_b.clone()], &cancel);
        assert_eq!(sizes, vec![(dir_a, 3500), (dir_b, 400)]);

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

        let sizes = resolve_folder_sizes(std::slice::from_ref(&locked), &AtomicBool::new(false));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        if !readable_anyway {
            assert_eq!(sizes, vec![]);
        }
    }
}
