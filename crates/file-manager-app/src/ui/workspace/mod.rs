//! Workspace state, construction, and shared UI types.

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
pub(crate) use session::{begin_window_restore, end_window_restore, forget_window_session};
pub use transfers::is_valid_internal_drop_target;

#[path = "../columns.rs"]
pub(crate) mod columns;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use file_manager_core::{
    AccentPreset, AppSession, AppSettings, ColorOverrides, ConfigLoadResult, CustomScript,
    DetailsDisplayRow, EntryFlags, FileEntry, FileKind, GridDisplayRow, GroupBy, IconStyle,
    InterfaceSize, KnownFolder, KnownFolderKind, Location, PaneModel, SavedPaneState, SavedWindow,
    SearchScope, SidebarSection, SizeUnit, SortColumn, SortSpec, TabModel, ThemePreset, ViewMode,
    VolumeInfo, WindowGeometry, sort_entries,
};
use file_manager_disk::{DiskScanEvent, DiskScanTarget, DiskSortColumn, NodeId, spawn_disk_scan};
use file_manager_ops::{
    BulkRenameSpec, ConflictDecision, ConflictPrompt, ConflictResolution, LeftOut, RenameCasing,
    TransferControl, TransferEvent, TransferKind, TransferSnapshot, TransferStatus, UndoAction,
    UndoHistory, execute_bulk_rename, preview_bulk_rename, spawn_transfer_job,
    unique_keep_both_path,
};
use file_manager_platform::{
    DesktopAppEntry, DirectoryWatcher, EmptyTrashProgress, FilePickerOptions, LaunchIntent,
    LockedLuksVolume, MountWatcher, ShellWorker, TrashEntry, VideoNotify, VideoPlayerHandle,
    VideoStartOptions, clear_clipboard, create_hardlink, create_symlink, delete_permanently_batch,
    discover_directory_scripts, empty_trash, get_clipboard_files, home_trash_info_dir,
    launch_with_desktop_app, list_gtk_bookmarks, list_known_folders, list_locked_luks_volumes,
    list_open_with_apps, list_trash_items, list_volumes, move_to_trash, open_in_editor, open_item,
    open_terminal_here, pick_folder_dialog, purge_trash_items, restore_all_trash_items,
    restore_trash_items, run_custom_script, set_clipboard_files, set_linux_icon_theme,
    spawn_video_player, system_prefers_dark_mode, unlock_and_mount_luks, unmount_volume,
};
use file_manager_vfs::archive::{
    ExtractClash, ExtractSummary, compress_to_zip, extract_archive_entries,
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
    LuksUnlockFinished(Result<PathBuf, String>),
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
        /// `DiskAnalyzerState::tree_version` when the delete was confirmed.
        tree_version: u64,
        node_id: NodeId,
        path: PathBuf,
        name: String,
        permanent: bool,
        result: Result<(), String>,
    },
}

