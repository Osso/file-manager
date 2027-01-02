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

/// Wakes when a drive is mounted or unmounted, plugged in or removed. The kernel marks
/// `/proc/self/mounts` with `POLLPRI` at each change of the mount table; udev sends an event
/// once its database, which `lsblk` reads, has the drive.
pub struct MountWatcher {
    mounts: std::fs::File,
    devices: std::os::fd::OwnedFd,
}

impl MountWatcher {
    /// The error names the source that failed.
    pub fn open() -> Result<Self, String> {
        Ok(Self {
            mounts: std::fs::File::open("/proc/self/mounts")
                .map_err(|err| format!("/proc/self/mounts: {err}"))?,
            devices: open_udev_events().map_err(|err| format!("udev events: {err}"))?,
        })
    }

    /// Waits up to `timeout` for a change; `Ok(true)` when there was one.
    pub fn wait(&self, timeout: std::time::Duration) -> std::io::Result<bool> {
        use std::os::fd::AsRawFd as _;
        let mut fds = [
            (self.mounts.as_raw_fd(), libc::POLLPRI),
            (self.devices.as_raw_fd(), libc::POLLIN),
        ]
        .map(|(fd, events)| libc::pollfd {
            fd,
            events,
            revents: 0,
        });
        let timeout_ms = libc::c_int::try_from(timeout.as_millis()).unwrap_or(libc::c_int::MAX);
        // SAFETY: two valid pollfds, owned by this frame.
        match unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout_ms) } {
            -1 => {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    Ok(false)
                } else {
                    Err(err)
                }
            }
            0 => Ok(false),
            _ => {
                let drive_changed = fds[1].revents != 0 && self.read_drive_events()?;
                Ok(drive_changed || fds[0].revents & libc::POLLPRI != 0)
            }
        }
    }

    /// Reads every waiting udev event; whether one was about a block device.
    fn read_drive_events(&self) -> std::io::Result<bool> {
        use std::os::fd::AsRawFd as _;
        let mut buf = [0u8; 16384];
        let mut drive_changed = false;
        loop {
            // SAFETY: `buf` is writable for its whole length.
            let len = unsafe {
                libc::recv(
                    self.devices.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    0,
                )
            };
            let Ok(len) = usize::try_from(len) else {
                let err = std::io::Error::last_os_error();
                match err.raw_os_error() {
                    Some(libc::EAGAIN) => return Ok(drive_changed),
                    // Events were lost: one may have been about a drive.
                    Some(libc::ENOBUFS) => drive_changed = true,
                    Some(libc::EINTR) => {}
                    _ => return Err(err),
                }
                continue;
            };
            drive_changed |= is_drive_event(&buf[..len]);
        }
    }
}

/// Whether the udev event `message` (NUL-separated `KEY=value` fields) is about a block device.
fn is_drive_event(message: &[u8]) -> bool {
    message
        .split(|&b| b == 0)
        .any(|field| field == b"SUBSYSTEM=block")
}

