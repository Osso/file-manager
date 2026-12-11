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
    /// Row index in `build_rows` output: arrow keys move it, hover sets it, Enter runs it.
    pub highlighted_row: Option<usize>,
}

pub(super) enum MenuRow {
    Separator,
    Item {
        id: &'static str,
        label: SharedString,
        shortcut: Option<&'static str>,
        icon: MenuIcon,
        danger: bool,
        enabled: bool,
        action: MenuAction,
    },
}

impl MenuRow {
    /// Whether arrow keys and Enter may land on this row: items only, and not disabled ones.
    pub(super) fn is_actionable(&self) -> bool {
        matches!(self, MenuRow::Item { enabled: true, .. })
    }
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
            enabled: true,
            action,
        }
    }

    pub(super) fn shortcut(mut self, keys: &'static str) -> Self {
        if let Self::Item { shortcut, .. } = &mut self {
            *shortcut = Some(keys);
        }
        self
    }

    /// Marks the item disabled: drawn muted, never highlighted, never run.
    /// No current row builder disables a row; kept with the stepper tests so the
    /// disabled path stays covered until a builder needs it.
    #[cfg(test)]
    pub(super) fn disabled(mut self) -> Self {
        if let Self::Item { enabled, .. } = &mut self {
            *enabled = false;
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
    SetGroupBy(GroupBy),
    OpenTerminal(PathBuf),
    OpenEditor(PathBuf),
    TrashSelected,
    PermanentDeleteSelected,
    RefreshPane,
    AnalyzeDiskTarget(DiskScanTarget),
    Clipboard(ClipboardAction),
    Item(ItemAction),
    Sidebar(SidebarAction),
    Disk(DiskAction),
}

/// Cut, copy and paste (also as links), and copying paths as text.
#[derive(Clone)]
pub(super) enum ClipboardAction {
    CutSelected,
    CopySelected,
    PasteInto(PathBuf),
    PasteAsSymlink(PathBuf),
    PasteAsHardlink(PathBuf),
    CopyPaths(Vec<PathBuf>),
}

/// Creating, renaming, linking, compressing and extracting items.
#[derive(Clone)]
pub(super) enum ItemAction {
    RenameEntry(PathBuf, String),
    BulkRename,
    CompressToZip,
    ExtractArchiveHere(PathBuf),
    ExtractArchiveSelection(PathBuf, String),
    NewFolder(PathBuf),
    GroupIntoNewFolder(PathBuf, Vec<PathBuf>),
    NewFile(PathBuf),
    CreateSymlinkHere(PathBuf),
    CreateHardlinkHere(PathBuf),
}

/// Sidebar items and sections: pinning, hiding, collapsing, unmounting.
#[derive(Clone)]
pub(super) enum SidebarAction {
    PinFolder(PathBuf),
    HideQuickAccess(KnownFolderKind),
    ToggleSidebarSectionCollapsed(SidebarSection),
    HideSidebarSection(SidebarSection),
    OpenSidebarSettings,
    /// Unmounts the drive at this mount point; with `eject`, also powers it off.
    UnmountVolume {
        mount_point: PathBuf,
        eject: bool,
    },
}

/// The disk analyzer's items.
#[derive(Clone)]
pub(super) enum DiskAction {
    ShowInPane(NodeId),
    OpenItem(NodeId),
    ZoomIn(NodeId),
    ZoomOut,
    PromptTrash(NodeId),
    PromptPermanentDelete(NodeId),
}
