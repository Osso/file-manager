//! File and archive drag payloads and drag badges.

use super::*;

/// Drag payload for internal file/folder drag & drop (into folders or across Dual-Pane).
#[derive(Clone)]
pub struct DraggedEntries {
    pub paths: Vec<PathBuf>,
    pub label: SharedString,
}

/// Drag payload for extracting entries directly out of a browsed archive (`Location::Archive`)
/// into a local folder or opposite Dual-Pane via Drag & Drop.
#[derive(Clone)]
pub struct DraggedArchiveEntries {
    pub archive_path: PathBuf,
    pub inner_paths: Vec<String>,
    pub label: SharedString,
}

pub(super) struct DragBadgeView {
    pub(super) label: SharedString,
    pub(super) palette: Palette,
    pub(super) cursor_offset: Point<Pixels>,
}

impl Render for DragBadgeView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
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
            .rounded(px(RADIUS_CONTROL))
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
                    .child(self.label.clone()),
            )
    }
}

pub(super) fn build_external_drag_payload(drag: &DraggedEntries) -> Option<ExternalDragPayload> {
    if drag.paths.is_empty() {
        return None;
    }
    let entries = drag.paths.iter().map(|p| (p.clone(), p.is_dir()));
    Some(ExternalDragPayload::Files(FileDragPaths::new(entries)))
}

pub(super) fn build_drag_payload(
    ws: &Workspace,
    side: PaneSide,
    entry_path: Option<&PathBuf>,
    entry_name: &str,
) -> Option<DraggedEntries> {
    let path = entry_path?;
    let selected = ws.selected_local_paths(side);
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

pub(super) fn build_archive_drag_payload(
    ws: &Workspace,
    side: PaneSide,
    entry: &file_manager_core::FileEntry,
) -> Option<DraggedArchiveEntries> {
    let Location::Archive {
        archive_path,
        inner_path,
    } = &entry.location
    else {
        return None;
    };
    let selected = ws.selected_archive_inner_paths(side, archive_path);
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
