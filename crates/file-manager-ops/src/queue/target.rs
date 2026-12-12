use super::{Path, PathBuf, keep_both::claim_sibling};

/// Keep the original name until publication. A sibling that was free before
/// streaming the file may belong to someone else by the time the copy ends.
pub(super) struct Target {
    pub path: PathBuf,
    pub keep_both: bool,
}

impl Target {
    pub fn exact(path: PathBuf) -> Self {
        Self {
            path,
            keep_both: false,
        }
    }

    pub fn keep_both(path: PathBuf) -> Self {
        Self {
            path,
            keep_both: true,
        }
    }

    pub fn rename_to_free_sibling(&self, source: &Path) -> std::io::Result<PathBuf> {
        claim_sibling(&self.path, |path| {
            file_manager_core::rename_no_replace(source, path)
        })
    }
}
