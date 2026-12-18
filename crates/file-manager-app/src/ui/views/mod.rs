//! File explorer pane views and shared view interfaces.

use std::ops::Range;
use std::path::PathBuf;

use file_manager_core::{
    ArchivePath, DetailsDisplayRow, EntryFlags, GridDisplayRow, GroupBy, Location, SelectionSet,
    SortColumn, SortSpec, ViewMode,
};
use gpui_kit::{
    App, Context, ExternalDragPayload, ExternalPaths, FileDragPaths, MouseButton, MouseDownEvent,
    ObjectFit, Pixels, Point, Render, SharedString, Window,
    assets::IconName as LucideIcon,
    component::{Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex},
    div, img,
    prelude::*,
    px, uniform_list,
};

use crate::theme::{
    Palette, file_kind_visual, format_entry_size, format_size, format_timestamp, soft_tint, solid,
};
use crate::ui::workspace::{ColumnDivider, Workspace, is_path_cut, is_valid_internal_drop_target};

mod compact;
mod details;
mod drag;
mod grid;
mod layout;
mod shared;
mod trash;

pub(super) use compact::render_compact_entry_name;
pub use compact::render_compact_view;
pub use details::render_details_view;
pub use drag::{DraggedArchiveEntries, DraggedEntries};
use drag::{entry_click_handlers, entry_drag_source};
pub(crate) use drag::{folder_drop_target, trash_drop_target};
pub use grid::render_grid_view;
pub use layout::{
    DETAILS_DRAG_MIN_NAME_PX, DetailsColumnLayout, LIST_MARQUEE_GUTTER_PX,
    compute_details_column_layout,
};
use shared::render_group_header;
use shared::{
    ItemMotionTarget, item_motion, pane_canvas, render_empty_state, render_marquee_overlay,
};
pub use shared::{RowIconAppearance, render_row_entry_icon};
pub use trash::render_trash_view;
