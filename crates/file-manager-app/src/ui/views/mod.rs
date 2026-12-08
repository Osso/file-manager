//! File explorer pane views and shared view interfaces.

use std::ops::Range;
use std::path::PathBuf;

use file_manager_core::{
    DetailsDisplayRow, EntryFlags, GridDisplayRow, GroupBy, Location, PaneSide, SortColumn,
    SortSpec, ViewMode,
};
use gpui_kit::{
    Context, ExternalDragPayload, ExternalPaths, FileDragPaths, MouseButton, MouseDownEvent,
    ObjectFit, Pixels, Point, Render, SharedString, Window,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _, Size, StyledExt as _, h_flex, scroll::ScrollableElement as _, v_flex,
    },
    div, img,
    prelude::*,
    px, relative, uniform_list,
};

use crate::theme::{
    Palette, RADIUS_CONTROL, RADIUS_ROW, drive_kind_icon, file_kind_visual, format_size,
    format_timestamp, known_folder_icon, soft_tint, solid, usage_bar_color,
};
use crate::ui::context_menu::ContextMenuTarget;
use crate::ui::workspace::{ColumnDivider, Workspace, is_valid_internal_drop_target};

mod compact;
mod details;
mod drag;
mod grid;
mod home;
mod layout;
mod shared;
mod trash;

pub(super) use compact::render_compact_entry_name;
pub use compact::render_compact_view;
pub use details::render_details_view;
use drag::{
    DragBadgeView, build_archive_drag_payload, build_drag_payload, build_external_drag_payload,
};
pub use drag::{DraggedArchiveEntries, DraggedEntries};
pub use grid::render_grid_view;
pub use home::render_home_view;
pub use layout::{
    DETAILS_DRAG_MIN_NAME_PX, DetailsColumnLayout, LIST_MARQUEE_GUTTER_PX,
    compute_details_column_layout,
};
use shared::{
    RowIconAppearance, render_empty_state, render_marquee_overlay, render_row_entry_icon,
};
pub use trash::render_trash_view;
