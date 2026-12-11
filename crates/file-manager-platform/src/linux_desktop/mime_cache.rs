//! The process MIME database cache: built once from the XDG data folders, rebuilt between
//! batches when a source file moved. A rebuild leaks the old copy, because a
//! [`super::mime::FilterMatcher`] built from it may still hold the reference.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use super::mime::MimeDb;
use super::xdg_dirs;

/// The MIME files' identity and edit time: a file made again or edited stamps differently.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MimeFileStamp {
    modified: Option<SystemTime>,
    len: u64,
    dev: u64,
    ino: u64,
    parent_modified: Option<SystemTime>,
}

/// The stamp of `path`: `None` while it does not exist. Its parent's edit time joins it, so
/// a file created under a `mime/` folder that did not exist yet stamps differently.
fn mime_file_stamp(path: &Path) -> Option<MimeFileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(MimeFileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
        dev: meta.dev(),
        ino: meta.ino(),
        parent_modified: parent_modified(path),
    })
}

fn parent_modified(path: &Path) -> Option<SystemTime> {
    let parent = path.parent()?;
    let meta = std::fs::metadata(parent).ok()?;
    meta.modified().ok()
}

/// The stamps of every `globs2`/`subclasses`/`aliases` file `from_dirs` reads, `dirs` in
/// order; a folder without `mime/` yet stamps `None` per file, so its later creation reads
/// as a change.
pub(super) fn mime_file_stamps(dirs: &[PathBuf]) -> Vec<Option<MimeFileStamp>> {
    const FILES: [&str; 3] = ["globs2", "subclasses", "aliases"];
    dirs.iter()
        .flat_map(|dir| FILES.iter().map(move |file| dir.join("mime").join(file)))
        .map(|path| mime_file_stamp(&path))
        .collect()
}

/// The database of `dirs` rebuilt when any source file moved since `stamps`; `None` keeps
/// the one read at `stamps`.
pub fn rebuild_if_changed(
    dirs: &[PathBuf],
    stamps: &[Option<MimeFileStamp>],
) -> Option<(Box<MimeDb>, Vec<Option<MimeFileStamp>>)> {
    let current = mime_file_stamps(dirs);
    (current != stamps).then(|| (Box::new(MimeDb::from_dirs(dirs)), current))
}

/// The process MIME database and the stamps it was read at.
struct MimeCache {
    db: &'static MimeDb,
    stamps: Vec<Option<MimeFileStamp>>,
}

/// The process copy, built on first use and rebuilt under the lock when its files move.
static MIME_CACHE: OnceLock<Mutex<MimeCache>> = OnceLock::new();

/// The XDG data folders of this process: the data home first, then `XDG_DATA_DIRS`
/// (default `/usr/local/share:/usr/share`).
fn mime_data_dirs() -> Vec<PathBuf> {
    xdg_dirs(
        dirs::data_dir(),
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    )
}

/// The cache of `dirs`, built on first use: the database read from them and its stamps.
fn mime_cache(dirs: Vec<PathBuf>) -> &'static Mutex<MimeCache> {
    // A cache is per process: `mime_db` passes the XDG dirs, tests their temp dirs.
    MIME_CACHE.get_or_init(|| {
        let stamps = mime_file_stamps(&dirs);
        let db: &'static MimeDb = Box::leak(Box::new(MimeDb::from_dirs(&dirs)));
        Mutex::new(MimeCache { db, stamps })
    })
}

fn lock_mime_cache() -> MutexGuard<'static, MimeCache> {
    mime_cache(mime_data_dirs())
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The MIME database of this process, loaded on first use from the XDG data folders.
/// Callers pass it to [`super::mime::FilterMatcher`]; `refresh_mime_db_if_changed` swaps in
/// a newer copy between batches, so a matcher keeps judging against the database it was
/// built from.
pub fn mime_db() -> &'static MimeDb {
    lock_mime_cache().db
}

/// Rebuilds the process database when a source file changed since it was read: at most the
/// stat of each `globs2`/`subclasses`/`aliases` file per data dir (µs, measured by
/// `a_refresh_check_is_fast`). Call between batches — an Open With list, a picker filter
/// build — never per name.
pub fn refresh_mime_db_if_changed() {
    let mut cache = lock_mime_cache();
    let dirs = mime_data_dirs();
    if let Some((db, stamps)) = rebuild_if_changed(&dirs, &cache.stamps) {
        cache.db = Box::leak(db);
        cache.stamps = stamps;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_desktop::mime::MimeDb;

    /// A shared-mime-info database in a temp XDG data dir, and the dir to remove afterwards.
    fn fixture_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("fm-mime-{label}-{}-{nanos}", std::process::id()));
        let mime = dir.join("mime");
        std::fs::create_dir_all(&mime).unwrap();
        std::fs::write(mime.join("globs2"), "50:image/png:*.png\n").unwrap();
        std::fs::write(mime.join("subclasses"), "").unwrap();
        std::fs::write(mime.join("aliases"), "").unwrap();
        dir
    }

    /// A glob installed after the first lookup is seen on the next refresh: the database
    /// no longer needs a restart to learn a new app's type.
    #[test]
    fn a_glob_added_after_first_lookup_is_seen_on_the_next_refresh() {
        let dir = fixture_dir("reload-glob");
        let dirs = [dir.clone()];
        let db = MimeDb::from_dirs(&dirs);
        let stamps = mime_file_stamps(&dirs);
        assert_eq!(db.type_of_name("photo.zzq"), "application/octet-stream");
        assert!(rebuild_if_changed(&dirs, &stamps).is_none());
        std::fs::write(
            dir.join("mime/globs2"),
            "50:image/png:*.png\n50:image/x-zxq:*.zzq\n",
        )
        .unwrap();
        let (rebuilt, _) = rebuild_if_changed(&dirs, &stamps).unwrap();
        assert_eq!(rebuilt.type_of_name("photo.zzq"), "image/x-zxq");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A data dir whose `mime/` folder did not exist at the first lookup (its files stamp
    /// `None`) is picked up once the folder and `globs2` appear.
    #[test]
    fn a_mime_folder_created_after_first_lookup_is_seen_on_the_next_refresh() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("fm-mime-late-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dirs = [dir.clone()];
        let db = MimeDb::from_dirs(&dirs);
        let stamps = mime_file_stamps(&dirs);
        assert_eq!(db.type_of_name("photo.zzq"), "application/octet-stream");
        std::fs::create_dir(dir.join("mime")).unwrap();
        std::fs::write(dir.join("mime/globs2"), "50:image/x-zxq:*.zzq\n").unwrap();
        let (rebuilt, _) = rebuild_if_changed(&dirs, &stamps).unwrap();
        assert_eq!(rebuilt.type_of_name("photo.zzq"), "image/x-zxq");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One refresh check stats the few source files; it must stay far below a per-name cost
    /// so a watcher thread is never warranted. Reported in the assertion on failure.
    #[test]
    fn a_refresh_check_is_fast() {
        let dir = fixture_dir("refresh-cost");
        let dirs = [dir.clone()];
        let reps = 50;
        let start = std::time::Instant::now();
        for _ in 0..reps {
            let _ = mime_file_stamps(&dirs);
        }
        let per_check_us = start.elapsed().as_micros() / reps;
        assert!(
            per_check_us < 1000,
            "one refresh check took {per_check_us} µs for 1 data dir"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
