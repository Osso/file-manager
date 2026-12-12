use super::*;

#[test]
fn a_damaged_tar_header_is_an_error_not_a_shorter_listing() {
    let root = std::env::temp_dir().join(format!("file_manager_bad_tar_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    for name in ["a.txt", "b.txt"] {
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_cksum();
        builder.append_data(&mut header, name, &b"abc"[..]).unwrap();
    }
    let mut bytes = builder.into_inner().unwrap();
    // The second header starts after a.txt's header and its padded data block.
    bytes[1024] = b'X';
    let archive = root.join("bad.tar");
    std::fs::write(&archive, &bytes).unwrap();

    let err = list_archive_dir(&archive, "").unwrap_err();
    assert!(err.contains("checksum"), "{err}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_tar_gz_written_as_several_gzip_members_is_read_to_the_end() {
    use flate2::{Compression, write::GzEncoder};
    let root = std::env::temp_dir().join(format!("file_manager_multigz_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    for name in ["first.txt", "second.txt"] {
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, &b"data"[..])
            .unwrap();
    }
    let tar_bytes = builder.into_inner().unwrap();
    // As pigz --independent or bgzip write it: one tar stream in several gzip members.
    let (head, tail) = tar_bytes.split_at(512 * 2);
    let mut gz_bytes = Vec::new();
    for part in [head, tail] {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(part).unwrap();
        gz_bytes.extend(encoder.finish().unwrap());
    }
    let archive = root.join("multi.tar.gz");
    std::fs::write(&archive, gz_bytes).unwrap();

    let names: Vec<String> = list_archive_dir(&archive, "")
        .unwrap()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["first.txt", "second.txt"]);
    let summary = extract_archive_entries(
        &archive,
        &[],
        &root.join("out"),
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(summary.written, 2);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_archive_replaced_with_the_same_time_lists_its_new_contents() {
    let root = std::env::temp_dir().join(format!("file_manager_recache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let zip_with = |names: &[&str]| {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in names {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
        }
        writer.finish().unwrap().into_inner()
    };
    let zip_path = root.join("a.zip");
    let when = std::fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH);
    let write = |bytes: Vec<u8>| {
        let staged = root.join("staged.zip");
        std::fs::write(&staged, bytes).unwrap();
        File::options()
            .write(true)
            .open(&staged)
            .unwrap()
            .set_times(when)
            .unwrap();
        std::fs::rename(&staged, &zip_path).unwrap();
    };
    let names = || -> Vec<String> {
        list_archive_dir(&zip_path, "")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect()
    };
    write(zip_with(&["first.txt"]));
    assert_eq!(names(), ["first.txt"]);
    write(zip_with(&["second.txt"]));
    let listed = names();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(listed, ["second.txt"]);
}

#[test]
fn listing_a_folder_the_archive_lacks_is_an_error() {
    let root = std::env::temp_dir().join(format!("file_manager_no_folder_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src/sub")).unwrap();
    std::fs::write(root.join("src/sub/a.txt"), b"a").unwrap();
    let zip_path = root.join("a.zip");
    compress_to_zip(&[root.join("src")], &zip_path).unwrap();

    assert_eq!(list_archive_dir(&zip_path, "src/sub").unwrap().len(), 1);
    let err = list_archive_dir(&zip_path, "src/gone").unwrap_err();
    assert_eq!(err, "There is no folder \"src/gone\" in this archive.");
    assert!(
        list_archive_dir(&zip_path, "src/su").is_err(),
        "a name prefix is not a folder"
    );
    assert!(
        list_archive_dir(&zip_path, "src/sub/a.txt").is_err(),
        "a file is not a folder"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Archive rows carry the flags a local listing would: a dot name is hidden and has no
/// extension, a stored link is a link.
#[test]
fn archive_rows_are_flagged_like_local_ones() {
    let root = std::env::temp_dir().join(format!("file_manager_arch_flags_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let zip_path = root.join("flags.zip");
    {
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        for name in [".png", "photo.PNG", ".git/HEAD"] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.add_symlink("latest", "photo.PNG", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
    }
    let rows = list_archive_dir(&zip_path, "").unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let row = |name: &str| rows.iter().find(|e| e.name == name).unwrap();

    assert!(row(".git").is_hidden() && row(".git").is_dir());
    assert!(row(".png").is_hidden());
    assert_eq!(row(".png").extension, "");
    assert_eq!(row("photo.PNG").extension, "png");
    assert!(!row("photo.PNG").is_hidden());
    assert!(row("latest").is_symlink());
    assert_eq!(row("latest").kind, file_manager_core::FileKind::Symlink);
}

#[test]
fn sevenz_archives_packed_with_ppmd_bzip2_or_deflate_can_be_read() {
    use sevenz_rust2::encoder_options::{Bzip2Options, DeflateOptions, PpmdOptions};
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration};
    let root = std::env::temp_dir().join(format!("file_manager_7z_methods_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let text = b"seven zip text, seven zip text, seven zip text".repeat(20);
    let methods: [(&str, EncoderConfiguration); 3] = [
        ("ppmd", PpmdOptions::default().into()),
        ("bzip2", Bzip2Options::default().into()),
        ("deflate", DeflateOptions::default().into()),
    ];
    for (name, method) in methods {
        let path = root.join(format!("{name}.7z"));
        let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
        writer.set_content_methods(vec![method]);
        writer
            .push_archive_entry(ArchiveEntry::new_file("notes.txt"), Some(&text[..]))
            .unwrap();
        writer.finish().unwrap();

        let (bytes, _) = read_archive_entry_bytes(&path, "notes.txt", 4096)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(bytes, text, "{name}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_encrypted_sevenz_asks_for_the_password_and_opens_with_it() {
    use sevenz_rust2::encoder_options::AesEncoderOptions;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod, Password};
    let root = std::env::temp_dir().join(format!("file_manager_7z_aes_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("secret.7z");
    let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
    writer.set_content_methods(vec![
        AesEncoderOptions::new(Password::from("hunter2")).into(),
        EncoderMethod::LZMA2.into(),
    ]);
    writer
        .push_archive_entry(
            ArchiveEntry::new_file("secret.txt"),
            Some(&b"top secret"[..]),
        )
        .unwrap();
    writer.finish().unwrap();

    let missing = read_archive_entry_bytes(&path, "secret.txt", 1024).unwrap_err();
    assert!(is_archive_password_error(&missing), "{missing}");
    set_archive_password(&path, "wrong".to_string());
    let wrong = read_archive_entry_bytes(&path, "secret.txt", 1024).unwrap_err();
    assert!(is_archive_password_error(&wrong), "{wrong}");
    set_archive_password(&path, "hunter2".to_string());
    let (bytes, _) = read_archive_entry_bytes(&path, "secret.txt", 1024).unwrap();
    assert_eq!(bytes, b"top secret");
    std::fs::remove_dir_all(&root).unwrap();
}

/// RUSTSEC-2026-0545: zip before 9.0 returned AES entries without checking their
/// authentication code, so changed encrypted data was shown as the file's contents.
#[test]
fn a_changed_aes_entry_is_an_error_not_wrong_contents() {
    let root = std::env::temp_dir().join(format!("file_manager_aes_mac_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let zip_path = root.join("signed.zip");
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .with_aes_encryption(zip::AesMode::Aes256, "hunter2");
    writer.start_file("t.txt", options).unwrap();
    writer.write_all(b"pay 100 to alice").unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    // The entry ends with its 10-byte authentication code, just before the central directory.
    let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    bytes[central - 10 - 5] ^= 0x01;
    std::fs::write(&zip_path, &bytes).unwrap();

    set_archive_password(&zip_path, "hunter2".to_string());
    let result = read_archive_entry_bytes(&zip_path, "t.txt", 1024);
    let err = result.unwrap_err();
    assert!(err.contains("authentication code"), "{err}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn encrypted_zip_requires_password_and_unlocks_with_cached_secret() {
    let root = std::env::temp_dir().join(format!(
        "file_manager_enc_archive_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let zip_path = root.join("secret.zip");
    {
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .with_aes_encryption(zip::AesMode::Aes256, "hunter2");
        writer.start_file("notes/secret.txt", options).unwrap();
        writer.write_all(b"top secret payload").unwrap();
        writer.finish().unwrap();
    }

    // Listing filenames in an encrypted ZIP succeeds without needing the password first.
    let top = list_archive_dir(&zip_path, "").unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].name, "notes");

    // Reading without password reports a password-required error.
    let missing_err = read_archive_entry_bytes(&zip_path, "notes/secret.txt", 1024)
        .expect_err("expected password error without password");
    assert!(
        is_archive_password_error(&missing_err),
        "unexpected error: {missing_err}"
    );

    // Wrong password also triggers password-required error.
    set_archive_password(&zip_path, "wrong-pass".to_string());
    let wrong_err = read_archive_entry_bytes(&zip_path, "notes/secret.txt", 1024)
        .expect_err("expected password error with wrong password");
    assert!(
        is_archive_password_error(&wrong_err),
        "unexpected error: {wrong_err}"
    );

    // Correct password unlocks both preview reading and extraction.
    set_archive_password(&zip_path, "hunter2".to_string());
    let (bytes, trunc) = read_archive_entry_bytes(&zip_path, "notes/secret.txt", 1024).unwrap();
    assert!(!trunc);
    assert_eq!(bytes, b"top secret payload");

    let extract_dir = root.join("out");
    let extracted =
        extract_archive_entries(&zip_path, &[], &extract_dir, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(extracted.written, 1);
    assert_eq!(
        std::fs::read_to_string(extract_dir.join("notes").join("secret.txt")).unwrap(),
        "top secret payload"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// A 7z entry's kind comes from the Unix mode p7zip stores in the high 16 attribute bits:
/// FIFOs, character and block devices and sockets are left out; a regular file, a mode with
/// permissions only, or no Unix mode at all is a file.
#[test]
fn sevenz_special_entries_come_from_the_unix_mode() {
    let kind_for = |attributes: Option<u32>| {
        let entry = sevenz_rust2::ArchiveEntry {
            name: "e".to_string(),
            has_windows_attributes: attributes.is_some(),
            windows_attributes: attributes.unwrap_or(0),
            ..Default::default()
        };
        sevenz_raw_entry(&entry).kind
    };
    let unix = |mode: u32| Some((mode << 16) | 0x8000);
    for special in [0o010644, 0o020644, 0o060644, 0o140644] {
        assert_eq!(kind_for(unix(special)), EntryKind::Special, "{special:o}");
    }
    assert_eq!(kind_for(unix(0o120777)), EntryKind::Symlink(None));
    for file in [unix(0o100644), unix(0o644), None] {
        assert_eq!(kind_for(file), EntryKind::File, "{file:?}");
    }
}

/// A FIFO named like an archive is refused at once by listing, preview reads and
/// extraction: opening it to read would wait for a writer forever.
#[test]
fn a_fifo_named_like_an_archive_is_refused_not_waited_on() {
    let root = std::env::temp_dir().join(format!("file_manager_fifo_zip_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let fifo = root.join("x.zip");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let (tx, rx) = std::sync::mpsc::channel();
    let (path, dest) = (fifo.clone(), root.join("out"));
    std::thread::spawn(move || {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let results = [
            list_archive_dir(&path, "").map(drop),
            read_archive_entry_bytes(&path, "a.txt", 16).map(drop),
            extract_archive_entries(&path, &[], &dest, &mut |_| Ok(None), &cancel).map(drop),
        ];
        tx.send(results).unwrap();
    });
    let results = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("reading the FIFO as an archive must not block");
    for result in results {
        let err = result.unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// TAR names that differ only in non-UTF-8 bytes display alike but stay three entries:
/// row paths and preview reads are byte-exact, and extracting one writes only that one.
#[test]
fn not_utf8_tar_names_display_alike_but_list_read_and_extract_exactly() {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStrExt;
    let root = std::env::temp_dir().join(format!("file_manager_tar_bytes_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let names: [&[u8]; 3] = [
        b"note-\x80.txt",
        b"note-\x81.txt",
        "note-\u{fffd}.txt".as_bytes(),
    ];
    let bodies: [&[u8]; 3] = [b"ALPHA", b"BETA", b"GAMMA"];
    let mut builder = tar::Builder::new(Vec::new());
    for (name, body) in names.iter().zip(bodies) {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_cksum();
        builder
            .append_data(&mut header, OsStr::from_bytes(name), body)
            .unwrap();
    }
    let archive = root.join("notes.tar");
    std::fs::write(&archive, builder.into_inner().unwrap()).unwrap();

    let listed: Vec<&OsStr> = [
        b"note-\x80.txt".as_slice(),
        b"note-\x81.txt".as_slice(),
        "note-\u{fffd}.txt".as_bytes(),
    ]
    .iter()
    .map(|name| OsStr::from_bytes(name))
    .collect();
    let rows = list_archive_dir(&archive, "").unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.name == "note-\u{fffd}.txt"));
    let paths: Vec<&OsString> = rows
        .iter()
        .map(|row| {
            let Location::Archive { inner_path, .. } = &row.location else {
                panic!("archive row without an archive location");
            };
            inner_path.as_os_str()
        })
        .collect();
    assert_eq!(paths, listed);
    for (row, body) in rows.iter().zip(bodies) {
        let Location::Archive { inner_path, .. } = &row.location else {
            panic!("archive row without an archive location");
        };
        let (bytes, truncated) = read_archive_entry_bytes(&archive, inner_path, 64).unwrap();
        assert!(!truncated);
        assert_eq!(bytes, body);
    }

    let second = rows[1].location.clone();
    let Location::Archive { inner_path, .. } = &second else {
        panic!("archive row without an archive location");
    };
    let out = root.join("out");
    let summary = extract_archive_entries(
        &archive,
        std::slice::from_ref(inner_path),
        &out,
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(summary.written, 1);
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    assert_eq!(
        std::fs::read(out.join(OsStr::from_bytes(b"note-\x81.txt"))).unwrap(),
        b"BETA"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Synthesized folders `dir-\x80` and `dir-\x81` display alike but list and extract
/// separately: each folder row lists only its own file, and extracting one writes only it.
#[test]
fn synthesized_not_utf8_tar_folders_list_and_extract_separately() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let root = std::env::temp_dir().join(format!("file_manager_tar_dirs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    for (name, body) in [
        (&b"dir-\x80/inside.txt"[..], &b"eighty"[..]),
        (&b"dir-\x81/inside.txt"[..], &b"eighty-one"[..]),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_cksum();
        builder
            .append_data(&mut header, OsStr::from_bytes(name), body)
            .unwrap();
    }
    let archive = root.join("dirs.tar");
    std::fs::write(&archive, builder.into_inner().unwrap()).unwrap();

    let top = list_archive_dir(&archive, "").unwrap();
    assert_eq!(top.len(), 2);
    assert!(
        top.iter()
            .all(|row| row.name == "dir-\u{fffd}" && row.is_dir())
    );
    let folder_inner = |row: &FileEntry| {
        let Location::Archive { inner_path, .. } = &row.location else {
            panic!("archive row without an archive location");
        };
        inner_path.clone()
    };
    let inners: Vec<Vec<u8>> = top
        .iter()
        .map(|row| folder_inner(row).as_os_str().as_bytes().to_vec())
        .collect();
    assert_eq!(inners, [b"dir-\x80".to_vec(), b"dir-\x81".to_vec()]);

    for (row, body) in top.iter().zip([&b"eighty"[..], &b"eighty-one"[..]]) {
        let inside = list_archive_dir(&archive, folder_inner(row)).unwrap();
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0].name, "inside.txt");
        let (bytes, _) =
            read_archive_entry_bytes(&archive, folder_inner(row).join("inside.txt"), 64).unwrap();
        assert_eq!(bytes, body);
    }

    let out = root.join("out");
    let summary = extract_archive_entries(
        &archive,
        std::slice::from_ref(&folder_inner(&top[1])),
        &out,
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(summary.written, 1);
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    assert_eq!(
        std::fs::read(out.join(OsStr::from_bytes(b"dir-\x81")).join("inside.txt")).unwrap(),
        b"eighty-one"
    );
    std::fs::remove_dir_all(&root).unwrap();
}
