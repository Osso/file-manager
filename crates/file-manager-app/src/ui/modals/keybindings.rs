//! Keybindings settings: every action's keys, changed by typing new ones.

use super::*;
use crate::shortcuts::{self, Section, Shortcut, TABLE};
use crate::ui::workspace::KeybindingQuestion;
use gpui_kit::{AnyElement, FocusHandle, canvas};

pub(super) fn render_keybindings_section(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let query = ws.keybindings.search.read(cx).value().to_lowercase();
    let sections: Vec<AnyElement> = Section::ALL
        .into_iter()
        .filter_map(|section| render_group(ws, section, &query, p, cx))
        .collect();
    let nothing_found = sections.is_empty();
    v_flex()
        .gap_3()
        .child(section_heading("KEYBINDINGS", p))
        .child(render_toolbar(ws, p, cx))
        .children(render_reset_all_question(ws, p, cx))
        .children(sections)
        .when(nothing_found, |el| {
            el.child(
                div()
                    .py_6()
                    .text_center()
                    .text_xs()
                    .text_color(solid(p.text_muted))
                    .child(format!("No shortcut matches \"{query}\".")),
            )
        })
}

/// The search field, Reset All once a key was changed, and how to change a key.
fn render_toolbar(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let changed = !ws.settings.keybindings.is_empty();
    v_flex()
        .gap_1p5()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&ws.keybindings.search).small()),
                )
                .when(changed, |el| {
                    el.child(
                        Button::new("keys-reset-all")
                            .small()
                            .secondary()
                            .label("Reset All")
                            .on_click(cx.listener(|this, _, _, cx| this.ask_reset_keybindings(cx))),
                    )
                }),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child("Select a shortcut, then press the new keys. Escape cancels."),
        )
}

fn render_reset_all_question(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    matches!(ws.keybindings.question, Some(KeybindingQuestion::ResetAll)).then(|| {
        render_question(
            "Reset every shortcut to its default?".into(),
            "Reset",
            p,
            cx,
        )
        .rounded(cx.theme().radius)
    })
}

/// The actions of `section` whose name has every word of `query`; `None` when none has.
fn render_group(
    ws: &Workspace,
    section: Section,
    query: &str,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let rows: Vec<AnyElement> = TABLE
        .iter()
        .filter(|s| s.section == section && matches_query(s, query))
        .enumerate()
        .map(|(row, s)| render_shortcut(ws, s, row > 0, p, cx).into_any_element())
        .collect();
    if rows.is_empty() {
        return None;
    }
    let group = v_flex()
        .gap_1p5()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(solid(p.text_secondary))
                .child(section.title()),
        )
        .child(
            v_flex()
                .rounded(cx.theme().radius_lg)
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
                .overflow_hidden()
                .children(rows),
        );
    Some(group.into_any_element())
}

fn matches_query(shortcut: &Shortcut, query: &str) -> bool {
    let name = shortcut.name.to_lowercase();
    query.split_whitespace().all(|word| name.contains(word))
}

/// One action: its name, a reset when its keys were changed, its keys, and under them the
/// question or refusal about the key typed for it.
fn render_shortcut(
    ws: &Workspace,
    shortcut: &'static Shortcut,
    divided: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let id = shortcut.id;
    let changed = ws.settings.keybindings.contains_key(id);
    v_flex()
        .when(divided, |el| {
            el.border_t_1().border_color(solid(p.border_subtle))
        })
        .child(
            h_flex()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .text_color(solid(p.text_primary))
                        .child(shortcut.name),
                )
                .when(changed, |el| el.child(render_reset(shortcut, cx)))
                .children(render_keys_field(ws, shortcut, p, cx)),
        )
        .children(render_take_question(ws, id, p, cx))
        .children(render_refusal(ws, id, p))
}

/// Why the key typed for `id` cannot be used.
fn render_refusal(ws: &Workspace, id: &str, p: Palette) -> Option<Div> {
    let (refused, why) = ws.keybindings.refusal.as_ref()?;
    (*refused == id).then(|| {
        div()
            .px_3()
            .pb_2()
            .text_size(px(13.))
            .text_color(solid(p.status_error))
            .child(why.clone())
    })
}

fn render_reset(shortcut: &'static Shortcut, cx: &mut Context<Workspace>) -> Button {
    Button::new(SharedString::from(format!("keys-reset-{}", shortcut.id)))
        .with_size(Size::XSmall)
        .ghost()
        .label("Reset")
        .on_click(cx.listener(move |this, _, window, cx| {
            this.reset_keybinding(shortcut, window, cx);
        }))
}

