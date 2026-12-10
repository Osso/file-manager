use std::path::{Path, PathBuf};

use file_manager_core::{KnownFolder, KnownFolderKind, VolumeInfo};

/// Whether `path` itself is the root of a mount, a bind mount on the same drive included (a
/// device-number check misses those). A link is not followed.
pub fn is_mount_root(path: &Path) -> std::io::Result<bool> {
    use std::os::unix::ffi::OsStrExt as _;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut stx = std::mem::MaybeUninit::<libc::statx>::uninit();
    // SAFETY: `c_path` is NUL-terminated and `stx` is a writable statx buffer.
    let rc = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            c_path.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
            0,
            stx.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: statx returned 0, so it filled the buffer.
    let stx = unsafe { stx.assume_init() };
    // A positive bit flag (0x2000) that libc types as c_int.
    let mount_root = libc::STATX_ATTR_MOUNT_ROOT as u64;
    if stx.stx_attributes_mask & mount_root == 0 {
        return Err(std::io::Error::other(
            "this kernel does not report mount points (statx STATX_ATTR_MOUNT_ROOT)",
        ));
    }
    Ok(stx.stx_attributes & mount_root != 0)
}

/// Wakes when a drive is mounted or unmounted. The kernel marks `/proc/self/mounts` with
/// `POLLPRI` at each change of the mount table.
pub struct MountWatcher {
    mounts: std::fs::File,
}

impl MountWatcher {
    pub fn open() -> std::io::Result<Self> {
        Ok(Self {
            mounts: std::fs::File::open("/proc/self/mounts")?,
        })
    }

    /// Waits up to `timeout` for a mount table change; `Ok(true)` when there was one.
    pub fn wait(&self, timeout: std::time::Duration) -> std::io::Result<bool> {
        use std::os::fd::AsRawFd as _;
        let mut fd = libc::pollfd {
            fd: self.mounts.as_raw_fd(),
            events: libc::POLLPRI,
            revents: 0,
        };
        let timeout_ms = libc::c_int::try_from(timeout.as_millis()).unwrap_or(libc::c_int::MAX);
        // SAFETY: one valid pollfd, owned by this frame.
        match unsafe { libc::poll(&mut fd, 1, timeout_ms) } {
            -1 => {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    Ok(false)
                } else {
                    Err(err)
                }
            }
            0 => Ok(false),
            _ => Ok(fd.revents & libc::POLLPRI != 0),
        }
    }
}

/// Returns the list of standard user Quick Access folders available on this machine.
pub fn list_known_folders() -> Vec<KnownFolder> {
    let candidates: [(KnownFolderKind, &str, Option<PathBuf>); 6] = [
        (KnownFolderKind::Desktop, "Desktop", dirs::desktop_dir()),
        (
            KnownFolderKind::Downloads,
            "Downloads",
            dirs::download_dir(),
        ),
        (
            KnownFolderKind::Documents,
            "Documents",
            dirs::document_dir(),
        ),
        (KnownFolderKind::Pictures, "Pictures", dirs::picture_dir()),
        (KnownFolderKind::Music, "Music", dirs::audio_dir()),
        (KnownFolderKind::Videos, "Videos", dirs::video_dir()),
    ];

    candidates
        .into_iter()
        .filter_map(|(kind, name, path_opt)| {
            let path = path_opt?;
            if path.exists() {
                Some(KnownFolder {
                    kind,
                    name: name.to_string(),
                    path,
                })
            } else {
                None
            }
        })
        .collect()
}

/// The mounted drives, root first; an error when the mount table cannot be read.
pub fn list_volumes() -> Result<Vec<VolumeInfo>, String> {
    linux_impl::list_volumes()
}

mod linux_mounts {
    use std::path::Path;

    use file_manager_core::DriveKind;

    /// Unescapes octal sequences used in `/proc/mounts` (e.g. `\040` for space).
    pub(super) fn unescape_proc_mount_field(raw: &str) -> String {
        let bytes = raw.as_bytes();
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
        String::from_utf8_lossy(&out).into_owned()
    }

