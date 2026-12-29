//! Zip-Slip-safe extraction of a whole archive or of selected entries and folders.

use super::*;
use file_manager_core::count_noun;
use std::collections::HashSet;
use std::os::unix::ffi::OsStrExt;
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
/// target already exists. Choosing to overwrite the source archive stops extraction with
/// an error. When `cancel` is set, the extraction stops between entries and
/// inside a file's copy (within one chunk), the file being written is removed, and the error
/// is [`EXTRACT_CANCELLED`]; entries already finished stay.
pub fn extract_archive_entries(
    archive_path: &Path,
    inner_paths: &[ArchivePath],
    dest_dir: &Path,
    resolve: &mut ResolveClash<'_>,
    cancel: &Arc<AtomicBool>,
) -> Result<ExtractSummary, String> {
    let format = archive_file_format(archive_path)?;
    let mut extraction = Extraction {
        archive_path,
        dest_dir,
        selection: ArchiveSelection::new(inner_paths),
        cancel,
        resolve,
        summary: ExtractSummary::default(),
        reported_clashes: HashSet::new(),
        written_here: HashMap::new(),
    };

    // What was written before an error stays: the error says so.
    match extract_entries(format, archive_path, &mut extraction) {
        Ok(()) => Ok(extraction.summary),
        Err(err) if extraction.summary.written > 0 => Err(format!(
            "{err} (Kept the {} extracted before this in \"{}\".)",
            count_noun(extraction.summary.written, "item"),
            dest_dir.display()
        )),
        Err(err) => Err(err),
    }
}

/// Writes the selected entries of `archive_path` through `extraction`.
fn extract_entries(
    format: ArchiveFormat,
    archive_path: &Path,
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    match format {
        ArchiveFormat::Zip => extract_zip_entries(archive_path, extraction),
        ArchiveFormat::Tar => {
            let file =
                File::open(archive_path).map_err(|e| format!("Failed opening TAR archive: {e}"))?;
            extract_tar_stream(file, extraction)
        }
        ArchiveFormat::TarGz => {
            let file = File::open(archive_path)
                .map_err(|e| format!("Failed opening TAR.GZ archive: {e}"))?;
            extract_tar_stream(MultiGzDecoder::new(file), extraction)
        }
        ArchiveFormat::SevenZ => extract_sevenz_entries(archive_path, extraction),
    }
}

/// ZIP folders can precede the first password-protected file. Check the first
/// selected encrypted entry before creating any of those folders. Only the
/// central directory is scanned; no file contents are decompressed here.
fn check_zip_password(
    zip: &mut zip::ZipArchive<File>,
    path: &Path,
    password: Option<&str>,
    extraction: &Extraction<'_, '_>,
) -> Result<(), String> {
    for i in 0..zip.len() {
        // The extraction loop handles a drawer cancellation before its first write.
        if extraction.cancelled() {
            break;
        }
        let entry = zip
            .by_index_data(i)
            .map_err(|e| format_zip_error(path, e))?;
        if !entry.encrypted() {
            continue;
        }
        let member = zip_raw_entry(&entry, path)?;
        if extraction.selection.relative_path(&member).is_some() {
            open_zip_entry(zip, i, path, password)?;
            break;
        }
    }
    Ok(())
}

/// [`extract_entries`] for a ZIP archive.
fn extract_zip_entries(
    archive_path: &Path,
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("Failed opening ZIP archive: {e}"))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("Failed reading ZIP archive: {e}"))?;
    let pw = cached_archive_password(archive_path);
    check_zip_password(&mut zip, archive_path, pw.as_deref(), extraction)?;
    extraction.create_destination()?;
    for i in 0..zip.len() {
        check_cancelled(extraction.cancel)?;
        let raw = zip
            .by_index_data(i)
            .map_err(|e| format_zip_error(archive_path, e))?;
        let member = zip_raw_entry(&raw, archive_path)?;
        let Some(rel_out) = extraction.selection.relative_path(&member) else {
            continue;
        };
        let mut entry = open_zip_entry(&mut zip, i, archive_path, pw.as_deref())?;
        extraction.write(&member, rel_out, &mut entry)?;
    }
    Ok(())
}

