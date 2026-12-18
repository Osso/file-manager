//! Background worker threads for freedesktop thumbnails and icon-theme lookups.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

/// Raw top-down 32-bit BGRA bitmap ready for GPU upload as a `gpui::RenderImage`.
#[derive(Debug, Clone)]
pub struct RawBgraImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Target for an icon-theme lookup (icon-only, never file content thumbnails).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SystemIconRequest {
    /// Specific local file or folder path.
    Path(PathBuf),
    /// Generic file-type icon by extension (lowercased without leading dot;
    /// empty string = extensionless file).
    Extension(String),
    /// Generic folder icon.
    GenericFolder,
}

const THUMBNAIL_QUEUED: u8 = 0;
const THUMBNAIL_RUNNING: u8 = 1;
const THUMBNAIL_CANCELLED: u8 = 2;

/// Shared state for a background thumbnail lookup that can be cancelled while queued.
#[derive(Clone, Debug)]
pub struct ThumbnailRequest {
    state: Arc<AtomicU8>,
}

impl ThumbnailRequest {
    pub fn new() -> Self {
        Self {
            state: Arc::new(AtomicU8::new(THUMBNAIL_QUEUED)),
        }
    }

    /// Cancels a lookup that has not started yet. A running lookup still returns its result.
    pub fn cancel(&self) {
        let _ = self.state.compare_exchange(
            THUMBNAIL_QUEUED,
            THUMBNAIL_CANCELLED,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }

    /// True when a queued lookup was cancelled before extraction started.
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Relaxed) == THUMBNAIL_CANCELLED
    }

    fn begin(&self) -> bool {
        self.state
            .compare_exchange(
                THUMBNAIL_QUEUED,
                THUMBNAIL_RUNNING,
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_ok()
    }
}

impl Default for ThumbnailRequest {
    fn default() -> Self {
        Self::new()
    }
}

type ThumbCallback = Box<dyn FnOnce(Option<RawBgraImage>) + Send>;

enum ShellJob {
    Thumbnail {
        path: PathBuf,
        size_px: i32,
        allow_icon_fallback: bool,
        request: ThumbnailRequest,
        on_ready: ThumbCallback,
    },
    SystemIcon {
        target: SystemIconRequest,
        size_px: i32,
        on_ready: ThumbCallback,
    },
}

/// Decoding a camera photo takes about 100 ms, so one thread fills a Grid screen in seconds.
/// Each thread can hold one full-size decoded image.
const WORKER_THREADS: usize = 4;

/// Handle to the background thumbnail and icon worker threads.
#[derive(Clone)]
pub struct ShellWorker {
    tx: Sender<ShellJob>,
}

impl ShellWorker {
    /// Spawns the worker threads.
    pub fn spawn() -> Self {
        Self::spawn_with(
            WORKER_THREADS,
            crate::linux_desktop::extract_linux_thumbnail,
            crate::linux_desktop::extract_linux_system_icon,
        )
    }

    fn spawn_with<F, G>(threads: usize, extract_thumbnail: F, extract_icon: G) -> Self
    where
        F: Fn(&Path, i32, bool) -> Option<RawBgraImage> + Send + Sync + 'static,
        G: Fn(&SystemIconRequest, i32) -> Option<RawBgraImage> + Send + Sync + 'static,
    {
        let (tx, rx) = channel::<ShellJob>();
        let rx = Arc::new(Mutex::new(rx));
        let extract = Arc::new((extract_thumbnail, extract_icon));
        for _ in 0..threads {
            let (rx, extract) = (rx.clone(), extract.clone());
            thread::Builder::new()
                .name("file-manager-shell-worker".to_string())
                .spawn(move || {
                    while let Some(job) = next_job(&rx) {
                        run_job(job, &extract.0, &extract.1);
                    }
                })
                .expect("failed to spawn shell worker thread");
        }
        Self { tx }
    }

    /// Queues an asynchronous thumbnail lookup for `path`
    /// (optionally falling back to the item's theme icon when no content thumbnail exists).
    pub fn request_thumbnail(
        &self,
        path: PathBuf,
        size_px: i32,
        allow_icon_fallback: bool,
        on_ready: impl FnOnce(Option<RawBgraImage>) + Send + 'static,
    ) {
        self.request_thumbnail_cancellable(
            path,
            size_px,
            allow_icon_fallback,
            ThumbnailRequest::new(),
            on_ready,
        );
    }

    /// Queues an asynchronous thumbnail lookup that can be cancelled while it waits in the
    /// queue. A lookup that already started still returns and caches its result.
    pub fn request_thumbnail_cancellable(
        &self,
        path: PathBuf,
        size_px: i32,
        allow_icon_fallback: bool,
        request: ThumbnailRequest,
        on_ready: impl FnOnce(Option<RawBgraImage>) + Send + 'static,
    ) {
        let _ = self.tx.send(ShellJob::Thumbnail {
            path,
            size_px,
            allow_icon_fallback,
            request,
            on_ready: Box::new(on_ready),
        });
    }

    /// Queues an asynchronous icon-theme lookup (icon-only, never content thumbnail).
    pub fn request_system_icon(
        &self,
        target: SystemIconRequest,
        size_px: i32,
        on_ready: impl FnOnce(Option<RawBgraImage>) + Send + 'static,
    ) {
        let _ = self.tx.send(ShellJob::SystemIcon {
            target,
            size_px,
            on_ready: Box::new(on_ready),
        });
    }
}

