//! File and archive drag payloads and drag badges.

use super::*;
use file_manager_ops::TransferKind;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, StyleRefinement};

use crate::ui::workspace::{drop_kind, is_valid_trash_drop_target, trash_drop_sources};

/// Drag payload for internal file/folder drag & drop (into folders).
#[derive(Clone)]
pub struct DraggedEntries {
    pub paths: Vec<PathBuf>,
    pub label: SharedString,
}

/// Drag payload for extracting entries directly out of a browsed archive (`Location::Archive`)
/// into a local folder via Drag & Drop.
#[derive(Clone)]
pub struct DraggedArchiveEntries {
    pub archive_path: PathBuf,
    pub inner_paths: Vec<ArchivePath>,
    pub label: SharedString,
}

struct DragBadgeView {
    label: SharedString,
    palette: Palette,
    cursor_offset: Point<Pixels>,
    /// `true` for an internal file drag, whose word follows `drop_kind`: Move, or Copy
    /// while Ctrl is held. Archive drags keep their own label and no word.
    follows_ctrl: bool,
}

impl Render for DragBadgeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let label = if self.follows_ctrl {
            let verb = match drop_kind(window.modifiers().control) {
                TransferKind::Copy => "Copy",
                _ => "Move",
            };
            SharedString::from(format!("{verb}: {}", self.label))
        } else {
            self.label.clone()
        };
        // GPUI roots the drag view at `(mouse_position - cursor_offset)`, so shifting by
        // `cursor_offset + (14, 12)` anchors the pill right next to the mouse cursor regardless
        // of which column (Name, Date Modified, Type, or Size) initiated the drag.
        h_flex()
            .relative()
            .left(self.cursor_offset.x + px(14.))
            .top(self.cursor_offset.y + px(12.))
            .px_2p5()
            .py_1()
            .gap_1p5()
            .items_center()
            .rounded(cx.theme().radius)
            .bg(solid(p.bg_elevated))
            .border_1()
            .border_color(solid(p.accent_primary))
            .child(
                Icon::new(LucideIcon::FolderOpen)
                    .xsmall()
                    .text_color(solid(p.accent_primary)),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(solid(p.text_primary))
                    .child(crate::ui::single_line_name(label)),
            )
    }
}

/// Left click selects / opens the entry at `vis_idx`; right click opens its context menu.
pub(super) fn entry_click_handlers<E: InteractiveElement>(
    el: E,
    vis_idx: usize,
    cx: &mut Context<Workspace>,
) -> E {
    el.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
            this.handle_entry_left_click(vis_idx, ev, window, cx);
        }),
    )
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
            window.prevent_default();
            this.handle_entry_right_click(vis_idx, ev, cx);
        }),
    )
}

/// Makes `el` draggable as `entry`, or as the whole selection when the entry is selected: local
/// entries drop into folders and other apps, archive members extract into local folders.
pub(super) fn entry_drag_source<E: StatefulInteractiveElement>(
    el: E,
    ws: &Workspace,
    entry: &file_manager_core::FileEntry,
    palette: Palette,
) -> E {
    let badge = move |label: &SharedString, follows_ctrl, cursor_offset, cx: &mut App| {
        let label = label.clone();
        cx.new(|_| DragBadgeView {
            label,
            palette,
            cursor_offset,
            follows_ctrl,
        })
    };
    let local_path = entry.location.as_local_path().map(PathBuf::from);
    let el = match build_drag_payload(ws, local_path.as_ref(), &entry.name) {
        Some(payload) => {
            el.on_drag(payload, move |drag, offset, _, cx| {
                badge(&drag.label, true, offset, cx)
            })
            .external_drag_payload::<DraggedEntries>(|drag, _, _| build_external_drag_payload(drag))
        }
        None => el,
    };
    match build_archive_drag_payload(ws, entry) {
        Some(payload) => el.on_drag(payload, move |drag, offset, _, cx| {
            badge(&drag.label, false, offset, cx)
        }),
        None => el,
    }
}

/// Makes `el` accept dropped entries, archive members and external files into `dest`, styled by
/// `highlight` while an acceptable drag hovers it.
pub(super) fn folder_drop_target<E: InteractiveElement>(
    el: E,
    dest: PathBuf,
    highlight: impl Fn(StyleRefinement) -> StyleRefinement + Copy + 'static,
    cx: &Context<Workspace>,
) -> E {
    let hover_dest = dest.clone();
    let entries_dest = dest.clone();
    let archive_dest = dest.clone();
    el.drag_over::<DraggedEntries>(move |style, drag, window, _| {
        if is_valid_internal_drop_target(&drag.paths, &hover_dest, window.modifiers().control) {
            highlight(style)
        } else {
            style
        }
    })
    .drag_over::<DraggedArchiveEntries>(move |style, _, _, _| highlight(style))
    .drag_over::<ExternalPaths>(move |style, _, _, _| highlight(style))
    .on_drop(cx.listener(move |this, drag: &DraggedEntries, window, cx| {
        cx.stop_propagation();
        let kind = drop_kind(window.modifiers().control);
        this.handle_dropped_paths(drag.paths.clone(), entries_dest.clone(), kind, cx);
    }))
    .on_drop(
        cx.listener(move |this, drag: &DraggedArchiveEntries, _, cx| {
            cx.stop_propagation();
            this.extract_archive_entries_into(
                drag.archive_path.clone(),
                drag.inner_paths.clone(),
                archive_dest.clone(),
                cx,
            );
        }),
    )
    .on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
        cx.stop_propagation();
        // Files from other apps always copy: they have no original here to move from.
        this.handle_dropped_paths(ext.paths().to_vec(), dest.clone(), TransferKind::Copy, cx);
    }))
}

