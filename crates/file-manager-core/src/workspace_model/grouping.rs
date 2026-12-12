//! Grouped listings: the Group by Type and Group by Date Modified buckets and the rows they
//! give.

use std::collections::BTreeMap;

use jiff::ZonedDateTime;

use super::DetailsDisplayRow;
use crate::config_toml::GroupBy;
use crate::entry::{FileEntry, FileKind, SortColumn, SortSpec};

const UNKNOWN_DATE: u8 = 6;

/// Sorts `filtered` (positions in `entries`) into `group_by` groups, keeping the order within a
/// group, and returns the rows: each group's header, then its entries. Date groups run oldest
/// first when the Modified sort is ascending; see `date_groups_reversed`.
pub(super) fn grouped_rows(
    entries: &[FileEntry],
    filtered: &mut [usize],
    group_by: GroupBy,
    sort: SortSpec,
    now: &ZonedDateTime,
) -> Vec<DetailsDisplayRow> {
    // Convert each timestamp to its local date once, not on every sort comparison.
    let oldest_first = date_groups_reversed(group_by, sort);
    let mut groups = BTreeMap::new();
    for &idx in filtered.iter() {
        let (mut order, label) = entry_group_bucket(&entries[idx], group_by, now);
        if oldest_first && order != UNKNOWN_DATE {
            order = UNKNOWN_DATE - 1 - order;
        }
        let (_, group) = groups.entry(order).or_insert_with(|| (label, Vec::new()));
        group.push(idx);
    }
    let mut rows = Vec::with_capacity(filtered.len() + groups.len());
    let mut start = 0;
    for (label, group) in groups.into_values() {
        let count = group.len();
        let end = start + count;
        filtered[start..end].copy_from_slice(&group);
        rows.push(DetailsDisplayRow::GroupHeader { label, count });
        rows.extend((start..end).map(DetailsDisplayRow::Entry));
        start = end;
    }
    rows
}

/// Whether date groups run oldest first: only an ascending Modified sort reverses them.
/// Descending Modified and every other column keep the newest-first group order.
fn date_groups_reversed(group_by: GroupBy, sort: SortSpec) -> bool {
    group_by == GroupBy::DateModified && sort.column == SortColumn::Modified && !sort.descending
}

/// Maps `entry` to `(sort_order, group_label)` for the requested `GroupBy` mode. Date groups
/// count calendar days back from `now`, in its time zone; a file with no date (time 0, shown
/// as "—") or one out of range is in a last "Unknown date" group (user decision 2026-12-11).
pub fn entry_group_bucket(
    entry: &FileEntry,
    group_by: GroupBy,
    now: &ZonedDateTime,
) -> (u8, &'static str) {
    match group_by {
        GroupBy::None => (0, ""),
        GroupBy::Type => type_group(entry.kind),
        GroupBy::DateModified => match calendar_days_before(now, entry.modified_secs) {
            Some(days) if entry.modified_secs != 0 => date_group(days),
            _ => (UNKNOWN_DATE, "Unknown date"),
        },
    }
}

/// How long from `now` to the start of its next day, in its time zone: when the date groups
/// change. `None` at the end of the representable time range.
pub fn time_until_next_day(now: &ZonedDateTime) -> Option<std::time::Duration> {
    let next_day = now.date().tomorrow().ok()?;
    let next = next_day.to_zoned_datetime(now.time_zone().clone()).ok()?;
    std::time::Duration::try_from(now.duration_until(&next)).ok()
}

/// Calendar days from the day `unix_secs` falls on to `now`'s day, in `now`'s time zone
/// (negative for a later day); `None` for a time out of range.
fn calendar_days_before(now: &ZonedDateTime, unix_secs: i64) -> Option<i64> {
    jiff::Timestamp::from_second(unix_secs)
        .and_then(|t| now.date().since(now.time_zone().to_datetime(t).date()))
        .ok()
        .map(|span| i64::from(span.get_days()))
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
