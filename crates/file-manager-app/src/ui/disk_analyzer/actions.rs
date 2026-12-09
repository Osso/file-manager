//! Analyzer tab selection and view actions.

use super::*;

pub(super) fn render_subtab_action_bar(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(36.))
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

fn render_tab_filters(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let active_tab = da.active_tab;
    let filter_non_empty = !da.filter_query.trim().is_empty();
    let denied_only = da.denied_only;
    let denied_count = da.tree.as_ref().map(|t| t.total_denied).unwrap_or(0);

    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .children(
            [
                ("da-tab-tree", "Tree", DiskAnalyzerTab::Tree),
                ("da-tab-files", "Top Files", DiskAnalyzerTab::TopFiles),
                ("da-tab-exts", "Extensions", DiskAnalyzerTab::Extensions),
            ]
            .map(|(id, label, tab)| {
                subtab_btn(
                    id,
                    label,
                    active_tab == tab,
                    p,
                    cx.listener(move |this, _, _, cx| this.set_disk_analyzer_tab(tab, cx)),
                    cx,
                )
            }),
        )
        .child(toolbar_divider(p))
        .child(render_filter_input(da, filter_non_empty, p, cx))
        .when_some(da.ext_filter.clone(), |el, ext| {
            el.child(render_ext_filter_chip(&ext, p, cx))
        })
        .when(denied_count > 0 || denied_only, |el| {
            el.child(render_denied_toggle(denied_only, denied_count, p, cx))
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
fn render_ext_filter_chip(ext: &str, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    h_flex()
        .id("da-ext-filter-chip")
        .h(px(24.))
        .px_2()
        .gap_1()
        .flex_shrink_0()
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(soft_tint(p.accent_primary, 0.16))
        .border_1()
        .border_color(soft_tint(p.accent_primary, 0.35))
        .text_xs()
        .font_medium()
        .text_color(solid(p.accent_primary))
        .on_click(cx.listener(|this, _, _, cx| {
            this.set_disk_ext_filter(None, false, cx);
        }))
        .child(SharedString::from(format!("ext: .{ext}")))
        .child(Icon::new(LucideIcon::X).xsmall())
}

/// "Denied (N)" toggle that shows only entries the scan could not read.
fn render_denied_toggle(
    denied_only: bool,
    denied_count: u64,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let (bg, border, text) = if denied_only {
        (
            soft_tint(p.status_error, 0.16),
            solid(p.status_error),
            solid(p.status_error),
        )
    } else {
        (
            solid(p.bg_surface),
            solid(p.border_subtle),
            solid(p.text_secondary),
        )
    };
    h_flex()
        .id("da-denied-toggle")
        .h(px(24.))
        .px_2()
        .gap_1()
        .flex_shrink_0()
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .text_color(text)
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_disk_denied_only(cx);
        }))
        .child(Icon::new(LucideIcon::Lock).xsmall())
        .child(format!("Denied ({denied_count})"))
}

fn render_filter_input(
    da: &DiskAnalyzerState,
    filter_non_empty: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w(px(196.))
        .h(px(26.))
        .px_2()
        .gap_1()
        .flex_shrink_0()
        .items_center()
        .rounded(cx.theme().radius)
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(if filter_non_empty {
            solid(p.accent_primary)
        } else {
            solid(p.border_subtle)
        })
        .child(
            Icon::new(LucideIcon::Search)
                .xsmall()
                .text_color(solid(p.text_muted)),
        )
        .child(
            full_hit_input(
                "da-filter-input",
                &da.filter_input,
                Input::new(&da.filter_input)
                    .with_size(Size::XSmall)
                    .appearance(false),
            )
            .flex_1()
            .min_w_0(),
        )
        .when(filter_non_empty, |inner| {
            inner.child(
                div()
                    .id("da-filter-clear")
                    .w(px(16.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .cursor_pointer()
                    .text_color(solid(p.text_muted))
                    .hover(move |s| s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.clear_disk_filter(window, cx);
                        }),
                    )
                    .child(Icon::new(LucideIcon::X).xsmall()),
            )
        })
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
            el.child(
                Button::new("da-act-reveal")
                    .with_size(Size::XSmall)
                    .ghost()
                    .icon(LucideIcon::FolderOpen)
                    .label("Open in File Manager")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reveal_disk_node_in_explorer(nid, window, cx);
                    })),
            )
            .child(
                Button::new("da-act-open")
                    .with_size(Size::XSmall)
                    .ghost()
                    .icon(LucideIcon::ExternalLink)
                    .tooltip("Open File / Folder")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_disk_node_item(nid, window, cx);
                    })),
            )
            .child(
                Button::new("da-act-copy")
                    .with_size(Size::XSmall)
                    .ghost()
                    .icon(LucideIcon::Copy)
                    .tooltip("Copy Full Path")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_disk_node_path(nid, cx);
                    })),
            )
        })
        .when_some(deletable, |el, nid| {
            el.child(
                Button::new("da-act-trash")
                    .with_size(Size::XSmall)
                    .ghost()
                    .icon(IconName::Delete)
                    .tooltip("Move to Trash (Del)")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.prompt_trash_disk_node(nid, cx);
                    })),
            )
            .child(render_permanent_delete_button(nid, p, cx))
        })
        .when(da.active_tab == DiskAnalyzerTab::Tree, |el| {
            el.child(toolbar_divider(p))
                .child(render_treemap_toggle(da.show_treemap, p, cx))
        })
}

fn render_permanent_delete_button(
    nid: NodeId,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .id("da-act-perm-delete")
        .h(px(26.))
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(soft_tint(p.status_error, 0.12))
        .border_1()
        .border_color(soft_tint(p.status_error, 0.28))
        .text_xs()
        .font_medium()
        .text_color(solid(p.status_error))
        .hover(move |s| {
            s.bg(soft_tint(p.status_error, 0.22))
                .border_color(soft_tint(p.status_error, 0.45))
        })
        .tooltip(|window, cx| {
            let tip: SharedString = "Delete Permanently without Trash (Shift+Del)".into();
            crate::theme::path_tooltip(tip, window, cx)
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.prompt_permanent_delete_disk_node(nid, cx);
        }))
        .child(Icon::new(LucideIcon::TriangleAlert).xsmall())
        .child("Delete Permanently")
}

fn render_treemap_toggle(
    show_treemap: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .id("da-toggle-treemap")
        .h(px(26.))
        .px_2()
        .gap_1()
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(if show_treemap {
            soft_tint(p.accent_primary, 0.16)
        } else {
            gpui_kit::transparent_black()
        })
        .text_xs()
        .font_medium()
        .text_color(if show_treemap {
            solid(p.accent_primary)
        } else {
            solid(p.text_muted)
        })
        .hover(move |s| {
            if show_treemap {
                s
            } else {
                s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
            }
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_disk_treemap(cx);
        }))
        .child(Icon::new(LucideIcon::LayoutGrid).xsmall())
        .child("Treemap")
}

fn subtab_btn(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .text_xs()
        .font_medium()
        .bg(if active {
            solid(p.bg_hover)
        } else {
            gpui_kit::transparent_black()
        })
        .text_color(if active {
            solid(p.text_primary)
        } else {
            solid(p.text_muted)
        })
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(solid(p.bg_elevated)).text_color(solid(p.text_primary))
            }
        })
        .on_click(on_click)
        .child(label)
}