/// The next queued job; `None` once every `ShellWorker` handle is dropped.
fn next_job(rx: &Mutex<Receiver<ShellJob>>) -> Option<ShellJob> {
    // The lock guards only the receiver, which a panicking job never holds.
    let rx = rx.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    rx.recv().ok()
}

fn run_job(
    job: ShellJob,
    extract_thumbnail: &impl Fn(&Path, i32, bool) -> Option<RawBgraImage>,
    extract_icon: &impl Fn(&SystemIconRequest, i32) -> Option<RawBgraImage>,
) {
    match job {
        ShellJob::Thumbnail {
            path,
            size_px,
            allow_icon_fallback,
            request,
            on_ready,
        } => {
            let result = request
                .begin()
                .then(|| extract_thumbnail(&path, size_px, allow_icon_fallback));
            on_ready(result.flatten());
        }
        ShellJob::SystemIcon {
            target,
            size_px,
            on_ready,
        } => on_ready(extract_icon(&target, size_px)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    fn test_image() -> RawBgraImage {
        RawBgraImage {
            width: 1,
            height: 1,
            bgra: vec![0, 0, 0, 255],
        }
    }

    #[test]
    fn cancelled_queued_thumbnail_skips_extraction_while_running_and_other_jobs_finish() {
        let (started_tx, started_rx) = channel::<()>();
        let (release_tx, release_rx) = channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let extracted = Arc::new(Mutex::new(Vec::<(PathBuf, bool)>::new()));
        let icons = Arc::new(Mutex::new(Vec::<SystemIconRequest>::new()));
        let blocking = PathBuf::from("/blocking.png");
        let cancelled = PathBuf::from("/cancelled.png");
        let quicklook = PathBuf::from("/quicklook.png");

        let extractor = {
            let extracted = extracted.clone();
            let blocking = blocking.clone();
            let release_rx = release_rx.clone();
            move |path: &Path, _size_px: i32, allow_icon_fallback: bool| {
                if path == blocking.as_path() {
                    let _ = started_tx.send(());
                    let _ = release_rx.lock().unwrap().recv();
                }
                extracted
                    .lock()
                    .unwrap()
                    .push((path.to_path_buf(), allow_icon_fallback));
                Some(test_image())
            }
        };
        let icon_extractor = {
            let icons = icons.clone();
            move |target: &SystemIconRequest, _size_px: i32| {
                icons.lock().unwrap().push(target.clone());
                Some(test_image())
            }
        };

        // One thread: the cancelled job must still be queued when it is cancelled.
        let worker = ShellWorker::spawn_with(1, extractor, icon_extractor);
        let (events_tx, events_rx) = channel::<(&'static str, Option<RawBgraImage>)>();

        let running_request = ThumbnailRequest::new();
        worker.request_thumbnail_cancellable(
            blocking.clone(),
            128,
            false,
            running_request.clone(),
            {
                let events_tx = events_tx.clone();
                move |raw| {
                    let _ = events_tx.send(("running", raw));
                }
            },
        );
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        running_request.cancel();
        assert!(!running_request.is_cancelled());

        let cancelled_request = ThumbnailRequest::new();
        worker.request_thumbnail_cancellable(
            cancelled.clone(),
            128,
            false,
            cancelled_request.clone(),
            {
                let events_tx = events_tx.clone();
                move |raw| {
                    let _ = events_tx.send(("cancelled", raw));
                }
            },
        );
        cancelled_request.cancel();
        assert!(cancelled_request.is_cancelled());

        worker.request_thumbnail(quicklook.clone(), 384, true, {
            let events_tx = events_tx.clone();
            move |raw| {
                let _ = events_tx.send(("quicklook", raw));
            }
        });
        worker.request_system_icon(SystemIconRequest::Extension("rs".to_string()), 48, {
            let events_tx = events_tx.clone();
            move |raw| {
                let _ = events_tx.send(("icon", raw));
            }
        });

        release_tx.send(()).unwrap();

        let mut names = Vec::new();
        for _ in 0..4 {
            let (name, raw) = events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            match (name, raw) {
                ("running", Some(_)) | ("quicklook", Some(_)) | ("icon", Some(_)) => {
                    names.push(name);
                }
                ("cancelled", None) => names.push(name),
                (other, raw) => panic!("unexpected {other}: {raw:?}"),
            }
        }
        assert_eq!(names, vec!["running", "cancelled", "quicklook", "icon"]);

        let extracted = extracted.lock().unwrap();
        assert!(extracted.contains(&(blocking, false)));
        assert!(extracted.contains(&(quicklook, true)));
        assert!(!extracted.iter().any(|(path, _)| *path == cancelled));
        assert_eq!(
            *icons.lock().unwrap(),
            vec![SystemIconRequest::Extension("rs".to_string())]
        );
    }

    #[test]
    fn a_slow_thumbnail_does_not_hold_back_the_next_ones() {
        // Every extraction waits until all three run at once.
        let barrier = Arc::new(std::sync::Barrier::new(3));
        let extractor = {
            let barrier = barrier.clone();
            move |_: &Path, _: i32, _: bool| {
                barrier.wait();
                Some(test_image())
            }
        };
        let worker = ShellWorker::spawn_with(3, extractor, |_: &SystemIconRequest, _| None);
        let (done_tx, done_rx) = channel();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            let done_tx = done_tx.clone();
            worker.request_thumbnail(PathBuf::from(name), 128, false, move |raw| {
                let _ = done_tx.send(raw.is_some());
            });
        }
        for _ in 0..3 {
            assert!(done_rx.recv_timeout(Duration::from_secs(5)).unwrap());
        }
    }
}
