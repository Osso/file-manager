//! 7z member reads shared by preview and extraction.

use super::*;
use sevenz_rust2::{ArchiveEntry, ArchiveReader, EntryDecision, Error};

/// The decoder passes a reader into our callback. Only an error from that reader
/// can mean a bad password. A failed write or a conflict decision cannot.
struct MemberReader<'a> {
    input: &'a mut dyn Read,
    failed: bool,
}

impl Read for MemberReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let result = self.input.read(buf);
        self.failed = result.is_err();
        result
    }
}

pub(super) fn visit_entries(
    path: &Path,
    mut visit: impl FnMut(&ArchiveEntry, &mut dyn Read) -> Result<EntryDecision, String>,
) -> Result<(), String> {
    let mut reader = open_sevenz(path)?;
    let mut current = None;
    let mut failure = None;
    let decoded = reader.for_each_entries_with_decision(|entry, input| {
        current = Some(std::ptr::from_ref(entry));
        let mut member = MemberReader {
            input,
            failed: false,
        };
        match visit(entry, &mut member) {
            Ok(decision) => Ok(decision),
            Err(reason) => {
                failure = Some((reason, member.failed));
                Ok(EntryDecision::Stop)
            }
        }
    });
    let encrypted = || current.is_some_and(|entry| encrypted_member(&reader, entry));
    if let Some((reason, read_failed)) = failure {
        return Err(if read_failed && encrypted() {
            retry_message(path, &reason)
        } else {
            reason
        });
    }
    match decoded {
        // The library also drains unread bytes, and guesses based on the presence
        // of a password, even for a plain member in a mixed archive.
        Err(Error::MaybeBadPassword(err)) if current.is_some() && !encrypted() => {
            Err(format!("Failed reading 7z archive: {err}"))
        }
        other => other.map_err(|err| format_sevenz_error(path, err)),
    }
}

/// The reader lends entries from its file list. Match by identity only on error:
/// duplicate names can be in different blocks and have different encryption.
fn encrypted_member(reader: &ArchiveReader<File>, entry: *const ArchiveEntry) -> bool {
    let archive = reader.archive();
    archive
        .files
        .iter()
        .position(|file| std::ptr::eq(file, entry))
        .is_some_and(|i| archive.is_file_encrypted(i))
}

pub(super) fn retry_message(path: &Path, reason: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!(
        "{ARCHIVE_PASSWORD_REQUIRED_PREFIX}The password for \"{name}\" may be wrong, or the archive may be damaged. {reason}"
    )
}
