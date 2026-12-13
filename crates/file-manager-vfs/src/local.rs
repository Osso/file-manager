use file_manager_core::entry::unix_secs;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use file_manager_core::{EntryFlags, FileEntry, Location, PreviewStamp, classify_extension};

/// A failed directory read discards the incomplete listing. A folder that can be read but not searched
/// (`r--`: names readable, items not) is an error, not an empty listing; an item gone since
/// the folder was read is left out, and one that cannot be inspected for another reason is
/// left out and logged.
pub fn list_local_dir(dir: &Path) -> Result<Vec<FileEntry>, String> {
    let read_dir = std::fs::read_dir(dir).map_err(|e| directory_error(dir, e))?;
    collect_entries(dir, read_dir)
}

fn directory_error(dir: &Path, error: std::io::Error) -> String {
    format!("Failed to read directory \"{}\": {error}", dir.display())
}

fn collect_entries(
    dir: &Path,
    read_dir: impl Iterator<Item = std::io::Result<std::fs::DirEntry>>,
) -> Result<Vec<FileEntry>, String> {
    let mut entries = Vec::new();

    for item in read_dir {
        let item = item.map_err(|e| directory_error(dir, e))?;
        match item.metadata() {
            Ok(meta) => {
                let path = item.path();
                let name = item
                    .file_name()
                    .into_string()
                    .unwrap_or_else(|raw| raw.to_string_lossy().into_owned());
                let content = preview_metadata(&path, &meta);
                entries.push(entry_from_metadata(path, name, &meta, content));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(format!(
                    "Cannot read the items in \"{}\": {e}",
                    dir.display()
                ));
            }
            Err(e) => eprintln!(
                "file-manager: cannot inspect {}: {e}",
                item.path().display()
            ),
        }
    }

    Ok(entries)
}

/// Classification and previews follow links. A missing or inaccessible target
/// leaves a link row without readable content, not a folder.
pub(crate) fn preview_metadata(path: &Path, meta: &Metadata) -> (bool, PreviewStamp) {
    if !meta.is_symlink() {
        return (meta.is_dir(), content_stamp(meta));
    }
    match path.metadata() {
        Ok(target) => (target.is_dir(), content_stamp(&target)),
        Err(_) => (false, PreviewStamp::default()),
    }
}

pub(crate) fn content_stamp(content: &Metadata) -> PreviewStamp {
    PreviewStamp {
        modified_secs: content.mtime(),
        modified_nanos: content.mtime_nsec(),
        bytes: if content.is_dir() { 0 } else { content.len() },
        changed_secs: content.ctime(),
        changed_nanos: content.ctime_nsec(),
        inode: content.ino(),
    }
}

/// The listing entry for `path` named `name`, from its `symlink_metadata`. Directory listings
/// and search results share it so both classify and flag entries the same way.
pub(crate) fn entry_from_metadata(
    path: PathBuf,
    name: String,
    meta: &Metadata,
    (is_dir, preview_stamp): (bool, PreviewStamp),
) -> FileEntry {
    let is_symlink = meta.is_symlink();
    let mut flags = hidden_flag(&name);
    flags.set(EntryFlags::IS_DIR, is_dir);
    flags.set(EntryFlags::IS_SYMLINK, is_symlink);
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
        preview_stamp,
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
    use std::time::UNIX_EPOCH;

    #[test]
    fn directory_read_failure_does_not_return_a_partial_listing() {
        let root = std::env::temp_dir().join(format!("fm-read-error-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("visible.txt"), b"data").unwrap();
        let failure = Err(std::io::Error::other("directory stream failed"));
        let items = std::fs::read_dir(&root).unwrap().chain([failure]);
        let result = collect_entries(&root, items);
        std::fs::remove_dir_all(&root).unwrap();
        let error = result.unwrap_err();
        assert!(error.contains(&root.display().to_string()));
        assert!(error.contains("directory stream failed"));
    }

    #[test]
    fn lossy_display_names_keep_distinct_local_paths() {
        use std::os::unix::ffi::OsStrExt;
        let root = std::env::temp_dir().join(format!("fm-raw-list-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let paths = [
            root.join("hit�.txt"),
            root.join(std::ffi::OsStr::from_bytes(b"hit\xff.txt")),
        ];
        for path in &paths {
            std::fs::write(path, b"x").unwrap();
        }
        let entries = list_local_dir(&root).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.name == "hit�.txt"));
        for path in paths {
            assert!(
                entries
                    .iter()
                    .any(|e| e.location.as_local_path() == Some(&path))
            );
        }
    }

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

    #[test]
    fn equal_length_edits_in_one_second_refresh_the_file_and_its_link() {
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("fm_preview_{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("source.txt");
        std::os::unix::fs::symlink(&file, dir.join("link.txt")).unwrap();
        let rewrite = |text: &str, millis: u64| {
            std::fs::write(&file, text).unwrap();
            let time = UNIX_EPOCH + Duration::from_millis(1_750_000_012_000 + millis);
            std::fs::File::open(&file)
                .unwrap()
                .set_modified(time)
                .unwrap();
            let mut rows = list_local_dir(&dir).unwrap();
            rows.sort_by_key(FileEntry::is_symlink);
            assert_eq!(rows[0].preview_stamp, rows[1].preview_stamp);
            rows
        };
        let before = rewrite("BEFORE", 100);
        let after = rewrite("AFTER!", 300);
        // Allow a clock tick, then restore the exact mtime after a second edit.
        std::thread::sleep(Duration::from_millis(20));
        let restored = rewrite("LATEST", 300);
        std::fs::remove_dir_all(dir).unwrap();
        for (old, new) in [(&before, &after), (&after, &restored)] {
            assert_ne!(old[0].preview_stamp, new[0].preview_stamp);
            for (old, new) in old.iter().zip(new) {
                assert_eq!(old.modified_secs, new.modified_secs);
                assert_eq!(old.size, new.size);
            }
        }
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
