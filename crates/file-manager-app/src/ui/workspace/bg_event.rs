//! Background events sent from worker tasks onto the GPUI UI thread, grouped by area.

use super::*;

/// Background events sent from worker tasks onto the GPUI UI thread.
pub(super) enum BgEvent {
    Listing(ListingEvent),
    Drive(DriveEvent),
    Trash(TrashEvent),
    Media(MediaEvent),
    Disk(DiskEvent),
    StartupFastDataReady {
        known_folders: Vec<KnownFolder>,
        gtk_bookmarks: (Vec<(String, PathBuf)>, Option<String>),
    },
    OpenWithAppsLoaded {
        ticket: Uuid,
        path: PathBuf,
        apps: Vec<DesktopAppEntry>,
    },
    ArchiveOpFinished {
        job_id: Uuid,
        result: Result<String, String>,
    },
    ExtractionNeedsPassword {
        job_id: Uuid,
        message: String,
        archive_path: PathBuf,
        inner_paths: Vec<ArchivePath>,
        dropped_on: Option<PathBuf>,
    },
    Transfer(TransferEvent),
    ShellOpFinished {
        result: Result<Option<String>, String>,
        refresh: bool,
    },
    /// The links made in `dir`, and the message to show.
    LinksCreated {
        dir: PathBuf,
        created: Vec<PathBuf>,
        result: Result<String, String>,
    },
    /// A permanent delete ended; `deleted`: the paths that are gone, so their pins go too.
    PermanentDeleteFinished {
        result: Result<String, String>,
        deleted: Vec<PathBuf>,
    },
    GlobalSearchReady {
        generation: u64,
        outcome: Result<SearchOutcome, String>,
    },
    /// Delete finished: the undo for what moved to the Trash, and the message to show.
    TrashFinished {
        undo: Option<UndoAction>,
        result: Result<String, String>,
    },
}

/// Folder listings: the pane, the side columns and folder sizes.
pub(super) enum ListingEvent {
    ColumnLoaded {
        tab_id: Uuid,
        pane_id: Uuid,
        column: columns::ColumnSide,
        generation: u64,
        content: columns::ColumnContent,
    },
    /// The watch on a pane's folder is set up (`None`: nothing to watch).
    PaneWatched {
        tab_id: Uuid,
        ticket: u64,
        watcher: Result<Option<DirectoryWatcher>, String>,
    },
    /// The same for the folder a side column lists.
    ColumnWatched {
        tab_id: Uuid,
        column: columns::ColumnSide,
        generation: u64,
        watcher: Result<Option<DirectoryWatcher>, String>,
    },
    /// The folder a side column lists changed on disk.
    ColumnFolderChanged {
        tab_id: Uuid,
        column: columns::ColumnSide,
    },
    DirectoryLoaded {
        tab_id: Uuid,
        generation: u64,
        sort: SortSpec,
        /// The entries and, for a search, what it left out ([`PaneModel::listing_note`]).
        result: Result<(Vec<FileEntry>, Option<String>), String>,
    },
    DirectoryChanged {
        tab_id: Uuid,
        directory: PathBuf,
    },
    FolderSizesReady {
        tab_id: Uuid,
        generation: u64,
        sizes: Vec<(PathBuf, FolderSize)>,
    },
}

/// Drives: mounts, unmounts, the drive list and LUKS unlocking.
pub(super) enum DriveEvent {
    /// How the unmount of `mount_point` ended; `moved`: the panes it sent Home, to send back
    /// because the drive is still mounted.
    UnmountFinished {
        mount_point: PathBuf,
        moved: Vec<Uuid>,
        result: Result<String, String>,
    },
    /// Drives mounted or unmounted at these mount points.
    MountsChanged(Vec<PathBuf>),
    /// Mounted and unmounted drives: at startup, when a drive is mounted, unmounted, plugged in
    /// or removed, and after each transfer. `started`: when the listing began (see `send_volumes`).
    VolumesListed {
        started: u64,
        volumes: Result<Vec<VolumeInfo>, String>,
        unmounted: Result<Vec<UnmountedVolume>, String>,
    },
    /// The mountpoint, or why unlocking or mounting failed.
    /// `tab_id`: the tab active when the mount began.
    MountFinished {
        tab_id: Option<Uuid>,
        result: Result<PathBuf, String>,
    },
}

/// The Trash view: its listing and Empty Trash.
pub(super) enum TrashEvent {
    Loaded {
        generation: u64,
        result: Result<Vec<TrashEntry>, String>,
    },
    /// Empty Trash progress, at most every 50 ms.
    EmptyProgress(EmptyTrashProgress),
    /// Empty Trash finished; it alone ends the progress shown in the header.
    EmptyDone { result: Result<String, String> },
    /// A restore or permanent delete finished.
    ActionDone { result: Result<String, String> },
}

/// Thumbnails, themed icons and the QuickLook preview, PDF pages and video.
pub(super) enum MediaEvent {
    ThumbnailReady {
        key: ThumbnailKey,
        image: Option<Arc<RenderImage>>,
    },
    SystemIconReady {
        generation: u64,
        key: SystemIconKey,
        image: Option<Arc<RenderImage>>,
    },
    PreviewReady {
        generation: u64,
        location: Location,
        payload: PreviewPayload,
    },
    PdfPageReady {
        generation: u64,
        location: Location,
        page_index: u32,
        result: Result<PreviewPayload, String>,
    },
    VideoNotify {
        generation: u64,
        notify: VideoNotify,
    },
}

/// The disk analyzer.
pub(super) enum DiskEvent {
    Scan {
        generation: u64,
        event: DiskScanEvent,
    },
    PickedFolder {
        /// The scan generation when the picker opened.
        generation: u64,
        res: Result<Option<PathBuf>, String>,
    },
    TrashFinished {
        path: PathBuf,
        name: String,
        permanent: bool,
        /// Present when something moved to the Trash.
        undo: Option<UndoAction>,
        /// Paths a permanent delete actually removed, so their pins go too
        /// even when the delete partly failed.
        deleted: Vec<PathBuf>,
        result: Result<(), String>,
    },
}
