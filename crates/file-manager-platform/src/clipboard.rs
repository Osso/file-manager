//! File clipboard interoperability with Wayland/X11 desktop file managers.

use std::path::PathBuf;

/// File paths currently held on the OS clipboard together with Cut vs. Copy intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    pub paths: Vec<PathBuf>,
    pub is_cut: bool,
}

pub use linux::{clear_clipboard, get_clipboard_files, set_clipboard_files};

mod linux {
    use super::ClipboardFiles;
    use std::io::{self, Read};
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::{Mutex, MutexGuard, TryLockError, mpsc};
    use std::time::{Duration, Instant};
    use wl_clipboard_rs::{copy, paste};

    const GNOME_FILES: &str = "x-special/gnome-copied-files";
    const URI_LIST: &str = "text/uri-list";
    const KDE_CUT: &str = "application/x-kde-cutselection";
    const TEXT_UTF8: &str = "text/plain;charset=utf-8";
    const TEXT: &str = "text/plain";
    /// Upper bound for a clipboard read or write; both run on the UI thread's behalf.
    const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(2);
    static READ_LOCK: Mutex<()> = Mutex::new(());
    static WRITE_LOCK: Mutex<()> = Mutex::new(());

    /// Holds `lock` unless another clipboard call holds it. A call that panicked leaves it
    /// poisoned; it guards no data, so it is taken anyway rather than refusing every later call.
    fn try_hold(lock: &'static Mutex<()>) -> Option<MutexGuard<'static, ()>> {
        match lock.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    pub fn set_clipboard_files(paths: &[PathBuf], is_cut: bool) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        let formats = encode_formats(paths, is_cut)?;
        let deadline = Instant::now() + CLIPBOARD_TIMEOUT;
        run_with_deadline("file-clipboard-write", deadline, move || {
            // `copy_multi` waits for the compositor without a timeout. Do not allow
            // repeated copy requests to accumulate blocked writers.
            let Some(_guard) = try_hold(&WRITE_LOCK) else {
                return Err("A Wayland clipboard write is still in progress".into());
            };
            // Without an explicit plain-text offer, wl-clipboard-rs would publish
            // the first text/* source (our URI list) as plain text instead.
            let mut options = copy::Options::new();
            options.omit_additional_text_mime_types(!formats.iter().any(|(mime, _)| *mime == TEXT));
            let sources = formats.into_iter().map(mime_source).collect();
            options
                .copy_multi(sources)
                .map_err(|err| format!("Cannot write Wayland file clipboard: {err}"))
        })
    }

    /// Empties the clipboard, as after cut files are pasted.
    pub fn clear_clipboard() -> Result<(), String> {
        let deadline = Instant::now() + CLIPBOARD_TIMEOUT;
        run_with_deadline("file-clipboard-clear", deadline, move || {
            let Some(_guard) = try_hold(&WRITE_LOCK) else {
                return Err("A Wayland clipboard write is still in progress".into());
            };
            copy::clear(copy::ClipboardType::Regular, copy::Seat::All)
                .map_err(|err| format!("Cannot empty the Wayland clipboard: {err}"))
        })
    }

    /// Runs a blocking clipboard operation on a worker thread and waits at most until
    /// `deadline`. A timed-out worker keeps running and its late result is dropped.
    fn run_with_deadline<T: Send + 'static>(
        thread_name: &str,
        deadline: Instant,
        operation: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || drop(send.send(operation())))
            .map_err(|err| format!("Cannot start {thread_name} thread: {err}"))?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        receive
            .recv_timeout(remaining)
            .map_err(|err| format!("Wayland clipboard did not respond ({thread_name}): {err}"))?
    }

    fn mime_source((mime_type, contents): (&str, String)) -> copy::MimeSource {
        copy::MimeSource {
            source: copy::Source::Bytes(contents.into_bytes().into_boxed_slice()),
            mime_type: copy::MimeType::Specific(mime_type.to_owned()),
        }
    }

    /// The clipboard formats for `paths`. Plain text, one path per line, is offered only when
    /// every path is UTF-8 without a line break; otherwise the text would name other files.
    fn encode_formats(
        paths: &[PathBuf],
        is_cut: bool,
    ) -> Result<Vec<(&'static str, String)>, String> {
        let bytes = checked_path_bytes(paths)?;
        let intent = if is_cut { "cut" } else { "copy" };
        let mut gnome =
            String::with_capacity(intent.len() + bytes + paths.len() * "\nfile://".len());
        let mut uris = String::with_capacity(bytes + paths.len() * "file://\r\n".len());
        gnome.push_str(intent);
        for path in paths {
            gnome.push('\n');
            let start = gnome.len();
            crate::linux_desktop::append_file_uri(&mut gnome, path);
            uris.push_str(&gnome[start..]);
            uris.push_str("\r\n");
        }
        let mut formats = vec![
            (GNOME_FILES, gnome),
            (URI_LIST, uris),
            (KDE_CUT, if is_cut { "1" } else { "0" }.to_owned()),
        ];
        let text_paths: Option<Vec<&str>> = paths
            .iter()
            .map(|path| path.to_str().filter(|text| !text.contains(['\r', '\n'])))
            .collect();
        if let Some(text_paths) = text_paths {
            let text = text_paths.join("\n");
            formats.push((TEXT_UTF8, text.clone()));
            formats.push((TEXT, text));
        }
        Ok(formats)
    }

    /// Validate before allocating the offers. Escapes may expand the byte count.
    fn checked_path_bytes(paths: &[PathBuf]) -> Result<usize, String> {
        let mut total = 0;
        for path in paths {
            let bytes = path.as_os_str().as_bytes();
            if !path.is_absolute() || bytes.contains(&0) {
                return Err(format!(
                    "Clipboard path must be an absolute file path: {}",
                    path.display()
                ));
            }
            total += bytes.len();
        }
        Ok(total)
    }

    fn parse_uri_list(text: &str, is_cut: bool) -> Option<ClipboardFiles> {
        let uris = text.lines().filter(|line| !line.starts_with('#'));
        let paths: Vec<_> = uris
            .filter_map(crate::linux_desktop::file_uri_to_path)
            .collect();
        if paths.is_empty() {
            return None;
        }
        Some(ClipboardFiles { paths, is_cut })
    }

    fn parse_gnome_files(text: &str) -> Option<ClipboardFiles> {
        let (intent, uris) = text.split_once('\n')?;
        let is_cut = match intent.trim_end_matches('\r') {
            "cut" => true,
            "copy" => false,
            _ => return None,
        };
        parse_uri_list(uris, is_cut)
    }

    fn parse_kde_cut(contents: Option<&str>) -> bool {
        contents.is_some_and(|text| text.trim() == "1")
    }

    pub fn get_clipboard_files() -> Result<Option<ClipboardFiles>, String> {
        let deadline = Instant::now() + CLIPBOARD_TIMEOUT;
        run_with_deadline("file-clipboard-read", deadline, move || {
            // The library's Wayland roundtrips have no timeout. Do not allow
            // repeated paste requests to accumulate blocked readers.
            let Some(_guard) = try_hold(&READ_LOCK) else {
                return Err("A Wayland clipboard read is still in progress".into());
            };
            read_files(|mime| read_mime(mime, deadline))
        })
    }

    /// The files on the clipboard, `read` giving the contents of one format: the GNOME format
    /// when offered (an invalid one is no files, with no URI-list retry), otherwise the URI list
    /// with the KDE cut flag. Plain text is never a file list.
    fn read_files(
        mut read: impl FnMut(&str) -> Result<Option<String>, String>,
    ) -> Result<Option<ClipboardFiles>, String> {
        if let Some(gnome) = read(GNOME_FILES)? {
            return Ok(parse_gnome_files(&gnome));
        }
        let Some(uris) = read(URI_LIST)? else {
            return Ok(None);
        };
        let is_cut = parse_kde_cut(read(KDE_CUT)?.as_deref());
        // Each read takes the clipboard as it is then: the flag of a later cut would move the
        // files of an earlier copy.
        if is_cut && read(URI_LIST)?.as_ref() != Some(&uris) {
            return Err("The clipboard changed during the paste. Paste again.".into());
        }
        Ok(parse_uri_list(&uris, is_cut))
    }

    fn read_mime(mime: &str, deadline: Instant) -> Result<Option<String>, String> {
        let result = paste::get_contents(
            paste::ClipboardType::Regular,
            paste::Seat::Unspecified,
            paste::MimeType::Specific(mime),
        );
        let (mut pipe, _) = match result {
            Ok(contents) => contents,
            Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => return Ok(None),
            Err(err) => {
                return Err(format!(
                    "Cannot read Wayland clipboard format {mime}: {err}"
                ));
            }
        };
        let bytes = read_until_deadline(&mut pipe, deadline)
            .map_err(|err| format!("Cannot read Wayland clipboard format {mime}: {err}"))?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|err| format!("Invalid UTF-8 in Wayland clipboard format {mime}: {err}"))
    }

    fn read_until_deadline(
        pipe: &mut (impl Read + AsRawFd),
        deadline: Instant,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        loop {
            wait_for_pipe(pipe.as_raw_fd(), deadline)?;
            match pipe.read(&mut chunk) {
                Ok(0) => return Ok(bytes),
                Ok(count) => bytes.extend_from_slice(&chunk[..count]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
    }

    fn wait_for_pipe(fd: std::os::fd::RawFd, deadline: Instant) -> io::Result<()> {
        let mut poll_fd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            // SAFETY: poll_fd is valid writable storage for exactly one pollfd.
            let result = unsafe { libc::poll(&mut poll_fd, 1, remaining.as_millis() as i32 + 1) };
            match result {
                0 => return Err(io::ErrorKind::TimedOut.into()),
                1 => return Ok(()),
                _ => {
                    let err = io::Error::last_os_error();
                    if err.kind() != io::ErrorKind::Interrupted {
                        return Err(err);
                    }
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        /// A clipboard call that panicked while holding its lock must not make every later
        /// copy or paste fail with "still in progress".
        #[test]
        fn a_lock_left_by_a_panicked_call_is_taken_and_a_held_one_is_not() {
            static LOCK: Mutex<()> = Mutex::new(());
            let panicked = std::thread::spawn(|| {
                let _guard = LOCK.lock().unwrap();
                panic!("clipboard call failed");
            })
            .join();
            assert!(panicked.is_err() && LOCK.is_poisoned());
            let held = try_hold(&LOCK);
            assert!(held.is_some());
            assert!(try_hold(&LOCK).is_none(), "a held lock is still refused");
        }

        #[test]
        fn encodes_interoperable_formats() {
            let paths = [PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/é%#?.txt")];
            let formats = encode_formats(&paths, true).unwrap();
            assert_eq!(
                formats,
                [
                    (
                        GNOME_FILES,
                        "cut\nfile:///tmp/a%20b\nfile:///tmp/%C3%A9%25%23%3F.txt".into()
                    ),
                    (
                        URI_LIST,
                        "file:///tmp/a%20b\r\nfile:///tmp/%C3%A9%25%23%3F.txt\r\n".into()
                    ),
                    (KDE_CUT, "1".into()),
                    (TEXT_UTF8, "/tmp/a b\n/tmp/é%#?.txt".into()),
                    (TEXT, "/tmp/a b\n/tmp/é%#?.txt".into()),
                ]
            );
            let copy = encode_formats(&paths, false).unwrap();
            assert_eq!(
                copy[0].1,
                "copy\nfile:///tmp/a%20b\nfile:///tmp/%C3%A9%25%23%3F.txt"
            );
            assert_eq!(copy[2].1, "0");
            let invalid = [
                PathBuf::from("/ok"),
                PathBuf::from("relative"),
                PathBuf::from("/bad\0"),
            ];
            assert_eq!(
                encode_formats(&invalid, false).unwrap_err(),
                "Clipboard path must be an absolute file path: relative"
            );
            assert!(encode_formats(&invalid[2..], true).is_err());
            // A name that is not UTF-8, or has a line break, is offered as URIs only.
            for odd in [
                PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/\xff.txt".to_vec())),
                PathBuf::from("/tmp/two\nlines"),
            ] {
                let mimes: Vec<_> = encode_formats(&[odd], false)
                    .unwrap()
                    .into_iter()
                    .map(|(mime, _)| mime)
                    .collect();
                assert_eq!(mimes, [GNOME_FILES, URI_LIST, KDE_CUT]);
            }
        }

        #[test]
        fn carriage_returns_survive_file_copy_without_ambiguous_text() {
            let paths = [PathBuf::from("/a\r"), PathBuf::from("/b\rc")];
            assert_eq!(
                encode_formats(&paths, false).unwrap(),
                [
                    (GNOME_FILES, "copy\nfile:///a%0D\nfile:///b%0Dc".into()),
                    (URI_LIST, "file:///a%0D\r\nfile:///b%0Dc\r\n".into()),
                    (KDE_CUT, "0".into()),
                ]
            );
        }

        #[test]
        fn parses_only_local_file_uris() {
            let text = "# list\r\nfile:///tmp/a%20b\r\nfile://localhost/tmp/%C3%A9%25%23%3F.txt\r\nfile:/tmp/java%20style\r\nfile:tmp/relative\r\nhttps://example.org/no\r\nfile://remote/no\r\nfile:///tmp/%zz\r\nfile:///tmp/%00\r\n";
            let expected = vec![
                PathBuf::from("/tmp/a b"),
                PathBuf::from("/tmp/é%#?.txt"),
                PathBuf::from("/tmp/java style"),
            ];
            assert_eq!(
                parse_uri_list(text, false),
                Some(ClipboardFiles {
                    paths: expected.clone(),
                    is_cut: false
                })
            );
            assert_eq!(
                parse_uri_list(text, parse_kde_cut(Some("1\n"))),
                Some(ClipboardFiles {
                    paths: expected,
                    is_cut: true
                })
            );
            assert!(!parse_kde_cut(Some("0")));
            assert!(!parse_kde_cut(None));
            assert_eq!(parse_uri_list("https://example.org/no", false), None);
        }

        #[test]
        fn paste_prefers_gnome_then_uri_list_with_kde_flag_and_ignores_plain_text() {
            let read_from = |offers: &[(&str, &str)]| {
                let offers: Vec<(String, String)> = offers
                    .iter()
                    .map(|(m, c)| (m.to_string(), c.to_string()))
                    .collect();
                let mut asked = Vec::new();
                let files = read_files(|mime| {
                    asked.push(mime.to_string());
                    Ok(offers
                        .iter()
                        .find(|(m, _)| m == mime)
                        .map(|(_, c)| c.clone()))
                })
                .unwrap();
                (files, asked)
            };
            let a = || vec![PathBuf::from("/tmp/a")];

            let (files, _) = read_from(&[
                (GNOME_FILES, "copy\nfile:///tmp/a"),
                (URI_LIST, "file:///tmp/b"),
                (KDE_CUT, "1"),
            ]);
            assert_eq!(
                files,
                Some(ClipboardFiles {
                    paths: a(),
                    is_cut: false
                })
            );

            let (files, asked) = read_from(&[
                (GNOME_FILES, "move\nfile:///tmp/a"),
                (URI_LIST, "file:///tmp/b"),
            ]);
            assert_eq!((files, asked), (None, vec![GNOME_FILES.to_string()]));

            let (files, _) = read_from(&[(URI_LIST, "file:///tmp/a"), (KDE_CUT, "1")]);
            assert_eq!(
                files,
                Some(ClipboardFiles {
                    paths: a(),
                    is_cut: true
                })
            );
            let (files, _) = read_from(&[(URI_LIST, "file:///tmp/a"), (KDE_CUT, "0")]);
            assert_eq!(
                files,
                Some(ClipboardFiles {
                    paths: a(),
                    is_cut: false
                })
            );
            let (files, _) = read_from(&[(URI_LIST, "file:///tmp/a")]);
            assert_eq!(
                files,
                Some(ClipboardFiles {
                    paths: a(),
                    is_cut: false
                })
            );

            let (files, _) = read_from(&[
                ("text/plain", "/tmp/a"),
                ("text/plain;charset=utf-8", "/tmp/a"),
            ]);
            assert_eq!(files, None);
        }

        #[test]
        fn a_cut_that_replaces_a_copy_during_the_read_moves_nothing() {
            let mut uri_reads = ["file:///tmp/copied", "file:///tmp/cut"].into_iter();
            let files = read_files(|mime| {
                Ok(match mime {
                    URI_LIST => uri_reads.next().map(str::to_owned),
                    KDE_CUT => Some("1".to_owned()),
                    _ => None,
                })
            });
            assert!(files.unwrap_err().contains("changed during the paste"));
        }

        #[test]
        fn parses_gnome_copy_and_cut() {
            let paths = vec![PathBuf::from("/tmp/a b")];
            assert_eq!(
                parse_gnome_files("cut\nfile:///tmp/a%20b"),
                Some(ClipboardFiles {
                    paths: paths.clone(),
                    is_cut: true
                })
            );
            assert_eq!(
                parse_gnome_files("copy\r\nfile:///tmp/a%20b\r\n"),
                Some(ClipboardFiles {
                    paths,
                    is_cut: false
                })
            );
            assert_eq!(parse_gnome_files("move\nfile:///tmp/a"), None);
        }

        #[test]
        fn preserves_non_utf8_file_names_in_uris() {
            let path = PathBuf::from(OsString::from_vec(b"/tmp/\xff\n".to_vec()));
            let formats = encode_formats(std::slice::from_ref(&path), false).unwrap();
            let uri = formats[1].1.trim_end_matches("\r\n");
            assert_eq!(uri, "file:///tmp/%FF%0A");
            assert_eq!(crate::linux_desktop::file_uri_to_path(uri), Some(path));
        }

        // Run only inside a dedicated headless compositor, never on a desktop session.
        #[test]
        #[ignore = "requires a private Wayland compositor and wl-clipboard"]
        fn private_wayland_round_trip() {
            use std::process::Command;

            let mode = std::env::var("FILE_MANAGER_CLIPBOARD_SMOKE").unwrap();
            let paths = vec![PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/é%#?.txt")];
            if mode == "missing-data-control" {
                let read_error = get_clipboard_files().unwrap_err();
                let write_error = set_clipboard_files(&paths, true).unwrap_err();
                println!("read: {read_error}\nwrite: {write_error}");
                assert!(read_error.contains("data-control"));
                assert!(write_error.contains("data-control"));
                return;
            }
            assert_eq!(mode, "round-trip");
            set_clipboard_files(&paths, true).unwrap();
            assert_eq!(
                get_clipboard_files().unwrap(),
                Some(ClipboardFiles {
                    paths: paths.clone(),
                    is_cut: true
                })
            );

            let types = wl_paste(&["--list-types"]);
            for (mime, expected) in encode_formats(&paths, true).unwrap() {
                assert!(types.lines().any(|offered| offered == mime));
                assert_eq!(wl_paste(&["-n", "-t", mime]), expected);
            }
            check_uri_only_selection();
            let uri_list = "# external selection\r\nfile:///tmp/other%20file\r\nfile://localhost/tmp/%E2%98%83\r\n";
            let status = Command::new("wl-copy")
                .args(["-t", URI_LIST, uri_list])
                .status()
                .unwrap();
            assert!(status.success());
            let pasted = get_clipboard_files().unwrap();
            println!("wl-copy -> get_clipboard_files: {pasted:?}");
            assert_eq!(
                pasted,
                Some(ClipboardFiles {
                    paths: vec![PathBuf::from("/tmp/other file"), PathBuf::from("/tmp/☃")],
                    is_cut: false
                })
            );
        }

        fn check_uri_only_selection() {
            let paths = vec![PathBuf::from("/tmp/a\r"), PathBuf::from("/tmp/b")];
            set_clipboard_files(&paths, false).unwrap();
            let types = wl_paste(&["--list-types"]);
            let mut offered: Vec<_> = types.lines().collect();
            offered.sort_unstable();
            assert_eq!(offered, [KDE_CUT, URI_LIST, GNOME_FILES]);
            assert_eq!(
                wl_paste(&["-n", "-t", URI_LIST]),
                "file:///tmp/a%0D\r\nfile:///tmp/b\r\n"
            );
            assert_eq!(
                get_clipboard_files().unwrap(),
                Some(ClipboardFiles {
                    paths,
                    is_cut: false
                })
            );
        }

        fn wl_paste(args: &[&str]) -> String {
            let output = std::process::Command::new("wl-paste")
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let text = String::from_utf8(output.stdout).unwrap();
            println!("wl-paste {args:?}: {text:?}");
            text
        }

        #[test]
        fn clipboard_operation_returns_at_deadline_when_compositor_hangs() {
            let started = Instant::now();
            let deadline = started + Duration::from_millis(100);
            let (_keep_blocked, blocker) = mpsc::channel::<()>();
            let result: Result<(), String> = run_with_deadline("test-hang", deadline, move || {
                blocker.recv().map_err(|err| err.to_string())
            });
            assert!(result.unwrap_err().contains("did not respond (test-hang)"));
            assert!(started.elapsed() < Duration::from_secs(1));
        }

        #[test]
        fn clipboard_operation_returns_worker_result() {
            let deadline = Instant::now() + CLIPBOARD_TIMEOUT;
            assert_eq!(run_with_deadline("test-ok", deadline, || Ok(7)), Ok(7));
        }

        #[test]
        fn read_times_out_if_sender_keeps_pipe_open() {
            let (mut reader, _writer) = std::os::unix::net::UnixStream::pair().unwrap();
            let deadline = Instant::now() + Duration::from_millis(50);
            let err = read_until_deadline(&mut reader, deadline).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        }
    }
}
