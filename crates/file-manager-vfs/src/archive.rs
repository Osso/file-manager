//! Transparent virtual archive provider supporting `.zip`, `.7z`, `.tar`, and `.tar.gz`/`.tgz`:
//! - Cached directory listing (`Location::Archive`) with virtual intermediate folder synthesis
//! - In-memory single-entry reading for Columns and Spacebar QuickLook previews
//! - Safe Zip-Slip-protected extraction (full archive or selective entries/subfolders)
//! - Deflate `.zip` compression from selected files and folders

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use chrono::{Local, NaiveDate, TimeZone as _};
use std::time::SystemTime;

use file_manager_core::{
    EntryFlags, FileEntry, Location, classify_extension, location::normalize_archive_inner,
};
use flate2::read::MultiGzDecoder;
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
    kind: EntryKind,
    size: u64,
    modified_secs: i64,
    /// Unix permission bits, when the archive stores them.
    mode: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
enum EntryKind {
    File,
    Dir,
    /// The link target, or `None` when the entry's data holds it (zip, 7z).
    Symlink(Option<PathBuf>),
    /// The archive path of the earlier entry this one is a hard link to (tar).
    HardLink(PathBuf),
    /// A device, FIFO or other entry type that is not extracted.
    Special,
}

/// Archive listings by path and the archive's (modified time, size, inode): a replaced archive
/// misses even within the same second.
type ArchiveCacheMap = HashMap<(PathBuf, (SystemTime, u64, u64)), Vec<ArchiveRawEntry>>;

/// An extracted file whose target path already exists.
pub struct ExtractClash<'a> {
    pub target: &'a Path,
    /// Size and modification time of the incoming archive entry.
    pub size: u64,
    pub modified_secs: i64,
}

/// Decides where a clashing file goes: `Some(path)` writes it there (the target itself
/// overwrites), `None` skips it; an error stops the extraction.
pub type ResolveClash<'r> = dyn FnMut(&ExtractClash<'_>) -> Result<Option<PathBuf>, String> + 'r;

/// Sentinel prefix returned in archive error strings when a `.zip` or `.7z` archive requires a password.
pub const ARCHIVE_PASSWORD_REQUIRED_PREFIX: &str = "ARCHIVE_PASSWORD_REQUIRED:";

static ARCHIVE_INDEX_CACHE: LazyLock<Mutex<ArchiveCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static ARCHIVE_PASSWORDS: LazyLock<Mutex<HashMap<PathBuf, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Both maps stay consistent if a holder panicked (every update is one insert or remove), so a
/// poisoned lock is used as it is rather than dropping the cache or the password.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stores an in-memory session password for an encrypted `.zip` or `.7z` archive and clears any cached index.
pub fn set_archive_password(archive_path: &Path, password: String) {
    let mut guard = lock(&ARCHIVE_PASSWORDS);
    if password.is_empty() {
        guard.remove(archive_path);
    } else {
        guard.insert(archive_path.to_path_buf(), password);
    }
    drop(guard);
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
    lock(&ARCHIVE_PASSWORDS).get(archive_path).cloned()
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

fn format_sevenz_error(archive_path: &Path, err: sevenz_rust2::Error) -> String {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if matches!(
        err,
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_)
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
    if !has_folder(&all, &prefix) {
        // Not an empty listing: a restored tab or typed path names a folder the archive lacks.
        return Err(format!("There is no folder \"{prefix}\" in this archive."));
    }

    let mut folders: BTreeMap<String, i64> = BTreeMap::new();
    let mut files: Vec<(String, ArchiveRawEntry)> = Vec::new();

    for entry in &all {
        let Some(rel) = child_relative_path(&entry.inner_path, &prefix) else {
            continue;
        };
        // An entry below a subfolder only marks that subfolder; folders take the newest mtime.
        let folder = match rel.split_once('/') {
            Some((dir_name, _)) => Some(dir_name),
            None if entry.kind == EntryKind::Dir => Some(rel),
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

    let folder_rows = folders
        .into_iter()
        .map(|(name, mtime)| archive_folder_entry(archive_path, &prefix, name, mtime));
    let file_rows = files
        .into_iter()
        .map(|(name, raw)| archive_file_entry(archive_path, name, &raw));
    Ok(folder_rows.chain(file_rows).collect())
}

/// Whether `prefix` names a folder of the archive: the root, a folder entry, or the parent of
/// any entry.
fn has_folder(all: &[ArchiveRawEntry], prefix: &str) -> bool {
    prefix.is_empty()
        || all.iter().any(|entry| {
            (entry.inner_path == prefix && entry.kind == EntryKind::Dir)
                || entry
                    .inner_path
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

fn archive_folder_entry(archive_path: &Path, prefix: &str, name: String, mtime: i64) -> FileEntry {
    let child_inner = if prefix.is_empty() {
        name.clone()
    } else {
        format!("{prefix}/{name}")
    };
    let (kind, type_label) = classify_extension("", true, false);
    let flags = EntryFlags::IS_DIR | crate::local::hidden_flag(&name);
    FileEntry {
        name,
        extension: String::new(),
        location: Location::archive(archive_path, child_inner),
        size: None,
        modified_secs: mtime,
        created_secs: mtime,
        flags,
        kind,
        type_label,
    }
}

/// A file row, flagged and classified as a local listing does it.
fn archive_file_entry(archive_path: &Path, name: String, raw: &ArchiveRawEntry) -> FileEntry {
    let ext = crate::local::extension_of(&name).to_ascii_lowercase();
    let is_symlink = matches!(raw.kind, EntryKind::Symlink(_));
    let (kind, type_label) = classify_extension(&ext, false, is_symlink);
    let mut flags = crate::local::hidden_flag(&name);
    if is_symlink {
        flags |= EntryFlags::IS_SYMLINK;
    }
    FileEntry {
        name,
        extension: ext,
        location: Location::archive(archive_path, &raw.inner_path),
        size: Some(raw.size),
        modified_secs: raw.modified_secs,
        created_secs: raw.modified_secs,
        flags,
        kind,
        type_label,
    }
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
        ArchiveFormat::Zip => read_zip_entry_bytes(archive_path, &target, max_bytes),
        ArchiveFormat::Tar => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?;
            read_tar_entry_bytes(file, &target, max_bytes)
        }
        ArchiveFormat::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?;
            let gz = MultiGzDecoder::new(file);
            read_tar_entry_bytes(gz, &target, max_bytes)
        }
        ArchiveFormat::SevenZ => read_sevenz_entry_bytes(archive_path, &target, max_bytes),
    }
}

/// Reads up to `max_bytes` of the ZIP file entry named `target`.
fn read_zip_entry_bytes(
    archive_path: &Path,
    target: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let file = File::open(archive_path).map_err(|e| format!("Failed opening archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed reading ZIP archive: {e}"))?;
    let pw = cached_archive_password(archive_path);
    let mut found = None;
    for i in 0..zip.len() {
        let raw = zip
            .by_index_raw(i)
            .map_err(|e| format_zip_error(archive_path, e))?;
        if zip_entry_name(&raw, archive_path)? == target {
            if raw.is_dir() {
                return Err("Selected archive entry is a directory.".to_string());
            }
            found = Some(i);
            break;
        }
    }
    let i = found.ok_or_else(|| format!("Entry \"{target}\" not found in ZIP archive."))?;
    let mut entry = open_zip_entry(&mut zip, i, archive_path, pw.as_deref())?;
    read_bounded(&mut entry, max_bytes)
}

/// Reads up to `max_bytes` of the 7z file entry named `target`.
fn read_sevenz_entry_bytes(
    archive_path: &Path,
    target: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let mut reader = open_sevenz(archive_path)?;
    let mut found: Option<(Vec<u8>, bool)> = None;
    reader
        .for_each_entries(|entry, r| {
            if !entry.is_directory()
                && !entry.is_anti_item()
                && normalize_archive_inner(entry.name()) == target
            {
                let (bytes, trunc) =
                    read_bounded(r, max_bytes).map_err(|e| sevenz_rust2::Error::Other(e.into()))?;
                found = Some((bytes, trunc));
                return Ok(false);
            }
            Ok(true)
        })
        .map_err(|e| format_sevenz_error(archive_path, e))?;
    found.ok_or_else(|| format!("Entry \"{target}\" not found in 7z archive."))
}

/// Extracts either all entries (when `inner_paths` is empty) or only matching files/subfolders
/// from `archive_path` into `dest_dir`, Zip-Slip safe. `resolve` decides about each file whose
/// target already exists.
pub fn extract_archive_entries(
    archive_path: &Path,
    inner_paths: &[String],
    dest_dir: &Path,
    resolve: &mut ResolveClash<'_>,
) -> Result<ExtractSummary, String> {
    let format = detect_archive_format(archive_path)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive_path.display()))?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating destination folder: {e}"))?;

    let filters: Vec<String> = inner_paths
        .iter()
        .map(|s| normalize_archive_inner(s))
        .filter(|s| !s.is_empty())
        .collect();
    let mut extraction = Extraction {
        dest_dir,
        filters: &filters,
        resolve,
        summary: ExtractSummary::default(),
        written_here: HashMap::new(),
    };

    // What was written before an error stays: the error says so.
    match extract_entries(format, archive_path, &filters, &mut extraction) {
        Ok(()) => Ok(extraction.summary),
        Err(err) if extraction.summary.written > 0 => Err(format!(
            "{err} ({} item(s) extracted before this were kept in \"{}\".)",
            extraction.summary.written,
            dest_dir.display()
        )),
        Err(err) => Err(err),
    }
}

/// Writes the entries of `archive_path` that `filters` select through `extraction`.
fn extract_entries(
    format: ArchiveFormat,
    archive_path: &Path,
    filters: &[String],
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    match format {
        ArchiveFormat::Zip => extract_zip_entries(archive_path, filters, extraction),
        ArchiveFormat::Tar => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?;
            extract_tar_stream(file, filters, extraction)
        }
        ArchiveFormat::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?;
            extract_tar_stream(MultiGzDecoder::new(file), filters, extraction)
        }
        ArchiveFormat::SevenZ => extract_sevenz_entries(archive_path, filters, extraction),
    }
}

