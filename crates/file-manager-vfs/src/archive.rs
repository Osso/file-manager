//! Transparent virtual archive provider supporting `.zip`, `.7z`, `.tar`, and `.tar.gz`/`.tgz`:
//! - Cached directory listing (`Location::Archive`) with virtual intermediate folder synthesis
//! - In-memory single-entry reading for Columns and Spacebar QuickLook previews
//! - Safe Zip-Slip-protected extraction (full archive or selective entries/subfolders)
//! - Deflate `.zip` compression from selected files and folders

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use chrono::{Local, NaiveDate, TimeZone as _};
use std::time::UNIX_EPOCH;

use file_manager_core::{
    EntryFlags, FileEntry, Location, classify_extension, location::normalize_archive_inner,
};
use flate2::read::GzDecoder;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Tar,
    TarGz,
}

#[derive(Debug, Clone)]
struct ArchiveRawEntry {
    inner_path: String,
    is_dir: bool,
    size: u64,
    modified_secs: i64,
}

type ArchiveCacheMap = HashMap<(PathBuf, i64), Vec<ArchiveRawEntry>>;

/// Sentinel prefix returned in archive error strings when a `.zip` or `.7z` archive requires a password.
pub const ARCHIVE_PASSWORD_REQUIRED_PREFIX: &str = "ARCHIVE_PASSWORD_REQUIRED:";

static ARCHIVE_INDEX_CACHE: LazyLock<Mutex<ArchiveCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static ARCHIVE_PASSWORDS: LazyLock<Mutex<HashMap<PathBuf, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Stores an in-memory session password for an encrypted `.zip` or `.7z` archive and clears any cached index.
pub fn set_archive_password(archive_path: &Path, password: String) {
    if let Ok(mut guard) = ARCHIVE_PASSWORDS.lock() {
        if password.is_empty() {
            guard.remove(archive_path);
        } else {
            guard.insert(archive_path.to_path_buf(), password);
        }
    }
    invalidate_archive_cache(archive_path);
}

/// Returns `true` when an error string from `file-manager-vfs::archive` indicates a missing or wrong archive password.
pub fn is_archive_password_error(err: &str) -> bool {
    err.contains(ARCHIVE_PASSWORD_REQUIRED_PREFIX)
}

/// Removes the internal sentinel prefix before displaying an archive error to the user.
pub fn strip_archive_password_prefix(err: &str) -> &str {
    err.strip_prefix(ARCHIVE_PASSWORD_REQUIRED_PREFIX)
        .unwrap_or(err)
        .trim()
}

fn cached_archive_password(archive_path: &Path) -> Option<String> {
    ARCHIVE_PASSWORDS
        .lock()
        .ok()
        .and_then(|g| g.get(archive_path).cloned())
}

fn format_zip_error(archive_path: &Path, err: zip::result::ZipError) -> String {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if matches!(err, zip::result::ZipError::InvalidPassword)
        || lower.contains("password")
        || lower.contains("encrypted")
    {
        format!(
            "{ARCHIVE_PASSWORD_REQUIRED_PREFIX}Password required or incorrect for \"{}\".",
            archive_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        )
    } else {
        format!("Failed reading ZIP entry: {err}")
    }
}

fn format_sevenz_error(archive_path: &Path, err: sevenz_rust::Error) -> String {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if matches!(
        err,
        sevenz_rust::Error::PasswordRequired | sevenz_rust::Error::MaybeBadPassword(_)
    ) || lower.contains("password")
        || lower.contains("encrypted")
        || lower.contains("decrypt")
    {
        format!(
            "{ARCHIVE_PASSWORD_REQUIRED_PREFIX}Password required or incorrect for \"{}\".",
            archive_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        )
    } else {
        format!("Failed reading 7z archive: {err}")
    }
}

