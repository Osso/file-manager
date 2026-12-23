//! Application icon assets and bundled asset source.

use gpui_kit::{
    AssetSource, SharedString,
    assets::{Assets, icon_assets},
};
use std::borrow::Cow;

icon_assets!(
    ExtraIcons,
    [
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        ChevronUp,
        Clipboard,
        Code,
        Columns2,
        Copy,
        Disc,
        Download,
        ExternalLink,
        Eye,
        EyeOff,
        File,
        FileArchive,
        FileCode,
        FileImage,
        FilePlus,
        FileText,
        Film,
        Folder,
        FolderOpen,
        FolderPlus,
        Globe,
        HardDrive,
        House,
        Image,
        Key,
        Laptop,
        LayoutGrid,
        LayoutList,
        Link,
        List,
        Lock,
        Monitor,
        Music,
        Network,
        Package,
        Pause,
        Pencil,
        Pin,
        PinOff,
        Play,
        Plus,
        Radio,
        Redo2,
        RefreshCw,
        Scissors,
        Search,
        Send,
        Server,
        Share,
        ShieldCheck,
        Terminal,
        Trash,
        TriangleAlert,
        Undo2,
        Unplug,
        Upload,
        Usb,
        Volume1,
        Volume2,
        VolumeX,
        Wifi,
        X,
    ]
);

pub(crate) struct FileManagerAssets;

impl AssetSource for FileManagerAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if path == "icons/file-manager.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/file-manager.png"
            ))));
        }
        if path == "icons/file-manager-64.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/file-manager-64.png"
            ))));
        }
        if let Some(asset) = ExtraIcons.load(path)? {
            return Ok(Some(asset));
        }
        if let Some(icon) = gpui_widgets::icon_asset(path) {
            return Ok(Some(Cow::Borrowed(icon)));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut items = Assets.list(path)?;
        items.extend(ExtraIcons.list(path)?);
        Ok(items)
    }
}
