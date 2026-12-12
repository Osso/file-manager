//! Transparent virtual archive provider supporting `.zip`, `.7z`, `.tar`, and `.tar.gz`/`.tgz`:
//! - Cached directory listing (`Location::Archive`) with virtual intermediate folder synthesis
//! - In-memory single-entry reading for Columns and Spacebar QuickLook previews
//! - Safe Zip-Slip-protected extraction (full archive or selective entries/subfolders)
//! - Deflate `.zip` compression from selected files and folders

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use file_manager_core::{
    ArchivePath, EntryFlags, FileEntry, Location, PreviewStamp, classify_extension,
    location::normalize_archive_inner,
};
use flate2::read::MultiGzDecoder;
use zip::write::SimpleFileOptions;

mod extract;
mod sevenz;
mod zip_write;

pub use extract::{
    EXTRACT_CANCELLED, ExtractClash, ExtractSummary, ResolveClash, extract_archive_entries,
};
pub use zip_write::{COMPRESS_CANCELLED, ZipSummary, compress_to_zip, compress_to_zip_cancellable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Tar,
    TarGz,
}

#[derive(Debug, Clone)]
struct ArchiveRawEntry {
    inner_path: PathBuf,
    stored_name: Vec<u8>,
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

/// Use the same file version for the listing and every preview inside it.
type ArchiveCacheMap = HashMap<(PathBuf, PreviewStamp), Arc<Vec<ArchiveRawEntry>>>;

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
    err.starts_with(ARCHIVE_PASSWORD_REQUIRED_PREFIX)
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
    match err {
        sevenz_rust2::Error::PasswordRequired => format!(
            "{ARCHIVE_PASSWORD_REQUIRED_PREFIX}Password required or incorrect for \"{}\".",
            archive_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        ),
        sevenz_rust2::Error::MaybeBadPassword(reason) => {
            sevenz::retry_message(archive_path, &reason.to_string())
        }
        _ => format!("Failed reading 7z archive: {err}"),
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
    let name = path.file_name()?.as_bytes();
    let ends_with = |suffix: &[u8]| {
        name[name.len().saturating_sub(suffix.len())..].eq_ignore_ascii_case(suffix)
    };
    if ends_with(b".tar.gz") || ends_with(b".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if ends_with(b".zip") {
        Some(ArchiveFormat::Zip)
    } else if ends_with(b".7z") {
        Some(ArchiveFormat::SevenZ)
    } else if ends_with(b".tar") {
        Some(ArchiveFormat::Tar)
    } else {
        None
    }
}

#[test]
fn archive_detection_checks_only_the_ascii_suffix() {
    use ArchiveFormat::*;
    for (name, expected) in [
        (b"bad\xff.ZiP".as_slice(), Some(Zip)),
        (b"bad\xfe.7Z", Some(SevenZ)),
        (b"bad\xff.Tar", Some(Tar)),
        (b"bad\xff.TAR.gz", Some(TarGz)),
        (b"bad\xfe.TgZ", Some(TarGz)),
        (b"bad.zip\xff", None),
        (b"zip", None),
        (b".zip", Some(Zip)),
    ] {
        let path = Path::new(OsStr::from_bytes(name));
        assert_eq!(detect_archive_format(path), expected, "{path:?}");
    }
}

/// The format of the archive file at `path`, to read it. Only a regular file (a link to
/// one too) is read: opening a FIFO named `x.zip` would wait for a writer forever.
pub(crate) fn archive_file_format(path: &Path) -> Result<ArchiveFormat, String> {
    let format = detect_archive_format(path)
        .ok_or_else(|| format!("Unsupported archive format: {}", path.display()))?;
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file.", path.display()));
    }
    Ok(format)
}

/// Returns `true` when `path` is a browsable archive (`.zip`, `.7z`, `.tar`, `.tar.gz`, `.tgz`).
pub fn is_supported_archive(path: &Path) -> bool {
    detect_archive_format(path).is_some()
}

