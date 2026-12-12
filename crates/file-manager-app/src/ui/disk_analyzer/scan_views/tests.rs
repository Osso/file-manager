use super::*;
use file_manager_disk::{DiskSortColumn, NodeFlags};

struct Fixture {
    tree: DiskTree,
    zeta: NodeId,
    alpha_dir: NodeId,
    middle: NodeId,
    hidden_dir: NodeId,
    hidden_file: NodeId,
    ghost: NodeId,
    needle: NodeId,
    alpha_txt: NodeId,
    beta_log: NodeId,
    needle_deep: NodeId,
    song_mp3: NodeId,
}

fn fixture() -> Fixture {
    let mut tree = DiskTree::new_root("root", std::path::PathBuf::from("/"), false);
    let root = tree.root;
    let zeta = tree.add_node(root, "zeta", 0, 0, 0, NodeFlags::DIR);
    let needle = tree.add_node(zeta, "needle.txt", 100, 100, 10, NodeFlags::empty());
    let alpha_txt = tree.add_node(zeta, "alpha.txt", 300, 300, 30, NodeFlags::empty());
    let beta_log = tree.add_node(zeta, "beta.log", 250, 250, 20, NodeFlags::empty());
    let hidden_file = tree.add_node(zeta, ".hidden.txt", 1000, 1000, 40, NodeFlags::HIDDEN);
    let alpha_dir = tree.add_node(root, "alpha-dir", 0, 0, 0, NodeFlags::DIR);
    let nested = tree.add_node(alpha_dir, "nested", 0, 0, 0, NodeFlags::DIR);
    let needle_deep = tree.add_node(nested, "needle-deep.txt", 150, 150, 50, NodeFlags::empty());
    let song_mp3 = tree.add_node(nested, "song.mp3", 400, 400, 60, NodeFlags::empty());
    let middle = tree.add_node(root, "middle.txt", 200, 200, 15, NodeFlags::empty());
    let hidden_dir = tree.add_node(
        root,
        ".hidden-dir",
        0,
        0,
        0,
        NodeFlags::DIR | NodeFlags::HIDDEN,
    );
    let ghost = tree.add_node(hidden_dir, "ghost.txt", 5000, 5000, 70, NodeFlags::empty());
    tree.finalize_rollups();
    Fixture {
        tree,
        zeta,
        alpha_dir,
        middle,
        hidden_dir,
        hidden_file,
        ghost,
        needle,
        alpha_txt,
        beta_log,
        needle_deep,
        song_mp3,
    }
}

fn row_ids(rows: &[VisibleRow]) -> Vec<NodeId> {
    rows.iter().map(|row| row.id).collect()
}

#[test]
fn root_only_expanded_shows_children_sorted_by_size() {
    let fx = fixture();
    let inputs = ViewInputs::default();
    let views = inputs.prepare(&fx.tree);

    assert_eq!(
        row_ids(&views.visible_rows),
        vec![fx.tree.root, fx.zeta, fx.alpha_dir, fx.middle]
    );
    assert_eq!(
        views
            .visible_rows
            .iter()
            .map(|row| row.depth)
            .collect::<Vec<_>>(),
        vec![0, 1, 1, 1]
    );
    assert_eq!(
        views
            .visible_rows
            .iter()
            .map(|row| row.is_expanded)
            .collect::<Vec<_>>(),
        vec![true, false, false, false]
    );
    assert!(views.visible_rows[1].has_children);
}

#[test]
fn name_sort_orders_root_children_by_name() {
    let fx = fixture();
    let mut inputs = ViewInputs::default();
    inputs.sort = DiskSortSpec {
        column: DiskSortColumn::Name,
        descending: false,
    };
    let views = inputs.prepare(&fx.tree);

    assert_eq!(
        row_ids(&views.visible_rows),
        vec![fx.tree.root, fx.alpha_dir, fx.middle, fx.zeta]
    );
    assert_eq!(
        views.top_files,
        vec![
            fx.song_mp3,
            fx.alpha_txt,
            fx.beta_log,
            fx.middle,
            fx.needle_deep,
            fx.needle
        ]
    );
}

#[test]
fn filter_query_matches_nested_names_as_flat_rows() {
    let fx = fixture();
    let mut inputs = ViewInputs::default();
    inputs.filter_query = "needle".to_owned();
    let views = inputs.prepare(&fx.tree);

    assert_eq!(
        row_ids(&views.visible_rows),
        vec![fx.needle_deep, fx.needle]
    );
    assert!(
        views
            .visible_rows
            .iter()
            .all(|row| row.depth == 0 && !row.has_children && !row.is_expanded)
    );
    assert_eq!(views.top_files, vec![fx.needle_deep, fx.needle]);
}

#[test]
fn hidden_items_follow_show_hidden() {
    let fx = fixture();

    let views = ViewInputs::default().prepare(&fx.tree);
    assert_eq!(views.top_files[0], fx.song_mp3);
    let txt = views
        .ext_stats
        .iter()
        .find(|stat| stat.ext == ".txt")
        .expect(".txt stat");
    assert_eq!((txt.logical_size, txt.file_count), (750, 4));

    let mut inputs = ViewInputs::default();
    inputs.show_hidden = true;
    let shown = inputs.prepare(&fx.tree);
    assert_eq!(
        row_ids(&shown.visible_rows),
        vec![
            fx.tree.root,
            fx.hidden_dir,
            fx.zeta,
            fx.alpha_dir,
            fx.middle
        ]
    );
    assert_eq!(
        shown.top_files,
        vec![
            fx.ghost,
            fx.hidden_file,
            fx.song_mp3,
            fx.alpha_txt,
            fx.beta_log,
            fx.middle,
            fx.needle_deep,
            fx.needle
        ]
    );
    let txt = shown
        .ext_stats
        .iter()
        .find(|stat| stat.ext == ".txt")
        .expect(".txt stat");
    assert_eq!((txt.logical_size, txt.file_count), (6750, 6));
}

#[test]
fn extension_filter_only_affects_top_files() {
    let fx = fixture();
    let mut inputs = ViewInputs::default();
    inputs.ext_filter = Some(Arc::from(std::ffi::OsStr::new("txt")));
    let views = inputs.prepare(&fx.tree);

    assert_eq!(
        views.top_files,
        vec![fx.alpha_txt, fx.middle, fx.needle_deep, fx.needle]
    );
    assert_eq!(
        row_ids(&views.visible_rows),
        vec![fx.tree.root, fx.zeta, fx.alpha_dir, fx.middle]
    );
    assert_eq!(
        views
            .ext_stats
            .iter()
            .map(|stat| stat.ext.as_str())
            .collect::<Vec<_>>(),
        vec![".txt", ".mp3", ".log"]
    );
}

#[test]
fn extension_stats_ignore_other_filters() {
    let fx = fixture();
    let mut inputs = ViewInputs::default();
    inputs.filter_query = "needle".to_owned();
    inputs.ext_filter = Some(Arc::from(std::ffi::OsStr::new("txt")));
    inputs.denied_only = true;
    let views = inputs.prepare(&fx.tree);

    assert_eq!(
        views
            .ext_stats
            .iter()
            .map(|stat| (stat.ext.as_str(), stat.logical_size, stat.file_count))
            .collect::<Vec<_>>(),
        vec![(".txt", 750, 4), (".mp3", 400, 1), (".log", 250, 1)]
    );
}
