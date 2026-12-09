use std::path::Path;

use file_manager_core::{EntryFlags, FileEntry, Location, classify_extension};

pub fn list_local_dir(dir: &Path) -> Result<Vec<FileEntry>, String> {
    use std::time::UNIX_EPOCH;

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
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let created_secs = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(modified_secs);

        entries.push(FileEntry {
            location: Location::local(path),
            name,
            extension,
            size: if is_dir { None } else { Some(meta.len()) },
            modified_secs,
            created_secs,
            flags,
            kind,
            type_label,
        });
    }

    Ok(entries)
}

fn extract_extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}
