//! Remember the `config.toml` stamp File Manager last wrote or loaded, so the watcher reloads
//! (and toasts) only for external edits.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Mutex;

/// Hash of a file's bytes: unlike its time and length, it tells apart an edit of the same size
/// made within one clock tick, and an edit made just after our own save.
pub type FileStamp = u64;

static KNOWN_CONFIG_STAMP: Mutex<Option<FileStamp>> = Mutex::new(None);

/// Returns the stamp of `path`, or `None` when it cannot be read (the reload that follows
/// reports why).
pub fn read_file_stamp(path: &Path) -> Option<FileStamp> {
    std::fs::read(path).ok().map(|bytes| content_stamp(&bytes))
}

/// The stamp of a file holding `bytes`.
pub fn content_stamp(bytes: &[u8]) -> FileStamp {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Records `stamp` as the `config.toml` contents File Manager knows about.
pub fn remember_config_stamp(stamp: Option<FileStamp>) {
    *KNOWN_CONFIG_STAMP.lock().expect("config stamp lock") = stamp;
}

/// Returns `true` when `stamp` matches the last `config.toml` File Manager wrote or loaded.
pub fn is_known_config_stamp(stamp: Option<FileStamp>) -> bool {
    *KNOWN_CONFIG_STAMP.lock().expect("config stamp lock") == stamp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_external_rewrite_is_unknown() {
        let dir = std::env::temp_dir().join(format!("fm-stamp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[layout]\nshow_sidebar = false\n").unwrap();
        remember_config_stamp(read_file_stamp(&path));
        assert!(is_known_config_stamp(read_file_stamp(&path)));

        // Same length, written at once: only the bytes differ.
        std::fs::write(&path, "[layout]\nshow_sidebar = fals\n").unwrap();
        assert!(!is_known_config_stamp(read_file_stamp(&path)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