fn open_zip_entry<'a, R: Read + io::Seek>(
    zip: &'a mut zip::ZipArchive<R>,
    index: usize,
    archive_path: &Path,
    password: Option<&str>,
) -> Result<zip::read::ZipFile<'a, R>, String> {
    if let Some(pw) = password {
        zip.by_index_decrypt(index, pw.as_bytes())
            .map_err(|e| format_zip_error(archive_path, e))
    } else {
        zip.by_index(index)
            .map_err(|e| format_zip_error(archive_path, e))
    }
}

/// Detects the supported virtual archive format from a file's extension.
pub fn detect_archive_format(path: &Path) -> Option<ArchiveFormat> {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if lower.ends_with(".zip") {
        Some(ArchiveFormat::Zip)
    } else if lower.ends_with(".7z") {
        Some(ArchiveFormat::SevenZ)
    } else if lower.ends_with(".tar") {
        Some(ArchiveFormat::Tar)
    } else {
        None
    }
}

/// Returns `true` when `path` is a browsable archive (`.zip`, `.7z`, `.tar`, `.tar.gz`, `.tgz`).
pub fn is_supported_archive(path: &Path) -> bool {
    detect_archive_format(path).is_some()
}

/// Lists immediate virtual children of `inner_path` inside `archive_path`.
pub fn list_archive_dir(archive_path: &Path, inner_path: &str) -> Result<Vec<FileEntry>, String> {
    let all = load_or_cache_archive_entries(archive_path)?;
    let prefix = normalize_archive_inner(inner_path);

    let mut folders: BTreeMap<String, i64> = BTreeMap::new();
    let mut files: Vec<(String, ArchiveRawEntry)> = Vec::new();

    for entry in &all {
        let Some(rel) = child_relative_path(&entry.inner_path, &prefix) else {
            continue;
        };
        // An entry below a subfolder only marks that subfolder; folders take the newest mtime.
        let folder = match rel.split_once('/') {
            Some((dir_name, _)) => Some(dir_name),
            None if entry.is_dir => Some(rel),
            None => None,
        };
        match folder {
            Some(name) if !name.is_empty() => {
                let slot = folders.entry(name.to_string()).or_insert(0);
                *slot = (*slot).max(entry.modified_secs);
            }
            Some(_) => {}
            None => files.push((rel.to_string(), entry.clone())),
        }
    }

    let mut out = Vec::with_capacity(folders.len() + files.len());
    for (name, mtime) in folders {
        let child_inner = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let (kind, type_label) = classify_extension("", true, false);
        out.push(FileEntry {
            name,
            extension: String::new(),
            location: Location::archive(archive_path, child_inner),
            size: None,
            modified_secs: mtime,
            created_secs: mtime,
            flags: EntryFlags::IS_DIR,
            kind,
            type_label,
        });
    }

    for (name, raw) in files {
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let (kind, type_label) = classify_extension(&ext, false, false);
        out.push(FileEntry {
            name,
            extension: ext,
            location: Location::archive(archive_path, &raw.inner_path),
            size: Some(raw.size),
            modified_secs: raw.modified_secs,
            created_secs: raw.modified_secs,
            flags: EntryFlags::empty(),
            kind,
            type_label,
        });
    }

    Ok(out)
}

/// `inner` relative to the archive folder `prefix` ("" for the root); `None` when `inner` is not
/// strictly below `prefix`.
fn child_relative_path<'a>(inner: &'a str, prefix: &str) -> Option<&'a str> {
    let rel = if prefix.is_empty() {
        inner
    } else {
        inner.strip_prefix(prefix)?.strip_prefix('/')?
    };
    (!rel.is_empty()).then_some(rel)
}

