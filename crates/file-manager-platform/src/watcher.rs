use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Notification emitted when the contents of a watched directory change externally.
#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub directory: PathBuf,
}

/// Quiet period that groups a burst of Linux file events into one change.
const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(120);

/// Shortest time between two changes of one folder that keeps changing (a download, a log).
const MIN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

/// Live OS directory watcher with automatic debouncing and instant, deadlock-free cancellation.
pub struct DirectoryWatcher {
    stop_flag: Arc<AtomicBool>,
    _watcher: Option<notify::RecommendedWatcher>,
}

impl DirectoryWatcher {
    /// Linux: a burst of inotify events (for example a file's Create followed by its Modify)
    /// emits one change [`DEBOUNCE`] after its first event, so the handler sees the burst's
    /// final state, not a half-written file. While events keep coming, changes follow at most
    /// once per [`MIN_INTERVAL`], and once more after the last event.
    pub fn start(
        directory: PathBuf,
        on_change: impl Fn(WatchEvent) + Send + 'static,
    ) -> Result<Self, String> {
        use notify::{RecursiveMode, Watcher as _};

        let stop_flag = Arc::new(AtomicBool::new(false));
        let tx = spawn_debounce_thread(directory.clone(), stop_flag.clone(), on_change)?;
        let error_dir = directory.clone();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            // A failed send means the debounce thread has stopped with the watcher.
            match res {
                // Access-only events come from reading thumbnails/previews, not changes.
                Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => {}
                Ok(_) => {
                    let _ = tx.send(());
                }
                // Events may have been lost: reload to be sure the listing is current.
                Err(err) => {
                    eprintln!(
                        "file-manager: directory watcher error for {}: {err}",
                        error_dir.display()
                    );
                    let _ = tx.send(());
                }
            }
        })
        .map_err(|e| format!("Failed creating Linux directory watcher: {e}"))?;

        watcher
            .watch(&directory, RecursiveMode::NonRecursive)
            .map_err(|e| format!("Failed watching \"{}\": {e}", directory.display()))?;

        Ok(Self {
            stop_flag,
            _watcher: Some(watcher),
        })
    }
}

/// Starts the thread that turns the events sent on the returned sender into `on_change` calls
/// for `directory`: [`DEBOUNCE`] after the first event, then at most once per [`MIN_INTERVAL`]
/// while events keep coming. It ends when the sender is dropped, and calls nothing once `stop`
/// is set.
fn spawn_debounce_thread(
    directory: PathBuf,
    stop: Arc<AtomicBool>,
    on_change: impl Fn(WatchEvent) + Send + 'static,
) -> Result<std::sync::mpsc::Sender<()>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("file-manager-watch".to_string())
        .spawn(move || {
            while rx.recv().is_ok() {
                std::thread::sleep(DEBOUNCE);
                if report_changes(&rx, &stop, &directory, &on_change).is_break() {
                    return;
                }
            }
        })
        .map_err(|e| format!("Failed spawning watcher thread: {e}"))?;
    Ok(tx)
}

/// Reports a change, then one per [`MIN_INTERVAL`] while events keep coming. `Break` when the
/// watcher stopped or was dropped.
fn report_changes(
    rx: &std::sync::mpsc::Receiver<()>,
    stop: &AtomicBool,
    directory: &std::path::Path,
    on_change: &impl Fn(WatchEvent),
) -> std::ops::ControlFlow<()> {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Instant;
    loop {
        while rx.try_recv().is_ok() {}
        if stop.load(Ordering::Acquire) {
            return std::ops::ControlFlow::Break(());
        }
        on_change(WatchEvent {
            directory: directory.to_path_buf(),
        });
        // An event in the next interval is shown at its end, and not before its own burst
        // has had DEBOUNCE to finish.
        let next = Instant::now() + MIN_INTERVAL;
        match rx.recv_timeout(MIN_INTERVAL) {
            Ok(()) => {
                let due = next.max(Instant::now() + DEBOUNCE);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
            Err(RecvTimeoutError::Timeout) => return std::ops::ControlFlow::Continue(()),
            Err(RecvTimeoutError::Disconnected) => return std::ops::ControlFlow::Break(()),
        }
    }
}

impl Drop for DirectoryWatcher {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        // Dropping the notify watcher cleanly closes inotify FDs and stops its thread.
        self._watcher = None;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::DirectoryWatcher;

    /// The report: a config file created after startup was reloaded while still empty, and
    /// the write that followed within the debounce window was dropped.
    #[test]
    fn a_create_then_write_burst_is_seen_in_its_final_state() {
        let dir = std::env::temp_dir().join(format!("fm-watch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        let (tx, rx) = mpsc::channel();
        let watched = file.clone();
        let _watcher = DirectoryWatcher::start(dir.clone(), move |_| {
            let _ = tx.send(std::fs::read_to_string(&watched).unwrap_or_default());
        })
        .unwrap();

        std::fs::File::create(&file).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&file, "theme = \"pi_dark\"\n").unwrap();

        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first, "theme = \"pi_dark\"\n");
        assert!(
            rx.recv_timeout(Duration::from_millis(400)).is_err(),
            "one burst emits one change"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder written to every 50 ms for 2.5 s was listed again about 8 times a second.
    #[test]
    fn a_folder_that_keeps_changing_is_reported_at_most_once_a_second() {
        let dir = std::env::temp_dir().join(format!("fm-watch-stream-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let _watcher = DirectoryWatcher::start(dir.clone(), move |_| {
            let _ = tx.send(std::time::Instant::now());
        })
        .unwrap();

        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(2500) {
            std::fs::write(
                dir.join("download.part"),
                start.elapsed().as_millis().to_string(),
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut changes = Vec::new();
        while let Ok(at) = rx.recv_timeout(Duration::from_millis(1500)) {
            changes.push(at.duration_since(start));
        }

        assert!(changes[0] < Duration::from_millis(500), "{changes:?}");
        assert!((3..=4).contains(&changes.len()), "{changes:?}");
        let last_write = Duration::from_millis(2500);
        assert!(*changes.last().unwrap() > last_write, "{changes:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
