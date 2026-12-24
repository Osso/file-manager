use super::*;

/// User-approved 2026-12-11: the analyzer's view commands changed hidden state when
/// another pane was active.
#[test]
fn analyzer_view_commands_are_listed_only_in_the_analyzer() {
    let titles = |analyzer_active| -> Vec<String> {
        let ctx = PaletteContext {
            analyzer_active,
            ..PaletteContext::default()
        };
        filtered_palette_items("disk analyzer:", &[], &[], &[], ctx)
            .into_iter()
            .map(|item| item.title.to_string())
            .collect()
    };
    assert!(titles(false).is_empty(), "{:?}", titles(false));
    assert!(titles(true).contains(&"Disk Analyzer: Show / Hide Treemap".to_string()));
    assert_eq!(titles(true).len(), 9);
    let open = filtered_palette_items(
        "open disk space analyzer",
        &[],
        &[],
        &[],
        PaletteContext::default(),
    );
    assert_eq!(open.len(), 1, "opening it stays listed everywhere");
}

/// User decision 2026-12-11: Quick Look with nothing selected and the transfer commands
/// with no job to act on are not listed.
#[test]
fn commands_with_nothing_to_act_on_are_not_listed() {
    let titles = |query: &str, ctx| -> Vec<String> {
        filtered_palette_items(query, &[], &[], &[], ctx)
            .into_iter()
            .map(|item| item.title.to_string())
            .collect()
    };
    let idle = PaletteContext::default();
    assert!(titles("quicklook", idle).is_empty());
    assert!(titles("transfers:", idle).is_empty());
    let selected = PaletteContext {
        has_selection: true,
        ..idle
    };
    assert_eq!(titles("quicklook", selected), ["Toggle QuickLook Preview"]);
    // An extraction runs (not pausable) and a copy has ended.
    let jobs = PaletteContext {
        running_jobs: true,
        finished_jobs: true,
        ..idle
    };
    assert_eq!(
        titles("transfers:", jobs),
        ["Transfers: Cancel All", "Transfers: Clear Finished"]
    );
    let pausable = PaletteContext {
        pausable_jobs: true,
        running_jobs: true,
        ..idle
    };
    assert_eq!(
        titles("transfers:", pausable),
        ["Transfers: Pause / Resume All", "Transfers: Cancel All"]
    );
}

/// Unmount and Eject are listed only for drives they can act on: not for a network
/// mount such as sshfs, which udisksctl cannot unmount.
#[test]
fn unmount_is_listed_only_for_drives_it_can_unmount() {
    let drive = |root: &str, can_unmount| VolumeInfo {
        root_path: root.into(),
        short_name: root.into(),
        label: String::new(),
        file_system: "EXT4".into(),
        kind: file_manager_core::DriveKind::Fixed,
        total_bytes: 0,
        free_bytes: 0,
        can_unmount,
    };
    let volumes = [drive("/mnt/usb", true), drive("/mnt/remote", false)];
    let titles: Vec<String> =
        filtered_palette_items("drive:", &volumes, &[], &[], PaletteContext::default())
            .into_iter()
            .map(|i| i.title.to_string())
            .collect();
    assert_eq!(
        titles,
        [
            "Unmount Drive: Local Disk (/mnt/usb)",
            "Eject Drive: Local Disk (/mnt/usb)"
        ]
    );
}

#[test]
fn every_disk_analyzer_target_has_an_entry() {
    let data = VolumeInfo {
        root_path: "/mnt/data".into(),
        short_name: "/mnt/data".into(),
        label: "Data".into(),
        file_system: "EXT4".into(),
        kind: file_manager_core::DriveKind::Fixed,
        total_bytes: 0,
        free_bytes: 0,
        can_unmount: true,
    };
    let found: Vec<_> = filtered_palette_items(
        "analyze space:",
        std::slice::from_ref(&data),
        &[],
        &[],
        PaletteContext::default(),
    )
    .into_iter()
    .map(|i| (i.title.to_string(), i.cmd))
    .collect();
    assert_eq!(
        found,
        vec![
            (
                "Analyze Space: All Drives".to_string(),
                PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::AllFixedDrives))
            ),
            (
                "Analyze Space: Choose Folder...".to_string(),
                PaletteCommand::Disk(DiskCommand::AnalyzeChosenFolder)
            ),
            (
                "Analyze Space: Data (/mnt/data)".to_string(),
                PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::Volume(data)))
            ),
        ]
    );
}