/// [`extract_entries`] for a 7z archive.
fn extract_sevenz_entries(
    archive_path: &Path,
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    use sevenz_rust2::EntryDecision::{Continue, Stop};
    check_cancelled(extraction.cancel)?;
    let result = sevenz::visit_entries(archive_path, |entry, r| {
        if extraction.cancelled() {
            return Ok(Stop);
        }
        // An anti-item marks a deletion in an updated archive; it holds no file.
        if entry.is_anti_item() {
            return Ok(Continue);
        }
        let raw = sevenz_raw_entry(entry);
        if let Some(rel_out) = extraction.selection.relative_path(&raw) {
            extraction.write(&raw, rel_out, r)?;
        }
        Ok(Continue)
    });
    check_cancelled(extraction.cancel)?;
    result?;
    // The 7z reader can ask for a password when it opens the first data block.
    // Writes create their parents. An empty archive still gets a destination.
    if extraction.summary.written == 0 {
        extraction.create_destination()?;
    }
    Ok(())
}

fn extract_tar_stream<R: Read>(
    reader: R,
    extraction: &mut Extraction<'_, '_>,
) -> Result<(), String> {
    extraction.create_destination()?;
    let mut tar = tar::Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| format!("Failed reading TAR archive: {e}"))?;
    for item in entries {
        check_cancelled(extraction.cancel)?;
        let mut entry = item.map_err(|e| format!("Failed reading TAR entry: {e}"))?;
        let raw = tar_raw_entry(&entry)?;
        if let Some(rel_out) = extraction.selection.relative_path(&raw) {
            extraction.write(&raw, rel_out, &mut entry)?;
        }
    }
    Ok(())
}

