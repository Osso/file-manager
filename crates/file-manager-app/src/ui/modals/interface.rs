//! Interface, sidebar and pinned-folder options.

use super::*;

pub(super) fn render_interface_section(
    ws: &Workspace,
    p: Palette,
    is_windows: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2()
        .child(section_heading("INTERFACE & SIDEBAR", p))
        .child(
            v_flex()
                .rounded(px(RADIUS_ROW))
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .overflow_hidden()
                .child(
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
                            if ws.settings.show_tabs { "Visible" } else { "Hidden" },
                            ws.settings.show_tabs,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_show_tabs(cx);
                            }),
                        )),
                )
                .when(is_windows && ws.settings.show_tabs, |el| {
                    el.child(
                        h_flex()
                            .p_3()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .border_b_1()
                            .border_color(solid(p.border_subtle))
                            .child(setting_label(
                                "Win+E When Already Open",
                                "Open a separate File Manager window or add a new tab when pressing Win+E.",
                                p,
                            ))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(choice_pill(
                                        "ui-win-e-new-window",
                                        "New Window",
                                        ws.settings.win_e_new_window,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_win_e_new_window(true, cx);
                                        }),
                                    ))
                                    .child(choice_pill(
                                        "ui-win-e-new-tab",
                                        "New Tab",
                                        !ws.settings.win_e_new_window,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_win_e_new_window(false, cx);
                                        }),
                                    )),
                            ),
                    )
                })
                .child(
                    h_flex()
                        .p_3()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "Header Title (File Manager)",
                            "Show or hide the File Manager title text at the top-left.",
                            p,
                        ))
                        .child(choice_pill(
                            "ui-show-brand",
                            if ws.settings.show_brand_title {
                                "Visible"
                            } else {
                                "Hidden"
                            },
                            ws.settings.show_brand_title,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_show_brand_title(cx);
                            }),
                        )),
                )
                .child(
                    h_flex()
                        .p_3()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "Restore Tabs & Window on Startup",
                            "Automatically reopen your previous tabs, Dual-Pane splits, and window size.",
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
                        )),
                )
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(setting_label(
                                    "Sidebar Categories",
                                    "Drag categories to reorder them, or toggle visibility. You can also drag category headers directly in the sidebar.",
                                    p,
                                ))
                                .when(ws.settings.has_custom_sidebar_sections(), |el| {
                                    el.child(
                                        Button::new("sb-sec-reset")
                                            .with_size(Size::XSmall)
                                            .ghost()
                                            .label("Reset")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reset_sidebar_sections(cx);
                                            })),
                                    )
                                }),
                        )
                        .child({
                            let ordered = ws.settings.normalized_sidebar_order();
                            v_flex().gap_1p5().children(
                                ordered
                                    .into_iter()
                                    .filter(|section| is_windows || *section != SidebarSection::LinuxWsl)
                                    .enumerate()
                                    .map(|(idx, section)| {
                                    let visible = ws.settings.is_sidebar_section_visible(section);
                                    let collapsed =
                                        ws.settings.is_sidebar_section_collapsed(section);
                                    let icon = match section {
                                        SidebarSection::QuickAccess => LucideIcon::Folder,
                                        SidebarSection::Pinned => LucideIcon::Pin,
                                        SidebarSection::Drives => LucideIcon::HardDrive,
                                        SidebarSection::LinuxWsl => LucideIcon::Terminal,
                                    };
                                    let drag_payload = DraggedSidebarSection {
                                        section,
                                        label: section.label().into(),
                                    };

                                    h_flex()
                                        .id(("sb-sec-row", idx))
                                        .w_full()
                                        .px_2p5()
                                        .py_1p5()
                                        .gap_2()
                                        .items_center()
                                        .justify_between()
                                        .rounded(px(RADIUS_CONTROL))
                                        .cursor_grab()
                                        .bg(solid(p.bg_surface))
                                        .border_1()
                                        .border_color(solid(p.border_subtle))
                                        .hover(move |s| s.border_color(solid(p.border)))
                                        .on_drag(drag_payload, move |drag, cursor_offset, _, cx| {
                                            cx.new(|_| SidebarDragGhost {
                                                label: drag.label.clone(),
                                                palette: p,
                                                cursor_offset,
                                            })
                                        })
                                        .drag_over::<DraggedSidebarSection>(
                                            move |style, drag, _, _| {
                                                if drag.section != section {
                                                    style
                                                        .bg(soft_tint(p.accent_primary, 0.14))
                                                        .border_color(solid(p.accent_primary))
                                                } else {
                                                    style
                                                }
                                            },
                                        )
                                        .on_drop(cx.listener(
                                            move |this, drag: &DraggedSidebarSection, _, cx| {
                                                cx.stop_propagation();
                                                this.reorder_sidebar_section(
                                                    drag.section,
                                                    section,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap_2()
                                                .child(drag_grip_handle(p))
                                                .child(Icon::new(icon).xsmall().text_color(
                                                    if visible {
                                                        solid(p.accent_primary)
                                                    } else {
                                                        solid(p.text_muted)
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(if visible {
                                                            solid(p.text_primary)
                                                        } else {
                                                            solid(p.text_muted)
                                                        })
                                                        .child(section.label()),
                                                )
                                                .when(visible && collapsed, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(12.))
                                                            .text_color(solid(p.text_muted))
                                                            .child("(Collapsed)"),
                                                    )
                                                }),
                                        )
                                        .child(choice_pill(
                                            ("sb-sec-vis", idx),
                                            if visible { "Visible" } else { "Hidden" },
                                            visible,
                                            p,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_sidebar_section_visible(section, cx);
                                            }),
                                        ))
                                },
                            ))
                        }),
                )
                .child(
                    v_flex()
                        .p_3()
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(setting_label(
                                    "Quick Access Folders",
                                    "Drag folders to reorder them, or toggle which default folders appear in Quick Access.",
                                    p,
                                ))
                                .when(
                                    ws.settings.has_custom_quick_access(&ws.known_folders),
                                    |el| {
                                        el.child(
                                            Button::new("qa-reset")
                                                .with_size(Size::XSmall)
                                                .ghost()
                                                .label("Reset")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.reset_quick_access(cx);
                                                })),
                                        )
                                    },
                                ),
                        )
                        .child({
                            let ordered_qa = ws.settings.ordered_quick_access(&ws.known_folders);
                            v_flex().gap_1p5().children(ordered_qa.into_iter().enumerate().map(
                                |(idx, folder)| {
                                    let kind = folder.kind;
                                    let visible = ws.settings.is_quick_access_visible(kind);
                                    let label: SharedString = folder.name.clone().into();
                                    let icon = known_folder_icon(kind);
                                    let drag_payload = DraggedQuickAccessItem {
                                        kind,
                                        label: label.clone(),
                                    };

                                    h_flex()
                                        .id(("qa-row", idx))
                                        .w_full()
                                        .px_2p5()
                                        .py_1p5()
                                        .gap_2()
                                        .items_center()
                                        .justify_between()
                                        .rounded(px(RADIUS_CONTROL))
                                        .cursor_grab()
                                        .bg(solid(p.bg_surface))
                                        .border_1()
                                        .border_color(solid(p.border_subtle))
                                        .hover(move |s| s.border_color(solid(p.border)))
                                        .on_drag(drag_payload, move |drag, cursor_offset, _, cx| {
                                            cx.new(|_| SidebarDragGhost {
                                                label: drag.label.clone(),
                                                palette: p,
                                                cursor_offset,
                                            })
                                        })
                                        .drag_over::<DraggedQuickAccessItem>(
                                            move |style, drag, _, _| {
                                                if drag.kind != kind {
                                                    style
                                                        .bg(soft_tint(p.accent_primary, 0.14))
                                                        .border_color(solid(p.accent_primary))
                                                } else {
                                                    style
                                                }
                                            },
                                        )
                                        .on_drop(cx.listener(
                                            move |this, drag: &DraggedQuickAccessItem, _, cx| {
                                                cx.stop_propagation();
                                                this.reorder_quick_access(drag.kind, kind, cx);
                                            },
                                        ))
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap_2()
                                                .child(drag_grip_handle(p))
                                                .child(Icon::new(icon).xsmall().text_color(
                                                    if visible {
                                                        solid(p.accent_primary)
                                                    } else {
                                                        solid(p.text_muted)
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(if visible {
                                                            solid(p.text_primary)
                                                        } else {
                                                            solid(p.text_muted)
                                                        })
                                                        .child(label),
                                                ),
                                        )
                                        .child(choice_pill(
                                            ("qa-vis", idx),
                                            if visible { "Visible" } else { "Hidden" },
                                            visible,
                                            p,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_quick_access(kind, cx);
                                            }),
                                        ))
                                },
                            ))
                        }),
                )
                .when(!ws.settings.pinned_folders.is_empty(), |el| {
                    el.child(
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
                            .child(v_flex().gap_1p5().children(
                                ws.settings.pinned_folders.iter().enumerate().map(|(idx, path)| {
                                    let label: SharedString = path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| path.display().to_string())
                                        .into();
                                    let path_over = path.clone();
                                    let path_drop = path.clone();
                                    let path_unpin = path.clone();
                                    let drag_payload = DraggedPinnedFolder {
                                        path: path.clone(),
                                        label: label.clone(),
                                    };
                                    h_flex()
                                        .id(("pin-set-row", idx))
                                        .w_full()
                                        .px_2p5()
                                        .py_1p5()
                                        .gap_2()
                                        .items_center()
                                        .justify_between()
                                        .rounded(px(RADIUS_CONTROL))
                                        .cursor_grab()
                                        .bg(solid(p.bg_surface))
                                        .border_1()
                                        .border_color(solid(p.border_subtle))
                                        .hover(move |s| s.border_color(solid(p.border)))
                                        .on_drag(drag_payload, move |drag, cursor_offset, _, cx| {
                                            cx.new(|_| SidebarDragGhost {
                                                label: drag.label.clone(),
                                                palette: p,
                                                cursor_offset,
                                            })
                                        })
                                        .drag_over::<DraggedPinnedFolder>(
                                            move |style, drag, _, _| {
                                                if drag.path != path_over {
                                                    style
                                                        .bg(soft_tint(p.accent_primary, 0.14))
                                                        .border_color(solid(p.accent_primary))
                                                } else {
                                                    style
                                                }
                                            },
                                        )
                                        .on_drop(cx.listener(
                                            move |this, drag: &DraggedPinnedFolder, _, cx| {
                                                cx.stop_propagation();
                                                this.reorder_pinned_folder(
                                                    drag.path.clone(),
                                                    path_drop.clone(),
                                                    cx,
                                                );
                                            },
                                        ))
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap_2()
                                                .child(drag_grip_handle(p))
                                                .child(
                                                    Icon::new(LucideIcon::Pin)
                                                        .xsmall()
                                                        .text_color(solid(p.accent_primary)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(solid(p.text_primary))
                                                        .child(label),
                                                ),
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
                                }),
                            )),
                    )
                }),
        )
}
