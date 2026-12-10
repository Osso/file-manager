use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{Local, NaiveDate, TimeZone as _};

use uuid::Uuid;

use crate::config_toml::GroupBy;
use crate::entry::{FileEntry, FileKind, SortSpec, ViewMode, match_key};
use crate::location::Location;

/// Sorts `filtered` (positions in `entries`) into `group_by` groups, keeping the order within a
/// group, and returns the rows: each group's header, then its entries.
fn grouped_rows(
    entries: &[FileEntry],
    filtered: &mut [usize],
    group_by: GroupBy,
) -> Vec<DetailsDisplayRow> {
    let today = Local::now().date_naive();
    let bucket = |idx: usize| entry_group_bucket(&entries[idx], group_by, today);
    filtered.sort_by_key(|&idx| bucket(idx).0);
    let mut rows = Vec::with_capacity(filtered.len() + 10);
    let mut start = 0;
    for group in filtered.chunk_by(|&a, &b| bucket(a).0 == bucket(b).0) {
        rows.push(DetailsDisplayRow::GroupHeader {
            label: bucket(group[0]).1,
            count: group.len(),
        });
        rows.extend((start..start + group.len()).map(DetailsDisplayRow::Entry));
        start += group.len();
    }
    rows
}

/// One virtualized row in the Details view (either a group header or an entry index into `filtered_indices`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailsDisplayRow {
    GroupHeader { label: &'static str, count: usize },
    Entry(usize),
}

/// One row in a grouped Grid view (either a group header or a chunk of `filtered_indices` positions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridDisplayRow {
    GroupHeader { label: &'static str, count: usize },
    Entries(Vec<usize>),
}

/// Maps `entry` to `(sort_order, group_label)` for the requested `GroupBy` mode. Date groups
/// count local calendar days back from `today`.
pub fn entry_group_bucket(
    entry: &FileEntry,
    group_by: GroupBy,
    today: NaiveDate,
) -> (u8, &'static str) {
    match group_by {
        GroupBy::None => (0, ""),
        GroupBy::Type => type_group(entry.kind),
        GroupBy::DateModified => {
            let days_ago = Local
                .timestamp_opt(entry.modified_secs, 0)
                .single()
                .map_or(i64::MAX, |t| (today - t.date_naive()).num_days());
            date_group(days_ago)
        }
    }
}

/// The Group by Type bucket of `kind`.
fn type_group(kind: FileKind) -> (u8, &'static str) {
    match kind {
        FileKind::Folder => (0, "Folders"),
        FileKind::Image => (1, "Images"),
        FileKind::Video => (2, "Videos"),
        FileKind::Audio => (3, "Audio"),
        FileKind::Code => (4, "Code"),
        FileKind::Document => (5, "Documents"),
        FileKind::Archive => (6, "Archives"),
        FileKind::Executable => (7, "Executables"),
        FileKind::Symlink => (8, "Links"),
        FileKind::Other => (9, "Files"),
    }
}

/// The Group by Date Modified bucket of a file changed `days_ago` calendar days back.
fn date_group(days_ago: i64) -> (u8, &'static str) {
    match days_ago {
        ..=0 => (0, "Today"),
        1 => (1, "Yesterday"),
        2..=6 => (2, "This Week"),
        7..=29 => (3, "This Month"),
        30..=364 => (4, "This Year"),
        _ => (5, "Earlier"),
    }
}

/// Multi-selection state supporting single-click, Ctrl-toggle, Shift-range, and keyboard navigation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionSet {
    pub selected: BTreeSet<usize>,
    pub anchor: Option<usize>,
    pub cursor: Option<usize>,
}

impl SelectionSet {
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn len(&self) -> usize {
        self.selected.len()
    }

    pub fn contains(&self, idx: usize) -> bool {
        self.selected.contains(&idx)
    }

    pub fn select_only(&mut self, idx: usize) {
        self.selected.clear();
        self.selected.insert(idx);
        self.anchor = Some(idx);
        self.cursor = Some(idx);
    }

    pub fn toggle(&mut self, idx: usize) {
        if !self.selected.remove(&idx) {
            self.selected.insert(idx);
        }
        self.anchor = Some(idx);
        self.cursor = Some(idx);
    }

    pub fn select_range(&mut self, to_idx: usize, keep_existing: bool) {
        let from_idx = self.anchor.unwrap_or(to_idx);
        if !keep_existing {
            self.selected.clear();
        }
        let (start, end) = if from_idx <= to_idx {
            (from_idx, to_idx)
        } else {
            (to_idx, from_idx)
        };
        for i in start..=end {
            self.selected.insert(i);
        }
        if self.anchor.is_none() {
            self.anchor = Some(from_idx);
        }
        self.cursor = Some(to_idx);
    }

    pub fn select_all(&mut self, total: usize) {
        self.selected = (0..total).collect();
        if total > 0 {
            self.anchor = Some(0);
            self.cursor = Some(total - 1);
        } else {
            self.anchor = None;
            self.cursor = None;
        }
    }

    /// Moves the cursor to `next`, selecting only it, or extending the range from the anchor.
    pub fn move_cursor_to(&mut self, next: usize, extend: bool) {
        if extend {
            self.select_range(next, false);
        } else {
            self.select_only(next);
        }
    }

    /// Moves the selection cursor by `delta` rows, optionally extending the selection range.
    pub fn move_cursor(&mut self, delta: isize, total: usize, extend: bool) -> Option<usize> {
        if total == 0 {
            self.clear();
            return None;
        }
        let next = self.cursor_moved_by(delta, total);
        self.move_cursor_to(next, extend);
        Some(next)
    }

    /// Moves the cursor (and the Shift anchor) by `delta` rows and leaves the selection as it
    /// is, so Ctrl+Space can toggle items that are not next to each other.
    pub fn move_focus(&mut self, delta: isize, total: usize) -> Option<usize> {
        if total == 0 {
            return None;
        }
        let next = self.cursor_moved_by(delta, total);
        self.focus(next);
        Some(next)
    }

    /// Puts the cursor (and the Shift anchor) on `idx` without changing the selection.
    pub fn focus(&mut self, idx: usize) {
        self.anchor = Some(idx);
        self.cursor = Some(idx);
    }

