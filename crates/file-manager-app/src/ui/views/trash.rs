//! Trash view.

use file_manager_core::count_noun;
use file_manager_platform::{EmptyTrashProgress, TrashEntry};

use super::*;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, Div, Hsla, Stateful};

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
    let count = ws.listed_trash_items().len();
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
        .child(render_trash_title(
            trash_summary(ws.trash_loading, ws.trash_error.is_some(), count),
            p,
        ))
        .child(if let Some(progress) = ws.trash_emptying {
            render_empty_progress(progress, p).into_any_element()
        } else {
            render_trash_actions(count, cx).into_any_element()
        })
}

/// The line under the title: loading, failed, empty, or the item count. Loading wins
/// over `failed`, so a retry after a failure reports loading, not the error again.
fn trash_summary(loading: bool, failed: bool, count: usize) -> SharedString {
    if loading {
        "Loading trashed items...".into()
    } else if failed {
        "Could not load Trash".into()
    } else if count == 0 {
        "Trash is empty".into()
    } else {
        format!("{} in Trash", count_noun(count, "item")).into()
    }
}

/// The Trash icon, "Trash" and the summary line.
fn render_trash_title(summary: SharedString, p: Palette) -> impl IntoElement {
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
        )
}

/// The error, loading or empty state, or the list of trashed items. Only the listed
/// items render: `listed_trash_items` is empty while a load has failed, so a retry
/// after an error never shows the previous listing either.
fn render_trash_body(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let count = ws.listed_trash_items().len();
    if let Some(err) = ws.trash_error.clone() {
        render_empty_state(false, Some(err), false, p).into_any_element()
    } else if ws.trash_loading && count == 0 {
        render_empty_state(true, None, false, p).into_any_element()
    } else if count == 0 {
        render_trash_empty(p).into_any_element()
    } else {
        render_trash_list(ws, p, cx).into_any_element()
    }
}

/// The Trash icon over "Trash is empty".
fn render_trash_empty(p: Palette) -> impl IntoElement {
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
}

/// The trashed items in a scrollable list.
fn render_trash_list(ws: &Workspace, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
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
                ws.listed_trash_items()
                    .iter()
                    .enumerate()
                    .map(|(i, item)| render_trash_row(i, item, &ws.trash_selection, p, cx)),
            ),
        &ws.trash_scroll,
    )
    .flex_1()
    .min_h_0()
    .w_full()
}

/// Refresh, plus Restore All / Empty Trash when the Trash has items. A failed load
/// offers only Refresh: there is no current listing to restore or empty.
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
    let deleted: SharedString = format_timestamp(item.deleted_secs).into();
    let selected = selection.contains(i);
    let (row_bg, underline) = trash_row_colors(i, selection, p);
    h_flex()
        .id(("trash-row", i))
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .items_center()
        .rounded(cx.theme().radius)
        .bg(row_bg)
        .border_b_1()
        .border_color(underline)
        .when(!selected, |el| el.hover(move |s| s.bg(p.hover_bg())))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                this.click_trash_row(i, ev, window, cx);
            }),
        )
        .child(render_trash_row_name(item, p))
        .child(
            div()
                .w(px(140.))
                .flex_shrink_0()
                .text_right()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(deleted),
        )
        .child(render_trash_row_buttons(i, item, cx))
}

/// Background (tinted when selected, else striped) and underline (the cursor row) of row `i`.
fn trash_row_colors(i: usize, selection: &SelectionSet, p: Palette) -> (Hsla, Hsla) {
    let row_bg = if selection.contains(i) {
        soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
    } else if i % 2 == 1 {
        p.row_odd_bg()
    } else {
        p.row_even_bg()
    };
    let underline = if selection.cursor == Some(i) {
        solid(p.accent_primary)
    } else {
        gpui_kit::transparent_black()
    };
    (row_bg, underline)
}

/// The item's name over the folder it was deleted from.
fn render_trash_row_name(item: &TrashEntry, p: Palette) -> impl IntoElement {
    let orig_dir: SharedString = item.original_parent.to_string_lossy().into_owned().into();
    v_flex()
        .flex_1()
        .min_w_0()
        .child(
            crate::ui::file_name_label(item.name.clone())
                .text_xs()
                .font_medium()
                .text_color(solid(p.text_primary)),
        )
        .child(
            div()
                .truncate()
                .text_size(px(11.))
                .text_color(solid(p.text_muted))
                .child(orig_dir),
        )
}

/// Restore and Delete for row `i`.
fn render_trash_row_buttons(
    i: usize,
    item: &TrashEntry,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let restore = (item.id.clone(), item.name.clone());
    let purge = restore.clone();
    h_flex()
        .flex_shrink_0()
        .gap_1()
        .child(
            Button::new(("trash-restore", i))
                .with_size(Size::Small)
                .secondary()
                .icon(LucideIcon::Undo2)
                .tooltip("Restore")
                .on_click(cx.listener(move |this, _, _, _| {
                    this.restore_trash_entries(vec![restore.clone()]);
                })),
        )
        .child(
            Button::new(("trash-purge", i))
                .with_size(Size::Small)
                .danger()
                .icon(LucideIcon::Trash)
                .tooltip("Delete permanently")
                .on_click(cx.listener(move |this, _, _, _| {
                    this.purge_trash_entries(vec![purge.clone()]);
                })),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_reports_load_failure_instead_of_empty_trash() {
        assert_eq!(
            trash_summary(false, true, 0).as_str(),
            "Could not load Trash"
        );
        assert_eq!(
            trash_summary(true, true, 0).as_str(),
            "Loading trashed items..."
        );
        assert_eq!(trash_summary(false, false, 0).as_str(), "Trash is empty");
        assert_eq!(trash_summary(false, false, 3).as_str(), "3 items in Trash");
    }
}
