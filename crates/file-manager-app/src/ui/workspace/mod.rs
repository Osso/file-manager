//! Workspace state, construction, and shared UI types.

mod address_bar;
mod archives;
mod background;
mod bg_event;
use bg_event::{BgEvent, DiskEvent, DriveEvent, ListingEvent, MediaEvent, TrashEvent};
mod bulk_rename;
mod command_palette;
mod context_actions;
mod directory;
mod disk;
mod disk_keys;
mod favorites;
mod file_operations;
mod file_picker;
mod keybindings;
mod keyboard;
mod layout;
mod lifecycle;
mod links;
mod marquee;
mod navigation;
use navigation::{launch_target, parent_selecting};
mod notifications;
mod pane_motion;
mod quicklook;
mod quicklook_motion;
mod render;
mod search;
mod selection;
mod session;
mod settings;
mod tabs;
mod thumbnails;
#[cfg(test)]
#[path = "tests.rs"]
mod transfer_drop_tests;
mod transfers;
mod volumes;

pub(crate) use context_actions::new_tab_target;
pub use directory::TransferFolders;
pub(crate) use session::{
    begin_window_restore, end_window_restore, forget_window_session, mark_secondary_process,
    owns_session_file,
};
pub(crate) use transfers::is_path_cut;
pub use transfers::{
    drop_kind, is_valid_internal_drop_target, is_valid_trash_drop_target, trash_drop_sources,
};

#[path = "../columns.rs"]
pub(crate) mod columns;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use file_manager_core::{
    AccentPreset, AppSession, AppSettings, ArchivePath, ColorOverrides, ConfigLoadResult,
    DetailsDisplayRow, EntryFlags, FileEntry, FileKind, GridDisplayRow, GroupBy, IconStyle,
    InterfaceSize, KnownFolder, KnownFolderKind, Location, PaneModel, PickerEntryFilter,
    PickerFilter, PreviewStamp, SavedPaneState, SavedWindow, SearchScope, SelectionSet,
    SidebarSection, SizeUnit, SortColumn, SortSpec, TabModel, ThemePreset, ViewMode, VolumeInfo,
    WindowGeometry, sort_entries, stepped_filter,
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
    LaunchIntent, MountWatcher, ShellWorker, TrashEntry, UnmountedVolume, VideoNotify,
    VideoPlayerHandle, VideoStartOptions, clear_clipboard, create_hardlink, create_symlink,
    delete_permanently_batch, empty_trash, get_clipboard_files, home_trash_info_dir,
    launch_with_desktop_app, list_gtk_bookmarks, list_known_folders, list_open_with_apps,
    list_trash_items, list_unmounted_volumes, list_volumes, mime_db, mount_volume, open_in_editor,
    open_item, open_terminal_here, pick_folder_dialog, purge_trash_items,
    redetect_system_icon_theme, refresh_mime_db_if_changed, resolve_picker_filters,
    restore_all_trash_items, restore_trash_items, set_clipboard_files, set_linux_icon_theme,
    spawn_video_player, unlock_and_mount_luks, unmount_volume,
};
use file_manager_vfs::archive::{
    COMPRESS_CANCELLED, EXTRACT_CANCELLED, ExtractClash, ExtractSummary, ZipSummary,
    compress_to_zip_cancellable, extract_archive_entries, is_archive_password_error,
    is_supported_archive, set_archive_password, strip_archive_password_prefix,
};
use file_manager_vfs::folder_size::{FolderSize, resolve_folder_sizes};
use file_manager_vfs::search::{SearchOutcome, execute_search, execute_search_listing};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, DragMoveEvent, Entity, FocusHandle, Focusable, Global,
    KeyDownEvent, ListAlignment, ListOffset, ListState, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection, Pixels, Point, RenderImage,
    ScrollEvent, ScrollHandle, ScrollStrategy, SharedString, Subscription, UniformListScrollHandle,
    Window, WindowBounds, WindowId,
    component::{
        Size, StyledExt as _, h_flex,
        input::{InputEvent, InputState, MoveToEnd, SelectAll},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use gpui_widgets::{Button, ShortcutsPage};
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
    DiskAnalyzerState, DiskAnalyzerTab, DiskTrashConfirm, DiskViewChange, is_deletable_disk_path,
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
        PreviousSidebarRow,
        NextSidebarRow,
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

pub(crate) fn tokio_runtime() -> &'static tokio::runtime::Runtime {
    TOKIO_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("failed to initialize Tokio runtime")
    })
}

/// What a confirmed quit-transfers question ends: the whole application, or just the
/// window that was closing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitScope {
    App,
    Window,
}

/// An unmount or eject confirmed at the jobs question, waiting for the cancelled jobs
/// of `job_ids` to stop before `udisksctl` runs.
#[derive(Debug, Clone)]
pub struct PendingUnmount {
    pub mount_point: PathBuf,
    pub eject: bool,
    pub job_ids: Vec<Uuid>,
}

