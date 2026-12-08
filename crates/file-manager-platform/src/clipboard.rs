//! Native file clipboard interoperability on Windows and Linux.

use std::path::PathBuf;

/// File paths currently held on the OS clipboard together with Cut vs. Copy intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    pub paths: Vec<PathBuf>,
    pub is_cut: bool,
}

#[cfg(target_os = "windows")]
const CF_HDROP_FORMAT: u32 = 15;
#[cfg(target_os = "windows")]
const DROPEFFECT_COPY: u32 = 1;
#[cfg(target_os = "windows")]
const DROPEFFECT_MOVE: u32 = 2;

#[cfg(target_os = "windows")]
#[repr(C)]
struct DropFilesHeader {
    p_files: u32,
    pt_x: i32,
    pt_y: i32,
    f_nc: i32,
    f_wide: i32,
}

/// Writes `paths` to the Windows clipboard as `CF_HDROP` plus `Preferred DropEffect`,
/// making Cut/Copy fully interoperable with Windows Explorer and all Windows apps.
#[cfg(target_os = "windows")]
pub fn set_clipboard_files(paths: &[PathBuf], is_cut: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GHND, GlobalAlloc, GlobalLock, GlobalUnlock};

    if paths.is_empty() {
        return Ok(());
    }

    let mut wide_paths: Vec<u16> = Vec::new();
    for p in paths {
        wide_paths.extend(p.as_os_str().encode_wide());
        wide_paths.push(0);
    }
    wide_paths.push(0); // Double-NUL terminator required by DROPFILES

    let header_size = std::mem::size_of::<DropFilesHeader>();
    let total_bytes = header_size + wide_paths.len() * 2;

    let hdrop_mem = unsafe { GlobalAlloc(GHND, total_bytes) };
    if hdrop_mem.is_null() {
        return Err("Failed allocating clipboard memory for CF_HDROP.".to_string());
    }

    unsafe {
        let ptr = GlobalLock(hdrop_mem) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hdrop_mem);
            return Err("Failed locking CF_HDROP clipboard buffer.".to_string());
        }
        let header = DropFilesHeader {
            p_files: header_size as u32,
            pt_x: 0,
            pt_y: 0,
            f_nc: 0,
            f_wide: 1,
        };
        std::ptr::copy_nonoverlapping(
            &header as *const DropFilesHeader as *const u8,
            ptr,
            header_size,
        );
        std::ptr::copy_nonoverlapping(
            wide_paths.as_ptr() as *const u8,
            ptr.add(header_size),
            wide_paths.len() * 2,
        );
        GlobalUnlock(hdrop_mem);
    }

    let effect_mem = unsafe { GlobalAlloc(GHND, 4) };
    if effect_mem.is_null() {
        unsafe {
            GlobalFree(hdrop_mem);
        }
        return Err("Failed allocating clipboard memory for DropEffect.".to_string());
    }
    unsafe {
        let ptr = GlobalLock(effect_mem) as *mut u32;
        if !ptr.is_null() {
            *ptr = if is_cut {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_COPY
            };
            GlobalUnlock(effect_mem);
        }
    }

    let opened = unsafe { OpenClipboard(std::ptr::null_mut()) };
    if opened == 0 {
        unsafe {
            GlobalFree(hdrop_mem);
            GlobalFree(effect_mem);
        }
        return Err(
            "Could not open Windows clipboard (in use by another application).".to_string(),
        );
    }

    unsafe {
        EmptyClipboard();
        let set_drop = SetClipboardData(CF_HDROP_FORMAT, hdrop_mem);
        if set_drop.is_null() {
            GlobalFree(hdrop_mem);
            GlobalFree(effect_mem);
            CloseClipboard();
            return Err("Failed writing CF_HDROP data to Windows clipboard.".to_string());
        }

        let fmt_name: Vec<u16> = "Preferred DropEffect\0".encode_utf16().collect();
        let fmt_id = RegisterClipboardFormatW(fmt_name.as_ptr());
        if fmt_id != 0 {
            let set_eff = SetClipboardData(fmt_id, effect_mem);
            if set_eff.is_null() {
                GlobalFree(effect_mem);
            }
        } else {
            GlobalFree(effect_mem);
        }

        CloseClipboard();
    }

    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn set_clipboard_files(_paths: &[PathBuf], _is_cut: bool) -> Result<(), String> {
    Err("Native file clipboard is only supported on Windows and Linux.".to_string())
}

