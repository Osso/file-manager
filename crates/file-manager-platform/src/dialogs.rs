//! Folder picker dialog via the XDG desktop portal (`rfd`).
//!
//! Blocks until the user answers, so call it from a background thread.

use std::path::{Path, PathBuf};

/// Opens a native folder selection dialog and returns the chosen directory (`Ok(None)` if canceled).
pub fn pick_folder_dialog(
    title: &str,
    initial_dir: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    Ok(dialog.pick_folder())
}
