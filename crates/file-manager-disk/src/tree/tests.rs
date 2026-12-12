use super::*;

#[test]
fn rolls_up_sizes_counts_and_soft_deletes() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let dir_a = tree.add_node(tree.root, "usr", 0, 0, 100, NodeFlags::DIR);
    let dir_b = tree.add_node(tree.root, "Games", 0, 0, 200, NodeFlags::DIR);
    let file1 = tree.add_node(dir_a, "libc.so", 1_000, 4_096, 150, NodeFlags::empty());
    let file2 = tree.add_node(dir_b, "movie.mp4", 9_000, 12_288, 250, NodeFlags::empty());

    tree.finalize_rollups();

    assert_eq!(tree.get(tree.root).unwrap().logical_size, 10_000);
    assert_eq!(tree.get(tree.root).unwrap().allocated_size, 16_384);
    assert_eq!(tree.total_files, 2);
    assert_eq!(tree.total_dirs, 2);
    assert_eq!(
        tree.full_path(file1).unwrap(),
        PathBuf::from("/usr/libc.so")
    );
    assert_eq!(tree.ext_str(file2), "mp4");

    assert!(tree.remove_subtree_soft(file2));
    assert_eq!(tree.get(dir_b).unwrap().logical_size, 0);
    assert_eq!(tree.get(tree.root).unwrap().logical_size, 1_000);
    assert_eq!(tree.total_files, 1);

    let exts = tree.extension_stats(true);
    assert_eq!(exts.len(), 1);
    assert_eq!(exts[0].ext, ".so");
}

/// A delete that finished after a rescan was matched by node number, which the new tree gives to
/// other items, so it was not taken out of the new tree.
#[test]
fn an_item_is_found_by_its_path_in_a_folder_scan_and_an_all_drives_scan() {
    let mut tree = DiskTree::new_root("data", PathBuf::from("/data"), false);
    let sub = tree.add_node(tree.root, "sub", 0, 0, 0, NodeFlags::DIR);
    let file = tree.add_node(sub, "a.bin", 7, 4_096, 0, NodeFlags::empty());
    tree.add_node(tree.root, "a.bin", 9, 4_096, 0, NodeFlags::empty());
    assert_eq!(tree.find_path(Path::new("/data/sub/a.bin")), Some(file));
    assert_eq!(tree.find_path(Path::new("/data")), Some(tree.root));
    assert_eq!(tree.find_path(Path::new("/data/sub/b.bin")), None);
    assert_eq!(tree.find_path(Path::new("/other/sub/a.bin")), None);
    assert!(tree.remove_subtree_soft(file));
    assert_eq!(tree.find_path(Path::new("/data/sub/a.bin")), None);

    let mut drives = DiskTree::new_root("All Drives", PathBuf::new(), true);
    let root_drive = drives.add_node(drives.root, "/", 0, 0, 0, NodeFlags::DIR);
    drives.add_node(root_drive, "home", 0, 0, 0, NodeFlags::DIR);
    let home_drive = drives.add_node(drives.root, "/home", 0, 0, 0, NodeFlags::DIR);
    let notes = drives.add_node(home_drive, "notes.txt", 3, 4_096, 0, NodeFlags::empty());
    assert_eq!(drives.find_path(Path::new("/home/notes.txt")), Some(notes));
    assert_eq!(
        drives.full_path(notes).unwrap(),
        Path::new("/home/notes.txt")
    );
    assert_eq!(drives.full_path(root_drive).unwrap(), Path::new("/"));
}

#[test]
fn missing_dates_do_not_hide_pre_epoch_folder_dates() {
    let mut tree = DiskTree::new_root("data", PathBuf::from("/data"), false);
    let dir = tree.add_node(tree.root, "old", 0, 0, -500, NodeFlags::DIR);
    tree.add_node(dir, "known", 1, 0, -300, NodeFlags::empty());
    tree.add_node(dir, "unknown", 1, 0, 0, NodeFlags::empty());
    tree.finalize_rollups();
    assert_eq!(tree.get(tree.root).unwrap().modified_ts, -300);
    tree.raise_modified(dir, 0);
    assert_eq!(tree.get(dir).unwrap().modified_ts, -300);
    tree.raise_modified(dir, -100);
    assert_eq!(tree.get(tree.root).unwrap().modified_ts, -100);
}

