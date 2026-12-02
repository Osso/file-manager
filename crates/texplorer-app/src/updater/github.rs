use std::fs::{self, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tar::Archive;
use tokio::io::AsyncWriteExt;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/Textic/TExplorer";
const LATEST_RELEASE_API_URL: &str = "https://api.github.com/repos/Textic/TExplorer/releases/latest";
const LATEST_RELEASE_WEB_URL: &str = "https://github.com/Textic/TExplorer/releases/latest";
const SHA256SUMS_ASSET: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallTargetKind {
    WindowsSetupInstaller,
    WindowsPortableExe,
    LinuxDebPackage,
    LinuxTarball,
    ManualBrowserFallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub release_url: String,
    pub download_url: String,
    pub asset_name: String,
    pub checksum_url: Option<String>,
    pub published_at: String,
    pub install_kind: InstallTargetKind,
}

impl UpdateInfo {
    pub fn supports_in_app_install(&self) -> bool {
        self.install_kind != InstallTargetKind::ManualBrowserFallback
            && self.download_url.starts_with("https://")
            && !self.asset_name.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Installing(UpdateInfo),
    Failed(String),
}

impl UpdateState {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Installing(_)
        )
    }
}

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
#[derive(Debug, Clone)]
pub struct StagedUpdate {
    pub kind: InstallTargetKind,
    pub version_label: String,
    pub target_exe: PathBuf,
    pub source_path: PathBuf,
    pub stage_dir: PathBuf,
}

pub fn format_download_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{} KB", (bytes as f64 / KB).round() as u64)
    } else {
        format!("{bytes} B")
    }
}