/// A netlink socket that gets the events udev sends after it has processed a device.
fn open_udev_events() -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    /// The multicast group of udev; group 1 has the kernel's own, earlier events.
    const UDEV_GROUP: u32 = 2;
    // SAFETY: plain syscall without pointers.
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` is a new descriptor that nothing else owns.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: all-zero is a valid sockaddr_nl.
    let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    address.nl_groups = UDEV_GROUP;
    // SAFETY: `address` is a sockaddr_nl of the given size.
    let rc = unsafe {
        libc::bind(
            socket.as_raw_fd(),
            (&raw const address).cast(),
            size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(socket)
}

/// The mount points in `/proc/self/mounts`.
pub use file_manager_core::mount_table::mount_points;

/// Returns the list of standard user Quick Access folders available on this machine. A folder
/// set to Home itself (`XDG_DESKTOP_DIR="/home/u"`) is left out: the Home row is that folder.
pub fn list_known_folders() -> Vec<KnownFolder> {
    let home = dirs::home_dir();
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
        .filter_map(|(kind, name, path)| Some((kind, name, path?)))
        .filter(|(_, _, path)| path.exists() && Some(path) != home.as_ref())
        .map(|(kind, name, path)| KnownFolder {
            kind,
            name: name.to_string(),
            path,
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

    pub(super) use file_manager_core::mount_table::{mount_fields, unescape_proc_mount_field};

    /// A `/dev/disk/by-label` name as the label it stands for: udev writes `\xHH` for each
    /// character outside its safe set (space, parentheses, `/`, `&`, ...), so "Backup (2023)" is
    /// `Backup\x20\x282023\x29`. UTF-8 letters are kept as they are.
    pub(super) fn unescape_udev_label(raw: &[u8]) -> String {
        let mut out = Vec::with_capacity(raw.len());
        let mut rest = raw;
        while let Some((&byte, tail)) = rest.split_first() {
            let escaped = tail
                .strip_prefix(b"x")
                .and_then(|hex| hex.get(..2))
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            match escaped {
                Some(decoded) if byte == b'\\' => {
                    out.push(decoded);
                    rest = &tail[3..];
                }
                _ => {
                    out.push(byte);
                    rest = tail;
                }
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// The lines of mount-table text whose mount is in effect, in table order: a later mount
    /// on the same folder hides an earlier one, pseudo file systems included.
    pub(super) fn visible_mount_lines(mounts: &[u8]) -> Vec<&[u8]> {
        let lines: Vec<&[u8]> = mounts.split(|&b| b == b'\n').collect();
        let last: std::collections::HashMap<&[u8], usize> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| Some((mount_fields(line).nth(1)?, i)))
            .collect();
        lines
            .iter()
            .enumerate()
            .filter(|(i, line)| mount_fields(line).nth(1).is_some_and(|m| last[m] == *i))
            .map(|(_, line)| *line)
            .collect()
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
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    use file_manager_core::VolumeInfo;

    use super::linux_mounts::{
        classify_linux_drive_kind, is_internal_mount_point, is_pseudo_fs, label_for_mount,
        mount_fields, unescape_proc_mount_field, visible_mount_lines,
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

    /// How long a network or FUSE file system may take to tell its size.
    const MEASURE_TIMEOUT: Duration = Duration::from_secs(2);

    /// Runs `measure` for `path` on its own thread and waits up to `timeout`. `(0, 0)` when it
    /// does not answer: the call cannot be stopped, so `path` is not asked again until it ends.
    pub(super) fn measure_or_give_up(
        path: &Path,
        timeout: Duration,
        measure: impl FnOnce(&Path) -> Option<(u64, u64)> + Send + 'static,
    ) -> Option<(u64, u64)> {
        static STALLED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
        fn stalled() -> MutexGuard<'static, BTreeSet<PathBuf>> {
            STALLED.lock().unwrap_or_else(PoisonError::into_inner)
        }

        if !stalled().insert(path.to_path_buf()) {
            return Some((0, 0));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let asked = path.to_path_buf();
        std::thread::spawn(move || {
            let size = measure(&asked);
            stalled().remove(&asked);
            let _ = tx.send(size);
        });
        rx.recv_timeout(timeout).unwrap_or(Some((0, 0)))
    }

    fn disk_labels_by_device() -> HashMap<PathBuf, String> {
        let mut map = HashMap::new();
        let Ok(rd) = std::fs::read_dir("/dev/disk/by-label") else {
            return map;
        };
        for entry in rd.flatten() {
            let label = super::linux_mounts::unescape_udev_label(entry.file_name().as_bytes());
            if let Ok(target) = std::fs::canonicalize(entry.path()) {
                map.insert(target, label);
            }
        }
        map
    }

    /// `(device, mount point, filesystem type)` of a `/proc/mounts` line, unescaped; `None` for
    /// a pseudo filesystem, an internal mount point, or a short line.
    fn parse_mount_line(line: &[u8]) -> Option<(String, PathBuf, String)> {
        let mut parts = mount_fields(line);
        let (dev_raw, mount_raw, fs_raw) = (parts.next()?, parts.next()?, parts.next()?);
        let fs_type = String::from_utf8_lossy(fs_raw).into_owned();
        if is_pseudo_fs(&fs_type) {
            return None;
        }
        let mount_point = PathBuf::from(unescape_proc_mount_field(mount_raw));
        if is_internal_mount_point(&mount_point.to_string_lossy()) {
            return None;
        }
        let device = unescape_proc_mount_field(dev_raw)
            .to_string_lossy()
            .into_owned();
        Some((device, mount_point, fs_type))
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

    /// The drive `device` mounted at `mount_point`; `None` when it cannot be measured (gone)
    /// or holds nothing (a pseudo filesystem). A share that does not answer has size 0.
    fn mounted_volume(
        device: &str,
        root_path: PathBuf,
        fs_type: &str,
        by_label: &HashMap<PathBuf, String>,
    ) -> Option<VolumeInfo> {
        let mount_point = root_path.to_string_lossy().into_owned();
        let (total_bytes, free_bytes) = if device.starts_with("/dev/") {
            query_statvfs(&root_path).filter(|(total, _)| *total > 0)
        } else {
            measure_or_give_up(&root_path, MEASURE_TIMEOUT, |path| {
                query_statvfs(path).filter(|(total, _)| *total > 0)
            })
        }?;
        Some(VolumeInfo {
            can_unmount: device.starts_with("/dev/") && root_path != Path::new("/"),
            root_path,
            kind: classify_linux_drive_kind(device, &mount_point, fs_type),
            label: volume_label(device, &mount_point, by_label),
            short_name: mount_point,
            file_system: fs_type.to_ascii_uppercase(),
            total_bytes,
            free_bytes,
        })
    }

    pub fn list_volumes() -> Result<Vec<VolumeInfo>, String> {
        let content = std::fs::read("/proc/mounts")
            .map_err(|e| format!("Cannot list drives: /proc/mounts: {e}"))?;
        let by_label = disk_labels_by_device();
        let mut seen_devices: HashSet<String> = HashSet::new();
        let mut volumes: Vec<VolumeInfo> = Vec::new();

        for line in visible_mount_lines(&content) {
            let Some((device, mount_point, fs_type)) = parse_mount_line(line) else {
                continue;
            };
            // Skip duplicate bind-mounts of the same block device (keep first / root mount).
            let is_block = device.starts_with("/dev/");
            if is_block && seen_devices.contains(&device) {
                continue;
            }
            // Unmounted since the table was read, or not a real drive: a later line for the same
            // device may still be one.
            let Some(volume) = mounted_volume(&device, mount_point, &fs_type, &by_label) else {
                continue;
            };
            if is_block {
                seen_devices.insert(device);
            }
            volumes.push(volume);
        }

        // `/` first, then by mount point.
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

/// A drive that is not mounted: a file system on a removable drive, or a locked LUKS volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountedVolume {
    /// Device node path (e.g. `"/dev/nvme0n1p3"` or `"/dev/sdb1"`).
    pub device: String,
    /// Short kernel device name (e.g. `"sdb1"`).
    pub name: String,
    /// Optional partition/LUKS label.
    pub label: String,
    /// Device size in bytes.
    pub size_bytes: u64,
    /// A LUKS volume that needs its passphrase before it can be mounted.
    pub locked: bool,
}

impl UnmountedVolume {
    pub fn display_title(&self) -> String {
        if !self.label.trim().is_empty() {
            format!("{} ({})", self.label.trim(), self.name)
        } else if self.locked {
            format!("Encrypted ({})", self.name)
        } else {
            format!("Drive ({})", self.name)
        }
    }
}

/// Parses `lsblk -J -b -o NAME,PATH,FSTYPE,SIZE,LABEL,MOUNTPOINT,RM,HOTPLUG` output and returns
/// the locked `crypto_LUKS` volumes and the unmounted file systems of removable drives. Those of
/// built-in drives are left out: they are system partitions.
pub fn parse_lsblk_unmounted_json(json: &str) -> Result<Vec<UnmountedVolume>, String> {
    let root = serde_json::from_str::<serde_json::Value>(json)
        .map_err(|e| format!("Cannot list unmounted drives: lsblk output: {e}"))?;
    let devs = root
        .get("blockdevices")
        .and_then(|v| v.as_array())
        .ok_or("Cannot list unmounted drives: lsblk output has no blockdevices list")?;
    let mut out = Vec::new();
    collect_unmounted_nodes(devs, &mut out);
    Ok(out)
}

fn collect_unmounted_nodes(nodes: &[serde_json::Value], out: &mut Vec<UnmountedVolume>) {
    for node in nodes {
        let children = node.get("children").and_then(|v| v.as_array());
        // An unlocked LUKS volume has its mapping as a child, a partitioned drive its partitions.
        if children.is_none_or(|c| c.is_empty())
            && let Some(volume) = unmounted_volume(node)
        {
            out.push(volume);
        }
        if let Some(kids) = children {
            collect_unmounted_nodes(kids, out);
        }
    }
}

/// The unmounted volume an lsblk `node` without children describes, when it is one.
fn unmounted_volume(node: &serde_json::Value) -> Option<UnmountedVolume> {
    let text = |key: &str| node.get(key).and_then(|v| v.as_str());
    let flag = |key: &str| node.get(key).and_then(|v| v.as_bool()) == Some(true);
    let format = text("fstype")?;
    let locked = format.eq_ignore_ascii_case("crypto_LUKS");
    // The other formats that are no file system: parts of a RAID, LVM or ZFS pool, and swap.
    let mountable = !format.ends_with("_member") && !matches!(format, "swap" | "BitLocker");
    // A built-in card reader is removable, but not hotplug.
    let removable = flag("rm") || flag("hotplug");
    if !locked && !(mountable && removable && text("mountpoint").is_none()) {
        return None;
    }
    let name = text("name").unwrap_or_default().to_string();
    let device = text("path").map_or_else(|| format!("/dev/{name}"), str::to_string);
    if device.is_empty() {
        return None;
    }
    let size_bytes = node
        .get("size")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse::<u64>().ok()))
        .unwrap_or(0);
    Some(UnmountedVolume {
        device,
        name,
        label: text("label").unwrap_or_default().to_string(),
        size_bytes,
        locked,
    })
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

/// Lists the drives that are not mounted (see [`parse_lsblk_unmounted_json`]) via `lsblk`.
pub fn list_unmounted_volumes() -> Result<Vec<UnmountedVolume>, String> {
    let out = std::process::Command::new("lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,PATH,FSTYPE,SIZE,LABEL,MOUNTPOINT,RM,HOTPLUG",
        ])
        .output()
        .map_err(|e| format!("Cannot list unmounted drives: cannot run lsblk: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "Cannot list unmounted drives: lsblk failed: {}",
            stderr.trim()
        ));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    parse_lsblk_unmounted_json(&json)
}

/// Unlocks a Linux LUKS block device using `udisksctl unlock` (passing the passphrase over stdin
/// so it never appears in process arguments) and mounts the resulting cleartext volume.
/// Returns the mountpoint.
pub fn unlock_and_mount_luks(device: &str, passphrase: &str) -> Result<PathBuf, String> {
    let unlock_stdout = udisks_unlock(device, passphrase)?;
    // Without the unlocked device it cannot be mounted, so it is locked again like a failed mount.
    let Some(mapped_dev) = parse_udisksctl_unlocked_device(&unlock_stdout) else {
        return Err(format!(
            "Unlocked {device}, but udisksctl did not name the unlocked device: {}. {}",
            unlock_stdout.trim(),
            lock_luks(device)
        ));
    };
    udisks_mount(device, &mapped_dev)
}

/// Runs `udisksctl unlock` on `device` with `passphrase` on stdin; returns its reply.
fn udisks_unlock(device: &str, passphrase: &str) -> Result<String, String> {
    use std::io::Write;
    let mut unlock = spawn_udisks_unlock(device)?;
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
        return Err(unlock_failure(device, &unlock_out.stderr));
    }
    // udisksctl's own error above explains a failed unlock better than the broken pipe.
    key_written.map_err(|e| format!("Failed to pass the passphrase to udisksctl: {e}"))?;
    Ok(String::from_utf8_lossy(&unlock_out.stdout).into_owned())
}

/// Starts `udisksctl unlock` of `device`, reading the key from its piped stdin.
fn spawn_udisks_unlock(device: &str) -> Result<std::process::Child, String> {
    use std::process::{Command, Stdio};
    // The replies are parsed, so they must not be translated.
    Command::new("udisksctl")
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
        .map_err(|e| format!("Cannot run udisksctl ({e}). Install udisks2 to unlock LUKS volumes."))
}

/// The error for a failed `udisksctl unlock` of `device`: its `stderr`, or a hint to check the
/// passphrase when it said nothing.
fn unlock_failure(device: &str, stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    match stderr.trim() {
        "" => format!("Failed unlocking {device} — check passphrase."),
        msg => format!("LUKS unlock failed: {msg}"),
    }
}

/// Mounts `mapped_dev`, the unlocked side of `device`; returns the mountpoint.
fn udisks_mount(device: &str, mapped_dev: &str) -> Result<PathBuf, String> {
    // A failed mount locks the drive again, so that the unlock can be tried once more. A mounted
    // one shows in Drives even when its mountpoint cannot be read from the reply.
    let reply = run_udisksctl(&["mount", "-b", mapped_dev]).map_err(|cause| {
        format!(
            "Unlocked {device} ({mapped_dev}), but mounting failed: {cause}. {}",
            lock_luks(device)
        )
    })?;
    mount_point_in_reply(mapped_dev, &reply)
}

/// Mounts the file system on `device`; returns the mountpoint.
pub fn mount_volume(device: &str) -> Result<PathBuf, String> {
    let reply = run_udisksctl(&["mount", "-b", device])
        .map_err(|cause| format!("Cannot mount {device}: {cause}"))?;
    mount_point_in_reply(device, &reply)
}

fn mount_point_in_reply(device: &str, reply: &str) -> Result<PathBuf, String> {
    parse_udisksctl_mountpoint(reply).ok_or_else(|| {
        format!(
            "Mounted {device}, but udisksctl did not name the mountpoint: {}",
            reply.trim()
        )
    })
}

/// The device mounted at `mount_point` in mount-table text (`/proc/self/mounts`); the last
/// matching line wins, as a later mount hides an earlier one.
fn mount_source(mounts: &[u8], mount_point: &Path) -> Option<String> {
    use linux_mounts::{mount_fields, unescape_proc_mount_field};
    mounts.split(|&b| b == b'\n').rev().find_map(|line| {
        let mut parts = mount_fields(line);
        let device = unescape_proc_mount_field(parts.next()?);
        let mount = unescape_proc_mount_field(parts.next()?);
        (Path::new(&mount) == mount_point).then(|| device.to_string_lossy().into_owned())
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

/// Runs `udisksctl <args>` without interaction; returns its reply. The error is udisksctl's own
/// message.
fn run_udisksctl(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("udisksctl")
        .env("LC_ALL", "C")
        .args(args)
        .arg("--no-user-interaction")
        .output()
        .map_err(|e| {
            format!("Cannot run udisksctl ({e}). Install udisks2 to mount and unmount drives.")
        })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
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
    let mounts = std::fs::read("/proc/self/mounts")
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
mod tests;
