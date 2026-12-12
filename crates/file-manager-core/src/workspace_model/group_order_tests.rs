use super::*;
use crate::entry::{FileKind, SortColumn};

fn modified_entry_at(name: &str, modified_secs: i64) -> FileEntry {
    FileEntry {
        name: name.into(),
        extension: String::new(),
        location: Location::local(format!("/tmp/{name}")),
        kind: FileKind::Other,
        size: Some(1),
        modified_secs,
        created_secs: 0,
        type_label: "File".into(),
        flags: crate::entry::EntryFlags::empty(),
        preview_stamp: Default::default(),
    }
}

fn fixed_group_now() -> ZonedDateTime {
    jiff::civil::date(2026, 12, 9)
        .at(12, 0, 0, 0)
        .in_tz("America/Chicago")
        .unwrap()
}

/// User decision 2026-12-11: a file with no date (time 0, shown as "—") or a date out of range
/// is under "Unknown date", after "Earlier"; a date before 1970 is a real (Earlier) date.
#[test]
fn files_with_no_date_are_grouped_as_unknown_date_last() {
    let entries = vec![
        modified_entry_at("no-date", 0),
        modified_entry_at("earlier", 1_750_006_800),
        modified_entry_at("out-of-range", 1 << 62),
        modified_entry_at("before-1970", -14_256_000),
    ];
    let now = fixed_group_now();
    let label = |i: usize| entry_group_bucket(&entries[i], GroupBy::DateModified, &now).1;
    assert_eq!(
        [label(0), label(1), label(2), label(3)],
        ["Unknown date", "Earlier", "Unknown date", "Earlier"]
    );
    assert_eq!(
        grouped_labels(&entries, &[0, 1, 2, 3], sort_spec(SortColumn::Name, false)),
        [
            "Earlier",
            "earlier",
            "before-1970",
            "Unknown date",
            "no-date",
            "out-of-range"
        ]
    );
}

/// The date groups change at local midnight, also on a 23-hour day (US DST starts on
/// 2026-03-08 in Chicago).
#[test]
fn the_next_day_starts_at_local_midnight() {
    let at = |day, hour, minute| {
        jiff::civil::date(2026, 3, day)
            .at(hour, minute, 0, 0)
            .in_tz("America/Chicago")
            .unwrap()
    };
    let minutes = |now| time_until_next_day(&now).map(|d| d.as_secs() / 60);
    assert_eq!(minutes(at(7, 23, 30)), Some(30));
    assert_eq!(minutes(at(8, 0, 30)), Some(22 * 60 + 30));
    assert_eq!(minutes(fixed_group_now()), Some(12 * 60));
}

fn grouped_labels<'a>(entries: &'a [FileEntry], order: &[usize], sort: SortSpec) -> Vec<&'a str> {
    let mut filtered = order.to_vec();
    let rows = grouped_rows(
        entries,
        &mut filtered,
        GroupBy::DateModified,
        sort,
        &fixed_group_now(),
    );
    rows.into_iter()
        .map(|row| match row {
            DetailsDisplayRow::GroupHeader { label, .. } => label,
            DetailsDisplayRow::Entry(pos) => entries[filtered[pos]].name.as_str(),
        })
        .collect()
}

fn sort_spec(column: SortColumn, descending: bool) -> SortSpec {
    SortSpec {
        column,
        descending,
        folders_first: false,
    }
}

/// Group by Date Modified follows the Modified sort: descending keeps Today first,
/// ascending reverses the groups (Earlier ... Today). Other columns never reverse.
#[test]
fn date_groups_reverse_only_for_an_ascending_modified_sort() {
    // 2026-12-09 00:30 / 11:00 CST (Today), 2026-12-08 23:30 CST (Yesterday),
    // 2025-06-15 12:00 CDT (Earlier); fixed now is 2026-12-09 12:00 CST.
    let entries = vec![
        modified_entry_at("today-a", 1_796_797_800),
        modified_entry_at("today-b", 1_796_835_600),
        modified_entry_at("yesterday", 1_796_794_200),
        modified_entry_at("earlier", 1_750_006_800),
    ];
    let now = fixed_group_now();
    let label = |i: usize| entry_group_bucket(&entries[i], GroupBy::DateModified, &now).1;
    assert_eq!(
        [label(0), label(1), label(2), label(3)],
        ["Today", "Today", "Yesterday", "Earlier"]
    );
    // Descending Modified: Today ... Earlier, rows inside a group newest first.
    assert_eq!(
        grouped_labels(
            &entries,
            &[1, 0, 2, 3],
            sort_spec(SortColumn::Modified, true)
        ),
        [
            "Today",
            "today-b",
            "today-a",
            "Yesterday",
            "yesterday",
            "Earlier",
            "earlier"
        ]
    );
    // Ascending Modified: Earlier ... Today, rows inside a group oldest first.
    assert_eq!(
        grouped_labels(
            &entries,
            &[3, 2, 0, 1],
            sort_spec(SortColumn::Modified, false)
        ),
        [
            "Earlier",
            "earlier",
            "Yesterday",
            "yesterday",
            "Today",
            "today-a",
            "today-b"
        ]
    );
    // A name sort keeps the newest-first group order in either direction.
    for descending in [false, true] {
        assert_eq!(
            grouped_labels(
                &entries,
                &[0, 1, 2, 3],
                sort_spec(SortColumn::Name, descending)
            )[0],
            "Today"
        );
    }
}

/// Time zero sorts between the two real dates, but its group always comes last.
#[test]
fn unknown_date_is_last_in_both_modified_orders() {
    let entries = vec![
        modified_entry_at("undated", 0),
        modified_entry_at("before-1970", -14_256_000),
        modified_entry_at("recent", 1_796_835_600),
    ];
    let groups = |order: &[usize], descending| {
        grouped_labels(&entries, order, sort_spec(SortColumn::Modified, descending))
    };
    assert_eq!(
        groups(&[1, 0, 2], false),
        [
            "Earlier",
            "before-1970",
            "Today",
            "recent",
            "Unknown date",
            "undated"
        ]
    );
    assert_eq!(
        groups(&[2, 0, 1], true),
        [
            "Today",
            "recent",
            "Earlier",
            "before-1970",
            "Unknown date",
            "undated"
        ]
    );
}

#[test]
fn grouping_preserves_the_filtered_order_within_each_day() {
    use DetailsDisplayRow::Entry;
    let header = |label| DetailsDisplayRow::GroupHeader { label, count: 2 };
    let entries = vec![
        modified_entry_at("today-a", 1_796_797_800),
        modified_entry_at("earlier-a", 1_750_006_800),
        modified_entry_at("yesterday-a", 1_796_794_200),
        modified_entry_at("today-excluded", 1_796_835_600),
        modified_entry_at("today-b", 1_796_835_600),
        modified_entry_at("earlier-excluded", 1_750_006_800),
        modified_entry_at("yesterday-b", 1_796_794_200),
        modified_entry_at("earlier-b", 1_750_006_800),
    ];
    let mut filtered = vec![6, 1, 4, 2, 7, 0];
    let rows = grouped_rows(
        &entries,
        &mut filtered,
        GroupBy::DateModified,
        sort_spec(SortColumn::Name, false),
        &fixed_group_now(),
    );
    assert_eq!(filtered, [4, 0, 6, 2, 1, 7]);
    assert_eq!(rows[..3], [header("Today"), Entry(0), Entry(1)]);
    assert_eq!(rows[3..6], [header("Yesterday"), Entry(2), Entry(3)]);
    assert_eq!(rows[6..], [header("Earlier"), Entry(4), Entry(5)]);
}