/// Reads file paths and Cut/Copy intent currently placed on the Windows clipboard.
#[cfg(target_os = "windows")]
pub fn get_clipboard_files() -> Result<Option<ClipboardFiles>, String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    if unsafe { IsClipboardFormatAvailable(CF_HDROP_FORMAT) } == 0 {
        return Ok(None);
    }

    if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
        return Err("Could not open Windows clipboard.".to_string());
    }

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }
    let _guard = ClipboardGuard;

    let hdrop = unsafe { GetClipboardData(CF_HDROP_FORMAT) };
    if hdrop.is_null() {
        return Ok(None);
    }

    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) };
    let mut paths = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let needed = unsafe { DragQueryFileW(hdrop, idx, std::ptr::null_mut(), 0) };
        if needed == 0 {
            continue;
        }
        let mut buf = vec![0u16; needed as usize + 1];
        let written = unsafe { DragQueryFileW(hdrop, idx, buf.as_mut_ptr(), buf.len() as u32) };
        if written > 0 {
            paths.push(PathBuf::from(OsString::from_wide(&buf[..written as usize])));
        }
    }

    if paths.is_empty() {
        return Ok(None);
    }

    let fmt_name: Vec<u16> = "Preferred DropEffect\0".encode_utf16().collect();
    let fmt_id = unsafe { RegisterClipboardFormatW(fmt_name.as_ptr()) };
    let mut is_cut = false;
    if fmt_id != 0 {
        let heff = unsafe { GetClipboardData(fmt_id) };
        if !heff.is_null() {
            unsafe {
                let ptr = GlobalLock(heff) as *const u32;
                if !ptr.is_null() {
                    is_cut = (*ptr & DROPEFFECT_MOVE) != 0;
                    GlobalUnlock(heff);
                }
            }
        }
    }

    Ok(Some(ClipboardFiles { paths, is_cut }))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn get_clipboard_files() -> Result<Option<ClipboardFiles>, String> {
    Ok(None)
}

#[cfg(target_os = "linux")]
pub use linux::{get_clipboard_files, set_clipboard_files};

