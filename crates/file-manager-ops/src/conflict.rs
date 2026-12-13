use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use futures_channel::oneshot;
use uuid::Uuid;

/// User choice when a destination file or directory already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictResolution {
    Overwrite,
    Skip,
    KeepBoth,
    Cancel,
}

/// Decision sent back from the UI conflict dialog to the paused transfer worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConflictDecision {
    pub resolution: ConflictResolution,
    pub apply_to_all: bool,
}

/// Interactive conflict prompt: an incoming item would land on an existing destination.
pub struct ConflictPrompt {
    pub dest_path: PathBuf,
    pub source_size: u64,
    pub dest_size: u64,
    pub source_modified_secs: i64,
    pub dest_modified_secs: i64,
    pub is_dir: bool,
    responder: Option<oneshot::Sender<ConflictDecision>>,
}

impl ConflictPrompt {
    /// Prompt for copying `source` onto the existing `dest`, with both sides' size and mtime
    /// (0 when unreadable).
    pub fn new(
        source: &Path,
        dest: &Path,
        is_dir: bool,
        responder: oneshot::Sender<ConflictDecision>,
    ) -> Self {
        let (source_size, source_modified_secs) = size_and_mtime(source);
        Self::incoming(dest, source_size, source_modified_secs, is_dir, responder)
    }

    /// Prompt for writing an item of `source_size` bytes modified at `source_modified_secs`
    /// (such as an archive entry) onto the existing `dest`.
    pub fn incoming(
        dest: &Path,
        source_size: u64,
        source_modified_secs: i64,
        is_dir: bool,
        responder: oneshot::Sender<ConflictDecision>,
    ) -> Self {
        let (dest_size, dest_modified_secs) = size_and_mtime(dest);
        Self {
            dest_path: dest.to_path_buf(),
            source_size,
            dest_size,
            source_modified_secs,
            dest_modified_secs,
            is_dir,
            responder: Some(responder),
        }
    }

    /// Sends the user's choice back to the paused transfer worker.
    pub fn respond(&mut self, decision: ConflictDecision) {
        if let Some(tx) = self.responder.take() {
            let _ = tx.send(decision);
        }
    }
}

/// Size and modification time of `path`, 0 when unreadable.
fn size_and_mtime(path: &Path) -> (u64, i64) {
    std::fs::symlink_metadata(path)
        .map(|m| {
            (
                m.len(),
                file_manager_core::entry::unix_secs(m.modified()).unwrap_or(0),
            )
        })
        .unwrap_or((0, 0))
}

/// The longest file name Linux filesystems take, in bytes.
const NAME_MAX: usize = 255;

/// The first `max` bytes of `stem`, without cutting a UTF-8 character in two.
fn shortened(stem: &[u8], max: usize) -> &[u8] {
    if stem.len() <= max {
        return stem;
    }
    // A standalone continuation byte is part of the filename, not a character boundary.
    let mut offset = 0;
    for chunk in stem.utf8_chunks() {
        let valid = chunk.valid();
        if offset + valid.len() >= max {
            return &stem[..offset + valid.floor_char_boundary(max - offset)];
        }
        offset += valid.len() + chunk.invalid().len();
        if offset >= max {
            break;
        }
    }
    &stem[..max]
}

/// Reserve space for the ZIP extension before checking for sibling conflicts.
pub fn zip_output_name(base: &OsStr) -> OsString {
    let suffix = ".zip";
    let stem = shortened(base.as_bytes(), NAME_MAX - suffix.len());
    let mut name = OsString::from(OsStr::from_bytes(stem));
    name.push(suffix);
    name
}

/// Reserve room for the link label and counter together. Only the original name is shortened.
pub fn link_path_beside(target: &Path, hardlink: bool) -> PathBuf {
    let suffix = if hardlink {
        " - hardlink"
    } else {
        " - symlink"
    };
    let name = target.file_name().unwrap_or_default().as_bytes();
    let dot = target
        .extension()
        .filter(|_| !target.is_dir())
        .map(|ext| name.len() - ext.len() - 1);
    let candidate = |label: &str| target.with_file_name(suffixed_name(name, dot, label));
    let first = candidate(suffix);
    if first.symlink_metadata().is_err() {
        return first;
    }
    numbered_sibling(
        |number| candidate(&format!("{suffix}{number}")),
        |path| path.symlink_metadata().is_ok(),
    )
}

