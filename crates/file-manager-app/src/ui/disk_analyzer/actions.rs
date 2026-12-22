//! Analyzer tab selection and view actions.

use super::*;

pub(super) fn render_subtab_action_bar(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(gpui_widgets::dp(36.))
        .px_2p5()
        .gap_2()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(p.pane_container_bg())
        .border_b_1()
        .border_color(p.border_cut())
        .child(render_tab_filters(ws, p, cx))
        .child(render_selected_item_actions(ws, p, cx))
}

const SUBTABS: [(DiskAnalyzerTab, &str); 3] = [
    (DiskAnalyzerTab::Tree, "Tree"),
    (DiskAnalyzerTab::TopFiles, "Top Files"),
    (DiskAnalyzerTab::Extensions, "Extensions"),
];

fn render_tab_filters(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let active_tab = da.active_tab;
    let filter_non_empty = !da.filter_query.trim().is_empty();
    let denied_only = da.denied_only;
    let denied_count = da.tree.as_ref().map(|t| t.total_denied).unwrap_or(0);

    let workspace = cx.entity();
    let tabs = gpui_widgets::segmented(
        "da-tabs",
        &gpui_widgets::Palette::of(cx),
        SUBTABS.map(|(tab, label)| (tab, SharedString::from(label))),
        active_tab,
        move |tab, _, cx| {
            workspace.update(cx, |this, cx| this.set_disk_analyzer_tab(tab, cx));
        },
    );

    // Clipped, so a window too narrow for both groups cuts the filter box instead of drawing
    // it under the item actions.
    h_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_1p5()
        .child(tabs.flex_shrink_0())
        .child(toolbar_divider(p))
        .child(render_filter_input(da, filter_non_empty, p, cx))
        .when_some(da.ext_filter.clone(), |el, ext| {
            el.child(render_ext_filter_chip(&ext, cx))
        })
        .when(denied_count > 0 || denied_only, |el| {
            el.child(render_denied_toggle(denied_only, denied_count, cx))
        })
}

/// Thin vertical separator between toolbar groups.
fn toolbar_divider(p: Palette) -> impl IntoElement {
    div()
        .w(px(1.))
        .h(px(16.))
        .mx_0p5()
        .bg(solid(p.border_subtle))
}

/// Active extension filter; clicking it clears the filter.
fn render_ext_filter_chip(ext: &std::ffi::OsStr, cx: &mut Context<Workspace>) -> impl IntoElement {
    let ext = file_manager_disk::extension_label(ext);
    Button::new("da-ext-filter-chip")
        .xsmall()
        .h(gpui_widgets::dp(24.))
        .selected(true)
        .icon(Icon::new(LucideIcon::X).xsmall())
        .label(crate::ui::single_line_name(format!("ext: .{ext}").into()))
        .on_click(cx.listener(|this, _, _, cx| {
            this.set_disk_ext_filter(None, false, cx);
        }))
}

/// "Not read (N)" toggle that shows only entries the scan could not read.
fn render_denied_toggle(
    denied_only: bool,
    denied_count: u64,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    Button::new("da-denied-toggle")
        .xsmall()
        .h(gpui_widgets::dp(24.))
        .when(!denied_only, |button| button.ghost())
        .when(denied_only, |button| button.danger())
        .selected(denied_only)
        .icon(Icon::new(LucideIcon::Lock).xsmall())
        .label(format!("Not read ({denied_count})"))
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_disk_denied_only(cx);
        }))
}

fn render_filter_input(
    da: &DiskAnalyzerState,
    filter_non_empty: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let input = crate::theme::field_editor(&da.filter_input, Size::XSmall);
    InputWell {
        state: da.filter_input.clone(),
        frame: h_flex()
            .id("da-filter-well")
            .w(px(196.))
            .min_w(px(96.))
            .h(gpui_widgets::dp(26.))
            .px_2()
            .gap_1()
            .items_center()
            .rounded(cx.theme().radius)
            .child(
                Icon::new(LucideIcon::Search)
                    .xsmall()
                    .text_color(solid(p.text_muted)),
            )
            .child(input.flex_1().min_w_0())
            .when(filter_non_empty, |inner| {
                inner.child(render_filter_clear_button(cx))
            }),
    }
}

fn render_filter_clear_button(cx: &mut Context<Workspace>) -> impl IntoElement {
    Button::new("da-filter-clear")
        .tooltip("Clear filter")
        .xsmall()
        .ghost()
        .icon(Icon::new(LucideIcon::X).xsmall())
        .on_click(cx.listener(|this, _, window, cx| {
            this.clear_disk_filter(false, window, cx);
        }))
}

fn render_selected_item_actions(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let tree = da.tree.as_ref();
    let selected_path = da
        .selected_node
        .and_then(|id| Some((id, tree?.full_path(id)?)));
    let deletable = selected_path.as_ref().and_then(|(id, path)| {
        (tree.is_some_and(|t| *id != t.root) && is_deletable_disk_path(path)).then_some(*id)
    });

    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .when_some(selected_path, |el, (nid, _)| {
            el.children(item_buttons(nid, cx))
        })
        .when_some(deletable, |el, nid| {
            el.child(
                small_ghost_button("da-act-trash", IconName::Delete, "Move to Trash (Del)")
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.prompt_trash_disk_node(nid, cx)),
                    ),
            )
            .child(render_permanent_delete_button(nid, cx))
        })
        .when(da.active_tab == DiskAnalyzerTab::Tree, |el| {
            el.child(toolbar_divider(p))
                .child(render_treemap_toggle(da.show_treemap, cx))
        })
}

/// Open in File Manager, open the item, copy its path.
fn item_buttons(nid: NodeId, cx: &mut Context<Workspace>) -> [Button; 3] {
    [
        Button::new("da-act-reveal")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::FolderOpen).xsmall())
            .label("Open in File Manager")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_disk_node_in_pane(nid, window, cx);
            })),
        small_ghost_button(
            "da-act-open",
            LucideIcon::ExternalLink,
            "Open File / Folder",
        )
        .on_click(
            cx.listener(move |this, _, window, cx| this.open_disk_node_item(nid, window, cx)),
        ),
        small_ghost_button("da-act-copy", LucideIcon::Copy, "Copy Full Path")
            .on_click(cx.listener(move |this, _, _, cx| this.copy_disk_node_path(nid, cx))),
    ]
}

/// An extra-small ghost icon button with `tooltip`.
fn small_ghost_button(id: &'static str, icon: impl Into<Icon>, tooltip: &'static str) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(Icon::new(icon).xsmall())
        .tooltip(tooltip)
}

fn render_permanent_delete_button(nid: NodeId, cx: &mut Context<Workspace>) -> impl IntoElement {
    Button::new("da-act-perm-delete")
        .xsmall()
        .h(gpui_widgets::dp(26.))
        .danger()
        .icon(Icon::new(LucideIcon::TriangleAlert).xsmall())
        .label("Delete Permanently")
        .tooltip(crate::shortcuts::with_hint(
            "Delete Permanently without Trash",
            "delete_permanently",
            cx,
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.prompt_permanent_delete_disk_node(nid, cx);
        }))
}

fn render_treemap_toggle(show_treemap: bool, cx: &mut Context<Workspace>) -> impl IntoElement {
    Button::new("da-toggle-treemap")
        .xsmall()
        .h(gpui_widgets::dp(26.))
        .when(!show_treemap, |button| button.ghost())
        .selected(show_treemap)
        .icon(Icon::new(LucideIcon::LayoutGrid).xsmall())
        .label("Treemap")
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_disk_treemap(cx);
        }))
}
