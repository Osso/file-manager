use super::*;
use std::fs;

#[test]
fn failed_save_reverts_without_leaking_into_the_next_edit() {
    const CHILD: &str = "FM_SETTINGS_TEST_ROOT";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert_eq!(AppSettings::config_dir(), root.join("file-manager"));
        return check_failed_save(&root);
    }
    let root = std::env::temp_dir().join(format!("fm-settings-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("failed_save_reverts_without_leaking_into_the_next_edit")
        .env(CHILD, &root)
        .env("XDG_CONFIG_HOME", &root)
        .output()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn check_failed_save(root: &Path) {
    let mut current = AppSettings::default();
    let mut saved = Arc::new(current.clone());
    current.show_sidebar = false;
    persist_preferences(&mut current, &mut saved).unwrap();
    let original = current.clone();

    // Block all writes to the config directory without changing config.toml.
    let dir = AppSettings::config_dir();
    let stored = root.join("stored");
    fs::rename(&dir, &stored).unwrap();
    fs::write(&dir, "not a directory").unwrap();
    current.toggle_sidebar_section_collapsed(SidebarSection::Drives);
    assert!(persist_preferences(&mut current, &mut saved).is_err());
    assert_eq!(current, original);
    fs::remove_file(&dir).unwrap();
    fs::rename(stored, dir).unwrap();
    assert_eq!(AppSettings::load(), original);

    current.grid_item_size = 144;
    persist_preferences(&mut current, &mut saved).unwrap();
    assert_eq!(
        AppSettings::load(),
        AppSettings {
            grid_item_size: 144,
            ..original
        }
    );
}
