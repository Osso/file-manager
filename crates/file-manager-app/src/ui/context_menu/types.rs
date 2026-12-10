//! Context menu targets, state and internal row model.

use super::*;

#[derive(Debug, Clone)]
pub enum ContextMenuTarget {
    Entry {
        entry: FileEntry,
    },
    PaneBackground {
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

impl From<LucideIcon> for MenuIcon {
    fn from(icon: LucideIcon) -> Self {
        Self::Lucide(icon)
    }
}

impl From<IconName> for MenuIcon {
    fn from(icon: IconName) -> Self {
        Self::Kit(icon)
    }
}

impl MenuRow {
    /// A plain item with no shortcut hint; chain `shortcut` or `danger` to change that.
    pub(super) fn item(
        id: &'static str,
        label: impl Into<SharedString>,
        icon: impl Into<MenuIcon>,
        action: MenuAction,
    ) -> Self {
        Self::Item {
            id,
            label: label.into(),
            shortcut: None,
            icon: icon.into(),
            danger: false,
            action,
        }
    }

    pub(super) fn shortcut(mut self, keys: &'static str) -> Self {
        if let Self::Item { shortcut, .. } = &mut self {
            *shortcut = Some(keys);
        }
        self
    }

    /// Renders the item in the error color, for destructive actions.
    pub(super) fn danger(mut self) -> Self {
        if let Self::Item { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }
}

#[derive(Clone)]
pub(super) enum MenuAction {
    OpenEntry(Location, bool),
    OpenWith(PathBuf),
    QuickLook,
    OpenNewTab(Location),
    CutSelected,
    CopySelected,
    PasteInto(PathBuf),
    PasteAsSymlink(PathBuf),
    PasteAsHardlink(PathBuf),
    CreateSymlinkHere(PathBuf),
    CreateHardlinkHere(PathBuf),
    SetGroupBy(GroupBy),
    RenameEntry(PathBuf, String),
    BulkRename,
    CompressToZip,
    ExtractArchiveHere(PathBuf),
    ExtractArchiveSelection(PathBuf, String),
    NewFolder(PathBuf),
    GroupIntoNewFolder(PathBuf, Vec<PathBuf>),
    NewFile(PathBuf),
    CopyPath(String),
    CopyPaths(Vec<PathBuf>),
    OpenTerminal(PathBuf),
    OpenEditor(PathBuf),
    RunCustomScript(Box<CustomScript>, PathBuf, Vec<PathBuf>),
    PinFolder(PathBuf),
    TrashSelected,
    PermanentDeleteSelected,
    RefreshPane,
    HideQuickAccess(KnownFolderKind),
    ToggleSidebarSectionCollapsed(SidebarSection),
    HideSidebarSection(SidebarSection),
    OpenSidebarSettings,
    AnalyzeDiskTarget(DiskScanTarget),
    /// Unmounts the drive at this mount point; with `eject`, also powers it off.
    UnmountVolume {
        mount_point: PathBuf,
        eject: bool,
    },
    DiskShowInPane(NodeId),
    DiskOpenItem(NodeId),
    DiskZoomIn(NodeId),
    DiskZoomOut,
    DiskPromptTrash(NodeId),
    DiskPromptPermanentDelete(NodeId),
}
