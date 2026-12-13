//! Fields of the kernel's mount tables (`/proc/self/mounts`, `/proc/self/mountinfo`).

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

/// The space-separated fields of a mount-table line. The kernel writes names byte for byte
/// (only space, tab, line break and `\` are escaped), so a name may not be UTF-8.
pub fn mount_fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|&byte| byte == b' ')
        .filter(|field| !field.is_empty())
}

/// Unescapes octal sequences used in `/proc/mounts` (e.g. `\040` for space).
pub fn unescape_proc_mount_field(bytes: &[u8]) -> OsString {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
        {
            let d1 = bytes[i + 1] - b'0';
            let d2 = bytes[i + 2] - b'0';
            let d3 = bytes[i + 3] - b'0';
            if d1 <= 3 && d2 <= 7 && d3 <= 7 {
                out.push((d1 << 6) | (d2 << 3) | d3);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    OsString::from_vec(out)
}

/// The mount points in `/proc/self/mounts` (bind mounts included).
pub fn mount_points() -> std::io::Result<HashSet<PathBuf>> {
    Ok(mount_points_in(&std::fs::read("/proc/self/mounts")?))
}

/// The mount points in mount-table bytes.
pub fn mount_points_in(mounts: &[u8]) -> HashSet<PathBuf> {
    mounts
        .split(|&b| b == b'\n')
        .filter_map(|line| mount_fields(line).nth(1))
        .map(|field| PathBuf::from(unescape_proc_mount_field(field)))
        .collect()
}

/// The mount IDs by mount point in mountinfo bytes. For stacked mounts on the
/// same point, the last mount wins.
pub fn mount_ids_in(mountinfo: &[u8]) -> HashMap<PathBuf, u64> {
    let mut ids = HashMap::new();
    for line in mountinfo.split(|&b| b == b'\n') {
        let mut fields = mount_fields(line);
        let Some(id_field) = fields.next() else {
            continue;
        };
        let Some(path_field) = fields.nth(3) else {
            continue;
        };
        let Ok(id_text) = std::str::from_utf8(id_field) else {
            continue;
        };
        let Ok(id) = id_text.parse::<u64>() else {
            continue;
        };
        ids.insert(PathBuf::from(unescape_proc_mount_field(path_field)), id);
    }
    ids
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt as _;

    use super::*;

    #[test]
    fn control_bytes_in_mount_names_do_not_split_fields() {
        let points =
            mount_points_in(b"dev /mnt/test\rend ext4 rw 0 0\ndev /mnt/test\x0cend ext4 rw 0 0\n");
        assert_eq!(
            points,
            HashSet::from([
                PathBuf::from("/mnt/test\rend"),
                PathBuf::from("/mnt/test\x0cend")
            ])
        );
        let mut fields =
            mount_fields(b"646 395 259:2 /src\rname /mnt/test\x0cend rw - ext4 dev rw");
        assert_eq!(fields.nth(4), Some(b"/mnt/test\x0cend".as_slice()));
    }

    #[test]
    fn mount_ids_keep_last_stacked_and_unescape_paths() {
        let ids = mount_ids_in(
            b"30 1 8:1 / / rw - ext4 /dev/sda1 rw\n31 30 0:5 / /mnt/raw\\040space rw shared:1 - tmpfs tmpfs rw\n32 30 0:6 / /mnt/plain rw - tmpfs tmpfs rw\n33 32 0:7 / /mnt/plain rw - tmpfs tmpfs rw\n",
        );
        assert_eq!(
            ids,
            HashMap::from([
                (PathBuf::from("/"), 30),
                (PathBuf::from("/mnt/raw space"), 31),
                (PathBuf::from("/mnt/plain"), 33),
            ])
        );
    }

    /// A mount point whose name is not UTF-8 is listed byte for byte.
    #[test]
    fn mount_points_keep_names_that_are_not_utf8() {
        let points =
            mount_points_in(b"/dev/sda1 / ext4 rw 0 0\nt /mnt/caf\xe9\\040x tmpfs rw 0 0\n");
        let expected = [
            "/".into(),
            PathBuf::from(std::ffi::OsStr::from_bytes(b"/mnt/caf\xe9 x")),
        ];
        assert_eq!(points, expected.into_iter().collect());
    }
}
