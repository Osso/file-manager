use std::fs::Metadata;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use file_manager_core::{EntryFlags, FileEntry, Location, classify_extension};

/// The entries of the local folder `dir`. A folder that can be read but not searched
/// (`r--`: names readable, items not) is an error, not an empty listing; an item gone since
/// the folder was read is left out, and one that cannot be inspected for another reason is
/// left out and logged.
pub fn list_local_dir(dir: &Path) -> Result<Vec<FileEntry>, String> {
    let read_dir = std::fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory \"{}\": {e}", dir.display()))?;
    let mut entries = Vec::new();

    for item in read_dir {
        let Ok(item) = item else { continue };
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => entries.push(entry_from_metadata(&path, name, &meta)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(format!(
                    "Cannot read the items in \"{}\": {e}",
                    dir.display()
                ));
            }
            Err(e) => eprintln!("file-manager: cannot inspect {}: {e}", path.display()),
        }
    }

    Ok(entries)
}

/// Whether `path`, with its `symlink_metadata` `meta`, is a folder: a link to a folder lists,
/// sorts, filters, searches and opens as a folder ("Folder Link").
pub(crate) fn is_folder(path: &Path, meta: &Metadata) -> bool {
    meta.is_dir() || (meta.file_type().is_symlink() && path.is_dir())
}

/// The listing entry for `path` named `name`, from its `symlink_metadata`. Directory listings
/// and search results share it so both classify and flag entries the same way.
pub(crate) fn entry_from_metadata(path: &Path, name: String, meta: &Metadata) -> FileEntry {
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = is_folder(path, meta);
    let mut flags = EntryFlags::empty();
    if is_dir {
        flags |= EntryFlags::IS_DIR;
    }
    if is_symlink {
        flags |= EntryFlags::IS_SYMLINK;
    }
    flags |= hidden_flag(&name);
    let extension = if is_dir {
        String::new()
    } else {
        extract_extension(&name)
    };
    let (kind, type_label) = classify_extension(&extension, is_dir, is_symlink);
    let modified_secs = unix_secs(meta.modified()).unwrap_or(0);
    let created_secs = unix_secs(meta.created()).unwrap_or(modified_secs);
    FileEntry {
        location: Location::local(path),
        name,
        extension,
        size: if is_dir { None } else { Some(meta.len()) },
        modified_secs,
        created_secs,
        flags,
        kind,
        type_label,
    }
}

/// `IS_HIDDEN` for a dot name; archive listings use the same rule.
pub(crate) fn hidden_flag(name: &str) -> EntryFlags {
    if name.starts_with('.') {
        EntryFlags::IS_HIDDEN
    } else {
        EntryFlags::empty()
    }
}

/// Seconds since 1970 of `time`, negative before it (rounded down: 0.5 s before is -1).
fn unix_secs(time: std::io::Result<SystemTime>) -> Option<i64> {
    match time.ok()?.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(before) => {
            let before = before.duration();
            let secs = before.as_secs() + u64::from(before.subsec_nanos() > 0);
            i64::try_from(secs).ok().map(|secs| -secs)
        }
    }
}

fn extract_extension(name: &str) -> String {
    extension_of(name).to_ascii_lowercase()
}

/// The text after the last dot of `name`, or "" when there is none or the name starts with its
/// only dot (".bashrc" has no extension). Listings and `ext:` in search use this one rule.
pub(crate) fn extension_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::{FileKind, SortSpec, sort_entries};

    /// A link to a folder sorts with the folders and is a "Folder Link"; a link to a file and a
    /// dangling link stay files.
    #[test]
    fn a_link_to_a_folder_is_listed_as_a_folder() {
        let dir = std::env::temp_dir().join(format!("fm_local_links_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Music")).unwrap();
        std::fs::write(dir.join("aaa.txt"), "a").unwrap();
        std::os::unix::fs::symlink(dir.join("Music"), dir.join("zzz-link")).unwrap();
        std::os::unix::fs::symlink(dir.join("aaa.txt"), dir.join("file-link")).unwrap();
        std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("dangling")).unwrap();
        let mut entries = list_local_dir(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        sort_entries(&mut entries, SortSpec::default());

        let shown: Vec<(&str, bool, &str)> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.is_dir(), e.type_label.as_str()))
            .collect();
        assert_eq!(
            shown[..2],
            [
                ("Music", true, "File Folder"),
                ("zzz-link", true, "Folder Link")
            ]
        );
        assert!(shown[2..].iter().all(|(_, is_dir, _)| !is_dir), "{shown:?}");
        let link = &entries[1];
        assert!(link.is_symlink() && link.kind == FileKind::Folder && link.size.is_none());
    }

    /// A file dated before 1970 keeps its date (negative seconds), not 0 ("no date").
    #[test]
    fn a_date_before_1970_is_kept() {
        let dir = std::env::temp_dir().join(format!("fm_local_1969_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let moon = UNIX_EPOCH - std::time::Duration::from_secs(165 * 86_400); // 1969-07-20
        let file = std::fs::File::create(dir.join("apollo.txt")).unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(moon))
            .unwrap();
        let entries = list_local_dir(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(entries[0].modified_secs, -14_256_000);
    }

    /// A folder whose names can be read but whose items cannot (mode r--) is an error,
    /// not an empty folder.
    #[test]
    fn a_folder_that_cannot_be_searched_is_an_error_not_empty() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("fm_local_nox_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o400)).unwrap();
        let listed = list_local_dir(&dir);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let err = listed.unwrap_err();
        assert!(err.contains("Permission denied"), "{err}");
    }
}
