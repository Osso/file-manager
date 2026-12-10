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