#[derive(Clone, Copy)]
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
    /// Keyboard-highlighted row in the Trash view.
    pub trash_cursor: usize,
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
    pub fn new(
        config_load: ConfigLoadResult,
        system_is_dark: bool,
        initial_intent: LaunchIntent,
        initial_session: Option<SavedWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ConfigLoadResult {
            settings,
            effective_colors,
            theme_mode_override,
            theme_name: active_theme_name,
            error: config_error,
            ..
        } = config_load;
        set_linux_icon_theme(&settings.icon_theme);
        let (bg_tx, mut bg_rx) = unbounded::<BgEvent>();

        spawn_startup_probe(bg_tx.clone());

        let shell_worker = ShellWorker::spawn();
        let mut missing_picker_dir = None;
        let (file_picker, explicit_launch) = match initial_intent {
            LaunchIntent::FilePicker(opts) => {
                missing_picker_dir = opts.initial_dir.clone().filter(|p| !p.is_dir());
                // An open dialog given a file starts with that file selected.
                let select = opts.initial_name.clone().filter(|_| !opts.save);
                let (picker, start_dir) = Self::build_file_picker(opts, window, cx);
                (Some(picker), Some((start_dir, select)))
            }
            intent => (None, launch_target(&intent)),
        };
        let initial_window_geom = initial_session.as_ref().and_then(|s| s.window);

        let window_bounds_sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.capture_window_geometry(window, Some(cx));
        });
        let disk_analyzer = DiskAnalyzerState::new(window, cx);

        let mut ws = Self {
            focus_handle: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            settings_scroll: ScrollHandle::new(),
            settings,
            effective_colors,
            theme_mode_override,
            active_theme_name,
            config_error,
            system_is_dark,
            volumes: Vec::new(),
            locked_luks_volumes: Vec::new(),
            file_picker,
            known_folders: Vec::new(),
            gtk_bookmarks: Vec::new(),
            discovered_scripts: Vec::new(),
            trash_items: Vec::new(),
            trash_cursor: 0,
            trash_scroll: ScrollHandle::new(),
            trash_loading: false,
            trash_generation: 0,
            trash_error: None,
            trash_emptying: None,
            tabs: Vec::new(),
            active_tab_index: 0,
            context_menu: None,
            active_modal: None,
            settings_category: SettingsCategory::Appearance,
            titlebar_drag_armed: false,
            modal_subs: Vec::new(),
            global_search: None,
            global_search_subs: Vec::new(),
            global_search_generation: 0,
            bulk_rename: None,
            bulk_rename_subs: Vec::new(),
            command_palette: None,
            command_palette_subs: Vec::new(),
            folder_size_cache: HashMap::new(),
            folder_size_cancels: HashMap::new(),
            listing_cancels: HashMap::new(),
            quicklook_open: false,
            preview_location: None,
            preview_stamp: (0, None),
            preview_payload: PreviewPayload::Loading,
            preview_generation: 0,
            pdf_zoom: 1.0,
            pdf_page_cache: HashMap::new(),
            video_playback: None,
            video_generation: 0,
            stale_gpu_images: Vec::new(),
            _window_bounds_sub: window_bounds_sub,
            transfers: Vec::new(),
            transfer_cursor: None,
            conflict_queue: VecDeque::new(),
            conflict_apply_to_all: false,
            conflict_shown_at: Instant::now(),
            undo_history: UndoHistory::default(),
            cut_paths: HashSet::new(),
            shell_worker,
            thumbnails: ThumbnailCache::default(),
            system_icons: SystemIconCache::default(),
            system_icon_generation: 0,
            toast: None,
            toast_seq: 0,
            type_ahead_buf: String::new(),
            type_ahead_at: Instant::now() - Duration::from_secs(5),
            type_ahead_hit: None,
            last_window_geometry: initial_window_geom,
            window_id: window.window_handle().window_id(),
            last_window_title: "File Manager".to_string(),
            marquee: None,
            column_resize: None,
            entry_claimed_mouse_down: false,
            pending_collapse_selection: None,
            entry_double_click: DoubleClickGuard::default(),
            disk_double_click: DoubleClickGuard::default(),
            disk_analyzer,
            deferred_panes: HashSet::new(),
            bg_tx,
        };

        cx.spawn_in(window, async move |weak, cx| {
            while let Some(event) = bg_rx.next().await {
                let alive = weak.update_in(cx, |this, window, cx| {
                    this.handle_bg_event(event, window, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let opened_from_session = initial_session.is_some();
        let restored = if ws.settings.restore_tabs_on_startup
            && let Some(session) = initial_session
            && !session.tabs.is_empty()
        {
            ws.restore_tabs_from_session(session, window, cx);
            true
        } else {
            false
        };

        if let Some((loc, pending_select)) = explicit_launch {
            ws.open_tab_with_selection(loc, pending_select, window, cx);
        } else if !restored {
            ws.open_tab_with_selection(Location::home(), None, window, cx);
        }
        if opened_from_session {
            // Into the shared session at once, so this window is kept even if another closes
            // first; the file is written once every saved window is open.
            ws.record_session_snapshot(cx);
            if let Err(err) = end_window_restore(cx) {
                ws.show_toast(err, ToastKind::Error, cx);
            }
        }

        if let Some(err) = ws.config_error.clone() {
            ws.show_toast(err, ToastKind::Error, cx);
        }
        if let Some(dir) = missing_picker_dir {
            ws.show_toast(
                format!("{} is not a folder; showing Home", dir.display()),
                ToastKind::Error,
                cx,
            );
        }
        ws.focus_initial_target(window, cx);
        ws
    }

    /// Picker state for `--file-picker` / `--save-picker` runs and the folder to start in.
    fn build_file_picker(
        options: FilePickerOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (FilePickerState, Location) {
        let start_dir = options
            .initial_dir
            .clone()
            .filter(|p| p.is_dir())
            .map(Location::local)
            .unwrap_or_else(Location::home);
        let mut picker = FilePickerState {
            options,
            save_input: None,
            _subs: Vec::new(),
        };
        if picker.options.save {
            let initial_name = picker
                .options
                .initial_name
                .clone()
                .unwrap_or_else(|| "untitled".to_string());
            let input = cx.new(|cx| {
                let mut st = InputState::new(window, cx).placeholder("File name...");
                st.set_value(initial_name, window, cx);
                st
            });
            picker._subs.push(cx.subscribe_in(
                &input,
                window,
                |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.confirm_file_picker(cx);
                        // The replace question takes the keys: the name cannot change under it.
                        if matches!(this.active_modal, Some(ActiveModal::ConfirmReplace { .. })) {
                            this.focus_handle.focus(window, cx);
                        }
                    }
                },
            ));
            picker.save_input = Some(input);
        }
        (picker, start_dir)
    }

    /// A save picker starts in its name field with the name selected, so typing replaces it.
    pub(super) fn focus_initial_target(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .file_picker
            .as_ref()
            .and_then(|p| p.save_input.as_ref())
        {
            Some(input) => {
                input.update(cx, |s, cx| s.focus(window, cx));
                window.dispatch_action(Box::new(SelectAll), cx);
            }
            None => self.focus_handle.focus(window, cx),
        }
    }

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

/// Lists folders, bookmarks, scripts and volumes off the UI thread so the first frame paints at
/// once even when network drives or sleeping disks are slow to answer. Then lists the drives
/// again at each mount or unmount (a LUKS unlock included) while the window is open.
fn spawn_startup_probe(tx: UnboundedSender<BgEvent>) {
    std::thread::Builder::new()
        .name("file-manager-startup-probe".to_string())
        .spawn(move || {
            let _ = tx.unbounded_send(BgEvent::StartupFastDataReady {
                known_folders: list_known_folders(),
                gtk_bookmarks: list_gtk_bookmarks(),
                discovered_scripts: discover_directory_scripts(&AppSettings::scripts_dir()),
            });
            // Opened before the first listing, so a mount in between is not missed.
            let watcher = MountWatcher::open();
            let send_volumes = || {
                let volumes = list_volumes();
                let locked_luks = list_locked_luks_volumes();
                tx.unbounded_send(BgEvent::VolumesListed(volumes, locked_luks))
                    .is_ok()
            };
            if !send_volumes() {
                return;
            }
            let stopped = |err: String| {
                let _ = tx.unbounded_send(BgEvent::ShellOpFinished {
                    result: Err(format!("Drives mounted later will not show: {err}")),
                    refresh: false,
                });
            };
            let watcher = match watcher {
                Ok(watcher) => watcher,
                Err(err) => return stopped(format!("/proc/self/mounts: {err}")),
            };
            // The timeout only notices a closed window.
            while !tx.is_closed() {
                match watcher.wait(Duration::from_secs(2)) {
                    Ok(true) if !send_volumes() => return,
                    Ok(_) => {}
                    Err(err) => return stopped(err.to_string()),
                }
            }
        })
        .expect("failed to spawn file-manager-startup-probe thread");
}