    pub(super) fn is_pseudo_fs(fs_type: &str) -> bool {
        matches!(
            fs_type,
            "proc"
                | "sysfs"
                | "devtmpfs"
                | "devpts"
                | "tmpfs"
                | "cgroup"
                | "cgroup2"
                | "pstore"
                | "bpf"
                | "tracefs"
                | "debugfs"
                | "securityfs"
                | "configfs"
                | "fusectl"
                | "hugetlbfs"
                | "mqueue"
                | "autofs"
                | "rpc_pipefs"
                | "overlay"
                | "squashfs"
                | "nsfs"
                | "efivarfs"
                | "ramfs"
                | "binfmt_misc"
                | "selinuxfs"
                | "fuse.portal"
                | "fuse.lxcfs"
                | "fuse.snapfuse"
        )
    }

    pub(super) fn is_internal_mount_point(mount: &str) -> bool {
        // System folders, and anything mounted below them; "/bootdata" is not "/boot".
        const INTERNAL: &[&str] = &[
            "/proc",
            "/sys",
            "/dev",
            "/boot",
            "/snap",
            "/var/snap",
            "/var/lib/docker",
            "/var/lib/containers",
            "/var/lib/flatpak",
            "/run/docker",
            "/run/user",
            "/run/credentials",
            "/run/snapd",
        ];
        mount == "/run"
            || INTERNAL.iter().any(|root| {
                mount
                    .strip_prefix(root)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }

    pub(super) fn classify_linux_drive_kind(
        device: &str,
        mount_point: &str,
        fs_type: &str,
    ) -> DriveKind {
        let fs_lower = fs_type.to_ascii_lowercase();
        if matches!(
            fs_lower.as_str(),
            "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "sshfs" | "fuse.sshfs" | "davfs" | "9p"
        ) || device.starts_with("//")
        {
            return DriveKind::Network;
        }
        if matches!(fs_lower.as_str(), "iso9660" | "udf") {
            return DriveKind::Optical;
        }
        if mount_point.starts_with("/media/") || mount_point.starts_with("/run/media/") {
            return DriveKind::Removable;
        }
        if let Some(dev_name) = device.strip_prefix("/dev/") {
            let base = dev_name.trim_end_matches(|c: char| c.is_ascii_digit());
            let base = base.strip_suffix('p').unwrap_or(base);
            let removable_sys = format!("/sys/block/{base}/removable");
            if let Ok(content) = std::fs::read_to_string(&removable_sys)
                && content.trim() == "1"
            {
                return DriveKind::Removable;
            }
        }
        DriveKind::Fixed
    }

    pub(super) fn label_for_mount(mount_point: &str) -> String {
        if mount_point == "/" {
            return "Root".to_string();
        }
        Path::new(mount_point)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| mount_point.to_string())
    }
}

mod linux_impl {
    use std::collections::{HashMap, HashSet};
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use file_manager_core::VolumeInfo;

    use super::linux_mounts::{
        classify_linux_drive_kind, is_internal_mount_point, is_pseudo_fs, label_for_mount,
        unescape_proc_mount_field,
    };

    fn query_statvfs(path: &Path) -> Option<(u64, u64)> {
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } != 0 {
            return None;
        }
        let unit = if st.f_frsize > 0 {
            st.f_frsize as u64
        } else {
            st.f_bsize as u64
        };
        let total = (st.f_blocks as u64).saturating_mul(unit);
        let free = (st.f_bavail as u64).saturating_mul(unit);
        Some((total, free))
    }

    fn disk_labels_by_device() -> HashMap<PathBuf, String> {
        let mut map = HashMap::new();
        let Ok(rd) = std::fs::read_dir("/dev/disk/by-label") else {
            return map;
        };
        for entry in rd.flatten() {
            let label_raw = entry.file_name().to_string_lossy().into_owned();
            let label = label_raw.replace("\\x20", " ");
            if let Ok(target) = std::fs::canonicalize(entry.path()) {
                map.insert(target, label);
            }
        }
        map
    }

    /// `(device, mount point, filesystem type)` of a `/proc/mounts` line, unescaped; `None` for
    /// a pseudo filesystem, an internal mount point, or a short line.
    fn parse_mount_line(line: &str) -> Option<(String, String, &str)> {
        let mut parts = line.split_whitespace();
        let (dev_raw, mount_raw, fs_type) = (parts.next()?, parts.next()?, parts.next()?);
        if is_pseudo_fs(fs_type) {
            return None;
        }
        let mount_point = unescape_proc_mount_field(mount_raw);
        if is_internal_mount_point(&mount_point) {
            return None;
        }
        Some((unescape_proc_mount_field(dev_raw), mount_point, fs_type))
    }