/// Writes archive entries below `dest_dir`, counting the files and links written.
struct Extraction<'a, 'r> {
    archive_path: &'a Path,
    dest_dir: &'a Path,
    cancel: &'a Arc<AtomicBool>,
    selection: ArchiveSelection<'a>,
    resolve: &'a mut ResolveClash<'r>,
    summary: ExtractSummary,
    /// The summary preserves entry order, but descendants report a blocking file only once.
    reported_clashes: HashSet<String>,
    /// Stored member name → actual output, including Keep Both, and the file written there. A repeated TAR member
    /// updates its own copy. Distinct names like `a/b` and `a\b` can request the same
    /// output, but must never share a conflict decision.
    written_here: HashMap<Vec<u8>, (PathBuf, FileId)>,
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
    fn create_destination(&self) -> Result<(), String> {
        std::fs::create_dir_all(self.dest_dir)
            .map_err(|e| format!("Failed creating destination folder: {e}"))
    }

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
            self.summary
                .outside_left_out
                .push(rel_text(&entry.inner_path));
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
        let id = file_id(&chosen)?;
        self.written_here
            .insert(entry.stored_name.clone(), (chosen, id));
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
                    self.note_type_clash(rel_text(rel_out));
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
            self.note_type_clash(rel_text(rel_out));
            return Ok(None);
        }
        Ok(Some(content))
    }

    fn note_type_clash(&mut self, name: String) {
        self.reported_clashes.insert(name.clone());
        self.summary.type_clashes.push(name);
    }

    fn note_folder_file_clash(&mut self, file: &Path) {
        let rel = file
            .strip_prefix(self.dest_dir)
            .unwrap_or(file)
            .to_string_lossy();
        if !self.reported_clashes.contains(rel.as_ref()) {
            self.note_type_clash(rel.into_owned());
        }
    }

    /// Where an entry planned for `planned` goes: where the same stored member went, or
    /// where `resolve` says when something is already there (`None`: skipped), else `planned`.
    fn choose_target(
        &mut self,
        planned: &Path,
        entry: &ArchiveRawEntry,
        exists: bool,
    ) -> Result<Option<PathBuf>, String> {
        if let Some((earlier, _)) = self.written_here.get(&entry.stored_name) {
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
        let chosen = (self.resolve)(&clash)?;
        if let Some(path) = &chosen {
            refuse_source_overwrite(self.archive_path, path)?;
        }
        Ok(chosen)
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
    /// in the archive), or that another member replaced, is an error: linking to whatever is at
    /// its path would be another file.
    fn hard_link_original(&self, original: &Path, rel_out: &Path) -> Result<PathBuf, String> {
        self.written_here
            .get(&tar_member_key(original.as_os_str().as_bytes()))
            .filter(|(path, id)| file_id(path).as_ref() == Ok(id))
            .map(|(path, _)| path.clone())
            .ok_or_else(|| {
                format!(
                    "\"{}\" links to \"{}\", which was not extracted.",
                    rel_out.display(),
                    original.display()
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

/// `(device, inode)`.
type FileId = (u64, u64);

fn file_id(path: &Path) -> Result<FileId, String> {
    use std::os::unix::fs::MetadataExt;
    path.symlink_metadata()
        .map(|meta| (meta.dev(), meta.ino()))
        .map_err(|err| format!("Cannot inspect {}: {err}", path.display()))
}

/// Rename replaces a link itself, not its referent. Protect both the entry used to
/// open the archive and its backing file, including through aliased parent folders.
fn refuse_source_overwrite(archive: &Path, target: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let dest = match target.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("Cannot inspect {}: {err}", target.display())),
    };
    let source = if dest.is_symlink() {
        archive.symlink_metadata()
    } else {
        archive.metadata()
    }
    .map_err(|err| format!("Cannot inspect source archive {}: {err}", archive.display()))?;
    if (source.dev(), source.ino()) != (dest.dev(), dest.ino()) {
        return Ok(());
    }
    // Replacing a separate hard link leaves the archive name and bytes intact.
    if source.nlink() > 1 && !same_archive_entry(archive, target, dest.is_symlink())? {
        return Ok(());
    }
    Err(format!(
        "Cannot overwrite the source archive \"{}\". Choose Keep Both or Skip.",
        archive.display()
    ))
}

fn same_archive_entry(archive: &Path, target: &Path, link: bool) -> Result<bool, String> {
    use std::os::unix::fs::MetadataExt;
    let resolved;
    let source = if link {
        archive
    } else {
        resolved = archive
            .canonicalize()
            .map_err(|err| format!("Cannot resolve source archive {}: {err}", archive.display()))?;
        &resolved
    };
    let parent_id = |path: &Path| {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        dir.metadata()
            .map(|m| (m.dev(), m.ino()))
            .map_err(|err| format!("Cannot inspect {}: {err}", dir.display()))
    };
    Ok(parent_id(source)? == parent_id(target)?
        && (source.file_name() == target.file_name()
            || file_manager_core::is_case_alias(source, target)))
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

/// The first matching selection determines which parent to strip. File keys
/// distinguish members that have the same normalized path; folders cover both.
#[derive(Default)]
struct ArchiveSelection<'a> {
    files: HashMap<(&'a Path, &'a [u8]), usize>,
    folders: HashMap<&'a Path, usize>,
    longest_folder: usize,
}

impl<'a> ArchiveSelection<'a> {
    fn new(filters: &'a [ArchivePath]) -> Self {
        let mut selection = Self::default();
        for (position, filter) in filters.iter().enumerate() {
            let path = filter.as_path();
            if let Some(key) = filter.file_key() {
                selection.files.entry((path, key)).or_insert(position);
            } else {
                selection.folders.entry(path).or_insert(position);
                selection.longest_folder = selection.longest_folder.max(path.as_os_str().len());
            }
        }
        selection
    }

    fn relative_path<'e>(&self, entry: &'e ArchiveRawEntry) -> Option<&'e Path> {
        let path = entry.inner_path.as_path();
        if path.as_os_str().is_empty() {
            return None;
        }
        if self.files.is_empty() && self.folders.is_empty() {
            return Some(path);
        }
        let key = (path, entry.stored_name.as_slice());
        let file = self.files.get(&key).map(|&position| (position, path));
        // A file with the name of a selected folder is another item.
        let innermost = match entry.kind {
            EntryKind::Dir => Some(path),
            _ => path.parent(),
        };
        let folder = innermost.and_then(|dir| self.first_selected_folder(dir));
        let (_, selected) = file
            .into_iter()
            .chain(folder)
            .min_by_key(|(position, _)| *position)?;
        path.strip_prefix(selected.parent().unwrap_or(Path::new("")))
            .ok()
    }

    fn first_selected_folder<'e>(&self, path: &'e Path) -> Option<(usize, &'e Path)> {
        if self.folders.is_empty() {
            return None;
        }
        // Include `path` itself and the archive root, but skip the entire
        // suffix beyond the longest possible folder match.
        longest_folder_prefix(path, self.longest_folder)
            .ancestors()
            .filter_map(|dir| self.folders.get(dir).map(|&position| (position, dir)))
            .min_by_key(|(position, _)| *position)
    }
}

/// Archive paths are normalized to slash-separated components. Only cut at a
/// slash so an unrelated, longer component cannot match a selected folder.
fn longest_folder_prefix(path: &Path, limit: usize) -> &Path {
    let bytes = path.as_os_str().as_bytes();
    let Some(prefix) = bytes.get(..=limit) else {
        return path;
    };
    let end = prefix.iter().rposition(|&b| b == b'/').unwrap_or(0);
    Path::new(OsStr::from_bytes(&prefix[..end]))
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

/// `rel_out` for a message or a summary list.
fn rel_text(rel_out: &Path) -> String {
    rel_out.to_string_lossy().into_owned()
}
