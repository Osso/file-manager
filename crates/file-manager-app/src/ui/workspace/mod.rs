//! Workspace state, construction, and shared UI types.

mod address_bar;
mod archives;
mod background;
mod bulk_rename;
mod command_palette;
mod context_actions;
mod directory;
mod disk;
mod disk_keys;
mod favorites;
mod file_operations;
mod file_picker;
mod keyboard;
mod layout;
mod lifecycle;
mod marquee;
mod navigation;
use navigation::{launch_target, parent_selecting};
mod notifications;
mod quicklook;
mod render;
mod search;
mod selection;
mod session;
mod settings;
mod thumbnails;
#[cfg(test)]
#[path = "tests.rs"]
mod transfer_drop_tests;
mod transfers;
mod volumes;

pub(crate) use context_actions::new_tab_target;
use session::forget_all_window_sessions;
pub(crate) use session::{
    begin_window_restore, end_window_restore, forget_window_session, mark_secondary_process,
    owns_session_file,
};
pub use transfers::is_valid_internal_drop_target;

#[path = "../columns.rs"]
pub(crate) mod columns;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use file_manager_core::{
    AccentPreset, AppSession, AppSettings, ColorOverrides, ConfigLoadResult, CustomScript,
    DetailsDisplayRow, EntryFlags, FileEntry, FileKind, GridDisplayRow, GroupBy, IconStyle,
    InterfaceSize, KnownFolder, KnownFolderKind, Location, PaneModel, PickerEntryFilter,
    PickerFilter, SavedPaneState, SavedWindow, SearchScope, SelectionSet, SidebarSection, SizeUnit,
    SortColumn, SortSpec, TabModel, ThemePreset, ViewMode, VolumeInfo, WindowGeometry,
    sort_entries, stepped_filter,
};
use file_manager_disk::{DiskScanEvent, DiskScanTarget, DiskSortColumn, NodeId, spawn_disk_scan};
use file_manager_ops::{
    BulkRenameSpec, ConflictDecision, ConflictPrompt, ConflictResolution, LeftOut, RenameCasing,
    TransferControl, TransferEvent, TransferKind, TransferSnapshot, TransferStatus, UndoAction,
    UndoHistory, execute_bulk_rename, preview_bulk_rename, spawn_transfer_job,
    unique_keep_both_path,
};
use file_manager_platform::{
    DesktopAppEntry, DirectoryWatcher, EmptyTrashProgress, FilePickerOptions, FilterMatcher,
    LaunchIntent, LockedLuksVolume, MountWatcher, ShellWorker, TrashEntry, VideoNotify,
    VideoPlayerHandle, VideoStartOptions, clear_clipboard, create_hardlink, create_symlink,
    delete_permanently_batch, discover_directory_scripts, empty_trash, get_clipboard_files,
    home_trash_info_dir, launch_with_desktop_app, list_gtk_bookmarks, list_known_folders,
    list_locked_luks_volumes, list_open_with_apps, list_trash_items, list_volumes, mime_db,
    mount_points, move_to_trash, open_in_editor, open_item, open_terminal_here, pick_folder_dialog,
    purge_trash_items, resolve_picker_filters, restore_all_trash_items, restore_trash_items,
    run_custom_script, set_clipboard_files, set_linux_icon_theme, spawn_video_player,
    system_prefers_dark_mode, unlock_and_mount_luks, unmount_volume,
};
use file_manager_vfs::archive::{
    ExtractClash, ExtractSummary, ZipSummary, compress_to_zip, extract_archive_entries,
    is_archive_password_error, is_supported_archive, set_archive_password,
    strip_archive_password_prefix,
};
use file_manager_vfs::folder_size::{FolderSize, resolve_folder_sizes};
use file_manager_vfs::search::{SearchOutcome, execute_search};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, DragMoveEvent, Entity, FocusHandle, Focusable, Global,
    KeyDownEvent, ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, NavigationDirection, Pixels, Point, RenderImage, ScrollEvent,
    ScrollHandle, ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window,
    WindowBounds, WindowId,
    component::{
        Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, MoveToEnd, SelectAll},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use uuid::Uuid;

