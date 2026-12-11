//! Drag-to-reorder for sidebar sections, Quick Access and pinned folders (also used by Settings).

use super::*;

/// Drag payload for reordering sidebar categories (in both the sidebar and Settings).
#[derive(Clone, PartialEq)]
pub struct DraggedSidebarSection {
    pub section: SidebarSection,
}

/// Drag payload for reordering Quick Access folders (in both the sidebar and Settings).
#[derive(Clone, PartialEq)]
pub struct DraggedQuickAccessItem {
    pub kind: KnownFolderKind,
}

/// Drag payload for reordering Pinned folders (in both the sidebar and Settings).
#[derive(Clone, PartialEq)]
pub struct DraggedPinnedFolder {
    pub path: PathBuf,
}

/// Lightweight flat ghost pill rendered under the cursor while dragging sidebar items/categories.
struct SidebarDragGhost {
    pub label: SharedString,
    pub palette: Palette,
    pub cursor_offset: Point<Pixels>,
}

impl Render for SidebarDragGhost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .relative()
            .left(self.cursor_offset.x + px(12.))
            .top(self.cursor_offset.y + px(10.))
            .px_2p5()
            .py_1()
            .gap_1p5()
            .items_center()
            .rounded(cx.theme().radius_lg)
            .bg(solid(self.palette.bg_elevated))
            .border_1()
            .border_color(solid(self.palette.accent_primary))
            .text_xs()
            .font_medium()
            .text_color(solid(self.palette.text_primary))
            .child(self.label.clone())
    }
}

/// Makes `row` a drag-to-reorder item: dragging it carries `payload` under a `label` ghost,
/// another row's payload over it is styled by `highlight`, and dropping that payload calls
/// `on_drop(this, dragged, target, cx)`.
pub(in crate::ui) fn reorder_drag<T: Clone + PartialEq + 'static>(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    payload: T,
    label: SharedString,
    highlight: impl Fn(gpui_kit::StyleRefinement) -> gpui_kit::StyleRefinement + 'static,
    on_drop: impl Fn(&mut Workspace, &T, &T, &mut Context<Workspace>) + 'static,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let over_target = payload.clone();
    let drop_target = payload.clone();
    row.on_drag(payload, move |_, cursor_offset, _, cx| {
        cx.new(|_| SidebarDragGhost {
            label: label.clone(),
            palette: p,
            cursor_offset,
        })
    })
    .drag_over::<T>(move |style, drag, _, _| {
        if *drag != over_target {
            highlight(style)
        } else {
            style
        }
    })
    .on_drop(cx.listener(move |this, drag: &T, _, cx| {
        cx.stop_propagation();
        on_drop(this, drag, &drop_target, cx);
    }))
}

/// Drop-target style in the sidebar: a tinted row with an accent line on top.
pub(super) fn sidebar_drop_highlight(
    p: Palette,
) -> impl Fn(gpui_kit::StyleRefinement) -> gpui_kit::StyleRefinement + Copy + 'static {
    move |style| {
        style
            .bg(soft_tint(p.accent_primary, 0.16))
            .border_t_2()
            .border_color(solid(p.accent_primary))
    }
}