fn hex_encode_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Option<String> {
    if asset_name.is_empty() {
        return None;
    }
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let cleaned = raw_name.trim_start_matches('*').trim_start_matches("./");
        let basename = cleaned.rsplit(['/', '\\']).next().unwrap_or(cleaned);
        if cleaned == asset_name || basename == asset_name {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn detect_install_kind_for(
    os: &str,
    arch: &str,
    has_windows_uninstaller: bool,
    is_linux_deb_install: bool,
    linux_deb_can_elevate: bool,
    target_dir_writable: bool,
) -> InstallTargetKind {
    if arch != "x86_64" {
        return InstallTargetKind::ManualBrowserFallback;
    }
    match os {
        "windows" => {
            if has_windows_uninstaller {
                InstallTargetKind::WindowsSetupInstaller
            } else if target_dir_writable {
                InstallTargetKind::WindowsPortableExe
            } else {
                InstallTargetKind::ManualBrowserFallback
            }
        }
        "linux" => {
            if is_linux_deb_install && linux_deb_can_elevate {
                InstallTargetKind::LinuxDebPackage
            } else if target_dir_writable {
                InstallTargetKind::LinuxTarball
            } else {
                InstallTargetKind::ManualBrowserFallback
            }
        }
        _ => InstallTargetKind::ManualBrowserFallback,
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxElevationMethod {
    DirectRoot,
    PasswordlessSudo,
    Pkexec,
}

#[cfg(target_os = "linux")]
fn command_exists_in_path(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

#[cfg(target_os = "linux")]
fn detect_linux_deb_elevation_method() -> Option<LinuxElevationMethod> {
    if !command_exists_in_path("dpkg") {
        return None;
    }
    if texplorer_platform::is_elevated() {
        return Some(LinuxElevationMethod::DirectRoot);
    }
    if command_exists_in_path("sudo")
        && Command::new("sudo")
            .args(["-n", "true"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    {
        return Some(LinuxElevationMethod::PasswordlessSudo);
    }
    if command_exists_in_path("pkexec") {
        return Some(LinuxElevationMethod::Pkexec);
    }
    None
}

#[cfg(target_os = "linux")]
fn is_linux_dpkg_installation(exe_path: &Path) -> bool {
    let canonical = fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    canonical == Path::new("/usr/bin/texplorer")
        && (Path::new("/var/lib/dpkg/info/texplorer.list").is_file()
            || Path::new("/var/lib/dpkg/info/texplorer:amd64.list").is_file())
}

pub fn detect_install_kind() -> InstallTargetKind {
    let Ok(exe_path) = std::env::current_exe() else {
        return InstallTargetKind::ManualBrowserFallback;
    };
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let exe_dir = exe_path.parent();
    let has_win_uninstaller = os == "windows"
        && exe_dir
            .map(|d| d.join("unins000.exe").is_file())
            .unwrap_or(false);
    #[cfg(target_os = "linux")]
    let (is_linux_deb, linux_can_elevate) = {
        let deb = is_linux_dpkg_installation(&exe_path);
        let elev = deb && detect_linux_deb_elevation_method().is_some();
        (deb, elev)
    };
    #[cfg(not(target_os = "linux"))]
    let (is_linux_deb, linux_can_elevate) = (false, false);

    let target_dir_writable = exe_dir.is_some_and(is_dir_writable);

    detect_install_kind_for(
        os,
        arch,
        has_win_uninstaller,
        is_linux_deb,
        linux_can_elevate,
        target_dir_writable,
    )
}

fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = dir.join(format!(
        ".texplorer-write-probe-{}-{stamp}",
        std::process::id()
    ));
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn pick_asset_for_install<'a>(
    assets: &'a [(String, String)],
    preferred_kind: InstallTargetKind,
    os: &str,
) -> Option<(&'a str, &'a str, InstallTargetKind)> {
    let patterns: &[&str] = match (preferred_kind, os) {
        (InstallTargetKind::WindowsSetupInstaller, "windows") => {
            &["windows-x86_64-setup.exe", "windows-x86_64.exe", ".exe"]
        }
        (InstallTargetKind::WindowsPortableExe, "windows") => {
            &["windows-x86_64.exe", "windows-x86_64-setup.exe"]
        }
        (_, "windows") => &[
            "windows-x86_64-setup.exe",
            "windows-x86_64.exe",
            "windows-x86_64.zip",
            ".exe",
        ],
        (InstallTargetKind::LinuxDebPackage, "linux") => {
            &["linux-x86_64.deb", "linux-x86_64.tar.gz"]
        }
        (InstallTargetKind::LinuxTarball, "linux") => &["linux-x86_64.tar.gz"],
        (_, "linux") => &["linux-x86_64.deb", "linux-x86_64.tar.gz"],
        _ => &[],
    };

    for pat in patterns {
        if let Some((name, url)) = assets.iter().find(|(n, _)| {
            let lower = n.to_ascii_lowercase();
            lower.ends_with(pat) && (pat.contains(os) || lower.contains(os))
        }) {
            let effective_kind = resolve_install_kind_for_asset(name, preferred_kind, os);
            return Some((name.as_str(), url.as_str(), effective_kind));
        }
    }
    None
}

fn resolve_install_kind_for_asset(
    asset_name: &str,
    preferred: InstallTargetKind,
    os: &str,
) -> InstallTargetKind {
    let lower = asset_name.to_ascii_lowercase();
    match os {
        "windows" => {
            if lower.ends_with("-setup.exe") {
                InstallTargetKind::WindowsSetupInstaller
            } else if lower.ends_with(".exe") {
                if preferred == InstallTargetKind::ManualBrowserFallback {
                    InstallTargetKind::ManualBrowserFallback
                } else {
                    InstallTargetKind::WindowsPortableExe
                }
            } else {
                InstallTargetKind::ManualBrowserFallback
            }
        }
        "linux" => {
            if lower.ends_with(".deb") && preferred == InstallTargetKind::LinuxDebPackage {
                InstallTargetKind::LinuxDebPackage
            } else if lower.ends_with(".tar.gz") && preferred == InstallTargetKind::LinuxTarball {
                InstallTargetKind::LinuxTarball
            } else {
                InstallTargetKind::ManualBrowserFallback
            }
        }
        _ => InstallTargetKind::ManualBrowserFallback,
    }
}

pub async fn download_and_stage_update<F>(
    info: &UpdateInfo,
    mut on_progress: F,
) -> Result<StagedUpdate, String>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    if info.install_kind == InstallTargetKind::ManualBrowserFallback {
        return Err(
            "Automatic install is unavailable for this installation; please download manually."
                .to_string(),
        );
    }
    if !info.download_url.starts_with("https://") {
        return Err("Refusing to download update over an insecure URL.".to_string());
    }

    let target_exe = std::env::current_exe()
        .map_err(|e| format!("Could not resolve current executable path: {e}"))?;
    preflight_target_writable(&target_exe, info.install_kind)?;

    let stage_dir = prepare_staging_dir(&info.tag_name)?;
    let client = reqwest::Client::builder()
        .user_agent(format!("TExplorer/{CURRENT_VERSION}"))
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let expected_sha256 = fetch_expected_sha256(&client, info).await?;

    let safe_filename = info
        .asset_name
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("texplorer-update.exe");
    let download_path = stage_dir.join(safe_filename);

    let actual_sha256 =
        stream_asset_with_hash(&client, &info.download_url, &download_path, &mut on_progress)
            .await
            .inspect_err(|_| {
                let _ = fs::remove_dir_all(&stage_dir);
            })?;

    if let Some(expected) = expected_sha256
        && actual_sha256 != expected
    {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(format!(
            "SHA-256 verification failed for {} (expected {expected}, got {actual_sha256})",
            info.asset_name
        ));
    }

    let source_path = match info.install_kind {
        InstallTargetKind::WindowsSetupInstaller | InstallTargetKind::WindowsPortableExe => {
            verify_windows_pe_header(&download_path).inspect_err(|_| {
                let _ = fs::remove_dir_all(&stage_dir);
            })?;
            download_path
        }
        InstallTargetKind::LinuxDebPackage => {
            verify_deb_archive_header(&download_path).inspect_err(|_| {
                let _ = fs::remove_dir_all(&stage_dir);
            })?;
            download_path
        }
        InstallTargetKind::LinuxTarball => {
            extract_linux_tarball_binary(&download_path, &stage_dir).inspect_err(|_| {
                let _ = fs::remove_dir_all(&stage_dir);
            })?
        }
        InstallTargetKind::ManualBrowserFallback => {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err("Automatic install is unavailable for this installation.".to_string());
        }
    };

    Ok(StagedUpdate {
        kind: info.install_kind,
        version_label: info.tag_name.clone(),
        target_exe,
        source_path,
        stage_dir,
    })
}

fn preflight_target_writable(target_exe: &Path, kind: InstallTargetKind) -> Result<(), String> {
    match kind {
        InstallTargetKind::WindowsSetupInstaller | InstallTargetKind::LinuxDebPackage => Ok(()),
        InstallTargetKind::WindowsPortableExe | InstallTargetKind::LinuxTarball => {
            let dir = target_exe
                .parent()
                .ok_or_else(|| "Current executable has no parent directory.".to_string())?;
            if !is_dir_writable(dir) {
                return Err(format!(
                    "Target folder \"{}\" is not writable; download manually from Releases.",
                    dir.display()
                ));
            }
            Ok(())
        }
        InstallTargetKind::ManualBrowserFallback => {
            Err("Automatic installation is unavailable for this installation.".to_string())
        }
    }
}

fn updates_root_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("TExplorer")
        .join("updates")
}

fn prepare_staging_dir(tag_name: &str) -> Result<PathBuf, String> {
    let root = updates_root_dir();
    fs::create_dir_all(&root).map_err(|e| format!("Failed to create updates cache dir: {e}"))?;

    if let Ok(entries) = fs::read_dir(&root) {
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let is_stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|mtime| now.duration_since(mtime).ok())
                .is_some_and(|age| age > Duration::from_secs(3600));
            if is_stale {
                let _ = fs::remove_dir_all(path);
            }
        }
    }

    let safe_tag: String = tag_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let stage = root.join(format!("stage-{safe_tag}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&stage).map_err(|e| format!("Failed to create staging dir: {e}"))?;
    Ok(stage)
}

async fn fetch_expected_sha256(
    client: &reqwest::Client,
    info: &UpdateInfo,
) -> Result<Option<String>, String> {
    let Some(sum_url) = info.checksum_url.as_deref() else {
        return Ok(None);
    };
    if !sum_url.starts_with("https://") {
        return Err("Refusing checksum download over an insecure URL.".to_string());
    }
    let resp = client
        .get(sum_url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Failed to fetch SHA256SUMS.txt: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Failed to fetch SHA256SUMS.txt (HTTP {})",
            resp.status().as_u16()
        ));
    }
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read SHA256SUMS.txt: {e}"))?;
    let expected = parse_sha256_for_asset(&text, &info.asset_name).ok_or_else(|| {
        format!(
            "SHA256SUMS.txt did not contain an entry for {}",
            info.asset_name
        )
    })?;
    Ok(Some(expected))
}

async fn stream_asset_with_hash<F>(
    client: &reqwest::Client,
    url: &str,
    dest_path: &Path,
    on_progress: &mut F,
) -> Result<String, String>
where
    F: FnMut(u64, Option<u64>),
{
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to download update: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Update download failed with HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total_bytes = resp.content_length();
    on_progress(0, total_bytes);

    let mut file = tokio::fs::File::create(dest_path)
        .await
        .map_err(|e| format!("Failed to create temporary installer file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Download interrupted: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Failed writing update file: {e}"))?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        if last_emit.elapsed() >= Duration::from_millis(80) {
            on_progress(downloaded, total_bytes);
            last_emit = Instant::now();
        }
    }

    file.flush()
        .await
        .map_err(|e| format!("Failed flushing update file: {e}"))?;
    file.sync_all()
        .await
        .map_err(|e| format!("Failed syncing update file: {e}"))?;
    on_progress(downloaded, total_bytes.or(Some(downloaded)));

    Ok(hex_encode_lower(&hasher.finalize()))
}

fn verify_windows_pe_header(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("Cannot read downloaded file: {e}"))?;
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic)
        .map_err(|_| "Downloaded Windows executable is truncated or invalid.".to_string())?;
    if &magic != b"MZ" {
        return Err("Downloaded file is not a valid Windows executable.".to_string());
    }
    Ok(())
}