#[test]
fn each_unmounted_drive_gets_an_unlock_or_mount_entry_found_by_its_label() {
    let vault = UnmountedVolume {
        device: "/dev/sdb1".into(),
        name: "sdb1".into(),
        label: "Vault".into(),
        size_bytes: 500_000_000,
        locked: true,
    };
    let stick = UnmountedVolume {
        device: "/dev/sdc".into(),
        name: "sdc".into(),
        label: "Stick".into(),
        size_bytes: 500_000_000,
        locked: false,
    };
    let drives = [vault.clone(), stick.clone()];
    let mount = filtered_palette_items("mount stick", &[], &drives, &[], PaletteContext::default());
    assert_eq!(mount.len(), 1);
    assert_eq!(mount[0].title.as_ref(), "Mount Drive: Stick (sdc)");
    assert_eq!(mount[0].cmd, PaletteCommand::MountDrive(stick));
    let items =
        filtered_palette_items("unlock vault", &[], &drives, &[], PaletteContext::default());
    let found: Vec<_> = items
        .iter()
        .map(|i| (i.title.to_string(), i.cmd.clone()))
        .collect();
    assert_eq!(
        found,
        vec![(
            "Unlock Encrypted Drive: Vault (sdb1)".to_string(),
            PaletteCommand::MountDrive(vault)
        )]
    );
    assert!(filtered_palette_items("unlock", &[], &[], &[], PaletteContext::default()).is_empty());
}

/// A copy changes a drive's free space and relists the drives: the highlighted "Analyze
/// Space" row of that drive stays highlighted instead of the first row.
#[test]
fn a_drive_row_stays_highlighted_when_its_free_space_changes() {
    let drive = |free_bytes| VolumeInfo {
        root_path: "/mnt/data".into(),
        short_name: "/mnt/data".into(),
        label: "Data".into(),
        file_system: "EXT4".into(),
        kind: file_manager_core::DriveKind::Fixed,
        total_bytes: 1000,
        free_bytes,
        can_unmount: true,
    };
    let highlighted = PaletteCommand::Disk(DiskCommand::AnalyzeTarget(DiskScanTarget::Volume(
        drive(500),
    )));
    let relisted = filtered_palette_items(
        "analyze space:",
        &[drive(400)],
        &[],
        &[],
        PaletteContext::default(),
    );
    assert_eq!(
        relisted[2].title.as_ref(),
        "Analyze Space: Data (/mnt/data)"
    );
    assert_eq!(palette_row_of(&relisted, Some(&highlighted)), 2);
    let all_drives = PaletteCommand::Disk(DiskCommand::AnalyzeChosenFolder);
    assert_eq!(palette_row_of(&relisted, Some(&all_drives)), 1);
    assert_eq!(
        palette_row_of(&[], Some(&highlighted)),
        0,
        "gone: the first row"
    );
}

#[test]
fn same_named_sidebar_commands_show_their_paths_and_keep_their_targets() {
    let places = [
        ("docs".to_string(), Location::local("/work/docs")),
        ("docs".to_string(), Location::local("/personal/docs")),
        ("Music".to_string(), Location::local("/personal/Music")),
    ];
    let commands =
        |query| filtered_palette_items(query, &[], &[], &places, PaletteContext::default());
    let rows = commands("sidebar docs");
    let titles: Vec<_> = rows.iter().map(|row| row.title.as_ref()).collect();
    assert_eq!(
        titles,
        ["Go to docs (/work/docs)", "Go to docs (/personal/docs)"]
    );
    let personal = commands("personal docs");
    assert_eq!(personal.len(), 1);
    assert_eq!(personal[0].cmd, PaletteCommand::GoTo(places[1].1.clone()));
    assert_eq!(commands("sidebar music")[0].title.as_ref(), "Go to Music");
}

/// Matching folds every letter's case, so a lowercase query finds an accented capital.
#[test]
fn a_query_matches_non_ascii_letters_in_any_case() {
    let places = [("Über".to_string(), Location::local("/data/Über"))];
    let titles: Vec<String> =
        filtered_palette_items("go to über", &[], &[], &places, PaletteContext::default())
            .into_iter()
            .map(|i| i.title.to_string())
            .collect();
    assert_eq!(titles, ["Go to Über"]);
}