/// Process-wide lifecycle commands sent from any `Workspace` window to `main.rs`.
#[derive(Debug, Clone)]
pub enum AppCommand {
    /// A window wrote these settings to `config.toml`; the other windows take them.
    SettingsSaved(Arc<AppSettings>),
    /// A Copy or Move finished. The initiating window already applied these changes.
    TransferFinished {
        origin: WindowId,
        folders: TransferFolders,
    },
    /// Triggers a full reload of `config.toml` + `theme_file` across all open windows.
    ReloadConfigFromDisk,
    /// Ctrl+Q in some window: quit at once, or ask in the newest window when transfers run.
    RequestQuit,
    /// Cancels every window's running transfers for `scope`, then proceeds with the quit.
    CancelTransfersQuit(QuitScope),
    /// A window asked to quit after its transfers stopped; quits only when no transfer goes.
    TryForceQuit,
    /// Closes this window as its close button does: asks first while its transfers run.
    CloseWindow(gpui_kit::AnyWindowHandle),
    /// A window asked to open `path` in a fresh window, beside the restored ones.
    OpenNewWindow(Box<std::path::PathBuf>),
}

/// Shared process-level control state stored as a GPUI `Global`.
pub struct AppCommandBus {
    pub tx: UnboundedSender<AppCommand>,
}

impl Global for AppCommandBus {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug)]
struct ToastBanner {
    message: SharedString,
    kind: ToastKind,
    id: u64,
}