/// A permanent delete that stopped at an unreadable folder left every row of the folder,
/// deleted files too, at full size; and a folder kept the time of a file deleted from it.
#[test]
fn removing_what_is_missing_keeps_what_a_partial_delete_left() {
    let mut tree = DiskTree::new_root("data", PathBuf::from("/data"), false);
    let top = tree.add_node(tree.root, "top", 0, 0, 10, NodeFlags::DIR);
    let gone = tree.add_node(top, "gone.bin", 100, 4_096, 300, NodeFlags::empty());
    let locked = tree.add_node(top, "locked", 0, 0, 20, NodeFlags::DIR);
    tree.add_node(locked, "kept.bin", 7, 4_096, 30, NodeFlags::empty());
    tree.finalize_rollups();
    assert_eq!(tree.get(tree.root).unwrap().modified_ts, 300);
    // After the delete, "top" has the time of the delete, 500.
    let on_disk = |p: &Path| match p.to_str()? {
        "/data" => Some(5),
        "/data/top" => Some(500),
        "/data/top/locked" => Some(20),
        "/data/top/locked/kept.bin" => Some(30),
        _ => None,
    };

    assert!(tree.remove_missing(top, &on_disk));
    assert!(tree.get(gone).unwrap().removed);
    assert!(!tree.get(locked).unwrap().removed);
    assert_eq!(tree.get(top).unwrap().logical_size, 7);
    assert_eq!(tree.total_files, 1);
    assert_eq!(tree.get(top).unwrap().modified_ts, 500);
    assert_eq!(tree.get(tree.root).unwrap().modified_ts, 500);
    assert_eq!(tree.get(locked).unwrap().modified_ts, 30);
    assert!(!tree.remove_missing(top, &on_disk));
    assert!(tree.remove_missing(top, &|_| None));
    assert_eq!(tree.get(tree.root).unwrap().logical_size, 0);
}

/// A delete that failed left items it could not reach; reading them failed with "permission
/// denied", which was taken as gone.
#[test]
fn an_item_that_cannot_be_read_is_not_taken_as_gone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("fm_disk_modified_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("locked")).unwrap();
    std::fs::write(dir.join("locked/kept.bin"), "x").unwrap();
    std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o600)).unwrap();
    let kept = disk_modified(&dir.join("locked/kept.bin"));
    let missing = disk_modified(&dir.join("gone.bin"));
    let present = disk_modified(&dir.join("locked"));
    std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(kept, Some(0));
    assert_eq!(missing, None);
    assert!(present.is_some_and(|t| t > 0));
}

