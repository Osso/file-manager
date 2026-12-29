#[test]
fn the_mount_source_is_the_last_mount_on_that_folder() {
    let mounts = b"/dev/sda1 / ext4 rw 0 0\n\
                  /dev/sdb1 /run/media/me/My\\040Stick vfat rw 0 0\n\
                  /dev/sdc1 /mnt/data ext4 rw 0 0\n\
                  /dev/sdd1 /mnt/data ext4 rw 0 0\n\
                  /dev/sde1 /mnt/caf\xe9 ext4 rw 0 0\n";
    let source = |mount: &str| super::mount_source(mounts, std::path::Path::new(mount));
    assert_eq!(
        source("/run/media/me/My Stick").as_deref(),
        Some("/dev/sdb1")
    );
    assert_eq!(source("/mnt/data").as_deref(), Some("/dev/sdd1"));
    assert_eq!(source("/mnt"), None);
    assert_eq!(
        super::mount_source(mounts, &non_utf8_path(b"/mnt/caf\xe9")).as_deref(),
        Some("/dev/sde1")
    );
}

/// Two mounts stacked on one folder: only the later one is in effect, so the drive list
/// keeps that line (the one Unmount acts on) and drops the hidden one.
#[test]
fn a_hidden_mount_is_not_listed() {
    let mounts = b"/dev/sda1 / ext4 rw 0 0\n\
                  /dev/sdc1 /mnt/data ext4 rw 0 0\n\
                  /dev/sdb1 /mnt/usb vfat rw 0 0\n\
                  /dev/sdd1 /mnt/data ext4 rw 0 0\n";
    assert_eq!(
        super::linux_mounts::visible_mount_lines(mounts),
        [
            &b"/dev/sda1 / ext4 rw 0 0"[..],
            b"/dev/sdb1 /mnt/usb vfat rw 0 0",
            b"/dev/sdd1 /mnt/data ext4 rw 0 0",
        ]
    );
}

fn non_utf8_path(bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    std::path::PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

/// A mount made in a private namespace (`unshare -rm`) wakes the watcher there.
#[test]
fn the_mount_watcher_wakes_on_a_mount() {
    if std::env::var_os("FM_MOUNT_WATCH_CHILD").is_some() {
        let watcher = MountWatcher::open().unwrap();
        let quiet = watcher.wait(std::time::Duration::from_millis(50)).unwrap();
        let dir = std::env::temp_dir().join(format!("fm-mount-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mounted = std::process::Command::new("mount")
            .args(["-t", "tmpfs", "none"])
            .arg(&dir)
            .status()
            .unwrap();
        let woke = watcher.wait(std::time::Duration::from_secs(5)).unwrap();
        let unmounted = std::process::Command::new("umount")
            .arg(&dir)
            .status()
            .unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert!(!quiet && mounted.success() && unmounted.success());
        assert!(woke);
        return;
    }
    let out = std::process::Command::new("unshare")
        .arg("-rm")
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "volumes::tests::the_mount_watcher_wakes_on_a_mount",
        ])
        .env("FM_MOUNT_WATCH_CHILD", "1")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    // A wrong test name runs nothing and still exits 0.
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

use super::*;
use file_manager_core::DriveKind;

#[test]
fn parses_lsblk_luks_and_udisksctl_output() {
    let json = r#"{
        "blockdevices": [
            {
                "name": "sdb",
                "path": "/dev/sdb",
                "fstype": null,
                "size": 1000000000,
                "label": null,
                "children": [
                    {
                        "name": "sdb1",
                        "path": "/dev/sdb1",
                        "fstype": "crypto_LUKS",
                        "size": 500000000,
                        "label": "Vault"
                    },
                    {
                        "name": "sdb2",
                        "path": "/dev/sdb2",
                        "fstype": "crypto_LUKS",
                        "size": 500000000,
                        "label": "AlreadyOpen",
                        "children": [
                            {"name": "luks-open", "path": "/dev/mapper/luks-open", "fstype": "ext4"}
                        ]
                    }
                ]
            }
        ]
    }"#;
    let locked = parse_lsblk_unmounted_json(json).unwrap();
    assert!(parse_lsblk_unmounted_json("not json").is_err());
    // JSON without the device list is an error, not "no encrypted drives".
    assert!(parse_lsblk_unmounted_json("{}").is_err());
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].device, "/dev/sdb1");
    assert_eq!(locked[0].label, "Vault");
    assert_eq!(locked[0].size_bytes, 500_000_000);

    // Older lsblk: no PATH column and SIZE as a string.
    let old = parse_lsblk_unmounted_json(
        r#"{"blockdevices": [{"name": "sdc1", "fstype": "crypto_LUKS", "size": "4096"}]}"#,
    )
    .unwrap();
    assert_eq!(old[0].device, "/dev/sdc1");
    assert_eq!((old[0].label.as_str(), old[0].size_bytes), ("", 4096));

    assert!(locked[0].locked && old[0].locked);

    assert_eq!(
        parse_udisksctl_unlocked_device("Unlocked /dev/sdb1 as /dev/dm-0.\n").as_deref(),
        Some("/dev/dm-0")
    );
    assert_eq!(
        parse_udisksctl_mountpoint("Mounted /dev/dm-0 at /run/media/arch/Vault.\n"),
        Some(PathBuf::from("/run/media/arch/Vault"))
    );
    assert_eq!(
        parse_udisksctl_mountpoint("Mounted /dev/dm-0 at /run/media/arch/Backup..\n"),
        Some(PathBuf::from("/run/media/arch/Backup."))
    );
}