/// Lists immediate virtual children of `inner_path` inside `archive_path`.
pub fn list_archive_dir(
    archive_path: &Path,
    inner_path: impl AsRef<Path>,
) -> Result<Vec<FileEntry>, String> {
    let (stamp, all) = load_or_cache_archive_entries(archive_path)?;
    let prefix = normalize_archive_inner(inner_path);
    if !has_folder(&all, &prefix) {
        // Not an empty listing: a restored tab or typed path names a folder the archive lacks.
        return Err(format!(
            "There is no folder \"{}\" in this archive.",
            prefix.display()
        ));
    }

    let mut folders: BTreeMap<&OsStr, Option<i64>> = BTreeMap::new();
    let mut files = Vec::new();
    for entry in all.iter() {
        let Ok(relative) = entry.inner_path.strip_prefix(&prefix) else {
            continue;
        };
        let mut parts = relative.iter();
        let Some(name) = parts.next() else { continue };
        // Entries below a folder contribute only to the folder's newest modification time.
        if parts.next().is_some() || entry.kind == EntryKind::Dir {
            let slot = folders.entry(name).or_default();
            *slot = (*slot).max(known_date(entry.modified_secs));
        } else {
            files.push(archive_file_entry(archive_path, name, entry, stamp));
        }
    }
    let folder_rows = folders.into_iter().map(|(name, mtime)| {
        archive_folder_entry(archive_path, &prefix, name, mtime.unwrap_or(0), stamp)
    });
    Ok(folder_rows.chain(files).collect())
}

/// Zero means no date, not a time later than all pre-1970 entries.
fn known_date(seconds: i64) -> Option<i64> {
    (seconds != 0 && jiff::Timestamp::from_second(seconds).is_ok()).then_some(seconds)
}

/// Whether `prefix` names a folder of the archive: the root, a folder entry, or the parent of
/// any entry.
fn has_folder(all: &[ArchiveRawEntry], prefix: &Path) -> bool {
    prefix.as_os_str().is_empty()
        || all.iter().any(|entry| {
            entry.inner_path.starts_with(prefix)
                && (entry.inner_path != prefix || entry.kind == EntryKind::Dir)
        })
}

fn archive_folder_entry(
    archive_path: &Path,
    prefix: &Path,
    name: &OsStr,
    mtime: i64,
    preview_stamp: PreviewStamp,
) -> FileEntry {
    let child_inner = prefix.join(name);
    let name = name.to_string_lossy().into_owned();
    let (kind, type_label) = classify_extension("", true, false);
    let flags = EntryFlags::IS_DIR | crate::local::hidden_flag(&name);
    FileEntry {
        name,
        extension: String::new(),
        location: Location::archive(archive_path, child_inner),
        size: None,
        modified_secs: mtime,
        created_secs: mtime,
        preview_stamp,
        flags,
        kind,
        type_label,
    }
}

/// A file row, flagged and classified as a local listing does it.
fn archive_file_entry(
    archive_path: &Path,
    name: &OsStr,
    raw: &ArchiveRawEntry,
    preview_stamp: PreviewStamp,
) -> FileEntry {
    let name = name.to_string_lossy().into_owned();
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
        location: Location::Archive {
            archive_path: archive_path.to_owned(),
            inner_path: ArchivePath::file(&raw.inner_path, &raw.stored_name),
        },
        size: Some(raw.size),
        modified_secs: raw.modified_secs,
        created_secs: raw.modified_secs,
        preview_stamp,
        flags,
        kind,
        type_label,
    }
}

/// Reads up to `max_bytes` from a single file inside an archive for instant Columns/QuickLook previews.
pub fn read_archive_entry_bytes(
    archive_path: &Path,
    target: &ArchivePath,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let format = archive_file_format(archive_path)?;
    if target.file_key().is_none() {
        return Err("Archive path refers to a directory.".to_string());
    }

    match format {
        ArchiveFormat::Zip => read_zip_entry_bytes(archive_path, target, max_bytes),
        ArchiveFormat::Tar => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?;
            read_tar_entry_bytes(file, target, max_bytes)
        }
        ArchiveFormat::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?;
            let gz = MultiGzDecoder::new(file);
            read_tar_entry_bytes(gz, target, max_bytes)
        }
        ArchiveFormat::SevenZ => read_sevenz_entry_bytes(archive_path, target, max_bytes),
    }
}