    /// Selects or unselects the item under the cursor.
    pub fn toggle_at_cursor(&mut self) -> Option<usize> {
        let idx = self.cursor?;
        self.toggle(idx);
        Some(idx)
    }

    fn cursor_moved_by(&self, delta: isize, total: usize) -> usize {
        match self.cursor {
            Some(cur) => cur
                .saturating_add_signed(delta)
                .min(total.saturating_sub(1)),
            None if delta >= 0 => 0,
            None => total.saturating_sub(1),
        }
    }

    /// Jumps to the first (`to_end = false`) or last (`to_end = true`) item in the list.
    /// When `extend` is `true` (e.g. `Ctrl+Shift+Down` / `Ctrl+Shift+Up` / `Shift+End` / `Shift+Home`),
    /// selects every item between the current anchor/cursor and that boundary.
    pub fn select_to_boundary(
        &mut self,
        to_end: bool,
        total: usize,
        extend: bool,
    ) -> Option<usize> {
        if total == 0 {
            self.clear();
            return None;
        }
        let target = if to_end { total - 1 } else { 0 };
        if extend {
            if self.anchor.is_none() {
                self.anchor = self.cursor.or(Some(if to_end { 0 } else { total - 1 }));
            }
            self.select_range(target, false);
        } else {
            self.select_only(target);
        }
        Some(target)
    }
}

/// The files a selection names, kept across a change to the visible list (reload, filter,
/// sort, hidden toggle) so it can be put back on the same files at their new positions.
struct SavedSelection {
    selected: HashSet<Location>,
    anchor: Option<Location>,
    cursor: Option<Location>,
    cursor_index: Option<usize>,
}

/// Pure navigation and listing model for a single explorer pane.
#[derive(Debug, Clone)]
pub struct PaneModel {
    pub id: Uuid,
    pub location: Location,
    pub history_back: Vec<Location>,
    pub history_forward: Vec<Location>,
    pub view_mode: ViewMode,
    pub group_by: GroupBy,
    pub sort: SortSpec,
    pub show_hidden: bool,
    pub quick_filter: String,
    pub entries: Vec<FileEntry>,
    pub filtered_indices: Vec<usize>,
    pub details_rows: Vec<DetailsDisplayRow>,
    pub selection: SelectionSet,
    /// Cached byte total of selected entries so status-bar rendering stays O(1) on 100k+ items.
    pub selected_bytes: u64,
    pub loading: bool,
    pub error: Option<String>,
    /// What the listing left out, appended to the item count (search: "1000 items of 2345
    /// matches  •  3 folders could not be read").
    pub listing_note: Option<String>,
    pub load_generation: u64,
    /// Optional filename to select automatically once the current directory load finishes.
    pub pending_select_name: Option<String>,
}

/// The name `location` has in the listing of its parent: a folder, an archive file, or a folder
/// inside an archive. Up and Back select it there.
fn name_in_parent(location: &Location) -> Option<String> {
    match location {
        Location::Local(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()),
        Location::Archive {
            archive_path,
            inner_path,
        } if inner_path.is_empty() => archive_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
        Location::Archive { inner_path, .. } => inner_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .map(str::to_string),
        _ => None,
    }
}