/// [`extract_entries`] for a ZIP archive.
fn extract_zip_entries(
    archive_path: &Path,
    filters: &[String],
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed reading ZIP archive: {e}"))?;
    let pw = cached_archive_password(archive_path);
    for i in 0..zip.len() {
        let raw = zip
            .by_index_raw(i)
            .map_err(|e| format_zip_error(archive_path, e))?;
        let norm = zip_entry_name(&raw, archive_path)?;
        drop(raw);
        let Some(rel_out) = match_extract_relative(&norm, filters) else {
            continue;
        };
        let mut entry = open_zip_entry(&mut zip, i, archive_path, pw.as_deref())?;
        let raw = zip_raw_entry(&entry, archive_path)?;
        extraction.write(&raw, Path::new(&rel_out), &mut entry)?;
    }
    Ok(())
}

/// [`extract_entries`] for a 7z archive.
fn extract_sevenz_entries(
    archive_path: &Path,
    filters: &[String],
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    let mut reader = open_sevenz(archive_path)?;
    reader
        .for_each_entries(|entry, r| {
            // An anti-item marks a deletion in an updated archive; it holds no file.
            if entry.is_anti_item() {
                return Ok(true);
            }
            let raw = sevenz_raw_entry(entry);
            if let Some(rel_out) = match_extract_relative(&raw.inner_path, filters) {
                extraction
                    .write(&raw, Path::new(&rel_out), r)
                    .map_err(|e| sevenz_rust2::Error::Other(e.into()))?;
            }
            Ok(true)
        })
        .map_err(|e| format_sevenz_error(archive_path, e))
}

/// What [`compress_to_zip`] stored and what it could not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ZipSummary {
    /// Files and links stored (folders not counted).
    pub stored: usize,
    /// Sockets, FIFOs and device files left out: zip cannot store them.
    pub special_left_out: usize,
    /// Items left out because their name or link target is not UTF-8, which the zip writer
    /// cannot store unchanged (shown with U+FFFD).
    pub not_utf8: Vec<String>,
}

/// Compresses one or more local files/folders into a Deflate `.zip` archive at `output_zip`.
pub fn compress_to_zip(sources: &[PathBuf], output_zip: &Path) -> Result<ZipSummary, String> {
    if sources.is_empty() {
        return Err("No items selected to compress.".to_string());
    }
    // Each item is stored under its own name, so two with one name (search results from
    // different folders) cannot both go in.
    let mut names = HashMap::new();
    for src in sources {
        let name = src.file_name().unwrap_or(src.as_os_str());
        if let Some(other) = names.insert(name, src) {
            return Err(format!(
                "\"{}\" and \"{}\" have the same name; a ZIP can hold only one of them at its top level.",
                other.display(),
                src.display()
            ));
        }
    }
    // A new file only: something that appeared at this name since it was chosen is kept.
    let out_file = File::create_new(output_zip)
        .map_err(|e| format!("Failed creating ZIP \"{}\": {e}", output_zip.display()))?;
    let written =
        write_zip(zip::ZipWriter::new(out_file), sources).map_err(
            |err| match std::fs::remove_file(output_zip) {
                Ok(()) => err,
                Err(rm) => format!(
                    "{err} The unfinished ZIP \"{}\" could not be removed: {rm}",
                    output_zip.display()
                ),
            },
        );
    invalidate_archive_cache(output_zip);
    written
}

fn write_zip(mut writer: zip::ZipWriter<File>, sources: &[PathBuf]) -> Result<ZipSummary, String> {
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut summary = ZipSummary::default();
    for src in sources {
        let name = src.file_name().unwrap_or(src.as_os_str());
        match name.to_str() {
            Some(name) => add_item_to_zip(&mut writer, src, name, options, &mut summary)?,
            None => summary.not_utf8.push(src.display().to_string()),
        }
    }
    writer
        .finish()
        .map_err(|e| format!("Failed finalizing ZIP archive: {e}"))?;
    Ok(summary)
}

pub fn invalidate_archive_cache(archive_path: &Path) {
    lock(&ARCHIVE_INDEX_CACHE).retain(|(p, _), _| p != archive_path);
}

/// Adds a file, a folder (recursively) or a symlink (stored as a link, not followed); counts
/// any other kind (socket, FIFO, device) as left out.
fn add_item_to_zip<W: Write + io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    path: &Path,
    key: &str,
    options: SimpleFileOptions,
    summary: &mut ZipSummary,
) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Failed reading \"{}\": {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path)
            .map_err(|e| format!("Failed reading link \"{}\": {e}", path.display()))?;
        // As written: `add_symlink_from_path` would normalize away a leading `/` and `..`.
        let Some(target) = target.to_str() else {
            summary.not_utf8.push(path.display().to_string());
            return Ok(());
        };
        writer
            .add_symlink(key, target, entry_options(options, &meta))
            .map_err(|e| format!("Failed adding link \"{key}\" to ZIP: {e}"))?;
        summary.stored += 1;
    } else if meta.is_dir() {
        add_dir_to_zip(writer, path, key, &meta, options, summary)?;
    } else if meta.is_file() {
        add_file_to_zip(writer, path, key, entry_options(options, &meta))?;
        summary.stored += 1;
    } else {
        summary.special_left_out += 1;
    }
    Ok(())
}

fn add_dir_to_zip<W: Write + io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    dir: &Path,
    prefix: &str,
    dir_meta: &std::fs::Metadata,
    options: SimpleFileOptions,
    summary: &mut ZipSummary,
) -> Result<(), String> {
    let dir_key = format!("{}/", prefix.trim_end_matches('/'));
    writer
        .add_directory(dir_key, entry_options(options, dir_meta))
        .map_err(|e| format!("Failed adding directory to ZIP: {e}"))?;

    let unreadable = |e: io::Error| format!("Failed reading folder \"{}\": {e}", dir.display());
    for item in std::fs::read_dir(dir).map_err(unreadable)? {
        let item = item.map_err(unreadable)?;
        let Some(child_name) = item.file_name().to_str().map(str::to_owned) else {
            summary.not_utf8.push(item.path().display().to_string());
            continue;
        };
        add_item_to_zip(
            writer,
            &item.path(),
            &format!("{prefix}/{child_name}"),
            options,
            summary,
        )?;
    }
    Ok(())
}

