//! Native Trash and Recycle Bin view.

use super::*;

/// Renders the native OS Trash / Recycle Bin view with item restore and permanent purge controls.
pub fn render_trash_view(
    ws: &Workspace,
    _side: PaneSide,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    use gpui_kit::component::button::{Button, ButtonVariants as _};

    let p = ws.palette();
    let title = if cfg!(target_os = "windows") {
        "Recycle Bin"
    } else {
        "Trash"
    };
    let count = ws.trash_items.len();
    let loading = ws.trash_loading;
    let error = ws.trash_error.clone();
    let summary: SharedString = if loading {
        "Loading trashed items...".into()
    } else if count == 0 {
        format!("{title} is empty").into()
    } else if count == 1 {
        "1 item in Trash".into()
    } else {
        format!("{count} items in Trash").into()
    };

    v_flex()
        .size_full()
        .bg(p.canvas_bg())
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .px_4()
                .py_2p5()
                .items_center()
                .justify_between()
                .gap_3()
                .bg(p.chrome_bg())
                .border_b_1()
                .border_color(p.border_cut())
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(LucideIcon::Trash)
                                .small()
                                .text_color(solid(p.accent_primary)),
                        )
                        .child(
                            v_flex()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(solid(p.text_primary))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(solid(p.text_muted))
                                        .child(summary),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new("trash-refresh")
                                .with_size(Size::XSmall)
                                .ghost()
                                .label("Refresh")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_trash_items(cx);
                                })),
                        )
                        .when(count > 0, |el| {
                            el.child(
                                Button::new("trash-restore-all")
                                    .with_size(Size::XSmall)
                                    .primary()
                                    .label("Restore All")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.restore_all_trash_action(cx);
                                    })),
                            )
                            .child(
                                Button::new("trash-empty-all")
                                    .with_size(Size::XSmall)
                                    .danger()
                                    .label(if cfg!(target_os = "windows") {
                                        "Empty Recycle Bin"
                                    } else {
                                        "Empty Trash"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.empty_trash_action(cx);
                                    })),
                            )
                        }),
                ),
        )
        .child(if let Some(err) = error {
            render_empty_state(false, Some(err), false, p).into_any_element()
        } else if loading && count == 0 {
            render_empty_state(true, None, false, p).into_any_element()
        } else if count == 0 {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    v_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(LucideIcon::Trash)
                                .with_size(Size::Medium)
                                .text_color(solid(p.text_muted)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .text_color(solid(p.text_secondary))
                                .child(format!("{title} is empty")),
                        ),
                )
                .into_any_element()
        } else {
            v_flex()
                .id("trash-items-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .p_2()
                .gap_1()
                .children(ws.trash_items.iter().enumerate().map(|(i, item)| {
                    let name: SharedString = item.name.clone().into();
                    let orig_dir: SharedString =
                        item.original_parent.to_string_lossy().into_owned().into();
                    let deleted: SharedString = format_timestamp(item.deleted_secs).into();
                    let restore_id = item.id.clone();
                    let restore_name = item.name.clone();
                    let purge_id = item.id.clone();
                    let purge_name = item.name.clone();

                    h_flex()
                        .id(("trash-row", i))
                        .w_full()
                        .px_3()
                        .py_2()
                        .gap_3()
                        .items_center()
                        .rounded(px(RADIUS_CONTROL))
                        .bg(if i % 2 == 1 {
                            p.row_odd_bg()
                        } else {
                            p.row_even_bg()
                        })
                        .hover(move |s| s.bg(p.hover_bg()))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(solid(p.text_primary))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(solid(p.text_muted))
                                        .child(orig_dir),
                                ),
                        )
                        .child(
                            div()
                                .w(px(140.))
                                .flex_shrink_0()
                                .text_right()
                                .text_xs()
                                .text_color(solid(p.text_secondary))
                                .child(deleted),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .child(
                                    Button::new(("trash-restore", i))
                                        .with_size(Size::XSmall)
                                        .ghost()
                                        .label("Restore")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.restore_trash_item(
                                                restore_id.clone(),
                                                restore_name.clone(),
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new(("trash-purge", i))
                                        .with_size(Size::XSmall)
                                        .danger()
                                        .label("Delete")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.purge_trash_item(
                                                purge_id.clone(),
                                                purge_name.clone(),
                                                cx,
                                            );
                                        })),
                                ),
                        )
                }))
                .into_any_element()
        })
}
