//! Context menu targets, state and internal row model.

use super::*;

#[derive(Debug, Clone)]
pub enum ContextMenuTarget {
    Entry {
        side: PaneSide,
        entry: FileEntry,
    },
    PaneBackground {
        side: PaneSide,
        directory: PathBuf,
    },
    KnownFolder(KnownFolder),
    Volume(VolumeInfo),
    SidebarSection(SidebarSection),
    SidebarBackground,
    DiskNode {
        node_id: NodeId,
        path: Option<PathBuf>,
        is_dir: bool,
        can_zoom_in: bool,
        can_zoom_out: bool,
        can_delete: bool,
    },
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub position: Point<Pixels>,
    pub target: ContextMenuTarget,
}

pub(super) enum MenuRow {
    Separator,
    Item {
        id: &'static str,
        label: SharedString,
        shortcut: Option<&'static str>,
        icon: MenuIcon,
        danger: bool,
        action: MenuAction,
    },
}

pub(super) enum MenuIcon {
    Lucide(LucideIcon),
    Kit(IconName),
}

#[derive(Clone)]
pub(super) enum MenuAction {
    OpenEntry(Location, bool),
    OpenWith(PathBuf),
    QuickLook,
    OpenNewTab(Location),
    OpenOppositePane(Location),
    CutSelected(PaneSide),
    CopySelected(PaneSide),
    PasteInto(PathBuf),
    PasteAsSymlink(PaneSide, PathBuf),
    PasteAsHardlink(PaneSide, PathBuf),
    CreateSymlinkHere(PaneSide, PathBuf),
    CreateHardlinkHere(PaneSide, PathBuf),
    SetGroupBy(PaneSide, GroupBy),
    RenameEntry(PaneSide, PathBuf, String),
    BulkRename(PaneSide),
    CompressToZip(PaneSide),
    ExtractArchiveHere(PathBuf),
    ExtractArchiveSelection(PaneSide, PathBuf, String),
    ComputeChecksums,
    CheckFileLocks,
    NewFolder(PaneSide, PathBuf),
    GroupIntoNewFolder(PaneSide, PathBuf, Vec<PathBuf>),
    NewFile(PaneSide, PathBuf),
    CopyPath(String),
    CopyPaths(Vec<PathBuf>),
    OpenTerminal(PathBuf),
    OpenEditor(PathBuf),
    RunCustomScript(Box<CustomScript>, PathBuf, Vec<PathBuf>),
    PinFolder(PathBuf),
    ShowWindowsMenu(Vec<PathBuf>),
    ShowWindowsBgMenu(PathBuf),
    RevealInWindowsExplorer(PathBuf),
    ShowProperties(PathBuf),
    TrashSelected(PaneSide),
    PermanentDeleteSelected(PaneSide),
    RefreshPane(PaneSide),
    HideQuickAccess(KnownFolderKind),
    ToggleSidebarSectionCollapsed(SidebarSection),
    HideSidebarSection(SidebarSection),
    OpenSidebarSettings,
    AnalyzeDiskTarget(DiskScanTarget),
    DiskRevealInExplorer(NodeId),
    DiskOpenItem(NodeId),
    DiskZoomIn(NodeId),
    DiskZoomOut,
    DiskPromptTrash(NodeId),
    DiskPromptPermanentDelete(NodeId),
}
