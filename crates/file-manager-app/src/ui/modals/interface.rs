//! Interface, sidebar and pinned-folder options.

use super::*;
use file_manager_core::KnownFolder;
use std::path::Path;

pub(super) fn render_interface_section(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2()
        .child(section_heading("INTERFACE & SIDEBAR", p))
        .child(
            v_flex()
                .rounded(cx.theme().radius_lg)
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .overflow_hidden()
                .child(render_top_tab_bar(ws, p, cx))
                .child(render_restore_session(ws, p, cx))
                .child(render_sidebar_categories(ws, p, cx))
                .child(render_quick_access_folders(ws, p, cx))
                .when(!ws.settings.pinned_folders.is_empty(), |el| {
                    el.child(render_pinned_folders(ws, p, cx))
                }),
        )
}

fn render_top_tab_bar(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    h_flex()
        .p_3()
        .items_center()
        .justify_between()
        .gap_3()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(setting_label(
            "Top Tab Bar",
            "Show or hide browser tabs in the window header.",
            p,
        ))
        .child(choice_pill(
            "ui-show-tabs",
            if ws.settings.show_tabs {
                "Visible"
            } else {
                "Hidden"
            },
            ws.settings.show_tabs,
            p,
            cx.listener(|this, _, _, cx| {
                this.toggle_show_tabs(cx);
            }),
            cx,
        ))
}

fn render_restore_session(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    h_flex()
        .p_3()
        .items_center()
        .justify_between()
        .gap_3()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(setting_label(
            "Restore Tabs & Window on Startup",
            "Automatically reopen your previous tabs and window size.",
            p,
        ))
        .child(choice_pill(
            "set-restore-session",
            if ws.settings.restore_tabs_on_startup {
                "Enabled"
            } else {
                "Disabled"
            },
            ws.settings.restore_tabs_on_startup,
            p,
            cx.listener(|this, _, window, cx| {
                this.toggle_restore_tabs_on_startup(window, cx);
            }),
            cx,
        ))
}

fn render_sidebar_categories(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let reset = ws.settings.has_custom_sidebar_sections().then(|| {
        reset_button(
            "sb-sec-reset",
            cx.listener(|this, _, _, cx| this.reset_sidebar_sections(cx)),
        )
    });
    let rows = ws
        .settings
        .normalized_sidebar_order()
        .into_iter()
        .enumerate()
        .map(|(idx, section)| render_section_row(ws, idx, section, p, cx));
    v_flex()
        .p_3()
        .gap_2()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(list_heading(
            "Sidebar Categories",
            "Drag categories to reorder them, or toggle visibility. You can also drag category headers directly in the sidebar.",
            reset,
            p,
        ))
        .child(v_flex().gap_1p5().children(rows))
}

/// A list's label and description, with its Reset button once the list was changed.
fn list_heading(
    title: &'static str,
    description: &'static str,
    reset: Option<Button>,
    p: Palette,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(setting_label(title, description, p))
        .children(reset)
}

/// The small Reset button of a reorderable list.
fn reset_button(
    id: &'static str,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> Button {
    Button::new(id)
        .with_size(Size::XSmall)
        .secondary()
        .label("Reset")
        .on_click(on_click)
}

/// The grip and icon that start every reorderable row; the caller adds the label.
fn grip_and_icon(icon: LucideIcon, icon_hex: u32, p: Palette) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(drag_grip_handle(p))
        .child(Icon::new(icon).xsmall().text_color(solid(icon_hex)))
}

/// A row name that takes the free width and is cut with an ellipsis.
fn truncated_row_name(label: SharedString, color_hex: u32) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_xs()
        .font_medium()
        .text_color(solid(color_hex))
        .child(label)
}

/// The text colours of the icon and the name of a row that is shown or hidden.
fn visibility_colors(visible: bool, p: Palette) -> (u32, u32) {
    if visible {
        (p.accent_primary, p.text_primary)
    } else {
        (p.text_muted, p.text_muted)
    }
}

fn sidebar_section_icon(section: SidebarSection) -> LucideIcon {
    match section {
        SidebarSection::QuickAccess => LucideIcon::Folder,
        SidebarSection::Pinned => LucideIcon::Pin,
        SidebarSection::Drives => LucideIcon::HardDrive,
    }
}

/// "(Collapsed)" after a shown category whose sidebar section is folded.
fn collapsed_note(p: Palette) -> Div {
    div()
        .text_size(px(12.))
        .text_color(solid(p.text_muted))
        .child("(Collapsed)")
}

