//! A permanent delete never goes into a mounted drive or bind mount.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The mount points a permanent delete must leave alone, read once for a batch.
pub(crate) struct MountGuard {
    points: HashSet<PathBuf>,
}

impl MountGuard {
    pub fn read() -> Result<Self, String> {
        let points = file_manager_core::mount_table::mount_points()
            .map_err(|e| format!("Cannot read the mounted drives: {e}"))?;
        Ok(Self { points })
    }

    /// Fails when `path` is a mount point or holds one. A link is only itself, not its target.
    pub fn check(&self, path: &Path) -> Result<(), String> {
        let real = match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => parent
                .canonicalize()
                .map_err(|e| format!("Failed to inspect \"{}\": {e}", path.display()))?
                .join(name),
            _ => path.to_path_buf(),
        };
        match self.points.iter().filter(|p| p.starts_with(&real)).min() {
            None => Ok(()),
            Some(point) => Err(format!(
                "\"{}\" was left as it is: a drive or folder is mounted at \"{}\". Unmount it first",
                path.display(),
                point.display()
            )),
        }
    }
}
