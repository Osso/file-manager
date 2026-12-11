use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use jiff::ZonedDateTime;

use uuid::Uuid;

use crate::config_toml::GroupBy;
use crate::entry::{FileEntry, FileKind, SortColumn, SortSpec, ViewMode, match_key};
use crate::location::Location;

mod selection;

pub use selection::SelectionSet;

/// Sorts `filtered` (positions in `entries`) into `group_by` groups, keeping the order within a
/// group, and returns the rows: each group's header, then its entries. Date groups run oldest
/// first when the Modified sort is ascending; see `date_groups_reversed`.
fn grouped_rows(
    entries: &[FileEntry],
    filtered: &mut [usize],
    group_by: GroupBy,
    sort: SortSpec,
    now: &ZonedDateTime,
) -> Vec<DetailsDisplayRow> {
    let bucket = |idx: usize| entry_group_bucket(&entries[idx], group_by, now);
    if date_groups_reversed(group_by, sort) {
        filtered.sort_by_key(|&idx| std::cmp::Reverse(bucket(idx).0));
    } else {
        filtered.sort_by_key(|&idx| bucket(idx).0);
    }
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

/// Whether date groups run oldest first: only an ascending Modified sort reverses them.
/// Descending Modified and every other column keep the newest-first group order.
fn date_groups_reversed(group_by: GroupBy, sort: SortSpec) -> bool {
    group_by == GroupBy::DateModified && sort.column == SortColumn::Modified && !sort.descending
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
/// count calendar days back from `now`, in its time zone.
pub fn entry_group_bucket(
    entry: &FileEntry,
    group_by: GroupBy,
    now: &ZonedDateTime,
) -> (u8, &'static str) {
    match group_by {
        GroupBy::None => (0, ""),
        GroupBy::Type => type_group(entry.kind),
        GroupBy::DateModified => date_group(calendar_days_before(now, entry.modified_secs)),
    }
}

/// Calendar days from the day `unix_secs` falls on to `now`'s day, in `now`'s time zone
/// (negative for a later day); `i64::MAX` for a time out of range.
fn calendar_days_before(now: &ZonedDateTime, unix_secs: i64) -> i64 {
    jiff::Timestamp::from_second(unix_secs)
        .and_then(|t| now.date().since(now.time_zone().to_datetime(t).date()))
        .map_or(i64::MAX, |span| i64::from(span.get_days()))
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

/// The picker's file-type test on an entry, installed by the app from the active filter and
/// the platform MIME database (which `core` does not depend on).
#[derive(Clone)]
pub struct PickerEntryFilter(Arc<dyn Fn(&FileEntry) -> bool + Send + Sync>);

impl PickerEntryFilter {
    pub fn new(shown: impl Fn(&FileEntry) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(shown))
    }

    pub fn accepts(&self, entry: &FileEntry) -> bool {
        (self.0)(entry)
    }
}

impl std::fmt::Debug for PickerEntryFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PickerEntryFilter(..)")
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
    /// The entries are not this location's yet: set when the location changes, cleared when
    /// its listing arrives. A reload of the same location keeps it clear, so the entries
    /// shown (this folder's) stay usable while the new listing is read.
    pub loading: bool,
    pub error: Option<String>,
    /// What the listing left out, appended to the item count (search: "1000 items of 2345
    /// matches  •  3 folders could not be read").
    pub listing_note: Option<String>,
    pub load_generation: u64,
    /// Names to select once the current folder load finishes, the cursor on the first listed.
    pub pending_select_names: Vec<String>,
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
            entry_filter: None,
            entries: Vec::new(),
            filtered_indices: Vec::new(),
            details_rows: Vec::new(),
            selection: SelectionSet::default(),
            selected_bytes: 0,
            loading: true,
            error: None,
            listing_note: None,
            load_generation: 0,
            pending_select_names: Vec::new(),
            preselects: true,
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
        self.pending_select_names.clear();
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
        self.loading = true;
        self.error = None;
        // A name to select belongs to the folder it was set for.
        self.pending_select_names.clear();
        self.clear_entries_if_search_target();
        true
    }

    /// Moves to `parent` because the shown folder is gone. Not a navigation of the user's:
    /// Back would lead to the deleted folder, so it is not kept in the history.
    pub fn leave_deleted_folder(&mut self, parent: Location) -> bool {
        let moved = self.navigate_to(parent);
        if moved {
            self.history_back.pop();
            // Opened from the parent itself: Back would stay where it is.
            if self.history_back.last() == Some(&self.location) {
                self.history_back.pop();
            }
        }
        moved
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
        self.loading = true;
        self.error = None;
        self.pending_select_names = child_name.filter(|_| self.preselects).into_iter().collect();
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
        self.loading = true;
        self.error = None;
        self.pending_select_names.clear();
        self.clear_entries_if_search_target();
        Some(next)
    }

    pub fn go_up(&mut self) -> Option<Location> {
        let parent = self.location.parent()?;
        let previous_name = name_in_parent(&self.location);
        if self.navigate_to(parent.clone()) {
            self.pending_select_names = previous_name
                .filter(|_| self.preselects)
                .into_iter()
                .collect();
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

        // A new or renamed item that is not listed (hidden, or the filter leaves it out) leaves
        // nothing selected here: no other item stands in for it. Columns view then selects the
        // first entry, as in any folder without a selection, for its preview column.
        let names = std::mem::take(&mut self.pending_select_names);
        if !names.is_empty() && self.select_names(&names).is_none() {
            self.selection.clear();
            self.select_first_column_entry();
            self.recompute_selection_bytes();
        }
    }

    /// Selects only the listed entries with one of `names`, the cursor on the first; returns
    /// its visible index, or `None` (and changes nothing) when none of them is listed.
    pub fn select_names(&mut self, names: &[String]) -> Option<usize> {
        let wanted: HashSet<&str> = names.iter().map(String::as_str).collect();
        let listed: BTreeSet<usize> = self
            .filtered_indices
            .iter()
            .enumerate()
            .filter(|&(_, &idx)| wanted.contains(self.entries[idx].name.as_str()))
            .map(|(visible_idx, _)| visible_idx)
            .collect();
        let first = *listed.first()?;
        self.selection.select_only(first);
        self.selection.selected = listed;
        self.recompute_selection_bytes();
        Some(first)
    }

    /// Gives the columns preview a cursor when the listed folder has entries but no selection
    /// (a new folder, a filter cleared after it matched nothing).
    pub fn select_first_column_entry(&mut self) {
        if self.preselects
            && self.view_mode.for_location(&self.location) == ViewMode::Columns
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
            let old = saved.cursor_index.unwrap_or(usize::MAX);
            self.selection.cursor =
                find(&saved.cursor).or_else(|| nearest_selected(&self.selection.selected, old));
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

    /// Positions in `entries` of the items shown: hidden ones only with `show_hidden`,
    /// only names containing the quick filter, and (in a picker) only files the picker's
    /// filter accepts — judged on the entry's MIME type as the platform crate derives it
    /// from the name.
    fn visible_indices(&self) -> Vec<usize> {
        let needle = match_key(self.quick_filter.trim());
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.show_hidden || !entry.is_hidden())
            .filter(|(_, entry)| passes_quick_filter(&needle, &entry.name))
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
        let needle = match_key(self.quick_filter.trim());
        (!passes_quick_filter(&needle, name)).then_some("the filter leaves it out")
    }

    /// Whether `entry` passes the picker's type filter: folders always (navigation), and
    /// anything when none is installed.
    fn picker_accepts(&self, entry: &FileEntry) -> bool {
        if entry.is_dir() {
            return true;
        }
        match &self.entry_filter {
            Some(filter) => filter.accepts(entry),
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

/// Whether `name` contains the quick filter's `needle` (a [`match_key`]); an empty needle
/// lets every name through.
fn passes_quick_filter(needle: &str, name: &str) -> bool {
    needle.is_empty() || match_key(name).contains(needle)
}

#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod group_order_tests;
#[cfg(test)]
mod tests;