/// Reads up to `max_bytes` from a single file inside an archive for instant Columns/QuickLook previews.
pub fn read_archive_entry_bytes(
    archive_path: &Path,
    inner_path: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let format = detect_archive_format(archive_path)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive_path.display()))?;
    let target = normalize_archive_inner(inner_path);
    if target.is_empty() {
        return Err("Archive path refers to a directory.".to_string());
    }

    match format {
        ArchiveFormat::Zip => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening archive: {e}"))?;
            let mut zip = zip::ZipArchive::new(file)
                .map_err(|e| format!("Failed reading ZIP archive: {e}"))?;
            let pw = cached_archive_password(archive_path);
            let found = (0..zip.len()).find_map(|i| {
                let raw = zip.by_index_raw(i).ok()?;
                (normalize_archive_inner(raw.name()) == target).then(|| (i, raw.is_dir()))
            });
            let i = match found {
                Some((_, true)) => {
                    return Err("Selected archive entry is a directory.".to_string());
                }
                Some((i, false)) => i,
                None => return Err(format!("Entry \"{target}\" not found in ZIP archive.")),
            };
            let mut entry = open_zip_entry(&mut zip, i, archive_path, pw.as_deref())?;
            read_bounded(&mut entry, max_bytes)
        }
        ArchiveFormat::Tar => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?;
            read_tar_entry_bytes(file, &target, max_bytes)
        }
        ArchiveFormat::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?;
            let gz = GzDecoder::new(file);
            read_tar_entry_bytes(gz, &target, max_bytes)
        }
        ArchiveFormat::SevenZ => {
            let mut reader = open_sevenz(archive_path)?;
            let mut found: Option<(Vec<u8>, bool)> = None;
            reader
                .for_each_entries(|entry, r| {
                    if !entry.is_directory() && normalize_archive_inner(entry.name()) == target {
                        let (bytes, trunc) =
                            read_bounded(r, max_bytes).map_err(sevenz_rust::Error::other)?;
                        found = Some((bytes, trunc));
                        return Ok(false);
                    }
                    Ok(true)
                })
                .map_err(|e| format_sevenz_error(archive_path, e))?;
            found.ok_or_else(|| format!("Entry \"{target}\" not found in 7z archive."))
        }
    }
}

/// Extracts an entire archive safely into `dest_dir` with Zip-Slip path sanitization.
pub fn extract_archive_all(archive_path: &Path, dest_dir: &Path) -> Result<usize, String> {
    extract_archive_entries(archive_path, &[], dest_dir)
}

/// Extracts either all entries (when `inner_paths` is empty) or only matching files/subfolders
/// from `archive_path` into `dest_dir`.
pub fn extract_archive_entries(
    archive_path: &Path,
    inner_paths: &[String],
    dest_dir: &Path,
) -> Result<usize, String> {
    let format = detect_archive_format(archive_path)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive_path.display()))?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating destination folder: {e}"))?;

    let filters: Vec<String> = inner_paths
        .iter()
        .map(|s| normalize_archive_inner(s))
        .filter(|s| !s.is_empty())
        .collect();

    match format {
        ArchiveFormat::Zip => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
            let mut zip = zip::ZipArchive::new(file)
                .map_err(|e| format!("Failed reading ZIP archive: {e}"))?;
            let pw = cached_archive_password(archive_path);
            let mut extracted = 0usize;
            for i in 0..zip.len() {
                let norm = match zip.by_index_raw(i) {
                    Ok(raw) => normalize_archive_inner(raw.name()),
                    Err(_) => continue,
                };
                let Some(rel_out) = match_extract_relative(&norm, &filters) else {
                    continue;
                };
                let mut entry = open_zip_entry(&mut zip, i, archive_path, pw.as_deref())?;
                let is_dir = entry.is_dir();
                if write_extracted_entry(dest_dir, &rel_out, is_dir, &mut entry)? {
                    extracted += 1;
                }
            }
            Ok(extracted)
        }
        ArchiveFormat::Tar => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?;
            extract_tar_stream(file, &filters, dest_dir)
        }
        ArchiveFormat::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?;
            extract_tar_stream(GzDecoder::new(file), &filters, dest_dir)
        }
        ArchiveFormat::SevenZ => {
            let mut reader = open_sevenz(archive_path)?;
            let mut extracted = 0usize;
            reader
                .for_each_entries(|entry, r| {
                    let norm = normalize_archive_inner(entry.name());
                    let Some(rel_out) = match_extract_relative(&norm, &filters) else {
                        return Ok(true);
                    };
                    if write_extracted_entry(dest_dir, &rel_out, entry.is_directory(), r)
                        .map_err(sevenz_rust::Error::other)?
                    {
                        extracted += 1;
                    }
                    Ok(true)
                })
                .map_err(|e| format_sevenz_error(archive_path, e))?;
            Ok(extracted)
        }
    }
}

