//! File and archive drag payloads and drag badges.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::*;
use file_manager_ops::TransferKind;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Role, StyleRefinement};
use gpui_widgets::Metal as _;

use crate::ui::pressable;
use crate::ui::workspace::{drop_kind, is_valid_trash_drop_target, trash_drop_sources};

/// Drag payload for internal file/folder drag & drop (into folders).
#[derive(Clone)]
pub struct DraggedEntries {
    paths: DragPaths<PathBuf>,
    name: SharedString,
}

/// Drag payload for extracting entries directly out of a browsed archive (`Location::Archive`)
/// into a local folder via Drag & Drop.
#[derive(Clone)]
pub struct DraggedArchiveEntries {
    pub archive_path: PathBuf,
    inner_paths: DragPaths<ArchivePath>,
    name: SharedString,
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
            .plate(&gpui_widgets::Palette::of(cx))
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
pub(super) fn entry_click_handlers<E: StatefulInteractiveElement>(
    el: E,
    vis_idx: usize,
    entry: &file_manager_core::FileEntry,
    selected: bool,
    cx: &mut Context<Workspace>,
) -> E {
    pressable(
        el,
        Role::ListBoxOption,
        entry.name.clone(),
        cx,
        move |this, ev, window, cx| {
            this.press_item(vis_idx);
            this.handle_entry_left_click(vis_idx, ev, window, cx);
        },
    )
    .aria_selected(selected)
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
    selection: &DragSelection,
    entry: &file_manager_core::FileEntry,
    selected: bool,
    palette: Palette,
) -> E {
    let badge = move |label: SharedString, follows_ctrl, cursor_offset, cx: &mut App| {
        cx.new(|_| DragBadgeView {
            label,
            palette,
            cursor_offset,
            follows_ctrl,
        })
    };
    let el = match build_drag_payload(selection, entry, selected) {
        Some(payload) => {
            el.on_drag(payload, move |drag, offset, _, cx| {
                badge(drag.label(), true, offset, cx)
            })
            .external_drag_payload::<DraggedEntries>(|drag, _, _| build_external_drag_payload(drag))
        }
        None => el,
    };
    match build_archive_drag_payload(selection, entry, selected) {
        Some(payload) => el.on_drag(payload, move |drag, offset, _, cx| {
            badge(drag.label(), false, offset, cx)
        }),
        None => el,
    }
}

/// Makes `el` accept dropped entries, archive members and external files into `dest`, styled by
/// `highlight` while an acceptable drag hovers it.
pub(crate) fn folder_drop_target<E: InteractiveElement>(
    el: E,
    dest: PathBuf,
    highlight: impl Fn(StyleRefinement) -> StyleRefinement + Copy + 'static,
    cx: &Context<Workspace>,
) -> E {
    let dest = Rc::new(dest);
    let hover_dest = dest.clone();
    let entries_dest = dest.clone();
    let archive_dest = dest.clone();
    el.drag_over::<DraggedEntries>(move |style, drag, window, _| {
        if is_valid_internal_drop_target(
            drag.paths.resolve(),
            &hover_dest,
            window.modifiers().control,
        ) {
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
        this.handle_dropped_paths(drag.paths.resolve(), &entries_dest, kind, cx);
    }))
    .on_drop(
        cx.listener(move |this, drag: &DraggedArchiveEntries, _, cx| {
            cx.stop_propagation();
            this.extract_dropped_entries(drag, &archive_dest, cx);
        }),
    )
    .on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
        cx.stop_propagation();
        // Files from other apps always copy: they have no original here to move from.
        this.handle_dropped_paths(ext.paths(), &dest, TransferKind::Copy, cx);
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
        if is_valid_trash_drop_target(drag.paths.resolve()) {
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
        this.trash_paths(trash_drop_sources(drag.paths.resolve()), cx);
    }))
    .on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
        cx.stop_propagation();
        this.trash_paths(trash_drop_sources(ext.paths()), cx);
    }))
}

