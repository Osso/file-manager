use super::listing_tests::assert_second_clash_row_previews_and_extracts_alone;
use super::*;

fn add_tar_member(builder: &mut tar::Builder<Vec<u8>>, name: &str, data: &[u8]) {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_cksum();
    builder.append_data(&mut header, name, data).unwrap();
}

#[test]
fn blocked_children_share_one_report_but_direct_clashes_keep_their_order() {
    let root = std::env::temp_dir().join(format!("fm_tar_conflicts_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    for name in ["z", "z/first", "a/child", "a", r"z\second", "a", "last"] {
        add_tar_member(&mut builder, name, b"data");
    }
    let path = root.join("conflicts.tar");
    std::fs::write(&path, builder.into_inner().unwrap()).unwrap();
    let out = root.join("out");
    let summary = extract_archive_entries(&path, &[], &out, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(summary.type_clashes, ["z", "a", "a"]);
    assert_eq!(summary.written, 3);
    for name in ["z", "a/child", "last"] {
        assert_eq!(std::fs::read(out.join(name)).unwrap(), b"data");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_first_matching_file_or_folder_determines_the_output_path() {
    let root = std::env::temp_dir().join(format!("fm_tar_select_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("select.tar");
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "dir/a", b"slash");
    add_tar_member(&mut builder, r"dir\a", b"backslash");
    add_tar_member(&mut builder, "other/b", b"extra");
    std::fs::write(&path, builder.into_inner().unwrap()).unwrap();
    let file = ArchivePath::file("dir/a", br"dir\a");
    let folder = ArchivePath::folder("dir");
    let out = root.join("file-first");
    let selected = [file.clone(), folder.clone(), file.clone()];
    let result =
        extract_archive_entries(&path, &selected, &out, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(result.written, 2);
    assert_eq!(std::fs::read(out.join("dir/a")).unwrap(), b"slash");
    assert_eq!(std::fs::read(out.join("a")).unwrap(), b"backslash");
    let out = root.join("folder-first");
    let mut skip = |_: &ExtractClash<'_>| Ok(None);
    let result =
        extract_archive_entries(&path, &[folder, file], &out, &mut skip, &no_cancel()).unwrap();
    assert_eq!(result.written, 1);
    assert_eq!(std::fs::read(out.join("dir/a")).unwrap(), b"slash");
    assert!(!out.join("a").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn nested_folder_selections_use_the_first_matching_parent() {
    let root = std::env::temp_dir().join(format!("fm_tar_dirs_order_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("nested.tar");
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "a/b/item", b"inside");
    add_tar_member(&mut builder, "ab/item", b"outside");
    std::fs::write(&path, builder.into_inner().unwrap()).unwrap();
    for (name, dirs, expected, count) in [
        ("outer", ["a", "a/b", "a"], "a/b/item", 1),
        ("inner", ["a/b", "a", "a/b"], "b/item", 1),
        ("root", ["", "a/b", "a"], "a/b/item", 2),
        ("shallow", ["a", "a", "a"], "a/b/item", 1),
        ("root-only", ["", "", ""], "a/b/item", 2),
    ] {
        let out = root.join(name);
        let selected = dirs.map(ArchivePath::folder);
        let result =
            extract_archive_entries(&path, &selected, &out, &mut no_clash, &no_cancel()).unwrap();
        assert_eq!(result.written, count);
        assert_eq!(std::fs::read(out.join(expected)).unwrap(), b"inside");
        assert_eq!(out.join("ab/item").try_exists().unwrap(), count == 2);
    }
    std::fs::remove_dir_all(root).unwrap();
}

fn add_tar_hard_link(builder: &mut tar::Builder<Vec<u8>>, name: &str, to: &str) {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Link);
    header.set_size(0);
    builder.append_link(&mut header, name, to).unwrap();
}

/// A backslash member name (`sub\note.txt`, one backslash) normalizes to the same
/// archive path as `sub/note.txt`: the second entry must be offered as a clash
/// (here: skipped), not silently replace the first. A hard link naming the first
/// stored name must still resolve to the first entry.
#[test]
fn tar_backslash_member_clashes_with_slash_member() {
    let root = std::env::temp_dir().join(format!("file_manager_tar_bs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "sub/note.txt", b"FIRST");
    add_tar_member(&mut builder, r"sub\note.txt", b"SECOND");
    add_tar_hard_link(&mut builder, "sub/hard.txt", "./sub/note.txt");
    let tar_path = root.join("clash.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();
    let out = root.join("out");
    let mut asked = 0;
    let mut skip = |_: &ExtractClash<'_>| {
        asked += 1;
        Ok(None)
    };
    let summary = extract_archive_entries(&tar_path, &[], &out, &mut skip, &no_cancel()).unwrap();
    use std::os::unix::fs::MetadataExt;
    let original = out.join("sub/note.txt");
    let linked = out.join("sub/hard.txt");
    assert_eq!((asked, summary.written), (1, 2));
    assert_eq!(std::fs::read(&original).unwrap(), b"FIRST");
    assert_eq!(
        original.metadata().unwrap().ino(),
        linked.metadata().unwrap().ino()
    );
    assert!(!out.join(r"sub\note.txt").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

fn write_clash_sevenz(path: &Path) {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let mut writer = ArchiveWriter::new(File::create(path).unwrap()).unwrap();
    for (name, data) in [
        ("sub/note.txt", &b"FIRST"[..]),
        (r"sub\note.txt", &b"SECOND"[..]),
    ] {
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(data))
            .unwrap();
    }
    writer.finish().unwrap();
}

/// The same backslash/slash collision in a 7z archive: the second entry must be
/// offered as a clash (here: skipped) and the first output stays intact.
#[test]
fn sevenz_backslash_member_clashes_with_slash_member() {
    let root = std::env::temp_dir().join(format!("file_manager_7z_bs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("clash.7z");
    write_clash_sevenz(&path);
    let out = root.join("out");
    let mut asked = 0;
    let mut skip = |_: &ExtractClash<'_>| {
        asked += 1;
        Ok(None)
    };
    let summary = extract_archive_entries(&path, &[], &out, &mut skip, &no_cancel()).unwrap();
    let got = (
        std::fs::read(out.join("sub/note.txt")).unwrap(),
        out.join(r"sub\note.txt").exists(),
    );
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!((asked, summary.written), (1, 1));
    assert_eq!(got, (b"FIRST".to_vec(), false));
}

/// Selecting the second TAR row (stored with a backslash) previews and extracts
/// only that entry: the slash-stored first row must not leak into either.
#[test]
fn selecting_the_second_tar_clash_row_previews_and_extracts_only_it() {
    let root = std::env::temp_dir().join(format!("file_manager_tar_sel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "sub/note.txt", b"FIRST");
    add_tar_member(&mut builder, r"sub\note.txt", b"SECOND");
    let tar_path = root.join("clash.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();
    assert_second_clash_row_previews_and_extracts_alone(&tar_path, &root.join("out"));
    std::fs::remove_dir_all(&root).unwrap();
}

/// Selecting the second 7z row (stored with a backslash) previews and extracts
/// only that entry: the slash-stored first row must not leak into either.
#[test]
fn selecting_the_second_sevenz_clash_row_previews_and_extracts_only_it() {
    let root = std::env::temp_dir().join(format!("file_manager_7z_sel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("clash.7z");
    write_clash_sevenz(&path);
    assert_second_clash_row_previews_and_extracts_alone(&path, &root.join("out"));
    std::fs::remove_dir_all(&root).unwrap();
}

fn self_named_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fm_{tag}_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    root
}

#[test]
fn a_password_marker_in_a_filename_does_not_request_a_password() {
    let root = self_named_root("password_marker");
    let name = "ARCHIVE_PASSWORD_REQUIRED:demo.zip";
    let path = root.join(name);
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    zip.start_file(name, SimpleFileOptions::default()).unwrap();
    zip.write_all(b"plain").unwrap();
    zip.finish().unwrap();
    assert_source_conflict(&path, &root);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_sevenz_source_conflict_in_a_password_folder_is_not_a_password_request() {
    let root = self_named_root("password_folder");
    let path = root.join("plain.7z");
    let mut writer = sevenz_rust2::ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("plain.7z"),
            Some(&b"plain"[..]),
        )
        .unwrap();
    writer.finish().unwrap();
    assert_source_conflict(&path, &root);
    std::fs::remove_dir_all(root).unwrap();
}

fn assert_source_conflict(path: &Path, root: &Path) {
    let mut overwrite = |clash: &ExtractClash<'_>| Ok(Some(clash.target.to_owned()));
    let err = extract_archive_entries(path, &[], root, &mut overwrite, &no_cancel()).unwrap_err();
    assert!(!is_archive_password_error(&err), "{err}");
    assert!(err.contains("source archive"), "{err}");
}

fn write_self_named_tar(root: &Path) -> PathBuf {
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "payload.tar", b"REPLACEMENT");
    let src = root.join("payload.tar");
    std::fs::write(&src, builder.into_inner().unwrap()).unwrap();
    src
}

/// A member named like its own source archive: choosing Overwrite (the target
/// itself) must error mentioning the source archive and leave its bytes intact,
/// even when the destination folder and the source are reached via symlinks.
#[test]
fn overwriting_own_source_archive_via_aliases_errors_and_preserves_it() {
    let root = self_named_root("tar_self_overwrite");
    let src = write_self_named_tar(&root);
    let original = std::fs::read(&src).unwrap();
    let alias_dir = root.join("alias");
    let alias_src = root.join("alias.tar");
    std::os::unix::fs::symlink(&root, &alias_dir).unwrap();
    std::os::unix::fs::symlink(&src, &alias_src).unwrap();
    let mut overwrite = |clash: &ExtractClash<'_>| Ok(Some(clash.target.to_path_buf()));
    let err = extract_archive_entries(&alias_src, &[], &alias_dir, &mut overwrite, &no_cancel())
        .unwrap_err();
    assert!(err.contains("source archive"), "{err}");
    assert_eq!(std::fs::read(&src).unwrap(), original);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn overwrite_replaces_a_separate_hard_link_but_not_the_source_archive() {
    let root = self_named_root("tar_self_links");
    let src = write_self_named_tar(&root);
    let original = std::fs::read(&src).unwrap();
    let out = root.join("out");
    std::fs::create_dir(&out).unwrap();
    let other = out.join("payload.tar");
    std::fs::hard_link(&src, &other).unwrap();
    let mut overwrite = |clash: &ExtractClash<'_>| Ok(Some(clash.target.to_path_buf()));
    let err = extract_archive_entries(&src, &[], &root, &mut overwrite, &no_cancel()).unwrap_err();
    assert!(err.contains("source archive"), "{err}");
    extract_archive_entries(&src, &[], &out, &mut overwrite, &no_cancel()).unwrap();
    assert_eq!(std::fs::read(&other).unwrap(), b"REPLACEMENT");
    assert_eq!(std::fs::read(&src).unwrap(), original);
    std::fs::remove_dir_all(root).unwrap();
}

/// Skip and Keep Both (a different sibling) for a member named like its own
/// source archive still work and leave the archive bytes intact.
#[test]
fn skip_and_keep_both_leave_own_source_archive_intact() {
    let root = self_named_root("tar_self_choices");
    let src = write_self_named_tar(&root);
    let original = std::fs::read(&src).unwrap();
    let mut skip = |_: &ExtractClash<'_>| Ok(None);
    let skipped = extract_archive_entries(&src, &[], &root, &mut skip, &no_cancel()).unwrap();
    assert_eq!(skipped.written, 0);
    assert_eq!(std::fs::read(&src).unwrap(), original);
    let sibling = root.join("payload (1).tar");
    let mut keep_both = |_: &ExtractClash<'_>| Ok(Some(sibling.clone()));
    let kept = extract_archive_entries(&src, &[], &root, &mut keep_both, &no_cancel()).unwrap();
    assert_eq!(kept.written, 1);
    assert_eq!(std::fs::read(&sibling).unwrap(), b"REPLACEMENT");
    assert_eq!(std::fs::read(&src).unwrap(), original);
    std::fs::remove_dir_all(root).unwrap();
}

/// The link got the bytes of the member that replaced its original.
#[test]
fn a_hard_link_to_a_replaced_member_is_refused() {
    let root = std::env::temp_dir().join(format!("fm_tar_replaced_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "sub/note.txt", b"FIRST");
    add_tar_member(&mut builder, r"sub\note.txt", b"SECOND");
    add_tar_hard_link(&mut builder, "sub/hard.txt", "sub/note.txt");
    let tar_path = root.join("clash.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();
    let out = root.join("out");
    let mut overwrite = |clash: &ExtractClash<'_>| Ok(Some(clash.target.to_path_buf()));
    let result = extract_archive_entries(&tar_path, &[], &out, &mut overwrite, &no_cancel());
    let linked = out.join("sub/hard.txt").exists();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(result.unwrap_err().contains("links to"));
    assert!(!linked);
}

/// The file took the folder's place, and the folder's files were left out.
#[test]
fn a_selected_folder_leaves_out_a_file_of_the_same_name() {
    let root = std::env::temp_dir().join(format!("fm_tar_twins_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    add_tar_member(&mut builder, "docs", b"a file");
    add_tar_member(&mut builder, "docs/readme.txt", b"wanted");
    let tar_path = root.join("twins.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();
    let out = root.join("out");
    let docs = [ArchivePath::folder("docs")];
    let summary =
        extract_archive_entries(&tar_path, &docs, &out, &mut no_clash, &no_cancel()).unwrap();
    let readme = std::fs::read(out.join("docs/readme.txt"));
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(readme.unwrap(), b"wanted");
    assert_eq!(summary.type_clashes, Vec::<String>::new());
}

/// A search can select a folder and an item in it; the ZIP is then made inside the folder.
#[test]
fn a_zip_made_inside_a_compressed_folder_leaves_itself_out() {
    let root = std::env::temp_dir().join(format!("fm_zip_self_{}", std::process::id()));
    let inner = root.join("folder/inner");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(inner.join("a.txt"), b"a").unwrap();
    let zip_path = inner.join("out.zip");
    let summary = compress_to_zip(&[root.join("folder")], &zip_path).unwrap();
    let zip = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
    let mut names: Vec<_> = zip
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect();
    names.sort();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(names, ["folder/", "folder/inner/", "folder/inner/a.txt"]);
    assert_eq!(summary.stored, 1);
}
