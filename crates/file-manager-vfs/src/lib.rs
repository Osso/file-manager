//! Virtual File System providers for File Manager.

pub mod archive;
pub mod folder_size;
pub mod local;
mod query;
pub mod search;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use file_manager_core::{FileEntry, Location, validate_entry_name};

/// Lists all entries for `location`. Disk Analyzer and Trash render their own views.
pub fn list_location(location: &Location) -> Result<Vec<FileEntry>, String> {
    match location {
        Location::DiskAnalyzer | Location::Trash => Ok(Vec::new()),
        Location::Local(path) => local::list_local_dir(path),
        Location::Archive {
            archive_path,
            inner_path,
        } => archive::list_archive_dir(archive_path, inner_path.as_path()),
        Location::Search { query, scope } => {
            let cancel = AtomicBool::new(false);
            search::execute_search(query, scope, 1_000, &cancel).map(|res| res.entries)
        }
    }
}

/// Creates a new empty subfolder inside `parent` and returns its full path.
pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed = validate_entry_name(name)?;
    let target = parent.join(trimmed);
    std::fs::create_dir(&target).map_err(|e| creation_error(trimmed, "folder", &e))?;
    Ok(target)
}

/// Why `name` could not be created; any item already there (a dangling link too) is named so.
fn creation_error(name: &str, kind: &str, err: &std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::AlreadyExists {
        format!("An item named \"{name}\" already exists.")
    } else {
        format!("Failed to create {kind} \"{name}\": {err}")
    }
}

/// Creates a new empty file inside `parent` and returns its full path.
pub fn create_file(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed = validate_entry_name(name)?;
    let target = parent.join(trimmed);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| creation_error(trimmed, "file", &e))?;
    Ok(target)
}

/// Renames a local file or folder in place and returns its new path.
pub fn rename_item(old_path: &Path, new_name: &str) -> Result<PathBuf, String> {
    // The name as it was, before trimming: `notes ` submitted unchanged stays `notes `.
    if old_path.file_name() == Some(std::ffi::OsStr::new(new_name)) {
        return Ok(old_path.to_path_buf());
    }
    let trimmed = validate_entry_name(new_name)?;
    let Some(parent) = old_path.parent() else {
        return Err("Cannot rename a root volume.".to_string());
    };
    let target = parent.join(trimmed);
    if target == old_path {
        return Ok(target);
    }
    // A name that is not UTF-8 is shown, and offered for editing, with U+FFFD in place of the
    // bytes it cannot show; keeping those would replace the original bytes.
    let old_name = old_path.file_name().unwrap_or_default();
    if old_name.to_str().is_none() {
        if old_name.to_string_lossy() == trimmed {
            return Ok(old_path.to_path_buf());
        }
        if trimmed.contains(char::REPLACEMENT_CHARACTER) {
            return Err(
                "The old name has bytes that cannot be shown; type the whole new name.".to_string(),
            );
        }
    }
    file_manager_core::rename_entry(old_path, &target).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!("An item named \"{trimmed}\" already exists.")
        } else {
            format!("Failed to rename to \"{trimmed}\": {e}")
        }
    })?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dangling link at the name gave "File exists (os error 17)".
    #[test]
    fn creating_over_any_existing_item_says_it_exists() {
        let dir = std::env::temp_dir().join(format!("fm-create-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("link")).unwrap();
        std::fs::write(dir.join("file"), "x").unwrap();
        let results = [
            create_folder(&dir, "link"),
            create_file(&dir, "link"),
            create_folder(&dir, "file"),
            create_file(&dir, "file"),
        ];
        std::fs::remove_dir_all(&dir).unwrap();
        for (result, name) in results.into_iter().zip(["link", "link", "file", "file"]) {
            assert_eq!(
                result,
                Err(format!("An item named \"{name}\" already exists."))
            );
        }
    }

    #[test]
    fn renaming_a_name_that_is_not_utf8_keeps_or_replaces_its_bytes_never_mangles_them() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let dir = std::env::temp_dir().join(format!("fm_rename_bytes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join(OsStr::from_bytes(b"caf\xe9.txt"));
        std::fs::write(&old, b"x").unwrap();
        let shown = old.file_name().unwrap().to_string_lossy().into_owned();

        let unchanged = rename_item(&old, &shown);
        let kept_replacement = rename_item(&old, &shown.replace(".txt", ".md"));
        let renamed = rename_item(&old, "cafe.txt");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(unchanged, Ok(old.clone()));
        assert!(
            kept_replacement
                .unwrap_err()
                .contains("type the whole new name")
        );
        assert_eq!(renamed, Ok(dir.join("cafe.txt")));
        assert_eq!(names, ["cafe.txt"]);
    }

    /// Renaming `a` to `b` when `b` is a hard link to `a` is refused, not reported as done while
    /// nothing changed.
    #[test]
    fn rename_refuses_a_name_that_is_a_hard_link_to_the_item() {
        let dir = std::env::temp_dir().join(format!("fm_rename_hardlink_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), "x").unwrap();
        std::fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
        let result = rename_item(&dir.join("a"), "b");
        let both_kept = dir.join("a").exists() && dir.join("b").exists();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            result,
            Err("An item named \"b\" already exists.".to_string())
        );
        assert!(both_kept);
    }

    /// A name with a trailing space, submitted as it was offered, is not trimmed into a rename.
    #[test]
    fn an_unchanged_name_with_a_trailing_space_is_kept() {
        let dir = std::env::temp_dir().join(format!("fm_rename_space_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes "), "x").unwrap();
        let result = rename_item(&dir.join("notes "), "notes ");
        let kept = dir.join("notes ").exists() && !dir.join("notes").exists();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result, Ok(dir.join("notes ")));
        assert!(kept);
    }

    #[test]
    fn rename_refuses_to_overwrite_a_case_variant() {
        let root =
            std::env::temp_dir().join(format!("file_manager_vfs_case_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"lower").unwrap();
        std::fs::write(root.join("A.txt"), b"upper").unwrap();

        let err = rename_item(&root.join("a.txt"), "A.txt").unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert_eq!(std::fs::read(root.join("A.txt")).unwrap(), b"upper");
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"lower");

        let renamed = rename_item(&root.join("a.txt"), "b.txt").unwrap();
        assert_eq!(std::fs::read(renamed).unwrap(), b"lower");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn creates_renames_and_lists_local_entries() {
        let root =
            std::env::temp_dir().join(format!("file_manager_vfs_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let dir = create_folder(&root, "Alpha").unwrap();
        let file = create_file(&root, "notes.rs").unwrap();
        std::fs::write(&file, b"fn main() {}").unwrap();

        let renamed = rename_item(&file, "main.rs").unwrap();
        assert_eq!(renamed.file_name().unwrap(), "main.rs");

        let entries = list_location(&Location::local(&root)).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|e| e.name == "Alpha" && e.is_dir()));
        assert!(
            entries
                .iter()
                .any(|e| e.name == "main.rs" && !e.is_dir() && e.size == Some(12))
        );

        assert_eq!(dir, root.join("Alpha"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