/// The action's keys as a button: pressing it waits for new ones.
fn render_keys_field(
    ws: &Workspace,
    shortcut: &'static Shortcut,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    let id = shortcut.id;
    let focus = ws.keybindings.row_focus(id)?;
    let recording = ws.keybindings.is_recording(id);
    let field = keys_field_shell(shortcut, recording, p, cx)
        .track_focus(focus)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.record_keybinding(id, window, cx);
        }))
        .when(recording, |el| {
            el.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.stop_recording_keybinding(cx);
            }))
        })
        .children(render_key_caps(ws, shortcut, recording, p))
        .child(reveal_on_focus(ws, focus.clone()));
    Some(field)
}

/// The empty keys button, outlined in the accent while it waits for keys.
fn keys_field_shell(
    shortcut: &Shortcut,
    recording: bool,
    p: Palette,
    cx: &gpui_kit::App,
) -> gpui_kit::base::Button {
    let ring = cx.theme().ring;
    let border = if recording {
        p.accent_primary
    } else {
        p.border_subtle
    };
    gpui_kit::base::Button::new(SharedString::from(format!("keys-{}", shortcut.id)))
        .accessibility_label(format!("Change the shortcut for {}", shortcut.name))
        .relative()
        .flex_shrink_0()
        .min_h(px(28.))
        .px_1p5()
        .gap_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(border))
        .text_xs()
        .line_height(gpui_kit::phi())
        .text_color(solid(p.text_muted))
        .hover(move |s| s.bg(solid(p.bg_hover)))
        .focus_visible(move |s| s.border_color(ring))
}

fn render_key_caps(
    ws: &Workspace,
    shortcut: &Shortcut,
    recording: bool,
    p: Palette,
) -> Vec<AnyElement> {
    if recording {
        return vec!["Press keys...".into_any_element()];
    }
    let keys = shortcuts::keys_in(&ws.settings.keybindings, shortcut);
    if keys.is_empty() {
        return vec!["No shortcut".into_any_element()];
    }
    keys.iter()
        .map(|key| {
            div()
                .px_1p5()
                .rounded(px(3.))
                .bg(solid(p.bg_elevated))
                .text_color(solid(p.text_secondary))
                .child(shortcuts::display(key))
                .into_any_element()
        })
        .collect()
}

/// An empty layer over a keys field that scrolls it into view once after it got the focus.
fn reveal_on_focus(ws: &Workspace, focus: FocusHandle) -> impl IntoElement + use<> {
    let scroll = ws.settings_scroll.clone();
    let reveal = ws.keybindings.reveal.clone();
    canvas(
        move |bounds, window, _| {
            if !reveal.get() || !focus.is_focused(window) {
                return;
            }
            reveal.set(false);
            let view = scroll.bounds();
            let margin = px(24.);
            let above = view.top() + margin - bounds.top();
            let below = bounds.bottom() + margin - view.bottom();
            let mut offset = scroll.offset();
            if above > px(0.) {
                offset.y = (offset.y + above).min(px(0.));
            } else if below > px(0.) {
                offset.y -= below;
            } else {
                return;
            }
            scroll.set_offset(offset);
            window.refresh();
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The question whether `id` takes its new keys from the actions that have them.
fn render_take_question(
    ws: &Workspace,
    id: &'static str,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    let Some(KeybindingQuestion::Take { id: asked, keys }) = &ws.keybindings.question else {
        return None;
    };
    if *asked != id {
        return None;
    }
    let users: Vec<&str> = shortcuts::users_of(&ws.settings.keybindings, keys, id)
        .iter()
        .map(|s| s.name)
        .collect();
    let shown: Vec<String> = keys.iter().map(|key| shortcuts::display(key)).collect();
    let text = format!(
        "{} is used by {}. Use it here instead?",
        shown.join(" / "),
        users.join(" and ")
    );
    Some(render_question(text.into(), "Replace", p, cx))
}

fn render_question(
    text: SharedString,
    confirm: &'static str,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    h_flex()
        .px_3()
        .py_2()
        .gap_2()
        .items_center()
        .bg(soft_tint(p.accent_primary, 0.12))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(solid(p.text_primary))
                .child(text),
        )
        .child(
            Button::new("keys-question-cancel")
                .with_size(Size::XSmall)
                .secondary()
                .label("Cancel")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.answer_keybinding_question(false, window, cx);
                })),
        )
        .child(
            Button::new("keys-question-confirm")
                .with_size(Size::XSmall)
                .primary()
                .label(confirm)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.answer_keybinding_question(true, window, cx);
                })),
        )
}