/// Makes `el` accept internal and external file drops into the local folder `dest` (a
/// sidebar place or a tab), styled by `highlight` (the sidebar tint, say) while an
/// acceptable drag hovers it. The move/copy rule is the one `folder_drop_target` uses.
pub(crate) fn place_drop_target<E: InteractiveElement>(
    el: E,
    dest: PathBuf,
    highlight: impl Fn(StyleRefinement) -> StyleRefinement + Copy + 'static,
    cx: &Context<Workspace>,
) -> E {
    let hover_dest = dest.clone();
    let entries_dest = dest.clone();
    el.drag_over::<DraggedEntries>(move |style, drag, window, _| {
        if is_valid_internal_drop_target(&drag.paths, &hover_dest, window.modifiers().control) {
            highlight(style)
        } else {
            style
        }
    })
    .drag_over::<ExternalPaths>(move |style, _, _, _| highlight(style))
    .on_drop(cx.listener(move |this, drag: &DraggedEntries, window, cx| {
        cx.stop_propagation();
        let kind = drop_kind(window.modifiers().control);
        this.handle_dropped_paths(drag.paths.clone(), entries_dest.clone(), kind, cx);
    }))
    .on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
        cx.stop_propagation();
        this.handle_dropped_paths(ext.paths().to_vec(), dest.clone(), TransferKind::Copy, cx);
    }))
}

/// Makes `el` accept internal and external file drops onto the sidebar Trash row,
/// styled by `highlight` while an acceptable drag hovers it. Dropping trashes the
/// items through the same undoable action as Delete/Move to Trash; Ctrl changes
/// nothing. Archive-member drags have no handler here: they are not trashable.
pub(crate) fn trash_drop_target<E: InteractiveElement>(
    el: E,
    highlight: impl Fn(StyleRefinement) -> StyleRefinement + Copy + 'static,
    cx: &Context<Workspace>,
) -> E {
    el.drag_over::<DraggedEntries>(move |style, drag, _, _| {
        if is_valid_trash_drop_target(&drag.paths) {
            highlight(style)
        } else {
            style
        }
    })
    .drag_over::<ExternalPaths>(move |style, ext, _, _| {
        if is_valid_trash_drop_target(ext.paths()) {
            highlight(style)
        } else {
            style
        }
    })
    .on_drop(cx.listener(move |this, drag: &DraggedEntries, _, cx| {
        cx.stop_propagation();
        this.trash_paths(trash_drop_sources(&drag.paths));
    }))
    .on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
        cx.stop_propagation();
        this.trash_paths(trash_drop_sources(ext.paths()));
    }))
}

fn build_external_drag_payload(drag: &DraggedEntries) -> Option<ExternalDragPayload> {
    if drag.paths.is_empty() {
        return None;
    }
    let entries = drag.paths.iter().map(|p| (p.clone(), p.is_dir()));
    Some(ExternalDragPayload::Files(FileDragPaths::new(entries)))
}

fn build_drag_payload(
    ws: &Workspace,
    entry_path: Option<&PathBuf>,
    entry_name: &str,
) -> Option<DraggedEntries> {
    let path = entry_path?;
    let selected = ws.selected_local_paths();
    let paths = if selected.iter().any(|p| p == path) {
        selected
    } else {
        vec![path.clone()]
    };
    let label: SharedString = if paths.len() == 1 {
        entry_name.to_string().into()
    } else {
        format!("{} items", paths.len()).into()
    };
    Some(DraggedEntries { paths, label })
}

fn build_archive_drag_payload(
    ws: &Workspace,
    entry: &file_manager_core::FileEntry,
) -> Option<DraggedArchiveEntries> {
    let Location::Archive {
        archive_path,
        inner_path,
    } = &entry.location
    else {
        return None;
    };
    let selected = ws.selected_archive_inner_paths(archive_path);
    let inner_paths = if selected.iter().any(|p| p == inner_path) {
        selected
    } else {
        vec![inner_path.clone()]
    };
    let label: SharedString = if inner_paths.len() == 1 {
        format!("Extract {}", entry.name).into()
    } else {
        format!("Extract {} items", inner_paths.len()).into()
    };
    Some(DraggedArchiveEntries {
        archive_path: archive_path.clone(),
        inner_paths,
        label,
    })
}