use crate::preview::{
    PreviewPayload, SystemIconCache, SystemIconKey, ThumbnailCache, ThumbnailKey,
    decode_pdf_page_at, load_archive_entry_preview_blocking, load_preview_blocking,
    raw_bgra_to_render_image, resolve_system_icon_target,
};
use crate::theme::{
    Palette, apply_theme, crisp_resize_handle_appearance, effective_rem_size,
    resolve_palette_with_overrides, solid,
};
use crate::ui::bulk_rename::{BulkRenameState, render_bulk_rename_modal};
use crate::ui::command_palette::{
    CommandPaletteState, execute_palette_command, filtered_palette_items,
    render_command_palette_modal,
};
use crate::ui::context_menu::{ContextMenuState, ContextMenuTarget, render_context_menu};
use crate::ui::disk_analyzer::{
    DiskAnalyzerState, DiskAnalyzerTab, DiskTrashConfirm, is_deletable_disk_path,
};
use crate::ui::global_search::{GlobalSearchState, render_global_search_modal};
use crate::ui::header::render_header;
use crate::ui::modals::{
    ActiveModal, ArchivePasswordRetry, SettingsCategory, TextPromptKind, render_active_modal,
};
use crate::ui::pane::{render_pane, render_pane_toolbar};
use crate::ui::quicklook::render_quicklook_modal;
use crate::ui::sidebar::render_sidebar;
use crate::ui::transfers::{render_conflict_modal, render_transfer_drawer};
use crate::ui::views::{
    DETAILS_DRAG_MIN_NAME_PX, DraggedArchiveEntries, DraggedEntries, LIST_MARQUEE_GUTTER_PX,
    compute_details_column_layout,
};

gpui_kit::actions!(
    file_manager,
    [
        NewTab,
        CloseTab,
        NextTab,
        PrevTab,
        FocusAddressBar,
        GoBack,
        GoForward,
        GoUp,
        RefreshPane,
        OpenFavorites,
        FocusTransfers,
        CompleteAddress,
        ToggleSearchScope,
        AcceptAddressSuggestion,
        OpenGlobalSearch,
        OpenCommandPalette,
        OpenBulkRename,
        NextPickerFilter,
        PrevPickerFilter,
        ToggleSidebar,
        ToggleHiddenFiles,
        SelectAllItems,
        CopySelected,
        CutSelected,
        PasteItems,
        UndoActionCmd,
        RedoActionCmd,
        CreateNewFolder,
        RenameSelected,
        OpenWithSelected,
        DeleteToTrash,
        DeletePermanent,
        OpenSettings,
        CancelOrDismiss,
        Quit,
    ]
);

/// Ctrl+1–9: activates window tab N (1-based).
#[derive(Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = file_manager, no_json)]
pub struct SelectTabNumber(pub usize);

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

/// Frees the GPU texture of an image no longer shown. A failure only keeps the texture in
/// memory, so it is logged.
fn release_gpu_image(window: &mut Window, image: Arc<RenderImage>) {
    if let Err(err) = window.drop_image(image) {
        eprintln!("file-manager: could not free an image texture: {err}");
    }
}

fn tokio_runtime() -> &'static tokio::runtime::Runtime {
    TOKIO_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("failed to initialize Tokio runtime")
    })
}

/// Process-wide lifecycle commands sent from any `Workspace` window to `main.rs`.
#[derive(Debug, Clone)]
pub enum AppCommand {
    /// A window wrote these settings to `config.toml`; the other windows take them.
    SettingsSaved(Box<AppSettings>),
    /// Triggers a full reload of `config.toml` + `theme_file` across all open windows.
    ReloadConfigFromDisk,
    /// Saves the session and quits the application.
    ForceQuit,
}

