use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use jiff::ZonedDateTime;

use uuid::Uuid;

use crate::config_toml::GroupBy;
use crate::entry::{FileEntry, SortSpec, ViewMode, match_key, write_match_key};
use crate::location::Location;

mod grouping;
mod selection;

use grouping::grouped_rows;
pub use grouping::{entry_group_bucket, time_until_next_day};
pub use selection::SelectionSet;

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

/// The picker's file-type test on a file name, installed by the app from the active filter and
/// the platform MIME database (which `core` does not depend on).
#[derive(Clone)]
pub struct PickerEntryFilter(Arc<dyn Fn(&str) -> bool + Send + Sync>);

impl PickerEntryFilter {
    pub fn new(shown: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(shown))
    }

    /// Whether a file called `name` is shown.
    pub fn accepts(&self, name: &str) -> bool {
        (self.0)(name)
    }
}

impl std::fmt::Debug for PickerEntryFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PickerEntryFilter(..)")
    }
}

/// The files a selection names, kept across a change to the visible list (reload, filter,
/// sort, hidden toggle) so it can be put back on the same files at their new positions.
#[derive(Default)]
struct SavedSelection {
    selected: Vec<Location>,
    anchor: Option<Location>,
    cursor: Option<Location>,
    cursor_index: Option<usize>,
    /// The item just below the last selected one: selected when the selection vanishes.
    after_selected: Option<Location>,
    /// A selection that vanishes is dropped instead (the quick filter hid it): nothing the user
    /// did not pick gets selected.
    drop_vanished: bool,
}

/// Visible item indices and their row numbers, excluding the headers themselves.
struct RowGroup {
    label: &'static str,
    items: std::ops::Range<usize>,
    rows: std::ops::Range<usize>,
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
    /// The picker's file-type filter as a test on entries: an entry is listed only when it
    /// accepts (folders always are, whatever it says). `core` stays ignorant of the filters
    /// and the MIME database; the app installs this from both.
    pub entry_filter: Option<PickerEntryFilter>,
    pub entries: Vec<FileEntry>,
    pub filtered_indices: Vec<usize>,
    pub details_rows: Vec<DetailsDisplayRow>,
    pub selection: SelectionSet,
    /// Cached byte total of selected entries so status-bar rendering stays O(1) on 100k+ items.
    pub selected_bytes: u64,
    /// The total is a lower bound if any selected size is partial or unknown.
    pub selected_size_partial: bool,
    /// The entries are not this location's yet: set when the location changes, cleared when
    /// its listing arrives. A reload of the same location keeps it clear, so the entries
    /// shown (this folder's) stay usable while the new listing is read.
    pub loading: bool,
    pub error: Option<String>,
    /// What the listing left out, appended to the item count (search: "1000 items of 2345
    /// matches  •  3 folders not fully searched").
    pub listing_note: Option<String>,
    pub load_generation: u64,
    /// Items to select after loading. Search can list equal names from different folders.
    pub pending_selection: HashSet<Location>,
    /// Whether the pane selects on its own: the first entry in Columns, the folder left by Up
    /// or Back. Off in a folder picker, which returns only a folder the user picked (user
    /// decision 2026-12-11).
    pub preselects: bool,
}

