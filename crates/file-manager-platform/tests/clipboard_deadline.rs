//! Public clipboard calls against a private Wayland socket that never answers.

use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use file_manager_platform::{clear_clipboard, get_clipboard_files, set_clipboard_files};

const CHILD: &str = "FM_CLIPBOARD_TEST_DIR";

#[test]
fn unresponsive_compositor_times_out_and_refuses_overlapping_calls() {
    if let Some(dir) = std::env::var_os(CHILD) {
        assert_eq!(std::env::var_os("XDG_RUNTIME_DIR"), Some(dir.clone()));
        assert_eq!(std::env::var("WAYLAND_DISPLAY").unwrap(), "wayland-test");
        assert!(std::env::var_os("WAYLAND_SOCKET").is_none());
        let _socket = UnixListener::bind(PathBuf::from(dir).join("wayland-test")).unwrap();
        return check_deadlines();
    }
    let dir = std::env::temp_dir().join(format!("fm-clip-{}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "unresponsive_compositor_times_out_and_refuses_overlapping_calls",
        ])
        .env(CHILD, &dir)
        .env("XDG_RUNTIME_DIR", &dir)
        .env("WAYLAND_DISPLAY", "wayland-test")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn timed_error<T: std::fmt::Debug>(call: impl FnOnce() -> Result<T, String>) -> (Duration, String) {
    let start = Instant::now();
    let error = call().unwrap_err();
    (start.elapsed(), error)
}

fn check_deadlines() {
    let write = || set_clipboard_files(&[PathBuf::from("/example.txt")], false);
    let (tx, rx) = mpsc::channel();
    let reader = tx.clone();
    std::thread::spawn(move || reader.send(timed_error(get_clipboard_files)).unwrap());
    std::thread::spawn(move || tx.send(timed_error(write)).unwrap());
    for _ in 0..2 {
        let (elapsed, error) = rx.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(
            error.contains("Wayland clipboard did not respond"),
            "{error}"
        );
        // Allow scheduling delay after the two-second timeout.
        assert!((2.0..3.0).contains(&elapsed.as_secs_f32()), "{elapsed:?}");
    }
    // The calls have returned but their workers still await the compositor.
    let read_busy = get_clipboard_files().unwrap_err();
    assert!(
        read_busy.contains("read is still in progress"),
        "{read_busy}"
    );
    for error in [write().unwrap_err(), clear_clipboard().unwrap_err()] {
        assert!(error.contains("write is still in progress"), "{error}");
    }
}