/// `options` with the item's permission bits and modification time (local time, as zip stores
/// it). A time outside the zip range (1980–2107) keeps the format's default, 1980-01-01.
fn entry_options(options: SimpleFileOptions, meta: &std::fs::Metadata) -> SimpleFileOptions {
    use chrono::{Datelike, Timelike};
    use std::os::unix::fs::PermissionsExt;
    let options = options.unix_permissions(meta.permissions().mode() & 0o777);
    let Ok(modified) = meta.modified() else {
        return options;
    };
    let local = chrono::DateTime::<Local>::from(modified);
    let zip_time = u16::try_from(local.year()).ok().and_then(|year| {
        zip::DateTime::from_date_and_time(
            year,
            local.month() as u8,
            local.day() as u8,
            local.hour() as u8,
            local.minute() as u8,
            local.second() as u8,
        )
        .ok()
    });
    match zip_time {
        Some(time) => options.last_modified_time(time),
        None => options,
    }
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

/// Every entry of the archive, read from the file.
/// Whether an archive path (as normalized, `/`-separated) has a `..` part: extracted, it
/// would land outside the destination, so it is neither listed nor written.
fn escapes_archive_root(inner_path: &str) -> bool {
    inner_path.split('/').any(|part| part == "..")
}

/// The entries of `archive_path`, less those with a `..` part ([`escapes_archive_root`]).
fn index_archive(archive_path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let mut entries = index_archive_format(archive_path)?;
    entries.retain(|entry| !escapes_archive_root(&entry.inner_path));
    Ok(entries)
}

fn index_archive_format(archive_path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let format = detect_archive_format(archive_path)
        .ok_or_else(|| format!("Unsupported archive format: {}", archive_path.display()))?;
    match format {
        ArchiveFormat::Zip => index_zip(archive_path),
        ArchiveFormat::Tar => index_tar_stream(
            File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?,
        ),
        ArchiveFormat::TarGz => index_tar_stream(MultiGzDecoder::new(
            File::open(archive_path).map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?,
        )),
        ArchiveFormat::SevenZ => index_sevenz(archive_path),
    }
}

fn load_or_cache_archive_entries(archive_path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::metadata(archive_path)
        .map_err(|e| format!("Cannot read {}: {e}", archive_path.display()))?;
    let modified = meta
        .modified()
        .map_err(|e| format!("Cannot read {}: {e}", archive_path.display()))?;
    let key = (
        archive_path.to_path_buf(),
        (modified, meta.len(), meta.ino()),
    );

    if let Some(cached) = lock(&ARCHIVE_INDEX_CACHE).get(&key) {
        return Ok(cached.clone());
    }

    let entries = index_archive(archive_path)?;
    let mut guard = lock(&ARCHIVE_INDEX_CACHE);
    if guard.len() >= 16 {
        guard.clear();
    }
    guard.insert(key, entries.clone());
    Ok(entries)
}

fn index_zip(path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let file = File::open(path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed parsing ZIP archive: {e}"))?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| format_zip_error(path, e))?;
        let raw = zip_raw_entry(&entry, path)?;
        if !raw.inner_path.is_empty() {
            out.push(raw);
        }
    }
    Ok(out)
}

/// The entry's archive path, normalized; a name the zip crate cannot decode is an error.
fn zip_entry_name<R: Read>(
    entry: &zip::read::ZipFile<'_, R>,
    archive_path: &Path,
) -> Result<String, String> {
    let name = entry
        .name()
        .map_err(|e| format_zip_error(archive_path, e))?;
    Ok(normalize_archive_inner(&name))
}

fn zip_raw_entry<R: Read>(
    entry: &zip::read::ZipFile<'_, R>,
    archive_path: &Path,
) -> Result<ArchiveRawEntry, String> {
    Ok(ArchiveRawEntry {
        inner_path: zip_entry_name(entry, archive_path)?,
        kind: if entry.is_dir() {
            EntryKind::Dir
        } else if entry.is_symlink() {
            EntryKind::Symlink(None)
        } else {
            EntryKind::File
        },
        size: entry.size(),
        modified_secs: entry
            .last_modified()
            .and_then(zip_datetime_to_unix)
            .unwrap_or(0),
        mode: entry.unix_mode(),
    })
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
    for item in entries {
        let item = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        let raw = tar_raw_entry(&item)?;
        if !raw.inner_path.is_empty() {
            out.push(raw);
        }
    }
    Ok(out)
}

fn tar_raw_entry<R: Read>(entry: &tar::Entry<'_, R>) -> Result<ArchiveRawEntry, String> {
    let raw_path = entry
        .path()
        .map_err(|e| format!("Invalid TAR entry path: {e}"))?;
    let header = entry.header();
    let entry_type = header.entry_type();
    let link_target = || {
        entry
            .link_name()
            .map_err(|e| format!("Invalid TAR link target: {e}"))?
            .map(|name| name.into_owned())
            .ok_or_else(|| format!("TAR link {} has no target", raw_path.display()))
    };
    let kind = if entry_type.is_dir() {
        EntryKind::Dir
    } else if entry_type.is_symlink() {
        EntryKind::Symlink(Some(link_target()?))
    } else if entry_type.is_hard_link() {
        EntryKind::HardLink(link_target()?)
    } else if entry_type.is_file() || entry_type.is_contiguous() || entry_type.is_gnu_sparse() {
        EntryKind::File
    } else {
        EntryKind::Special
    };
    Ok(ArchiveRawEntry {
        inner_path: normalize_archive_inner(&raw_path.to_string_lossy()),
        kind,
        size: header.size().unwrap_or(0),
        modified_secs: header.mtime().unwrap_or(0) as i64,
        mode: header.mode().ok(),
    })
}

fn index_sevenz(path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let reader = open_sevenz(path)?;
    let mut out = Vec::with_capacity(reader.archive().files.len());
    for entry in reader.archive().files.iter().filter(|e| !e.is_anti_item()) {
        let raw = sevenz_raw_entry(entry);
        if !raw.inner_path.is_empty() {
            out.push(raw);
        }
    }
    Ok(out)
}

fn sevenz_raw_entry(entry: &sevenz_rust2::ArchiveEntry) -> ArchiveRawEntry {
    let modified_secs = if entry.has_last_modified_date {
        // Windows FILETIME: 100 ns ticks since 1601-01-01.
        let ticks = u64::from(entry.last_modified_date());
        ((ticks / 10_000_000) as i64).saturating_sub(11_644_473_600)
    } else {
        0
    };
    // With this flag, the high 16 bits of the attributes are the Unix mode (p7zip's
    // FILE_ATTRIBUTE_UNIX_EXTENSION).
    const UNIX_EXTENSION: u32 = 0x8000;
    let unix_mode = (entry.has_windows_attributes
        && entry.windows_attributes & UNIX_EXTENSION != 0)
        .then_some(entry.windows_attributes >> 16);
    let kind = if entry.is_directory() {
        EntryKind::Dir
    } else if unix_mode.is_some_and(|mode| mode & 0o170000 == 0o120000) {
        EntryKind::Symlink(None)
    } else {
        EntryKind::File
    };
    ArchiveRawEntry {
        inner_path: normalize_archive_inner(entry.name()),
        kind,
        size: entry.size(),
        modified_secs,
        mode: unix_mode,
    }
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
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    let mut tar = tar::Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| format!("Failed reading TAR archive: {e}"))?;
    for item in entries {
        let mut entry = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        let raw = tar_raw_entry(&entry)?;
        if let Some(rel_out) = match_extract_relative(&raw.inner_path, filters) {
            // The listing shows names as UTF-8; the file gets the name's real bytes.
            let rel_out = real_name_path(&entry.path_bytes(), &rel_out);
            extraction.write(&raw, &rel_out, &mut entry)?;
        }
    }
    Ok(())
}

/// Writes archive entries below `dest_dir`, counting the files and links written.
struct Extraction<'a, 'r> {
    dest_dir: &'a Path,
    /// The extracted archive paths (empty: everything), to place hard-link targets.
    filters: &'a [String],
    resolve: &'a mut ResolveClash<'r>,
    summary: ExtractSummary,
    /// Where this extraction wrote each file and link, by the path the entry asked for (they
    /// differ after "keep both") and its archive path. A path the archive holds twice (a tar
    /// with an appended newer copy) replaces its own earlier copy without asking, and a hard
    /// link links to it; another entry that asks for the same path (`a/x.txt` and `b/x.txt`
    /// extracted as a selection) is a clash.
    written_here: HashMap<(PathBuf, String), PathBuf>,
}

/// What an extraction wrote and what it left out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ExtractSummary {
    /// Files and links written (folders not counted).
    pub written: usize,
    /// Devices and pipes, which extraction does not create.
    pub special_left_out: usize,
    /// Archive paths whose target is a folder while the entry is not, or the other way round.
    pub type_clashes: Vec<String>,
    /// Archive paths with a `..` part, which would land outside the destination folder.
    pub outside_left_out: Vec<String>,
}

