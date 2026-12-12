use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::DirectoryWatcher;

const EVENT_TIMEOUT: Duration = Duration::from_secs(5);
const SIBLING_QUIET: Duration = Duration::from_secs(1);
const FULL_ACCESS: u32 = 0o755;
const NO_ACCESS: u32 = 0o000;

/// A folder reached through a link in another folder, plus an unrelated sibling
/// in the folder that really holds it. Dropping it restores access and removes
/// the fixture, even when the test fails halfway.
struct PermissionFixture {
    root: PathBuf,
    real_parent: PathBuf,
    sibling: PathBuf,
    target: PathBuf,
    alias: PathBuf,
}

impl PermissionFixture {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let ordinal = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "fm-watch-permission-{}-{ordinal}",
            std::process::id()
        ));
        let real_parent = root.join("real-parent");
        let sibling = real_parent.join("sibling-folder");
        let target = real_parent.join("target-folder");
        let link_parent = root.join("link-parent");
        let alias = link_parent.join("folder-link");

        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(&link_parent).unwrap();
        std::os::unix::fs::symlink(&target, &alias).unwrap();
        set_mode(&target, NO_ACCESS);
        Self {
            root,
            real_parent,
            sibling,
            target,
            alias,
        }
    }

    fn restore_access(&self) {
        set_mode(&self.target, FULL_ACCESS);
    }
}

impl Drop for PermissionFixture {
    fn drop(&mut self) {
        let _ =
            std::fs::set_permissions(&self.target, std::fs::Permissions::from_mode(FULL_ACCESS));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// An unreadable folder reached by a link: permission granted later is reported
/// on the link path, so the caller can rebind to a direct watch.
#[test]
fn an_unreadable_symlink_target_reports_grant_on_the_link_path_and_rebinds() {
    let fixture = PermissionFixture::new();
    // Root ignores mode 0o000. Nothing permission-denied reaches start_listing,
    // so there is nothing to exercise; dropping the fixture restores access.
    match std::fs::read_dir(&fixture.alias) {
        Ok(_) => return,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {}
        Err(err) => panic!("reading the unreadable link failed otherwise: {err}"),
    }

    let (tx, rx) = mpsc::channel();
    let parent_watcher = DirectoryWatcher::start_listing(fixture.alias.clone(), move |event| {
        let _ = tx.send(event.directory);
    })
    .unwrap()
    .expect("permission-denied folder with a readable parent gets a watcher");
    assert!(
        !parent_watcher.watches_current_folder(),
        "only the link's entry in its real parent is watched"
    );

    std::fs::write(
        fixture.real_parent.join("unrelated.txt"),
        "unrelated sibling change",
    )
    .unwrap();
    std::fs::write(fixture.sibling.join("nested.txt"), "sibling change").unwrap();
    assert!(
        rx.recv_timeout(SIBLING_QUIET).is_err(),
        "sibling changes must not report the unreadable folder"
    );

    fixture.restore_access();
    let reported = rx
        .recv_timeout(EVENT_TIMEOUT)
        .expect("granting access reports a change");
    assert_eq!(
        reported, fixture.alias,
        "reported on the original link path"
    );

    drop(parent_watcher);
    let (direct_tx, direct_rx) = mpsc::channel();
    let direct_watcher = DirectoryWatcher::start_listing(fixture.alias.clone(), move |event| {
        let _ = direct_tx.send(event.directory);
    })
    .unwrap()
    .expect("readable folder gets a direct watcher");
    assert!(direct_watcher.watches_current_folder(), "direct watch");
    std::fs::write(fixture.alias.join("after-grant.txt"), "new child").unwrap();
    let reported = direct_rx
        .recv_timeout(EVENT_TIMEOUT)
        .expect("direct watcher sees the new child");
    assert_eq!(reported, fixture.alias);
}
