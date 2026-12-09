//! Workspace state, construction, and shared UI types.

mod archives;
mod background;
mod bulk_rename;
mod command_palette;
mod context_actions;
mod directory;
mod disk;
mod favorites;
mod file_operations;
mod file_picker;
mod inspection;
mod keyboard;
mod layout;
mod lifecycle;
mod native_drop;
mod navigation;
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

use transfers::is_same_or_descendant_path;
pub use transfers::is_valid_internal_drop_target;
use transfers::paths_same;
use transfers::resolve_native_drop_transfer;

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
    DetailsDisplayRow, FileEntry, FileKind, GroupBy, IconStyle, InterfaceSize, KnownFolder,
    KnownFolderKind, Location, PaneSide, SavedPaneState, SavedTabState, SearchScope,
    SidebarSection, SizeUnit, SortColumn, SortSpec, TabModel, ThemePreset, ViewMode, VolumeInfo,
    WindowBackdrop, WindowGeometry, sort_entries,
};
use file_manager_disk::{DiskScanEvent, DiskScanTarget, DiskSortColumn, NodeId, spawn_disk_scan};
use file_manager_mft::{
    IndexServiceInstallState, IndexServiceStatus, install_service_elevated,
    query_live_service_status, query_service_install_state, rebuild_index_via_service,
    start_service_elevated, uninstall_service_elevated,
};
use file_manager_ops::{
    BulkRenameSpec, ConflictDecision, ConflictPrompt, ConflictResolution, RenameCasing,
    TransferControl, TransferEvent, TransferKind, TransferSnapshot, TransferStatus, UndoAction,
    UndoHistory, execute_bulk_rename, preview_bulk_rename, spawn_transfer_job,
    unique_keep_both_path,
};
use file_manager_platform::{
    DefaultExplorerStatus, DesktopAppEntry, DirectoryWatcher, FileLockStatus, FilePickerOptions,
    LaunchIntent, LockedLuksVolume, NativeDragOutcome, NativeDropEvent, ShellWorker, TrashEntry,
    VideoNotify, VideoPlayerHandle, VideoStartOptions, bring_current_process_window_to_front,
    create_hardlink, create_symlink, cursor_screen_pos, delete_permanently_batch,
    discover_directory_scripts, elevated_new_item, elevated_rename_item, empty_trash,
    enable_default_explorer, get_clipboard_files, inspect_file_lock, install_native_drop_target,
    is_access_denied_message, is_elevated, is_startup_prewarm_enabled, launch_with_desktop_app,
    list_gtk_bookmarks, list_known_folders, list_locked_luks_volumes, list_open_with_apps,
    list_trash_items, list_volumes, list_wsl_distros, move_to_trash, open_in_editor, open_item,
    open_terminal_here, pick_folder_dialog, purge_trash_items, query_default_explorer_status,
    restore_all_trash_items, restore_trash_items, restore_windows_explorer,
    reveal_in_windows_explorer, run_custom_script, set_clipboard_files, set_linux_icon_theme,
    set_startup_prewarm, set_win_e_interception, spawn_video_player, start_native_file_drag,
    system_prefers_dark_mode, unlock_and_mount_luks, watch_file_associations,
};
use file_manager_vfs::archive::{
    compress_to_zip, extract_archive_all, extract_archive_entries, is_archive_password_error,
    is_supported_archive, set_archive_password, strip_archive_password_prefix,
};
use file_manager_vfs::folder_size::resolve_folder_sizes;
use file_manager_vfs::hash::{FileHashes, compute_file_hashes};
use file_manager_vfs::search::{SearchOutcome, execute_search};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use gpui_kit::{
    Bounds, ClipboardItem, Context, DragMoveEvent, Entity, FocusHandle, Focusable, Global,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection,
    Pixels, Point, RenderImage, ScrollEvent, ScrollHandle, ScrollStrategy, SharedString,
    Subscription, UniformListScrollHandle, Window, WindowBounds,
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
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use uuid::Uuid;

use crate::preview::{
    PDF_PREVIEW_MAX_DIM, PreviewPayload, SystemIconCache, SystemIconKey, ThumbnailCache,
    ThumbnailKey, decode_pdf_page_from_bytes, decode_pdf_page_from_path,
    load_archive_entry_preview_blocking, load_preview_blocking, raw_bgra_to_render_image,
    resolve_system_icon_target,
};
use crate::theme::{
    Palette, RADIUS_ROW, apply_backdrop_to_window, apply_theme, crisp_resize_handle_appearance,
    effective_rem_size, resolve_palette_with_overrides, solid,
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
use crate::ui::inspector::{HashInspectState, render_inspector};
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
        ToggleSplitPane,
        SwitchActivePane,
        FocusAddressBar,
        GoBack,
        GoForward,
        GoUp,
        RefreshPane,
        OpenFavorites,
        CompleteAddress,
        AcceptAddressSuggestion,
        OpenGlobalSearch,
        OpenCommandPalette,
        OpenBulkRename,
        ToggleSidebar,
        ToggleInspector,
        ToggleHiddenFiles,
        SelectAllItems,
        CopySelected,
        CutSelected,
        PasteItems,
        UndoActionCmd,
        RedoActionCmd,
        CreateNewFolder,
        RenameSelected,
        DeleteToTrash,
        DeletePermanent,
        OpenSettings,
        CancelOrDismiss,
        Quit,
    ]
);

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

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
    /// Dynamically enables or disables the System Tray icon when the Instant Launch toggle changes.
    SyncTrayEnabled(bool),
    /// Synchronizes theme, accent, and window backdrop across all live windows in this process.
    SyncAppearance {
        theme: ThemePreset,
        accent: AccentPreset,
        backdrop: WindowBackdrop,
        backdrop_opacity: u8,
    },
    /// Synchronizes the interface size across all open windows.
    SyncInterfaceSize(InterfaceSize),
    /// Synchronizes Grid tile size across all open windows.
    SyncGridItemSize(u16),
    /// Triggers a full reload of `config.toml` + `theme_file` across all open windows.
    ReloadConfigFromDisk,
    /// Forces a clean exit (bypassing hide-to-tray on `on_window_should_close`).
    ForceQuit,
}

