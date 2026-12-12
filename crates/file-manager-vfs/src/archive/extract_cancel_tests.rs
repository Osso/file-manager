use super::*;
use std::sync::atomic::Ordering;

fn cancel_zip(root_name: &str, entries: &[(&str, &[u8])]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("{root_name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(body).unwrap();
    }
    let zip_path = root.join("bundle.zip");
    std::fs::write(&zip_path, writer.finish().unwrap().into_inner()).unwrap();
    zip_path
}

#[test]
fn cancel_before_the_second_entry_keeps_the_first_and_starts_no_more() {
    let zip_path = cancel_zip(
        "file_manager_cancel_zip",
        &[("a.txt", b"aaa"), ("b.txt", b"bbb")],
    );
    let root = zip_path.parent().unwrap().to_path_buf();
    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("b.txt"), b"old b").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_on_b = cancel.clone();
    let err = extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |clash| {
            cancel_on_b.store(true, Ordering::Release);
            Ok(Some(clash.target.to_path_buf()))
        },
        &cancel,
    )
    .unwrap_err();
    assert!(err.starts_with(EXTRACT_CANCELLED), "{err}");
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"aaa");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"old b");
    assert_eq!(
        std::fs::read_dir(&dest).unwrap().count(),
        2,
        "no partial file"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cancelled_inside_a_file_copy_removes_the_partial_file() {
    let big = vec![b'x'; 3 * 1024 * 1024];
    let zip_path = cancel_zip("file_manager_cancel_mid", &[("big.bin", &big[..])]);
    let root = zip_path.parent().unwrap().to_path_buf();
    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("big.bin"), b"old").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_on_clash = cancel.clone();
    let err = extract_archive_entries(
        &zip_path,
        &[],
        &dest,
        &mut |clash| {
            cancel_on_clash.store(true, Ordering::Release);
            Ok(Some(clash.target.to_path_buf()))
        },
        &cancel,
    )
    .unwrap_err();
    assert!(err.starts_with(EXTRACT_CANCELLED), "{err}");
    assert_eq!(std::fs::read(dest.join("big.bin")).unwrap(), b"old");
    assert_eq!(
        std::fs::read_dir(&dest).unwrap().count(),
        1,
        "no partial file"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cancel_before_any_entry_writes_nothing() {
    let zip_path = cancel_zip("file_manager_cancel_pre", &[("a.txt", b"aaa")]);
    let root = zip_path.parent().unwrap().to_path_buf();
    let dest = root.join("dest");
    let cancel = Arc::new(AtomicBool::new(true));
    let err = extract_archive_entries(&zip_path, &[], &dest, &mut no_clash, &cancel).unwrap_err();
    assert_eq!(err, EXTRACT_CANCELLED);
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cancel_stops_a_tar_gz_between_entries() {
    let root = std::env::temp_dir().join(format!("file_manager_cancel_tgz_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let archive = root.join("bundle.tar.gz");
    {
        let gz = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(gz);
        for name in ["a.txt", "b.txt"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(3);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, name, &b"abc"[..]).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
    }
    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("b.txt"), b"old b").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_on_b = cancel.clone();
    let err = extract_archive_entries(
        &archive,
        &[],
        &dest,
        &mut |clash| {
            cancel_on_b.store(true, Ordering::Release);
            Ok(Some(clash.target.to_path_buf()))
        },
        &cancel,
    )
    .unwrap_err();
    assert!(err.starts_with(EXTRACT_CANCELLED), "{err}");
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"abc");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"old b");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cancelling_a_7z_before_writing_or_at_a_conflict_reports_cancellation() {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let root = std::env::temp_dir().join(format!("fm_7z_stop_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("bundle.7z");
    let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
    for name in ["one", "two"] {
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(&b"new"[..]))
            .unwrap();
    }
    writer.finish().unwrap();
    let out = root.join("out");
    let stopped = Arc::new(AtomicBool::new(true));
    let before = extract_archive_entries(&path, &[], &out, &mut no_clash, &stopped);
    let created = out.exists();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("one"), b"old").unwrap();
    let mut cancel = |_: &ExtractClash<'_>| Err(EXTRACT_CANCELLED.to_owned());
    let conflict = extract_archive_entries(&path, &[], &out, &mut cancel, &no_cancel());
    assert_eq!(std::fs::read(out.join("one")).unwrap(), b"old");
    assert!(!out.join("two").exists());
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(
        (before, created, conflict),
        (
            Err(EXTRACT_CANCELLED.to_owned()),
            false,
            Err(EXTRACT_CANCELLED.to_owned())
        )
    );
}

#[test]
fn cancel_inside_a_7z_file_removes_the_partial_file() {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let root = std::env::temp_dir().join(format!("file_manager_cancel_7z_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("bundle.7z");
    let big = vec![b'x'; 500_000];
    {
        let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
        writer
            .push_archive_entry(ArchiveEntry::new_file("big.bin"), Some(&big[..]))
            .unwrap();
        writer.finish().unwrap();
    }
    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("big.bin"), b"old").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_on_clash = cancel.clone();
    let err = extract_archive_entries(
        &path,
        &[],
        &dest,
        &mut |clash| {
            cancel_on_clash.store(true, Ordering::Release);
            Ok(Some(clash.target.to_path_buf()))
        },
        &cancel,
    )
    .unwrap_err();
    assert!(err.starts_with(EXTRACT_CANCELLED), "{err}");
    assert_eq!(std::fs::read(dest.join("big.bin")).unwrap(), b"old");
    assert_eq!(
        std::fs::read_dir(&dest).unwrap().count(),
        1,
        "no partial file"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// A reader that sets `cancel` after serving one chunk, so the copy loop sees the flag
/// only on its next iteration (INFERRED mid-file stop: the loop checks per chunk).
struct CancelAfterFirstChunk {
    served: bool,
    cancel: Arc<AtomicBool>,
}

impl std::io::Read for CancelAfterFirstChunk {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.served {
            return Ok(0);
        }
        self.served = true;
        let n = buf.len().min(1024);
        buf[..n].fill(b'x');
        self.cancel.store(true, Ordering::Release);
        Ok(n)
    }
}

#[test]
fn the_chunked_copy_stops_when_the_flag_is_set_mid_file() {
    use super::extract::copy_chunked;
    let root = std::env::temp_dir().join(format!("file_manager_copychunk_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("out.bin");
    let mut file = File::create(&path).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut reader = CancelAfterFirstChunk {
        served: false,
        cancel: cancel.clone(),
    };
    let err = copy_chunked(&mut reader, &mut file, &cancel).unwrap_err();
    drop(file);
    assert_eq!(err, EXTRACT_CANCELLED);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 1024);
    std::fs::remove_dir_all(&root).unwrap();
}
