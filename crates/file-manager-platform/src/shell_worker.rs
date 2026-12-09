//! Background worker thread for freedesktop thumbnails and icon-theme lookups.

use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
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

type ThumbCallback = Box<dyn FnOnce(Option<RawBgraImage>) + Send>;

enum ShellJob {
    Thumbnail {
        path: PathBuf,
        size_px: i32,
        allow_icon_fallback: bool,
        on_ready: ThumbCallback,
    },
    SystemIcon {
        target: SystemIconRequest,
        size_px: i32,
        on_ready: ThumbCallback,
    },
}

/// Handle to the background thumbnail and icon worker thread.
#[derive(Clone)]
pub struct ShellWorker {
    tx: Sender<ShellJob>,
}

impl ShellWorker {
    /// Spawns the worker thread.
    pub fn spawn() -> Self {
        let (tx, rx) = channel::<ShellJob>();
        thread::Builder::new()
            .name("file-manager-shell-worker".to_string())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    match job {
                        ShellJob::Thumbnail {
                            path,
                            size_px,
                            allow_icon_fallback,
                            on_ready,
                        } => on_ready(crate::linux_desktop::extract_linux_thumbnail(
                            &path,
                            size_px,
                            allow_icon_fallback,
                        )),
                        ShellJob::SystemIcon {
                            target,
                            size_px,
                            on_ready,
                        } => on_ready(crate::linux_desktop::extract_linux_system_icon(
                            &target, size_px,
                        )),
                    }
                }
            })
            .expect("failed to spawn shell worker thread");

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
        let _ = self.tx.send(ShellJob::Thumbnail {
            path,
            size_px,
            allow_icon_fallback,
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