/// Shared process-level control state stored as a GPUI `Global`.
pub struct AppCommandBus {
    pub tx: UnboundedSender<AppCommand>,
    pub force_quit: Arc<AtomicBool>,
    pub keep_in_background: Arc<AtomicBool>,
}

impl Global for AppCommandBus {}

/// Background events sent from worker tasks onto the GPUI UI thread.
enum BgEvent {
    ColumnLoaded {
        tab_id: Uuid,
        pane_id: Uuid,
        side: PaneSide,
        column: columns::ColumnSide,
        generation: u64,
        content: columns::ColumnContent,
    },
    StartupFastDataReady {
        known_folders: Vec<KnownFolder>,
        wsl_distros: Vec<(String, PathBuf)>,
        gtk_bookmarks: Vec<(String, PathBuf)>,
        discovered_scripts: Vec<CustomScript>,
        default_explorer_status: DefaultExplorerStatus,
        service_install_state: IndexServiceInstallState,
        startup_prewarm_enabled: bool,
    },
    StartupVolumesReady(Vec<VolumeInfo>, Vec<LockedLuksVolume>),
    OpenWithAppsLoaded {
        path: PathBuf,
        apps: Vec<DesktopAppEntry>,
    },
    LuksUnlockFinished {
        device: String,
        result: Result<Option<PathBuf>, String>,
    },
    TrashLoaded(Result<Vec<TrashEntry>, String>),
    TrashActionDone {
        result: Result<String, String>,
    },
    DirectoryLoaded {
        tab_id: Uuid,
        side: PaneSide,
        generation: u64,
        sort: SortSpec,
        result: Result<Vec<FileEntry>, String>,
    },
    DirectoryChanged {
        tab_id: Uuid,
        side: PaneSide,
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
    FileAssociationsChanged,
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
    HashesReady {
        generation: u64,
        path: PathBuf,
        result: Result<FileHashes, String>,
    },
    LockChecked {
        generation: u64,
        path: PathBuf,
        status: FileLockStatus,
    },
    ArchiveOpFinished {
        result: Result<(String, PathBuf), String>,
        retry_extract: Option<(PathBuf, Vec<String>, PathBuf)>,
    },
    Transfer(TransferEvent),
    NativeShellMenuDone(Result<(), String>),
    ShellOpFinished {
        result: Result<Option<String>, String>,
        refresh_side: Option<PaneSide>,
    },
    ElevatedTextOpFinished {
        side: PaneSide,
        result: Result<(PathBuf, UndoAction), String>,
    },
    DismissToast(u64),
    FolderSizesReady {
        tab_id: Uuid,
        side: PaneSide,
        generation: u64,
        sizes: Vec<(PathBuf, u64)>,
    },
    GlobalSearchReady {
        generation: u64,
        outcome: Result<SearchOutcome, String>,
    },
    ServiceStatusReady {
        install_state: IndexServiceInstallState,
        live_status: Option<IndexServiceStatus>,
    },
    ServiceActionFinished {
        result: Result<String, String>,
        install_state: IndexServiceInstallState,
        live_status: Option<IndexServiceStatus>,
    },
    DiskScan {
        generation: u64,
        event: DiskScanEvent,
    },
    DiskPickedFolder(Result<Option<PathBuf>, String>),
    DiskTrashFinished {
        node_id: NodeId,
        path: PathBuf,
        name: String,
        permanent: bool,
        result: Result<(), String>,
    },
    NativeDrop(NativeDropEvent),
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
    pub cleanup_stage_dir: Option<PathBuf>,
}

/// UI-bound state for a single explorer pane.
pub struct PaneUiState {
    pub scroll_handle: UniformListScrollHandle,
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
    pub left_ui: PaneUiState,
    pub right_ui: Option<PaneUiState>,
}

impl TabUiState {
    pub fn pane_ui(&self, side: PaneSide) -> &PaneUiState {
        match side {
            PaneSide::Left => &self.left_ui,
            PaneSide::Right => self.right_ui.as_ref().unwrap_or(&self.left_ui),
        }
    }

