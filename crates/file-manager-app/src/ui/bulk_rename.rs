use crate::ui::modals::{modal_backdrop, modal_card};
use std::ops::Range;
use std::path::PathBuf;

use file_manager_ops::{BulkRenamePreviewRow, BulkRenameSpec, RenameCasing};
use gpui_kit::{
    Context, Entity, Hsla, KeyDownEvent, SharedString, UniformListScrollHandle, Window,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::*,
    px, uniform_list,
};

use crate::theme::{Palette, count_noun, full_hit_input, soft_tint, solid};
use crate::ui::workspace::Workspace;
use gpui_kit::component::ActiveTheme as _;

/// Interactive state for the `Ctrl+Shift+R` Bulk Rename modal.
pub struct BulkRenameState {
    pub sources: Vec<PathBuf>,
    pub find_input: Entity<InputState>,
    pub replace_input: Entity<InputState>,
    pub template_input: Entity<InputState>,
    pub ext_input: Entity<InputState>,
    pub spec: BulkRenameSpec,
    pub preview_rows: Vec<BulkRenamePreviewRow>,
    pub regex_error: Option<String>,
    pub scroll_handle: UniformListScrollHandle,
}

/// Renders the flat Bulk Rename modal with live before -> after preview and collision checks.
pub fn render_bulk_rename_modal(
    ws: &Workspace,
    state: &BulkRenameState,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    div()
        .id("bulk-rename-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .on_key_down(cx.listener(handle_bulk_rename_key))
        .child(modal_backdrop(
            "bulk-rename-backdrop",
            p,
            cx,
            |this, window, cx| this.close_bulk_rename(window, cx),
        ))
        .child(
            modal_card("bulk-rename-card", 860., p, cx)
                .relative()
                .h(px(640.))
                .child(render_header(state.preview_rows.len(), p, cx))
                .child(render_rule_controls(state, p, cx))
                .child(render_preview_header(p))
                .child(render_preview_list(state, p, cx))
                .child(render_footer(state, p, cx)),
        )
}

/// Escape closes; Alt+R, Alt+C and Alt+T toggle Regex, case and casing.
fn handle_bulk_rename_key(
    this: &mut Workspace,
    ev: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let alt = ev.keystroke.modifiers.alt;
    match ev.keystroke.key.as_str() {
        "escape" => this.close_bulk_rename(window, cx),
        "r" if alt => this.toggle_bulk_rename_regex(cx),
        "c" if alt => this.toggle_bulk_rename_case(cx),
        "t" if alt => this.cycle_bulk_rename_casing(cx),
        _ => return,
    }
    cx.stop_propagation();
}

fn render_preview_list(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(solid(p.bg_base))
        .child(
            uniform_list(
                "bulk-rename-preview-list",
                state.preview_rows.len(),
                cx.processor(|this, range: Range<usize>, _window, _cx| {
                    render_preview_rows(this, range)
                }),
            )
            .track_scroll(&state.scroll_handle)
            .size_full(),
        )
}

fn render_header(total: usize, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(42.))
        .px_4()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(render_title(total, p))
        .child(
            Button::new("br-close")
                .with_size(Size::XSmall)
                .ghost()
                .icon(LucideIcon::X)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_bulk_rename(window, cx);
                })),
        )
}

fn render_title(total: usize, p: Palette) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(
            Icon::new(LucideIcon::Pencil)
                .small()
                .text_color(solid(p.accent_primary)),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(format!("Bulk Rename ({})", count_noun(total, "item"))),
        )
}

/// Find/Replace with Regex and case toggles, Template with Extension override, and casing pills.
fn render_rule_controls(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .w_full()
        .flex_shrink_0()
        .p_3p5()
        .gap_2p5()
        .bg(solid(p.bg_surface))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(render_find_replace_row(state, p, cx))
        .child(render_template_row(state, p, cx))
        .child(render_casing_row(state, p, cx))
}

fn render_find_replace_row(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(labeled_input("Find", "br-find-hit", &state.find_input, p, cx).flex_1())
        .child(labeled_input("Replace", "br-replace-hit", &state.replace_input, p, cx).flex_1())
        .child(render_option_toggles(state, p, cx))
}