/// Shared process-level control state stored as a GPUI `Global`.
pub struct AppCommandBus {
    pub tx: UnboundedSender<AppCommand>,
}

impl Global for AppCommandBus {}

/// Background events sent from worker tasks onto the GPUI UI thread.
enum BgEvent {
    ColumnLoaded {
        tab_id: Uuid,
        pane_id: Uuid,
        column: columns::ColumnSide,
        generation: u64,
        content: columns::ColumnContent,
    },
    /// The folder a side column lists changed on disk.
    ColumnFolderChanged {
        tab_id: Uuid,
        column: columns::ColumnSide,
    },
    StartupFastDataReady {
        known_folders: Vec<KnownFolder>,
        gtk_bookmarks: (Vec<(String, PathBuf)>, Option<String>),
        discovered_scripts: Vec<CustomScript>,
    },
    /// How the unmount of `mount_point` ended; `moved`: the panes it sent Home, to send back
    /// because the drive is still mounted.
    UnmountFinished {
        mount_point: PathBuf,
        moved: Vec<Uuid>,
        result: Result<String, String>,
    },
    /// Drives mounted or unmounted at these mount points.
    MountsChanged(Vec<PathBuf>),
    /// Mounted drives and locked LUKS drives: at startup, then at each mount table change.
    VolumesListed(
        Result<Vec<VolumeInfo>, String>,
        Result<Vec<LockedLuksVolume>, String>,
    ),
    OpenWithAppsLoaded {
        path: PathBuf,
        apps: Vec<DesktopAppEntry>,
    },
    /// The mountpoint, or why unlocking or mounting failed.
    /// `tab_id`: the tab active when the passphrase was given.
    LuksUnlockFinished {
        tab_id: Option<Uuid>,
        result: Result<PathBuf, String>,
    },
    TrashLoaded {
        generation: u64,
        result: Result<Vec<TrashEntry>, String>,
    },
    /// Empty Trash progress, at most every 50 ms.
    TrashEmptyProgress(EmptyTrashProgress),
    TrashActionDone {
        result: Result<String, String>,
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
    ThumbnailReady {
        generation: u64,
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
    ArchiveOpFinished {
        result: Result<(String, PathBuf), String>,
        retry_extract: Option<(PathBuf, Vec<String>, PathBuf)>,
    },
    Transfer(TransferEvent),
    ShellOpFinished {
        result: Result<Option<String>, String>,
        refresh: bool,
    },
    FolderSizesReady {
        tab_id: Uuid,
        generation: u64,
        sizes: Vec<(PathBuf, FolderSize)>,
    },
    GlobalSearchReady {
        generation: u64,
        outcome: Result<SearchOutcome, String>,
    },
    DiskScan {
        generation: u64,
        event: DiskScanEvent,
    },
    /// Delete finished: the undo for what moved to the Trash, and the message to show.
    TrashFinished {
        undo: Option<UndoAction>,
        result: Result<String, String>,
    },
    DiskPickedFolder {
        /// The scan generation when the picker opened.
        generation: u64,
        res: Result<Option<PathBuf>, String>,
    },
    DiskTrashFinished {
        path: PathBuf,
        name: String,
        permanent: bool,
        result: Result<(), String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone)]
struct ToastBanner {
    message: SharedString,
    kind: ToastKind,
    id: u64,
}

/// Live video playback session active inside the QuickLook modal.
pub struct VideoPlaybackState {
    pub generation: u64,
    pub path: PathBuf,
    /// `preview_stamp` of the video when playback started.
    pub stamp: (i64, Option<u64>),
    pub handle: VideoPlayerHandle,
    pub frame: Option<Arc<RenderImage>>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playing: bool,
    pub muted: bool,
    pub volume: u8,
    pub native_width: u32,
    pub native_height: u32,
    pub ready: bool,
    pub error: Option<String>,
    pub scrubbing: bool,
    pub dragging_volume: bool,
    pub seek_bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub volume_bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl VideoPlaybackState {
    /// A playback of `path` that has not reported a frame or its timing yet, at full volume.
    fn new(
        generation: u64,
        path: PathBuf,
        stamp: (i64, Option<u64>),
        handle: VideoPlayerHandle,
    ) -> Self {
        Self {
            generation,
            path,
            stamp,
            handle,
            frame: None,
            position_secs: 0.0,
            duration_secs: 0.0,
            playing: false,
            muted: false,
            volume: 100,
            native_width: 0,
            native_height: 0,
            ready: false,
            error: None,
            scrubbing: false,
            dragging_volume: false,
            seek_bar_bounds: Rc::new(Cell::new(None)),
            volume_bar_bounds: Rc::new(Cell::new(None)),
        }
    }

    /// Takes the player's position, duration and play state; the position is left alone while
    /// the user drags the seek bar.
    fn set_timing(&mut self, position_secs: f64, duration_secs: f64, playing: bool) {
        if !self.scrubbing {
            self.position_secs = position_secs;
        }
        self.duration_secs = duration_secs;
        self.playing = playing;
    }
}

/// Active or recently finished background transfer job tracked by the UI drawer.
pub struct TransferJobState {
    pub snapshot: TransferSnapshot,
    pub control: Arc<TransferControl>,
    pub sources: Vec<PathBuf>,
}

/// UI-bound state for a single explorer pane.
pub struct PaneUiState {
    pub scroll_handle: UniformListScrollHandle,
    /// Virtual list of the grouped Grid (group headers are shorter than tile rows, so it cannot
    /// be a uniform list) and the rows it was last laid out with.
    pub grouped_grid: ListState,
    pub grouped_grid_rows: RefCell<Rc<Vec<GridDisplayRow>>>,
    columns: columns::ColumnsState,
    pub crumb_scroll: ScrollHandle,
    pub crumb_pin_end: Cell<bool>,
    pub crumb_last_path: RefCell<String>,
    pub address_input: Entity<InputState>,
    pub filter_input: Entity<InputState>,
    /// The filter box is shown after `/` until it loses focus while empty.
    pub filter_open: bool,
    pub editing_address: bool,
    /// Directory names offered by the last ambiguous Tab completion in the address bar.
    pub address_candidates: Vec<String>,
    /// Inline suggestion shown after the typed address (accepted with Right or End).
    pub address_suggestion: Option<String>,
    watcher: Option<DirectoryWatcher>,
    _subs: Vec<Subscription>,
}

/// Combined domain model and GPUI controls for one top-level tab.
pub struct TabUiState {
    pub model: TabModel,
    pub ui: PaneUiState,
}

/// Active column whose right-edge divider is being drag-resized in Details view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnDivider {
    Name,
    Modified,
    Type,
    Size,
}

#[derive(Debug, Clone)]
pub struct ColumnResizeState {
    pub divider: ColumnDivider,
    pub start_x: f32,
    pub pane_avail_cols: f32,
    pub start_name: f32,
    pub start_modified: f32,
    pub start_type: f32,
    pub start_size: f32,
    pub show_modified: bool,
    pub show_type: bool,
    pub show_size: bool,
    pub moved: bool,
}

/// Live rubber-band / marquee drag selection state (click empty pane space + drag).
#[derive(Debug, Clone)]
pub struct MarqueeSelection {
    pub tab_id: Uuid,
    pub origin_x: f32,
    pub origin_y: f32,
    pub origin_content_y: f32,
    pub current_x: f32,
    pub current_y: f32,
    pub active: bool,
    pub additive: bool,
    pub initial_selection: Vec<usize>,
}

/// Tracks the last single-clicked target so rapid clicks after opening or navigating into a folder
/// (where GPUI reports `click_count >= 3` at the same screen coordinates within the double-click
/// interval) never activate a newly revealed item on its first click, while still allowing fast
/// consecutive double-clicks through nested folders without pausing.
#[derive(Debug, Clone)]
struct DoubleClickGuard<T> {
    armed: Option<T>,
}

impl<T> Default for DoubleClickGuard<T> {
    fn default() -> Self {
        Self { armed: None }
    }
}

impl<T: PartialEq> DoubleClickGuard<T> {
    fn reset(&mut self) {
        self.armed = None;
    }

    fn register_click(
        &mut self,
        target: T,
        click_count: usize,
        has_selection_modifiers: bool,
    ) -> bool {
        if has_selection_modifiers {
            self.armed = None;
            return false;
        }
        if click_count >= 2 && self.armed.as_ref() == Some(&target) {
            self.armed = None;
            true
        } else {
            self.armed = Some(target);
            false
        }
    }
}

/// Active state when File Manager is launched as an external Open/Save File Picker dialog.
pub struct FilePickerState {
    pub options: FilePickerOptions,
    /// The picker's file-type filters, resolved (the current filter appended when unlisted).
    pub filters: Vec<PickerFilter>,
    /// Index of the active filter in `filters`; `None` when there are none.
    pub active_filter: Option<usize>,
    pub save_input: Option<Entity<InputState>>,
    _subs: Vec<Subscription>,
}

/// Root GPUI view coordinating tabs, transfers, preview/QuickLook, and OS shell.
pub struct Workspace {
    focus_handle: FocusHandle,
    /// Held by an open modal without a text field ([`Workspace::modal_takes_focus`]): Tab
    /// stays inside the modal, and its keys reach the workspace key handler.
    modal_focus: FocusHandle,
    /// Scroll position of the Settings content pane (PageUp / PageDown).
    pub settings_scroll: ScrollHandle,
    /// Scroll position of a scrollable QuickLook preview: a zoomed PDF page, Markdown or code
    /// (Shift+↑ / ↓ by a line, Shift+PageUp / PageDown by a screen).
    pub quicklook_scroll: ScrollHandle,
    pub settings: AppSettings,
    pub effective_colors: ColorOverrides,
    pub theme_mode_override: Option<bool>,
    pub active_theme_name: Option<String>,
    pub config_error: Option<String>,
    pub system_is_dark: bool,
    pub volumes: Vec<VolumeInfo>,
    pub locked_luks_volumes: Vec<LockedLuksVolume>,
    pub file_picker: Option<FilePickerState>,
    pub known_folders: Vec<KnownFolder>,
    pub gtk_bookmarks: Vec<(String, PathBuf)>,
    pub discovered_scripts: Vec<CustomScript>,
    pub trash_items: Vec<TrashEntry>,
    pub trash_loading: bool,
    /// Bumped by each Trash listing; an older listing that arrives late is dropped.
    trash_generation: u64,
    /// Selected rows and the keyboard cursor in the Trash view.
    pub trash_selection: SelectionSet,
    pub trash_scroll: ScrollHandle,
    pub trash_error: Option<String>,
    /// Set while Empty Trash runs.
    pub trash_emptying: Option<EmptyTrashProgress>,
    pub tabs: Vec<TabUiState>,
    pub active_tab_index: usize,
    pub context_menu: Option<ContextMenuState>,
    pub active_modal: Option<ActiveModal>,
    pub settings_category: SettingsCategory,
    pub(crate) titlebar_drag_armed: bool,
    modal_subs: Vec<Subscription>,
    pub global_search: Option<GlobalSearchState>,
    global_search_subs: Vec<Subscription>,
    /// Generation of the last search, kept across closes so a reopened search never takes a
    /// result meant for the one before.
    global_search_generation: u64,
    pub bulk_rename: Option<BulkRenameState>,
    bulk_rename_subs: Vec<Subscription>,
    pub command_palette: Option<CommandPaletteState>,
    command_palette_subs: Vec<Subscription>,
    folder_size_cache: HashMap<PathBuf, FolderSize>,
    folder_size_cancels: HashMap<Uuid, Arc<AtomicBool>>,
    /// Stops a search tab's walk once its listing is replaced or the tab closes.
    listing_cancels: HashMap<Uuid, Arc<AtomicBool>>,
    pub quicklook_open: bool,
    pub preview_location: Option<Location>,
    /// `preview_stamp` of the previewed item when its preview was loaded.
    preview_stamp: (i64, Option<u64>),
    pub preview_payload: PreviewPayload,
    pub preview_generation: u64,
    pub pdf_zoom: f32,
    pdf_page_cache: HashMap<u32, (Arc<RenderImage>, u32, u32)>,
    pub video_playback: Option<VideoPlaybackState>,
    video_generation: u64,
    stale_gpu_images: Vec<Arc<RenderImage>>,
    _window_bounds_sub: Subscription,
    pub transfers: Vec<TransferJobState>,
    /// Keyboard cursor in the Transfers drawer (Ctrl+J); see [`Workspace::transfer_cursor`].
    transfer_cursor: Option<usize>,
    pub conflict_queue: VecDeque<ConflictPrompt>,
    pub conflict_apply_to_all: bool,
    /// When the conflict prompt on screen appeared (see `handle_conflict_key`).
    pub conflict_shown_at: Instant,
    undo_history: UndoHistory,
    cut_paths: HashSet<PathBuf>,
    shell_worker: ShellWorker,
    thumbnails: ThumbnailCache,
    system_icons: SystemIconCache,
    system_icon_generation: u64,
    toast: Option<ToastBanner>,
    toast_seq: u64,
    type_ahead_buf: String,
    type_ahead_at: Instant,
    /// The item type-ahead last selected; once the selection moves elsewhere (Enter, arrows, a
    /// click), the next letter starts a new prefix.
    type_ahead_hit: Option<Location>,
    last_window_geometry: Option<WindowGeometry>,
    /// This window's entry in `OpenWindowSessions`.
    window_id: WindowId,
    last_window_title: String,
    pub marquee: Option<MarqueeSelection>,
    pub column_resize: Option<ColumnResizeState>,
    entry_claimed_mouse_down: bool,
    pending_collapse_selection: Option<(Uuid, usize)>,
    entry_double_click: DoubleClickGuard<Location>,
    disk_double_click: DoubleClickGuard<NodeId>,
    pub disk_analyzer: DiskAnalyzerState,
    deferred_panes: HashSet<Uuid>,
    /// Results from background work. The receiver ends only with this workspace (its window
    /// closed), so senders ignore a failed send: there is no window left to report to.
    bg_tx: UnboundedSender<BgEvent>,
}

impl Workspace {
    pub fn active_tab(&self) -> Option<&TabUiState> {
        self.tabs.get(self.active_tab_index)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TabUiState> {
        self.tabs.get_mut(self.active_tab_index)
    }

    /// Returns the most recently observed window geometry (size, position, monitor, maximized).
    pub fn current_window_geometry(&self) -> Option<WindowGeometry> {
        self.last_window_geometry
    }

    /// Resolves the active dynamic surface, text, accent, syntax, and backdrop palette.
    pub fn palette(&self) -> Palette {
        resolve_palette_with_overrides(
            &self.settings,
            &self.effective_colors,
            self.theme_mode_override,
            self.system_is_dark,
        )
    }
}

async fn smol_sleep(duration: Duration) {
    let (tx, rx) = futures_channel::oneshot::channel::<()>();
    tokio_runtime().spawn(async move {
        tokio::time::sleep(duration).await;
        let _ = tx.send(());
    });
    let _ = rx.await;
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.disk_analyzer.cancel.store(true, Ordering::Relaxed);
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
