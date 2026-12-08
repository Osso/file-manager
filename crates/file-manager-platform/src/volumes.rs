use std::path::PathBuf;

#[cfg(any(not(target_os = "linux"), test))]
use file_manager_core::DriveKind;
use file_manager_core::{KnownFolder, KnownFolderKind, VolumeInfo};

/// Returns the list of standard user Quick Access folders available on this machine.
pub fn list_known_folders() -> Vec<KnownFolder> {
    let candidates: [(KnownFolderKind, &str, Option<PathBuf>); 7] = [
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
        (KnownFolderKind::UserHome, "User Home", dirs::home_dir()),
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

/// Enumerates mounted storage volumes with capacity, label, and filesystem metadata.
#[cfg(target_os = "windows")]
pub fn list_volumes() -> Vec<VolumeInfo> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    };

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;
    const DRIVE_RAMDISK: u32 = 6;

    let mut buf = vec![0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    if len == 0 {
        return Vec::new();
    }
    if len > buf.len() {
        buf.resize(len + 2, 0);
        let len2 = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
        buf.truncate(len2);
    } else {
        buf.truncate(len);
    }

    let mut volumes = Vec::new();
    for slice in buf.split(|&c| c == 0) {
        if slice.is_empty() {
            continue;
        }
        let root_os = OsString::from_wide(slice);
        let root_path = PathBuf::from(&root_os);
        let wide_root: Vec<u16> = root_os.encode_wide().chain(std::iter::once(0)).collect();

        let drive_type = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
        let kind = match drive_type {
            DRIVE_FIXED => DriveKind::Fixed,
            DRIVE_REMOVABLE => DriveKind::Removable,
            DRIVE_REMOTE => DriveKind::Network,
            DRIVE_CDROM => DriveKind::Optical,
            DRIVE_RAMDISK => DriveKind::RamDisk,
            _ => DriveKind::Unknown,
        };

        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let ok_space = unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok_space == 0 || total_bytes == 0 {
            continue;
        }

        let mut vol_name = [0u16; 260];
        let mut fs_name = [0u16; 64];
        let ok_info = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            )
        };

        let (label, file_system) = if ok_info != 0 {
            (wide_nul_to_string(&vol_name), wide_nul_to_string(&fs_name))
        } else {
            (String::new(), String::new())
        };

        let short_name = root_path
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_string();

        volumes.push(VolumeInfo {
            root_path,
            short_name,
            label,
            file_system,
            kind,
            total_bytes,
            free_bytes: total_free,
        });
    }

    volumes.sort_by(|a, b| a.short_name.cmp(&b.short_name));
    volumes
}

#[cfg(target_os = "linux")]
pub fn list_volumes() -> Vec<VolumeInfo> {
    linux_impl::list_volumes()
}

#[cfg(all(not(target_os = "windows"), not(target_os = "linux")))]
pub fn list_volumes() -> Vec<VolumeInfo> {
    vec![VolumeInfo {
        root_path: PathBuf::from("/"),
        short_name: "/".to_string(),
        label: "Root".to_string(),
        file_system: "POSIX".to_string(),
        kind: DriveKind::Fixed,
        total_bytes: 0,
        free_bytes: 0,
    }]
}

#[cfg(any(target_os = "linux", test))]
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
        if mount == "/" {
            return false;
        }
        const SKIP_PREFIXES: &[&str] = &[
            "/proc",
            "/sys",
            "/dev",
            "/boot",
            "/snap/",
            "/var/snap/",
            "/var/lib/docker/",
            "/var/lib/containers/",
            "/var/lib/flatpak/",
            "/run/docker/",
            "/run/user/",
            "/run/credentials/",
            "/run/snapd/",
        ];
        if mount == "/snap" || mount == "/boot" || mount == "/run" {
            return true;
        }
        SKIP_PREFIXES.iter().any(|prefix| mount.starts_with(prefix))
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

#[cfg(target_os = "linux")]
mod linux_impl {
    use std::collections::{HashMap, HashSet};
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use file_manager_core::{DriveKind, VolumeInfo};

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

