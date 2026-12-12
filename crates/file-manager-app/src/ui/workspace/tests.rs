//! Workspace regression tests.

use super::address_bar::address_target;
use super::background::reselect_trash_items;
use super::context_actions::path_lines;
use super::file_operations::group_paths_into_new_folder;
use super::keyboard::move_trash_selection;
use super::marquee::{MarqueeRect, compute_marquee_hits};
use super::navigation::compute_breadcrumb_scroll_offset;
use super::selection::apply_entry_left_mouse_down_selection;
use super::selection::compute_column_resize_drag;
use super::transfers::{
    count_running, drop_kind, filter_effective_transfer_sources, is_valid_trash_drop_target,
    locations_made_in, trash_drop_sources,
};
use super::*;

#[test]
fn marquee_selects_items_dragging_upward_in_details_and_grid() {
    // Dragging upward from empty area below 5 Details rows (32px each, total 160px) up to row 2 (y=70).
    let hits = compute_marquee_hits(
        ViewMode::Details,
        5,
        4,
        32.0,
        600.0,
        (6.0, 520.0),
        MarqueeRect {
            left: 100.0,
            top: 70.0,
            right: 300.0,
            bottom: 280.0,
        },
    );
    assert_eq!(hits, vec![2, 3, 4]);

    // Dragging strictly in empty space below all rows must select nothing.
    let empty_hits = compute_marquee_hits(
        ViewMode::Details,
        5,
        4,
        32.0,
        600.0,
        (6.0, 520.0),
        MarqueeRect {
            left: 100.0,
            top: 200.0,
            right: 300.0,
            bottom: 360.0,
        },
    );
    assert!(empty_hits.is_empty());

    // Dragging strictly in the empty right space past the last Details column must NOT select rows.
    let right_empty_hits = compute_marquee_hits(
        ViewMode::Details,
        5,
        4,
        32.0,
        1000.0,
        (6.0, 680.0),
        MarqueeRect {
            left: 740.0,
            top: 20.0,
            right: 880.0,
            bottom: 140.0,
        },
    );
    assert!(right_empty_hits.is_empty());

    // Dragging from the empty right space leftward so the box overlaps the rows DOES select them.
    let cross_hits = compute_marquee_hits(
        ViewMode::Details,
        5,
        4,
        32.0,
        1000.0,
        (6.0, 680.0),
        MarqueeRect {
            left: 650.0,
            top: 34.0,
            right: 880.0,
            bottom: 120.0,
        },
    );
    assert_eq!(cross_hits, vec![1, 2, 3]);

    // Grid 2D intersection across 3 columns (6 items, 2 rows of 136px).
    let grid_hits = compute_marquee_hits(
        ViewMode::Grid,
        6,
        3,
        136.0,
        624.0,
        (0.0, 624.0),
        MarqueeRect {
            left: 230.0,
            top: 10.0,
            right: 580.0,
            bottom: 200.0,
        },
    );
    assert_eq!(grid_hits, vec![1, 2, 4, 5]);
}

