//! Deflate `.zip` compression of selected files and folders.

use std::os::unix::fs::MetadataExt as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// The compression stopped because its cancel flag was set: the unfinished ZIP is
/// removed, as for any other failed compression.
pub const COMPRESS_CANCELLED: &str = "Compression cancelled.";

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
    compress_to_zip_inner(sources, output_zip, None)
}

/// [`compress_to_zip`] with a cancel flag: when `cancel` is set, the compression stops
/// between items and inside a file's copy, the unfinished ZIP is removed, and the error
/// is [`COMPRESS_CANCELLED`].
pub fn compress_to_zip_cancellable(
    sources: &[PathBuf],
    output_zip: &Path,
    cancel: &Arc<AtomicBool>,
) -> Result<ZipSummary, String> {
    compress_to_zip_inner(sources, output_zip, Some(cancel))
}

fn compress_to_zip_inner(
    sources: &[PathBuf],
    output_zip: &Path,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<ZipSummary, String> {
    validate_sources(sources)?;
    let part = partial_sibling(output_zip);
    let out_file = File::create_new(&part)
        .map_err(|e| format!("Failed creating ZIP \"{}\": {e}", output_zip.display()))?;
    let result = write_zip(out_file, sources, cancel).and_then(|summary| {
        check_cancelled(cancel)?;
        // Another process may have claimed the announced name while we compressed.
        file_manager_core::rename_no_replace(&part, output_zip)
            .map_err(|e| format!("Failed creating ZIP \"{}\": {e}", output_zip.display()))?;
        invalidate_archive_cache(output_zip);
        Ok(summary)
    });
    result.map_err(|err| match std::fs::remove_file(&part) {
        Ok(()) => err,
        Err(rm) if rm.kind() == io::ErrorKind::NotFound => err,
        Err(rm) => format!(
            "{err} The unfinished ZIP \"{}\" could not be removed: {rm}",
            part.display()
        ),
    })
}

fn validate_sources(sources: &[PathBuf]) -> Result<(), String> {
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
    Ok(())
}

/// What each item of one compression needs.
struct ZipJob<'a> {
    options: SimpleFileOptions,
    cancel: Option<&'a Arc<AtomicBool>>,
    /// `(device, inode)` of the unfinished ZIP: it can lie inside a compressed folder.
    output: (u64, u64),
}

fn write_zip(
    out_file: File,
    sources: &[PathBuf],
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<ZipSummary, String> {
    let meta = out_file
        .metadata()
        .map_err(|e| format!("Failed reading the new ZIP: {e}"))?;
    let job = ZipJob {
        options: SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        cancel,
        output: (meta.dev(), meta.ino()),
    };
    let mut writer = zip::ZipWriter::new(out_file);
    let mut summary = ZipSummary::default();
    for src in sources {
        check_cancelled(cancel)?;
        let name = src.file_name().unwrap_or(src.as_os_str());
        match name.to_str() {
            Some(name) => add_item_to_zip(&mut writer, src, name, &job, &mut summary)?,
            None => summary.not_utf8.push(src.display().to_string()),
        }
    }
    check_cancelled(cancel)?;
    writer
        .finish()
        .map_err(|e| format!("Failed finalizing ZIP archive: {e}"))?;
    Ok(summary)
}

fn check_cancelled(cancel: Option<&Arc<AtomicBool>>) -> Result<(), String> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        Err(COMPRESS_CANCELLED.to_string())
    } else {
        Ok(())
    }
}

/// Adds a file, a folder (recursively) or a symlink (stored as a link, not followed); counts
/// any other kind (socket, FIFO, device) as left out.
fn add_item_to_zip<W: Write + io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    path: &Path,
    key: &str,
    job: &ZipJob<'_>,
    summary: &mut ZipSummary,
) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Failed reading \"{}\": {e}", path.display()))?;
    if (meta.dev(), meta.ino()) == job.output {
        return Ok(());
    }
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path)
            .map_err(|e| format!("Failed reading link \"{}\": {e}", path.display()))?;
        // As written: `add_symlink_from_path` would normalize away a leading `/` and `..`.
        let Some(target) = target.to_str() else {
            summary.not_utf8.push(path.display().to_string());
            return Ok(());
        };
        writer
            .add_symlink(key, target, entry_options(job.options, &meta))
            .map_err(|e| format!("Failed adding link \"{key}\" to ZIP: {e}"))?;
        summary.stored += 1;
    } else if meta.is_dir() {
        add_dir_to_zip(writer, path, key, &meta, job, summary)?;
    } else if meta.is_file() {
        add_file_to_zip(
            writer,
            path,
            key,
            entry_options(job.options, &meta),
            job.cancel,
        )?;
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
    job: &ZipJob<'_>,
    summary: &mut ZipSummary,
) -> Result<(), String> {
    let dir_key = format!("{}/", prefix.trim_end_matches('/'));
    writer
        .add_directory(dir_key, entry_options(job.options, dir_meta))
        .map_err(|e| format!("Failed adding directory to ZIP: {e}"))?;

    let unreadable = |e: io::Error| format!("Failed reading folder \"{}\": {e}", dir.display());
    for item in std::fs::read_dir(dir).map_err(unreadable)? {
        check_cancelled(job.cancel)?;
        let item = item.map_err(unreadable)?;
        let Some(child_name) = item.file_name().to_str().map(str::to_owned) else {
            summary.not_utf8.push(item.path().display().to_string());
            continue;
        };
        add_item_to_zip(
            writer,
            &item.path(),
            &format!("{prefix}/{child_name}"),
            job,
            summary,
        )?;
    }
    Ok(())
}

/// `options` with the item's permission bits and modification time (local time, as zip stores
/// it). A time outside the zip range (1980–2107) keeps the format's default, 1980-01-01.
fn entry_options(options: SimpleFileOptions, meta: &std::fs::Metadata) -> SimpleFileOptions {
    use std::os::unix::fs::PermissionsExt;
    // Zip64 sizes for a file of 4 GiB or more: without them the writer refuses it.
    let options = options
        .unix_permissions(meta.permissions().mode() & 0o777)
        .large_file(meta.len() >= u64::from(u32::MAX));
    let Ok(modified) = meta.modified() else {
        return options;
    };
    let Ok(modified) = jiff::Timestamp::try_from(modified) else {
        return options;
    };
    let local = jiff::tz::TimeZone::system().to_datetime(modified);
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
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(), String> {
    writer
        .start_file(zip_name, options)
        .map_err(|e| format!("Failed adding \"{zip_name}\" to ZIP: {e}"))?;
    let mut f =
        File::open(src).map_err(|e| format!("Failed reading \"{}\": {e}", src.display()))?;
    copy_file_cancellable(&mut f, writer, zip_name, cancel)
}

/// Copies one file into the archive in chunks, so a set cancel flag stops it inside the
/// file, not only between files.
fn copy_file_cancellable<W: Write>(
    from: &mut File,
    to: &mut W,
    zip_name: &str,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(), String> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        check_cancelled(cancel)?;
        let read = from
            .read(&mut buf)
            .map_err(|e| format!("Failed writing \"{zip_name}\" to ZIP: {e}"))?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&buf[..read])
            .map_err(|e| format!("Failed writing \"{zip_name}\" to ZIP: {e}"))?;
    }
}
