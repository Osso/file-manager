//! Which sidebar row is marked as the current place.

use std::path::{Path, PathBuf};

use file_manager_core::{KnownFolder, Location, SidebarSection};
use gpui_kit::{Context, Window};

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
        nearest_row(
            &self.folder_rows(visible_quick_access),
            location.as_local_path()?,
        )
    }

    /// The folder rows on show; of rows for the same folder, the first is the one marked.
    fn folder_rows(&self, visible_quick_access: &[KnownFolder]) -> Vec<(FolderRow, PathBuf)> {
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
        rows
    }

    /// Opens the sidebar row `delta` places from the marked one, as a click does, wrapping
    /// around; with none marked, the first or the last. Drives that are not mounted, and rows
    /// in collapsed sections, are passed over.
    pub(crate) fn step_sidebar_row(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quicklook_open {
            return;
        }
        let quick_access = self.visible_quick_access();
        let stops = row_stops(
            &self.folder_rows(&quick_access),
            &self.settings.normalized_sidebar_order(),
        );
        let marked = self.current_folder_row(&quick_access);
        let target = stepped_stop(&stops, marked, delta).clone();
        self.reveal_sidebar_row.set(true);
        self.navigate_pane(target, window, cx);
    }
}

fn number_rows(
    paths: impl Iterator<Item = PathBuf>,
    row: fn(usize) -> FolderRow,
) -> impl Iterator<Item = (FolderRow, PathBuf)> {
    paths.enumerate().map(move |(i, path)| (row(i), path))
}

/// The rows the keys stop at, from top to bottom. Of rows for the same folder only the one that
/// gets the mark is a stop: from any other the next step would start at the marked one.
fn row_stops(
    rows: &[(FolderRow, PathBuf)],
    order: &[SidebarSection],
) -> Vec<(FolderRow, Location)> {
    let mut stops: Vec<_> = rows
        .iter()
        .filter(|(row, path)| nearest_row(rows, path) == Some(*row))
        .map(|(row, path)| (*row, Location::local(path)))
        .collect();
    stops.push((FolderRow::Trash, Location::Trash));
    stops.sort_by_key(|(row, _)| {
        let section = match row {
            FolderRow::Home => return (0, None),
            FolderRow::Trash => return (1, None),
            FolderRow::QuickAccess(_) => SidebarSection::QuickAccess,
            FolderRow::Pinned(_) | FolderRow::Bookmark(_) => SidebarSection::Pinned,
            FolderRow::Drive(_) => SidebarSection::Drives,
        };
        (2, order.iter().position(|s| *s == section))
    });
    stops
}

/// The place `delta` stops from the marked row. `stops` is never empty: Trash is always one.
fn stepped_stop(
    stops: &[(FolderRow, Location)],
    marked: Option<FolderRow>,
    delta: isize,
) -> &Location {
    let index = marked.and_then(|marked| stops.iter().position(|(row, _)| *row == marked));
    let start = match index {
        Some(index) => index as isize,
        None if delta > 0 => -1,
        None => 0,
    };
    &stops[(start + delta).rem_euclid(stops.len() as isize) as usize].1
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