/// Reads up to `max_bytes` of the ZIP file entry named `target`.
fn read_zip_entry_bytes(
    archive_path: &Path,
    target: &ArchivePath,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let file = File::open(archive_path).map_err(|e| format!("Failed opening archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed reading ZIP archive: {e}"))?;
    let index = target
        .file_key()
        .and_then(|name| zip.index_for_name_raw(name))
        .ok_or_else(|| {
            format!(
                "Entry \"{}\" not found in ZIP archive.",
                target.as_path().display()
            )
        })?;
    let is_dir = zip
        .by_index_raw(index)
        .map_err(|e| format_zip_error(archive_path, e))?
        .is_dir();
    if is_dir {
        return Err("Selected archive entry is a directory.".to_string());
    }
    let pw = cached_archive_password(archive_path);
    let mut entry = open_zip_entry(&mut zip, index, archive_path, pw.as_deref())?;
    read_bounded(&mut entry, max_bytes)
}

/// Reads up to `max_bytes` of the 7z file entry named `target`.
fn read_sevenz_entry_bytes(
    archive_path: &Path,
    target: &ArchivePath,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    use sevenz_rust2::EntryDecision::{Continue, SkipBlock};
    let mut found = None;
    sevenz::visit_entries(archive_path, |entry, r| {
        if !entry.is_directory()
            && !entry.is_anti_item()
            && Some(entry.name().as_bytes()) == target.file_key()
        {
            found = Some(read_bounded(r, max_bytes)?);
            return Ok(SkipBlock);
        }
        Ok(Continue)
    })?;
    found.ok_or_else(|| {
        format!(
            "Entry \"{}\" not found in 7z archive.",
            target.as_path().display()
        )
    })
}

/// Stage archive writes beside the destination without lengthening its file name.
fn partial_sibling(target: &Path) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    target.with_file_name(format!(
        ".file-manager-{}-{unique}.part",
        std::process::id()
    ))
}

pub fn invalidate_archive_cache(archive_path: &Path) {
    lock(&ARCHIVE_INDEX_CACHE).retain(|(p, _), _| p != archive_path);
}

/// Whether an archive path (as normalized, `/`-separated) has a `..` part: extracted, it
/// would land outside the destination, so it is neither listed nor written.
fn escapes_archive_root(inner_path: &Path) -> bool {
    inner_path
        .components()
        .any(|part| part == Component::ParentDir)
}

/// The entries of `archive_path`, less those with a `..` part ([`escapes_archive_root`]).
fn index_archive(archive_path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let mut entries = index_archive_format(archive_path)?;
    entries.retain(|entry| !escapes_archive_root(&entry.inner_path));
    Ok(entries)
}

