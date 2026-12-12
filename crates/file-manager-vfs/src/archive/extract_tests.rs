use super::listing_tests::member;
use super::*;

#[test]
fn clashing_files_go_where_the_resolver_says() {
    let root = std::env::temp_dir().join(format!("file_manager_clash_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), b"new a").unwrap();
    std::fs::write(src.join("b.txt"), b"new b").unwrap();
    std::fs::write(src.join("c.txt"), b"new c").unwrap();
    let zip_path = root.join("bundle.zip");
    compress_to_zip(
        &[src.join("a.txt"), src.join("b.txt"), src.join("c.txt")],
        &zip_path,
    )
    .unwrap();

    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(dest.join(name), b"old").unwrap();
    }
    let mut asked = Vec::new();
    let written = extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |clash| {
            let name = clash
                .target
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert_eq!(clash.size, 5, "{name}");
            asked.push(name.clone());
            Ok(match name.as_str() {
                "a.txt" => None,
                "b.txt" => Some(clash.target.to_path_buf()),
                _ => Some(dest.join("c (2).txt")),
            })
        },
        &no_cancel(),
    )
    .unwrap();

    assert_eq!(written.written, 2);
    assert_eq!(asked, ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"new b");
    assert_eq!(std::fs::read(dest.join("c.txt")).unwrap(), b"old");
    assert_eq!(std::fs::read(dest.join("c (2).txt")).unwrap(), b"new c");

    let err = extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |_| Err(EXTRACT_CANCELLED.to_string()),
        &no_cancel(),
    )
    .unwrap_err();
    assert_eq!(err, EXTRACT_CANCELLED);

    // Cancelled at the second clash, after a.txt was written: the error says it was kept.
    std::fs::remove_file(dest.join("a.txt")).unwrap();
    let err = extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |_| Err(EXTRACT_CANCELLED.to_string()),
        &no_cancel(),
    )
    .unwrap_err();
    assert_eq!(
        err,
        format!(
            "Extraction cancelled. (Kept the 1 item extracted before this in \"{}\".)",
            dest.display()
        )
    );
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"new a");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn extracted_files_keep_their_stored_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("file_manager_modes_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    writer
        .start_file("run.sh", options.unix_permissions(0o755))
        .unwrap();
    writer.write_all(b"#!/bin/sh\n").unwrap();
    writer
        .start_file("id_key", options.unix_permissions(0o600))
        .unwrap();
    writer.write_all(b"secret").unwrap();
    let zip_path = root.join("modes.zip");
    std::fs::write(&zip_path, writer.finish().unwrap().into_inner()).unwrap();

    let out = root.join("out");
    extract_archive_entries(&zip_path, &[], &out, &mut no_clash, &no_cancel()).unwrap();

    let mode = |name: &str| {
        std::fs::metadata(out.join(name))
            .unwrap()
            .permissions()
            .mode()
    };
    assert_ne!(mode("run.sh") & 0o100, 0, "the script stays executable");
    assert_eq!(mode("id_key") & 0o077, 0, "the key stays private");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_file_with_the_longest_allowed_name_is_extracted() {
    let root = std::env::temp_dir().join(format!("file_manager_long_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let name = "n".repeat(255);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file(name.as_str(), SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"long").unwrap();
    let zip_path = root.join("long.zip");
    std::fs::write(&zip_path, writer.finish().unwrap().into_inner()).unwrap();

    let out = root.join("out");
    extract_archive_entries(&zip_path, &[], &out, &mut no_clash, &no_cancel()).unwrap();

    assert_eq!(std::fs::read(out.join(&name)).unwrap(), b"long");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_failed_overwrite_keeps_the_original_and_leaves_no_partial_file() {
    let root = std::env::temp_dir().join(format!("file_manager_bad_crc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("dest")).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file("a.txt", options).unwrap();
    writer.write_all(b"the new contents").unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    let data = bytes.windows(3).position(|w| w == b"new").unwrap();
    bytes[data] ^= 0x01; // The checksum no longer matches.
    let zip_path = root.join("bad.zip");
    std::fs::write(&zip_path, &bytes).unwrap();
    let dest = root.join("dest");
    std::fs::write(dest.join("a.txt"), b"old").unwrap();

    let result = extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |clash| Ok(Some(clash.target.to_path_buf())),
        &no_cancel(),
    );

    assert!(result.is_err());
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old");
    assert_eq!(
        std::fs::read_dir(&dest).unwrap().count(),
        1,
        "no partial file is left"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn folders_and_files_never_replace_each_other_and_devices_are_left_out() {
    let root = std::env::temp_dir().join(format!("file_manager_kinds_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dest = root.join("dest");
    std::fs::create_dir_all(dest.join("y")).unwrap();
    std::fs::write(dest.join("x"), b"a file").unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    let mut add = |kind: tar::EntryType, name: &str, data: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, name, data).unwrap();
    };
    add(tar::EntryType::Directory, "x/", b"");
    add(tar::EntryType::Regular, "x/inner.txt", b"in");
    add(tar::EntryType::Regular, "y", b"a file named y");
    add(tar::EntryType::Fifo, "pipe", b"");
    add(tar::EntryType::Regular, "ok.txt", b"ok");
    let tar_path = root.join("kinds.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

    let summary =
        extract_archive_entries(&tar_path, &[], &dest, &mut no_clash, &no_cancel()).unwrap();

    assert_eq!(
        summary,
        ExtractSummary {
            written: 1,
            special_left_out: 1,
            type_clashes: vec!["x".to_string(), "y".to_string()],
            outside_left_out: Vec::new(),
        }
    );
    assert_eq!(std::fs::read(dest.join("x")).unwrap(), b"a file");
    assert!(dest.join("y").is_dir());
    assert_eq!(std::fs::read(dest.join("ok.txt")).unwrap(), b"ok");
    assert!(std::fs::symlink_metadata(dest.join("pipe")).is_err());
    std::fs::remove_dir_all(&root).unwrap();
}

fn tar_link(builder: &mut tar::Builder<Vec<u8>>, kind: tar::EntryType, name: &str, to: &str) {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_size(0);
    builder.append_link(&mut header, name, to).unwrap();
}

#[test]
fn tar_names_keep_their_bytes_and_a_repeated_path_takes_the_later_entry() {
    use std::ffi::OsStr;
    let root = std::env::temp_dir().join(format!("file_manager_tarnames_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    let mut add = |name: &[u8], data: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_cksum();
        builder
            .append_data(&mut header, OsStr::from_bytes(name), data)
            .unwrap();
    };
    // Latin-1 names: both read as "caf\u{FFFD}.txt" in UTF-8.
    add(b"dir/caf\xe9.txt", b"e acute");
    add(b"dir/caf\xe8.txt", b"e grave");
    add(b"dup.txt", b"old");
    add(b"dup.txt", b"new");
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Link);
    link.set_size(0);
    link.set_link_name(OsStr::from_bytes(b"dir/caf\xe9.txt"))
        .unwrap();
    link.set_cksum();
    builder
        .append_data(&mut link, "dir/hard.txt", &[][..])
        .unwrap();
    let tar_path = root.join("names.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

    let out = root.join("out");
    let summary =
        extract_archive_entries(&tar_path, &[], &out, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(summary.written, 5);
    let dir = out.join("dir");
    let read = |name: &[u8]| std::fs::read(dir.join(OsStr::from_bytes(name))).unwrap();
    assert_eq!(read(b"caf\xe9.txt"), b"e acute");
    assert_eq!(read(b"caf\xe8.txt"), b"e grave");
    assert_eq!(read(b"hard.txt"), b"e acute");
    assert_eq!(std::fs::read(out.join("dup.txt")).unwrap(), b"new");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn after_keep_both_a_repeated_entry_and_a_hard_link_use_the_kept_copy() {
    let root = std::env::temp_dir().join(format!("file_manager_keepboth_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("dup.txt"), "mine").unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    for data in [&b"old"[..], &b"new"[..]] {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_cksum();
        builder.append_data(&mut header, "dup.txt", data).unwrap();
    }
    tar_link(&mut builder, tar::EntryType::Link, "hard.txt", "dup.txt");
    let tar_path = root.join("dup.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

    let mut asked = 0;
    let mut keep_both = |clash: &ExtractClash<'_>| {
        asked += 1;
        Ok(Some(clash.target.with_file_name("dup (2).txt")))
    };
    extract_archive_entries(&tar_path, &[], &out, &mut keep_both, &no_cancel()).unwrap();
    assert_eq!(asked, 1);
    assert_eq!(
        std::fs::read_to_string(out.join("dup.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("dup (2).txt")).unwrap(),
        "new"
    );
    use std::os::unix::fs::MetadataExt;
    let ino = |name: &str| std::fs::metadata(out.join(name)).unwrap().ino();
    assert_eq!(ino("hard.txt"), ino("dup (2).txt"));
    let _ = std::fs::remove_dir_all(&root);
}

/// `a/x.txt` and `b/x.txt` extracted as a selection both ask for `x.txt`: the second is a
/// clash to resolve, not a silent replacement of the first.
#[test]
fn two_selected_entries_with_one_name_ask_before_the_second_is_written() {
    let root = std::env::temp_dir().join(format!("file_manager_leaf_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let zip_path = root.join("two.zip");
    {
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        for (name, text) in [("a/x.txt", "FROM-A"), ("b/x.txt", "FROM-B")] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }
    let out = root.join("out");
    let mut asked = Vec::new();
    let mut keep_both = |clash: &ExtractClash<'_>| {
        asked.push(clash.target.to_path_buf());
        Ok(Some(clash.target.with_file_name("x (2).txt")))
    };
    let selection = [member("a/x.txt"), member("b/x.txt")];
    extract_archive_entries(&zip_path, &selection, &out, &mut keep_both, &no_cancel()).unwrap();
    let texts = (
        std::fs::read_to_string(out.join("x.txt")).unwrap(),
        std::fs::read_to_string(out.join("x (2).txt")).unwrap(),
    );
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(asked, [out.join("x.txt")]);
    assert_eq!(texts, ("FROM-A".to_string(), "FROM-B".to_string()));
}

/// A hard link whose original was skipped on a clash, or comes later in the archive, is not
/// linked to the file already at that path: the extraction stops and names it.
#[test]
fn a_hard_link_to_an_original_not_written_here_is_an_error() {
    let root = std::env::temp_dir().join(format!("file_manager_hard_skip_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("target.txt"), "PREEXISTING").unwrap();
    let tar_of = |link_first: bool| {
        let mut builder = tar::Builder::new(Vec::new());
        let add_target = |builder: &mut tar::Builder<Vec<u8>>| {
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_cksum();
            builder
                .append_data(&mut header, "target.txt", &b"ARCH"[..])
                .unwrap();
        };
        if !link_first {
            add_target(&mut builder);
        }
        tar_link(&mut builder, tar::EntryType::Link, "link.txt", "target.txt");
        if link_first {
            add_target(&mut builder);
        }
        builder.into_inner().unwrap()
    };
    let tar_path = root.join("h.tar");
    std::fs::write(&tar_path, tar_of(false)).unwrap();
    let mut skip = |_: &ExtractClash<'_>| Ok(None);
    let skipped =
        extract_archive_entries(&tar_path, &[], &out, &mut skip, &no_cancel()).unwrap_err();
    let link_made = out.join("link.txt").exists();

    let fresh = root.join("fresh");
    std::fs::write(&tar_path, tar_of(true)).unwrap();
    let later =
        extract_archive_entries(&tar_path, &[], &fresh, &mut no_clash, &no_cancel()).unwrap_err();
    std::fs::remove_dir_all(&root).unwrap();

    assert!(skipped.contains("which was not extracted"), "{skipped}");
    assert!(!link_made);
    assert!(later.contains("which was not extracted"), "{later}");
}

#[test]
fn tar_and_zip_links_are_extracted_as_links() {
    let root = std::env::temp_dir().join(format!("file_manager_links_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(4);
    header.set_cksum();
    builder
        .append_data(&mut header, "pkg/real.txt", &b"real"[..])
        .unwrap();
    tar_link(
        &mut builder,
        tar::EntryType::Symlink,
        "pkg/soft.txt",
        "real.txt",
    );
    tar_link(
        &mut builder,
        tar::EntryType::Link,
        "pkg/hard.txt",
        "pkg/real.txt",
    );
    let tar_path = root.join("links.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

    let out = root.join("out");
    assert_eq!(
        extract_archive_entries(&tar_path, &[], &out, &mut no_clash, &no_cancel())
            .unwrap()
            .written,
        3
    );
    assert_eq!(
        std::fs::read_link(out.join("pkg/soft.txt")).unwrap(),
        PathBuf::from("real.txt")
    );
    assert_eq!(std::fs::read(out.join("pkg/soft.txt")).unwrap(), b"real");
    use std::os::unix::fs::MetadataExt;
    let ino = |name: &str| std::fs::metadata(out.join(name)).unwrap().ino();
    assert_eq!(ino("pkg/hard.txt"), ino("pkg/real.txt"));

    // Extracting only the pkg folder places the hard link's original below it too.
    let sub = root.join("sub");
    extract_archive_entries(
        &tar_path,
        &[ArchivePath::folder("pkg")],
        &sub,
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(std::fs::read(sub.join("pkg/hard.txt")).unwrap(), b"real");

    let zip_path = root.join("links.zip");
    {
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        zip.add_symlink("latest", "v2/app", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
    }
    let zout = root.join("zout");
    extract_archive_entries(&zip_path, &[], &zout, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(
        std::fs::read_link(zout.join("latest")).unwrap(),
        PathBuf::from("v2/app")
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn entries_that_would_land_outside_are_skipped_named_and_not_listed() {
    let root = std::env::temp_dir().join(format!("file_manager_dotdot_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let zip_path = root.join("evil.zip");
    let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
    for (name, body) in [
        ("a.txt", "a"),
        ("../escape.txt", "x"),
        ("sub/../../deep.txt", "x"),
        ("z.txt", "z"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    // tar refuses `..` in set_path, so the name goes straight into the header.
    let tar_path = root.join("evil.tar");
    let mut builder = tar::Builder::new(Vec::new());
    for name in ["a.txt", "../escape.txt", "z.txt"] {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_mode(0o644);
        header.set_size(1);
        header.set_cksum();
        builder.append(&header, &b"x"[..]).unwrap();
    }
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

    for (archive, outside) in [
        (&zip_path, vec!["../escape.txt", "sub/../../deep.txt"]),
        (&tar_path, vec!["../escape.txt"]),
    ] {
        let out = root.join("box").join("out");
        let summary =
            extract_archive_entries(archive, &[], &out, &mut no_clash, &no_cancel()).unwrap();
        assert_eq!(summary.written, 2, "{}", archive.display());
        assert_eq!(summary.outside_left_out, outside);
        assert!(out.join("a.txt").exists() && out.join("z.txt").exists());
        assert!(!root.join("box").join("escape.txt").exists());
        assert!(!root.join("box").join("deep.txt").exists());
        std::fs::remove_dir_all(root.join("box")).unwrap();

        let mut listed: Vec<String> = list_archive_dir(archive, "")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        listed.sort();
        assert!(!listed.contains(&"..".to_string()), "{listed:?}");
        assert!(listed.contains(&"a.txt".to_string()) && listed.contains(&"z.txt".to_string()));
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn nothing_is_written_through_a_link() {
    let root = std::env::temp_dir().join(format!("file_manager_link_esc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    tar_link(
        &mut builder,
        tar::EntryType::Symlink,
        "escape",
        outside.to_str().unwrap(),
    );
    let mut header = tar::Header::new_gnu();
    header.set_size(3);
    header.set_cksum();
    builder
        .append_data(&mut header, "escape/pwn.txt", &b"pwn"[..])
        .unwrap();
    let tar_path = root.join("evil.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();

    let out = root.join("out");
    let err =
        extract_archive_entries(&tar_path, &[], &out, &mut no_clash, &no_cancel()).unwrap_err();
    assert!(err.contains("through the link"), "{err}");
    assert!(!outside.join("pwn.txt").exists());

    // A hard link may not reach its original through a linked folder either: it only links
    // to what this extraction wrote.
    std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    tar_link(
        &mut builder,
        tar::EntryType::Symlink,
        "up",
        outside.to_str().unwrap(),
    );
    tar_link(
        &mut builder,
        tar::EntryType::Link,
        "copy.txt",
        "up/secret.txt",
    );
    let tar_path = root.join("hard.tar");
    std::fs::write(&tar_path, builder.into_inner().unwrap()).unwrap();
    let out = root.join("hard_out");
    let err =
        extract_archive_entries(&tar_path, &[], &out, &mut no_clash, &no_cancel()).unwrap_err();
    assert!(err.contains("which was not extracted"), "{err}");
    assert!(!out.join("copy.txt").exists());

    // A file replacing an existing link replaces the link, not the file it points to.
    let victim = outside.join("victim.txt");
    std::fs::write(&victim, b"keep").unwrap();
    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    std::os::unix::fs::symlink(&victim, dest.join("a.txt")).unwrap();
    let src = root.join("a.txt");
    std::fs::write(&src, b"new").unwrap();
    let zip_path = root.join("a.zip");
    compress_to_zip(std::slice::from_ref(&src), &zip_path).unwrap();
    extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |c| Ok(Some(c.target.to_path_buf())),
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"new");
    assert!(!dest.join("a.txt").is_symlink());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn sevenz_archives_list_read_and_extract_files_folders_and_links() {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let root = std::env::temp_dir().join(format!("file_manager_7z_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("bundle.7z");
    let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
    writer
        .push_archive_entry::<&[u8]>(ArchiveEntry::new_directory("docs"), None)
        .unwrap();
    writer
        .push_archive_entry(
            ArchiveEntry::new_file("docs/notes.txt"),
            Some(&b"seven zip"[..]),
        )
        .unwrap();
    // p7zip stores a link as its target text with the Unix mode in the high 16 bits.
    let mut link = ArchiveEntry::new_file("docs/latest.txt");
    link.has_windows_attributes = true;
    link.windows_attributes = (0o120_777 << 16) | 0x8000;
    writer
        .push_archive_entry(link, Some(&b"notes.txt"[..]))
        .unwrap();
    writer.finish().unwrap();

    let top = list_archive_dir(&path, "").unwrap();
    assert_eq!(
        (top.len(), top[0].name.as_str(), top[0].is_dir()),
        (1, "docs", true)
    );
    let (bytes, _) = read_archive_entry_bytes(&path, &member("docs/notes.txt"), 1024).unwrap();
    assert_eq!(bytes, b"seven zip");

    let out = root.join("out");
    assert_eq!(
        extract_archive_entries(&path, &[], &out, &mut no_clash, &no_cancel())
            .unwrap()
            .written,
        2
    );
    assert_eq!(
        std::fs::read_link(out.join("docs/latest.txt")).unwrap(),
        PathBuf::from("notes.txt")
    );
    assert_eq!(
        std::fs::read(out.join("docs/latest.txt")).unwrap(),
        b"seven zip"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn extracts_all_or_filtered_entries_from_tar_gz() {
    let root = std::env::temp_dir().join(format!("file_manager_tgz_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let archive = root.join("bundle.tar.gz");
    {
        let gz = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(gz);
        for (name, body) in [("docs/readme.txt", &b"read me"[..]), ("top.txt", b"top")] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, name, body).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
    }

    let all = root.join("all");
    assert_eq!(
        extract_archive_entries(&archive, &[], &all, &mut no_clash, &no_cancel())
            .unwrap()
            .written,
        2
    );
    assert_eq!(
        std::fs::read(all.join("docs/readme.txt")).unwrap(),
        b"read me"
    );
    assert_eq!(std::fs::read(all.join("top.txt")).unwrap(), b"top");

    let some = root.join("some");
    let extracted = extract_archive_entries(
        &archive,
        &[ArchivePath::folder("docs")],
        &some,
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(extracted.written, 1);
    assert_eq!(
        std::fs::read(some.join("docs/readme.txt")).unwrap(),
        b"read me"
    );
    assert!(!some.join("top.txt").exists());

    let _ = std::fs::remove_dir_all(&root);
}

/// A ZIP entry stored as a FIFO is left out and counted, as in a TAR, not made an empty file;
/// a mode with permissions only is still a file.
#[test]
fn a_zip_fifo_entry_is_left_out() {
    use std::io::Write as _;
    let root = std::env::temp_dir().join(format!("fm-zip-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dest = root.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let with_mode =
        |mode: u32| zip::write::SimpleFileOptions::default().external_attributes(mode << 16);
    zip.start_file("pipe", with_mode(0o010644)).unwrap();
    zip.start_file("plain.txt", with_mode(0o644)).unwrap();
    zip.write_all(b"plain").unwrap();
    let zip_path = root.join("kinds.zip");
    std::fs::write(&zip_path, zip.finish().unwrap().into_inner()).unwrap();

    let summary =
        extract_archive_entries(&zip_path, &[], &dest, &mut no_clash, &no_cancel()).unwrap();
    let pipe = std::fs::symlink_metadata(dest.join("pipe"));
    let plain = std::fs::read(dest.join("plain.txt"));
    std::fs::remove_dir_all(&root).unwrap();

    assert_eq!((summary.written, summary.special_left_out), (1, 1));
    assert!(pipe.is_err(), "the FIFO entry became {pipe:?}");
    assert_eq!(plain.unwrap(), b"plain");
}