/// Compresses one or more local files/folders into a Deflate `.zip` archive at `output_zip`.
pub fn compress_to_zip(sources: &[PathBuf], output_zip: &Path) -> Result<usize, String> {
    if sources.is_empty() {
        return Err("No items selected to compress.".to_string());
    }
    let out_file = File::create(output_zip)
        .map_err(|e| format!("Failed creating ZIP \"{}\": {e}", output_zip.display()))?;
    let mut writer = zip::ZipWriter::new(out_file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut file_count = 0usize;

    for src in sources {
        let base_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "item".to_string());
        if src.is_dir() {
            add_dir_to_zip(&mut writer, src, &base_name, options, &mut file_count)?;
        } else if src.is_file() {
            add_file_to_zip(&mut writer, src, &base_name, options)?;
            file_count += 1;
        }
    }

    writer
        .finish()
        .map_err(|e| format!("Failed finalizing ZIP archive: {e}"))?;
    invalidate_archive_cache(output_zip);
    Ok(file_count)
}

pub fn invalidate_archive_cache(archive_path: &Path) {
    if let Ok(mut guard) = ARCHIVE_INDEX_CACHE.lock() {
        guard.retain(|(p, _), _| p != archive_path);
    }
}

fn add_dir_to_zip<W: Write + io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    dir: &Path,
    prefix: &str,
    options: SimpleFileOptions,
    count: &mut usize,
) -> Result<(), String> {
    let dir_key = format!("{}/", prefix.trim_end_matches('/'));
    writer
        .add_directory(dir_key, options)
        .map_err(|e| format!("Failed adding directory to ZIP: {e}"))?;

    let rd = std::fs::read_dir(dir)
        .map_err(|e| format!("Failed reading folder \"{}\": {e}", dir.display()))?;
    for item in rd.flatten() {
        let path = item.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let child_name = item.file_name().to_string_lossy().into_owned();
        let child_key = format!("{prefix}/{child_name}");
        if meta.is_dir() {
            add_dir_to_zip(writer, &path, &child_key, options, count)?;
        } else if meta.is_file() {
            add_file_to_zip(writer, &path, &child_key, options)?;
            *count += 1;
        }
    }
    Ok(())
}

fn add_file_to_zip<W: Write + io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    src: &Path,
    zip_name: &str,
    options: SimpleFileOptions,
) -> Result<(), String> {
    writer
        .start_file(zip_name, options)
        .map_err(|e| format!("Failed adding \"{zip_name}\" to ZIP: {e}"))?;
    let mut f =
        File::open(src).map_err(|e| format!("Failed reading \"{}\": {e}", src.display()))?;
    io::copy(&mut f, writer).map_err(|e| format!("Failed writing \"{zip_name}\" to ZIP: {e}"))?;
    Ok(())
}

fn load_or_cache_archive_entries(archive_path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let mtime = std::fs::metadata(archive_path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let key = (archive_path.to_path_buf(), mtime);

    if let Ok(guard) = ARCHIVE_INDEX_CACHE.lock()
        && let Some(cached) = guard.get(&key)
    {
        return Ok(cached.clone());
    }

    let format = detect_archive_format(archive_path)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive_path.display()))?;
    let entries = match format {
        ArchiveFormat::Zip => index_zip(archive_path)?,
        ArchiveFormat::Tar => index_tar_stream(
            File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?,
        )?,
        ArchiveFormat::TarGz => index_tar_stream(GzDecoder::new(
            File::open(archive_path).map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?,
        ))?,
        ArchiveFormat::SevenZ => index_sevenz(archive_path)?,
    };

    if let Ok(mut guard) = ARCHIVE_INDEX_CACHE.lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, entries.clone());
    }
    Ok(entries)
}