    pub fn list_volumes() -> Vec<VolumeInfo> {
        let content = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        let by_label = disk_labels_by_device();
        let mut seen_mounts: HashSet<String> = HashSet::new();
        let mut seen_devices: HashSet<String> = HashSet::new();
        let mut volumes: Vec<VolumeInfo> = Vec::new();

        for line in content.lines() {
            let mut parts = line.split_whitespace();
            let Some(dev_raw) = parts.next() else {
                continue;
            };
            let Some(mount_raw) = parts.next() else {
                continue;
            };
            let Some(fs_type) = parts.next() else {
                continue;
            };

            if is_pseudo_fs(fs_type) {
                continue;
            }

            let device = unescape_proc_mount_field(dev_raw);
            let mount_point = unescape_proc_mount_field(mount_raw);
            if is_internal_mount_point(&mount_point) {
                continue;
            }
            if !seen_mounts.insert(mount_point.clone()) {
                continue;
            }
            // Skip duplicate bind-mounts of the same block device (keep first / root mount).
            if device.starts_with("/dev/") && !seen_devices.insert(device.clone()) {
                continue;
            }

            let root_path = PathBuf::from(&mount_point);
            let Some((total_bytes, free_bytes)) = query_statvfs(&root_path) else {
                continue;
            };
            if total_bytes == 0 {
                continue;
            }

            let kind = classify_linux_drive_kind(&device, &mount_point, fs_type);
            let label = if mount_point == "/" {
                "Root".to_string()
            } else {
                std::fs::canonicalize(&device)
                    .ok()
                    .and_then(|canon| by_label.get(&canon).cloned())
                    .unwrap_or_else(|| label_for_mount(&mount_point))
            };

            let short_name = if mount_point == "/" {
                "/".to_string()
            } else {
                mount_point.clone()
            };

            volumes.push(VolumeInfo {
                root_path,
                short_name,
                label,
                file_system: fs_type.to_ascii_uppercase(),
                kind,
                total_bytes,
                free_bytes,
            });
        }

        if volumes.is_empty() {
            let (total_bytes, free_bytes) = query_statvfs(Path::new("/")).unwrap_or((0, 0));
            volumes.push(VolumeInfo {
                root_path: PathBuf::from("/"),
                short_name: "/".to_string(),
                label: "Root".to_string(),
                file_system: "POSIX".to_string(),
                kind: DriveKind::Fixed,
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
        volumes
    }
}

/// Discovers installed WSL distributions via `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`.
#[cfg(target_os = "windows")]
pub fn list_wsl_distros() -> Vec<(String, PathBuf)> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
        RegQueryValueExW,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Lxss\0"
        .encode_utf16()
        .collect();
    let mut lxss_key: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_READ,
            &mut lxss_key,
        )
    };
    if rc != 0 {
        return Vec::new();
    }

    let mut distros = Vec::new();
    let mut index: u32 = 0;
    let value_name: Vec<u16> = "DistributionName\0".encode_utf16().collect();