    /// "Root" for `/`, else the disk label of `device`, else a name made from the mount point.
    fn volume_label(
        device: &str,
        mount_point: &str,
        by_label: &HashMap<PathBuf, String>,
    ) -> String {
        if mount_point == "/" {
            return "Root".to_string();
        }
        std::fs::canonicalize(device)
            .ok()
            .and_then(|canon| by_label.get(&canon).cloned())
            .unwrap_or_else(|| label_for_mount(mount_point))
    }

    pub fn list_volumes() -> Result<Vec<VolumeInfo>, String> {
        let content = std::fs::read_to_string("/proc/mounts")
            .map_err(|e| format!("Cannot list drives: /proc/mounts: {e}"))?;
        let by_label = disk_labels_by_device();
        let mut seen_mounts: HashSet<String> = HashSet::new();
        let mut seen_devices: HashSet<String> = HashSet::new();
        let mut volumes: Vec<VolumeInfo> = Vec::new();

        for line in content.lines() {
            let Some((device, mount_point, fs_type)) = parse_mount_line(line) else {
                continue;
            };
            // Skip duplicate bind-mounts of the same block device (keep first / root mount).
            if seen_mounts.contains(&mount_point)
                || (device.starts_with("/dev/") && seen_devices.contains(&device))
            {
                continue;
            }

            // Unmounted since the table was read, or not a real drive: a later line for the same
            // mount point or device may still be one.
            let root_path = PathBuf::from(&mount_point);
            let Some((total_bytes, free_bytes)) = query_statvfs(&root_path) else {
                continue;
            };
            if total_bytes == 0 {
                continue;
            }
            seen_mounts.insert(mount_point.clone());
            if device.starts_with("/dev/") {
                seen_devices.insert(device.clone());
            }

            let kind = classify_linux_drive_kind(&device, &mount_point, fs_type);
            let label = volume_label(&device, &mount_point, &by_label);
            volumes.push(VolumeInfo {
                root_path,
                short_name: mount_point,
                label,
                file_system: fs_type.to_ascii_uppercase(),
                kind,
                total_bytes,
                free_bytes,
            });
        }

        volumes.sort_by(|a, b| {
            let a_root = a.short_name == "/";
            let b_root = b.short_name == "/";
            b_root
                .cmp(&a_root)
                .then_with(|| a.short_name.cmp(&b.short_name))
        });
        Ok(volumes)
    }
}

/// A locked Linux LUKS encrypted block device that can be unlocked via `udisksctl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedLuksVolume {
    /// Device node path (e.g. `"/dev/nvme0n1p3"` or `"/dev/sdb1"`).
    pub device: String,
    /// Short kernel device name (e.g. `"sdb1"`).
    pub name: String,
    /// Optional partition/LUKS label.
    pub label: String,
    /// Device size in bytes.
    pub size_bytes: u64,
}

impl LockedLuksVolume {
    pub fn display_title(&self) -> String {
        if !self.label.trim().is_empty() {
            format!("{} ({})", self.label.trim(), self.name)
        } else {
            format!("Encrypted ({})", self.name)
        }
    }
}

/// Parses `lsblk -J -b -o NAME,PATH,FSTYPE,SIZE,LABEL,MOUNTPOINT` output and returns all
/// locked `crypto_LUKS` volumes that do not currently have an unlocked child mapping.
pub fn parse_lsblk_locked_luks_json(json: &str) -> Result<Vec<LockedLuksVolume>, String> {
    let root = serde_json::from_str::<serde_json::Value>(json)
        .map_err(|e| format!("Cannot list encrypted drives: lsblk output: {e}"))?;
    let devs = root
        .get("blockdevices")
        .and_then(|v| v.as_array())
        .ok_or("Cannot list encrypted drives: lsblk output has no blockdevices list")?;
    let mut out = Vec::new();
    collect_locked_luks_nodes(devs, &mut out);
    Ok(out)
}

fn collect_locked_luks_nodes(nodes: &[serde_json::Value], out: &mut Vec<LockedLuksVolume>) {
    for node in nodes {
        let fstype = node
            .get("fstype")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let children = node.get("children").and_then(|v| v.as_array());
        let has_children = children.is_some_and(|c| !c.is_empty());

        if fstype.eq_ignore_ascii_case("crypto_LUKS") && !has_children {
            let name = node
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let device = node
                .get("path")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("/dev/{name}"));
            let label = node
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let size_bytes = node
                .get("size")
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                })
                .unwrap_or(0);
            if !device.is_empty() {
                out.push(LockedLuksVolume {
                    device,
                    name,
                    label,
                    size_bytes,
                });
            }
        }

        if let Some(kids) = children {
            collect_locked_luks_nodes(kids, out);
        }
    }
}