fn index_zip(path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let file = File::open(path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed parsing ZIP archive: {e}"))?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index_raw(i) else {
            continue;
        };
        let norm = normalize_archive_inner(entry.name());
        if norm.is_empty() {
            continue;
        }
        let modified_secs = entry
            .last_modified()
            .and_then(zip_datetime_to_unix)
            .unwrap_or(0);
        out.push(ArchiveRawEntry {
            inner_path: norm,
            is_dir: entry.is_dir(),
            size: entry.size(),
            modified_secs,
        });
    }
    Ok(out)
}

/// ZIP (DOS) timestamps are local wall-clock time with no zone.
fn zip_datetime_to_unix(dt: zip::DateTime) -> Option<i64> {
    let naive = NaiveDate::from_ymd_opt(dt.year().into(), dt.month().into(), dt.day().into())?
        .and_hms_opt(dt.hour().into(), dt.minute().into(), dt.second().into())?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|t| t.timestamp())
}

fn index_tar_stream<R: Read>(reader: R) -> Result<Vec<ArchiveRawEntry>, String> {
    let mut tar = tar::Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| format!("Failed parsing TAR archive: {e}"))?;
    let mut out = Vec::new();
    for item in entries.flatten() {
        let Ok(raw_path) = item.path() else {
            continue;
        };
        let norm = normalize_archive_inner(&raw_path.to_string_lossy());
        if norm.is_empty() {
            continue;
        }
        let header = item.header();
        let is_dir = header.entry_type().is_dir();
        let size = header.size().unwrap_or(0);
        let modified_secs = header.mtime().unwrap_or(0) as i64;
        out.push(ArchiveRawEntry {
            inner_path: norm,
            is_dir,
            size,
            modified_secs,
        });
    }
    Ok(out)
}

fn index_sevenz(path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let reader = open_sevenz(path)?;
    let mut out = Vec::with_capacity(reader.archive().files.len());
    for entry in &reader.archive().files {
        let norm = normalize_archive_inner(entry.name());
        if norm.is_empty() {
            continue;
        }
        let modified_secs = if entry.has_last_modified_date {
            let ticks = entry.last_modified_date().to_raw();
            ((ticks / 10_000_000) as i64).saturating_sub(11_644_473_600)
        } else {
            0
        };
        out.push(ArchiveRawEntry {
            inner_path: norm,
            is_dir: entry.is_directory(),
            size: entry.size(),
            modified_secs,
        });
    }
    Ok(out)
}

fn read_tar_entry_bytes<R: Read>(
    reader: R,
    target: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let mut tar = tar::Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| format!("Failed reading TAR archive: {e}"))?;
    for item in entries {
        let mut entry = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        let raw_path = entry
            .path()
            .map_err(|e| format!("Invalid TAR entry path: {e}"))?;
        if normalize_archive_inner(&raw_path.to_string_lossy()) == target {
            if entry.header().entry_type().is_dir() {
                return Err("Selected archive entry is a directory.".to_string());
            }
            return read_bounded(&mut entry, max_bytes);
        }
    }
    Err(format!("Entry \"{target}\" not found in TAR archive."))
}

fn extract_tar_stream<R: Read>(
    reader: R,
    filters: &[String],
    dest_dir: &Path,
) -> Result<usize, String> {
    let mut tar = tar::Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| format!("Failed reading TAR archive: {e}"))?;
    let mut extracted = 0usize;
    for item in entries {
        let mut entry = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        let raw_path = entry
            .path()
            .map_err(|e| format!("Invalid TAR entry path: {e}"))?;
        let norm = normalize_archive_inner(&raw_path.to_string_lossy());
        let Some(rel_out) = match_extract_relative(&norm, filters) else {
            continue;
        };
        let is_dir = entry.header().entry_type().is_dir();
        if write_extracted_entry(dest_dir, &rel_out, is_dir, &mut entry)? {
            extracted += 1;
        }
    }
    Ok(extracted)
}