    pub fn pane_ui_mut(&mut self, side: PaneSide) -> &mut PaneUiState {
        match side {
            PaneSide::Left => &mut self.left_ui,
            PaneSide::Right => self.right_ui.as_mut().unwrap_or(&mut self.left_ui),
        }
    }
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
    pub side: PaneSide,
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
    pub side: PaneSide,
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
/// (where GPUI reports `click_count >= 3` at the same screen coordinates within Windows' double-click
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

/// Root GPUI view coordinating tabs, dual-pane splits, transfers, preview/QuickLook, and OS shell.
pub struct Workspace {
    focus_handle: FocusHandle,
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
    pub wsl_distros: Vec<(String, PathBuf)>,
    pub gtk_bookmarks: Vec<(String, PathBuf)>,
    pub discovered_scripts: Vec<CustomScript>,
    pub trash_items: Vec<TrashEntry>,
    pub trash_loading: bool,
    pub trash_error: Option<String>,
    pub default_explorer_status: DefaultExplorerStatus,
    pub service_install_state: IndexServiceInstallState,
    pub service_live_status: Option<IndexServiceStatus>,
    pub service_busy: bool,
    pub tabs: Vec<TabUiState>,
    pub active_tab_index: usize,
    pub context_menu: Option<ContextMenuState>,
    pub active_modal: Option<ActiveModal>,
    pub settings_category: SettingsCategory,
    pub backdrop_slider_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    backdrop_slider_dragging: bool,
    pub(crate) titlebar_drag_armed: bool,
    modal_subs: Vec<Subscription>,
    pub global_search: Option<GlobalSearchState>,
    global_search_subs: Vec<Subscription>,
    pub bulk_rename: Option<BulkRenameState>,
    bulk_rename_subs: Vec<Subscription>,
    pub command_palette: Option<CommandPaletteState>,
    command_palette_subs: Vec<Subscription>,
    folder_size_cache: HashMap<PathBuf, u64>,
    folder_size_cancels: HashMap<(Uuid, PaneSide), Arc<AtomicBool>>,
    fresh_disk_size_dirs: HashMap<PathBuf, Instant>,
    pub native_drop_hover_side: Option<PaneSide>,
    pub quicklook_open: bool,
    pub preview_location: Option<Location>,
    pub preview_payload: PreviewPayload,
    pub preview_generation: u64,
    pub pdf_zoom: f32,
    pdf_page_cache: HashMap<u32, (Arc<RenderImage>, u32, u32)>,
    pub video_playback: Option<VideoPlaybackState>,
    video_generation: u64,
    stale_gpu_images: Vec<Arc<RenderImage>>,
    external_ole_drag_active: bool,
    pub hash_target: Option<PathBuf>,
    pub hash_state: HashInspectState,
    hash_generation: u64,
    hash_cancel: Arc<AtomicBool>,
    pub hash_verify_input: Entity<InputState>,
    pub hash_verify_text: String,
    _hash_verify_sub: Subscription,
    _window_bounds_sub: Subscription,
    pub lock_target: Option<PathBuf>,
    pub lock_status: FileLockStatus,
    lock_generation: u64,
    pub transfers: Vec<TransferJobState>,
    pub conflict_queue: VecDeque<ConflictPrompt>,
    pub conflict_apply_to_all: bool,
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
    last_window_geometry: Option<WindowGeometry>,
    last_window_title: String,
    pub marquee: Option<MarqueeSelection>,
    pub column_resize: Option<ColumnResizeState>,
    entry_claimed_mouse_down: bool,
    pending_collapse_selection: Option<(Uuid, PaneSide, usize)>,
    entry_double_click: DoubleClickGuard<(PaneSide, Location)>,
    disk_double_click: DoubleClickGuard<NodeId>,
    pub disk_analyzer: DiskAnalyzerState,
    deferred_panes: HashSet<(Uuid, PaneSide)>,
    bg_tx: UnboundedSender<BgEvent>,
}

impl Workspace {
    pub fn new(
        config_load: ConfigLoadResult,
        system_is_dark: bool,
        initial_intent: LaunchIntent,
        initial_session: Option<AppSession>,
        start_hidden: bool,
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

        // Offload all filesystem/registry discovery off the UI thread so the first frame paints
        // immediately (<1 ms) even when network drives or sleeping HDDs are slow to respond.
        let fast_tx = bg_tx.clone();
        std::thread::Builder::new()
            .name("file-manager-startup-probe".to_string())
            .spawn(move || {
                let known_folders = list_known_folders();
                let wsl_distros = list_wsl_distros();
                let gtk_bookmarks = list_gtk_bookmarks();
                let discovered_scripts = discover_directory_scripts(&AppSettings::scripts_dir());
                let default_explorer_status = query_default_explorer_status();
                let service_install_state = query_service_install_state();
                let startup_prewarm_enabled = is_startup_prewarm_enabled();
                let _ = fast_tx.unbounded_send(BgEvent::StartupFastDataReady {
                    known_folders,
                    wsl_distros,
                    gtk_bookmarks,
                    discovered_scripts,
                    default_explorer_status,
                    service_install_state,
                    startup_prewarm_enabled,
                });
                let volumes = list_volumes();
                let locked_luks = list_locked_luks_volumes();
                let _ = fast_tx.unbounded_send(BgEvent::StartupVolumesReady(volumes, locked_luks));
            })
            .ok();

        let shell_worker = ShellWorker::spawn();
        let mut file_picker: Option<FilePickerState> = None;
        let explicit_launch = match initial_intent {
            LaunchIntent::OpenLocation(path) => Some((Location::local(path), None)),
            LaunchIntent::SelectFile(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let parent = path.parent().map(Location::local).unwrap_or(Location::Home);
                Some((parent, name))
            }
            LaunchIntent::OpenNewWindow {
                location: Some(path),
                ..
            } => Some((Location::local(path), None)),
            LaunchIntent::OpenNewWindow {
                select_file: Some(path),
                ..
            } => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let parent = path.parent().map(Location::local).unwrap_or(Location::Home);
                Some((parent, name))
            }
            LaunchIntent::FilePicker(opts) => {
                let start_dir = opts
                    .initial_dir
                    .clone()
                    .filter(|p| p.is_dir())
                    .or_else(dirs::home_dir)
                    .map(Location::local)
                    .unwrap_or(Location::Home);
                let (save_input, subs) = if opts.save {
                    let initial_name = opts
                        .initial_name
                        .clone()
                        .unwrap_or_else(|| "untitled".to_string());
                    let input = cx.new(|cx| {
                        let mut st = InputState::new(window, cx).placeholder("File name...");
                        st.set_value(initial_name, window, cx);
                        st
                    });
                    let sub =
                        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
                            if matches!(ev, InputEvent::PressEnter { .. }) {
                                this.confirm_file_picker(window, cx);
                            }
                        });
                    (Some(input), vec![sub])
                } else {
                    (None, Vec::new())
                };
                file_picker = Some(FilePickerState {
                    options: opts,
                    save_input,
                    _subs: subs,
                });
                Some((start_dir, None))
            }
            _ => None,
        };
        let initial_window_geom = initial_session.as_ref().and_then(|s| s.window);