#[test]
fn ignores_dropping_items_back_into_same_directory_or_self() {
    let desktop = std::env::temp_dir().join(format!("fm-drop-test-{}", std::process::id()));
    let file = desktop.join("notes.txt");
    let folder = desktop.join("Projects");
    let subfolder = folder.join("Sub");
    let sibling_prefix = desktop.join("Projects2");
    std::fs::create_dir_all(&subfolder).unwrap();
    std::fs::create_dir_all(&sibling_prefix).unwrap();
    std::fs::write(&file, b"n").unwrap();

    // Same-folder drop without Ctrl is a no-op (a move); with Ctrl it copies, so it counts.
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&file),
        &desktop,
        false
    ));
    assert!(is_valid_internal_drop_target(
        std::slice::from_ref(&file),
        &desktop,
        true
    ));
    // Dropping into a subfolder inside the same directory IS valid.
    assert!(is_valid_internal_drop_target(
        std::slice::from_ref(&file),
        &folder,
        false
    ));
    // Dropping a folder onto itself or inside a descendant is ignored, with or without Ctrl.
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &folder,
        false
    ));
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &folder,
        true
    ));
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &subfolder,
        false
    ));
    // A trailing slash on the target does not hide that it is the folder itself.
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &PathBuf::from(format!("{}/", folder.display())),
        false
    ));
    // Dropping a folder onto a sibling with shared prefix is valid.
    assert!(is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &sibling_prefix,
        false
    ));
    // Copy (Ctrl+C -> Ctrl+V) inside the same folder still duplicates.
    assert_eq!(
        filter_effective_transfer_sources(
            TransferKind::Copy,
            std::slice::from_ref(&file),
            &desktop,
            false,
        ),
        vec![file.clone()]
    );
    // The drop kind never depends on the filesystem: every internal drop moves, and only
    // Ctrl held at the drop copies. (The old st_dev rule copied item by item across
    // filesystems; `/proc` sources and targets now move like everything else.)
    assert_eq!(drop_kind(false), TransferKind::Move);
    assert_eq!(drop_kind(true), TransferKind::Copy);
    assert!(is_valid_internal_drop_target(
        &[PathBuf::from("/proc/self/status")],
        &folder,
        false
    ));
    assert!(is_valid_internal_drop_target(
        std::slice::from_ref(&file),
        Path::new("/proc/self"),
        false
    ));
    std::fs::remove_dir_all(&desktop).unwrap();
}

#[test]
fn a_trash_drop_trashes_every_named_source_and_nothing_else() {
    let file = PathBuf::from("/data/work/notes.txt");
    let folder = PathBuf::from("/data/work/Projects");
    // A Trash drop trashes its sources as-is: no move/copy decision, no filtering by
    // folder, and no modifier can turn it into a copy.
    assert_eq!(
        trash_drop_sources(&[file.clone(), folder.clone()]),
        vec![file.clone(), folder.clone()]
    );
    assert!(is_valid_trash_drop_target(std::slice::from_ref(&file)));
    assert!(is_valid_trash_drop_target(&[file.clone(), folder.clone()]));
    // The root folder has no file name: there is nothing to trash.
    assert_eq!(
        trash_drop_sources(&[PathBuf::from("/")]),
        Vec::<PathBuf>::new()
    );
    assert!(!is_valid_trash_drop_target(&[PathBuf::from("/")]));
    assert_eq!(trash_drop_sources(&[]), Vec::<PathBuf>::new());
    assert!(!is_valid_trash_drop_target(&[]));
    // A nameless source among named ones is left out; the rest still go.
    assert_eq!(
        trash_drop_sources(&[PathBuf::from("/"), file.clone()]),
        vec![file.clone()]
    );
}

#[test]
fn double_click_guard_requires_two_clicks_on_same_item_after_navigation() {
    let mut guard = DoubleClickGuard::<Location>::default();
    let folder_a = Location::local("/data/FolderA");
    let folder_b = Location::local("/data/FolderA/FolderB");
    let file_c = Location::local("/data/FolderA/FolderB/notes.txt");

    // Click 1 & 2 on FolderA -> opens FolderA on click 2.
    assert!(!guard.register_click(folder_a.clone(), 1, false));
    assert!(guard.register_click(folder_a.clone(), 2, false));

    // Rapid click 3 at the exact same row position now hits FolderB (GPUI emits click_count=3).
    // Must ONLY select FolderB, NOT open it on one click.
    assert!(!guard.register_click(folder_b.clone(), 3, false));
    // Rapid click 4 on FolderB (second click on FolderB) DOES open FolderB cleanly.
    assert!(guard.register_click(folder_b.clone(), 4, false));

    // Slow single clicks (click_count=1 after OS double-click interval) never activate.
    assert!(!guard.register_click(file_c.clone(), 1, false));
    assert!(!guard.register_click(file_c.clone(), 1, false));

    // Triple-clicking a file must not launch it a second time on click 3.
    assert!(guard.register_click(file_c.clone(), 2, false));
    assert!(!guard.register_click(file_c.clone(), 3, false));

    // Holding Ctrl/Shift while clicking rapidly never activates.
    assert!(!guard.register_click(file_c.clone(), 1, true));
    assert!(!guard.register_click(file_c, 2, true));
}