/// Writes one archive entry below `dest_dir` (Zip-Slip safe): a folder, or a file with its parent
/// folders. Returns whether a file was written.
fn write_extracted_entry(
    dest_dir: &Path,
    rel_out: &str,
    is_dir: bool,
    reader: &mut dyn Read,
) -> Result<bool, String> {
    let target_path = safe_join(dest_dir, rel_out)?;
    if is_dir {
        std::fs::create_dir_all(&target_path)
            .map_err(|e| format!("Failed creating folder \"{rel_out}\": {e}"))?;
        return Ok(false);
    }
    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent folder of \"{rel_out}\": {e}"))?;
    }
    let mut out_file = File::create(&target_path)
        .map_err(|e| format!("Failed creating extracted file \"{rel_out}\": {e}"))?;
    io::copy(reader, &mut out_file).map_err(|e| format!("Failed extracting \"{rel_out}\": {e}"))?;
    Ok(true)
}

/// Opens a 7z archive with the cached password for it, if any.
fn open_sevenz(path: &Path) -> Result<sevenz_rust::SevenZReader<File>, String> {
    let pw = cached_archive_password(path)
        .map(|s| sevenz_rust::Password::from(s.as_str()))
        .unwrap_or_else(sevenz_rust::Password::empty);
    sevenz_rust::SevenZReader::open(path, pw).map_err(|e| format_sevenz_error(path, e))
}

fn read_bounded<R: Read + ?Sized>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    let mut limited = reader.take((max_bytes + 1) as u64);
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading archive entry bytes: {e}"))?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    Ok((buf, truncated))
}

/// Determines whether `norm_entry` matches `filters` (empty = extract everything) and returns
/// the clean relative output path under `dest_dir`.
fn match_extract_relative(norm_entry: &str, filters: &[String]) -> Option<String> {
    if norm_entry.is_empty() {
        return None;
    }
    if filters.is_empty() {
        return Some(norm_entry.to_string());
    }
    for f in filters {
        if norm_entry == f {
            let leaf = norm_entry.rsplit('/').next().unwrap_or(norm_entry);
            return Some(leaf.to_string());
        }
        if let Some(rest) = norm_entry.strip_prefix(f)
            && let Some(sub) = rest.strip_prefix('/')
        {
            let folder_name = f.rsplit('/').next().unwrap_or(f);
            return Some(format!("{folder_name}/{sub}"));
        }
    }
    None
}