/// A restored item is not in the tree yet; matching is by scanned root path, not by node.
#[test]
fn covers_change_matches_below_the_root_the_root_and_its_ancestors_only() {
    let mut tree = DiskTree::new_root("data", PathBuf::from("/data"), false);
    let sub = tree.add_node(tree.root, "sub", 0, 0, 0, NodeFlags::DIR);
    tree.add_node(sub, "a.bin", 7, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    // In the tree, restored and absent, the root itself, and an ancestor of the root.
    assert!(tree.covers_change(Path::new("/data/sub/a.bin")));
    assert!(tree.covers_change(Path::new("/data/sub/restored.bin")));
    assert!(tree.covers_change(Path::new("/data")));
    assert!(tree.covers_change(Path::new("/")));
    // A sibling sharing a name prefix, another tree, and no path at all are not covered.
    assert!(!tree.covers_change(Path::new("/data-other/sub/a.bin")));
    assert!(!tree.covers_change(Path::new("/other/sub/a.bin")));
    assert!(!tree.covers_change(Path::new("")));

    // The root filesystem covers every absolute path, as a scan of `/` walked them all.
    let mut root_fs = DiskTree::new_root("/", PathBuf::from("/"), false);
    root_fs.add_node(root_fs.root, "f", 1, 4_096, 0, NodeFlags::empty());
    assert!(root_fs.covers_change(Path::new("/anywhere/f")));
}

#[test]
fn a_deep_chain_has_its_full_path_and_soft_delete_reaches_the_root() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let mut parent = tree.root;
    for _ in 0..300 {
        parent = tree.add_node(parent, "d", 0, 0, 0, NodeFlags::DIR);
    }
    let leaf = tree.add_node(parent, "f", 7, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    let path = tree.full_path(leaf).unwrap();
    assert_eq!(path.components().count(), 302);
    assert_eq!(tree.get(tree.root).unwrap().logical_size, 7);
    assert!(tree.remove_subtree_soft(leaf));
    assert_eq!(tree.get(tree.root).unwrap().logical_size, 0);
    assert_eq!(tree.get(tree.root).unwrap().file_count, 0);
}

#[test]
fn the_name_filter_matches_accented_letters_in_either_case() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let photos = tree.add_node(tree.root, "Photos", 0, 0, 0, NodeFlags::DIR);
    tree.add_node(photos, "Été.jpg", 10, 4_096, 0, NodeFlags::empty());
    tree.add_node(photos, "winter.jpg", 20, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    let top: Vec<String> = tree
        .top_files(10, true, "ÉTÉ", None, false)
        .into_iter()
        .map(|id| tree.get(id).unwrap().name.to_string())
        .collect();
    assert_eq!(top, ["Été.jpg"]);
    let rows: Vec<String> = tree
        .flatten_visible(&HashSet::new(), DiskSortSpec::default(), true, "été", false)
        .into_iter()
        .map(|r| tree.get(r.id).unwrap().name.to_string())
        .collect();
    assert!(rows.iter().any(|n| n == "Été.jpg") && !rows.iter().any(|n| n == "winter.jpg"));
}

#[test]
fn the_name_filter_is_plain_unicode_substring_matching() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let sigma_final = tree.add_node(tree.root, "ΟΣ", 400, 4_096, 0, NodeFlags::empty());
    let sigma_medial = tree.add_node(tree.root, "ΟΣΑ.txt", 300, 4_096, 0, NodeFlags::empty());
    let dotted_i = tree.add_node(tree.root, "İ.txt", 200, 4_096, 0, NodeFlags::empty());
    tree.add_node(tree.root, "Été.txt", 100, 4_096, 0, NodeFlags::empty());
    let ascii = tree.add_node(tree.root, "REPORT.TXT", 80, 4_096, 0, NodeFlags::empty());
    tree.add_node(tree.root, "r", 20, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    for (query, expected) in [
        ("  ΟΣ  ", Some(sigma_final)),
        ("οσ", Some(sigma_medial)),
        ("i\u{307}", Some(dotted_i)),
        ("ete", None),
        ("pOrt", Some(ascii)),
    ] {
        let top = tree.top_files(10, true, query, None, false);
        let flat: Vec<_> = tree
            .flatten_visible(&HashSet::new(), DiskSortSpec::default(), true, query, false)
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(top, expected.as_slice(), "Top Files: {query}");
        assert_eq!(flat, expected.as_slice(), "Tree: {query}");
    }
}

/// A filtered list stopped at 20,000 rows and said nothing of the rest.
#[test]
fn a_filtered_list_shows_every_match() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    for i in 0..20_001u64 {
        tree.add_node(
            tree.root,
            format!("log{i}"),
            i,
            4_096,
            0,
            NodeFlags::empty(),
        );
    }
    tree.finalize_rollups();
    let rows = tree.flatten_visible(&HashSet::new(), DiskSortSpec::default(), true, "log", false);
    assert_eq!(rows.len(), 20_001);
}

/// In a filtered list the rows have different parents; sorting by Usage % sorted them by size.
#[test]
fn a_filtered_list_sorts_by_its_share_of_the_parent() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let a = tree.add_node(tree.root, "a", 0, 0, 0, NodeFlags::DIR);
    let b = tree.add_node(tree.root, "b", 0, 0, 0, NodeFlags::DIR);
    tree.add_node(a, "fileA", 200, 4_096, 0, NodeFlags::empty());
    tree.add_node(a, "fileA2", 50, 4_096, 0, NodeFlags::empty());
    tree.add_node(b, "fileB", 10, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();
    let by_share = DiskSortSpec {
        column: DiskSortColumn::PercentOfParent,
        descending: true,
    };
    let rows: Vec<String> = tree
        .flatten_visible(&HashSet::new(), by_share, true, "file", false)
        .into_iter()
        .map(|r| tree.get(r.id).unwrap().name.to_string())
        .collect();
    assert_eq!(rows, ["fileB", "fileA", "fileA2"]);
}

