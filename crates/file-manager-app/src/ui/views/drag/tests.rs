use super::*;
use file_manager_core::{ArchivePath, EntryFlags, FileEntry, FileKind, Location};
use std::path::{Path, PathBuf};

fn entry(name: &str, location: Location) -> FileEntry {
    FileEntry {
        name: name.into(),
        extension: String::new(),
        location,
        size: Some(1),
        modified_secs: 0,
        created_secs: 0,
        flags: EntryFlags::empty(),
        kind: FileKind::Other,
        type_label: "File".into(),
        preview_stamp: Default::default(),
    }
}

fn local_entry(name: &str) -> FileEntry {
    entry(name, Location::local(format!("/dir/{name}")))
}

fn archive_entry(name: &str, archive: &Path, inner: ArchivePath) -> FileEntry {
    entry(
        name,
        Location::Archive {
            archive_path: archive.to_owned(),
            inner_path: inner,
        },
    )
}

fn drag_selection(entries: &[FileEntry]) -> DragSelection {
    DragSelection::from_locations(entries.iter().map(|entry| &entry.location))
}

#[test]
fn local_drag_preserves_order_duplicates_and_location_identity() {
    let selected = vec![
        local_entry("beta"),
        local_entry("delta"),
        local_entry("beta"),
    ];
    let selection = drag_selection(&selected);
    let expected = vec![
        PathBuf::from("/dir/beta"),
        PathBuf::from("/dir/delta"),
        PathBuf::from("/dir/beta"),
    ];
    let payload = build_drag_payload(&selection, &local_entry("beta"), true).unwrap();
    assert_eq!(payload.paths.resolve(), expected);
    assert_eq!(&*payload.label(), "3 items");
    let duplicate = build_drag_payload(&selection, &local_entry("beta"), false).unwrap();
    assert_eq!(&*duplicate.label(), "3 items");
    assert_eq!(duplicate.paths.resolve(), expected);
    let singleton = build_drag_payload(&selection, &local_entry("gamma"), false).unwrap();
    assert_eq!(singleton.paths.resolve(), [PathBuf::from("/dir/gamma")]);
    assert_eq!(&*singleton.label(), "gamma");
}

#[test]
fn archive_drag_stays_in_its_archive_and_preserves_order() {
    let a = PathBuf::from("/dir/a.zip");
    let b = PathBuf::from("/dir/b.zip");
    let a1 = ArchivePath::file("a1.txt", b"a1.txt");
    let b1 = ArchivePath::file("b1.txt", b"b1.txt");
    let a2 = ArchivePath::file("a2.txt", b"a2.txt");
    let a2_entry = archive_entry("a2.txt", &a, a2.clone());
    let selected = vec![
        archive_entry("a1.txt", &a, a1.clone()),
        archive_entry("b1.txt", &b, b1),
        archive_entry("a2.txt", &a, a2.clone()),
        archive_entry("a1.txt", &a, a1.clone()),
    ];
    let selection = drag_selection(&selected);
    let payload = build_archive_drag_payload(&selection, &a2_entry, true).unwrap();
    assert_eq!(payload.archive_path, a);
    drop(selection);
    assert_eq!(payload.inner_paths(), [a1.clone(), a2, a1]);
    assert_eq!(&*payload.label(), "Extract 3 items");
}

#[test]
fn archive_drag_matches_full_location_including_the_raw_key() {
    let archive = PathBuf::from("/dir/a.zip");
    let slash = ArchivePath::file("sub/note.txt", b"sub/note.txt");
    let backslash = ArchivePath::file("sub/note.txt", b"sub\\note.txt");
    let other = ArchivePath::file("other.txt", b"other.txt");
    let selected = vec![
        archive_entry("note.txt", &archive, slash.clone()),
        archive_entry("other.txt", &archive, other.clone()),
    ];
    let selection = drag_selection(&selected);
    let duplicate_entry = archive_entry("note.txt", &archive, slash.clone());
    let duplicate = build_archive_drag_payload(&selection, &duplicate_entry, false).unwrap();
    assert_eq!(duplicate.inner_paths(), [slash.clone(), other]);
    let raw_entry = archive_entry("note.txt", &archive, backslash.clone());
    let raw = build_archive_drag_payload(&selection, &raw_entry, false).unwrap();
    drop(selection);
    assert_eq!(raw.inner_paths(), [backslash]);
    assert_eq!(raw.inner_paths()[0].as_path(), slash.as_path());
    assert_eq!(raw.inner_paths()[0].file_key(), Some(&b"sub\\note.txt"[..]));
    assert_eq!(raw.archive_path, archive);
    assert_eq!(&*raw.label(), "Extract note.txt");
}