fn suffixed_name(name: &[u8], dot: Option<usize>, suffix: &str) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    let (stem, ext) = split_name(name, dot, NAME_MAX - suffix.len());
    OsString::from_vec([stem, suffix.as_bytes(), ext].concat())
}

/// Keep the extension when it fits alongside at least one stem character.
fn split_name(name: &[u8], dot: Option<usize>, room: usize) -> (&[u8], &[u8]) {
    if let Some(dot) = dot {
        let (stem, ext) = name.split_at(dot);
        let prefix = shortened(stem, room.saturating_sub(ext.len()));
        if !prefix.is_empty() {
            return (prefix, ext);
        }
    }
    (shortened(name, room), &[])
}

/// `dest` when nothing is there (not even a dangling link), otherwise the first free sibling
/// named with the `"name (2).ext"` convention.
pub fn unique_keep_both_path(dest: &Path) -> PathBuf {
    unique_sibling(dest, || dest.is_dir(), |_| false)
}

/// Number a new folder after its whole name, regardless of what occupies the path.
pub fn unique_folder_path(dest: &Path) -> PathBuf {
    unique_sibling(dest, || true, |_| false)
}

/// Choose a file name even when the original name belongs to a directory.
/// A reserved candidate counts as taken before it appears on disk.
pub fn unique_file_path_excluding(dest: &Path, reserved: impl Fn(&Path) -> bool) -> PathBuf {
    unique_sibling(dest, || false, reserved)
}

fn unique_sibling(
    dest: &Path,
    is_dir: impl FnOnce() -> bool,
    reserved: impl Fn(&Path) -> bool,
) -> PathBuf {
    let taken = |path: &Path| reserved(path) || std::fs::symlink_metadata(path).is_ok();
    if !taken(dest) {
        return dest.to_path_buf();
    }
    let Some(parent) = dest.parent() else {
        return dest.to_path_buf();
    };
    // Bytes, not text: a name that is not UTF-8 keeps its bytes.
    let file_name = dest.file_name().map_or(&b"item"[..], OsStr::as_bytes);
    let split = file_name
        .iter()
        .rposition(|&b| b == b'.')
        .filter(|&dot| dot > 0 && dot + 1 < file_name.len() && !is_dir());
    numbered_sibling(
        |suffix| parent.join(suffixed_name(file_name, split, suffix)),
        taken,
    )
}