fn verify_deb_archive_header(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("Cannot read downloaded .deb: {e}"))?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic)
        .map_err(|_| "Downloaded Debian package is truncated or invalid.".to_string())?;
    if &magic != b"!<arch>\n" {
        return Err("Downloaded file is not a valid Debian (.deb) package.".to_string());
    }
    Ok(())
}

fn verify_linux_elf_header(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("Cannot read extracted binary: {e}"))?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)
        .map_err(|_| "Extracted Linux executable is truncated or invalid.".to_string())?;
    if &magic != b"\x7FELF" {
        return Err("Extracted file is not a valid Linux ELF executable.".to_string());
    }
    Ok(())
}

fn extract_linux_tarball_binary(tarball_path: &Path, stage_dir: &Path) -> Result<PathBuf, String> {
    const MAX_BINARY_BYTES: u64 = 512 * 1024 * 1024;
    let file =
        fs::File::open(tarball_path).map_err(|e| format!("Cannot open downloaded archive: {e}"))?;
    let gz = GzDecoder::new(file);
    let mut archive = Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("Invalid .tar.gz update archive: {e}"))?;

    for entry_res in entries {
        let mut entry =
            entry_res.map_err(|e| format!("Corrupted entry in update archive: {e}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Ok(rel_path) = entry.path() else {
            continue;
        };
        if rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            continue;
        }
        let is_target_binary = rel_path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "texplorer");
        if !is_target_binary {
            continue;
        }
        if entry.size() > MAX_BINARY_BYTES {
            return Err("Update binary inside archive exceeds safety size limit.".to_string());
        }

        let extracted_path = stage_dir.join("texplorer.extracted");
        let mut out = fs::File::create(&extracted_path)
            .map_err(|e| format!("Failed creating extracted update binary: {e}"))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|e| format!("Failed extracting update binary: {e}"))?;
        drop(out);

        verify_linux_elf_header(&extracted_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&extracted_path, fs::Permissions::from_mode(0o755));
        }
        return Ok(extracted_path);
    }

    Err("Update archive did not contain the expected `texplorer` binary.".to_string())
}

