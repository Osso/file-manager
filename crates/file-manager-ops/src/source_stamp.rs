//! What a file looked like before a move copied it to another drive.

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// Taken before the copy and checked before the original goes, so a change made during the
/// copy is not deleted with it.
pub(crate) struct SourceStamp {
    path: PathBuf,
    state: [i64; 7],
}

impl SourceStamp {
    pub fn read(path: &Path) -> Result<Self, String> {
        let meta = path
            .symlink_metadata()
            .map_err(|e| format!("Cannot inspect \"{}\": {e}", path.display()))?;
        Ok(Self::new(path, &meta))
    }

    pub fn new(path: &Path, meta: &Metadata) -> Self {
        Self {
            path: path.to_owned(),
            state: [
                meta.dev() as i64,
                meta.ino() as i64,
                meta.size() as i64,
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
            ],
        }
    }

    pub fn check_unchanged(&self) -> Result<(), String> {
        if Self::read(&self.path)?.state == self.state {
            return Ok(());
        }
        Err(format!(
            "\"{}\" changed while it was copied, so the original stays",
            self.path.display()
        ))
    }
}
