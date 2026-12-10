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

/// Live OS directory watcher with automatic debouncing and instant, deadlock-free cancellation.
pub struct DirectoryWatcher {
    stop_flag: Arc<AtomicBool>,
    _watcher: Option<notify::RecommendedWatcher>,
}

impl DirectoryWatcher {
    /// Linux: inotify events are debounced on the trailing edge. A burst (for example a file's
    /// Create followed by its Modify) emits one change [`DEBOUNCE`] after its first event, so the
    /// handler sees the burst's final state, not a half-written file.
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

/// Starts the thread that turns each burst of events sent on the returned sender into one
/// `on_change` call for `directory`, [`DEBOUNCE`] after the burst's first event. It ends when
/// the sender is dropped, and calls nothing once `stop` is set.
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
                while rx.try_recv().is_ok() {}
                if stop.load(Ordering::Acquire) {
                    return;
                }
                on_change(WatchEvent {
                    directory: directory.clone(),
                });
            }
        })
        .map_err(|e| format!("Failed spawning watcher thread: {e}"))?;
    Ok(tx)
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
}