/// Every entry of the archive, read from the file.
fn index_archive_format(archive_path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let format = archive_file_format(archive_path)?;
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

fn load_or_cache_archive_entries(
    archive_path: &Path,
) -> Result<(PreviewStamp, Arc<Vec<ArchiveRawEntry>>), String> {
    let meta = std::fs::metadata(archive_path)
        .map_err(|e| format!("Cannot read {}: {e}", archive_path.display()))?;
    let stamp = crate::local::content_stamp(&meta);
    let key = (archive_path.to_path_buf(), stamp);

    if let Some(cached) = lock(&ARCHIVE_INDEX_CACHE).get(&key) {
        return Ok((stamp, Arc::clone(cached)));
    }

    let entries = Arc::new(index_archive(archive_path)?);
    let mut guard = lock(&ARCHIVE_INDEX_CACHE);
    if guard.len() >= 16 {
        guard.clear();
    }
    guard.insert(key, Arc::clone(&entries));
    Ok((stamp, entries))
}

fn index_zip(path: &Path) -> Result<Vec<ArchiveRawEntry>, String> {
    let file = File::open(path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed parsing ZIP archive: {e}"))?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| format_zip_error(path, e))?;
        let raw = zip_raw_entry(&entry.entry(), path)?;
        if !raw.inner_path.as_os_str().is_empty() {
            out.push(raw);
        }
    }
    Ok(out)
}

/// The entry's archive path, normalized; a name the zip crate cannot decode is an error.
fn zip_entry_name(
    entry: &zip::read::ZipFileEntry<'_>,
    archive_path: &Path,
) -> Result<PathBuf, String> {
    let name = entry
        .name()
        .map_err(|e| format_zip_error(archive_path, e))?;
    Ok(normalize_archive_inner(&*name))
}

/// Whether a stored Unix `mode` is a FIFO, a device or a socket: an entry that is left out, as
/// TAR's are. A mode with no type bits (permissions only) is a file.
fn is_special_mode(mode: Option<u32>) -> bool {
    matches!(
        mode.map(|mode| mode & 0o170000),
        Some(0o010000 | 0o020000 | 0o060000 | 0o140000)
    )
}

fn zip_raw_entry(
    entry: &zip::read::ZipFileEntry<'_>,
    archive_path: &Path,
) -> Result<ArchiveRawEntry, String> {
    Ok(ArchiveRawEntry {
        inner_path: zip_entry_name(entry, archive_path)?,
        stored_name: entry.name_raw().to_vec(),
        kind: if entry.is_dir() {
            EntryKind::Dir
        } else if entry.is_symlink() {
            EntryKind::Symlink(None)
        } else if is_special_mode(entry.unix_mode()) {
            EntryKind::Special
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
    zip_datetime_to_unix_in(dt, &jiff::tz::TimeZone::system())
}

/// `dt` read as wall-clock time in `tz`: a time repeated by a clock change is the earlier one,
/// a time the change skipped has none.
fn zip_datetime_to_unix_in(dt: zip::DateTime, tz: &jiff::tz::TimeZone) -> Option<i64> {
    use jiff::tz::AmbiguousOffset;
    let civil = jiff::civil::DateTime::new(
        i16::try_from(dt.year()).ok()?,
        i8::try_from(dt.month()).ok()?,
        i8::try_from(dt.day()).ok()?,
        i8::try_from(dt.hour()).ok()?,
        i8::try_from(dt.minute()).ok()?,
        i8::try_from(dt.second()).ok()?,
        0,
    )
    .ok()?;
    let offset = match tz.to_ambiguous_timestamp(civil).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Fold { before, .. } => before,
        AmbiguousOffset::Gap { .. } => return None,
    };
    Some(offset.to_timestamp(civil).ok()?.as_second())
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
        if !raw.inner_path.as_os_str().is_empty() {
            out.push(raw);
        }
    }
    Ok(out)
}

/// TAR hard links can spell `docs/a` as `./docs/a`. Only `/` separates TAR path
/// components for identity, even though both slash styles map to output folders.
fn tar_member_key(path: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(path.len());
    write_tar_member_key(path, &mut key);
    key
}

fn write_tar_member_key(path: &[u8], key: &mut Vec<u8>) {
    key.clear();
    for part in path.split(|&b| b == b'/') {
        if part.is_empty() || part == b"." {
            continue;
        }
        if !key.is_empty() {
            key.push(b'/');
        }
        key.extend_from_slice(part);
    }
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
        inner_path: normalize_archive_inner(raw_path),
        stored_name: tar_member_key(&entry.path_bytes()),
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
        if !raw.inner_path.as_os_str().is_empty() {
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
    } else if is_special_mode(unix_mode) {
        EntryKind::Special
    } else {
        EntryKind::File
    };
    ArchiveRawEntry {
        inner_path: normalize_archive_inner(entry.name()),
        stored_name: entry.name().as_bytes().to_vec(),
        kind,
        size: entry.size(),
        modified_secs,
        mode: unix_mode,
    }
}

fn read_tar_entry_bytes<R: Read>(
    reader: R,
    target: &ArchivePath,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let mut tar = tar::Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| format!("Failed reading TAR archive: {e}"))?;
    let mut key = Vec::new();
    for item in entries {
        let mut entry = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        write_tar_member_key(&entry.path_bytes(), &mut key);
        if Some(key.as_slice()) == target.file_key() {
            if entry.header().entry_type().is_dir() {
                return Err("Selected archive entry is a directory.".to_string());
            }
            return read_bounded(&mut entry, max_bytes);
        }
    }
    Err(format!(
        "Entry \"{}\" not found in TAR archive.",
        target.as_path().display()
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
    let mut limited = reader.take((max_bytes as u64).saturating_add(1));
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading archive entry bytes: {e}"))?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    Ok((buf, truncated))
}

#[cfg(test)]
fn no_clash(clash: &ExtractClash<'_>) -> Result<Option<PathBuf>, String> {
    Err(format!("unexpected clash at {}", clash.target.display()))
}

#[cfg(test)]
fn no_cancel() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[cfg(test)]
mod extract_cancel_tests;
#[cfg(test)]
mod extract_tests;
#[cfg(test)]
mod listing_tests;
#[cfg(test)]
mod member_clash_tests;
#[cfg(test)]
mod zip_tests;
