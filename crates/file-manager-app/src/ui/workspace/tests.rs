//! Workspace regression tests.

use super::file_operations::group_paths_into_new_folder;
use super::navigation::compute_breadcrumb_scroll_offset;
use super::selection::apply_entry_left_mouse_down_selection;
use super::selection::compute_column_resize_drag;
use super::selection::{MarqueeRect, compute_marquee_hits};
use super::transfers::filter_effective_transfer_sources;
use super::transfers::format_quoted_paths_for_clipboard;
use super::transfers::quote_path_for_clipboard;
use super::*;

#[test]
fn native_drop_never_duplicates_file_dragged_back_into_same_folder() {
    #[cfg(target_os = "windows")]
    let dir = PathBuf::from(r"C:\Photos");
    #[cfg(not(target_os = "windows"))]
    let dir = PathBuf::from("/home/demo/Photos");
    let img = dir.join("20260912_175648.jpg");
    let sub = dir.join("Subfolder");

    // Dragged out of File Manager (e.g. toward Chrome) and dropped back into the same folder:
    // must be a complete no-op instead of creating `... (2).jpg`.
    assert_eq!(
        resolve_native_drop_transfer(vec![img.clone()], &dir, true, false, false),
        None
    );
    // Same-folder drop from another window without Ctrl: also a no-op.
    assert_eq!(
        resolve_native_drop_transfer(vec![img.clone()], &dir, false, false, false),
        None
    );
    // Explicit Ctrl+Drag copy into same folder is allowed.
    assert_eq!(
        resolve_native_drop_transfer(vec![img.clone()], &dir, true, true, false),
        Some((TransferKind::Copy, vec![img.clone()]))
    );
    // Dropping self-drag into a subfolder on the same drive moves it.
    assert_eq!(
        resolve_native_drop_transfer(vec![img.clone()], &sub, true, false, false),
        Some((TransferKind::Move, vec![img.clone()]))
    );
    // Dropping self-drag onto another Windows drive copies it.
    #[cfg(target_os = "windows")]
    {
        let other_drive = PathBuf::from(r"D:\Backup");
        assert_eq!(
            resolve_native_drop_transfer(vec![img.clone()], &other_drive, true, false, false),
            Some((TransferKind::Copy, vec![img]))
        );
    }
}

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
    let desktop = PathBuf::from(r"C:\Users\danie\Desktop");
    let file = desktop.join("Roblox Studio.lnk");
    let folder = desktop.join("Projects");
    let subfolder = folder.join("Sub");
    let sibling_prefix = desktop.join("Projects2");

    // Same-folder drop is a no-op.
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&file),
        &desktop
    ));
    // Dropping into a subfolder inside the same directory IS valid.
    assert!(is_valid_internal_drop_target(
        std::slice::from_ref(&file),
        &folder
    ));
    // Dropping a folder onto itself or inside a descendant is ignored.
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &folder
    ));
    assert!(!is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &subfolder
    ));
    // Dropping a folder onto a sibling with shared prefix is valid.
    assert!(is_valid_internal_drop_target(
        std::slice::from_ref(&folder),
        &sibling_prefix
    ));
    // Copy (Ctrl+C -> Ctrl+V) inside the same folder still duplicates.
    assert_eq!(
        filter_effective_transfer_sources(TransferKind::Copy, vec![file.clone()], &desktop, false,),
        vec![file]
    );
}

#[test]
fn quotes_single_and_multiple_paths_like_windows_copy_as_path() {
    assert_eq!(
        quote_path_for_clipboard(r"C:\Program Files\File Manager\file-manager.exe"),
        "\"C:\\Program Files\\File Manager\\file-manager.exe\""
    );
    assert_eq!(
        quote_path_for_clipboard("\"C:\\Already\\Quoted\""),
        "\"C:\\Already\\Quoted\""
    );
    let multi = format_quoted_paths_for_clipboard(&[
        PathBuf::from(r"C:\Dir\a.txt"),
        PathBuf::from(r"C:\Dir\b c.txt"),
    ]);
    let expected_sep = if cfg!(target_os = "windows") {
        "\r\n"
    } else {
        "\n"
    };
    assert_eq!(
        multi,
        format!("\"C:\\Dir\\a.txt\"{expected_sep}\"C:\\Dir\\b c.txt\"")
    );
}

#[test]
fn double_click_guard_requires_two_clicks_on_same_item_after_navigation() {
    let mut guard = DoubleClickGuard::<(PaneSide, Location)>::default();
    let folder_a = (PaneSide::Left, Location::local(r"C:\FolderA"));
    let folder_b = (PaneSide::Left, Location::local(r"C:\FolderA\FolderB"));
    let file_c = (
        PaneSide::Left,
        Location::local(r"C:\FolderA\FolderB\notes.txt"),
    );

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
fn windows_style_column_resize_drag_shifts_columns_and_preserves_right_gutter() {
    // 1000px pane -> avail = 974, min_gutter = 44 -> pane_avail_cols = 930.
    // Initial auto-fit: Name=516, Mod=164, Type=144, Size=106 (total = 930).
    let base = ColumnResizeState {
        side: PaneSide::Left,
        divider: ColumnDivider::Name,
        start_x: 526.0,
        pane_avail_cols: 930.0,
        start_name: 516.0,
        start_modified: 164.0,
        start_type: 144.0,
        start_size: 106.0,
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
fn selection_scroll_index_maps_grid_entries_to_rows() {
    use super::layout::selection_scroll_index;
    assert_eq!(selection_scroll_index(ViewMode::Grid, false, 5), 0);
    assert_eq!(selection_scroll_index(ViewMode::Grid, false, 6), 1);
    assert_eq!(selection_scroll_index(ViewMode::Grid, true, 4), 1);
    assert_eq!(selection_scroll_index(ViewMode::Grid, true, 11), 2);
    for mode in [ViewMode::Details, ViewMode::Compact, ViewMode::Columns] {
        assert_eq!(selection_scroll_index(mode, true, 11), 11);
        assert_eq!(selection_scroll_index(mode, false, 11), 11);
    }
}