#[test]
fn name_sort_is_natural_and_puts_accented_names_with_their_base_letter() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let mut ids: Vec<NodeId> = ["zeta", "file10", "Été", "file2", "alpha"]
        .into_iter()
        .map(|name| tree.add_node(tree.root, name, 1, 4_096, 0, NodeFlags::empty()))
        .collect();
    let by_name = DiskSortSpec {
        column: DiskSortColumn::Name,
        descending: false,
    };
    tree.sort_ids(&mut ids, by_name);
    let names: Vec<&str> = ids.iter().map(|&id| &*tree.get(id).unwrap().name).collect();
    assert_eq!(names, ["alpha", "Été", "file2", "file10", "zeta"]);
}

#[test]
fn extension_totals_and_top_files_ignore_only_ascii_case() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let first = tree.add_node(tree.root, "one.TxT", 50, 4096, 0, NodeFlags::empty());
    let other = tree.add_node(tree.root, "two.ÉTÉ", 20, 4096, 0, NodeFlags::empty());
    let second = tree.add_node(tree.root, "three.txt", 10, 4096, 0, NodeFlags::empty());
    tree.add_node(tree.root, "four.été", 5, 4096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    let stats = tree.extension_stats(true);
    let groups: Vec<_> = stats
        .iter()
        .map(|s| (s.ext.as_str(), s.logical_size, s.file_count))
        .collect();
    assert_eq!(groups, [(".txt", 60, 2), (".ÉtÉ", 20, 1), (".été", 5, 1)]);
    assert_eq!(
        tree.top_files(10, true, "", Some(OsStr::new(".TXT")), false),
        [first, second]
    );
    assert_eq!(
        tree.top_files(10, true, "", Some(OsStr::new("ÉtÉ")), false),
        [other]
    );
}

#[test]
fn selected_extension_preserves_whitespace_in_both_top_file_views() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let files = [
        ("a.\u{a0}TXT", 40),
        ("b.\t", 30),
        ("c.txt\r\n", 20),
        ("d.txt", 10),
    ];
    let ids =
        files.map(|(name, size)| tree.add_node(tree.root, name, size, 4096, 0, NodeFlags::empty()));
    tree.finalize_rollups();

    let stats = tree.extension_stats(true);
    assert_eq!(stats.len(), ids.len());
    for (group, id) in stats.iter().zip(ids) {
        let key = group.filter_key().unwrap();
        assert_eq!(tree.top_files(10, true, "", Some(&key), false), [id]);
        let (_, files) =
            tree.filtered_lists(DiskSortSpec::default(), true, ".", Some(&key), false, 10);
        assert_eq!(files, [id]);
    }
}

#[test]
fn many_distinct_extensions_stay_separate_past_the_u16_limit() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    for i in 0..65_538u32 {
        let name = format!("f.e{i:05}");
        tree.add_node(tree.root, name, 1, 4_096, 0, NodeFlags::empty());
    }
    tree.add_node(tree.root, "plain", 999, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    let stats = tree.extension_stats(true);
    assert_eq!(stats.len(), 65_539);
    let plain = stats.iter().find(|s| s.ext == "(no extension)").unwrap();
    assert_eq!((plain.file_count, plain.logical_size), (1, 999));
    let top = tree.top_files(1, true, "", Some(OsStr::new("e65537")), false);
    assert_eq!(top.len(), 1);
    assert_eq!(tree.get(top[0]).unwrap().name.to_string(), "f.e65537");
}

