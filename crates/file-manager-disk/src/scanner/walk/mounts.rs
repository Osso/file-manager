//! Which mounts below a volume scan's root hold another filesystem.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use file_manager_core::mount_table::{mount_fields, unescape_proc_mount_field};

/// The mount points below `root` that hold another filesystem than `root`'s, read from the
/// running process's mount table.
pub(super) fn read_other_filesystem_mounts(root: &Path) -> Result<HashSet<PathBuf>, String> {
    let mountinfo = std::fs::read("/proc/self/mountinfo")
        .map_err(|err| format!("Cannot read the mount table /proc/self/mountinfo: {err}"))?;
    Ok(other_filesystem_mounts(&mountinfo, root))
}

/// The mount points below `root` that hold another filesystem than `root`'s, in
/// `/proc/self/mountinfo` text. A filesystem is a superblock (the `major:minor` field), not a
/// device number: btrfs gives each subvolume its own `st_dev`, so `/home` on a subvolume of
/// the root's btrfs belongs to the root volume, as the drive list counts it. The last line for
/// a mount point wins, as a later mount hides an earlier one.
fn other_filesystem_mounts(mountinfo: &[u8], root: &Path) -> HashSet<PathBuf> {
    let superblocks: HashMap<PathBuf, &[u8]> = mountinfo
        .split(|&b| b == b'\n')
        .filter_map(|line| {
            let mut fields = mount_fields(line).skip(2);
            let superblock = fields.next()?;
            let mount_point = PathBuf::from(unescape_proc_mount_field(fields.nth(1)?));
            Some((mount_point, superblock))
        })
        .collect();
    let Some(root_superblock) = superblocks
        .iter()
        .filter(|(mount_point, _)| root.starts_with(mount_point))
        .max_by_key(|(mount_point, _)| mount_point.as_os_str().len())
        .map(|(_, superblock)| *superblock)
    else {
        return HashSet::new();
    };
    superblocks
        .iter()
        .filter(|(mount_point, superblock)| {
            **superblock != root_superblock && mount_point.starts_with(root) && *mount_point != root
        })
        .map(|(mount_point, _)| mount_point.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// aso's table, shortened: `/`, `/home`, `/syncthing` and `/var/lib/docker` are subvolumes
    /// of one btrfs (superblock 0:36), each with its own `st_dev`. A volume scan of `/` stopped
    /// at all three and showed 129 GiB of a 1.1 TB drive.
    const ASO_MOUNTINFO: &str = "\
42 1 0:36 /@arch / rw,noatime shared:1 - btrfs /dev/nvme0n1p8 rw,subvol=/@arch
57 42 0:36 /@syncthing /syncthing rw,noatime shared:177 - btrfs /dev/nvme0n1p8 rw,subvol=/@syncthing
39 42 0:36 /@home /home rw,noatime shared:183 - btrfs /dev/nvme0n1p8 rw,subvol=/@home
68 42 0:36 /@docker /var/lib/docker rw,noatime shared:189 - btrfs /dev/nvme0n1p8 rw,subvol=/@docker
24 42 0:22 / /proc rw,nosuid shared:5 - proc proc rw
30 42 0:5 / /dev rw,nosuid shared:2 - devtmpfs dev rw
31 30 0:25 / /dev/shm rw,nosuid shared:3 - tmpfs tmpfs rw
75 42 259:1 / /boot rw,relatime shared:41 - vfat /dev/nvme0n1p1 rw
80 39 0:60 / /home/osso/My\\040Mount rw - fuse.sshfs host:/ rw
";

    fn sorted(mounts: HashSet<PathBuf>) -> Vec<PathBuf> {
        let mut mounts: Vec<PathBuf> = mounts.into_iter().collect();
        mounts.sort();
        mounts
    }

    #[test]
    fn subvolumes_of_the_root_filesystem_are_part_of_its_volume() {
        let other = other_filesystem_mounts(ASO_MOUNTINFO.as_bytes(), Path::new("/"));
        let expected: Vec<PathBuf> = ["/boot", "/dev", "/dev/shm", "/home/osso/My Mount", "/proc"]
            .map(PathBuf::from)
            .into();
        assert_eq!(sorted(other), expected);
    }

    #[test]
    fn a_root_below_a_mount_point_takes_that_mounts_filesystem() {
        let other = other_filesystem_mounts(ASO_MOUNTINFO.as_bytes(), Path::new("/dev"));
        assert_eq!(sorted(other), vec![PathBuf::from("/dev/shm")]);
        let other = other_filesystem_mounts(ASO_MOUNTINFO.as_bytes(), Path::new("/home/osso"));
        assert_eq!(sorted(other), vec![PathBuf::from("/home/osso/My Mount")]);
    }

    #[test]
    fn a_later_mount_hides_an_earlier_one_at_the_same_point() {
        let table =
            format!("{ASO_MOUNTINFO}90 42 0:36 /@data /boot rw - btrfs /dev/nvme0n1p8 rw\n");
        let other = other_filesystem_mounts(table.as_bytes(), Path::new("/"));
        assert!(!other.contains(Path::new("/boot")));
    }
}
