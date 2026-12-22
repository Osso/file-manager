//! Which sidebar row is marked as the current place.

use std::path::{Path, PathBuf};

use file_manager_core::{KnownFolder, Location, SidebarSection};

use crate::ui::workspace::Workspace;

/// A place row of the sidebar, by its index in its section.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FolderRow {
    Home,
    Trash,
    QuickAccess(usize),
    Pinned(usize),
    Bookmark(usize),
    Drive(usize),
}

impl Workspace {
    /// The one folder row marked as the current place: of the rows on show, the nearest at or
    /// above the folder of the active tab.
    pub(super) fn current_folder_row(
        &self,
        visible_quick_access: &[KnownFolder],
    ) -> Option<FolderRow> {
        let location = &self.active_tab()?.model.pane.location;
        if *location == Location::Trash {
            return Some(FolderRow::Trash);
        }
        let mut rows = Vec::new();
        let open = |section| {
            self.settings.is_sidebar_section_visible(section)
                && !self.settings.is_sidebar_section_collapsed(section)
        };
        if open(SidebarSection::Pinned) {
            let pinned = self.settings.pinned_folders.iter().cloned();
            rows.extend(number_rows(pinned, FolderRow::Pinned));
            let bookmarks = self.shown_gtk_bookmarks().into_iter().map(|(_, path)| path);
            rows.extend(number_rows(bookmarks, FolderRow::Bookmark));
        }
        if open(SidebarSection::QuickAccess) {
            let folders = visible_quick_access.iter().map(|f| f.path.clone());
            rows.extend(number_rows(folders, FolderRow::QuickAccess));
        }
        let home = Location::home().as_local_path().map(Path::to_path_buf);
        rows.extend(home.map(|path| (FolderRow::Home, path)));
        if open(SidebarSection::Drives) {
            let roots = self.volumes.iter().map(|vol| vol.root_path.clone());
            rows.extend(number_rows(roots, FolderRow::Drive));
        }
        nearest_row(&rows, location.as_local_path()?)
    }
}

fn number_rows(
    paths: impl Iterator<Item = PathBuf>,
    row: fn(usize) -> FolderRow,
) -> impl Iterator<Item = (FolderRow, PathBuf)> {
    paths.enumerate().map(move |(i, path)| (row(i), path))
}

/// The row with the longest path at or above `current`; the first of equals.
fn nearest_row(rows: &[(FolderRow, PathBuf)], current: &Path) -> Option<FolderRow> {
    rows.iter()
        .rev()
        .filter(|(_, path)| current.starts_with(path))
        .max_by_key(|(_, path)| path.components().count())
        .map(|(row, _)| *row)
}

#[cfg(test)]
mod tests;