impl Extraction<'_, '_> {
    /// Writes `entry` at `rel_out` (Zip-Slip safe): a folder, a file or a link, with its parent
    /// folders. Nothing is written through a link: a path whose folders include a link is an
    /// error, and an existing file or link at the target is replaced, not written into.
    /// An entry whose target exists goes where `resolve` says, or is skipped. Like `cp`, a
    /// folder never replaces a file nor a file a folder; such entries, and devices and pipes,
    /// are left out and counted. The new item is made beside its target and renamed over it
    /// once complete, so a failed entry leaves an overwritten file as it was.
    fn write(
        &mut self,
        entry: &ArchiveRawEntry,
        rel_out: &Path,
        reader: &mut dyn Read,
    ) -> Result<(), String> {
        if escapes_archive_root(&entry.inner_path) {
            self.summary.outside_left_out.push(entry.inner_path.clone());
            return Ok(());
        }
        let target = safe_join(self.dest_dir, rel_out)?;
        self.refuse_linked_folders(&target, rel_out)?;
        if let Some(file) = self.file_among_folders(&target) {
            self.note_folder_file_clash(&file);
            return Ok(());
        }
        // Whether something is at the target, and if so whether it is a folder (not a link).
        let existing_is_dir = std::fs::symlink_metadata(&target)
            .ok()
            .map(|meta| meta.is_dir());
        let content = match &entry.kind {
            EntryKind::Dir => {
                if existing_is_dir == Some(false) {
                    self.summary.type_clashes.push(rel_text(rel_out));
                    return Ok(());
                }
                return std::fs::create_dir_all(&target)
                    .map_err(|e| format!("Failed creating folder \"{}\": {e}", rel_out.display()));
            }
            EntryKind::Special => {
                self.summary.special_left_out += 1;
                return Ok(());
            }
            EntryKind::File => Content::File { mode: entry.mode },
            EntryKind::Symlink(Some(stored)) => Content::Link(stored.clone()),
            EntryKind::Symlink(None) => Content::Link(read_link_body(reader, rel_out)?),
            EntryKind::HardLink(original) => {
                Content::HardLink(self.hard_link_original(original, rel_out)?)
            }
        };
        if existing_is_dir == Some(true) {
            self.summary.type_clashes.push(rel_text(rel_out));
            return Ok(());
        }
        let Some(chosen) = self.choose_target(&target, entry, existing_is_dir.is_some())? else {
            return Ok(());
        };
        self.place_content(content, reader, &chosen, rel_out)?;
        self.summary.written += 1;
        self.written_here
            .insert((target, entry.inner_path.clone()), chosen);
        Ok(())
    }

    /// The entry belongs in a folder that is a file here (`file`): left out, like that folder,
    /// and the file named once.
    fn note_folder_file_clash(&mut self, file: &Path) {
        let rel = file
            .strip_prefix(self.dest_dir)
            .unwrap_or(file)
            .to_string_lossy()
            .into_owned();
        if !self.summary.type_clashes.contains(&rel) {
            self.summary.type_clashes.push(rel);
        }
    }

    /// Where an entry planned for `planned` goes: where an earlier entry with that path went, or
    /// where `resolve` says when something is already there (`None`: skipped), else `planned`.
    fn choose_target(
        &mut self,
        planned: &Path,
        entry: &ArchiveRawEntry,
        exists: bool,
    ) -> Result<Option<PathBuf>, String> {
        let key = (planned.to_path_buf(), entry.inner_path.clone());
        if let Some(earlier) = self.written_here.get(&key) {
            return Ok(Some(earlier.clone()));
        }
        if !exists {
            return Ok(Some(planned.to_path_buf()));
        }
        let clash = ExtractClash {
            target: planned,
            size: entry.size,
            modified_secs: entry.modified_secs,
        };
        (self.resolve)(&clash)
    }

    /// Writes `content` beside `target` and renames it over `target` once complete; a failed
    /// write leaves `target` as it was and removes the partial file.
    fn place_content(
        &self,
        content: Content,
        reader: &mut dyn Read,
        target: &Path,
        rel_out: &Path,
    ) -> Result<(), String> {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Failed creating parent folder of \"{}\": {e}",
                    rel_out.display()
                )
            })?;
        }
        self.refuse_linked_folders(target, rel_out)?;
        let part = partial_sibling(target);
        let written = content
            .create(&part, reader)
            .and_then(|()| std::fs::rename(&part, target));
        if let Err(err) = written {
            if let Err(cleanup) = std::fs::remove_file(&part)
                && cleanup.kind() != io::ErrorKind::NotFound
            {
                eprintln!(
                    "Cannot remove the partial file {}: {cleanup}",
                    part.display()
                );
            }
            return Err(format!(
                "Failed extracting \"{}\": {err}",
                rel_out.display()
            ));
        }
        Ok(())
    }

    /// Where the earlier entry `original` (a tar hard link's target) was extracted. An original
    /// this extraction did not write (left out of the selection, skipped on a clash, or later
    /// in the archive) is an error: linking to whatever is at its path would be another file.
    fn hard_link_original(&self, original: &Path, rel_out: &Path) -> Result<PathBuf, String> {
        let name = normalize_archive_inner(&original.to_string_lossy());
        let original_rel = match_extract_relative(&name, self.filters).ok_or_else(|| {
            format!(
                "\"{}\" links to \"{name}\", which is not extracted.",
                rel_out.display()
            )
        })?;
        let original_rel = real_name_path(original.as_os_str().as_bytes(), &original_rel);
        let original_path = safe_join(self.dest_dir, &original_rel)?;
        self.written_here
            .get(&(original_path, name.clone()))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "\"{}\" links to \"{name}\", which was not extracted.",
                    rel_out.display()
                )
            })
    }

    /// The first path between `dest_dir` and `target` that should be a folder but is a file.
    fn file_among_folders(&self, target: &Path) -> Option<PathBuf> {
        let folders: Vec<&Path> = target
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != self.dest_dir)
            .collect();
        folders
            .into_iter()
            .rev()
            .find(|folder| std::fs::symlink_metadata(folder).is_ok_and(|m| !m.is_dir()))
            .map(Path::to_path_buf)
    }

    /// Errors when a folder between `dest_dir` and `target` is a link, so an archive cannot
    /// first store `dir -> /elsewhere` and then write `dir/file` outside the destination.
    fn refuse_linked_folders(&self, target: &Path, rel_out: &Path) -> Result<(), String> {
        let linked = target
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != self.dest_dir)
            .find(|folder| {
                std::fs::symlink_metadata(folder).is_ok_and(|m| m.file_type().is_symlink())
            });
        match linked {
            Some(folder) => Err(format!(
                "Refusing to extract \"{}\" through the link \"{}\".",
                rel_out.display(),
                folder.display()
            )),
            None => Ok(()),
        }
    }
}

/// What an extracted file, link or hard link is made from.
enum Content {
    /// The entry's data, with the stored permission bits (else read-write).
    File {
        mode: Option<u32>,
    },
    Link(PathBuf),
    HardLink(PathBuf),
}

impl Content {
    fn create(&self, path: &Path, reader: &mut dyn Read) -> io::Result<()> {
        match self {
            Content::File { mode } => {
                use std::os::unix::fs::OpenOptionsExt as _;
                // Without set-id bits, and narrowed by the umask as `tar` does for a user.
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(mode.map_or(0o666, |mode| mode & 0o777))
                    .open(path)?;
                io::copy(reader, &mut file).map(drop)
            }
            Content::Link(to) => std::os::unix::fs::symlink(to, path),
            Content::HardLink(original) => std::fs::hard_link(original, path),
        }
    }
}

/// A zip or 7z link entry's data: the link target. Bounded, so a crafted entry cannot fill memory.
fn read_link_body(reader: &mut dyn Read, rel_out: &Path) -> Result<PathBuf, String> {
    const PATH_MAX: usize = 4096;
    let rel_out = rel_out.display();
    let (bytes, truncated) = read_bounded(reader, PATH_MAX)
        .map_err(|e| format!("Failed reading link \"{rel_out}\": {e}"))?;
    if truncated {
        return Err(format!(
            "The link \"{rel_out}\" has a target longer than {PATH_MAX} bytes."
        ));
    }
    use std::os::unix::ffi::OsStringExt as _;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// A hidden sibling of `target` that an extracted item is made at before it replaces `target`.
/// It does not repeat the name, so it fits wherever a 255-byte name does.
fn partial_sibling(target: &Path) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    target.with_file_name(format!(
        ".file-manager-{}-{unique}.part",
        std::process::id()
    ))
}

