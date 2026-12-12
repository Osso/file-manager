//! The process MIME database cache: built once from the XDG data folders, rebuilt between
//! batches when a source file changes. A rebuild leaks the old copy, because a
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
    changed: (i64, i64),
}

/// An in-place rewrite can preserve size and mtime but still changes the inode's ctime.
fn mime_file_stamp(path: &Path) -> Option<MimeFileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(MimeFileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
        dev: meta.dev(),
        ino: meta.ino(),
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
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
pub(super) fn mime_data_dirs() -> Vec<PathBuf> {
    xdg_dirs(
        dirs::data_dir(),
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    )
}

fn lock_mime_cache(dirs: &[PathBuf]) -> MutexGuard<'static, MimeCache> {
    MIME_CACHE
        .get_or_init(|| {
            let stamps = mime_file_stamps(dirs);
            let db = Box::leak(Box::new(MimeDb::from_dirs(dirs)));
            Mutex::new(MimeCache { db, stamps })
        })
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The MIME database of this process, loaded on first use from the XDG data folders.
/// Callers pass it to [`super::mime::FilterMatcher`]; `refresh_mime_db_if_changed` swaps in
/// a newer copy between batches, so a matcher keeps judging against the database it was
/// built from.
pub fn mime_db() -> &'static MimeDb {
    lock_mime_cache(&mime_data_dirs()).db
}

/// Rebuilds the process database when a source file changed since it was read: at most the
/// stat of each `globs2`/`subclasses`/`aliases` file per data dir (µs, measured by
/// `a_refresh_check_is_fast`). Call between batches — an Open With list, a picker filter
/// build — never per name.
pub fn refresh_mime_db_if_changed() {
    refreshed_mime_db(&mime_data_dirs());
}

/// Capture the database under the refresh lock. A later refresh cannot change
/// the rules partway through a lookup that keeps this reference.
pub(super) fn refreshed_mime_db(dirs: &[PathBuf]) -> &'static MimeDb {
    let mut cache = lock_mime_cache(dirs);
    if let Some((db, stamps)) = rebuild_if_changed(dirs, &cache.stamps) {
        cache.db = Box::leak(db);
        cache.stamps = stamps;
    }
    cache.db
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_desktop::mime::{FilterMatcher, MimeDb};
    use file_manager_core::{FilterRule, PickerFilter};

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

    #[test]
    fn a_glob_rewrite_with_preserved_size_and_mtime_refreshes_the_database() {
        let dir = fixture_dir("preserved-mtime");
        let dirs = std::slice::from_ref(&dir);
        let path = dir.join("mime/globs2");
        let before = path.metadata().unwrap();
        let modified = before.modified().unwrap();
        let stamps = mime_file_stamps(dirs);
        // Let the filesystem clock advance before rewriting the same inode.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, "50:image/png:*.pic\n").unwrap();
        std::fs::File::open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let after = path.metadata().unwrap();
        assert_eq!(before.ino(), after.ino());
        assert_eq!(before.len(), after.len());
        assert_eq!(modified, after.modified().unwrap());
        let (db, _) = rebuild_if_changed(dirs, &stamps).unwrap();
        assert_eq!(db.type_of_name("photo.pic"), "image/png");
        assert_eq!(db.type_of_name("photo.png"), "application/octet-stream");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unrelated_file_does_not_rebuild_the_database() {
        let dir = fixture_dir("sibling");
        let dirs = std::slice::from_ref(&dir);
        let stamps = mime_file_stamps(dirs);
        let parent = dir.join("mime");
        std::fs::write(parent.join("other"), "unrelated").unwrap();
        std::fs::File::open(parent)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        assert!(rebuild_if_changed(dirs, &stamps).is_none());
        std::fs::remove_dir_all(dir).unwrap();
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

    fn check_matcher_snapshots(dir: &Path) {
        assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(dirs::data_dir().as_deref(), Some(dir));
        let globs2 = dir.join("mime/globs2");
        let filter = PickerFilter {
            name: "zzq".to_string(),
            rules: vec![FilterRule::Mime("image/x-zzq".to_string())],
        };
        let old = FilterMatcher::new(mime_db(), &filter);
        assert!(!old.matches("photo.zzq"));
        std::fs::write(globs2, "50:image/png:*.png\n50:image/x-zzq:*.zzq\n").unwrap();
        refresh_mime_db_if_changed();
        assert!(FilterMatcher::new(mime_db(), &filter).matches("photo.zzq"));
        assert!(!old.matches("photo.zzq"));
    }

    /// Give the process-wide cache private XDG folders without changing other tests.
    #[test]
    fn process_mime_cache_learns_a_new_glob() {
        const CHILD: &str = "FM_MIME_CACHE_CHILD";
        const PATH: &str = "linux_desktop::mime_cache::tests::process_mime_cache_learns_a_new_glob";
        if let Some(dir) = std::env::var_os(CHILD) {
            return check_matcher_snapshots(Path::new(&dir));
        }
        let dir = fixture_dir("process-cache");
        let empty = dir.join("empty");
        std::fs::create_dir(&empty).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", PATH, "--nocapture"])
            .env(CHILD, &dir)
            .env("XDG_DATA_HOME", &dir)
            .env("XDG_DATA_DIRS", &empty)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        let ok = out.status.success() && log.contains("test result: ok. 1 passed");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(ok, "{log}{}", String::from_utf8_lossy(&out.stderr));
    }
}