/// One draggable sidebar category with its Visible / Hidden pill.
fn render_section_row(
    ws: &Workspace,
    idx: usize,
    section: SidebarSection,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let visible = ws.settings.is_sidebar_section_visible(section);
    let collapsed = ws.settings.is_sidebar_section_collapsed(section);
    let icon = sidebar_section_icon(section);
    let (icon_hex, label_hex) = visibility_colors(visible, p);
    reorderable_row(
        ("sb-sec-row", idx),
        DraggedSidebarSection { section },
        section.label().into(),
        |this, drag, target, cx| this.reorder_sidebar_section(drag.section, target.section, cx),
        p,
        cx,
    )
    .child(
        grip_and_icon(icon, icon_hex, p)
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(solid(label_hex))
                    .child(section.label()),
            )
            .when(visible && collapsed, |el| el.child(collapsed_note(p))),
    )
    .child(choice_pill(
        ("sb-sec-vis", idx),
        if visible { "Visible" } else { "Hidden" },
        visible,
        p,
        cx.listener(move |this, _, _, cx| {
            this.toggle_sidebar_section_visible(section, cx);
        }),
        cx,
    ))
}

fn render_quick_access_folders(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let reset = ws
        .settings
        .has_custom_quick_access(&ws.known_folders)
        .then(|| {
            reset_button(
                "qa-reset",
                cx.listener(|this, _, _, cx| this.reset_quick_access(cx)),
            )
        });
    let rows = ws
        .settings
        .ordered_quick_access(&ws.known_folders)
        .into_iter()
        .enumerate()
        .map(|(idx, folder)| render_quick_access_row(ws, idx, folder, p, cx));
    v_flex()
        .p_3()
        .gap_2()
        .child(list_heading(
            "Quick Access Folders",
            "Drag folders to reorder them, or toggle which default folders appear in Quick Access.",
            reset,
            p,
        ))
        .child(v_flex().gap_1p5().children(rows))
}

/// One draggable Quick Access folder with its Visible / Hidden pill.
fn render_quick_access_row(
    ws: &Workspace,
    idx: usize,
    folder: KnownFolder,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let kind = folder.kind;
    let visible = ws.settings.is_quick_access_visible(kind);
    let (icon_hex, label_hex) = visibility_colors(visible, p);
    let label: SharedString = folder.name.into();
    reorderable_row(
        ("qa-row", idx),
        DraggedQuickAccessItem { kind },
        label.clone(),
        |this, drag, target, cx| this.reorder_quick_access(drag.kind, target.kind, cx),
        p,
        cx,
    )
    .child(
        grip_and_icon(known_folder_icon(kind), icon_hex, p)
            .child(truncated_row_name(label, label_hex)),
    )
    .child(choice_pill(
        ("qa-vis", idx),
        if visible { "Visible" } else { "Hidden" },
        visible,
        p,
        cx.listener(move |this, _, _, cx| {
            this.toggle_quick_access(kind, cx);
        }),
        cx,
    ))
}

fn render_pinned_folders(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let rows = ws
        .settings
        .pinned_folders
        .iter()
        .enumerate()
        .map(|(idx, path)| render_pinned_row(idx, path, p, cx));
    v_flex()
        .p_3()
        .gap_2()
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .child(setting_label(
            "Pinned Folders",
            "Drag pinned folders to reorder them (you can also drag them directly inside the left sidebar).",
            p,
        ))
        .child(v_flex().gap_1p5().children(rows))
}

/// One draggable pinned folder with its Unpin button.
fn render_pinned_row(
    idx: usize,
    path: &Path,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let label: SharedString = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
        .into();
    let path_unpin = path.to_path_buf();
    reorderable_row(
        ("pin-set-row", idx),
        DraggedPinnedFolder {
            path: path.to_path_buf(),
        },
        label.clone(),
        |this, drag, target, cx| {
            this.reorder_pinned_folder(drag.path.clone(), target.path.clone(), cx)
        },
        p,
        cx,
    )
    .child(
        grip_and_icon(LucideIcon::Pin, p.accent_primary, p)
            .child(truncated_row_name(label, p.text_primary)),
    )
    .child(
        Button::new(("pin-set-unpin", idx))
            .with_size(Size::XSmall)
            .ghost()
            .icon(LucideIcon::X)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.unpin_folder(&path_unpin, cx);
            })),
    )
}

/// A bordered Settings row dragged by its grip to reorder a list. Dropping another row's
/// payload on it calls `on_drop(this, dragged, target, cx)`.
fn reorderable_row<T: Clone + PartialEq + 'static>(
    id: impl Into<gpui_kit::ElementId>,
    payload: T,
    label: SharedString,
    on_drop: impl Fn(&mut Workspace, &T, &T, &mut Context<Workspace>) + 'static,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let row = h_flex()
        .id(id)
        .w_full()
        .px_2p5()
        .py_1p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .cursor_grab()
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(p.border_subtle))
        .hover(move |s| s.border_color(solid(p.border)));
    reorder_drag(
        row,
        payload,
        label,
        move |style| {
            style
                .bg(soft_tint(p.accent_primary, 0.14))
                .border_color(solid(p.accent_primary))
        },
        on_drop,
        p,
        cx,
    )
}