impl PaneModel {
    pub fn new(location: Location, view_mode: ViewMode, show_hidden: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            location,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            view_mode,
            group_by: GroupBy::None,
            sort: SortSpec::default(),
            show_hidden,
            quick_filter: String::new(),
            entries: Vec::new(),
            filtered_indices: Vec::new(),
            details_rows: Vec::new(),
            selection: SelectionSet::default(),
            selected_bytes: 0,
            loading: false,
            error: None,
            listing_note: None,
            load_generation: 0,
            pending_select_name: None,
        }
    }

    /// Empties the listing and selection and stops loading, e.g. after a load error or for a
    /// view without entries.
    pub fn clear_listing(&mut self, error: Option<String>) {
        self.entries.clear();
        self.filtered_indices.clear();
        self.details_rows.clear();
        self.selection.clear();
        self.selected_bytes = 0;
        self.loading = false;
        self.error = error;
        self.listing_note = None;
        self.pending_select_name = None;
    }

    fn clear_entries_if_search_target(&mut self) {
        if matches!(self.location, Location::Search { .. }) {
            self.entries.clear();
            self.filtered_indices.clear();
            self.details_rows.clear();
            self.loading = true;
        }
    }

    /// Navigates to a new location, recording history unless already at that location.
    pub fn navigate_to(&mut self, target: Location) -> bool {
        if self.location == target {
            return false;
        }
        let previous = std::mem::replace(&mut self.location, target);
        self.history_back.push(previous);
        if self.history_back.len() > 128 {
            self.history_back.remove(0);
        }
        self.history_forward.clear();
        self.quick_filter.clear();
        self.selection.clear();
        self.selected_bytes = 0;
        self.error = None;
        // A name to select belongs to the folder it was set for.
        self.pending_select_name = None;
        self.clear_entries_if_search_target();
        true
    }

    pub fn can_go_back(&self) -> bool {
        !self.history_back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.history_forward.is_empty()
    }

    pub fn can_go_up(&self) -> bool {
        self.location.parent().is_some()
    }

    pub fn go_back(&mut self) -> Option<Location> {
        let prev = self.history_back.pop()?;
        let cur = std::mem::replace(&mut self.location, prev.clone());
        // If stepping back to the immediate parent folder, highlight the child folder we came from
        // so keyboard users can seamlessly press Down/Right into sibling folders.
        let child_name = if cur.parent().as_ref() == Some(&prev) {
            name_in_parent(&cur)
        } else {
            None
        };
        self.history_forward.push(cur);
        self.quick_filter.clear();
        self.selection.clear();
        self.selected_bytes = 0;
        self.error = None;
        self.pending_select_name = child_name;
        self.clear_entries_if_search_target();
        Some(prev)
    }

    pub fn go_forward(&mut self) -> Option<Location> {
        let next = self.history_forward.pop()?;
        let cur = std::mem::replace(&mut self.location, next.clone());
        self.history_back.push(cur);
        self.quick_filter.clear();
        self.selection.clear();
        self.selected_bytes = 0;
        self.error = None;
        self.pending_select_name = None;
        self.clear_entries_if_search_target();
        Some(next)
    }

    pub fn go_up(&mut self) -> Option<Location> {
        let parent = self.location.parent()?;
        let previous_name = name_in_parent(&self.location);
        if self.navigate_to(parent.clone()) {
            self.pending_select_name = previous_name;
            Some(parent)
        } else {
            None
        }
    }

    /// Replaces the raw entries, applies sorting and filtering, and restores pending selection if any.
    pub fn set_entries(&mut self, mut entries: Vec<FileEntry>) {
        crate::entry::sort_entries(&mut entries, self.sort);
        self.set_presorted_entries(entries);
    }

    /// Replaces the raw entries assuming they were already sorted off the UI thread by `self.sort`.
    pub fn set_presorted_entries(&mut self, entries: Vec<FileEntry>) {
        let saved = self.save_selection();
        self.entries = entries;
        self.loading = false;
        self.error = None;
        self.rebuild_filter_keeping(saved);

        if let Some(target_name) = self.pending_select_name.take() {
            self.select_name(&target_name);
        }
    }

    /// Selects only the listed entry called `name`; returns its visible index, or `None` (and
    /// changes nothing) when no listed entry has that name.
    pub fn select_name(&mut self, name: &str) -> Option<usize> {
        let visible_idx = self
            .filtered_indices
            .iter()
            .position(|&idx| self.entries[idx].name == name)?;
        self.selection.select_only(visible_idx);
        self.recompute_selection_bytes();
        Some(visible_idx)
    }

    /// Gives the columns preview a cursor when the listed folder has entries but no selection
    /// (a new folder, a filter cleared after it matched nothing).
    pub fn select_first_column_entry(&mut self) {
        if self.view_mode.for_location(&self.location) == ViewMode::Columns
            && !self.loading
            && self.selection.is_empty()
            && !self.filtered_indices.is_empty()
        {
            self.selection.select_only(0);
            self.recompute_selection_bytes();
        }
    }

    /// Recomputes `selected_bytes` after any selection or folder-size change so UI renders in O(1).
    pub fn recompute_selection_bytes(&mut self) {
        self.selected_bytes = self
            .selection
            .selected
            .iter()
            .filter_map(|&vis_idx| {
                let entry_idx = *self.filtered_indices.get(vis_idx)?;
                self.entries.get(entry_idx)?.size
            })
            .sum();
    }

    /// Re-sorts existing entries in place and refreshes the filtered view in O(N log N) time.
    pub fn resort(&mut self) {
        let saved = self.save_selection();
        crate::entry::sort_entries(&mut self.entries, self.sort);
        self.rebuild_filter_keeping(saved);
    }

    /// Rebuilds `filtered_indices` and `details_rows` using `show_hidden`, `quick_filter`, and
    /// `group_by`. The selection stays on the same files.
    pub fn rebuild_filter(&mut self) {
        let saved = self.save_selection();
        self.rebuild_filter_keeping(saved);
    }

    fn save_selection(&self) -> SavedSelection {
        let location_at = |vis_idx: Option<usize>| {
            vis_idx
                .and_then(|idx| self.visible_entry(idx))
                .map(|entry| entry.location.clone())
        };
        SavedSelection {
            selected: self
                .selected_entries()
                .into_iter()
                .map(|entry| entry.location.clone())
                .collect(),
            anchor: location_at(self.selection.anchor),
            cursor: location_at(self.selection.cursor),
            cursor_index: self.selection.cursor,
        }
    }

    /// Puts `saved` back on the same files at their new visible positions. A cursor file that is
    /// gone moves the cursor to the selected file nearest its old position. When none of the
    /// selected files is still visible (deleted, filtered out), the item now at the cursor's old
    /// position is selected, so the keyboard carries on from the same place.
    fn restore_selection(&mut self, saved: SavedSelection) {
        let total = self.filtered_indices.len();
        let had_selection = !saved.selected.is_empty();
        self.selection.clear();
        if had_selection || saved.cursor.is_some() {
            let position: HashMap<&Location, usize> = self
                .filtered_indices
                .iter()
                .enumerate()
                .map(|(vis_idx, &entry_idx)| (&self.entries[entry_idx].location, vis_idx))
                .collect();
            let find = |location: &Option<Location>| {
                location.as_ref().and_then(|l| position.get(l).copied())
            };
            self.selection.selected = saved
                .selected
                .iter()
                .filter_map(|l| position.get(l).copied())
                .collect();
            let selected = &self.selection.selected;
            let old = saved.cursor_index.unwrap_or(usize::MAX);
            self.selection.cursor = find(&saved.cursor).or_else(|| {
                let after = selected.range(old..).next();
                let before = selected.range(..old).next_back();
                match (before, after) {
                    (Some(&b), Some(&a)) => Some(if old - b <= a - old { b } else { a }),
                    (b, a) => b.or(a).copied(),
                }
            });
            self.selection.anchor = find(&saved.anchor).or(self.selection.cursor);
        }
        let Some(index) = saved.cursor_index.filter(|_| total > 0) else {
            return;
        };
        let index = index.min(total - 1);
        if had_selection && self.selection.is_empty() {
            self.selection.select_only(index);
        } else if self.selection.cursor.is_none() {
            self.selection.cursor = Some(index);
        }
    }

    /// Positions in `entries` of the items shown: hidden ones only with `show_hidden`, and
    /// only names containing the quick filter.
    fn visible_indices(&self) -> Vec<usize> {
        let needle = match_key(self.quick_filter.trim());
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.show_hidden || !entry.is_hidden())
            .filter(|(_, entry)| needle.is_empty() || match_key(&entry.name).contains(&needle))
            .map(|(idx, _)| idx)
            .collect()
    }

    fn rebuild_filter_keeping(&mut self, saved: SavedSelection) {
        self.filtered_indices = self.visible_indices();
        // Columns lists one folder per column, without groups.
        let columns = self.view_mode.for_location(&self.location) == ViewMode::Columns;
        self.details_rows = if self.group_by == GroupBy::None || columns {
            (0..self.filtered_indices.len())
                .map(DetailsDisplayRow::Entry)
                .collect()
        } else {
            grouped_rows(&self.entries, &mut self.filtered_indices, self.group_by)
        };
        self.restore_selection(saved);
        self.select_first_column_entry();
        self.recompute_selection_bytes();
    }

    /// Updates `group_by` and rebuilds the grouped display list cleanly.
    pub fn set_group_by(&mut self, group_by: GroupBy) {
        if self.group_by == group_by {
            return;
        }
        self.group_by = group_by;
        self.rebuild_filter();
    }

    /// Builds grouped grid rows (interleaved group headers and `cols`-wide entry chunks).
    /// Index of the list row that shows visible entry `vis_idx` in `view_mode`, with
    /// `grid_cols` tiles per Grid row. Group headers count as rows.
    pub fn list_row_of(&self, view_mode: ViewMode, vis_idx: usize, grid_cols: usize) -> usize {
        let row = match view_mode {
            ViewMode::Grid if self.group_by == GroupBy::None => Some(vis_idx / grid_cols.max(1)),
            ViewMode::Grid => self.build_grid_display_rows(grid_cols).iter().position(
                |row| matches!(row, GridDisplayRow::Entries(ix) if ix.contains(&vis_idx)),
            ),
            ViewMode::Details | ViewMode::Compact => self
                .details_rows
                .iter()
                .position(|row| *row == DetailsDisplayRow::Entry(vis_idx)),
            ViewMode::Columns => Some(vis_idx),
        };
        row.unwrap_or(vis_idx)
    }

    /// The visible index `rows` grid rows above (negative) or below the cursor, in the same
    /// column or the last item of a shorter row; the first item (moving down) or the last
    /// (moving up) when there is no cursor. `None` for an empty list. Group headers are not
    /// rows.
    pub fn grid_rows_from_cursor(&self, rows: isize, cols: usize) -> Option<usize> {
        let grid: Vec<Vec<usize>> = self
            .build_grid_display_rows(cols)
            .into_iter()
            .filter_map(|row| match row {
                GridDisplayRow::Entries(items) => Some(items),
                GridDisplayRow::GroupHeader { .. } => None,
            })
            .collect();
        let last_row = grid.len().checked_sub(1)?;
        let Some(cursor) = self.selection.cursor else {
            return if rows >= 0 {
                grid[0].first()
            } else {
                grid[last_row].last()
            }
            .copied();
        };
        let (row, col) = grid
            .iter()
            .enumerate()
            .find_map(|(r, items)| items.iter().position(|&i| i == cursor).map(|c| (r, c)))?;
        let target = &grid[row.saturating_add_signed(rows).min(last_row)];
        target.get(col).or(target.last()).copied()
    }

    pub fn build_grid_display_rows(&self, cols: usize) -> Vec<GridDisplayRow> {
        let cols = cols.max(1);
        if self.group_by == GroupBy::None {
            return (0..self.filtered_indices.len())
                .collect::<Vec<_>>()
                .chunks(cols)
                .map(|chunk| GridDisplayRow::Entries(chunk.to_vec()))
                .collect();
        }
        let mut out = Vec::new();
        let mut current: Vec<usize> = Vec::with_capacity(cols);
        for row in &self.details_rows {
            match *row {
                DetailsDisplayRow::GroupHeader { label, count } => {
                    if !current.is_empty() {
                        out.push(GridDisplayRow::Entries(std::mem::take(&mut current)));
                    }
                    out.push(GridDisplayRow::GroupHeader { label, count });
                }
                DetailsDisplayRow::Entry(vis_idx) => {
                    current.push(vis_idx);
                    if current.len() >= cols {
                        out.push(GridDisplayRow::Entries(std::mem::take(&mut current)));
                    }
                }
            }
        }
        if !current.is_empty() {
            out.push(GridDisplayRow::Entries(current));
        }
        out
    }

    /// Returns the visible entry at `visible_idx`.
    pub fn visible_entry(&self, visible_idx: usize) -> Option<&FileEntry> {
        let entry_idx = *self.filtered_indices.get(visible_idx)?;
        self.entries.get(entry_idx)
    }

    /// Returns all currently selected entries in visible order.
    pub fn selected_entries(&self) -> Vec<&FileEntry> {
        self.selection
            .selected
            .iter()
            .filter_map(|&vis_idx| self.visible_entry(vis_idx))
            .collect()
    }

    /// Returns the primary focused entry (cursor first, otherwise first selected).
    pub fn primary_selected_entry(&self) -> Option<&FileEntry> {
        if let Some(cur) = self.selection.cursor
            && self.selection.contains(cur)
        {
            return self.visible_entry(cur);
        }
        self.selection
            .selected
            .iter()
            .next()
            .and_then(|&idx| self.visible_entry(idx))
    }

    /// Type-ahead search: finds the next visible item whose name starts with `prefix`, ignoring
    /// case and accents.
    /// One letter repeated ("aaa") searches for that letter, so each press cycles through the
    /// names that start with it.
    pub fn find_type_ahead(&self, prefix: &str) -> Option<usize> {
        let mut needle = match_key(prefix);
        if needle.is_empty() || self.filtered_indices.is_empty() {
            return None;
        }
        let mut chars = needle.chars();
        if let Some(first) = chars.next()
            && chars.all(|c| c == first)
        {
            needle = first.to_string();
        }
        // A first letter moves on from the current item; a longer prefix keeps it while it
        // still matches.
        let skip_current = usize::from(needle.chars().count() == 1);
        let start = self
            .selection
            .cursor
            .map(|c| (c + skip_current) % self.filtered_indices.len())
            .unwrap_or(0);

        for offset in 0..self.filtered_indices.len() {
            let vis_idx = (start + offset) % self.filtered_indices.len();
            if let Some(entry) = self.visible_entry(vis_idx)
                && match_key(&entry.name).starts_with(&needle)
            {
                return Some(vis_idx);
            }
        }
        None
    }
}

