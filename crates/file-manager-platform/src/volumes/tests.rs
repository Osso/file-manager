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

fn non_utf8_path(bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    std::path::PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

/// A mount point whose name is not UTF-8 is listed byte for byte: reading the table as text
/// failed, and the mount watcher stopped.
#[test]
fn mount_points_keep_names_that_are_not_utf8() {
    let points =
        super::mount_points_in(b"/dev/sda1 / ext4 rw 0 0\nt /mnt/caf\xe9\\040x tmpfs rw 0 0\n");
    let expected = ["/".into(), non_utf8_path(b"/mnt/caf\xe9 x")];
    assert_eq!(points, expected.into_iter().collect());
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
    let status = std::process::Command::new("unshare")
        .arg("-rm")
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "volumes::tests::the_mount_watcher_wakes_on_a_mount",
        ])
        .env("FM_MOUNT_WATCH_CHILD", "1")
        .status()
        .unwrap();
    assert!(status.success());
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
    let locked = parse_lsblk_locked_luks_json(json).unwrap();
    assert!(parse_lsblk_locked_luks_json("not json").is_err());
    // JSON without the device list is an error, not "no encrypted drives".
    assert!(parse_lsblk_locked_luks_json("{}").is_err());
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].device, "/dev/sdb1");
    assert_eq!(locked[0].label, "Vault");
    assert_eq!(locked[0].size_bytes, 500_000_000);

    // Older lsblk: no PATH column and SIZE as a string.
    let old = parse_lsblk_locked_luks_json(
        r#"{"blockdevices": [{"name": "sdc1", "fstype": "crypto_LUKS", "size": "4096"}]}"#,
    )
    .unwrap();
    assert_eq!(old[0].device, "/dev/sdc1");
    assert_eq!((old[0].label.as_str(), old[0].size_bytes), ("", 4096));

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
