//! Analyzer tab selection and view actions.

use super::*;

pub(super) fn render_subtab_action_bar(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let active_tab = da.active_tab;
    let filter_non_empty = !da.filter_query.trim().is_empty();
    let ext_filter = da.ext_filter.clone();
    let denied_only = da.denied_only;
    let show_treemap = da.show_treemap;
    let denied_count = da.tree.as_ref().map(|t| t.total_denied).unwrap_or(0);
    let selected_id = da.selected_node;
    let selected_has_path = selected_id
        .and_then(|id| da.tree.as_ref().and_then(|t| t.full_path(id)))
        .is_some();
    let selected_is_deletable = selected_id.is_some_and(|id| {
        da.tree.as_ref().is_some_and(|t| {
            id != t.root
                && t.full_path(id)
                    .as_deref()
                    .is_some_and(is_deletable_disk_path)
        })
    });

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
        // Left: Subtabs + Filter + Active Chips
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .child(subtab_btn(
                    "da-tab-tree",
                    "Tree",
                    active_tab == DiskAnalyzerTab::Tree,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_disk_analyzer_tab(DiskAnalyzerTab::Tree, cx);
                    }),
                ))
                .child(subtab_btn(
                    "da-tab-files",
                    "Top Files",
                    active_tab == DiskAnalyzerTab::TopFiles,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_disk_analyzer_tab(DiskAnalyzerTab::TopFiles, cx);
                    }),
                ))
                .child(subtab_btn(
                    "da-tab-exts",
                    "Extensions",
                    active_tab == DiskAnalyzerTab::Extensions,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.set_disk_analyzer_tab(DiskAnalyzerTab::Extensions, cx);
                    }),
                ))
                .child(
                    div()
                        .w(px(1.))
                        .h(px(16.))
                        .mx_0p5()
                        .bg(solid(p.border_subtle)),
                )
                // Single-border inline filter input (zero double borders)
                .child(
                    h_flex()
                        .w(px(196.))
                        .h(px(26.))
                        .px_2()
                        .gap_1()
                        .flex_shrink_0()
                        .items_center()
                        .rounded(px(RADIUS_CONTROL))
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
                                    .hover(move |s| {
                                        s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.clear_disk_filter(window, cx);
                                        }),
                                    )
                                    .child(Icon::new(LucideIcon::X).xsmall()),
                            )
                        }),
                )
                .when_some(ext_filter, |el, ext| {
                    let chip_label: SharedString = format!("ext: .{ext}").into();
                    el.child(
                        h_flex()
                            .id("da-ext-filter-chip")
                            .h(px(24.))
                            .px_2()
                            .gap_1()
                            .flex_shrink_0()
                            .items_center()
                            .rounded(px(RADIUS_CONTROL))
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
                            .child(chip_label)
                            .child(Icon::new(LucideIcon::X).xsmall()),
                    )
                })
                .when(denied_count > 0 || denied_only, |el| {
                    el.child(
                        h_flex()
                            .id("da-denied-toggle")
                            .h(px(24.))
                            .px_2()
                            .gap_1()
                            .flex_shrink_0()
                            .items_center()
                            .rounded(px(RADIUS_CONTROL))
                            .cursor_pointer()
                            .bg(if denied_only {
                                soft_tint(p.status_error, 0.16)
                            } else {
                                solid(p.bg_surface)
                            })
                            .border_1()
                            .border_color(if denied_only {
                                solid(p.status_error)
                            } else {
                                solid(p.border_subtle)
                            })
                            .text_xs()
                            .text_color(if denied_only {
                                solid(p.status_error)
                            } else {
                                solid(p.text_secondary)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_disk_denied_only(cx);
                            }))
                            .child(Icon::new(LucideIcon::Lock).xsmall())
                            .child(format!("Denied ({denied_count})")),
                    )
                }),
        )
        // Right: Selected item actions + Treemap toggle
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .when(selected_has_path, |el| {
                    let nid = selected_id.unwrap_or(0);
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
                .when(selected_is_deletable, |el| {
                    let nid = selected_id.unwrap_or(0);
                    let trash_tooltip = if cfg!(target_os = "windows") {
                        "Move to Recycle Bin (Del)"
                    } else {
                        "Move to Trash (Del)"
                    };
                    el.child(
                        Button::new("da-act-trash")
                            .with_size(Size::XSmall)
                            .ghost()
                            .icon(IconName::Delete)
                            .tooltip(trash_tooltip)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prompt_trash_disk_node(nid, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("da-act-perm-delete")
                            .h(px(26.))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(RADIUS_CONTROL))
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
                                let tip: SharedString = if cfg!(target_os = "windows") {
                                    "Delete Permanently without Recycle Bin (Shift+Del)".into()
                                } else {
                                    "Delete Permanently without Trash (Shift+Del)".into()
                                };
                                crate::theme::path_tooltip(tip, window, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prompt_permanent_delete_disk_node(nid, cx);
                            }))
                            .child(Icon::new(LucideIcon::TriangleAlert).xsmall())
                            .child("Delete Permanently"),
                    )
                })
                .when(active_tab == DiskAnalyzerTab::Tree, |el| {
                    el.child(
                        div()
                            .w(px(1.))
                            .h(px(16.))
                            .mx_0p5()
                            .bg(solid(p.border_subtle)),
                    )
                    .child(
                        h_flex()
                            .id("da-toggle-treemap")
                            .h(px(26.))
                            .px_2()
                            .gap_1()
                            .items_center()
                            .rounded(px(RADIUS_CONTROL))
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
                            .child("Treemap"),
                    )
                }),
        )
}

fn subtab_btn(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py_1()
        .rounded(px(RADIUS_CONTROL))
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