#[test]
fn lists_at_least_one_volume() {
    let vols = list_volumes().unwrap();
    assert!(!vols.is_empty());
}

#[test]
fn drive_labels_are_unescaped_from_udev_names() {
    let label = |raw: &[u8]| linux_mounts::unescape_udev_label(raw);
    assert_eq!(label(br"Backup\x20\x282023\x29"), "Backup (2023)");
    assert_eq!(label("Données\\x2fPhotos".as_bytes()), "Données/Photos");
    // A backslash that starts no escape stays.
    assert_eq!(label(br"a\xZZ\"), r"a\xZZ\");
}

#[test]
fn unescapes_and_filters_linux_proc_mounts() {
    assert_eq!(
        linux_mounts::unescape_proc_mount_field(br"/media/user/My\040Drive"),
        "/media/user/My Drive"
    );
    assert!(linux_mounts::is_pseudo_fs("proc"));
    assert!(linux_mounts::is_pseudo_fs("tmpfs"));
    assert!(!linux_mounts::is_pseudo_fs("ext4"));
    assert!(!linux_mounts::is_pseudo_fs("btrfs"));
    assert!(linux_mounts::is_internal_mount_point("/snap/core/123"));
    assert!(!linux_mounts::is_internal_mount_point("/"));
    assert!(!linux_mounts::is_internal_mount_point("/home"));
    assert!(linux_mounts::is_internal_mount_point("/boot"));
    assert!(linux_mounts::is_internal_mount_point("/boot/efi"));
    assert!(linux_mounts::is_internal_mount_point("/run/user/1000/doc"));
    // A user's own mount whose name only starts like a system folder.
    assert!(!linux_mounts::is_internal_mount_point("/bootdata"));
    assert!(!linux_mounts::is_internal_mount_point("/devices"));
    assert!(!linux_mounts::is_internal_mount_point("/run/userdata"));
    assert_eq!(
        linux_mounts::classify_linux_drive_kind("//nas/share", "/mnt/nas", "cifs"),
        DriveKind::Network
    );
    assert_eq!(
        linux_mounts::classify_linux_drive_kind("/dev/sdb1", "/media/user/USB", "vfat"),
        DriveKind::Removable
    );
    assert_eq!(linux_mounts::label_for_mount("/"), "Root");
    assert_eq!(linux_mounts::label_for_mount("/mnt/games"), "games");
}

/// Only removable drives: an unmounted partition of a built-in one is a system partition.
#[test]
fn lists_unmounted_file_systems_of_removable_drives() {
    let json = r#"{"blockdevices": [
        {"name": "sda", "fstype": null, "mountpoint": null, "rm": true, "hotplug": false,
         "children": [
            {"name": "sda1", "fstype": "exfat", "label": "CARD", "mountpoint": null, "rm": true, "hotplug": false},
            {"name": "sda2", "fstype": "swap", "mountpoint": null, "rm": true, "hotplug": false},
            {"name": "sda3", "fstype": "LVM2_member", "mountpoint": null, "rm": true, "hotplug": false}]},
        {"name": "sdb", "fstype": "vfat", "label": null, "mountpoint": null, "rm": false, "hotplug": true},
        {"name": "sdc", "fstype": "vfat", "label": "OPEN", "mountpoint": "/run/media/u/OPEN", "rm": true, "hotplug": true},
        {"name": "nvme0n1p5", "fstype": "ext2", "mountpoint": null, "rm": false, "hotplug": false}
    ]}"#;
    let drives = parse_lsblk_unmounted_json(json).unwrap();
    let titles: Vec<_> = drives
        .iter()
        .map(|d| (d.display_title(), d.locked))
        .collect();
    assert_eq!(
        titles,
        [
            ("CARD (sda1)".to_string(), false),
            ("Drive (sdb)".to_string(), false)
        ]
    );
}

#[test]
fn only_udev_events_of_block_devices_relist_the_drives() {
    assert!(is_drive_event(
        b"libudev\0\xfe\xed\0ACTION=add\0SUBSYSTEM=block\0DEVNAME=/dev/sdb\0"
    ));
    assert!(!is_drive_event(
        b"libudev\0ACTION=add\0SUBSYSTEM=usb\0NAME=SUBSYSTEM=block\0"
    ));
}

/// A share whose server is gone held up the drive list, and the reload of other drives with it.
#[test]
fn a_share_that_does_not_answer_is_given_up_and_not_asked_twice() {
    use linux_impl::measure_or_give_up;
    use std::time::Duration;

    let share = Path::new("/test/stalled-share");
    let (answer, wait) = std::sync::mpsc::channel::<()>();
    let short = Duration::from_millis(50);
    let stalled = measure_or_give_up(share, short, move |_| {
        let _ = wait.recv();
        Some((10, 5))
    });
    assert_eq!(stalled, Some((0, 0)));
    let again = measure_or_give_up(share, short, |_| panic!("asked again"));
    assert_eq!(again, Some((0, 0)));

    answer.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while measure_or_give_up(share, Duration::from_secs(5), |_| Some((10, 5))) != Some((10, 5)) {
        assert!(std::time::Instant::now() < deadline, "never asked again");
        std::thread::sleep(Duration::from_millis(5));
    }
}
