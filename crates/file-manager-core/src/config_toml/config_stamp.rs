//! Remember the `config.toml` stamp File Manager last wrote or loaded, so the watcher reloads
//! (and toasts) only for external edits.

use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// Modification time and length of a file.
pub type FileStamp = (SystemTime, u64);

static KNOWN_CONFIG_STAMP: Mutex<Option<FileStamp>> = Mutex::new(None);

/// Returns the stamp of `path`, or `None` when it cannot be read.
pub fn read_file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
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

        std::fs::write(&path, "[layout]\nshow_sidebar = true\n").unwrap();
        assert!(!is_known_config_stamp(read_file_stamp(&path)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