/// Parses the mapped `/dev/dm-*` path printed by `udisksctl unlock`.
pub fn parse_udisksctl_unlocked_device(stdout: &str) -> Option<String> {
    let idx = stdout.find(" as ")?;
    let tail = without_final_period(&stdout[idx + 4..]);
    if tail.starts_with("/dev/") {
        Some(tail.to_string())
    } else {
        None
    }
}

/// Parses the mountpoint path printed by `udisksctl mount` (e.g. `Mounted /dev/dm-0 at /run/media/u/Vault.`).
pub fn parse_udisksctl_mountpoint(stdout: &str) -> Option<PathBuf> {
    let idx = stdout.find(" at ")?;
    let tail = without_final_period(&stdout[idx + 4..]);
    if tail.starts_with('/') {
        Some(PathBuf::from(tail))
    } else {
        None
    }
}

/// `text` trimmed, without the one period udisksctl ends its sentence with (a mountpoint named
/// after a label like "Backup." keeps its own).
fn without_final_period(text: &str) -> &str {
    let text = text.trim();
    text.strip_suffix('.').unwrap_or(text)
}

/// Lists currently locked Linux LUKS encrypted partitions via `lsblk`.
pub fn list_locked_luks_volumes() -> Result<Vec<LockedLuksVolume>, String> {
    let out = std::process::Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,PATH,FSTYPE,SIZE,LABEL,MOUNTPOINT"])
        .output()
        .map_err(|e| format!("Cannot list encrypted drives: cannot run lsblk: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "Cannot list encrypted drives: lsblk failed: {}",
            stderr.trim()
        ));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    parse_lsblk_locked_luks_json(&json)
}

/// Unlocks a Linux LUKS block device using `udisksctl unlock` (passing the passphrase over stdin
/// so it never appears in process arguments) and mounts the resulting cleartext volume.
/// Returns the mountpoint.
pub fn unlock_and_mount_luks(device: &str, passphrase: &str) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    // The replies are parsed, so they must not be translated.
    let mut unlock = Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args([
            "unlock",
            "--no-user-interaction",
            "-b",
            device,
            "--key-file",
            "/dev/stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("Cannot run udisksctl ({e}). Install udisks2 to unlock LUKS volumes.")
        })?;

    // Dropping stdin after the write closes it, so udisksctl sees the end of the key.
    let key_written = unlock
        .stdin
        .take()
        .expect("udisksctl stdin is piped")
        .write_all(passphrase.as_bytes());
    let unlock_out = unlock
        .wait_with_output()
        .map_err(|e| format!("udisksctl unlock failed: {e}"))?;
    if !unlock_out.status.success() {
        let stderr = String::from_utf8_lossy(&unlock_out.stderr);
        let msg = stderr.trim();
        return Err(if msg.is_empty() {
            format!("Failed unlocking {device} — check passphrase.")
        } else {
            format!("LUKS unlock failed: {msg}")
        });
    }
    // udisksctl's own error above explains a failed unlock better than the broken pipe.
    key_written.map_err(|e| format!("Failed to pass the passphrase to udisksctl: {e}"))?;

    let unlock_stdout = String::from_utf8_lossy(&unlock_out.stdout);
    // Without the unlocked device it cannot be mounted, so it is locked again like a failed mount.
    let Some(mapped_dev) = parse_udisksctl_unlocked_device(&unlock_stdout) else {
        return Err(format!(
            "Unlocked {device}, but udisksctl did not name the unlocked device: {}. {}",
            unlock_stdout.trim(),
            lock_luks(device)
        ));
    };

    // An unlocked drive that is not mounted is listed nowhere, so a failed mount locks it again
    // and the unlock can be tried once more. A mounted one shows in Drives even when its
    // mountpoint cannot be read from the reply below.
    let mount_out = match Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args(["mount", "--no-user-interaction", "-b", &mapped_dev])
        .output()
    {
        Ok(out) if out.status.success() => out,
        failed => {
            let cause = match failed {
                Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
                Err(e) => format!("cannot run udisksctl: {e}"),
            };
            return Err(format!(
                "Unlocked {device} ({mapped_dev}), but mounting failed: {cause}. {}",
                lock_luks(device)
            ));
        }
    };
    let mount_stdout = String::from_utf8_lossy(&mount_out.stdout);
    parse_udisksctl_mountpoint(&mount_stdout).ok_or_else(|| {
        format!(
            "Mounted {mapped_dev}, but udisksctl did not name the mountpoint: {}",
            mount_stdout.trim()
        )
    })
}

