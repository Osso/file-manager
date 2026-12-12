use super::*;

#[test]
fn archive_detection_checks_only_the_ascii_suffix() {
    use ArchiveFormat::*;
    for (name, expected) in [
        (b"bad\xff.ZiP".as_slice(), Some(Zip)),
        (b"bad\xfe.7Z", Some(SevenZ)),
        (b"bad\xff.Tar", Some(Tar)),
        (b"bad\xff.TAR.gz", Some(TarGz)),
        (b"bad\xfe.TgZ", Some(TarGz)),
        (b"bad.zip\xff", None),
        (b"zip", None),
        (b".zip", Some(Zip)),
    ] {
        let path = Path::new(OsStr::from_bytes(name));
        assert_eq!(detect_archive_format(path), expected, "{path:?}");
    }
}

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

fn zip_with_stored_members(inside: &[u8], sibling: &str) -> Vec<u8> {
    let when = zip::DateTime::from_date_and_time(2024, 1, 1, 0, 0, 0).unwrap();
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(when);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer.start_file("inside.txt", options).unwrap();
    writer.write_all(inside).unwrap();
    writer.start_file(sibling, options).unwrap();
    writer.write_all(b"data").unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn an_in_place_zip_rewrite_with_restored_mtime_relists_new_contents() {
    let root = std::env::temp_dir().join(format!("fm_zip_inplace_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let archive = root.join("a.zip");
    let first = zip_with_stored_members(b"AAAA", "aaaa.txt");
    std::fs::write(&archive, &first).unwrap();
    let mtime = std::fs::metadata(&archive).unwrap().modified().unwrap();
    let list = |sibling: &str| {
        let rows = list_archive_dir(&archive, "").unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|e| e.name == sibling));
        rows.into_iter().find(|e| e.name == "inside.txt").unwrap()
    };
    let before = list("aaaa.txt");
    // Allow a filesystem clock tick before the in-place edit.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let second = zip_with_stored_members(b"BBBB", "bbbb.txt");
    assert_eq!(second.len(), first.len());
    std::fs::write(&archive, second).unwrap();
    File::open(&archive).unwrap().set_modified(mtime).unwrap();
    let after = list("bbbb.txt");
    std::fs::remove_dir_all(&root).unwrap();
    assert_ne!(after.preview_stamp, before.preview_stamp);
    assert_eq!(after.size, before.size);
    assert_eq!(after.modified_secs, before.modified_secs);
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

fn write_sevenz_dates(path: &Path, entries: &[(&str, i64)]) {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, NtTime};
    use std::time::{Duration, UNIX_EPOCH};
    let mut writer = ArchiveWriter::new(File::create_new(path).unwrap()).unwrap();
    for &(name, seconds) in entries {
        let delta = Duration::from_secs(seconds.unsigned_abs());
        let time = if seconds < 0 {
            UNIX_EPOCH - delta
        } else {
            UNIX_EPOCH + delta
        };
        let mut entry = ArchiveEntry::new_file(name);
        entry.has_last_modified_date = true;
        entry.last_modified_date = NtTime::try_from(time).unwrap();
        writer
            .push_archive_entry(entry, Some(&b"data"[..]))
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn archive_folders_use_the_latest_known_date_even_before_1970() {
    let path = std::env::temp_dir().join(format!("fm_dates_{}.7z", std::process::id()));
    write_sevenz_dates(
        &path,
        &[
            ("past/older", -32_000_000),
            ("past/newer", -14_256_000),
            ("past/unknown", 0),
            ("mixed/unknown", 0),
            ("mixed/known", -14_256_000),
            ("modern/known", 1_700_000_000),
            ("modern/out-of-range", 500_000_000_000),
            ("undated/file", 0),
        ],
    );
    let rows = list_archive_dir(&path, "").unwrap();
    std::fs::remove_file(path).unwrap();
    let date = |name: &str| {
        rows.iter()
            .find(|row| row.name == name)
            .unwrap()
            .modified_secs
    };
    assert_eq!(date("past"), -14_256_000);
    assert_eq!(date("mixed"), -14_256_000);
    assert_eq!(date("modern"), 1_700_000_000);
    assert_eq!(date("undated"), 0);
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

        let (bytes, _) = read_archive_entry_bytes(&path, &member("notes.txt"), 4096)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(bytes, text, "{name}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

fn assert_password_before_output(path: &Path, out: &Path) {
    let err = extract_archive_entries(path, &[], out, &mut no_clash, &no_cancel()).unwrap_err();
    assert!(is_archive_password_error(&err), "{err}");
    assert!(!out.try_exists().unwrap(), "{}", out.display());
}

fn encrypted_sevenz(path: &Path, encrypt_header: bool) {
    use sevenz_rust2::encoder_options::AesEncoderOptions;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod, Password};
    let mut writer = ArchiveWriter::new(File::create(path).unwrap()).unwrap();
    writer.set_encrypt_header(encrypt_header);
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
}

#[test]
fn an_encrypted_sevenz_asks_for_the_password_and_opens_with_it() {
    let root = std::env::temp_dir().join(format!("file_manager_7z_aes_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let out = root.join("out");
    let path = root.join("secret.7z");
    encrypted_sevenz(&path, true);
    assert_password_before_output(&path, &out);
    let missing = read_archive_entry_bytes(&path, &member("secret.txt"), 1024).unwrap_err();
    assert!(is_archive_password_error(&missing), "{missing}");
    set_archive_password(&path, "wrong".to_string());
    let wrong = read_archive_entry_bytes(&path, &member("secret.txt"), 1024).unwrap_err();
    assert!(is_archive_password_error(&wrong), "{wrong}");
    set_archive_password(&path, "hunter2".to_string());
    let (bytes, _) = read_archive_entry_bytes(&path, &member("secret.txt"), 1024).unwrap();
    assert_eq!(bytes, b"top secret");
    let data_only = root.join("data.7z");
    encrypted_sevenz(&data_only, false);
    assert_password_before_output(&data_only, &out);
    set_archive_password(&data_only, "hunter2".into());
    extract_archive_entries(&data_only, &[], &out, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(
        std::fs::read(out.join("secret.txt")).unwrap(),
        b"top secret"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_data_only_encrypted_sevenz_wrong_password_is_reported_for_preview_and_extraction() {
    let root = std::env::temp_dir().join(format!("fm_data_pw_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("data.7z");
    let out = root.join("out");
    // Data-only encryption: the header is readable, so the wrong password only
    // fails when the entry data is decoded (preview read and extraction).
    encrypted_sevenz(&path, false);
    set_archive_password(&path, "wrong".to_string());

    let preview = read_archive_entry_bytes(&path, &member("secret.txt"), 1024).unwrap_err();
    let extract =
        extract_archive_entries(&path, &[], &out, &mut no_clash, &no_cancel()).unwrap_err();
    for error in [preview, extract] {
        assert!(is_archive_password_error(&error), "{error}");
        let text = strip_archive_password_prefix(&error).to_ascii_lowercase();
        assert!(
            text.contains("password") && text.contains("damaged"),
            "{text}"
        );
    }
    assert!(!out.join("secret.txt").try_exists().unwrap());

    set_archive_password(&path, "hunter2".to_string());
    let (bytes, truncated) = read_archive_entry_bytes(&path, &member("secret.txt"), 1024).unwrap();
    assert!(!truncated);
    assert_eq!(bytes, b"top secret");
    let selected = [member("secret.txt")];
    let summary =
        extract_archive_entries(&path, &selected, &out, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(summary.written, 1);
    assert_eq!(
        std::fs::read(out.join("secret.txt")).unwrap(),
        b"top secret"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_data_only_encrypted_sevenz_write_error_is_not_a_password_request() {
    let root = std::env::temp_dir().join(format!("fm_data_pw_write_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("data.7z");
    encrypted_sevenz(&path, false);
    set_archive_password(&path, "hunter2".to_string());
    // Destination is a regular file, so extraction cannot create the folder.
    let dest_file = root.join("not_a_dir");
    std::fs::write(&dest_file, b"blocked").unwrap();
    let err =
        extract_archive_entries(&path, &[], &dest_file, &mut no_clash, &no_cancel()).unwrap_err();
    assert!(!is_archive_password_error(&err), "{err}");
    assert_eq!(std::fs::read(&dest_file).unwrap(), b"blocked");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn damaged_plain_sevenz_data_is_not_a_password_request_even_with_a_cached_password() {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};
    let root = std::env::temp_dir().join(format!("fm_plain_crc_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("plain.7z");
    let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
    writer.set_content_methods(vec![EncoderMethod::COPY.into()]);
    let data = b"plain contents";
    writer
        .push_archive_entry(ArchiveEntry::new_file("plain.txt"), Some(&data[..]))
        .unwrap();
    writer.finish().unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    let offset = bytes.windows(data.len()).position(|w| w == data).unwrap();
    bytes[offset] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    set_archive_password(&path, "unused".to_owned());
    let preview = read_archive_entry_bytes(&path, &member("plain.txt"), 1024).unwrap_err();
    let skipped = read_archive_entry_bytes(&path, &member("other.txt"), 1024).unwrap_err();
    let out = root.join("out");
    let extract =
        extract_archive_entries(&path, &[], &out, &mut no_clash, &no_cancel()).unwrap_err();
    for err in [preview, skipped, extract] {
        assert!(!is_archive_password_error(&err), "{err}");
        assert!(err.to_ascii_lowercase().contains("checksum"), "{err}");
    }
    assert!(!out.join("plain.txt").try_exists().unwrap());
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
    let result = read_archive_entry_bytes(&zip_path, &member("t.txt"), 1024);
    let err = result.unwrap_err();
    assert!(err.contains("authentication code"), "{err}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn encrypted_zip_waits_for_a_password_only_when_the_selection_needs_it() {
    let root = std::env::temp_dir().join(format!("fm_zip_prompt_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("locked.zip");
    let out = root.join("out");
    let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
    let plain = SimpleFileOptions::default();
    writer.add_directory("notes/", plain).unwrap();
    let locked = plain.with_aes_encryption(zip::AesMode::Aes256, "fixture");
    writer.start_file("notes/locked.txt", locked).unwrap();
    writer.write_all(b"inside").unwrap();
    writer.start_file("public.txt", plain).unwrap();
    writer.write_all(b"outside").unwrap();
    writer.finish().unwrap();
    assert_password_before_output(&path, &out);
    let selected = [member("public.txt")];
    extract_archive_entries(&path, &selected, &out, &mut no_clash, &no_cancel()).unwrap();
    set_archive_password(&path, "wrong".into());
    assert_password_before_output(&path, &root.join("retry"));
    assert_eq!(std::fs::read(out.join("public.txt")).unwrap(), b"outside");
    assert!(!out.join("notes").try_exists().unwrap());
    std::fs::remove_dir_all(root).unwrap();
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
    let missing_err = read_archive_entry_bytes(&zip_path, &member("notes/secret.txt"), 1024)
        .expect_err("expected password error without password");
    assert!(
        is_archive_password_error(&missing_err),
        "unexpected error: {missing_err}"
    );

    // Wrong password also triggers password-required error.
    set_archive_password(&zip_path, "wrong-pass".to_string());
    let wrong_err = read_archive_entry_bytes(&zip_path, &member("notes/secret.txt"), 1024)
        .expect_err("expected password error with wrong password");
    assert!(
        is_archive_password_error(&wrong_err),
        "unexpected error: {wrong_err}"
    );

    // Correct password unlocks both preview reading and extraction.
    set_archive_password(&zip_path, "hunter2".to_string());
    let (bytes, trunc) =
        read_archive_entry_bytes(&zip_path, &member("notes/secret.txt"), 1024).unwrap();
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
            read_archive_entry_bytes(&path, &member("a.txt"), 16).map(drop),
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

fn tar_with_paths(root: &Path, entries: &[(&[u8], &[u8])]) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    for &(name, body) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        builder
            .append_data(&mut header, OsStr::from_bytes(name), body)
            .unwrap();
    }
    let archive = root.join("names.tar");
    std::fs::write(&archive, builder.into_inner().unwrap()).unwrap();
    archive
}

#[test]
fn tar_preview_finds_a_shorter_name_with_repeated_separators_and_dots() {
    let path = std::env::temp_dir().join(format!("fm_tar_dots_{}.tar", std::process::id()));
    let mut builder = tar::Builder::new(File::create_new(&path).unwrap());
    // Write the stored spellings directly: set_path would normalize them first.
    for (name, data) in [("dir/longer.txt", b"old"), ("./dir//./a.txt", b"new")] {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_size(data.len() as u64);
        header.set_cksum();
        builder.append(&header, &data[..]).unwrap();
    }
    builder.finish().unwrap();
    let rows = list_archive_dir(&path, "dir").unwrap();
    let target = rows.iter().find(|row| row.name == "a.txt").unwrap();
    assert_eq!(member_path(target), &member("dir/a.txt"));
    let (bytes, truncated) = read_archive_entry_bytes(&path, member_path(target), 8).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(bytes, b"new");
    assert!(!truncated);
}

pub(super) fn member(name: &str) -> ArchivePath {
    ArchivePath::file(name, name.as_bytes())
}

pub(super) fn member_path(row: &FileEntry) -> &ArchivePath {
    let Location::Archive { inner_path, .. } = &row.location else {
        panic!("archive row without an archive location");
    };
    inner_path
}

fn extract_one(archive: &Path, row: &FileEntry, out: &Path) {
    let selection = std::slice::from_ref(member_path(row));
    let summary =
        extract_archive_entries(archive, selection, out, &mut no_clash, &no_cancel()).unwrap();
    assert_eq!(summary.written, 1);
    assert_eq!(std::fs::read_dir(out).unwrap().count(), 1);
}

/// Two rows can share one normalized path when one entry is stored with a
/// backslash instead of a slash: selecting the second row must preview and
/// extract only that entry, with no clash prompt (`no_clash` fails on any prompt).
pub(super) fn assert_second_clash_row_previews_and_extracts_alone(archive: &Path, out: &Path) {
    let rows = list_archive_dir(archive, "sub").unwrap();
    assert_eq!(rows.len(), 2, "{}", archive.display());
    assert_ne!(rows[0].location, rows[1].location);
    assert_eq!(
        member_path(&rows[0]).as_path(),
        member_path(&rows[1]).as_path()
    );
    let bodies: Vec<_> = rows
        .iter()
        .map(|row| {
            read_archive_entry_bytes(archive, member_path(row), 64)
                .unwrap()
                .0
        })
        .collect();
    assert_eq!(bodies, vec![b"FIRST".to_vec(), b"SECOND".to_vec()]);
    let summary = extract_archive_entries(
        archive,
        std::slice::from_ref(member_path(&rows[1])),
        out,
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(summary.written, 1);
    assert_eq!(std::fs::read(out.join("note.txt")).unwrap(), b"SECOND");
    assert_eq!(std::fs::read_dir(out).unwrap().count(), 1);
}

#[test]
fn tar_preview_and_extraction_distinguish_identical_labels() {
    let root = std::env::temp_dir().join(format!("fm_tar_bytes_{}", std::process::id()));
    let entries: [(&[u8], &[u8]); 3] = [
        (b"note-\x80.txt", b"ALPHA"),
        (b"note-\x81.txt", b"BETA"),
        ("note-�.txt".as_bytes(), b"GAMMA"),
    ];
    let archive = tar_with_paths(&root, &entries);
    let rows = list_archive_dir(&archive, "").unwrap();
    assert_eq!(rows.len(), entries.len());
    for (row, (name, body)) in rows.iter().zip(entries) {
        assert_eq!(row.name, "note-�.txt");
        assert_eq!(member_path(row).as_path().as_os_str().as_bytes(), name);
        let (bytes, truncated) = read_archive_entry_bytes(&archive, member_path(row), 64).unwrap();
        assert!(!truncated);
        assert_eq!(bytes, body);
    }
    let out = root.join("out");
    extract_one(&archive, &rows[1], &out);
    assert_eq!(
        std::fs::read(out.join(OsStr::from_bytes(entries[1].0))).unwrap(),
        b"BETA"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn synthesized_tar_folders_with_identical_labels_stay_separate() {
    let root = std::env::temp_dir().join(format!("fm_tar_dirs_{}", std::process::id()));
    let entries: [(&[u8], &[u8]); 2] = [
        (b"dir-\x80/a.txt", b"first"),
        (b"dir-\x81/b.txt", b"second"),
    ];
    let archive = tar_with_paths(&root, &entries);
    let top = list_archive_dir(&archive, "").unwrap();
    assert_eq!(top.len(), entries.len());
    for (row, (name, _)) in top.iter().zip(entries) {
        assert!(row.is_dir());
        assert_eq!(row.name, "dir-�");
        let inside = list_archive_dir(&archive, member_path(row).as_path()).unwrap();
        assert_eq!(inside.len(), 1);
        assert_eq!(
            member_path(&inside[0]).as_path().as_os_str().as_bytes(),
            name
        );
    }
    let out = root.join("out");
    extract_one(&archive, &top[1], &out);
    assert_eq!(
        std::fs::read(out.join(OsStr::from_bytes(entries[1].0))).unwrap(),
        b"second"
    );
    std::fs::remove_dir_all(root).unwrap();
}