    loop {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        let enum_rc = unsafe {
            RegEnumKeyExW(
                lxss_key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if enum_rc != 0 {
            break;
        }
        index += 1;

        let mut child_key: HKEY = std::ptr::null_mut();
        let open_rc =
            unsafe { RegOpenKeyExW(lxss_key, name_buf.as_ptr(), 0, KEY_READ, &mut child_key) };
        if open_rc != 0 {
            continue;
        }

        let mut reg_type: u32 = 0;
        let mut data_buf = [0u16; 256];
        let mut data_bytes = (data_buf.len() * 2) as u32;
        let q_rc = unsafe {
            RegQueryValueExW(
                child_key,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                data_buf.as_mut_ptr() as *mut u8,
                &mut data_bytes,
            )
        };
        unsafe {
            RegCloseKey(child_key);
        }

        if q_rc == 0 && reg_type == REG_SZ && data_bytes >= 2 {
            let distro = wide_nul_to_string(&data_buf);
            if !distro.is_empty() && !distro.starts_with("docker-desktop") {
                let unc = PathBuf::from(format!(r"\\wsl.localhost\{distro}"));
                distros.push((distro, unc));
            }
        }
    }

    unsafe {
        RegCloseKey(lxss_key);
    }

    distros.sort_by(|a, b| a.0.cmp(&b.0));
    distros
}

#[cfg(not(target_os = "windows"))]
pub fn list_wsl_distros() -> Vec<(String, PathBuf)> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn wide_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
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
pub fn parse_lsblk_locked_luks_json(json: &str) -> Vec<LockedLuksVolume> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(devs) = root.get("blockdevices").and_then(|v| v.as_array()) {
        collect_locked_luks_nodes(devs, &mut out);
    }
    out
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
    let tail = stdout[idx + 4..].trim().trim_end_matches('.');
    if tail.starts_with("/dev/") {
        Some(tail.to_string())
    } else {
        None
    }
}

/// Parses the mountpoint path printed by `udisksctl mount` (e.g. `Mounted /dev/dm-0 at /run/media/u/Vault.`).
pub fn parse_udisksctl_mountpoint(stdout: &str) -> Option<PathBuf> {
    let idx = stdout.find(" at ")?;
    let tail = stdout[idx + 4..].trim().trim_end_matches('.');
    if tail.starts_with('/') {
        Some(PathBuf::from(tail))
    } else {
        None
    }
}

/// Lists currently locked Linux LUKS encrypted partitions via `lsblk`.
#[cfg(target_os = "linux")]
pub fn list_locked_luks_volumes() -> Vec<LockedLuksVolume> {
    let Ok(out) = std::process::Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,PATH,FSTYPE,SIZE,LABEL,MOUNTPOINT"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let json = String::from_utf8_lossy(&out.stdout);
    parse_lsblk_locked_luks_json(&json)
}

#[cfg(not(target_os = "linux"))]
pub fn list_locked_luks_volumes() -> Vec<LockedLuksVolume> {
    Vec::new()
}

/// Unlocks a Linux LUKS block device using `udisksctl unlock` (passing the passphrase over stdin
/// so it never appears in process arguments) and mounts the resulting cleartext volume.
#[cfg(target_os = "linux")]
pub fn unlock_and_mount_luks(device: &str, passphrase: &str) -> Result<Option<PathBuf>, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut unlock = Command::new("udisksctl")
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
        .map_err(|_| "Install udisks2 (udisksctl) to unlock LUKS volumes on Linux.".to_string())?;

    if let Some(mut stdin) = unlock.stdin.take() {
        let _ = stdin.write_all(passphrase.as_bytes());
    }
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

    let unlock_stdout = String::from_utf8_lossy(&unlock_out.stdout);
    let Some(mapped_dev) = parse_udisksctl_unlocked_device(&unlock_stdout) else {
        return Ok(None);
    };

    let mount_out = Command::new("udisksctl")
        .args(["mount", "--no-user-interaction", "-b", &mapped_dev])
        .output()
        .map_err(|e| format!("Unlocked {device}, but mount failed: {e}"))?;
    if !mount_out.status.success() {
        let stderr = String::from_utf8_lossy(&mount_out.stderr);
        return Err(format!(
            "Unlocked {device} ({mapped_dev}), but mounting failed: {}",
            stderr.trim()
        ));
    }
    let mount_stdout = String::from_utf8_lossy(&mount_out.stdout);
    Ok(parse_udisksctl_mountpoint(&mount_stdout))
}

#[cfg(not(target_os = "linux"))]
pub fn unlock_and_mount_luks(_device: &str, _passphrase: &str) -> Result<Option<PathBuf>, String> {
    Err("LUKS encrypted volume unlocking is supported on Linux only.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let locked = parse_lsblk_locked_luks_json(json);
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
    }

    #[test]
    fn lists_at_least_one_volume() {
        let vols = list_volumes();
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