/// The device mounted at `mount_point` in mount-table text (`/proc/self/mounts`); the last
/// matching line wins, as a later mount hides an earlier one.
fn mount_source(mounts: &str, mount_point: &Path) -> Option<String> {
    use linux_mounts::unescape_proc_mount_field;
    mounts.lines().rev().find_map(|line| {
        let mut parts = line.split_whitespace();
        let device = unescape_proc_mount_field(parts.next()?);
        let mount = unescape_proc_mount_field(parts.next()?);
        (Path::new(&mount) == mount_point).then_some(device)
    })
}

/// The LUKS device that the dm-crypt mapping `device` unlocks, read from sysfs; `None` for a
/// device that is not such a mapping.
fn crypt_backing_device(device: &str) -> Option<String> {
    let node = std::fs::canonicalize(device).ok()?;
    let sys = Path::new("/sys/class/block").join(node.file_name()?);
    let uuid = std::fs::read_to_string(sys.join("dm/uuid")).ok()?;
    if !uuid.starts_with("CRYPT-") {
        return None;
    }
    let backing = std::fs::read_dir(sys.join("slaves"))
        .ok()?
        .flatten()
        .next()?;
    Some(format!("/dev/{}", backing.file_name().to_str()?))
}

/// Runs `udisksctl <args>` without interaction; the error is udisksctl's own message.
fn run_udisksctl(args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args(args)
        .arg("--no-user-interaction")
        .output()
        .map_err(|e| format!("Cannot run udisksctl ({e}). Install udisks2 to unmount drives."))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(match stderr.trim() {
        "" => format!("udisksctl {} {}", args[0], out.status),
        msg => msg.to_string(),
    })
}

/// Unmounts the drive mounted at `mount_point`, locks it again when it is an unlocked LUKS
/// drive, and with `eject` powers the drive off so it can be removed.
pub fn unmount_volume(mount_point: &Path, eject: bool) -> Result<(), String> {
    let mounts = std::fs::read_to_string("/proc/self/mounts")
        .map_err(|e| format!("Cannot read the mount table: {e}"))?;
    let device = mount_source(&mounts, mount_point)
        .filter(|device| device.starts_with("/dev/"))
        .ok_or_else(|| format!("{} is not a mounted drive.", mount_point.display()))?;
    let luks = crypt_backing_device(&device);
    run_udisksctl(&["unmount", "-b", &device])
        .map_err(|e| format!("Cannot unmount {}: {e}", mount_point.display()))?;
    if let Some(luks) = &luks {
        run_udisksctl(&["lock", "-b", luks])
            .map_err(|e| format!("Unmounted, but locking {luks} failed: {e}"))?;
    }
    if eject {
        let drive = luks.as_deref().unwrap_or(&device);
        run_udisksctl(&["power-off", "-b", drive])
            .map_err(|e| format!("Unmounted, but powering the drive off failed: {e}"))?;
    }
    Ok(())
}

/// Locks `device` again; says whether that worked, for the error that called for it.
fn lock_luks(device: &str) -> String {
    let locked = std::process::Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args(["lock", "--no-user-interaction", "-b", device])
        .output();
    match locked {
        Ok(out) if out.status.success() => "It is locked again.".to_string(),
        Ok(out) => format!(
            "Locking it again failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("Locking it again failed: {e}"),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_mount_source_is_the_last_mount_on_that_folder() {
        let mounts = "/dev/sda1 / ext4 rw 0 0\n\
                      /dev/sdb1 /run/media/me/My\\040Stick vfat rw 0 0\n\
                      /dev/sdc1 /mnt/data ext4 rw 0 0\n\
                      /dev/sdd1 /mnt/data ext4 rw 0 0\n";
        let source = |mount: &str| super::mount_source(mounts, std::path::Path::new(mount));
        assert_eq!(
            source("/run/media/me/My Stick").as_deref(),
            Some("/dev/sdb1")
        );
        assert_eq!(source("/mnt/data").as_deref(), Some("/dev/sdd1"));
        assert_eq!(source("/mnt"), None);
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
            linux_mounts::unescape_proc_mount_field(r"/media/user/My\040Drive"),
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
}