/// Live video playback session active inside the QuickLook modal.
pub struct VideoPlaybackState {
    pub generation: u64,
    pub path: PathBuf,
    /// The video's `preview_stamp` when playback started.
    pub stamp: PreviewStamp,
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
    fn new(generation: u64, path: PathBuf, stamp: PreviewStamp, handle: VideoPlayerHandle) -> Self {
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
    /// The archive this job writes (a compression's ZIP, or an extraction's source
    /// archive): the job uses the drive it sits on beside its sources and target.
    pub archive_path: Option<PathBuf>,
    /// The active tab when the job started, if it showed the target folder, and the names
    /// selected in it then: the finished job selects what it made there unless the user
    /// changed the selection since.
    pub selection_at_start: Option<(Uuid, BTreeSet<OsString>)>,
}

/// UI-bound state for a single explorer pane.
pub struct PaneUiState {
    pub scroll_handle: UniformListScrollHandle,
    pub(crate) grid: layout::GridLayout,
    columns: columns::ColumnsState,
    pub crumb_scroll: ScrollHandle,
    pub crumb_pin_end: Cell<bool>,
    pub crumb_last_path: RefCell<String>,
    pub address_input: Entity<InputState>,
    pub filter_input: Entity<InputState>,
    /// Direct editing by shortcut or click. A non-empty filter also shows without focus.
    pub filter_open: bool,
    /// The field's actual starting text while editing. It can differ from the path on disk.
    pub initial_address: Option<SharedString>,
    /// Directory names offered by the last ambiguous Tab completion in the address bar.
    pub address_candidates: Vec<String>,
    /// Inline suggestion shown after the typed address (accepted with Right or End).
    pub address_suggestion: Option<String>,
    watcher: Option<DirectoryWatcher>,
    /// Counts the watch requests: only the answer to the last one is kept.
    watch_ticket: u64,
    /// The saved folder this restored tab stands in for: it was not there at startup (its drive
    /// was not mounted). It stays in the session until the tab goes to another place.
    missing_saved_location: Option<Location>,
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
    /// The widths shown when the drag began (0 for a hidden column).
    pub start_name: f32,
    pub start_modified: f32,
    pub start_type: f32,
    pub start_size: f32,
    /// The saved Modified, Type and Size widths: what a column the drag does not resize keeps,
    /// though a narrow pane shows it compressed.
    pub pref_modified: f32,
    pub pref_type: f32,
    pub pref_size: f32,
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
    pub initial_selection: Rc<HashSet<Location>>,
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
    /// Original bytes from the caller or a chosen file, until the first edit.
    save_original: Option<OsString>,
    _subs: Vec<Subscription>,
}

/// Root GPUI view coordinating tabs, transfers, preview/QuickLook, and OS shell.
pub struct Workspace {
    focus_handle: FocusHandle,
    /// Held by an open modal without a text field ([`Workspace::modal_takes_focus`]): Tab
    /// stays inside the modal, and its keys reach the workspace key handler.
    modal_focus: FocusHandle,
    pub(crate) sidebar_scroll: ScrollHandle,
    /// The next drawing of the sidebar scrolls its marked row into view.
    pub(crate) reveal_sidebar_row: std::cell::Cell<bool>,
    /// Scroll position of the Settings content pane (PageUp / PageDown).
    /// How far each Settings page is scrolled, in the order of `SettingsCategory::ALL`.
    settings_scrolls: [ScrollHandle; SettingsCategory::ALL.len()],
    /// Scroll position of a scrollable QuickLook preview: a zoomed PDF page, Markdown or code
    /// (Shift+↑ / ↓ by a line, Shift+PageUp / PageDown by a screen).
    pub quicklook_scroll: ScrollHandle,
    pub settings: AppSettings,
    /// Last successful load or save, before live edits such as column drags.
    saved_settings: Arc<AppSettings>,
    pub effective_colors: ColorOverrides,
    pub theme_mode_override: Option<bool>,
    pub active_theme_name: Option<String>,
    pub(crate) config_notice: Option<String>,
    config_error: Option<String>,
    pub system_is_dark: bool,
    pub volumes: Vec<VolumeInfo>,
    pub unmounted_volumes: Vec<UnmountedVolume>,
    pub file_picker: Option<FilePickerState>,
    pub known_folders: Vec<KnownFolder>,
    pub gtk_bookmarks: Vec<(String, PathBuf)>,
    trash_items: Vec<TrashEntry>,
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
    pub tab_scroll: ScrollHandle,
    pub active_tab_index: usize,
    pub context_menu: Option<ContextMenuState>,
    pub active_modal: Option<ActiveModal>,
    /// Lookups started before the next overlay share a ticket. Opening an overlay retires it.
    pending_open_with: Option<Uuid>,
    pub settings_category: SettingsCategory,
    pub shortcuts_page: Option<Entity<ShortcutsPage>>,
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
    /// Panes with a listing on its way: true when their folder changed since it began.
    listings_in_flight: HashMap<Uuid, bool>,
    /// The number of the drive listing shown (see `send_volumes`).
    volumes_listed: u64,
    pub quicklook_open: bool,
    quicklook_motion: quicklook_motion::QuickLookMotion,
    pane_motion: pane_motion::PaneMotion,
    pub preview_location: Option<Location>,
    /// The previewed item's `preview_stamp` when its preview was loaded.
    preview_stamp: PreviewStamp,
    pub preview_payload: PreviewPayload,
    pub preview_generation: u64,
    pub pdf_zoom: f32,
    pdf_page_cache: HashMap<u32, (Arc<RenderImage>, u32, u32)>,
    pub video_playback: Option<VideoPlaybackState>,
    video_generation: u64,
    stale_gpu_images: Vec<Arc<RenderImage>>,
    _window_subs: [Subscription; 2],
    pub transfers: Vec<TransferJobState>,
    /// Cancel flags of the archive jobs (extractions and compressions) in the drawer,
    /// by job id; a flag's copy in the job thread stops it between items and inside a
    /// file's copy.
    archive_job_cancels: HashMap<Uuid, Arc<AtomicBool>>,
    /// Keyboard cursor in the Transfers drawer (Ctrl+J); see [`Workspace::transfer_cursor`].
    transfer_cursor: Option<usize>,
    pub conflict_queue: VecDeque<ConflictPrompt>,
    pub conflict_apply_to_all: bool,
    /// When the conflict prompt on screen appeared (see `handle_conflict_key`).
    pub conflict_shown_at: Instant,
    undo_history: UndoHistory,
    shell_worker: ShellWorker,
    thumbnails: ThumbnailCache,
    system_icons: SystemIconCache,
    system_icon_generation: u64,
    /// The toasts shown, bottom-right: at most one that times out, then the errors, oldest
    /// first (see `push_toast`).
    toasts: Vec<ToastBanner>,
    toast_seq: u64,
    last_window_geometry: Option<WindowGeometry>,
    /// This window's entry in `OpenWindowSessions`.
    window_id: WindowId,
    last_window_title: String,
    pub marquee: Option<MarqueeSelection>,
    pub column_resize: Option<ColumnResizeState>,
    entry_claimed_mouse_down: bool,
    pending_collapse_selection: Option<(Uuid, Location)>,
    /// Ctrl while an internal file drag is over the window: the drag badge shows Copy and a
    /// drop copies. Kept in step by drag-move and modifiers-changed events.
    drag_copy_held: bool,
    entry_double_click: DoubleClickGuard<Location>,
    disk_double_click: DoubleClickGuard<NodeId>,
    pub disk_analyzer: DiskAnalyzerState,
    deferred_panes: HashSet<Uuid>,
    /// Ending the application, or closing this window, waits for the running transfers to
    /// stop; `None` until the user confirms that at the quit question.
    quit_pending: Option<QuitScope>,
    /// Unmounts and ejects confirmed at the unmount question that wait for the jobs they
    /// cancelled to stop.
    unmounts_pending: Vec<PendingUnmount>,
    /// Mount points with an unmount or eject asked for and not yet finished: another request
    /// for one of them is ignored (it would fail once the first one unmounted it).
    unmounts_running: HashSet<PathBuf>,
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
