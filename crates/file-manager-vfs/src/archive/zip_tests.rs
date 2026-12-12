use super::listing_tests::{assert_second_clash_row_previews_and_extracts_alone, member};
use super::*;

/// A compression cancelled before its first item leaves no ZIP behind.
#[test]
fn a_cancelled_compression_leaves_no_zip() {
    let root = std::env::temp_dir().join(format!("file_manager_zip_cancel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("ok.txt");
    std::fs::write(&source, b"ok").unwrap();
    let output = root.join("out.zip");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));

    let result = compress_to_zip_cancellable(&[source], &output, &cancel);

    assert_eq!(result.unwrap_err(), COMPRESS_CANCELLED);
    assert!(!output.exists() && partial_file(&root).is_none());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_failed_compression_leaves_no_zip_and_never_replaces_a_file() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("file_manager_zip_fail_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (readable, locked) = (root.join("ok.txt"), root.join("locked.txt"));
    std::fs::write(&readable, b"ok").unwrap();
    std::fs::write(&locked, b"secret").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let output = root.join("out.zip");

    let result = compress_to_zip(&[readable.clone(), locked.clone()], &output);

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(result.is_err());
    assert!(!output.exists() && partial_file(&root).is_none());
    std::fs::write(&output, b"someone else's").unwrap();
    assert!(compress_to_zip(&[readable], &output).is_err());
    assert_eq!(std::fs::read(&output).unwrap(), b"someone else's");
    assert!(partial_file(&root).is_none());
    std::fs::remove_dir_all(&root).unwrap();
}

/// Two selected items with one name are named, and no ZIP is left behind.
#[test]
fn compressing_two_items_with_one_name_names_both() {
    let root = std::env::temp_dir().join(format!("file_manager_zip_dup_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["d1", "d2"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
        std::fs::write(root.join(dir).join("same.txt"), dir).unwrap();
    }
    let out = root.join("out.zip");
    let sources = [root.join("d1/same.txt"), root.join("d2/same.txt")];
    let err = compress_to_zip(&sources, &out).unwrap_err();
    let zip_left = out.exists();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(
        err.contains("d1/same.txt") && err.contains("d2/same.txt"),
        "{err}"
    );
    assert!(!zip_left);
}

#[test]
fn compressing_keeps_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("file_manager_zip_meta_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tools")).unwrap();
    let script = root.join("tools/run.sh");
    std::fs::write(&script, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let zip_path = root.join("tools.zip");
    compress_to_zip(&[root.join("tools")], &zip_path).unwrap();

    let mut zip = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
    let entry = zip.by_name("tools/run.sh").unwrap();
    assert_eq!(entry.unix_mode().map(|m| m & 0o777), Some(0o755));
    drop(entry);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn compressing_leaves_out_sockets_and_names_that_are_not_utf8() {
    use std::ffi::OsStr;
    let root =
        std::env::temp_dir().join(format!("file_manager_zip_special_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("run");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kept.txt"), b"kept").unwrap();
    let bind = |name: &str| std::os::unix::net::UnixListener::bind(dir.join(name)).unwrap();
    let _sockets = (bind("agent.sock"), bind("other.sock"));
    let latin1 = dir.join(OsStr::from_bytes(b"caf\xe9.txt"));
    std::fs::write(&latin1, b"e acute").unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(OsStr::from_bytes(b"caf\xe9.txt"), &link).unwrap();

    let zip = root.join("run.zip");
    let mut summary = compress_to_zip(std::slice::from_ref(&dir), &zip).unwrap();
    summary.not_utf8.sort();
    assert_eq!(
        summary,
        ZipSummary {
            stored: 1,
            special_left_out: 2,
            not_utf8: vec![latin1.display().to_string(), link.display().to_string()],
        }
    );
    let names: Vec<String> = list_archive_dir(&zip, "run")
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["kept.txt"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn compressing_stores_symlinks_as_links_inside_folders_and_at_the_top() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("file_manager_zip_links_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let docs = root.join("src/docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("notes.txt"), b"notes").unwrap();
    symlink("notes.txt", docs.join("latest.txt")).unwrap();
    symlink("/nowhere/at/all", docs.join("dangling")).unwrap();
    symlink("docs", root.join("src/docs-link")).unwrap();
    symlink("../docs/notes.txt", docs.join("up")).unwrap();

    let zip = root.join("out.zip");
    let sources = [docs.clone(), root.join("src/docs-link")];
    assert_eq!(compress_to_zip(&sources, &zip).unwrap().stored, 5);

    let out = root.join("out");
    extract_archive_entries(&zip, &[], &out, &mut no_clash, &no_cancel()).unwrap();
    let link = |rel: &str| std::fs::read_link(out.join(rel)).unwrap();
    assert_eq!(link("docs/latest.txt"), PathBuf::from("notes.txt"));
    assert_eq!(link("docs/dangling"), PathBuf::from("/nowhere/at/all"));
    assert_eq!(link("docs-link"), PathBuf::from("docs"));
    assert_eq!(link("docs/up"), PathBuf::from("../docs/notes.txt"));
    assert_eq!(
        std::fs::read(out.join("docs/latest.txt")).unwrap(),
        b"notes"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn zip_times_are_local_time_when_compressing_and_reading() {
    let chicago = jiff::tz::TimeZone::get("America/Chicago").unwrap();
    let local = |h, mi| {
        let dt = zip::DateTime::from_date_and_time(2024, 11, 3, h, mi, 0).unwrap();
        zip_datetime_to_unix_in(dt, &chicago)
    };
    // 2024-11-03 00:30 CDT.
    assert_eq!(local(0, 30), Some(1_730_611_800));
    // 01:30 happens twice (CDT, then CST an hour later): the earlier one.
    assert_eq!(local(1, 30), Some(1_730_615_400));
    // 2024-03-10 02:30 was skipped by the change to CDT.
    let skipped = zip::DateTime::from_date_and_time(2024, 3, 10, 2, 30, 0).unwrap();
    assert_eq!(zip_datetime_to_unix_in(skipped, &chicago), None);

    let root = std::env::temp_dir().join(format!("file_manager_zip_time_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("old.txt");
    std::fs::write(&file, b"x").unwrap();
    // An even second: zip times have a two-second resolution.
    let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_765_000_000);
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(when)
        .unwrap();
    let zip_path = root.join("old.zip");
    compress_to_zip(std::slice::from_ref(&file), &zip_path).unwrap();
    let entries = list_archive_dir(&zip_path, "").unwrap();
    assert_eq!(entries[0].modified_secs, 1_765_000_000);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn compresses_browses_reads_and_extracts_zip_archive() {
    let root =
        std::env::temp_dir().join(format!("file_manager_archive_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let src_dir = root.join("src_data");
    std::fs::create_dir_all(src_dir.join("nested")).unwrap();
    std::fs::write(src_dir.join("readme.md"), b"# Hello Archive").unwrap();
    std::fs::write(src_dir.join("nested").join("code.rs"), b"fn ok() {}").unwrap();

    let zip_path = root.join("bundle.zip");
    let summary = compress_to_zip(std::slice::from_ref(&src_dir), &zip_path).unwrap();
    assert_eq!(summary.stored, 2);
    assert!(is_supported_archive(&zip_path));

    let top = list_archive_dir(&zip_path, "").unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].name, "src_data");
    assert!(top[0].is_dir());

    let inside = list_archive_dir(&zip_path, "src_data").unwrap();
    assert_eq!(inside.len(), 2);
    assert!(inside.iter().any(|e| e.name == "nested" && e.is_dir()));
    assert!(inside.iter().any(|e| e.name == "readme.md" && !e.is_dir()));

    let (bytes, trunc) =
        read_archive_entry_bytes(&zip_path, &member("src_data/nested/code.rs"), 1024).unwrap();
    assert!(!trunc);
    assert_eq!(bytes, b"fn ok() {}");

    let extract_dir = root.join("extracted");
    let extracted = extract_archive_entries(
        &zip_path,
        &[ArchivePath::folder("src_data/nested")],
        &extract_dir,
        &mut no_clash,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(extracted.written, 1);
    assert_eq!(
        std::fs::read_to_string(extract_dir.join("nested").join("code.rs")).unwrap(),
        "fn ok() {}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// A file of 4 GiB or more is written with zip64 sizes; the zip writer refuses it otherwise
/// ("Large file option has not been set"). The file is sparse, so it takes no disk space.
#[test]
fn compressing_a_file_of_4_gib_or_more() {
    let root = std::env::temp_dir().join(format!("file_manager_zip_large_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let big = root.join("big.img");
    let size = u64::from(u32::MAX) + 1;
    std::fs::File::create(&big).unwrap().set_len(size).unwrap();
    let output = root.join("big.zip");

    compress_to_zip(&[big], &output).unwrap();

    let entries = list_archive_dir(&output, "").unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].size, Some(size));
    std::fs::remove_dir_all(&root).unwrap();
}

fn partial_file(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|item| item.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "part"))
}

fn interrupt_compression(root: &Path) -> Result<(), String> {
    use std::process::Command;
    use std::time::{Duration, Instant};
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "archive::zip_tests::killing_compression_midway_leaves_no_saved_zip",
            "--nocapture",
        ])
        .env("FM_ZIP_KILL_ROOT", root)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let result = loop {
        if let Some(status) = child.try_wait().unwrap() {
            return Err(format!("ZIP child finished before interruption: {status}"));
        }
        if partial_file(root).is_some_and(|file| file.metadata().is_ok_and(|m| m.len() > 0)) {
            break Ok(());
        }
        if Instant::now() >= deadline {
            break Err("No ZIP bytes written before timeout".to_string());
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    result
}

#[test]
fn killing_compression_midway_leaves_no_saved_zip() {
    if let Some(root) = std::env::var_os("FM_ZIP_KILL_ROOT") {
        let root = PathBuf::from(root);
        compress_to_zip(&[root.join("sparse.bin")], &root.join("saved.zip")).unwrap();
        return;
    }
    let root = std::env::temp_dir().join(format!("fm_zip_kill_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    File::create(root.join("sparse.bin"))
        .unwrap()
        .set_len(1 << 30)
        .unwrap();
    let result = interrupt_compression(&root);
    let published = root.join("saved.zip").try_exists().unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    result.unwrap();
    assert!(
        !published,
        "a partial archive appeared under its final name"
    );
}

fn write_slash_clash_zip(path: &Path) {
    let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
    for (name, text) in [("sub/note.txt", "FIRST"), ("sub\\note.txt", "SECOND")] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn archive_preview_limits_keep_the_truncation_flag_and_allow_usize_max() {
    let path = std::env::temp_dir().join(format!("fm_preview_limit_{}.zip", std::process::id()));
    write_slash_clash_zip(&path);
    let read = |limit| read_archive_entry_bytes(&path, &member("sub/note.txt"), limit).unwrap();
    assert_eq!(read(0), (vec![], true));
    assert_eq!(read(4), (b"FIRS".to_vec(), true));
    assert_eq!(read(5), (b"FIRST".to_vec(), false));
    assert_eq!(read(usize::MAX), (b"FIRST".to_vec(), false));
    std::fs::remove_file(path).unwrap();
}

/// `sub/note.txt` and a literal `sub\note.txt` normalize to one file: the second entry
/// must clash at that path, not silently replace the first.
#[test]
fn zip_backslash_entry_clashes_at_its_normalized_path() {
    let root = std::env::temp_dir().join(format!("file_manager_zip_slash_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let zip_path = root.join("slash.zip");
    write_slash_clash_zip(&zip_path);
    let out = root.join("out");
    let mut asked = Vec::new();
    let mut keep_both = |clash: &ExtractClash<'_>| {
        asked.push(clash.target.to_path_buf());
        Ok(Some(clash.target.with_file_name("note (2).txt")))
    };
    extract_archive_entries(&zip_path, &[], &out, &mut keep_both, &no_cancel()).unwrap();
    let texts = (
        std::fs::read_to_string(out.join("sub/note.txt")).unwrap(),
        std::fs::read_to_string(out.join("sub/note (2).txt")).unwrap(),
    );
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(asked, [out.join("sub/note.txt")]);
    assert_eq!(texts, ("FIRST".to_string(), "SECOND".to_string()));
}

/// Selecting the second ZIP row previews and extracts only that entry: the
/// slash-stored first row must not leak into the preview or the output.
#[test]
fn selecting_the_second_zip_clash_row_previews_and_extracts_only_it() {
    let root = std::env::temp_dir().join(format!("file_manager_zip_sel_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let zip_path = root.join("slash.zip");
    write_slash_clash_zip(&zip_path);
    assert_second_clash_row_previews_and_extracts_alone(&zip_path, &root.join("out"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn zip_preview_skips_unrelated_damaged_headers_but_listing_checks_them() {
    let root =
        std::env::temp_dir().join(format!("file_manager_zip_damaged_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let zip_path = root.join("slash.zip");
    write_slash_clash_zip(&zip_path);
    let mut damaged = std::fs::read(&zip_path).unwrap();
    // Damage only the first local header. The central directory is intact.
    damaged[..4].copy_from_slice(b"BAD!");
    std::fs::write(&zip_path, &damaged).unwrap();
    let listing = list_archive_dir(&zip_path, "");
    let first = read_archive_entry_bytes(&zip_path, &member("sub/note.txt"), 1024);
    let second = read_archive_entry_bytes(&zip_path, &member(r"sub\note.txt"), 1024);
    let absent = read_archive_entry_bytes(&zip_path, &member("absent.txt"), 1024);
    std::fs::remove_dir_all(&root).unwrap();
    assert!(listing.is_err());
    assert!(first.is_err());
    assert_eq!(second.unwrap(), (b"SECOND".to_vec(), false));
    assert_eq!(
        absent.unwrap_err(),
        "Entry \"absent.txt\" not found in ZIP archive."
    );
}