/// A top-level browser tab: one explorer pane.
#[derive(Debug, Clone)]
pub struct TabModel {
    pub id: Uuid,
    pub pane: PaneModel,
}

impl TabModel {
    pub fn new(location: Location, view_mode: ViewMode, show_hidden: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            pane: PaneModel::new(location, view_mode, show_hidden),
        }
    }

    pub fn title(&self) -> String {
        self.pane.location.tab_title()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn focus_moves_leave_the_selection_and_ctrl_space_toggles_the_cursor_item() {
        let mut sel = SelectionSet::default();
        sel.select_only(1);
        assert_eq!(sel.move_focus(2, 5), Some(3));
        assert_eq!(sel.toggle_at_cursor(), Some(3));
        assert_eq!(sel.move_focus(1, 5), Some(4));
        assert_eq!(sel.move_focus(1, 5), Some(4), "stops at the last item");
        assert_eq!(sel.selected, BTreeSet::from([1, 3]));
        assert_eq!(sel.toggle_at_cursor(), Some(4));
        assert_eq!(sel.move_focus(-3, 5), Some(1));
        assert_eq!(sel.toggle_at_cursor(), Some(1));
        assert_eq!(sel.selected, BTreeSet::from([3, 4]));
        // Shift after a focus move extends from the focused item.
        sel.move_cursor(1, 5, true);
        assert_eq!(sel.selected, BTreeSet::from([1, 2]));

        let mut empty = SelectionSet::default();
        assert_eq!(empty.toggle_at_cursor(), None);
        assert_eq!(empty.move_focus(1, 0), None);
        assert_eq!(
            empty.move_focus(-1, 3),
            Some(2),
            "no cursor: Up starts at the end"
        );
        assert!(empty.selected.is_empty());
    }

    fn file(name: &str) -> FileEntry {
        FileEntry {
            name: name.into(),
            extension: String::new(),
            location: Location::local(format!("/tmp/sel/{name}")),
            kind: FileKind::Other,
            size: Some(1),
            modified_secs: 0,
            created_secs: 0,
            type_label: "File".into(),
            flags: crate::entry::EntryFlags::empty(),
        }
    }

    fn selected_names(pane: &PaneModel) -> Vec<&str> {
        pane.selected_entries()
            .iter()
            .map(|e| e.name.as_str())
            .collect()
    }

    #[test]
    fn the_selection_stays_on_its_file_when_the_list_around_it_changes() {
        let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
        pane.show_hidden = true;
        pane.set_entries(["b", ".hidden", "c", "d"].map(file).to_vec());
        pane.selection.select_only(2); // .hidden, b, [c], d
        assert_eq!(selected_names(&pane), ["c"]);

        pane.show_hidden = false;
        pane.rebuild_filter();
        assert_eq!(selected_names(&pane), ["c"], "hiding a file above it");

        pane.set_entries(["a", "b", "c", "d"].map(file).to_vec());
        assert_eq!(
            selected_names(&pane),
            ["c"],
            "a reload adds a file above it"
        );
        assert_eq!(pane.primary_selected_entry().unwrap().name, "c");

        pane.set_entries(["a", "b", "d"].map(file).to_vec());
        assert_eq!(
            selected_names(&pane),
            ["d"],
            "once it is gone, the item now in its place is selected"
        );

        // The cursor can rest on an item that is not selected (Ctrl-click twice).
        pane.selection.select_only(0);
        pane.selection.toggle(1);
        pane.selection.toggle(1);
        assert_eq!(selected_names(&pane), ["a"]);
        pane.set_entries(["b", "d"].map(file).to_vec());
        assert_eq!(
            selected_names(&pane),
            ["d"],
            "a vanished selection is replaced"
        );
    }

    #[test]
    fn a_gone_cursor_file_moves_the_cursor_to_the_nearest_selected_file() {
        let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
        pane.set_entries(["a", "b", "c", "d", "e", "f"].map(file).to_vec());
        // Shift+Up from e to b: anchor e, cursor b.
        pane.selection.select_only(4);
        pane.selection.select_range(1, false);
        pane.set_entries(["a", "c", "d", "e", "f"].map(file).to_vec());

        assert_eq!(selected_names(&pane), ["c", "d", "e"]);
        let cursor = pane.selection.cursor.and_then(|i| pane.visible_entry(i));
        assert_eq!(
            cursor.map(|e| e.name.as_str()),
            Some("c"),
            "not the last, e"
        );
        let anchor = pane.selection.anchor.and_then(|i| pane.visible_entry(i));
        assert_eq!(anchor.map(|e| e.name.as_str()), Some("e"));
    }

    #[test]
    fn a_gone_cursor_file_prefers_the_nearer_selected_file_above() {
        let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Details, false);
        pane.set_entries(
            ["a", "b", "c", "d", "e", "f", "g", "h", "i"]
                .map(file)
                .to_vec(),
        );
        // Selected d and i, then Ctrl-click e: the cursor rests on e.
        pane.selection.select_only(3);
        pane.selection.toggle(8);
        pane.selection.toggle(4);
        pane.set_entries(["a", "b", "c", "d", "f", "g", "h", "i"].map(file).to_vec());
        let cursor = pane.selection.cursor.and_then(|i| pane.visible_entry(i));
        assert_eq!(
            cursor.map(|e| e.name.as_str()),
            Some("d"),
            "not i, further below"
        );
    }

    #[test]
    fn columns_select_the_first_entry_again_after_a_filter_that_matched_nothing() {
        let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Columns, false);
        pane.set_entries(["a", "b"].map(file).to_vec());
        pane.quick_filter = "zz".into();
        pane.rebuild_filter();
        assert!(pane.selection.is_empty());
        pane.quick_filter.clear();
        pane.rebuild_filter();
        assert_eq!(selected_names(&pane), ["a"]);
    }

    #[test]
    fn grid_rows_keep_the_column_and_skip_group_headers() {
        let mut pane = PaneModel::new(Location::local("/tmp/sel"), ViewMode::Grid, false);
        let mut entries = ["a", "b", "c", "d", "e"].map(file).to_vec();
        entries.push(FileEntry {
            kind: FileKind::Folder,
            ..file("dir")
        });
        pane.set_entries(entries);
        pane.set_group_by(GroupBy::Type);
        // Folders: [dir] / Files: [a b c] [d e]
        let name = |pane: &PaneModel, i: Option<usize>| {
            i.and_then(|i| pane.visible_entry(i))
                .map(|e| e.name.clone())
        };
        assert_eq!(
            name(&pane, pane.grid_rows_from_cursor(1, 3)),
            Some("dir".into()),
            "no cursor"
        );
        pane.selection.select_only(pane.filtered_indices.len() - 1); // e
        assert_eq!(
            name(&pane, pane.grid_rows_from_cursor(-1, 3)),
            Some("b".into())
        );
        assert_eq!(
            name(&pane, pane.grid_rows_from_cursor(-2, 3)),
            Some("dir".into()),
            "shorter row"
        );
        assert_eq!(
            name(&pane, pane.grid_rows_from_cursor(15, 3)),
            Some("e".into()),
            "clamped"
        );
    }

    #[test]
    fn date_groups_follow_local_calendar_days() {
        // SAFETY: the only test in this crate that reads or writes TZ.
        unsafe { std::env::set_var("TZ", "America/Chicago") };
        let modified = |secs: i64| FileEntry {
            name: "f".into(),
            extension: String::new(),
            location: Location::local("/tmp/f"),
            kind: FileKind::Other,
            size: Some(1),
            modified_secs: secs,
            created_secs: 0,
            type_label: "File".into(),
            flags: crate::entry::EntryFlags::empty(),
        };
        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let label = |secs| entry_group_bucket(&modified(secs), GroupBy::DateModified, today).1;
        // 2026-12-09 00:30 CST: minutes into today.
        assert_eq!(label(1_796_797_800), "Today");
        // 2026-12-08 23:30 CST: one hour earlier, but yesterday (a rolling 24 h window said Today).
        assert_eq!(label(1_796_794_200), "Yesterday");
        // 2026-12-03 12:00 CST: six calendar days back.
        assert_eq!(label(1_796_320_800), "This Week");
        // 2026-12-02 12:00 CST: seven calendar days back.
        assert_eq!(label(1_796_234_400), "This Month");
    }

    #[test]
    fn selection_set_handles_single_toggle_range_and_arrows() {
        let mut sel = SelectionSet::default();
        sel.select_only(1);
        assert_eq!(sel.len(), 1);
        assert!(sel.contains(1));

        sel.select_range(4, false);
        assert_eq!(
            sel.selected.iter().copied().collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );

        sel.toggle(2);
        assert!(!sel.contains(2));
        assert_eq!(sel.len(), 3);

        sel.move_cursor(1, 5, false);
        assert_eq!(sel.selected.iter().copied().collect::<Vec<_>>(), vec![3]);

        // Ctrl+Shift+Down from index 3 selects 3..=7 (anchor stays at 3).
        assert_eq!(sel.select_to_boundary(true, 8, true), Some(7));
        assert_eq!(
            sel.selected.iter().copied().collect::<Vec<_>>(),
            vec![3, 4, 5, 6, 7]
        );
        assert_eq!(sel.anchor, Some(3));
        assert_eq!(sel.cursor, Some(7));

        // Flipping immediately to Ctrl+Shift+Up selects 0..=3 around the same anchor.
        assert_eq!(sel.select_to_boundary(false, 8, true), Some(0));
        assert_eq!(
            sel.selected.iter().copied().collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        assert_eq!(sel.anchor, Some(3));
        assert_eq!(sel.cursor, Some(0));
    }

    #[test]
    fn pane_history_works() {
        let mut tab = TabModel::new(Location::Trash, ViewMode::Details, false);

        assert!(tab.pane.navigate_to(Location::local("/data/Projects")));
        assert!(tab.pane.can_go_back());
        assert_eq!(tab.pane.go_back(), Some(Location::Trash));
        assert!(tab.pane.can_go_forward());
        assert_eq!(
            tab.pane.go_forward(),
            Some(Location::local("/data/Projects"))
        );
    }

    #[test]
    fn type_ahead_and_filter_ignore_case_and_accents() {
        use crate::entry::EntryFlags;
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_entries(
            ["Zoo", "Étés", "été"]
                .map(|name| FileEntry {
                    name: name.into(),
                    extension: String::new(),
                    location: Location::local(format!("/data/{name}")),
                    size: None,
                    modified_secs: 0,
                    created_secs: 0,
                    flags: EntryFlags::IS_DIR,
                    kind: FileKind::Folder,
                    type_label: "Folder".into(),
                })
                .to_vec(),
        );
        let hit = pane.find_type_ahead("éT").unwrap();
        assert!(
            pane.visible_entry(hit)
                .unwrap()
                .name
                .to_lowercase()
                .starts_with("ét")
        );
        let hit = pane.find_type_ahead("et").unwrap();
        assert_ne!(pane.visible_entry(hit).unwrap().name, "Zoo");
        pane.quick_filter = "ÉTÉ".into();
        pane.rebuild_filter();
        assert_eq!(pane.filtered_indices.len(), 2);
        pane.quick_filter = "ete".into();
        pane.rebuild_filter();
        assert_eq!(pane.filtered_indices.len(), 2, "no accents typed");
    }

    #[test]
    fn columns_navigation_restores_child_and_moves_cursor() {
        use crate::entry::EntryFlags;
        let parent = std::env::temp_dir().join("columns-navigation");
        let child = parent.join("beta");
        let mut pane = PaneModel::new(Location::local(&child), ViewMode::Columns, false);
        assert_eq!(pane.go_up(), Some(Location::local(&parent)));
        let entries = ["alpha", "beta", "gamma"].map(|name| FileEntry {
            name: name.into(),
            extension: String::new(),
            location: Location::local(parent.join(name)),
            size: None,
            modified_secs: 0,
            created_secs: 0,
            flags: EntryFlags::IS_DIR,
            kind: FileKind::Folder,
            type_label: "Folder".into(),
        });
        pane.set_entries(entries.to_vec());
        assert_eq!(
            pane.primary_selected_entry().unwrap().location,
            Location::local(&child)
        );
        assert_eq!(pane.find_type_ahead("GA"), Some(2));
        assert_eq!(pane.selection.move_cursor(15, 3, false), Some(2));
        assert_eq!(pane.selection.move_cursor(-15, 3, true), Some(0));
        assert_eq!(pane.selection.len(), 3);
        assert!(pane.navigate_to(Location::local(&child)));
        pane.set_entries(vec![FileEntry {
            name: "readme.txt".into(),
            location: Location::local(child.join("readme.txt")),
            flags: EntryFlags::empty(),
            kind: FileKind::Document,
            ..entries[0].clone()
        }]);
        assert_eq!(pane.primary_selected_entry().unwrap().name, "readme.txt");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn clear_listing_drops_details_rows_and_selection() {
        let dir = std::env::temp_dir().join("clear-listing");
        let mut pane = PaneModel::new(Location::local(&dir), ViewMode::Details, false);
        pane.set_presorted_entries(vec![FileEntry {
            name: "a.txt".into(),
            extension: "txt".into(),
            location: Location::local(dir.join("a.txt")),
            size: Some(5),
            modified_secs: 0,
            created_secs: 0,
            flags: crate::entry::EntryFlags::empty(),
            kind: FileKind::Document,
            type_label: "Text".into(),
        }]);
        pane.selection.select_only(0);
        pane.recompute_selection_bytes();
        assert!(!pane.details_rows.is_empty());

        pane.clear_listing(Some("Permission denied".into()));

        assert!(pane.details_rows.is_empty());
        assert!(pane.filtered_indices.is_empty());
        assert!(pane.primary_selected_entry().is_none());
        assert_eq!(pane.selected_bytes, 0);
        assert_eq!(pane.error.as_deref(), Some("Permission denied"));
    }

    #[test]
    fn go_up_selects_the_exact_case_child_in_every_view() {
        let parent = std::env::temp_dir().join("columns-navigation");
        for mode in [
            ViewMode::Columns,
            ViewMode::Details,
            ViewMode::Compact,
            ViewMode::Grid,
        ] {
            let mut pane = PaneModel::new(Location::local(parent.join("beta")), mode, false);
            assert_eq!(pane.go_up(), Some(Location::local(&parent)));
            pane.set_presorted_entries(
                ["Beta", "beta"]
                    .map(|name| FileEntry {
                        name: name.into(),
                        extension: String::new(),
                        location: Location::local(parent.join(name)),
                        size: None,
                        modified_secs: 0,
                        created_secs: 0,
                        flags: crate::entry::EntryFlags::IS_DIR,
                        kind: FileKind::Folder,
                        type_label: "Folder".into(),
                    })
                    .to_vec(),
            );
            assert_eq!(
                pane.primary_selected_entry().unwrap().name,
                "beta",
                "{mode:?}"
            );
        }
    }

    fn folders(parent: &Location, names: &[&str]) -> Vec<FileEntry> {
        names
            .iter()
            .map(|name| FileEntry {
                name: (*name).into(),
                extension: String::new(),
                location: parent.clone(),
                size: None,
                modified_secs: 0,
                created_secs: 0,
                flags: crate::entry::EntryFlags::IS_DIR,
                kind: FileKind::Folder,
                type_label: "Folder".into(),
            })
            .collect()
    }

    #[test]
    fn go_up_inside_an_archive_selects_where_it_came_from() {
        let archive = |inner: &str| Location::Archive {
            archive_path: "/data/pack.zip".into(),
            inner_path: inner.into(),
        };
        let mut pane = PaneModel::new(archive("docs/img"), ViewMode::Details, false);
        assert_eq!(pane.go_up(), Some(archive("docs")));
        pane.set_presorted_entries(folders(&archive("docs"), &["css", "img"]));
        assert_eq!(pane.primary_selected_entry().unwrap().name, "img");

        // From the archive root, Up selects the archive file in its folder.
        let mut pane = PaneModel::new(archive(""), ViewMode::Details, false);
        let data = Location::local("/data");
        assert_eq!(pane.go_up(), Some(data.clone()));
        pane.set_presorted_entries(folders(&data, &["other.zip", "pack.zip"]));
        assert_eq!(pane.primary_selected_entry().unwrap().name, "pack.zip");
    }

    #[test]
    fn a_name_to_select_does_not_outlive_its_folder() {
        let parent = Location::local("/data/parent");
        // Up sets a name; the load fails, then a later folder lists the same name.
        let mut pane = PaneModel::new(
            Location::local("/data/parent/beta"),
            ViewMode::Details,
            false,
        );
        pane.go_up();
        pane.clear_listing(Some("Permission denied".into()));
        pane.set_presorted_entries(folders(&parent, &["alpha", "beta"]));
        assert!(pane.primary_selected_entry().is_none());

        // Up, then on to another folder before the listing arrives.
        let mut pane = PaneModel::new(
            Location::local("/data/parent/beta"),
            ViewMode::Details,
            false,
        );
        pane.go_up();
        pane.navigate_to(Location::local("/data/other"));
        pane.set_presorted_entries(folders(&Location::local("/data/other"), &["beta"]));
        assert!(pane.primary_selected_entry().is_none());

        // Back to the parent sets "beta"; Forward into beta before that listing arrives.
        let beta = Location::local("/data/parent/beta");
        let mut pane = PaneModel::new(parent.clone(), ViewMode::Details, false);
        pane.navigate_to(beta.clone());
        pane.go_back();
        pane.go_forward();
        pane.set_presorted_entries(folders(&beta, &["beta"]));
        assert!(pane.primary_selected_entry().is_none());
    }

    #[test]
    fn handles_100k_entries_sort_filter_and_select_all_fast() {
        use crate::entry::{EntryFlags, FileKind, SortColumn};

        let mut pane = PaneModel::new(Location::local("/data/BigDir"), ViewMode::Details, true);
        let entries: Vec<FileEntry> = (0..100_000usize)
            .map(|i| FileEntry {
                name: format!("asset_{:06}.png", 99_999 - i),
                extension: "png".to_string(),
                location: Location::Local(std::path::PathBuf::from(format!(
                    "/data/BigDir/asset_{:06}.png",
                    99_999 - i
                ))),
                size: Some((i as u64 + 1) * 64),
                modified_secs: 1_700_000_000 + i as i64,
                created_secs: 1_700_000_000 + i as i64,
                flags: EntryFlags::empty(),
                kind: FileKind::Image,
                type_label: "PNG Image".to_string(),
            })
            .collect();

        pane.set_entries(entries);
        assert_eq!(pane.filtered_indices.len(), 100_000);
        assert_eq!(pane.visible_entry(0).unwrap().name, "asset_000000.png");

        pane.selection.select_all(pane.filtered_indices.len());
        pane.recompute_selection_bytes();
        assert_eq!(pane.selection.len(), 100_000);
        assert!(pane.selected_bytes > 0);

        // Resort by Type and Size while all 100k items are selected (must stay O(N log N), not O(N^2)).
        pane.sort.toggle_column(SortColumn::Type);
        pane.resort();
        assert_eq!(pane.selection.len(), 100_000);

        pane.sort.toggle_column(SortColumn::Size);
        pane.resort();
        assert_eq!(pane.visible_entry(0).unwrap().name, "asset_000000.png");

        // Quick filter and type-ahead over 100k names.
        pane.quick_filter = "054321".to_string();
        pane.rebuild_filter();
        assert_eq!(pane.filtered_indices.len(), 1);
        assert_eq!(pane.find_type_ahead("asset_054321"), Some(0));
    }

    #[test]
    fn groups_entries_by_type_and_date_modified_preserving_order() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let mut pane = PaneModel::new(Location::local("/tmp"), ViewMode::Details, true);
        pane.set_entries(vec![
            FileEntry {
                name: "old.rs".into(),
                extension: "rs".into(),
                location: Location::local("/tmp/old.rs"),
                kind: FileKind::Code,
                size: Some(100),
                modified_secs: now - 400 * 86_400,
                created_secs: 0,
                type_label: "Rust Source".into(),
                flags: crate::entry::EntryFlags::empty(),
            },
            FileEntry {
                name: "photo.png".into(),
                extension: "png".into(),
                location: Location::local("/tmp/photo.png"),
                kind: FileKind::Image,
                size: Some(500),
                modified_secs: now - 120,
                created_secs: 0,
                type_label: "PNG Image".into(),
                flags: crate::entry::EntryFlags::empty(),
            },
            FileEntry {
                name: "docs".into(),
                extension: String::new(),
                location: Location::local("/tmp/docs"),
                kind: FileKind::Folder,
                size: None,
                modified_secs: now - 3 * 86_400,
                created_secs: 0,
                type_label: "File Folder".into(),
                flags: crate::entry::EntryFlags::IS_DIR,
            },
        ]);

        pane.set_group_by(GroupBy::Type);
        assert_eq!(
            pane.details_rows,
            vec![
                DetailsDisplayRow::GroupHeader {
                    label: "Folders",
                    count: 1
                },
                DetailsDisplayRow::Entry(0),
                DetailsDisplayRow::GroupHeader {
                    label: "Images",
                    count: 1
                },
                DetailsDisplayRow::Entry(1),
                DetailsDisplayRow::GroupHeader {
                    label: "Code",
                    count: 1
                },
                DetailsDisplayRow::Entry(2),
            ]
        );
        assert_eq!(pane.visible_entry(0).unwrap().name, "docs");
        assert_eq!(pane.visible_entry(1).unwrap().name, "photo.png");
        assert_eq!(pane.visible_entry(2).unwrap().name, "old.rs");

        // Rows of `old.rs` (entry 2) count the three group headers above it.
        assert_eq!(pane.list_row_of(ViewMode::Details, 2, 4), 5);
        assert_eq!(pane.list_row_of(ViewMode::Grid, 2, 4), 5);
        assert_eq!(pane.list_row_of(ViewMode::Compact, 2, 4), 5);
        assert_eq!(pane.list_row_of(ViewMode::Columns, 2, 4), 2);

        pane.set_group_by(GroupBy::DateModified);
        assert_eq!(pane.visible_entry(0).unwrap().name, "photo.png");
        assert_eq!(pane.visible_entry(1).unwrap().name, "docs");
        assert_eq!(pane.visible_entry(2).unwrap().name, "old.rs");
        assert!(matches!(
            pane.details_rows[0],
            DetailsDisplayRow::GroupHeader {
                label: "Today",
                count: 1
            }
        ));

        // Columns shows no groups: the name sort, no header rows.
        pane.view_mode = ViewMode::Columns;
        pane.rebuild_filter();
        assert_eq!(pane.visible_entry(0).unwrap().name, "docs");
        assert_eq!(pane.visible_entry(1).unwrap().name, "old.rs");
        assert!(
            pane.details_rows
                .iter()
                .all(|row| matches!(row, DetailsDisplayRow::Entry(_)))
        );
    }

    #[test]
    fn a_longer_type_ahead_prefix_keeps_the_item_that_still_matches() {
        use crate::entry::EntryFlags;
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_entries(
            ["apple", "apricot", "avocado"]
                .map(|name| FileEntry {
                    name: name.into(),
                    extension: String::new(),
                    location: Location::local(format!("/data/{name}")),
                    size: Some(1),
                    modified_secs: 0,
                    created_secs: 0,
                    flags: EntryFlags::empty(),
                    kind: FileKind::Other,
                    type_label: "File".into(),
                })
                .to_vec(),
        );
        pane.selection.select_only(0);
        // A first letter moves on to the next match; each further letter stays while it matches.
        let hit = pane.find_type_ahead("a").unwrap();
        assert_eq!(hit, 1);
        pane.selection.select_only(hit);
        assert_eq!(pane.find_type_ahead("ap"), Some(1));
        assert_eq!(pane.find_type_ahead("app"), Some(0));
    }

    #[test]
    fn repeating_one_type_ahead_letter_cycles_through_the_names_starting_with_it() {
        use crate::entry::EntryFlags;
        let mut pane = PaneModel::new(Location::local("/data"), ViewMode::Details, false);
        pane.set_entries(
            ["apple", "banana", "apricot", "avocado"]
                .map(|name| FileEntry {
                    name: name.into(),
                    extension: String::new(),
                    location: Location::local(format!("/data/{name}")),
                    size: Some(1),
                    modified_secs: 0,
                    created_secs: 0,
                    flags: EntryFlags::empty(),
                    kind: FileKind::Other,
                    type_label: "File".into(),
                })
                .to_vec(),
        );
        let name = |pane: &PaneModel, idx: usize| pane.visible_entry(idx).unwrap().name.clone();
        pane.selection.select_only(0);
        let mut visited = Vec::new();
        for typed in ["a", "aa", "aA", "aaaa"] {
            let hit = pane.find_type_ahead(typed).unwrap();
            visited.push(name(&pane, hit));
            pane.selection.select_only(hit);
        }
        assert_eq!(visited, ["apricot", "avocado", "apple", "apricot"]);
    }
}
