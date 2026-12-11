//! Zip-Slip-safe extraction of a whole archive or of selected entries and folders.

use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The extraction stopped because its cancel flag was set (the drawer Cancel button, or
/// Cancel in the name-clash prompt). Entries finished before it stay; the entry being
/// written is removed.
pub const EXTRACT_CANCELLED: &str = "Extraction cancelled.";

fn check_cancelled(cancel: &Arc<AtomicBool>) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err(EXTRACT_CANCELLED.to_string())
    } else {
        Ok(())
    }
}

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

/// Extracts either all entries (when `inner_paths` is empty) or only matching files/subfolders
/// from `archive_path` into `dest_dir`, Zip-Slip safe. `resolve` decides about each file whose
/// target already exists. When `cancel` is set, the extraction stops between entries and
/// inside a file's copy (within one chunk), the file being written is removed, and the error
/// is [`EXTRACT_CANCELLED`]; entries already finished stay.
pub fn extract_archive_entries(
    archive_path: &Path,
    inner_paths: &[String],
    dest_dir: &Path,
    resolve: &mut ResolveClash<'_>,
    cancel: &Arc<AtomicBool>,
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
        cancel,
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
        check_cancelled(extraction.cancel)?;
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
            if extraction.cancelled() {
                return Ok(false);
            }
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
        .map_err(|e| {
            if extraction.cancelled() {
                EXTRACT_CANCELLED.to_string()
            } else {
                format_sevenz_error(archive_path, e)
            }
        })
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
        check_cancelled(extraction.cancel)?;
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
    cancel: &'a Arc<AtomicBool>,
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
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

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
        check_cancelled(self.cancel)?;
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
        let Some(content) = self.content_for(entry, &target, existing_is_dir, rel_out, reader)?
        else {
            return Ok(());
        };
        let Some(chosen) = self.choose_target(&target, entry, existing_is_dir.is_some())? else {
            return Ok(());
        };
        self.place_content(content, reader, &chosen, rel_out)?;
        self.summary.written += 1;
        self.written_here
            .insert((target, entry.inner_path.clone()), chosen);
        Ok(())
    }

    /// What `entry` writes at `target` (`existing_is_dir`: whether something is there, and if
    /// so whether it is a folder). `None` when nothing is left to do: a folder entry, made here,
    /// or an entry left out (a device or pipe, or a folder/file clash).
    fn content_for(
        &mut self,
        entry: &ArchiveRawEntry,
        target: &Path,
        existing_is_dir: Option<bool>,
        rel_out: &Path,
        reader: &mut dyn Read,
    ) -> Result<Option<Content>, String> {
        let content = match &entry.kind {
            EntryKind::Dir => {
                if existing_is_dir == Some(false) {
                    self.summary.type_clashes.push(rel_text(rel_out));
                    return Ok(None);
                }
                return std::fs::create_dir_all(target)
                    .map(|()| None)
                    .map_err(|e| format!("Failed creating folder \"{}\": {e}", rel_out.display()));
            }
            EntryKind::Special => {
                self.summary.special_left_out += 1;
                return Ok(None);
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
            return Ok(None);
        }
        Ok(Some(content))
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
        check_cancelled(self.cancel)?;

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
            .create(&part, reader, self.cancel)
            .and_then(|()| check_cancelled(self.cancel))
            .and_then(|()| std::fs::rename(&part, target).map_err(|e| e.to_string()));
        if let Err(err) = written {
            if let Err(cleanup) = std::fs::remove_file(&part)
                && cleanup.kind() != io::ErrorKind::NotFound
            {
                eprintln!(
                    "file-manager: cannot remove the partial file {}: {cleanup}",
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
    fn create(
        &self,
        path: &Path,
        reader: &mut dyn Read,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        match self {
            Content::File { mode } => write_file(path, *mode, reader, cancel),
            Content::Link(to) => std::os::unix::fs::symlink(to, path).map_err(|e| e.to_string()),
            Content::HardLink(original) => {
                std::fs::hard_link(original, path).map_err(|e| e.to_string())
            }
        }
    }
}

/// Writes one file entry in chunks, so a cancel set while it runs stops within one chunk
/// (the partial sibling is then removed by the caller).
fn write_file(
    path: &Path,
    mode: Option<u32>,
    reader: &mut dyn Read,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt as _;
    // Without set-id bits, and narrowed by the umask as `tar` does for a user.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode.map_or(0o666, |mode| mode & 0o777))
        .open(path)
        .map_err(|e| e.to_string())?;
    copy_chunked(reader, &mut file, cancel)
}

pub(super) fn copy_chunked(
    reader: &mut dyn Read,
    file: &mut File,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    const CHUNK: usize = 1024 * 1024;
    let mut buf = vec![0u8; CHUNK];
    loop {
        check_cancelled(cancel)?;
        let read = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if read == 0 {
            return Ok(());
        }
        file.write_all(&buf[..read]).map_err(|e| e.to_string())?;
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
