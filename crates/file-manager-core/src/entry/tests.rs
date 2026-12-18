use super::*;

#[test]
fn rejects_invalid_filenames() {
    assert!(validate_entry_name("").is_err());
    assert!(validate_entry_name("..").is_err());
    assert!(validate_entry_name("bad/name").is_err());
    assert!(validate_entry_name("tab\tname").is_err());
    assert_eq!(validate_entry_name("a: b?*.txt").unwrap(), "a: b?*.txt");
    assert_eq!(validate_entry_name("  Cargo.toml  ").unwrap(), "Cargo.toml");
    // Bytes are counted, not letters: 255 bytes fit (é is 2, € is 3), 258 do not.
    assert!(validate_entry_name(&"é€".repeat(51)).is_ok());
    assert_eq!(
        validate_entry_name(&"€".repeat(86)),
        Err("Name is 258 bytes long; the most is 255.".to_string())
    );
}

fn dummy_entry(name: &str, is_dir: bool, size: Option<u64>, mtime: i64) -> FileEntry {
    let ext = if is_dir {
        String::new()
    } else {
        name.rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default()
    };
    let (kind, type_label) = classify_extension(&ext, is_dir, false);
    FileEntry {
        name: name.to_string(),
        extension: ext,
        location: Location::local(format!("/data/{name}")),
        size,
        modified_secs: mtime,
        created_secs: mtime,
        flags: if is_dir {
            EntryFlags::IS_DIR
        } else {
            EntryFlags::empty()
        },
        kind,
        type_label,
        preview_stamp: Default::default(),
    }
}

#[test]
fn natural_sort_places_folders_first_and_orders_numbers() {
    let mut items = vec![
        dummy_entry("file10.txt", false, Some(10), 100),
        dummy_entry("file2.txt", false, Some(20), 200),
        dummy_entry("Zeta", true, None, 50),
        dummy_entry("alpha", true, None, 60),
    ];

    sort_entries(&mut items, SortSpec::default());
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["alpha", "Zeta", "file2.txt", "file10.txt"]);
}

#[test]
fn sorts_by_size_descending() {
    let mut items = vec![
        dummy_entry("small.bin", false, Some(100), 1),
        dummy_entry("huge.bin", false, Some(9999), 2),
        dummy_entry("folder", true, None, 3),
    ];
    let mut spec = SortSpec::default();
    spec.toggle_column(SortColumn::Size);
    assert!(spec.descending);

    sort_entries(&mut items, spec);
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["folder", "huge.bin", "small.bin"]);
}

#[test]
fn sorts_by_date_modified_chronologically_across_folders_and_files() {
    let mut items = vec![
        dummy_entry("old_folder", true, None, 100),
        dummy_entry("newest_file.zip", false, Some(50), 500),
        dummy_entry("mid_folder", true, None, 300),
        dummy_entry("oldest_file.txt", false, Some(10), 50),
    ];
    let mut spec = SortSpec::default();
    spec.toggle_column(SortColumn::Modified);
    assert!(spec.descending);

    sort_entries(&mut items, spec);
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "newest_file.zip",
            "mid_folder",
            "old_folder",
            "oldest_file.txt"
        ]
    );

    // Ascending mixes oldest first too.
    spec.toggle_column(SortColumn::Modified);
    assert!(!spec.descending);
    sort_entries(&mut items, spec);
    let asc_names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        asc_names,
        vec![
            "oldest_file.txt",
            "old_folder",
            "mid_folder",
            "newest_file.zip"
        ]
    );
}

#[test]
fn descending_name_sort_keeps_exact_duplicates_in_input_order() {
    let mut items = ["Été", "file2", "ete", "Été", "file02", "ETE"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| dummy_entry(name, false, Some(i as u64), 0))
        .collect::<Vec<_>>();
    let spec = SortSpec {
        descending: true,
        ..SortSpec::default()
    };
    sort_entries(&mut items, spec);
    let order: Vec<_> = items.iter().map(|item| item.size.unwrap()).collect();
    assert_eq!(order, [4, 1, 0, 3, 2, 5]);
}

#[test]
fn descending_metadata_ties_keep_ascending_natural_name_order() {
    for column in [SortColumn::Size, SortColumn::Modified, SortColumn::Type] {
        let mut items = ["É10", "é2", "e02", "E2", "漫画10", "漫画2"]
            .map(|name| dummy_entry(name, false, Some(1), 0));
        sort_entries(
            &mut items,
            SortSpec {
                column,
                descending: true,
                folders_first: false,
            },
        );
        assert_eq!(
            items.map(|e| e.name),
            ["E2", "é2", "e02", "É10", "漫画2", "漫画10"]
        );
    }
}

#[test]
fn accented_names_sort_with_their_base_letter() {
    let mut items = ["zeta", "étude", "alpha", "Été", "ete", "file10", "file2"]
        .map(|name| dummy_entry(name, false, Some(1), 0))
        .to_vec();
    sort_entries(&mut items, SortSpec::default());
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["alpha", "ete", "Été", "étude", "file2", "file10", "zeta"]
    );
}

#[test]
fn a_large_folder_sorts_by_name_and_keeps_duplicates_in_listing_order() {
    // Large enough for the parallel sort.
    let stems = ["Été", "ete", "file2", "file10", "漫画", "Zeta"];
    let mut items: Vec<_> = (0..6000)
        .map(|i| dummy_entry(stems[i * 7 % stems.len()], i % 5 == 0, Some(i as u64), 0))
        .collect();
    sort_entries(&mut items, SortSpec::default());
    for pair in items.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let order = b
            .is_dir()
            .cmp(&a.is_dir())
            .then_with(|| cmp_names(&a.name, &b.name));
        assert_ne!(order, Ordering::Greater, "{} before {}", a.name, b.name);
        if order == Ordering::Equal {
            assert!(a.size < b.size, "duplicates {} lost listing order", a.name);
        }
    }
}