/// Opens a 7z archive with the cached password for it, if any.
fn open_sevenz(path: &Path) -> Result<sevenz_rust2::ArchiveReader<File>, String> {
    let pw = cached_archive_password(path)
        .map(|s| sevenz_rust2::Password::from(s.as_str()))
        .unwrap_or_else(sevenz_rust2::Password::empty);
    sevenz_rust2::ArchiveReader::open(path, pw).map_err(|e| format_sevenz_error(path, e))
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

/// Joins `rel` onto `dest_dir`, rejecting any `..` or root traversal (Zip-Slip guard).
fn safe_join(dest_dir: &Path, rel: &Path) -> Result<PathBuf, String> {
    let mut out = dest_dir.to_path_buf();
    for part in rel.components() {
        match part {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            _ => {
                return Err(format!(
                    "Blocked unsafe archive path component \"{}\".",
                    part.as_os_str().display()
                ));
            }
        }
    }
    Ok(out)
}

/// `rel_out` (an output path made from the UTF-8 form of an archive name) with the real bytes
/// of `raw_name`: its last components, as many as `rel_out` has. The two split alike, as the
/// separators are ASCII and a name's UTF-8 form only replaces bytes that are not.
fn real_name_path(raw_name: &[u8], rel_out: &str) -> PathBuf {
    let parts: Vec<&[u8]> = raw_name
        .split(|&b| b == b'/' || b == b'\\')
        .filter(|part| !part.is_empty() && *part != b".")
        .collect();
    let keep = rel_out.split('/').count().min(parts.len());
    parts[parts.len() - keep..]
        .iter()
        .map(|part| std::ffi::OsStr::from_bytes(part))
        .collect()
}

/// `rel_out` for a message or a summary list.
fn rel_text(rel_out: &Path) -> String {
    rel_out.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_clash(clash: &ExtractClash<'_>) -> Result<Option<PathBuf>, String> {
        Err(format!("unexpected clash at {}", clash.target.display()))
    }

    #[test]
    fn clashing_files_go_where_the_resolver_says() {
        let root = std::env::temp_dir().join(format!("file_manager_clash_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), b"new a").unwrap();
        std::fs::write(src.join("b.txt"), b"new b").unwrap();
        std::fs::write(src.join("c.txt"), b"new c").unwrap();
        let zip_path = root.join("bundle.zip");
        compress_to_zip(
            &[src.join("a.txt"), src.join("b.txt"), src.join("c.txt")],
            &zip_path,
        )
        .unwrap();

        let dest = root.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dest.join(name), b"old").unwrap();
        }
        let mut asked = Vec::new();
        let written = extract_archive_entries(&zip_path, &[], &dest, &mut |clash| {
            let name = clash
                .target
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert_eq!(clash.size, 5, "{name}");
            asked.push(name.clone());
            Ok(match name.as_str() {
                "a.txt" => None,
                "b.txt" => Some(clash.target.to_path_buf()),
                _ => Some(dest.join("c (2).txt")),
            })
        })
        .unwrap();

        assert_eq!(written.written, 2);
        assert_eq!(asked, ["a.txt", "b.txt", "c.txt"]);
        assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"new b");
        assert_eq!(std::fs::read(dest.join("c.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(dest.join("c (2).txt")).unwrap(), b"new c");

        let err = extract_archive_entries(&zip_path, &[], &dest, &mut |_| {
            Err("Extraction cancelled.".to_string())
        })
        .unwrap_err();
        assert_eq!(err, "Extraction cancelled.");

        // Cancelled at the second clash, after a.txt was written: the error says it was kept.
        std::fs::remove_file(dest.join("a.txt")).unwrap();
        let err = extract_archive_entries(&zip_path, &[], &dest, &mut |_| {
            Err("Extraction cancelled.".to_string())
        })
        .unwrap_err();
        assert_eq!(
            err,
            format!(
                "Extraction cancelled. (1 item(s) extracted before this were kept in \"{}\".)",
                dest.display()
            )
        );
        assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"new a");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_damaged_tar_header_is_an_error_not_a_shorter_listing() {
        let root =
            std::env::temp_dir().join(format!("file_manager_bad_tar_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        for name in ["a.txt", "b.txt"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(3);
            header.set_cksum();
            builder.append_data(&mut header, name, &b"abc"[..]).unwrap();
        }
        let mut bytes = builder.into_inner().unwrap();
        // The second header starts after a.txt's header and its padded data block.
        bytes[1024] = b'X';
        let archive = root.join("bad.tar");
        std::fs::write(&archive, &bytes).unwrap();

        let err = list_archive_dir(&archive, "").unwrap_err();
        assert!(err.contains("checksum"), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_tar_gz_written_as_several_gzip_members_is_read_to_the_end() {
        use flate2::{Compression, write::GzEncoder};
        let root =
            std::env::temp_dir().join(format!("file_manager_multigz_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        for name in ["first.txt", "second.txt"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, name, &b"data"[..])
                .unwrap();
        }
        let tar_bytes = builder.into_inner().unwrap();
        // As pigz --independent or bgzip write it: one tar stream in several gzip members.
        let (head, tail) = tar_bytes.split_at(512 * 2);
        let mut gz_bytes = Vec::new();
        for part in [head, tail] {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(part).unwrap();
            gz_bytes.extend(encoder.finish().unwrap());
        }
        let archive = root.join("multi.tar.gz");
        std::fs::write(&archive, gz_bytes).unwrap();

        let names: Vec<String> = list_archive_dir(&archive, "")
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["first.txt", "second.txt"]);
        let summary =
            extract_archive_entries(&archive, &[], &root.join("out"), &mut no_clash).unwrap();
        assert_eq!(summary.written, 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_compression_leaves_no_zip_and_never_replaces_a_file() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_zip_fail_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (readable, locked) = (root.join("ok.txt"), root.join("locked.txt"));
        std::fs::write(&readable, b"ok").unwrap();
        std::fs::write(&locked, b"secret").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let output = root.join("out.zip");

        let result = compress_to_zip(&[readable.clone(), locked.clone()], &output);

        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(result.is_err());
        assert!(!output.exists(), "an unfinished ZIP is removed");
        std::fs::write(&output, b"someone else's").unwrap();
        assert!(compress_to_zip(&[readable], &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"someone else's");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_archive_replaced_with_the_same_time_lists_its_new_contents() {
        let root =
            std::env::temp_dir().join(format!("file_manager_recache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_with = |names: &[&str]| {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for name in names {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
            }
            writer.finish().unwrap().into_inner()
        };
        let zip_path = root.join("a.zip");
        let when = std::fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH);
        let write = |bytes: Vec<u8>| {
            let staged = root.join("staged.zip");
            std::fs::write(&staged, bytes).unwrap();
            File::options()
                .write(true)
                .open(&staged)
                .unwrap()
                .set_times(when)
                .unwrap();
            std::fs::rename(&staged, &zip_path).unwrap();
        };
        let names = || -> Vec<String> {
            list_archive_dir(&zip_path, "")
                .unwrap()
                .into_iter()
                .map(|e| e.name)
                .collect()
        };
        write(zip_with(&["first.txt"]));
        assert_eq!(names(), ["first.txt"]);
        write(zip_with(&["second.txt"]));
        let listed = names();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(listed, ["second.txt"]);
    }

    #[test]
    fn extracted_files_keep_their_stored_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("file_manager_modes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        writer
            .start_file("run.sh", options.unix_permissions(0o755))
            .unwrap();
        writer.write_all(b"#!/bin/sh\n").unwrap();
        writer
            .start_file("id_key", options.unix_permissions(0o600))
            .unwrap();
        writer.write_all(b"secret").unwrap();
        let zip_path = root.join("modes.zip");
        std::fs::write(&zip_path, writer.finish().unwrap().into_inner()).unwrap();

        let out = root.join("out");
        extract_archive_entries(&zip_path, &[], &out, &mut no_clash).unwrap();

        let mode = |name: &str| {
            std::fs::metadata(out.join(name))
                .unwrap()
                .permissions()
                .mode()
        };
        assert_ne!(mode("run.sh") & 0o100, 0, "the script stays executable");
        assert_eq!(mode("id_key") & 0o077, 0, "the key stays private");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn listing_a_folder_the_archive_lacks_is_an_error() {
        let root =
            std::env::temp_dir().join(format!("file_manager_no_folder_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/sub")).unwrap();
        std::fs::write(root.join("src/sub/a.txt"), b"a").unwrap();
        let zip_path = root.join("a.zip");
        compress_to_zip(&[root.join("src")], &zip_path).unwrap();

        assert_eq!(list_archive_dir(&zip_path, "src/sub").unwrap().len(), 1);
        let err = list_archive_dir(&zip_path, "src/gone").unwrap_err();
        assert_eq!(err, "There is no folder \"src/gone\" in this archive.");
        assert!(
            list_archive_dir(&zip_path, "src/su").is_err(),
            "a name prefix is not a folder"
        );
        assert!(
            list_archive_dir(&zip_path, "src/sub/a.txt").is_err(),
            "a file is not a folder"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_with_the_longest_allowed_name_is_extracted() {
        let root = std::env::temp_dir().join(format!("file_manager_long_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let name = "n".repeat(255);
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"long").unwrap();
        let zip_path = root.join("long.zip");
        std::fs::write(&zip_path, writer.finish().unwrap().into_inner()).unwrap();

        let out = root.join("out");
        extract_archive_entries(&zip_path, &[], &out, &mut no_clash).unwrap();

        assert_eq!(std::fs::read(out.join(&name)).unwrap(), b"long");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_overwrite_keeps_the_original_and_leaves_no_partial_file() {
        let root =
            std::env::temp_dir().join(format!("file_manager_bad_crc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("dest")).unwrap();
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer.start_file("a.txt", options).unwrap();
        writer.write_all(b"the new contents").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        let data = bytes.windows(3).position(|w| w == b"new").unwrap();
        bytes[data] ^= 0x01; // The checksum no longer matches.
        let zip_path = root.join("bad.zip");
        std::fs::write(&zip_path, &bytes).unwrap();
        let dest = root.join("dest");
        std::fs::write(dest.join("a.txt"), b"old").unwrap();

        let result = extract_archive_entries(&zip_path, &[], &dest, &mut |clash| {
            Ok(Some(clash.target.to_path_buf()))
        });

        assert!(result.is_err());
        assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old");
        assert_eq!(
            std::fs::read_dir(&dest).unwrap().count(),
            1,
            "no partial file is left"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn folders_and_files_never_replace_each_other_and_devices_are_left_out() {
        let root = std::env::temp_dir().join(format!("file_manager_kinds_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dest = root.join("dest");
        std::fs::create_dir_all(dest.join("y")).unwrap();
        std::fs::write(dest.join("x"), b"a file").unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        let mut add = |kind: tar::EntryType, name: &str, data: &[u8]| {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(kind);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, name, data).unwrap();
        };
        add(tar::EntryType::Directory, "x/", b"");
        add(tar::EntryType::Regular, "x/inner.txt", b"in");
        add(tar::EntryType::Regular, "y", b"a file named y");
        add(tar::EntryType::Fifo, "pipe", b"");
        add(tar::EntryType::Regular, "ok.txt", b"ok");
        let tar_path = root.join("kinds.tar");
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let summary = extract_archive_entries(&tar_path, &[], &dest, &mut no_clash).unwrap();

        assert_eq!(
            summary,
            ExtractSummary {
                written: 1,
                special_left_out: 1,
                type_clashes: vec!["x".to_string(), "y".to_string()],
                outside_left_out: Vec::new(),
            }
        );
        assert_eq!(std::fs::read(dest.join("x")).unwrap(), b"a file");
        assert!(dest.join("y").is_dir());
        assert_eq!(std::fs::read(dest.join("ok.txt")).unwrap(), b"ok");
        assert!(std::fs::symlink_metadata(dest.join("pipe")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn tar_link(builder: &mut tar::Builder<Vec<u8>>, kind: tar::EntryType, name: &str, to: &str) {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(0);
        builder.append_link(&mut header, name, to).unwrap();
    }

    #[test]
    fn tar_names_keep_their_bytes_and_a_repeated_path_takes_the_later_entry() {
        use std::ffi::OsStr;
        let root =
            std::env::temp_dir().join(format!("file_manager_tarnames_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        let mut add = |name: &[u8], data: &[u8]| {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_cksum();
            builder
                .append_data(&mut header, OsStr::from_bytes(name), data)
                .unwrap();
        };
        // Latin-1 names: both read as "caf\u{FFFD}.txt" in UTF-8.
        add(b"dir/caf\xe9.txt", b"e acute");
        add(b"dir/caf\xe8.txt", b"e grave");
        add(b"dup.txt", b"old");
        add(b"dup.txt", b"new");
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Link);
        link.set_size(0);
        link.set_link_name(OsStr::from_bytes(b"dir/caf\xe9.txt"))
            .unwrap();
        link.set_cksum();
        builder
            .append_data(&mut link, "dir/hard.txt", &[][..])
            .unwrap();
        let tar_path = root.join("names.tar");
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let out = root.join("out");
        let summary = extract_archive_entries(&tar_path, &[], &out, &mut no_clash).unwrap();
        assert_eq!(summary.written, 5);
        let dir = out.join("dir");
        let read = |name: &[u8]| std::fs::read(dir.join(OsStr::from_bytes(name))).unwrap();
        assert_eq!(read(b"caf\xe9.txt"), b"e acute");
        assert_eq!(read(b"caf\xe8.txt"), b"e grave");
        assert_eq!(read(b"hard.txt"), b"e acute");
        assert_eq!(std::fs::read(out.join("dup.txt")).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn after_keep_both_a_repeated_entry_and_a_hard_link_use_the_kept_copy() {
        let root =
            std::env::temp_dir().join(format!("file_manager_keepboth_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("dup.txt"), "mine").unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        for data in [&b"old"[..], &b"new"[..]] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_cksum();
            builder.append_data(&mut header, "dup.txt", data).unwrap();
        }
        tar_link(&mut builder, tar::EntryType::Link, "hard.txt", "dup.txt");
        let tar_path = root.join("dup.tar");
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let mut asked = 0;
        let mut keep_both = |clash: &ExtractClash<'_>| {
            asked += 1;
            Ok(Some(clash.target.with_file_name("dup (2).txt")))
        };
        extract_archive_entries(&tar_path, &[], &out, &mut keep_both).unwrap();
        assert_eq!(asked, 1);
        assert_eq!(
            std::fs::read_to_string(out.join("dup.txt")).unwrap(),
            "mine"
        );
        assert_eq!(
            std::fs::read_to_string(out.join("dup (2).txt")).unwrap(),
            "new"
        );
        use std::os::unix::fs::MetadataExt;
        let ino = |name: &str| std::fs::metadata(out.join(name)).unwrap().ino();
        assert_eq!(ino("hard.txt"), ino("dup (2).txt"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `a/x.txt` and `b/x.txt` extracted as a selection both ask for `x.txt`: the second is a
    /// clash to resolve, not a silent replacement of the first.
    #[test]
    fn two_selected_entries_with_one_name_ask_before_the_second_is_written() {
        let root = std::env::temp_dir().join(format!("file_manager_leaf_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("two.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            for (name, text) in [("a/x.txt", "FROM-A"), ("b/x.txt", "FROM-B")] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let out = root.join("out");
        let mut asked = Vec::new();
        let mut keep_both = |clash: &ExtractClash<'_>| {
            asked.push(clash.target.to_path_buf());
            Ok(Some(clash.target.with_file_name("x (2).txt")))
        };
        let selection = ["a/x.txt".to_string(), "b/x.txt".to_string()];
        extract_archive_entries(&zip_path, &selection, &out, &mut keep_both).unwrap();
        let texts = (
            std::fs::read_to_string(out.join("x.txt")).unwrap(),
            std::fs::read_to_string(out.join("x (2).txt")).unwrap(),
        );
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(asked, [out.join("x.txt")]);
        assert_eq!(texts, ("FROM-A".to_string(), "FROM-B".to_string()));
    }

    /// A hard link whose original was skipped on a clash, or comes later in the archive, is not
    /// linked to the file already at that path: the extraction stops and names it.
    #[test]
    fn a_hard_link_to_an_original_not_written_here_is_an_error() {
        let root =
            std::env::temp_dir().join(format!("file_manager_hard_skip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("target.txt"), "PREEXISTING").unwrap();
        let tar_of = |link_first: bool| {
            let mut builder = tar::Builder::new(Vec::new());
            let add_target = |builder: &mut tar::Builder<Vec<u8>>| {
                let mut header = tar::Header::new_gnu();
                header.set_size(4);
                header.set_cksum();
                builder
                    .append_data(&mut header, "target.txt", &b"ARCH"[..])
                    .unwrap();
            };
            if !link_first {
                add_target(&mut builder);
            }
            tar_link(&mut builder, tar::EntryType::Link, "link.txt", "target.txt");
            if link_first {
                add_target(&mut builder);
            }
            builder.into_inner().unwrap()
        };
        let tar_path = root.join("h.tar");
        std::fs::write(&tar_path, tar_of(false)).unwrap();
        let mut skip = |_: &ExtractClash<'_>| Ok(None);
        let skipped = extract_archive_entries(&tar_path, &[], &out, &mut skip).unwrap_err();
        let link_made = out.join("link.txt").exists();

        let fresh = root.join("fresh");
        std::fs::write(&tar_path, tar_of(true)).unwrap();
        let later = extract_archive_entries(&tar_path, &[], &fresh, &mut no_clash).unwrap_err();
        std::fs::remove_dir_all(&root).unwrap();

        assert!(skipped.contains("which was not extracted"), "{skipped}");
        assert!(!link_made);
        assert!(later.contains("which was not extracted"), "{later}");
    }

    /// Archive rows carry the flags a local listing would: a dot name is hidden and has no
    /// extension, a stored link is a link.
    #[test]
    fn archive_rows_are_flagged_like_local_ones() {
        let root =
            std::env::temp_dir().join(format!("file_manager_arch_flags_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("flags.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            for name in [".png", "photo.PNG", ".git/HEAD"] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.add_symlink("latest", "photo.PNG", SimpleFileOptions::default())
                .unwrap();
            zip.finish().unwrap();
        }
        let rows = list_archive_dir(&zip_path, "").unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let row = |name: &str| rows.iter().find(|e| e.name == name).unwrap();

        assert!(row(".git").is_hidden() && row(".git").is_dir());
        assert!(row(".png").is_hidden());
        assert_eq!(row(".png").extension, "");
        assert_eq!(row("photo.PNG").extension, "png");
        assert!(!row("photo.PNG").is_hidden());
        assert!(row("latest").is_symlink());
        assert_eq!(row("latest").kind, file_manager_core::FileKind::Symlink);
    }

    /// Two selected items with one name are named, and no ZIP is left behind.
    #[test]
    fn compressing_two_items_with_one_name_names_both() {
        let root =
            std::env::temp_dir().join(format!("file_manager_zip_dup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["d1", "d2"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("same.txt"), dir).unwrap();
        }
        let out = root.join("out.zip");
        let sources = [root.join("d1/same.txt"), root.join("d2/same.txt")];
        let err = compress_to_zip(&sources, &out).unwrap_err();
        let zip_left = out.exists();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(
            err.contains("d1/same.txt") && err.contains("d2/same.txt"),
            "{err}"
        );
        assert!(!zip_left);
    }

    #[test]
    fn tar_and_zip_links_are_extracted_as_links() {
        let root = std::env::temp_dir().join(format!("file_manager_links_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_cksum();
        builder
            .append_data(&mut header, "pkg/real.txt", &b"real"[..])
            .unwrap();
        tar_link(
            &mut builder,
            tar::EntryType::Symlink,
            "pkg/soft.txt",
            "real.txt",
        );
        tar_link(
            &mut builder,
            tar::EntryType::Link,
            "pkg/hard.txt",
            "pkg/real.txt",
        );
        let tar_path = root.join("links.tar");
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let out = root.join("out");
        assert_eq!(
            extract_archive_entries(&tar_path, &[], &out, &mut no_clash)
                .unwrap()
                .written,
            3
        );
        assert_eq!(
            std::fs::read_link(out.join("pkg/soft.txt")).unwrap(),
            PathBuf::from("real.txt")
        );
        assert_eq!(std::fs::read(out.join("pkg/soft.txt")).unwrap(), b"real");
        use std::os::unix::fs::MetadataExt;
        let ino = |name: &str| std::fs::metadata(out.join(name)).unwrap().ino();
        assert_eq!(ino("pkg/hard.txt"), ino("pkg/real.txt"));

        // Extracting only the pkg folder places the hard link's original below it too.
        let sub = root.join("sub");
        extract_archive_entries(&tar_path, &["pkg".to_string()], &sub, &mut no_clash).unwrap();
        assert_eq!(std::fs::read(sub.join("pkg/hard.txt")).unwrap(), b"real");

        let zip_path = root.join("links.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            zip.add_symlink("latest", "v2/app", SimpleFileOptions::default())
                .unwrap();
            zip.finish().unwrap();
        }
        let zout = root.join("zout");
        extract_archive_entries(&zip_path, &[], &zout, &mut no_clash).unwrap();
        assert_eq!(
            std::fs::read_link(zout.join("latest")).unwrap(),
            PathBuf::from("v2/app")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn entries_that_would_land_outside_are_skipped_named_and_not_listed() {
        let root = std::env::temp_dir().join(format!("file_manager_dotdot_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("evil.zip");
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        for (name, body) in [
            ("a.txt", "a"),
            ("../escape.txt", "x"),
            ("sub/../../deep.txt", "x"),
            ("z.txt", "z"),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        // tar refuses `..` in set_path, so the name goes straight into the header.
        let tar_path = root.join("evil.tar");
        let mut builder = tar::Builder::new(Vec::new());
        for name in ["a.txt", "../escape.txt", "z.txt"] {
            let mut header = tar::Header::new_gnu();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_mode(0o644);
            header.set_size(1);
            header.set_cksum();
            builder.append(&header, &b"x"[..]).unwrap();
        }
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        for (archive, outside) in [
            (&zip_path, vec!["../escape.txt", "sub/../../deep.txt"]),
            (&tar_path, vec!["../escape.txt"]),
        ] {
            let out = root.join("box").join("out");
            let summary = extract_archive_entries(archive, &[], &out, &mut no_clash).unwrap();
            assert_eq!(summary.written, 2, "{}", archive.display());
            assert_eq!(summary.outside_left_out, outside);
            assert!(out.join("a.txt").exists() && out.join("z.txt").exists());
            assert!(!root.join("box").join("escape.txt").exists());
            assert!(!root.join("box").join("deep.txt").exists());
            std::fs::remove_dir_all(root.join("box")).unwrap();

            let mut listed: Vec<String> = list_archive_dir(archive, "")
                .unwrap()
                .into_iter()
                .map(|e| e.name)
                .collect();
            listed.sort();
            assert!(!listed.contains(&"..".to_string()), "{listed:?}");
            assert!(listed.contains(&"a.txt".to_string()) && listed.contains(&"z.txt".to_string()));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_is_written_through_a_link() {
        let root =
            std::env::temp_dir().join(format!("file_manager_link_esc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        tar_link(
            &mut builder,
            tar::EntryType::Symlink,
            "escape",
            outside.to_str().unwrap(),
        );
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_cksum();
        builder
            .append_data(&mut header, "escape/pwn.txt", &b"pwn"[..])
            .unwrap();
        let tar_path = root.join("evil.tar");
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

        let out = root.join("out");
        let err = extract_archive_entries(&tar_path, &[], &out, &mut no_clash).unwrap_err();
        assert!(err.contains("through the link"), "{err}");
        assert!(!outside.join("pwn.txt").exists());

        // A hard link may not reach its original through a linked folder either: it only links
        // to what this extraction wrote.
        std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
        let mut builder = tar::Builder::new(Vec::new());
        tar_link(
            &mut builder,
            tar::EntryType::Symlink,
            "up",
            outside.to_str().unwrap(),
        );
        tar_link(
            &mut builder,
            tar::EntryType::Link,
            "copy.txt",
            "up/secret.txt",
        );
        let tar_path = root.join("hard.tar");
        std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();
        let out = root.join("hard_out");
        let err = extract_archive_entries(&tar_path, &[], &out, &mut no_clash).unwrap_err();
        assert!(err.contains("which was not extracted"), "{err}");
        assert!(!out.join("copy.txt").exists());

        // A file replacing an existing link replaces the link, not the file it points to.
        let victim = outside.join("victim.txt");
        std::fs::write(&victim, b"keep").unwrap();
        let dest = root.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        std::os::unix::fs::symlink(&victim, dest.join("a.txt")).unwrap();
        let src = root.join("a.txt");
        std::fs::write(&src, b"new").unwrap();
        let zip_path = root.join("a.zip");
        compress_to_zip(std::slice::from_ref(&src), &zip_path).unwrap();
        extract_archive_entries(&zip_path, &[], &dest, &mut |c| {
            Ok(Some(c.target.to_path_buf()))
        })
        .unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"new");
        assert!(!dest.join("a.txt").is_symlink());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn compressing_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_zip_meta_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tools")).unwrap();
        let script = root.join("tools/run.sh");
        std::fs::write(&script, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let zip_path = root.join("tools.zip");
        compress_to_zip(&[root.join("tools")], &zip_path).unwrap();

        let mut zip = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        let entry = zip.by_name("tools/run.sh").unwrap();
        assert_eq!(entry.unix_mode().map(|m| m & 0o777), Some(0o755));
        drop(entry);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn compressing_leaves_out_sockets_and_names_that_are_not_utf8() {
        use std::ffi::OsStr;
        let root =
            std::env::temp_dir().join(format!("file_manager_zip_special_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("run");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("kept.txt"), b"kept").unwrap();
        let bind = |name: &str| std::os::unix::net::UnixListener::bind(dir.join(name)).unwrap();
        let _sockets = (bind("agent.sock"), bind("other.sock"));
        let latin1 = dir.join(OsStr::from_bytes(b"caf\xe9.txt"));
        std::fs::write(&latin1, b"e acute").unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(OsStr::from_bytes(b"caf\xe9.txt"), &link).unwrap();

        let zip = root.join("run.zip");
        let mut summary = compress_to_zip(std::slice::from_ref(&dir), &zip).unwrap();
        summary.not_utf8.sort();
        assert_eq!(
            summary,
            ZipSummary {
                stored: 1,
                special_left_out: 2,
                not_utf8: vec![latin1.display().to_string(), link.display().to_string()],
            }
        );
        let names: Vec<String> = list_archive_dir(&zip, "run")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["kept.txt"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn compressing_stores_symlinks_as_links_inside_folders_and_at_the_top() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("file_manager_zip_links_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let docs = root.join("src/docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("notes.txt"), b"notes").unwrap();
        symlink("notes.txt", docs.join("latest.txt")).unwrap();
        symlink("/nowhere/at/all", docs.join("dangling")).unwrap();
        symlink("docs", root.join("src/docs-link")).unwrap();
        symlink("../docs/notes.txt", docs.join("up")).unwrap();

        let zip = root.join("out.zip");
        let sources = [docs.clone(), root.join("src/docs-link")];
        assert_eq!(compress_to_zip(&sources, &zip).unwrap().stored, 5);

        let out = root.join("out");
        extract_archive_entries(&zip, &[], &out, &mut no_clash).unwrap();
        let link = |rel: &str| std::fs::read_link(out.join(rel)).unwrap();
        assert_eq!(link("docs/latest.txt"), PathBuf::from("notes.txt"));
        assert_eq!(link("docs/dangling"), PathBuf::from("/nowhere/at/all"));
        assert_eq!(link("docs-link"), PathBuf::from("docs"));
        assert_eq!(link("docs/up"), PathBuf::from("../docs/notes.txt"));
        assert_eq!(
            std::fs::read(out.join("docs/latest.txt")).unwrap(),
            b"notes"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sevenz_archives_packed_with_ppmd_bzip2_or_deflate_can_be_read() {
        use sevenz_rust2::encoder_options::{Bzip2Options, DeflateOptions, PpmdOptions};
        use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration};
        let root =
            std::env::temp_dir().join(format!("file_manager_7z_methods_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let text = b"seven zip text, seven zip text, seven zip text".repeat(20);
        let methods: [(&str, EncoderConfiguration); 3] = [
            ("ppmd", PpmdOptions::default().into()),
            ("bzip2", Bzip2Options::default().into()),
            ("deflate", DeflateOptions::default().into()),
        ];
        for (name, method) in methods {
            let path = root.join(format!("{name}.7z"));
            let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
            writer.set_content_methods(vec![method]);
            writer
                .push_archive_entry(ArchiveEntry::new_file("notes.txt"), Some(&text[..]))
                .unwrap();
            writer.finish().unwrap();

            let (bytes, _) = read_archive_entry_bytes(&path, "notes.txt", 4096)
                .unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(bytes, text, "{name}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sevenz_archives_list_read_and_extract_files_folders_and_links() {
        use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
        let root = std::env::temp_dir().join(format!("file_manager_7z_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("bundle.7z");
        let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
        writer
            .push_archive_entry::<&[u8]>(ArchiveEntry::new_directory("docs"), None)
            .unwrap();
        writer
            .push_archive_entry(
                ArchiveEntry::new_file("docs/notes.txt"),
                Some(&b"seven zip"[..]),
            )
            .unwrap();
        // p7zip stores a link as its target text with the Unix mode in the high 16 bits.
        let mut link = ArchiveEntry::new_file("docs/latest.txt");
        link.has_windows_attributes = true;
        link.windows_attributes = (0o120_777 << 16) | 0x8000;
        writer
            .push_archive_entry(link, Some(&b"notes.txt"[..]))
            .unwrap();
        writer.finish().unwrap();

        let top = list_archive_dir(&path, "").unwrap();
        assert_eq!(
            (top.len(), top[0].name.as_str(), top[0].is_dir()),
            (1, "docs", true)
        );
        let (bytes, _) = read_archive_entry_bytes(&path, "docs/notes.txt", 1024).unwrap();
        assert_eq!(bytes, b"seven zip");

        let out = root.join("out");
        assert_eq!(
            extract_archive_entries(&path, &[], &out, &mut no_clash)
                .unwrap()
                .written,
            2
        );
        assert_eq!(
            std::fs::read_link(out.join("docs/latest.txt")).unwrap(),
            PathBuf::from("notes.txt")
        );
        assert_eq!(
            std::fs::read(out.join("docs/latest.txt")).unwrap(),
            b"seven zip"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_encrypted_sevenz_asks_for_the_password_and_opens_with_it() {
        use sevenz_rust2::encoder_options::AesEncoderOptions;
        use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod, Password};
        let root = std::env::temp_dir().join(format!("file_manager_7z_aes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("secret.7z");
        let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
        writer.set_content_methods(vec![
            AesEncoderOptions::new(Password::from("hunter2")).into(),
            EncoderMethod::LZMA2.into(),
        ]);
        writer
            .push_archive_entry(
                ArchiveEntry::new_file("secret.txt"),
                Some(&b"top secret"[..]),
            )
            .unwrap();
        writer.finish().unwrap();

        let missing = read_archive_entry_bytes(&path, "secret.txt", 1024).unwrap_err();
        assert!(is_archive_password_error(&missing), "{missing}");
        set_archive_password(&path, "wrong".to_string());
        let wrong = read_archive_entry_bytes(&path, "secret.txt", 1024).unwrap_err();
        assert!(is_archive_password_error(&wrong), "{wrong}");
        set_archive_password(&path, "hunter2".to_string());
        let (bytes, _) = read_archive_entry_bytes(&path, "secret.txt", 1024).unwrap();
        assert_eq!(bytes, b"top secret");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn zip_times_are_local_time_when_compressing_and_reading() {
        // SAFETY: the only test in this crate that writes TZ or asserts a local time.
        unsafe { std::env::set_var("TZ", "America/Chicago") };
        let dt = zip::DateTime::from_date_and_time(2026, 12, 9, 14, 0, 0).unwrap();
        // 2026-12-09 14:00 CST.
        assert_eq!(zip_datetime_to_unix(dt), Some(1_796_846_400));

        let root =
            std::env::temp_dir().join(format!("file_manager_zip_time_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("old.txt");
        std::fs::write(&file, b"x").unwrap();
        // An even second: zip times have a two-second resolution.
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_765_000_000);
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(when)
            .unwrap();
        let zip_path = root.join("old.zip");
        compress_to_zip(std::slice::from_ref(&file), &zip_path).unwrap();
        let entries = list_archive_dir(&zip_path, "").unwrap();
        assert_eq!(entries[0].modified_secs, 1_765_000_000);
        std::fs::remove_dir_all(&root).unwrap();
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
        let summary = compress_to_zip(std::slice::from_ref(&src_dir), &zip_path).unwrap();
        assert_eq!(summary.stored, 2);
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
        let extracted = extract_archive_entries(
            &zip_path,
            &["src_data/nested".to_string()],
            &extract_dir,
            &mut no_clash,
        )
        .unwrap();
        assert_eq!(extracted.written, 1);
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
        assert_eq!(
            extract_archive_entries(&archive, &[], &all, &mut no_clash)
                .unwrap()
                .written,
            2
        );
        assert_eq!(
            std::fs::read(all.join("docs/readme.txt")).unwrap(),
            b"read me"
        );
        assert_eq!(std::fs::read(all.join("top.txt")).unwrap(), b"top");

        let some = root.join("some");
        let extracted =
            extract_archive_entries(&archive, &["docs".to_string()], &some, &mut no_clash).unwrap();
        assert_eq!(extracted.written, 1);
        assert_eq!(
            std::fs::read(some.join("docs/readme.txt")).unwrap(),
            b"read me"
        );
        assert!(!some.join("top.txt").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    /// RUSTSEC-2026-0545: zip before 9.0 returned AES entries without checking their
    /// authentication code, so changed encrypted data was shown as the file's contents.
    #[test]
    fn a_changed_aes_entry_is_an_error_not_wrong_contents() {
        let root =
            std::env::temp_dir().join(format!("file_manager_aes_mac_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("signed.zip");
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .with_aes_encryption(zip::AesMode::Aes256, "hunter2");
        writer.start_file("t.txt", options).unwrap();
        writer.write_all(b"pay 100 to alice").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        // The entry ends with its 10-byte authentication code, just before the central directory.
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[central - 10 - 5] ^= 0x01;
        std::fs::write(&zip_path, &bytes).unwrap();

        set_archive_password(&zip_path, "hunter2".to_string());
        let result = read_archive_entry_bytes(&zip_path, "t.txt", 1024);
        let err = result.unwrap_err();
        assert!(err.contains("authentication code"), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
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
        let extracted =
            extract_archive_entries(&zip_path, &[], &extract_dir, &mut no_clash).unwrap();
        assert_eq!(extracted.written, 1);
        assert_eq!(
            std::fs::read_to_string(extract_dir.join("notes").join("secret.txt")).unwrap(),
            "top secret payload"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