#[test]
fn groups_selected_items_into_new_folder_and_rejects_name_collisions() {
    let root = std::env::temp_dir().join(format!(
        "file_manager_group_into_folder_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let file_a = root.join("alpha.txt");
    let file_b = root.join("beta.txt");
    let sub = root.join("Sub");
    std::fs::write(&file_a, b"a").unwrap();
    std::fs::write(&file_b, b"b").unwrap();
    std::fs::create_dir(&sub).unwrap();

    // Colliding with an existing selected folder name must fail without moving items.
    let collision =
        group_paths_into_new_folder(&root, "Sub", &[file_a.clone(), file_b.clone(), sub.clone()]);
    assert!(collision.is_err());
    assert!(file_a.exists() && file_b.exists() && sub.is_dir());

    // Grouping into a brand new folder moves all items cleanly.
    let (folder, pairs) = group_paths_into_new_folder(
        &root,
        "Bundle",
        &[file_a.clone(), file_b.clone(), sub.clone()],
    )
    .unwrap();
    assert_eq!(folder, root.join("Bundle"));
    assert_eq!(pairs.len(), 3);
    assert!(!file_a.exists() && !file_b.exists() && !sub.exists());
    assert!(folder.join("alpha.txt").is_file());
    assert!(folder.join("beta.txt").is_file());
    assert!(folder.join("Sub").is_dir());

    let _ = std::fs::remove_dir_all(&root);
}

/// Search results can hold two `notes.txt` from different folders, and an item can be deleted
/// after it was selected: either way nothing is moved (no file replaced, none left behind
/// silently) and the new folder is removed.
#[test]
fn grouping_two_items_with_one_name_or_a_gone_item_moves_nothing() {
    let root = std::env::temp_dir().join(format!("fm_group_clash_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["one", "two"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
        std::fs::write(root.join(dir).join("notes.txt"), dir).unwrap();
    }
    let both = [root.join("one/notes.txt"), root.join("two/notes.txt")];

    let clash = group_paths_into_new_folder(&root, "Bundle", &both).unwrap_err();
    let gone =
        group_paths_into_new_folder(&root, "Bundle", &[both[0].clone(), root.join("gone.txt")])
            .unwrap_err();
    let texts: Vec<String> = both
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    let bundle_left = root.join("Bundle").exists();
    std::fs::remove_dir_all(&root).unwrap();

    assert!(clash.contains("More than one item"), "{clash}");
    assert!(gone.contains("no longer exists"), "{gone}");
    assert_eq!(texts, ["one", "two"]);
    assert!(!bundle_left);
}

#[test]
fn multi_select_mouse_down_preserves_selection_for_drag_and_defers_collapse() {
    let mut sel = file_manager_core::SelectionSet::default();
    sel.select_only(0);
    sel.toggle(2);
    sel.toggle(4);
    assert_eq!(sel.len(), 3);

    // Plain MouseDown on an already-selected item inside a multi-selection must keep all 3
    // selected and request deferred collapse on MouseUp (if no drag begins).
    let defer = apply_entry_left_mouse_down_selection(&mut sel, 2, false, false);
    assert!(defer);
    assert_eq!(sel.len(), 3);
    assert!(sel.contains(0) && sel.contains(2) && sel.contains(4));

    // Plain MouseDown on an unselected item collapses immediately without deferring.
    let defer_unselected = apply_entry_left_mouse_down_selection(&mut sel, 1, false, false);
    assert!(!defer_unselected);
    assert_eq!(sel.len(), 1);
    assert!(sel.contains(1));

    // Plain MouseDown on the sole selected item does not need deferred collapse.
    let defer_single = apply_entry_left_mouse_down_selection(&mut sel, 1, false, false);
    assert!(!defer_single);
    assert_eq!(sel.len(), 1);

    // Shift/Ctrl modifiers still update immediately and never defer collapse.
    assert!(!apply_entry_left_mouse_down_selection(
        &mut sel, 3, true, false
    ));
    assert_eq!(sel.len(), 3);
    assert!(!apply_entry_left_mouse_down_selection(
        &mut sel, 2, false, true
    ));
    assert_eq!(sel.len(), 2);
    assert!(!sel.contains(2));
}

#[test]
fn column_resize_drag_shifts_columns_and_preserves_right_gutter() {
    // 1000px pane -> avail = 974, min_gutter = 44 -> pane_avail_cols = 930.
    // Initial auto-fit: Name=516, Mod=164, Type=144, Size=106 (total = 930).
    let base = ColumnResizeState {
        divider: ColumnDivider::Name,
        start_x: 526.0,
        pane_avail_cols: 930.0,
        start_name: 516.0,
        start_modified: 164.0,
        start_type: 144.0,
        start_size: 106.0,
        pref_modified: 164.0,
        pref_type: 144.0,
        pref_size: 106.0,
        show_modified: true,
        show_type: true,
        show_size: true,
        moved: true,
    };

    // Dragging Name left by 200px shrinks ONLY Name; Date Modified/Type/Size stay unchanged!
    let (n, m, t, s) = compute_column_resize_drag(&base, -200.0);
    assert_eq!((n, m, t, s), (316, 164, 144, 106));

    // Dragging Name right past pane_avail_cols clamps at 516 (preserving >= 44px right gutter).
    let (n2, m2, t2, s2) = compute_column_resize_drag(&base, 150.0);
    assert_eq!((n2, m2, t2, s2), (516, 164, 144, 106));

    // Dragging Date Modified left shrinks ONLY Date Modified, keeping Name anchored.
    let mod_drag = ColumnResizeState {
        divider: ColumnDivider::Modified,
        start_name: 316.0,
        ..base.clone()
    };
    assert_eq!(
        compute_column_resize_drag(&mod_drag, -40.0),
        (316, 124, 144, 106)
    );
    // Dragging Date Modified right into extra right space grows Date Modified without changing Name.
    assert_eq!(
        compute_column_resize_drag(&mod_drag, 60.0),
        (316, 224, 144, 106)
    );

    // Dragging Date Modified right while flush against the right gutter gently yields from Name.
    let mod_flush = ColumnResizeState {
        divider: ColumnDivider::Modified,
        ..base.clone()
    };
    assert_eq!(
        compute_column_resize_drag(&mod_flush, 40.0),
        (476, 204, 144, 106)
    );

    // Dragging Size left shrinks ONLY Size, opening more empty space on the right.
    let size_drag = ColumnResizeState {
        divider: ColumnDivider::Size,
        ..base
    };
    assert_eq!(
        compute_column_resize_drag(&size_drag, -30.0),
        (516, 164, 144, 76)
    );
}

/// In a narrow pane the secondary columns show compressed; dragging one divider saves that
/// column's new width and leaves the others at their saved widths, not the compressed ones.
#[test]
fn a_column_drag_in_a_narrow_pane_keeps_the_other_saved_widths() {
    let narrow = ColumnResizeState {
        divider: ColumnDivider::Name,
        start_x: 300.0,
        pane_avail_cols: 500.0,
        start_name: 200.0,
        start_modified: 120.0,
        start_type: 100.0,
        start_size: 80.0,
        pref_modified: 164.0,
        pref_type: 144.0,
        pref_size: 106.0,
        show_modified: true,
        show_type: true,
        show_size: true,
        moved: true,
    };
    assert_eq!(
        compute_column_resize_drag(&narrow, -5.0),
        (195, 164, 144, 106)
    );
    let drag = |divider: ColumnDivider, dx: f32| {
        let resize = ColumnResizeState {
            divider,
            ..narrow.clone()
        };
        compute_column_resize_drag(&resize, dx)
    };
    assert_eq!(drag(ColumnDivider::Modified, -10.0), (200, 110, 144, 106));
    assert_eq!(drag(ColumnDivider::Type, -10.0), (200, 164, 90, 106));
    assert_eq!(drag(ColumnDivider::Size, -10.0), (200, 164, 144, 70));
}

#[test]
fn breadcrumb_wheel_scroll_unpins_left_and_repins_at_right_end() {
    // Starting pinned at right end (-280px), wheel-up (+80px) scrolls left and unpins.
    let (x1, pinned1) = compute_breadcrumb_scroll_offset(-280.0, 280.0, 80.0);
    assert_eq!(x1, -200.0);
    assert!(!pinned1);

    // Scrolling past left start clamps cleanly at 0.0 and stays unpinned.
    let (x2, pinned2) = compute_breadcrumb_scroll_offset(x1, 280.0, 500.0);
    assert_eq!(x2, 0.0);
    assert!(!pinned2);

    // Scrolling back all the way right clamps at -280.0 and automatically re-pins to end.
    let (x3, pinned3) = compute_breadcrumb_scroll_offset(x2, 280.0, -400.0);
    assert_eq!(x3, -280.0);
    assert!(pinned3);

    // Short paths with no horizontal overflow stay at 0.0 and pinned.
    assert_eq!(
        compute_breadcrumb_scroll_offset(0.0, 0.0, 40.0),
        (0.0, true)
    );
}

#[test]
fn copy_path_text_is_plain_paths_one_per_line() {
    let paths = [PathBuf::from("/dir/a.txt"), PathBuf::from("/dir/b c.txt")];
    assert_eq!(path_lines(&paths).unwrap(), "/dir/a.txt\n/dir/b c.txt");
}

/// User decision 2026-12-11: a path that is not UTF-8 or holds a line break is not copied
/// (it was copied with U+FFFD, or read as two paths).
#[test]
fn copy_path_refuses_a_path_it_cannot_copy_as_it_is() {
    use std::os::unix::ffi::OsStrExt as _;
    let latin1 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/dir/caf\xe9.txt"));
    let lines = [PathBuf::from("/dir/a.txt"), latin1];
    assert_eq!(
        path_lines(&lines),
        Err("Path not copied: \"/dir/caf\u{FFFD}.txt\" is not UTF-8 text".to_string())
    );
    for name in ["two\nlines", "two\rlines", "trailing\r"] {
        let paths = [PathBuf::from("/dir").join(name), PathBuf::from("/dir/b")];
        assert_eq!(
            path_lines(&paths),
            Err(format!(
                "Path not copied: \"/dir/{name}\" holds a line break"
            ))
        );
    }
}

#[test]
fn a_prompt_whose_item_or_folder_is_gone_says_so() {
    let root = std::env::temp_dir().join(format!("fm_prompt_gone_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("b.txt");
    std::fs::write(&file, b"b").unwrap();
    let link = root.join("dangling");
    std::os::unix::fs::symlink(root.join("nowhere"), &link).unwrap();
    let rename = |target: &std::path::Path| TextPromptKind::Rename {
        target: target.to_path_buf(),
    };
    let new_folder = |parent: &std::path::Path| TextPromptKind::NewFolder {
        parent: parent.to_path_buf(),
    };

    let present = (
        rename(&file).subject_is_gone(),
        rename(&link).subject_is_gone(),
        new_folder(&root).subject_is_gone(),
    );
    std::fs::remove_dir_all(&root).unwrap();
    let gone = (
        rename(&file).subject_is_gone(),
        new_folder(&root).subject_is_gone(),
    );

    // A dangling link is still there to rename.
    assert_eq!(present, (false, false, false));
    assert_eq!(gone, (true, true));
}

fn trashed(ids: &[&str]) -> Vec<TrashEntry> {
    ids.iter()
        .map(|id| TrashEntry {
            id: (*id).into(),
            name: (*id).into(),
            original_parent: PathBuf::from("/home/u"),
            original_path: PathBuf::from("/home/u").join(id),
            deleted_secs: 0,
        })
        .collect()
}

#[test]
fn a_trash_reload_keeps_the_selected_items_and_the_cursor_row() {
    let old = trashed(&["a", "b", "c", "d"]);
    let mut selection = SelectionSet::default();
    selection.select_only(1);
    selection.select_range(3, false); // b, c, d; the cursor on d

    // c deleted, x trashed at the top: b and d stay selected, the cursor stays on row 3.
    let kept = reselect_trash_items(&selection, &old, &trashed(&["x", "a", "b", "d"]));
    assert_eq!(kept.selected.iter().copied().collect::<Vec<_>>(), [2, 3]);
    assert_eq!(kept.cursor, Some(3));

    // Every selected item gone: nothing is selected, the cursor stays (clamped to the last
    // row), so a held Delete stops there.
    let kept = reselect_trash_items(&selection, &old, &trashed(&["a"]));
    assert!(kept.selected.is_empty());
    assert_eq!(kept.cursor, Some(0));

    // The first listing selects the first row; an empty Trash selects nothing.
    let first = reselect_trash_items(&SelectionSet::default(), &[], &old);
    assert_eq!(first.selected.iter().copied().collect::<Vec<_>>(), [0]);
    assert_eq!(
        reselect_trash_items(&first, &old, &[]),
        SelectionSet::default()
    );
}

/// The Trash list keys match the file list (user-approved 2026-12-11).
#[test]
fn trash_keys_page_and_extend_like_the_file_list() {
    let page = crate::ui::PAGE_STEP;
    let rows = |sel: &SelectionSet| sel.selected.iter().copied().collect::<Vec<_>>();
    let mut sel = SelectionSet::default();
    sel.select_only(0);

    assert_eq!(
        move_trash_selection(&mut sel, "pagedown", false, false, 40),
        Some(page)
    );
    assert_eq!(rows(&sel), [page]);
    assert_eq!(
        move_trash_selection(&mut sel, "pageup", false, true, 40),
        Some(0)
    );
    assert_eq!(
        rows(&sel),
        (0..=page).collect::<Vec<_>>(),
        "Shift+PageUp extends"
    );
    assert_eq!(
        move_trash_selection(&mut sel, "pagedown", true, false, 40),
        None,
        "Ctrl+PageDown switches tabs"
    );

    sel.select_only(37);
    assert_eq!(
        move_trash_selection(&mut sel, "down", true, true, 40),
        Some(39)
    );
    assert_eq!(
        rows(&sel),
        [37, 38, 39],
        "Ctrl+Shift+Down extends to the last item"
    );
    assert_eq!(
        move_trash_selection(&mut sel, "up", true, false, 40),
        Some(38)
    );
    assert_eq!(rows(&sel), [37, 38, 39], "Ctrl+Up moves only the cursor");
}

/// User decision 2026-12-11: a file's path typed in the address bar opened it as a folder and
/// showed a listing error; now its folder opens with the file selected.
#[test]
fn a_typed_file_path_opens_its_folder_with_the_file_selected() {
    let dir = std::env::temp_dir().join(format!("fm-address-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    let typed = |raw: &str| address_target(raw, &Location::local(&dir));
    let file = typed("notes.txt");
    let folder = typed("sub");
    std::fs::remove_dir_all(&dir).unwrap();

    let note = Location::local(dir.join("notes.txt"));
    assert_eq!(file, Ok(Some((Location::local(&dir), Some(note)))));
    assert_eq!(folder, Ok(Some((Location::local(dir.join("sub")), None))));
}

/// The address bar shows a folder inside an archive as `/d/a.zip/inner`; Ctrl+L then Enter on
/// it said "Path not found". It opens that folder in the archive; a missing path that runs
/// through a plain file or folder is still not found.
#[test]
fn a_typed_path_below_an_archive_opens_inside_it() {
    let dir = std::env::temp_dir().join(format!("fm-address-zip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.zip"), "not read here").unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    let typed = |raw: &str| address_target(raw, &Location::local(&dir));
    let inside = typed("a.zip/inner/deeper");
    let below_text = typed("notes.txt/inner");
    let missing = typed("gone/inner");
    std::fs::remove_dir_all(&dir).unwrap();

    let zip = dir.join("a.zip");
    assert_eq!(
        inside,
        Ok(Some((Location::archive(&zip, "inner/deeper"), None)))
    );
    assert!(below_text.is_err_and(|e| e.starts_with("Path not found")));
    assert!(missing.is_err_and(|e| e.starts_with("Path not found")));
}

/// Quitting asks exactly when a job has not reached a terminal status: queued, running,
/// paused and waiting-on-conflict all count; completed, cancelled and failed do not.
#[test]
fn quit_asks_only_while_a_transfer_has_not_finished() {
    use std::sync::Arc as StdArc;
    fn job(status: TransferStatus) -> TransferJobState {
        TransferJobState {
            snapshot: TransferSnapshot {
                job_id: Uuid::new_v4(),
                kind: TransferKind::Copy,
                title: String::new(),
                target_dir: PathBuf::new(),
                status,
                files_done: 0,
                files_total: 0,
                bytes_done: 0,
                bytes_total: 0,
                speed_bytes_per_sec: 0.0,
                current_item: String::new(),
                permissions_not_kept: Vec::new(),
            },
            control: StdArc::new(TransferControl::new()),
            sources: Vec::new(),
            archive_path: None,
            selection_at_start: None,
        }
    }
    let running = [
        TransferStatus::Queued,
        TransferStatus::Running,
        TransferStatus::Paused,
        TransferStatus::WaitingConflict,
    ];
    let finished = [
        TransferStatus::Completed,
        TransferStatus::Cancelled,
        TransferStatus::Failed("nope".to_string()),
    ];
    let mut jobs: Vec<_> = running.iter().cloned().map(job).collect();
    jobs.extend(finished.iter().cloned().map(job));
    assert_eq!(count_running(&jobs), 4, "only the non-terminal jobs ask");
    assert_eq!(
        count_running(&jobs[4..]),
        0,
        "all finished: quit without asking"
    );
    assert_eq!(count_running(&[]), 0, "no jobs: quit without asking");
}

/// A finished paste selects what it made in the target folder: the copies, the moved items,
/// not items made inside a merged subfolder or elsewhere (user-approved 2026-12-11).
#[test]
fn a_finished_paste_selects_what_it_made_in_the_folder() {
    let dir = std::env::temp_dir().join(format!("fm-made-in-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    for name in ["a.txt", "b (copy).txt", "sub/inner.txt"] {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    let copy = UndoAction::Copy {
        created: ["a.txt", "b (copy).txt", "sub/inner.txt"]
            .iter()
            .map(|name| file_manager_ops::CopiedItem::record(&dir.join(name)).unwrap())
            .collect(),
        replaced: Vec::new(),
        trashed_copies: Vec::new(),
    };
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::OsStr::from_bytes(b"c\xff");
    let moved = UndoAction::Move {
        pairs: vec![(PathBuf::from("/src/c"), dir.join(name))],
        replaced: Vec::new(),
    };
    let info = std::env::temp_dir().join(format!("fm-action-{}.trashinfo", std::process::id()));
    std::fs::write(&info, "[Trash Info]\nPath=/dst/d\n").unwrap();
    let deleted =
        file_manager_platform::DeletedItem::record(dir.join("d"), info.clone().into_os_string())
            .unwrap();
    std::fs::remove_file(info).unwrap();
    let trashed = UndoAction::Trash {
        items: vec![deleted],
    };

    std::fs::remove_dir_all(&dir).unwrap();

    let copied = ["a.txt", "b (copy).txt"].map(|file| Location::local(dir.join(file)));
    let target = Location::local(dir.join(name));
    assert_eq!(locations_made_in(&copy, &dir), copied.into());
    assert_eq!(locations_made_in(&moved, &dir), [target].into());
    assert!(locations_made_in(&trashed, &dir).is_empty());
}
