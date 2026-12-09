//! Native Windows file and folder picker dialogs (`IFileOpenDialog`).
//!
//! Designed to be called from a background thread (`tokio::task::spawn_blocking`) so the modal
//! Win32 message loop never re-enters GPUI's main UI thread.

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