/// Joins `rel_posix` onto `dest_dir`, rejecting any `..` or root traversal (Zip-Slip guard).
fn safe_join(dest_dir: &Path, rel_posix: &str) -> Result<PathBuf, String> {
    let mut out = dest_dir.to_path_buf();
    for part in rel_posix.split('/').filter(|s| !s.is_empty()) {
        let p = Path::new(part);
        match p.components().next() {
            Some(Component::Normal(seg)) => out.push(seg),
            _ => {
                return Err(format!("Blocked unsafe archive path component \"{part}\"."));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_times_are_read_as_local_time() {
        // SAFETY: the only test in this crate that reads or writes TZ.
        unsafe { std::env::set_var("TZ", "America/Chicago") };
        let dt = zip::DateTime::from_date_and_time(2026, 12, 9, 14, 0, 0).unwrap();
        // 2026-12-09 14:00 CST.
        assert_eq!(zip_datetime_to_unix(dt), Some(1_796_846_400));
    }

    #[test]
    fn compresses_browses_reads_and_extracts_zip_archive() {
        let root =
            std::env::temp_dir().join(format!("file_manager_archive_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src_dir = root.join("src_data");
        std::fs::create_dir_all(src_dir.join("nested")).unwrap();
        std::fs::write(src_dir.join("readme.md"), b"# Hello Archive").unwrap();
        std::fs::write(src_dir.join("nested").join("code.rs"), b"fn ok() {}").unwrap();

        let zip_path = root.join("bundle.zip");
        let count = compress_to_zip(std::slice::from_ref(&src_dir), &zip_path).unwrap();
        assert_eq!(count, 2);
        assert!(is_supported_archive(&zip_path));

        let top = list_archive_dir(&zip_path, "").unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].name, "src_data");
        assert!(top[0].is_dir());

        let inside = list_archive_dir(&zip_path, "src_data").unwrap();
        assert_eq!(inside.len(), 2);
        assert!(inside.iter().any(|e| e.name == "nested" && e.is_dir()));
        assert!(inside.iter().any(|e| e.name == "readme.md" && !e.is_dir()));

        let (bytes, trunc) =
            read_archive_entry_bytes(&zip_path, "src_data/nested/code.rs", 1024).unwrap();
        assert!(!trunc);
        assert_eq!(bytes, b"fn ok() {}");

        let extract_dir = root.join("extracted");
        let extracted =
            extract_archive_entries(&zip_path, &["src_data/nested".to_string()], &extract_dir)
                .unwrap();
        assert_eq!(extracted, 1);
        assert_eq!(
            std::fs::read_to_string(extract_dir.join("nested").join("code.rs")).unwrap(),
            "fn ok() {}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_all_or_filtered_entries_from_tar_gz() {
        let root = std::env::temp_dir().join(format!("file_manager_tgz_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let archive = root.join("bundle.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(
                File::create(&archive).unwrap(),
                flate2::Compression::fast(),
            );
            let mut builder = tar::Builder::new(gz);
            for (name, body) in [("docs/readme.txt", &b"read me"[..]), ("top.txt", b"top")] {
                let mut header = tar::Header::new_gnu();
                header.set_size(body.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                builder.append_data(&mut header, name, body).unwrap();
            }
            builder.into_inner().unwrap().finish().unwrap();
        }

        let all = root.join("all");
        assert_eq!(extract_archive_all(&archive, &all).unwrap(), 2);
        assert_eq!(
            std::fs::read(all.join("docs/readme.txt")).unwrap(),
            b"read me"
        );
        assert_eq!(std::fs::read(all.join("top.txt")).unwrap(), b"top");

        let some = root.join("some");
        let extracted = extract_archive_entries(&archive, &["docs".to_string()], &some).unwrap();
        assert_eq!(extracted, 1);
        assert_eq!(
            std::fs::read(some.join("docs/readme.txt")).unwrap(),
            b"read me"
        );
        assert!(!some.join("top.txt").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn encrypted_zip_requires_password_and_unlocks_with_cached_secret() {
        let root = std::env::temp_dir().join(format!(
            "file_manager_enc_archive_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let zip_path = root.join("secret.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .with_aes_encryption(zip::AesMode::Aes256, "hunter2");
            writer.start_file("notes/secret.txt", options).unwrap();
            writer.write_all(b"top secret payload").unwrap();
            writer.finish().unwrap();
        }

        // Listing filenames in an encrypted ZIP succeeds without needing the password first.
        let top = list_archive_dir(&zip_path, "").unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].name, "notes");

        // Reading without password reports a password-required error.
        let missing_err = read_archive_entry_bytes(&zip_path, "notes/secret.txt", 1024)
            .expect_err("expected password error without password");
        assert!(
            is_archive_password_error(&missing_err),
            "unexpected error: {missing_err}"
        );

        // Wrong password also triggers password-required error.
        set_archive_password(&zip_path, "wrong-pass".to_string());
        let wrong_err = read_archive_entry_bytes(&zip_path, "notes/secret.txt", 1024)
            .expect_err("expected password error with wrong password");
        assert!(
            is_archive_password_error(&wrong_err),
            "unexpected error: {wrong_err}"
        );

        // Correct password unlocks both preview reading and extraction.
        set_archive_password(&zip_path, "hunter2".to_string());
        let (bytes, trunc) = read_archive_entry_bytes(&zip_path, "notes/secret.txt", 1024).unwrap();
        assert!(!trunc);
        assert_eq!(bytes, b"top secret payload");

        let extract_dir = root.join("out");
        let extracted = extract_archive_all(&zip_path, &extract_dir).unwrap();
        assert_eq!(extracted, 1);
        assert_eq!(
            std::fs::read_to_string(extract_dir.join("notes").join("secret.txt")).unwrap(),
            "top secret payload"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
