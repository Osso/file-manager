//! Native Windows UAC elevation fallback for protected filesystem paths (`C:\Program Files`,
//! `C:\Windows`, etc.) using Windows' official COM Elevation Moniker for `IFileOperation`.
//!
//! Keeps File Manager running safely as a normal non-elevated desktop process (preserving UIPI
//! Drag & Drop with browsers/apps) while seamlessly showing the standard Windows UAC prompt
//! whenever a delete, copy, move, rename, or create operation hits `Access is denied (os error 5)`.

use std::path::{Path, PathBuf};

/// Outcome error for an elevated Windows `IFileOperation` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElevatedOpError {
    /// The user dismissed or declined the Windows UAC elevation prompt.
    Cancelled,
    /// The operation failed even after elevation (e.g. file locked or TrustedInstaller ACL).
    Failed(String),
}

impl ElevatedOpError {
    pub fn into_message(self) -> String {
        match self {
            Self::Cancelled => "Administrator permission was cancelled.".to_string(),
            Self::Failed(msg) => msg,
        }
    }
}

/// Normalizes a Windows path for `SHCreateItemFromParsingName` (strips `\\?\` extended prefixes
/// and normalizes forward slashes to backslashes).
pub fn normalize_shell_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    PathBuf::from(stripped.replace('/', "\\"))
}

/// Returns `true` when an error message from `std::fs` or the `trash` crate indicates Windows
/// `ERROR_ACCESS_DENIED` (`os error 5` / `0x80070005` / `0x80270001`).
pub fn is_access_denied_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("access is denied")
        || lower.contains("permission denied")
        || lower.contains("os error 5")
        || lower.contains("error 5")
        || lower.contains("0x80070005")
        || lower.contains("0x80270001")
        || lower.contains("-2147024891")
        || lower.contains("e_accessdenied")
}

/// Deletes one or more local paths via an elevated Windows `IFileOperation` (single UAC prompt).
///
/// When `recycle` is `true`, items are sent to the Windows Recycle Bin (`FOFX_RECYCLEONDELETE`);
/// otherwise they are permanently deleted.
pub fn elevated_delete_paths(paths: &[PathBuf], recycle: bool) -> Result<(), ElevatedOpError> {
    if paths.is_empty() {
        return Ok(());
    }
    let _ = (paths, recycle);
    Err(ElevatedOpError::Failed(
        "Elevated file operations are only supported on Windows.".to_string(),
    ))
}

/// Copies (`is_move = false`) or moves (`is_move = true`) one or more `(source, final_dest)` pairs
/// in a single elevated Windows `IFileOperation` batch (one UAC prompt).
///
/// Overwrites existing targets without re-prompting because conflict resolution already ran in
/// File Manager's transfer queue.
pub fn elevated_transfer_paths(
    is_move: bool,
    pairs: &[(PathBuf, PathBuf)],
) -> Result<(), ElevatedOpError> {
    if pairs.is_empty() {
        return Ok(());
    }
    let _ = (is_move, pairs);
    Err(ElevatedOpError::Failed(
        "Elevated file operations are only supported on Windows.".to_string(),
    ))
}

/// Renames `target` to `new_name` (leaf filename only) via an elevated Windows `IFileOperation`.
pub fn elevated_rename_item(target: &Path, new_name: &str) -> Result<PathBuf, ElevatedOpError> {
    let Some(parent) = target.parent() else {
        return Err(ElevatedOpError::Failed(
            "Cannot rename a root volume.".to_string(),
        ));
    };
    let _ = (parent, new_name);
    Err(ElevatedOpError::Failed(
        "Elevated file operations are only supported on Windows.".to_string(),
    ))
}

/// Creates a new folder or empty file inside `parent` via an elevated Windows `IFileOperation`.
pub fn elevated_new_item(
    parent: &Path,
    name: &str,
    is_dir: bool,
) -> Result<PathBuf, ElevatedOpError> {
    let _ = (parent, name, is_dir);
    Err(ElevatedOpError::Failed(
        "Elevated file operations are only supported on Windows.".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_shell_paths_and_detects_access_denied_messages() {
        assert_eq!(
            normalize_shell_path(Path::new(r"\\?\C:\Program Files/App\file.dll")),
            PathBuf::from(r"C:\Program Files\App\file.dll")
        );
        assert_eq!(
            normalize_shell_path(Path::new(r"\\?\UNC\server\share/sub")),
            PathBuf::from(r"\\server\share\sub")
        );
        assert!(is_access_denied_message(
            "Failed to delete \"C:\\Program Files\\a.sig\": Access is denied. (os error 5)"
        ));
        assert!(is_access_denied_message("COM error 0x80070005"));
        assert!(is_access_denied_message("Os { code: -2147024891 }"));
        assert!(!is_access_denied_message(
            "The system cannot find the file specified. (os error 2)"
        ));
    }
}