fn render_option_toggles(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .flex_shrink_0()
        .gap_1()
        .child(field_label("Options (Alt+R, Alt+C)", p))
        .child(
            h_flex()
                .gap_1()
                .child(toggle_chip(
                    "br-toggle-regex",
                    "Regex",
                    state.spec.use_regex,
                    p,
                    cx.listener(|this, _, _, cx| this.toggle_bulk_rename_regex(cx)),
                    cx,
                ))
                .child(toggle_chip(
                    "br-toggle-case",
                    "Aa",
                    state.spec.case_sensitive,
                    p,
                    cx.listener(|this, _, _, cx| this.toggle_bulk_rename_case(cx)),
                    cx,
                )),
        )
}

fn render_template_row(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(
            labeled_input(
                "Template ({name}, {ext}, {n:03}, {date})",
                "br-template-hit",
                &state.template_input,
                p,
                cx,
            )
            .flex_1(),
        )
        .child(
            labeled_input("Extension", "br-ext-hit", &state.ext_input, p, cx)
                .w(px(156.))
                .flex_shrink_0(),
        )
}

fn render_casing_row(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let casing_pills = RenameCasing::ALL.into_iter().map(|casing| {
        toggle_chip(
            casing.label(),
            casing.label(),
            state.spec.casing == casing,
            p,
            cx.listener(move |this, _, _, cx| this.set_bulk_rename_casing(casing, cx)),
            cx,
        )
    });
    h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_size(px(13.))
                .font_medium()
                .text_color(solid(p.text_secondary))
                .child("Casing (Alt+T):"),
        )
        .child(h_flex().flex_wrap().gap_1().children(casing_pills))
}

fn render_preview_header(p: Palette) -> impl IntoElement {
    let title = |text: &'static str| {
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(13.))
            .font_semibold()
            .text_color(solid(p.text_secondary))
            .child(text)
    };
    h_flex()
        .w_full()
        .h(px(32.))
        .px_3p5()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(title("Original Name"))
        .child(div().w(px(18.)))
        .child(title("New Name Preview"))
}

/// Status line (error, conflicts, or rename count) with Cancel and Apply buttons.
fn render_footer(
    state: &BulkRenameState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let changed_count = state.preview_rows.iter().filter(|r| r.changed).count();
    let (status_text, status_color, can_apply) = rename_status(state, changed_count, p);
    h_flex()
        .w_full()
        .h(px(46.))
        .px_4()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_3()
        .bg(solid(p.bg_elevated))
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(solid(status_color))
                .child(status_text),
        )
        .child(render_footer_buttons(can_apply, changed_count, cx))
}

/// The footer's status text and colour, and whether Rename applies: the pattern error, the
/// conflicts, nothing to rename yet, or ready (the only state in which it applies).
fn rename_status(
    state: &BulkRenameState,
    changed_count: usize,
    p: Palette,
) -> (SharedString, u32, bool) {
    let total = state.preview_rows.len();
    let conflict_count = state
        .preview_rows
        .iter()
        .filter(|r| r.conflict.is_some())
        .count();
    if let Some(err) = &state.regex_error {
        (err.clone().into(), p.status_error, false)
    } else if conflict_count > 0 {
        (
            format!("{conflict_count} conflict(s) detected — resolve before applying").into(),
            p.status_error,
            false,
        )
    } else if changed_count == 0 {
        (
            format!("{total} item(s) selected — enter a rule above to preview new names").into(),
            p.text_muted,
            false,
        )
    } else {
        (
            format!(
                "Ready: {changed_count} of {total} item(s) will be renamed (undoable with Ctrl+Z)"
            )
            .into(),
            p.status_success,
            true,
        )
    }
}

fn render_footer_buttons(
    can_apply: bool,
    changed_count: usize,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .gap_2()
        .child(
            Button::new("br-cancel")
                .with_size(Size::Small)
                .label("Cancel")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_bulk_rename(window, cx);
                })),
        )
        .child(
            Button::new("br-apply")
                .with_size(Size::Small)
                .primary()
                .disabled(!can_apply)
                .label(format!("Rename ({changed_count})"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_bulk_rename(window, cx);
                })),
        )
}