fn build_external_drag_payload(drag: &DraggedEntries) -> Option<ExternalDragPayload> {
    let paths = drag.paths.resolve();
    if paths.is_empty() {
        return None;
    }
    let entries = paths.iter().map(|p| (p.clone(), p.is_dir()));
    Some(ExternalDragPayload::Files(FileDragPaths::new(entries)))
}

/// Share the selection across the rendered rows. A drag keeps this snapshot even
/// when the next render uses a different selection.
#[derive(Default)]
pub(super) struct DragSelection {
    local: Rc<Vec<PathBuf>>,
    archives: HashMap<PathBuf, Rc<Vec<ArchivePath>>>,
}

impl DragSelection {
    pub(super) fn new(pane: &file_manager_core::PaneModel) -> Self {
        Self::from_locations(pane.iter_selected_entries().map(|entry| &entry.location))
    }

    fn from_locations<'a>(locations: impl Iterator<Item = &'a Location>) -> Self {
        let mut selection = Self::default();
        for location in locations {
            match location {
                Location::Local(path) => Rc::make_mut(&mut selection.local).push(path.clone()),
                Location::Archive {
                    archive_path,
                    inner_path,
                } => {
                    if let Some(members) = selection.archives.get_mut(archive_path) {
                        Rc::make_mut(members).push(inner_path.clone());
                    } else {
                        selection
                            .archives
                            .insert(archive_path.clone(), Rc::new(vec![inner_path.clone()]));
                    }
                }
                _ => {}
            }
        }
        selection
    }
}

/// An unselected row may name a selected file. Check only the row actually
/// dragged, once for its badge, hover checks, external payload and drop.
#[derive(Clone)]
enum DragPaths<T> {
    Selected(Rc<Vec<T>>),
    Row {
        path: T,
        selection: Option<Rc<Vec<T>>>,
        duplicate: OnceCell<bool>,
    },
}

impl<T: Clone + PartialEq> DragPaths<T> {
    fn new(selection: Option<&Rc<Vec<T>>>, path: &T, selected: bool) -> Self {
        if selected && let Some(paths) = selection {
            return Self::Selected(Rc::clone(paths));
        }
        Self::Row {
            path: path.clone(),
            selection: selection.cloned(),
            duplicate: OnceCell::new(),
        }
    }

    fn resolve(&self) -> &[T] {
        match self {
            Self::Selected(paths) => paths,
            Self::Row {
                path,
                selection,
                duplicate,
            } => {
                if let Some(paths) = selection
                    && *duplicate.get_or_init(|| paths.contains(path))
                {
                    return paths;
                }
                std::slice::from_ref(path)
            }
        }
    }
}

impl DraggedEntries {
    fn label(&self) -> SharedString {
        match self.paths.resolve().len() {
            1 => self.name.clone(),
            n => format!("{n} items").into(),
        }
    }
}

impl DraggedArchiveEntries {
    pub(crate) fn inner_paths(&self) -> &[ArchivePath] {
        self.inner_paths.resolve()
    }

    fn label(&self) -> SharedString {
        match self.inner_paths().len() {
            1 => format!("Extract {}", self.name).into(),
            n => format!("Extract {n} items").into(),
        }
    }
}

fn build_drag_payload(
    selection: &DragSelection,
    entry: &file_manager_core::FileEntry,
    selected: bool,
) -> Option<DraggedEntries> {
    let Location::Local(path) = &entry.location else {
        return None;
    };
    Some(DraggedEntries {
        paths: DragPaths::new(Some(&selection.local), path, selected),
        name: entry.name.clone().into(),
    })
}

fn build_archive_drag_payload(
    selection: &DragSelection,
    entry: &file_manager_core::FileEntry,
    selected: bool,
) -> Option<DraggedArchiveEntries> {
    let Location::Archive {
        archive_path,
        inner_path,
    } = &entry.location
    else {
        return None;
    };
    Some(DraggedArchiveEntries {
        archive_path: archive_path.clone(),
        inner_paths: DragPaths::new(selection.archives.get(archive_path), inner_path, selected),
        name: entry.name.clone().into(),
    })
}

#[cfg(test)]
mod tests;