        let hash_verify_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Paste expected SHA-256 or MD5 to verify...")
        });
        let hash_verify_sub = cx.subscribe_in(
            &hash_verify_input,
            window,
            |this, state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.hash_verify_text = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );

        let window_bounds_sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.capture_window_geometry(window, Some(cx));
        });
        let disk_analyzer = DiskAnalyzerState::new(window, cx);

        let mut ws = Self {
            focus_handle: cx.focus_handle(),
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
            wsl_distros: Vec::new(),
            gtk_bookmarks: Vec::new(),
            discovered_scripts: Vec::new(),
            trash_items: Vec::new(),
            trash_loading: false,
            trash_error: None,
            default_explorer_status: DefaultExplorerStatus::Disabled,
            service_install_state: IndexServiceInstallState::NotInstalled,
            service_live_status: None,
            service_busy: false,
            tabs: Vec::new(),
            active_tab_index: 0,
            context_menu: None,
            active_modal: None,
            settings_category: SettingsCategory::Appearance,
            backdrop_slider_bounds: Rc::new(Cell::new(None)),
            backdrop_slider_dragging: false,
            titlebar_drag_armed: false,
            modal_subs: Vec::new(),
            global_search: None,
            global_search_subs: Vec::new(),
            bulk_rename: None,
            bulk_rename_subs: Vec::new(),
            command_palette: None,
            command_palette_subs: Vec::new(),
            folder_size_cache: HashMap::new(),
            folder_size_cancels: HashMap::new(),
            fresh_disk_size_dirs: HashMap::new(),
            native_drop_hover_side: None,
            quicklook_open: false,
            preview_location: None,
            preview_payload: PreviewPayload::Loading,
            preview_generation: 0,
            pdf_zoom: 1.0,
            pdf_page_cache: HashMap::new(),
            video_playback: None,
            video_generation: 0,
            stale_gpu_images: Vec::new(),
            external_ole_drag_active: false,
            hash_target: None,
            hash_state: HashInspectState::Idle,
            hash_generation: 0,
            hash_cancel: Arc::new(AtomicBool::new(false)),
            hash_verify_input,
            hash_verify_text: String::new(),
            _hash_verify_sub: hash_verify_sub,
            _window_bounds_sub: window_bounds_sub,
            lock_target: None,
            lock_status: FileLockStatus::NotChecked,
            lock_generation: 0,
            transfers: Vec::new(),
            conflict_queue: VecDeque::new(),
            conflict_apply_to_all: false,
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
            last_window_geometry: initial_window_geom,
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
            ws.open_tab_with_selection(Location::Home, None, window, cx);
        }
        if let Ok(wh) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win32) = wh.as_raw()
        {
            let drop_tx = ws.bg_tx.clone();
            let _ = install_native_drop_target(win32.hwnd.get(), move |ev| {
                let _ = drop_tx.unbounded_send(BgEvent::NativeDrop(ev));
            });
        }

        ws.refresh_service_status(cx);
        let assoc_tx = ws.bg_tx.clone();
        watch_file_associations(move || {
            let _ = assoc_tx.unbounded_send(BgEvent::FileAssociationsChanged);
        });
        if !start_hidden {
            ws.focus_initial_target(window, cx);
        }
        ws
    }

    /// A save picker starts in its name field with the name selected, so typing replaces it.
    fn focus_initial_target(&self, window: &mut Window, cx: &mut Context<Self>) {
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
        self.persist_session_snapshot();
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