fn render_preview_rows(ws: &Workspace, range: Range<usize>) -> Vec<gpui_kit::AnyElement> {
    let p = ws.palette();
    let Some(state) = ws.bulk_rename.as_ref() else {
        return Vec::new();
    };

    range
        .filter_map(|idx| Some(render_preview_row(idx, state.preview_rows.get(idx)?, p)))
        .collect()
}

/// Row `idx`: the old name, an arrow (accented when the name changes), the new name and any
/// conflict; a conflict tints the row, other rows alternate.
fn render_preview_row(idx: usize, row: &BulkRenamePreviewRow, p: Palette) -> gpui_kit::AnyElement {
    let (row_bg, arrow_color, name_color) = preview_row_colors(idx, row, p);
    h_flex()
        .id(("br-row", idx))
        .w_full()
        .h(px(34.))
        .px_3p5()
        .gap_3()
        .items_center()
        .bg(row_bg)
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(SharedString::from(row.old_name.clone())),
        )
        .child(
            Icon::new(LucideIcon::ArrowRight)
                .xsmall()
                .text_color(solid(arrow_color)),
        )
        .child(render_new_name(row, name_color, p))
        .into_any_element()
}

/// The background, arrow colour and new-name colour of preview row `idx`.
fn preview_row_colors(idx: usize, row: &BulkRenamePreviewRow, p: Palette) -> (Hsla, u32, u32) {
    let row_bg = if row.conflict.is_some() {
        soft_tint(p.status_error, 0.10)
    } else if idx % 2 == 1 {
        solid(p.bg_surface)
    } else {
        solid(p.bg_base)
    };
    let (arrow, name) = match (&row.conflict, row.changed) {
        (Some(_), true) => (p.accent_primary, p.status_error),
        (Some(_), false) => (p.text_muted, p.status_error),
        (None, true) => (p.accent_primary, p.text_primary),
        (None, false) => (p.text_muted, p.text_muted),
    };
    (row_bg, arrow, name)
}

fn render_new_name(row: &BulkRenamePreviewRow, name_color: u32, p: Palette) -> impl IntoElement {
    let conflict: Option<SharedString> = row.conflict.clone().map(Into::into);
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_medium()
                .text_color(solid(name_color))
                .child(SharedString::from(row.new_name.clone())),
        )
        .when_some(conflict, |el, msg| {
            el.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(3.))
                    .bg(soft_tint(p.status_error, 0.16))
                    .text_size(px(12.))
                    .text_color(solid(p.status_error))
                    .child(msg),
            )
        })
}

fn field_label(text: &'static str, p: Palette) -> impl IntoElement {
    div()
        .text_size(px(12.))
        .text_color(solid(p.text_muted))
        .child(text)
}

/// A caption above a bordered single-line input; the caller sets the width.
fn labeled_input(
    label: &'static str,
    hit_id: &'static str,
    input: &Entity<InputState>,
    p: Palette,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    v_flex()
        .min_w_0()
        .gap_1()
        .child(field_label(label, p))
        .child(
            div()
                .w_full()
                .h(px(34.))
                .px_2()
                .rounded(cx.theme().radius)
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .child(full_hit_input(
                    hit_id,
                    input,
                    Input::new(input).with_size(Size::XSmall).appearance(false),
                )),
        )
}

fn toggle_chip(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let (bg, border, text) = if active {
        (
            soft_tint(p.accent_primary, 0.16),
            p.accent_primary,
            p.accent_primary,
        )
    } else {
        (solid(p.bg_base), p.border_subtle, p.text_secondary)
    };
    div()
        .id(id)
        .h(px(34.))
        .px_2p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(bg)
        .border_1()
        .border_color(solid(border))
        .text_xs()
        .font_medium()
        .text_color(solid(text))
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary))
            }
        })
        .on_click(on_click)
        .child(label)
}
