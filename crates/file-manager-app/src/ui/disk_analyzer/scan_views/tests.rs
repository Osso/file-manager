use super::*;
use file_manager_disk::NodeFlags;

fn rows(views: &ScanViews) -> Vec<NodeId> {
    views.visible_rows.iter().map(|row| row.id).collect()
}

#[test]
fn scan_views_use_current_sort_and_filters_with_only_the_root_expanded() {
    let mut tree = DiskTree::new_root("data", PathBuf::from("/data"), false);
    let dir = tree.add_node(tree.root, "zeta", 0, 0, 0, NodeFlags::DIR);
    let data = tree.add_node(dir, "data.txt", 500, 500, 0, NodeFlags::empty());
    let hidden = tree.add_node(dir, ".data.txt", 700, 700, 0, NodeFlags::HIDDEN);
    let log = tree.add_node(tree.root, "alpha.log", 300, 300, 0, NodeFlags::empty());
    tree.finalize_rollups();

    let mut inputs = ViewInputs::default();
    let initial = inputs.prepare(&tree);
    assert_eq!(rows(&initial), [tree.root, dir, log]);
    assert_eq!(initial.top_files, [data, log]);
    assert_eq!(initial.ext_stats[0].logical_size, 500);

    inputs.sort = DiskSortSpec {
        column: DiskSortColumn::Name,
        descending: false,
    };
    inputs.ext_filter = Some(Arc::from(std::ffi::OsStr::new("log")));
    let sorted = inputs.prepare(&tree);
    assert_eq!(rows(&sorted), [tree.root, log, dir]);
    assert_eq!(sorted.top_files, [log]);

    inputs.filter_query = "data".into();
    inputs.show_hidden = true;
    let filtered = inputs.prepare(&tree);
    assert_eq!(rows(&filtered), [hidden, data]);
    assert!(filtered.top_files.is_empty());
    assert_eq!(filtered.ext_stats[0].logical_size, 1200);
    assert_eq!(filtered.ext_stats[1].ext, ".log");
}

#[test]
fn scan_replays_deletion_before_building_lists_and_rejects_stale_inputs() {
    let root = std::env::temp_dir().join(format!("fm-prepared-scan-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let gone = root.join("gone.txt");
    std::fs::write(&gone, "gone").unwrap();
    let mut tree = DiskTree::new_root("test", root.clone(), false);
    tree.add_node(tree.root, "gone.txt", 4, 4096, 0, NodeFlags::empty());
    let kept = tree.add_node(tree.root, "keep.log", 3, 4096, 0, NodeFlags::empty());
    tree.finalize_rollups();
    std::fs::remove_file(&gone).unwrap();
    let target = DiskScanTarget::Folder(root.clone());
    let scan = PreparedScan::build(
        Arc::new(tree),
        3,
        Some(&target),
        vec![gone],
        ViewInputs::default(),
    );
    let views = scan.views.as_ref().unwrap();
    assert_eq!(rows(views), [scan.tree.root, kept]);
    assert_eq!(views.top_files, [kept]);
    assert_eq!(views.ext_stats.len(), 1);
    assert_eq!(views.ext_stats[0].ext, ".log");
    let mut inputs = ViewInputs::default();
    assert!(!scan.needs_refresh(&inputs, false));
    assert!(scan.needs_refresh(&inputs, true));
    inputs.denied_only = true;
    assert!(scan.needs_refresh(&inputs, false));
    std::fs::remove_dir(&root).unwrap();
    let deleted = PreparedScan::build(scan.tree, 3, Some(&target), vec![root.clone()], inputs);
    assert_eq!(deleted.views.err(), Some(root));
}
