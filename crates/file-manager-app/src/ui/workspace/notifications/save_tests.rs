use super::*;

/// A failed preference save reverts `current` to the last saved snapshot, and a later
/// successful save does not carry the rejected edit. Runs the real save in a re-executed
/// child with a private `XDG_CONFIG_HOME`, so the blocking directory and the config on
/// disk never touch the developer's real config.
#[test]
fn a_failed_preference_save_reverts_to_the_last_saved_snapshot() {
    const CHILD_ENV: &str = "FM_PREFERENCE_SAVE_ROLLBACK_CHILD";
    const TEST_PATH: &str = "ui::workspace::notifications::save_tests::a_failed_preference_save_reverts_to_the_last_saved_snapshot";

    if std::env::var_os(CHILD_ENV).is_some() {
        run_child_scenario();
        return;
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!(
        "fm-preference-save-rollback-{}-{nonce}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let config_home = root.join("config-home");
    let home = root.join("home");
    std::fs::create_dir_all(&config_home).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_PATH, "--nocapture"])
        .env(CHILD_ENV, "1")
        .env("XDG_CONFIG_HOME", &config_home)
        .env("HOME", &home)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&root);

    assert!(
        out.status.success() && stdout.contains("test result: ok. 1 passed"),
        "the child role must run this one test: {stdout}{stderr}"
    );
}

/// The child role: save successfully, fail a save blocked at its temp path, verify the
/// rollback in memory and on disk, then save an independent edit successfully.
fn run_child_scenario() {
    let config_home = PathBuf::from(
        std::env::var_os("XDG_CONFIG_HOME").expect("private XDG_CONFIG_HOME passed by the parent"),
    );
    let config_dir = AppSettings::config_dir();
    assert!(
        config_dir.starts_with(&config_home),
        "config dir {} must stay under the private XDG_CONFIG_HOME {}",
        config_dir.display(),
        config_home.display()
    );

    let mut current = AppSettings::default();
    let mut saved = Arc::new(current.clone());

    // Initial successful save: collapse Pinned.
    current.toggle_sidebar_section_collapsed(SidebarSection::Pinned);
    persist_preferences(&mut current, &mut saved).expect("initial preference save");
    let snapshot = current.clone();
    assert_eq!(&*saved, &snapshot);
    assert_eq!(AppSettings::load(), snapshot);

    // Block the deterministic temp path the save writes beside config.toml for this
    // process: creating a file there fails because a directory is in the way.
    let blocker = config_dir.join(format!("config.toml.{}.tmp", std::process::id()));
    std::fs::create_dir(&blocker).unwrap();

    // The rejected edit: also collapse Drives. Otherwise valid, but the save cannot land.
    current.toggle_sidebar_section_collapsed(SidebarSection::Drives);
    let rejected = current.clone();
    assert_ne!(rejected, snapshot);

    let err = persist_preferences(&mut current, &mut saved)
        .expect_err("a save blocked at its temp path must fail");
    assert!(!err.is_empty(), "the failure must say why it failed");
    let _ = std::fs::remove_dir(&blocker);

    // Rolled back to the most recent successful snapshot, in memory and on disk.
    assert_eq!(current, snapshot);
    assert_eq!(&*saved, &snapshot);
    assert!(!current.is_sidebar_section_collapsed(SidebarSection::Drives));
    assert_eq!(AppSettings::load(), snapshot);

    // A subsequent independent edit saves cleanly and does not carry the rejected one.
    current.toggle_sidebar_section_collapsed(SidebarSection::QuickAccess);
    persist_preferences(&mut current, &mut saved).expect("independent preference save");
    let mut expected = snapshot.clone();
    expected.toggle_sidebar_section_collapsed(SidebarSection::QuickAccess);
    assert_eq!(current, expected);
    assert_eq!(&*saved, &expected);

    let reloaded = AppSettings::load();
    assert_eq!(reloaded, expected);
    assert_ne!(reloaded, rejected);
    assert!(reloaded.is_sidebar_section_collapsed(SidebarSection::Pinned));
    assert!(reloaded.is_sidebar_section_collapsed(SidebarSection::QuickAccess));
    assert!(!reloaded.is_sidebar_section_collapsed(SidebarSection::Drives));
}