pub fn spawn_detached_updater(staged: &StagedUpdate) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        apply_windows_update_native(staged)
    }
    #[cfg(target_os = "linux")]
    {
        apply_linux_update_native(staged)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = staged;
        Err("In-app self-update is currently supported on Windows and Linux only.".to_string())
    }
}

/// Extracts and removes `--wait-pid <pid>` (or `--wait-pid=<pid>`) from CLI arguments before
/// normal `parse_cli_args` runs so a newly relaunched portable binary waits for the previous
/// instance to exit cleanly before binding the single-instance pipe.
pub fn take_wait_pid_arg(args: &mut Vec<String>) -> Option<u32> {
    let mut i = 0;
    while i < args.len() {
        if args[i].eq_ignore_ascii_case("--wait-pid") {
            args.remove(i);
            if i < args.len() {
                let val = args.remove(i);
                return val.trim().parse::<u32>().ok();
            }
            return None;
        }
        if let Some(rest) = args[i]
            .strip_prefix("--wait-pid=")
            .or_else(|| args[i].strip_prefix("--WAIT-PID="))
        {
            let pid = rest.trim().parse::<u32>().ok();
            args.remove(i);
            return pid;
        }
        i += 1;
    }
    None
}

/// Removes leftover `texplorer.exe.old*` backups (after portable self-updates) and finished
/// staging directories inside the updates cache. Intended to run on a background thread after
/// startup so cold start stays zero-cost.
pub fn cleanup_previous_update_artifacts() {
    // Give any exiting parent process or Inno Setup installer a brief moment to release locks.
    std::thread::sleep(Duration::from_secs(2));

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(name) = exe.file_name().and_then(|n| n.to_str())
    {
        cleanup_old_executables_in_dir(dir, name);
    }

    let root = updates_root_dir();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

fn cleanup_old_executables_in_dir(dir: &Path, exe_name: &str) {
    let prefix = format!("{}.old", exe_name.to_ascii_lowercase());
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = fname.to_ascii_lowercase();
        if lower == prefix || lower.starts_with(&format!("{prefix}.")) {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn build_inno_setup_args(install_dir: &str, log_path: &Path, all_users: bool) -> String {
    let scope_arg = if all_users {
        "/ALLUSERS"
    } else {
        "/CURRENTUSER"
    };
    let clean_dir = install_dir.trim_end_matches(['\\', '/']);
    format!(
        "/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FORCECLOSEAPPLICATIONS /NORESTARTAPPLICATIONS /SP- {scope_arg} /DIR=\"{clean_dir}\" /LOG=\"{}\" /RELAUNCH",
        log_path.display()
    )
}

/// Performs a pure-Rust portable binary swap without helper scripts:
/// renames the running executable to `<exe>.old` (allowed on both Windows and Linux while running),
/// copies the verified replacement into place, and rolls back automatically if the copy fails.
#[cfg(any(target_os = "windows", target_os = "linux", test))]
fn swap_portable_executable(source_exe: &Path, target_exe: &Path) -> Result<PathBuf, String> {
    let target_name = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Current executable has no valid filename.".to_string())?;
    let parent = target_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory.".to_string())?;

    let primary_backup = parent.join(format!("{target_name}.old"));
    if primary_backup.exists() {
        let _ = fs::remove_file(&primary_backup);
    }
    let backup_path = if primary_backup.exists() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        parent.join(format!("{target_name}.old.{}-{ts}", std::process::id()))
    } else {
        primary_backup
    };

    fs::rename(target_exe, &backup_path)
        .map_err(|e| format!("Failed preparing existing executable for replacement: {e}"))?;

    if let Err(copy_err) = fs::copy(source_exe, target_exe) {
        let _ = fs::rename(&backup_path, target_exe);
        return Err(format!("Failed writing updated executable: {copy_err}"));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(perm_err) = fs::set_permissions(target_exe, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(target_exe);
            let _ = fs::rename(&backup_path, target_exe);
            return Err(format!("Failed marking updated executable as runnable: {perm_err}"));
        }
    }

    Ok(backup_path)
}

#[cfg(target_os = "windows")]
const WIN_CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[cfg(target_os = "windows")]
fn format_win32_launch_error(version_label: &str, err: std::io::Error) -> String {
    if err.raw_os_error() == Some(1260) {
        format!(
            "Could not launch the TExplorer {version_label} updater because Windows Group Policy blocked executing the downloaded file (os error 1260). Download and run it manually from GitHub Releases (↗) or contact your IT administrator."
        )
    } else {
        format!("Failed to launch TExplorer {version_label} updater: {err}")
    }
}

#[cfg(target_os = "windows")]
fn apply_windows_update_native(staged: &StagedUpdate) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    // Stop any lightweight Win+E background daemon cleanly so no second `texplorer.exe` holds locks.
    texplorer_platform::stop_win_e_daemon();

    let install_dir_path = staged
        .target_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory.".to_string())?;
    let install_dir = install_dir_path
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();

    match staged.kind {
        InstallTargetKind::WindowsSetupInstaller => {
            let dir_writable = is_dir_writable(install_dir_path);
            let is_program_files = install_dir.to_ascii_lowercase().contains("\\program files");
            let all_users = !dir_writable || is_program_files;
            let needs_elevation = !dir_writable && !texplorer_platform::is_elevated();
            let log_path = updates_root_dir().join("last-inno-setup.log");
            let args_line = build_inno_setup_args(&install_dir, &log_path, all_users);

            if needs_elevation {
                return texplorer_platform::launch_executable_elevated(
                    &staged.source_path,
                    &args_line,
                    Some(&staged.stage_dir),
                );
            }

            let spawn_res = Command::new(&staged.source_path)
                .raw_arg(&args_line)
                .current_dir(&staged.stage_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(WIN_CREATE_NEW_PROCESS_GROUP)
                .spawn();

            match spawn_res {
                Ok(_) => Ok(()),
                // ERROR_ELEVATION_REQUIRED (740): prompt via native UAC ShellExecuteW("runas").
                Err(err) if err.raw_os_error() == Some(740) => {
                    texplorer_platform::launch_executable_elevated(
                        &staged.source_path,
                        &args_line,
                        Some(&staged.stage_dir),
                    )
                }
                Err(err) => Err(format_win32_launch_error(&staged.version_label, err)),
            }
        }
        InstallTargetKind::WindowsPortableExe => {
            let backup_path = swap_portable_executable(&staged.source_path, &staged.target_exe)?;
            let current_pid = std::process::id().to_string();
            let relaunch_res = Command::new(&staged.target_exe)
                .args(["--wait-pid", &current_pid])
                .current_dir(install_dir_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(WIN_CREATE_NEW_PROCESS_GROUP)
                .spawn();

            match relaunch_res {
                Ok(_) => {
                    let _ = fs::remove_dir_all(&staged.stage_dir);
                    Ok(())
                }
                Err(err) => {
                    // Roll back so the user is never left with an unlaunchable binary.
                    let _ = fs::remove_file(&staged.target_exe);
                    let _ = fs::rename(&backup_path, &staged.target_exe);
                    Err(format_win32_launch_error(&staged.version_label, err))
                }
            }
        }
        InstallTargetKind::LinuxDebPackage
        | InstallTargetKind::LinuxTarball
        | InstallTargetKind::ManualBrowserFallback => {
            Err("Automatic self-update is unavailable for this installation.".to_string())
        }
    }
}

#[cfg(target_os = "linux")]
fn run_linux_deb_install(deb_path: &Path, version_label: &str) -> Result<(), String> {
    let method = detect_linux_deb_elevation_method().ok_or_else(|| {
        "Cannot elevate to install .deb package; update via terminal: curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh -s -- --deb".to_string()
    })?;
    let deb_str = deb_path
        .to_str()
        .ok_or_else(|| "Downloaded .deb path contains invalid UTF-8.".to_string())?;

    let run_cmd = |program: &str, args: &[&str]| -> Result<std::process::Output, String> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed invoking `{program}` for TExplorer {version_label}: {e}"))
    };

    let output = match method {
        LinuxElevationMethod::DirectRoot => Command::new("dpkg")
            .args(["-i", deb_str])
            .env("DEBIAN_FRONTEND", "noninteractive")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed running dpkg for TExplorer {version_label}: {e}"))?,
        LinuxElevationMethod::PasswordlessSudo => run_cmd(
            "sudo",
            &[
                "-n",
                "env",
                "DEBIAN_FRONTEND=noninteractive",
                "dpkg",
                "-i",
                deb_str,
            ],
        )?,
        LinuxElevationMethod::Pkexec => run_cmd(
            "pkexec",
            &[
                "env",
                "DEBIAN_FRONTEND=noninteractive",
                "dpkg",
                "-i",
                deb_str,
            ],
        )?,
    };

    if output.status.success() {
        return Ok(());
    }

    // If dpkg reported unmet dependencies and we have non-interactive privilege, fix via apt-get.
    if matches!(
        method,
        LinuxElevationMethod::DirectRoot | LinuxElevationMethod::PasswordlessSudo
    ) && command_exists_in_path("apt-get")
    {
        let fix_out = match method {
            LinuxElevationMethod::DirectRoot => Command::new("apt-get")
                .args(["install", "-y", "-f"])
                .env("DEBIAN_FRONTEND", "noninteractive")
                .stdin(Stdio::null())
                .output(),
            LinuxElevationMethod::PasswordlessSudo => Command::new("sudo")
                .args([
                    "-n",
                    "env",
                    "DEBIAN_FRONTEND=noninteractive",
                    "apt-get",
                    "install",
                    "-y",
                    "-f",
                ])
                .stdin(Stdio::null())
                .output(),
            LinuxElevationMethod::Pkexec => unreachable!(),
        };
        if let Ok(out) = fix_out
            && out.status.success()
        {
            return Ok(());
        }
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let code = output.status.code();
    if method == LinuxElevationMethod::Pkexec {
        if code == Some(126) {
            return Err("Update canceled by user.".to_string());
        }
        if code == Some(127)
            || stderr.contains("No authentication agent")
            || stderr.contains("Error getting authority")
        {
            return Err(
                "No Polkit authentication agent available to elevate .deb install. Update in a terminal with: curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh -s -- --deb".to_string(),
            );
        }
    }

    let detail = if stderr.is_empty() {
        format!("exit code {:?}", code)
    } else {
        stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or(stderr.as_str())
            .to_string()
    };
    Err(format!(
        "Failed installing TExplorer {version_label} .deb package: {detail}"
    ))
}

#[cfg(target_os = "linux")]
fn apply_linux_update_native(staged: &StagedUpdate) -> Result<(), String> {
    let install_dir_path = staged
        .target_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory.".to_string())?;
    let current_pid = std::process::id().to_string();

    match staged.kind {
        InstallTargetKind::LinuxTarball => {
            let backup_path = swap_portable_executable(&staged.source_path, &staged.target_exe)?;
            let relaunch_res = Command::new(&staged.target_exe)
                .args(["--wait-pid", &current_pid])
                .current_dir(install_dir_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();

            match relaunch_res {
                Ok(_) => {
                    let _ = fs::remove_dir_all(&staged.stage_dir);
                    Ok(())
                }
                Err(err) => {
                    let _ = fs::remove_file(&staged.target_exe);
                    let _ = fs::rename(&backup_path, &staged.target_exe);
                    Err(format!(
                        "Failed relaunching TExplorer {}: {err}",
                        staged.version_label
                    ))
                }
            }
        }
        InstallTargetKind::LinuxDebPackage => {
            let install_res = run_linux_deb_install(&staged.source_path, &staged.version_label);
            let _ = fs::remove_dir_all(&staged.stage_dir);
            install_res?;

            Command::new(&staged.target_exe)
                .args(["--wait-pid", &current_pid])
                .current_dir(install_dir_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|err| {
                    format!(
                        "Updated to TExplorer {}, but failed to relaunch automatically: {err}",
                        staged.version_label
                    )
                })
        }
        InstallTargetKind::WindowsSetupInstaller
        | InstallTargetKind::WindowsPortableExe
        | InstallTargetKind::ManualBrowserFallback => {
            Err("Automatic self-update is unavailable for this installation.".to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Extracts the release tag name from a redirected GitHub release URL such as
/// `https://github.com/Textic/TExplorer/releases/tag/v0.6.1`.
pub fn extract_tag_from_release_url(url: &str) -> Option<String> {
    let (_, after_tag) = url.split_once("/releases/tag/")?;
    let tag = after_tag
        .split(['?', '#', '/'])
        .next()
        .unwrap_or("")
        .trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_string())
    }
}

/// Parses `(asset_name, download_url)` pairs from a release `SHA256SUMS.txt` file
/// for the given `tag_name`, avoiding the rate-limited GitHub REST API.
pub fn parse_assets_from_sha256sums(sums_text: &str, tag_name: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let cleaned = raw_name.trim_start_matches('*').trim_start_matches("./");
        let basename = cleaned.rsplit(['/', '\\']).next().unwrap_or(cleaned).trim();
        if basename.is_empty() {
            continue;
        }
        let url = format!("{REPO_URL}/releases/download/{tag_name}/{basename}");
        pairs.push((basename.to_string(), url));
    }
    pairs
}

fn build_update_info(
    tag_name: String,
    release_url: String,
    published_at: String,
    pairs: &[(String, String)],
    checksum_url: Option<String>,
) -> UpdateInfo {
    let version = tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let preferred_kind = detect_install_kind();
    let (asset_name, download_url, install_kind) =
        match pick_asset_for_install(pairs, preferred_kind, std::env::consts::OS) {
            Some((name, url, kind)) => (name.to_string(), url.to_string(), kind),
            None => (
                String::new(),
                release_url.clone(),
                InstallTargetKind::ManualBrowserFallback,
            ),
        };

    UpdateInfo {
        version,
        tag_name,
        release_url,
        download_url,
        asset_name,
        checksum_url,
        published_at,
        install_kind,
    }
}

/// Fallback update check using `github.com/.../releases/latest` HTTP redirect + `SHA256SUMS.txt`,
/// which does not consume GitHub's 60 req/hr unauthenticated REST API quota (HTTP 403 on shared IPs/CGNAT).
async fn check_for_updates_via_web_redirect(
    client: &reqwest::Client,
) -> Result<Option<UpdateInfo>, String> {
    let resp = client
        .get(LATEST_RELEASE_WEB_URL)
        .header("Accept", "text/html,application/xhtml+xml")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    if resp.status().as_u16() == 404 {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(format!(
            "GitHub Releases returned HTTP {}",
            resp.status().as_u16()
        ));
    }

    let final_url = resp.url().as_str().to_string();
    let Some(tag_name) = extract_tag_from_release_url(&final_url) else {
        return Ok(None);
    };

    if !is_newer_version(CURRENT_VERSION, &tag_name) {
        return Ok(None);
    }

    let release_url = format!("{REPO_URL}/releases/tag/{tag_name}");
    let checksum_candidate = format!("{REPO_URL}/releases/download/{tag_name}/{SHA256SUMS_ASSET}");

    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut checksum_url: Option<String> = None;

    if let Ok(sum_resp) = client
        .get(&checksum_candidate)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        && sum_resp.status().is_success()
        && let Ok(text) = sum_resp.text().await
    {
        pairs = parse_assets_from_sha256sums(&text, &tag_name);
        if !pairs.is_empty() {
            checksum_url = Some(checksum_candidate);
        }
    }

    // If SHA256SUMS.txt wasn't present on that release, still allow opening Releases in browser.
    Ok(Some(build_update_info(
        tag_name,
        release_url,
        String::new(),
        &pairs,
        checksum_url,
    )))
}

pub async fn check_for_updates() -> Result<Option<UpdateInfo>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("TExplorer/{CURRENT_VERSION}"))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let resp = client
        .get(LATEST_RELEASE_API_URL)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;

    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(None);
    }

    // Unauthenticated GitHub REST API is limited to 60 requests/hour per IP (often exhausted on
    // ISP CGNAT / shared Wi-Fi / VPNs -> HTTP 403/429). Seamlessly fall back to the non-API
    // web release redirect which has no REST API rate limit.
    if matches!(status, 403 | 429) || status >= 500 {
        return check_for_updates_via_web_redirect(&client).await.map_err(|fallback_err| {
            if status == 403 || status == 429 {
                format!("GitHub rate limit reached (HTTP {status}); {fallback_err}")
            } else {
                format!("GitHub API returned HTTP {status}; {fallback_err}")
            }
        });
    }

    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {status}"));
    }

    let rel: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Invalid GitHub release payload: {e}"))?;

    if rel.draft || rel.prerelease || !is_newer_version(CURRENT_VERSION, &rel.tag_name) {
        return Ok(None);
    }

    let pairs: Vec<(String, String)> = rel
        .assets
        .iter()
        .map(|a| (a.name.clone(), a.browser_download_url.clone()))
        .collect();
    let checksum_url = pairs
        .iter()
        .find(|(name, _)| name == SHA256SUMS_ASSET)
        .map(|(_, url)| url.clone());
    let published_at = rel
        .published_at
        .as_deref()
        .and_then(|s| s.split('T').next())
        .unwrap_or("")
        .to_string();

    Ok(Some(build_update_info(
        rel.tag_name,
        rel.html_url,
        published_at,
        &pairs,
        checksum_url,
    )))
}

pub fn open_url_in_browser(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Refusing to open non-HTTP URL.".to_string());
    }

    #[cfg(target_os = "windows")]
    let status = Command::new("explorer.exe").arg(trimmed).spawn();
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(trimmed).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = Command::new("xdg-open").arg(trimmed).spawn();

    status
        .map(|_| ())
        .map_err(|e| format!("Failed to open browser: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_and_picks_windows_assets() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0)));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));

        let assets = vec![
            (
                "texplorer-v0.1.1-windows-x86_64.exe".to_string(),
                "https://example.com/portable.exe".to_string(),
            ),
            (
                "texplorer-v0.1.1-windows-x86_64-setup.exe".to_string(),
                "https://example.com/setup.exe".to_string(),
            ),
        ];

        assert_eq!(
            pick_asset_for_install(&assets, InstallTargetKind::WindowsSetupInstaller, "windows"),
            Some((
                "texplorer-v0.1.1-windows-x86_64-setup.exe",
                "https://example.com/setup.exe",
                InstallTargetKind::WindowsSetupInstaller,
            ))
        );
        assert_eq!(
            pick_asset_for_install(&assets, InstallTargetKind::WindowsPortableExe, "windows"),
            Some((
                "texplorer-v0.1.1-windows-x86_64.exe",
                "https://example.com/portable.exe",
                InstallTargetKind::WindowsPortableExe,
            ))
        );
    }

    #[test]
    fn parses_sha256_entries() {
        let sums = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  texplorer-v0.1.1-windows-x86_64.exe\n";
        assert_eq!(
            parse_sha256_for_asset(sums, "texplorer-v0.1.1-windows-x86_64.exe"),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string())
        );
        assert_eq!(
            parse_sha256_for_asset(sums, "texplorer-v0.1.1-windows-x86_64-setup.exe"),
            None
        );
    }

    #[test]
    fn extracts_tag_and_assets_for_web_redirect_fallback() {
        assert_eq!(
            extract_tag_from_release_url(
                "https://github.com/Textic/TExplorer/releases/tag/v0.6.1"
            ),
            Some("v0.6.1".to_string())
        );
        assert_eq!(
            extract_tag_from_release_url(
                "https://github.com/Textic/TExplorer/releases/tag/v0.6.1?foo=bar"
            ),
            Some("v0.6.1".to_string())
        );
        assert_eq!(
            extract_tag_from_release_url("https://github.com/Textic/TExplorer/releases"),
            None
        );

        let sums = "\
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  texplorer-v0.6.1-windows-x86_64-setup.exe
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  texplorer-v0.6.1-windows-x86_64.exe
";
        let assets = parse_assets_from_sha256sums(sums, "v0.6.1");
        assert_eq!(assets.len(), 2);
        assert_eq!(
            assets[0],
            (
                "texplorer-v0.6.1-windows-x86_64-setup.exe".to_string(),
                "https://github.com/Textic/TExplorer/releases/download/v0.6.1/texplorer-v0.6.1-windows-x86_64-setup.exe".to_string()
            )
        );
    }

    #[test]
    fn native_updater_builds_inno_args_parses_wait_pid_and_swaps_portable_exe() {
        let user_args = build_inno_setup_args(
            r"C:\Users\Demo\AppData\Local\Programs\TExplorer\",
            Path::new(r"C:\Users\Demo\AppData\Local\TExplorer\updates\last-inno-setup.log"),
            false,
        );
        assert!(user_args.contains("/SILENT"));
        assert!(user_args.contains("/CURRENTUSER"));
        assert!(user_args.contains(r#"/DIR="C:\Users\Demo\AppData\Local\Programs\TExplorer""#));
        assert!(user_args.contains("/RELAUNCH"));

        let admin_args = build_inno_setup_args(
            r"C:\Program Files\TExplorer",
            Path::new(r"C:\Temp\inno.log"),
            true,
        );
        assert!(admin_args.contains("/ALLUSERS"));
        assert!(admin_args.contains("/RELAUNCH"));

        let mut args1 = vec![
            "--wait-pid".to_string(),
            "4242".to_string(),
            r"C:\Projects".to_string(),
        ];
        assert_eq!(take_wait_pid_arg(&mut args1), Some(4242));
        assert_eq!(args1, vec![r"C:\Projects".to_string()]);

        let mut args2 = vec!["--wait-pid=9876".to_string()];
        assert_eq!(take_wait_pid_arg(&mut args2), Some(9876));
        assert!(args2.is_empty());

        // Portable rename-swap + cleanup test in an isolated temp folder.
        let tmp = std::env::temp_dir().join(format!(
            "texplorer_native_upd_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let target = tmp.join("texplorer.exe");
        let source = tmp.join("new.exe");
        let keep = tmp.join("README.md");
        fs::write(&target, b"OLD_BINARY").unwrap();
        fs::write(&source, b"NEW_BINARY").unwrap();
        fs::write(&keep, b"docs").unwrap();

        let backup = swap_portable_executable(&source, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY");
        assert_eq!(fs::read(&backup).unwrap(), b"OLD_BINARY");

        // Rollback check if source does not exist.
        let missing = tmp.join("missing.exe");
        assert!(swap_portable_executable(&missing, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY");

        // Cleanup deletes only `.old*` backups, keeping the active exe and other files.
        cleanup_old_executables_in_dir(&tmp, "texplorer.exe");
        assert!(!backup.exists());
        assert!(target.exists());
        assert!(keep.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detects_and_picks_linux_deb_and_tarball_assets_and_verifies_payloads() {
        assert_eq!(
            detect_install_kind_for("linux", "x86_64", false, true, true, false),
            InstallTargetKind::LinuxDebPackage
        );
        assert_eq!(
            detect_install_kind_for("linux", "x86_64", false, true, false, false),
            InstallTargetKind::ManualBrowserFallback
        );
        assert_eq!(
            detect_install_kind_for("linux", "x86_64", false, false, false, true),
            InstallTargetKind::LinuxTarball
        );
        assert_eq!(
            detect_install_kind_for("linux", "aarch64", false, false, false, true),
            InstallTargetKind::ManualBrowserFallback
        );

        let assets = vec![
            (
                "texplorer-v1.0.1-windows-x86_64-setup.exe".to_string(),
                "https://example.com/setup.exe".to_string(),
            ),
            (
                "texplorer-v1.0.1-linux-x86_64.deb".to_string(),
                "https://example.com/texplorer.deb".to_string(),
            ),
            (
                "texplorer-v1.0.1-linux-x86_64.tar.gz".to_string(),
                "https://example.com/texplorer.tar.gz".to_string(),
            ),
        ];

        assert_eq!(
            pick_asset_for_install(&assets, InstallTargetKind::LinuxDebPackage, "linux"),
            Some((
                "texplorer-v1.0.1-linux-x86_64.deb",
                "https://example.com/texplorer.deb",
                InstallTargetKind::LinuxDebPackage,
            ))
        );
        assert_eq!(
            pick_asset_for_install(&assets, InstallTargetKind::LinuxTarball, "linux"),
            Some((
                "texplorer-v1.0.1-linux-x86_64.tar.gz",
                "https://example.com/texplorer.tar.gz",
                InstallTargetKind::LinuxTarball,
            ))
        );
        assert_eq!(
            pick_asset_for_install(&assets, InstallTargetKind::ManualBrowserFallback, "linux"),
            Some((
                "texplorer-v1.0.1-linux-x86_64.deb",
                "https://example.com/texplorer.deb",
                InstallTargetKind::ManualBrowserFallback,
            ))
        );

        let tmp = std::env::temp_dir().join(format!(
            "texplorer_linux_upd_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Debian `ar` header verification.
        let valid_deb = tmp.join("valid.deb");
        fs::write(&valid_deb, b"!<arch>\ndebian-binary").unwrap();
        assert!(verify_deb_archive_header(&valid_deb).is_ok());

        let bad_deb = tmp.join("bad.deb");
        fs::write(&bad_deb, b"NOT_A_DEB").unwrap();
        assert!(verify_deb_archive_header(&bad_deb).is_err());

        // Real `.tar.gz` extraction + ELF magic verification.
        let valid_tar = tmp.join("valid.tar.gz");
        {
            let f = fs::File::create(&valid_tar).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
            let mut builder = tar::Builder::new(enc);
            let elf_bytes = b"\x7FELF\x02\x01\x01\x00fake-binary";
            let mut header = tar::Header::new_gnu();
            header.set_size(elf_bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    "texplorer-v1.0.1-linux-x86_64/texplorer",
                    &elf_bytes[..],
                )
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let extracted = extract_linux_tarball_binary(&valid_tar, &tmp).unwrap();
        assert!(fs::read(&extracted).unwrap().starts_with(b"\x7FELF"));

        // Non-ELF payload inside tarball must be rejected.
        let bad_tar = tmp.join("bad.tar.gz");
        {
            let f = fs::File::create(&bad_tar).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
            let mut builder = tar::Builder::new(enc);
            let bad_bytes = b"#!/bin/sh\necho nope\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(bad_bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "texplorer", &bad_bytes[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        assert!(extract_linux_tarball_binary(&bad_tar, &tmp).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }
}