fn numbered_sibling(
    with_suffix: impl Fn(&str) -> PathBuf,
    taken: impl Fn(&Path) -> bool,
) -> PathBuf {
    for counter in 2u32..10_000 {
        let candidate = with_suffix(&format!(" ({counter})"));
        if !taken(&candidate) {
            return candidate;
        }
    }

    with_suffix(&format!("-{}", Uuid::new_v4()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_preserves_both_pre_epoch_dates_and_the_destination_name() {
        use std::time::{Duration, UNIX_EPOCH};
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let dest = root.join("dest/one\r\ntwo.txt");
        let source = root.join("one\r\ntwo.txt");
        std::fs::create_dir_all(root.join("dest")).unwrap();
        for (path, age) in [
            (&source, Duration::from_secs(14_256_000)),
            (&dest, Duration::from_millis(500)),
        ] {
            std::fs::File::create(path)
                .unwrap()
                .set_modified(UNIX_EPOCH - age)
                .unwrap();
        }
        let (tx, _rx) = oneshot::channel();
        let prompt = ConflictPrompt::new(&source, &dest, false, tx);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(prompt.source_modified_secs, -14_256_000);
        assert_eq!(prompt.dest_modified_secs, -1);
        assert_eq!(prompt.dest_path, dest);
    }

    /// A name at the length limit is shortened to take " (2)", not made too long to create;
    /// a multi-byte letter is not cut in two.
    #[test]
    fn a_keep_both_name_at_the_length_limit_still_fits() {
        let dir = std::env::temp_dir().join(format!("fm_keep_both_long_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("{}.txt", "é".repeat(125));
        let taken = dir.join(&name);
        std::fs::write(&taken, b"x").unwrap();
        let free = unique_keep_both_path(&taken);
        let created = std::fs::write(&free, b"y");
        std::fs::remove_dir_all(&dir).unwrap();
        let free_name = free.file_name().unwrap().to_str().unwrap();
        assert_eq!(free_name, format!("{} (2).txt", "é".repeat(123)));
        assert!(created.is_ok(), "{created:?}");
    }

    #[test]
    fn a_keep_both_name_keeps_bytes_that_are_not_utf8() {
        let dir = std::env::temp_dir().join(format!("fm_keep_both_bytes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let taken = dir.join(OsStr::from_bytes(b"caf\xe9.zip"));
        std::fs::write(&taken, b"").unwrap();
        assert_eq!(
            unique_keep_both_path(&taken),
            dir.join(OsStr::from_bytes(b"caf\xe9 (2).zip"))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keep_both_retains_raw_bytes_up_to_the_length_limit() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let name = [b"a".as_slice(), &[0x80; 250], b".txt"].concat();
        let taken = dir.join(OsStr::from_bytes(&name));
        std::fs::write(&taken, b"original").unwrap();
        let free = unique_keep_both_path(&taken);
        std::fs::write(&free, b"copy").unwrap();
        let expected = [&name[..247], b" (2).txt"].concat();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(free.file_name().unwrap().as_bytes(), expected);
    }

    #[test]
    fn keep_both_does_not_split_a_character_after_an_invalid_byte() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let prefix = [b"\xff".as_slice(), &[b'a'; 245]].concat();
        let name = [prefix.as_slice(), "éab.txt".as_bytes()].concat();
        let base = dir.join(OsStr::from_bytes(&name));
        let free = unique_file_path_excluding(&base, |path| path == base);
        let expected = [prefix.as_slice(), b" (2).txt"].concat();
        assert_eq!(free.file_name().unwrap().as_bytes(), expected);
    }

    #[test]
    fn numbered_keep_both_preserves_an_extension_that_fits_the_actual_suffix() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let ext = "x".repeat(249);
        let original = dir.join(format!("a.{ext}"));
        std::fs::write(&original, b"original").unwrap();
        let copy = unique_keep_both_path(&original);
        std::fs::write(&copy, b"copy").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(copy, dir.join(format!("a (2).{ext}")));
    }

    #[test]
    fn keep_both_preserves_a_multibyte_stem_when_the_extension_would_crowd_it_out() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let base = dir.join(format!("é.{}", "x".repeat(249)));
        let copy = unique_file_path_excluding(&base, |path| path == base);
        assert_eq!(copy, dir.join(format!("é.{} (2)", "x".repeat(248))));
    }

    #[test]
    fn generates_unique_keep_both_names() {
        let root =
            std::env::temp_dir().join(format!("file_manager_conflict_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let p1 = root.join("report.pdf");
        assert_eq!(unique_keep_both_path(&p1), p1);
        std::fs::write(&p1, b"a").unwrap();
        let p2 = unique_keep_both_path(&p1);
        assert_eq!(p2.file_name().unwrap(), "report (2).pdf");

        std::fs::write(&p2, b"b").unwrap();
        let p3 = unique_keep_both_path(&p1);
        assert_eq!(p3.file_name().unwrap(), "report (3).pdf");

        let d1 = root.join("Assets.v1");
        std::fs::create_dir(&d1).unwrap();
        let d2 = unique_keep_both_path(&d1);
        assert_eq!(d2.file_name().unwrap(), "Assets.v1 (2)");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn excluding_skips_reserved_base_and_on_disk_names() {
        let dir = std::env::temp_dir().join(format!("fm_keep_both_{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();

        let base = dir.join("report.pdf");
        std::fs::write(dir.join("report (2).pdf"), b"a").unwrap();
        let third = dir.join("report (3).pdf");
        let result = unique_file_path_excluding(&base, |path| path == base || path == third);
        let released = unique_file_path_excluding(&base, |path| path == third);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result, dir.join("report (4).pdf"));
        assert_eq!(released, base);
    }
}