/// The selected position nearest `old`; the one above wins a tie.
fn nearest_selected(selected: &BTreeSet<usize>, old: usize) -> Option<usize> {
    let after = selected.range(old..).next();
    let before = selected.range(..old).next_back();
    match (before, after) {
        (Some(&b), Some(&a)) => Some(if old - b <= a - old { b } else { a }),
        (b, a) => b.or(a).copied(),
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
            entry_filter: None,
            entries: Vec::new(),
            filtered_indices: Vec::new(),
            details_rows: Vec::new(),
            selection: SelectionSet::default(),
            selected_bytes: 0,
            selected_size_partial: false,
            loading: true,
            error: None,
            listing_note: None,
            load_generation: 0,
            pending_selection: HashSet::new(),
            preselects: true,
        }
    }

    /// Empties the listing and selection and stops loading, e.g. after a load error or for a
    /// view without entries.
    pub fn clear_listing(&mut self, error: Option<String>) {
        self.entries.clear();
        self.filtered_indices.clear();
        self.details_rows.clear();
        self.clear_selection();
        self.loading = false;
        self.error = error;
        self.listing_note = None;
        self.pending_selection.clear();
    }

    /// Commands such as Bulk Rename can act on every listed item, even without a selection.
    fn start_location_load(&mut self) {
        self.clear_listing(None);
        self.quick_filter.clear();
        self.loading = true;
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
        self.start_location_load();
        true
    }

    /// Moves to `parent` because the shown folder is gone. Not a navigation of the user's:
    /// Back would lead to the deleted folder, so it is not kept in the history.
    pub fn leave_deleted_folder(&mut self, parent: Location) -> bool {
        if self.location == parent {
            return false;
        }
        if self.history_back.last() == Some(&parent) {
            self.history_back.pop();
        }
        self.location = parent;
        self.history_forward.clear();
        self.start_location_load();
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
        self.start_location_load();
        // In the parent folder, highlight the child we just left.
        if self.preselects && cur.parent().as_ref() == Some(&prev) {
            self.pending_selection.extend(cur.item_in_parent());
        }
        self.history_forward.push(cur);
        Some(prev)
    }

    pub fn go_forward(&mut self) -> Option<Location> {
        let next = self.history_forward.pop()?;
        let cur = std::mem::replace(&mut self.location, next.clone());
        self.history_back.push(cur);
        self.start_location_load();
        Some(next)
    }

    pub fn go_up(&mut self) -> Option<Location> {
        let parent = self.location.parent()?;
        let previous = self.location.item_in_parent();
        if !self.navigate_to(parent.clone()) {
            return None;
        }
        if self.preselects {
            self.pending_selection.extend(previous);
        }
        Some(parent)
    }

    /// Replaces the raw entries, applies sorting and filtering, and restores pending selection if any.
    pub fn set_entries(&mut self, mut entries: Vec<FileEntry>) {
        crate::entry::sort_entries(&mut entries, self.sort);
        self.set_presorted_entries(entries);
    }

    /// Replaces the raw entries assuming they were already sorted off the UI thread by `self.sort`.
    pub fn set_presorted_entries(&mut self, entries: Vec<FileEntry>) {
        // Only a refresh of the same location can restore a row selection.
        let saved = if self.loading {
            SavedSelection::default()
        } else {
            self.save_selection()
        };
        self.entries = entries;
        self.loading = false;
        self.error = None;
        self.rebuild_filter_keeping(saved);

        // A new or renamed item that is not listed (hidden, or the filter leaves it out) leaves
        // nothing selected here: no other item stands in for it. Columns view then selects the
        // first entry, as in any folder without a selection, for its preview column.
        let pending = std::mem::take(&mut self.pending_selection);
        if !pending.is_empty() && self.select_locations(&pending).is_none() {
            self.clear_selection();
            self.select_first_column_entry();
        }
    }

    /// Carry selected items through a completed rename before refreshing. An outstanding
    /// selection (including one in a deferred tab) is newer than the displayed rows.
    pub fn follow_renames(&mut self, paths: &HashMap<&Path, &Path>) {
        let pending = !self.pending_selection.is_empty();
        if self.loading && !pending {
            return;
        }
        let selected = if pending {
            std::mem::take(&mut self.pending_selection)
        } else {
            self.iter_selected_entries()
                .map(|entry| entry.location.clone())
                .collect()
        };
        let destination = |item: &Location| {
            item.as_local_path()
                .and_then(|path| paths.get(path).copied())
        };
        if pending || selected.iter().any(|item| destination(item).is_some()) {
            self.pending_selection = selected
                .into_iter()
                .map(|item| destination(&item).map(Location::local).unwrap_or(item))
                .collect();
        }
    }

    /// Selects the listed items in `wanted` and returns the first visible match for the cursor.
    /// If none is listed, returns `None` without changing selection.
    pub fn select_locations(&mut self, wanted: &HashSet<Location>) -> Option<usize> {
        let listed: BTreeSet<usize> = self
            .filtered_indices
            .iter()
            .enumerate()
            .filter(|&(_, &idx)| wanted.contains(&self.entries[idx].location))
            .map(|(visible_idx, _)| visible_idx)
            .collect();
        let first = *listed.first()?;
        self.selection.select_only(first);
        self.selection.selected = listed;
        self.recompute_selection_bytes();
        Some(first)
    }

    /// Gives the columns preview a cursor when the listed folder has entries but no selection
    /// (a new folder, a filter cleared after it matched nothing). An active quick filter
    /// only narrows the list: it never auto-selects a match, on a refresh either.
    pub fn select_first_column_entry(&mut self) {
        if self.preselects
            && self.quick_filter.trim().is_empty()
            && self.view_mode.for_location(&self.location) == ViewMode::Columns
            && !self.loading
            && self.selection.is_empty()
            && !self.filtered_indices.is_empty()
        {
            self.selection.select_only(0);
            self.recompute_selection_bytes();
        }
    }

    /// Clears the selection and its cached size total.
    fn clear_selection(&mut self) {
        self.selection.clear();
        self.selected_bytes = 0;
        self.selected_size_partial = false;
    }

    /// Recomputes `selected_bytes` after any selection or folder-size change so UI renders in O(1).
    pub fn recompute_selection_bytes(&mut self) {
        let mut bytes = 0u64;
        let mut partial = false;
        for &vis_idx in &self.selection.selected {
            let Some(entry) = self.visible_entry(vis_idx) else {
                continue;
            };
            partial |= entry.size.is_none() || entry.is_size_partial();
            if let Some(size) = entry.size {
                bytes += size;
            }
        }
        self.selected_bytes = bytes;
        self.selected_size_partial = partial;
    }

    /// Re-sorts existing entries in place and refreshes the filtered view in O(N log N) time.
    pub fn resort(&mut self) {
        let saved = self.save_selection();
        crate::entry::sort_entries(&mut self.entries, self.sort);
        self.rebuild_filter_keeping(saved);
    }

    /// Sets the quick filter. A selection it hides is dropped, not replaced by another file, so
    /// the next Delete or F2 cannot act on a file the user did not pick; the cursor stays.
    pub fn set_quick_filter(&mut self, query: String) {
        let saved = SavedSelection {
            drop_vanished: true,
            ..self.save_selection()
        };
        self.quick_filter = query;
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
                .iter_selected_entries()
                .map(|entry| entry.location.clone())
                .collect(),
            anchor: location_at(self.selection.anchor),
            cursor: location_at(self.selection.cursor),
            cursor_index: self.selection.cursor,
            after_selected: location_at(self.selection.selected.last().map(|last| last + 1)),
            drop_vanished: false,
        }
    }

    /// Puts `saved` back on the same files at their new visible positions. A cursor file that is
    /// gone moves the cursor to the selected file nearest its old position. When none of the
    /// selected files is still visible (deleted, filtered out), the item that was just below
    /// them is selected (user decision 2026-12-11), or, when it is gone too, the item now at
    /// the cursor's old position, so the keyboard carries on from the same place.
    fn restore_selection(&mut self, saved: SavedSelection) {
        let total = self.filtered_indices.len();
        let had_selection = !saved.selected.is_empty();
        if had_selection || saved.cursor.is_some() {
            self.selection = self.remap_selection(&saved);
        } else {
            self.selection.clear();
        }
        let Some(index) = saved.cursor_index.filter(|_| total > 0) else {
            return;
        };
        let index = index.min(total - 1);
        if had_selection && self.selection.is_empty() && !saved.drop_vanished {
            let next = saved
                .after_selected
                .as_ref()
                .and_then(|loc| self.last_visible_position(loc));
            self.selection.select_only(next.unwrap_or(index));
        } else if self.selection.cursor.is_none() {
            self.selection.cursor = Some(index);
        }
    }

    /// Duplicated locations resolve to the last row, as in the multi-selection index.
    fn last_visible_position(&self, location: &Location) -> Option<usize> {
        self.filtered_indices
            .iter()
            .rposition(|&idx| self.entries[idx].location == *location)
    }

    fn remap_selection(&self, saved: &SavedSelection) -> SelectionSet {
        let positions = (saved.selected.len() > 1).then(|| {
            self.filtered_indices
                .iter()
                .enumerate()
                .map(|(row, &idx)| (&self.entries[idx].location, row))
                .collect::<HashMap<_, _>>()
        });
        let find = |loc: &Location| match &positions {
            Some(index) => index.get(loc).copied(),
            None => self.last_visible_position(loc),
        };
        let cursor = saved.cursor.as_ref().and_then(find);
        // A single click usually puts the selection, cursor and anchor on the same file.
        let locate = |loc: &Location| {
            if Some(loc) == saved.cursor.as_ref() {
                cursor
            } else {
                find(loc)
            }
        };
        let selected = saved.selected.iter().filter_map(locate).collect();
        let old = saved.cursor_index.unwrap_or(usize::MAX);
        let cursor = cursor.or_else(|| nearest_selected(&selected, old));
        let anchor = saved.anchor.as_ref().and_then(locate).or(cursor);
        SelectionSet {
            selected,
            cursor,
            anchor,
        }
    }

    /// Positions in `entries` of the items shown: hidden ones only with `show_hidden`,
    /// only names containing the quick filter, and (in a picker) only files the picker's
    /// filter accepts — judged on the entry's MIME type as the platform crate derives it
    /// from the name.
    fn visible_indices(&self) -> Vec<usize> {
        let mut matches = quick_filter_matcher(&self.quick_filter);
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.show_hidden || !entry.is_hidden())
            .filter(|(_, entry)| matches(&entry.name))
            .filter(|(_, entry)| self.picker_accepts(entry))
            .map(|(idx, _)| idx)
            .collect()
    }

    /// Why an item called `name` made or renamed here would not be listed: a dot name with
    /// hidden files off, or a name the quick filter leaves out. `None` when it is listed (the
    /// picker's type filter aside).
    pub fn unlisted_reason(&self, name: &str) -> Option<&'static str> {
        if !self.show_hidden && name.starts_with('.') {
            return Some("hidden files are off");
        }
        let mut matches = quick_filter_matcher(&self.quick_filter);
        (!matches(name)).then_some("the filter leaves it out")
    }

    /// Whether `entry` passes the picker's type filter: folders always (navigation), and
    /// anything when none is installed.
    fn picker_accepts(&self, entry: &FileEntry) -> bool {
        if entry.is_dir() {
            return true;
        }
        match &self.entry_filter {
            Some(filter) => filter.accepts(&entry.name),
            None => true,
        }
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
            grouped_rows(
                &self.entries,
                &mut self.filtered_indices,
                self.group_by,
                self.sort,
                &ZonedDateTime::now(),
            )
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

    /// Index of the list row that shows visible entry `vis_idx` in `view_mode`, with
    /// `grid_cols` tiles per Grid row. Group headers count as rows.
    pub fn list_row_of(&self, view_mode: ViewMode, vis_idx: usize, grid_cols: usize) -> usize {
        let cols = match view_mode {
            ViewMode::Columns => return vis_idx,
            ViewMode::Grid => grid_cols.max(1),
            ViewMode::Details | ViewMode::Compact => 1,
        };
        if !self.has_group_headers() {
            return vis_idx / cols;
        }
        for (index, group) in self.row_groups(cols).enumerate() {
            if group.items.contains(&vis_idx) {
                return index + 1 + group.rows.start + (vis_idx - group.items.start) / cols;
            }
        }
        vis_idx
    }

    /// The visible index `rows` grid rows above (negative) or below the cursor, in the same
    /// column or the last item of a shorter row; the first item (moving down) or the last
    /// (moving up) when there is no cursor. `None` for an empty list. Group headers are not
    /// rows.
    pub fn grid_rows_from_cursor(&self, rows: isize, cols: usize) -> Option<usize> {
        let last = self.filtered_indices.len().checked_sub(1)?;
        let Some(cursor) = self.selection.cursor else {
            return Some(if rows >= 0 { 0 } else { last });
        };
        if cursor > last {
            return None;
        }
        let cols = cols.max(1);
        if !self.has_group_headers() {
            let row = (cursor / cols).saturating_add_signed(rows).min(last / cols);
            return Some((row * cols + cursor % cols).min(last));
        }
        let current = self
            .row_groups(cols)
            .find(|group| group.items.contains(&cursor))?;
        let offset = cursor - current.items.start;
        let row = current.rows.start + offset / cols;
        let target = row.saturating_add_signed(rows);
        let group = self
            .row_groups(cols)
            .take_while(|group| group.rows.start <= target)
            .last()?;
        let target_row = target.min(group.rows.end - 1);
        let start = group.items.start + (target_row - group.rows.start) * cols;
        Some((start + offset % cols).min(group.items.end - 1))
    }

    fn has_group_headers(&self) -> bool {
        matches!(
            self.details_rows.first(),
            Some(DetailsDisplayRow::GroupHeader { .. })
        )
    }

    /// Each header precedes exactly `count` consecutive items. Skip those entries
    /// when locating a cursor, rather than constructing every row in the grid.
    fn row_groups(&self, cols: usize) -> impl Iterator<Item = RowGroup> + '_ {
        let mut remaining = self.details_rows.as_slice();
        let (mut item, mut row) = (0, 0);
        std::iter::from_fn(move || {
            let &DetailsDisplayRow::GroupHeader { label, count } = remaining.first()? else {
                return None;
            };
            let items = item..item + count;
            let rows = row..row + count.div_ceil(cols);
            remaining = &remaining[count + 1..];
            item = items.end;
            row = rows.end;
            Some(RowGroup { label, items, rows })
        })
    }

    /// Compare a previously built grouped Grid with the current layout. Tile rows store
    /// consecutive visible positions, not files, so the first row sets each group's wrap.
    pub fn grouped_grid_matches(&self, mut rows: &[GridDisplayRow], cols: usize) -> bool {
        let cols = cols.max(1);
        if !self.has_group_headers() {
            return rows.is_empty() && self.filtered_indices.is_empty();
        }
        for group in self.row_groups(cols) {
            let [
                GridDisplayRow::GroupHeader { label, count },
                GridDisplayRow::Entries(first),
                ..,
            ] = rows
            else {
                return false;
            };
            if *label != group.label
                || *count != group.items.len()
                || first.len() != (*count).min(cols)
            {
                return false;
            }
            let Some(rest) = rows.get(1 + group.rows.len()..) else {
                return false;
            };
            rows = rest;
        }
        rows.is_empty()
    }

    /// Interleaves group headers and rows of up to `cols` items.
    pub fn build_grid_display_rows(&self, cols: usize) -> Vec<GridDisplayRow> {
        let cols = cols.max(1);
        let tiles = |items: std::ops::Range<usize>| {
            let end = items.end;
            items.step_by(cols).map(move |start| {
                let row_end = start.saturating_add(cols).min(end);
                GridDisplayRow::Entries((start..row_end).collect())
            })
        };
        if !self.has_group_headers() {
            return tiles(0..self.filtered_indices.len()).collect();
        }
        let mut out = Vec::new();
        for group in self.row_groups(cols) {
            out.push(GridDisplayRow::GroupHeader {
                label: group.label,
                count: group.items.len(),
            });
            out.extend(tiles(group.items));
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
        self.iter_selected_entries().collect()
    }

    /// Selected entries in visible order, without collecting them.
    pub fn iter_selected_entries(&self) -> impl Iterator<Item = &FileEntry> {
        self.selection
            .selected
            .iter()
            .filter_map(|&vis_idx| self.visible_entry(vis_idx))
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

/// Fold the filter once and reuse the name buffer for the whole listing.
fn quick_filter_matcher(filter: &str) -> impl FnMut(&str) -> bool {
    let needle = match_key(filter.trim());
    let mut key = String::new();
    move |name| {
        if needle.is_empty() {
            return true;
        }
        write_match_key(name, &mut key);
        key.contains(&needle)
    }
}

#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod grid_tests;
#[cfg(test)]
mod group_order_tests;
#[cfg(test)]
mod rename_tests;
#[cfg(test)]
mod tests;
