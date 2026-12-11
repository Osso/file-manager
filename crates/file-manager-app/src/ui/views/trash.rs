//! Trash view.

use crate::theme::count_noun;
use file_manager_platform::{EmptyTrashProgress, TrashEntry};

use super::*;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, Div, Stateful};

/// Renders the Trash view with item restore and permanent purge controls.
pub fn render_trash_view(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    v_flex()
        .size_full()
        .bg(p.canvas_bg())
        .overflow_hidden()
        .child(render_trash_header(ws, p, cx))
        .child(render_trash_body(ws, p, cx))
}

/// Title, item count, and the Trash buttons (or the Empty Trash progress).
fn render_trash_header(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let count = ws.trash_items.len();
    let summary: SharedString = if ws.trash_loading {
        "Loading trashed items...".into()
    } else if count == 0 {
        "Trash is empty".into()
    } else {
        format!("{} in Trash", count_noun(count, "item")).into()
    };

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
                                .child("Trash"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(solid(p.text_muted))
                                .child(summary),
                        ),
                ),
        )
        .child(if let Some(progress) = ws.trash_emptying {
            render_empty_progress(progress, p).into_any_element()
        } else {
            render_trash_actions(count, cx).into_any_element()
        })
}

/// The error, loading or empty state, or the list of trashed items.
fn render_trash_body(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let count = ws.trash_items.len();
    if let Some(err) = ws.trash_error.clone() {
        render_empty_state(false, Some(err), false, p).into_any_element()
    } else if ws.trash_loading && count == 0 {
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
                            .child("Trash is empty"),
                    ),
            )
            .into_any_element()
    } else {
        crate::ui::scroll_pane(
            v_flex()
                .id("trash-items-scroll")
                .track_scroll(&ws.trash_scroll)
                // Not overflow_y_scrollbar(): its wrapper tracks its own handle, which
                // would ignore the tracked one and its scroll_to_item.
                .overflow_y_scroll()
                .p_2()
                .gap_1()
                .children(
                    ws.trash_items
                        .iter()
                        .enumerate()
                        .map(|(i, item)| render_trash_row(i, item, &ws.trash_selection, p, cx)),
                ),
            &ws.trash_scroll,
        )
        .flex_1()
        .min_h_0()
        .w_full()
        .into_any_element()
    }
}

/// Refresh, plus Restore All / Empty Trash when the Trash has items.
fn render_trash_actions(count: usize, cx: &mut Context<Workspace>) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_1p5()
        .child(
            Button::new("trash-refresh")
                .with_size(Size::XSmall)
                .secondary()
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
                    .on_click(cx.listener(|this, _, _, _| {
                        this.restore_all_trash_action();
                    })),
            )
            .child(
                Button::new("trash-empty-all")
                    .with_size(Size::XSmall)
                    .danger()
                    .label("Empty Trash")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.empty_trash_action(cx);
                    })),
            )
        })
}

/// One trashed item: name, original folder, deletion time, Restore and Delete buttons. A
/// selected row is tinted; the cursor row is underlined.
fn render_trash_row(
    i: usize,
    item: &TrashEntry,
    selection: &SelectionSet,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let name: SharedString = item.name.clone().into();
    let orig_dir: SharedString = item.original_parent.to_string_lossy().into_owned().into();
    let deleted: SharedString = format_timestamp(item.deleted_secs).into();
    let restore_id = item.id.clone();
    let restore_name = item.name.clone();
    let purge_id = item.id.clone();
    let purge_name = item.name.clone();
    let selected = selection.contains(i);

    h_flex()
        .id(("trash-row", i))
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .items_center()
        .rounded(cx.theme().radius)
        .bg(if selected {
            soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
        } else if i % 2 == 1 {
            p.row_odd_bg()
        } else {
            p.row_even_bg()
        })
        .border_b_1()
        .border_color(if selection.cursor == Some(i) {
            solid(p.accent_primary)
        } else {
            gpui_kit::transparent_black()
        })
        .when(!selected, |el| el.hover(move |s| s.bg(p.hover_bg())))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_ellipsis_middle()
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
                        .secondary()
                        .label("Restore")
                        .on_click(cx.listener(move |this, _, _, _| {
                            this.restore_trash_entries(vec![(
                                restore_id.clone(),
                                restore_name.clone(),
                            )]);
                        })),
                )
                .child(
                    Button::new(("trash-purge", i))
                        .with_size(Size::XSmall)
                        .danger()
                        .label("Delete")
                        .on_click(cx.listener(move |this, _, _, _| {
                            let item = (purge_id.clone(), purge_name.clone());
                            this.purge_trash_entries(vec![item]);
                        })),
                ),
        )
}

/// "Deleting 1,234 of 5,678" with a bar, shown in place of the Trash buttons while emptying.
fn render_empty_progress(progress: EmptyTrashProgress, p: Palette) -> impl IntoElement {
    use gpui_kit::component::progress::Progress;

    let counting = progress.total == 0;
    let label: SharedString = if counting {
        "Counting items...".into()
    } else {
        format!("Deleting {} of {}", progress.done, progress.total).into()
    };
    h_flex()
        .w(px(260.))
        .items_center()
        .gap_2()
        .child(
            Progress::new("trash-empty-progress")
                .flex_1()
                .color(solid(p.accent_primary))
                .loading(counting)
                .value(if counting {
                    0.
                } else {
                    progress.done as f32 * 100. / progress.total as f32
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(label),
        )
}
