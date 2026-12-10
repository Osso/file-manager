use std::fs::Metadata;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use file_manager_core::{EntryFlags, FileEntry, Location, classify_extension};

pub fn list_local_dir(dir: &Path) -> Result<Vec<FileEntry>, String> {
    let read_dir = std::fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory \"{}\": {e}", dir.display()))?;
    let mut entries = Vec::new();

    for item in read_dir {
        let Ok(item) = item else { continue };
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        entries.push(entry_from_metadata(&path, name, &meta));
    }

    Ok(entries)
}

/// The listing entry for `path` named `name`, from its `symlink_metadata`. Directory listings
/// and search results share it so both classify and flag entries the same way.
pub(crate) fn entry_from_metadata(path: &Path, name: String, meta: &Metadata) -> FileEntry {
    let is_dir = meta.is_dir();
    let is_symlink = meta.file_type().is_symlink();
    let mut flags = EntryFlags::empty();
    if is_dir {
        flags |= EntryFlags::IS_DIR;
    }
    if is_symlink {
        flags |= EntryFlags::IS_SYMLINK;
    }
    if name.starts_with('.') {
        flags |= EntryFlags::IS_HIDDEN;
    }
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

fn unix_secs(time: std::io::Result<SystemTime>) -> Option<i64> {
    let since_epoch = time.ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(since_epoch.as_secs() as i64)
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