#[test]
fn expansion_hidden_and_extension_views_use_separate_inputs() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let top = tree.add_node(tree.root, "top.bin", 300, 4_096, 0, NodeFlags::empty());
    let dir = tree.add_node(tree.root, "dir", 0, 0, 0, NodeFlags::DIR);
    let shown = tree.add_node(dir, "shown.bin", 200, 4_096, 0, NodeFlags::empty());
    let hid = tree.add_node(dir, ".secret", 0, 0, 0, NodeFlags::DIR | NodeFlags::HIDDEN);
    let sec = tree.add_node(hid, "secret.bin", 1_000, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    let ids = |expanded: &HashSet<NodeId>| {
        tree.flatten_visible(expanded, DiskSortSpec::default(), false, "", false)
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&HashSet::from([tree.root])), [tree.root, dir, top]);
    assert_eq!(
        ids(&HashSet::from([tree.root, dir])),
        [tree.root, dir, shown, top]
    );

    assert_eq!(tree.top_files(10, false, "", None, false), [top, shown]);
    assert_eq!(tree.top_files(10, true, "", None, false), [sec, top, shown]);

    let bin = |show_hidden: bool| {
        tree.extension_stats(show_hidden)
            .into_iter()
            .find(|s| s.ext == ".bin")
            .unwrap()
    };
    let no_hidden = bin(false);
    assert_eq!((no_hidden.logical_size, no_hidden.file_count), (500, 2));
    let with_hidden = bin(true);
    assert_eq!(
        (with_hidden.logical_size, with_hidden.file_count),
        (1_500, 3)
    );
}

#[test]
fn filtered_lists_separate_row_top_denied_and_hidden_rules() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let a = tree.add_node(tree.root, "a", 0, 0, 0, NodeFlags::DIR);
    let small = tree.add_node(a, "hit.bin", 300, 4_096, 0, NodeFlags::empty());
    tree.add_node(a, "miss.bin", 200, 4_096, 0, NodeFlags::empty());
    let b = tree.add_node(tree.root, "b", 0, 0, 0, NodeFlags::DIR);
    let big = tree.add_node(b, "hit.bin", 400, 4_096, 0, NodeFlags::empty());
    let txt = tree.add_node(b, "hit.txt", 100, 4_096, 0, NodeFlags::empty());
    let denied_flags = NodeFlags::DIR | NodeFlags::ACCESS_DENIED;
    let denied = tree.add_node(tree.root, "hitdn", 0, 0, 0, denied_flags);
    let hidden_dir = NodeFlags::DIR | NodeFlags::HIDDEN;
    let hid = tree.add_node(tree.root, ".hid", 0, 0, 0, hidden_dir);
    let hidden = tree.add_node(hid, "hit.bin", 1_000, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();
    let by_name = DiskSortSpec {
        column: DiskSortColumn::Name,
        descending: false,
    };
    let ids = |rows: &[VisibleRow]| rows.iter().map(|r| r.id).collect::<Vec<_>>();
    let bin = Some(OsStr::new(".bin"));
    let (rows, top) = tree.filtered_lists(by_name, false, "hit", None, false, 2);
    assert_eq!(ids(&rows), [big, small, txt, denied]);
    assert_eq!(top, [big, small]);
    let (rows, top) = tree.filtered_lists(by_name, false, "hit", bin, false, 10);
    assert_eq!(ids(&rows), [big, small, txt, denied]);
    assert_eq!(top, [big, small]);
    let (rows, top) = tree.filtered_lists(by_name, false, "hit", bin, true, 10);
    assert_eq!(ids(&rows), [denied]);
    assert_eq!(top, [denied]);
    let (rows, top) = tree.filtered_lists(by_name, true, "hit", None, false, 1);
    assert_eq!(ids(&rows), [hidden, big, small, txt, denied]);
    assert_eq!(top, [hidden]);
}

/// K is three bytes but lowercases to one-byte `k`; İ is two bytes but lowercases to the
/// three bytes of `i` + U+0307, so byte length alone must not reject either name.
#[test]
fn name_filter_handles_kelvin_sign_and_dotted_capital_i_boundaries() {
    let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
    let ascii_k = tree.add_node(tree.root, "k", 10, 4_096, 0, NodeFlags::empty());
    let dotted_i = tree.add_node(tree.root, "İ", 20, 4_096, 0, NodeFlags::empty());
    tree.finalize_rollups();

    for (query, expected) in [
        ("\u{212A}", Some(ascii_k)),
        ("i\u{307}", Some(dotted_i)),
        ("kettle", None),
        ("i\u{307}x", None),
    ] {
        let (rows, top) =
            tree.filtered_lists(DiskSortSpec::default(), true, query, None, false, 10);
        let row_ids: Vec<_> = rows.iter().map(|row| row.id).collect();
        assert_eq!(row_ids.as_slice(), expected.as_slice(), "Rows: {query}");
        assert_eq!(top.as_slice(), expected.as_slice(), "Top Files: {query}");
    }
}