#[cfg(target_os = "linux")]
mod linux {
    use super::ClipboardFiles;
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
    use std::ffi::OsString;
    use std::io::{self, Read};
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, mpsc};
    use std::time::{Duration, Instant};
    use wl_clipboard_rs::{copy, paste};

    const GNOME_FILES: &str = "x-special/gnome-copied-files";
    const URI_LIST: &str = "text/uri-list";
    const KDE_CUT: &str = "application/x-kde-cutselection";
    const TEXT_UTF8: &str = "text/plain;charset=utf-8";
    const TEXT: &str = "text/plain";
    const PATH_ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~')
        .remove(b'/');
    /// Upper bound for a clipboard read or write; both run on the UI thread's behalf.
    const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(2);
    static READ_LOCK: Mutex<()> = Mutex::new(());
    static WRITE_LOCK: Mutex<()> = Mutex::new(());

    pub fn set_clipboard_files(paths: &[PathBuf], is_cut: bool) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        let formats = encode_formats(paths, is_cut)?;
        let deadline = Instant::now() + CLIPBOARD_TIMEOUT;
        run_with_deadline("file-clipboard-write", deadline, move || {
            // `copy_multi` waits for the compositor without a timeout. Do not allow
            // repeated copy requests to accumulate blocked writers.
            let Ok(_guard) = WRITE_LOCK.try_lock() else {
                return Err("A Wayland clipboard write is still in progress".into());
            };
            let sources = formats.into_iter().map(mime_source).collect();
            copy::Options::new()
                .copy_multi(sources)
                .map_err(|err| format!("Cannot write Wayland file clipboard: {err}"))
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

    fn encode_formats(
        paths: &[PathBuf],
        is_cut: bool,
    ) -> Result<[(&'static str, String); 5], String> {
        let uris = paths
            .iter()
            .map(|path| encode_uri(path))
            .collect::<Result<Vec<_>, _>>()?;
        let intent = if is_cut { "cut" } else { "copy" };
        let kde_intent = if is_cut { "1" } else { "0" };
        let text_paths: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
        let text = text_paths.join("\n");
        Ok([
            (GNOME_FILES, format!("{intent}\n{}", uris.join("\n"))),
            (URI_LIST, format!("{}\r\n", uris.join("\r\n"))),
            (KDE_CUT, kde_intent.to_owned()),
            (TEXT_UTF8, text.clone()),
            (TEXT, text),
        ])
    }

    fn encode_uri(path: &Path) -> Result<String, String> {
        let bytes = path.as_os_str().as_bytes();
        if !path.is_absolute() || bytes.contains(&0) {
            return Err(format!(
                "Clipboard path must be an absolute file path: {}",
                path.display()
            ));
        }
        Ok(format!("file://{}", percent_encode(bytes, PATH_ESCAPE)))
    }

    fn decode_uri(uri: &str) -> Option<PathBuf> {
        let (scheme, rest) = uri.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("file") {
            return None;
        }
        let (host, path) = rest.split_once('/')?;
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        if path.contains(['?', '#']) || !valid_percent_escapes(path) {
            return None;
        }
        let mut bytes = vec![b'/'];
        bytes.extend(percent_decode_str(path));
        if bytes.contains(&0) {
            return None;
        }
        Some(PathBuf::from(OsString::from_vec(bytes)))
    }

    fn valid_percent_escapes(path: &str) -> bool {
        path.split('%').skip(1).all(|encoded| {
            encoded
                .as_bytes()
                .get(..2)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        })
    }

    fn parse_uri_list(text: &str, is_cut: bool) -> Option<ClipboardFiles> {
        let uris = text.lines().filter(|line| !line.starts_with('#'));
        let paths: Vec<_> = uris.filter_map(decode_uri).collect();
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
            let Ok(_guard) = READ_LOCK.try_lock() else {
                return Err("A Wayland clipboard read is still in progress".into());
            };
            read_files(deadline)
        })
    }

    fn read_files(deadline: Instant) -> Result<Option<ClipboardFiles>, String> {
        if let Some(gnome) = read_mime(GNOME_FILES, deadline)? {
            return Ok(parse_gnome_files(&gnome));
        }
        let Some(uris) = read_mime(URI_LIST, deadline)? else {
            return Ok(None);
        };
        let kde_cut = read_mime(KDE_CUT, deadline)?;
        Ok(parse_uri_list(&uris, parse_kde_cut(kde_cut.as_deref())))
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
            assert!(encode_formats(&[PathBuf::from("relative")], false).is_err());
        }

        #[test]
        fn parses_only_local_file_uris() {
            let text = "# list\r\nfile:///tmp/a%20b\r\nfile://localhost/tmp/%C3%A9%25%23%3F.txt\r\nhttps://example.org/no\r\nfile://remote/no\r\nfile:///tmp/%zz\r\nfile:///tmp/%00\r\n";
            let expected = vec![PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/é%#?.txt")];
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
            let uri = encode_uri(&path).unwrap();
            assert_eq!(uri, "file:///tmp/%FF%0A");
            assert_eq!(decode_uri(&uri), Some(path));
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
