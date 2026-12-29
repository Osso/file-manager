//! Linux desktop integration for File Manager.

pub mod clipboard;
pub mod dialogs;
pub mod launch;
pub mod linux_desktop;
mod mount_guard;
pub mod pdf_render;
pub mod shell_worker;
pub mod single_instance;
pub mod svg;
pub mod theme_detect;
pub mod trash_bin;
pub mod video_player;
pub mod volumes;
pub mod watcher;

pub use clipboard::{ClipboardFiles, clear_clipboard, get_clipboard_files, set_clipboard_files};
pub use dialogs::pick_folder_dialog;
pub use launch::{
    create_hardlink, create_symlink, delete_permanently_batch, move_to_trash,
    move_to_trash_recorded, open_in_editor, open_item, open_terminal_here,
};
pub use linux_desktop::{
    DesktopAppEntry, FilterMatcher, MimeDb, decode_oriented_bytes, decode_oriented_image,
    launch_with_desktop_app, list_gtk_bookmarks, list_open_with_apps, mime_db, mime_type_for_path,
    redetect_system_icon_theme, refresh_mime_db_if_changed, set_linux_icon_theme,
};
pub use pdf_render::{RenderedPdfPage, render_pdf_page_from_bytes, render_pdf_page_from_path};
pub use shell_worker::{RawBgraImage, ShellWorker, SystemIconRequest};
pub use single_instance::{
    FilePickerOptions, LaunchIntent, ServerStart, SingleInstanceGuard, is_app_instance_running,
    parse_cli_args, resolve_picker_filters, start_single_instance_server,
    try_forward_to_running_instance,
};
pub use svg::{render_svg, render_svg_file};
pub use theme_detect::system_prefers_dark_mode;
pub use trash_bin::{
    DeletedItem, EmptyTrashProgress, InfoFingerprint, TrashEntry, empty_trash, home_trash_info_dir,
    list_trash_items, purge_trash_items, restore_all_trash_items, restore_deleted_items,
    restore_trash_items,
};
pub use video_player::{
    VideoFrameSnapshot, VideoNotify, VideoPlaybackStatus, VideoPlayerHandle, VideoStartOptions,
    spawn_video_player,
};
pub use volumes::{
    MountWatcher, UnmountedVolume, is_mount_root, list_known_folders, list_unmounted_volumes,
    list_volumes, mount_points, mount_volume, unlock_and_mount_luks, unmount_volume,
};
pub use watcher::{DirectoryWatcher, WatchEvent};
