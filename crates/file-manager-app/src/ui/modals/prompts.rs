//! Text input, open-with and deletion confirmation cards.

use super::*;

pub(super) fn render_text_prompt_card(
    title: &'static str,
    confirm_label: &'static str,
    kind: &TextPromptKind,
    input: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let subtitle = kind.subtitle();
    let masked = kind.is_masked();
    let mut input_el = Input::new(input).with_size(Size::Small).appearance(false);
    if masked {
        input_el = input_el.mask_toggle();
    }
    let reveal_input = input.clone();
    modal_card("prompt-modal-card", 420., p, cx)
        // Alt+V shows or hides a password: the eye button is not in the Tab order.
        .when(masked, |card| {
            card.on_key_down(move |ev: &gpui_kit::KeyDownEvent, window, cx| {
                let mods = ev.keystroke.modifiers;
                if ev.keystroke.key == "v" && mods.alt && !(mods.control || mods.shift) {
                    reveal_input.update(cx, |state, cx| state.toggle_masked(window, cx));
                    cx.stop_propagation();
                }
            })
        })
        .child(
            modal_title_bar(title, p.text_primary, p).child(modal_close_button("prompt-close", cx)),
        )
        .child(
            v_flex()
                .p_4()
                .gap_3()
                .when_some(subtitle, |el, text| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(solid(p.text_secondary))
                            .child(text),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .h(px(34.))
                        .px_2p5()
                        .rounded(cx.theme().radius_lg)
                        .bg(solid(p.bg_base))
                        .border_1()
                        .border_color(solid(p.border))
                        .child(full_hit_input("prompt-text-input", input, input_el)),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("prompt-cancel")
                                .with_size(Size::Small)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_modal(cx);
                                })),
                        )
                        .child(
                            Button::new("prompt-confirm")
                                .with_size(Size::Small)
                                .primary()
                                .label(confirm_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_text_prompt(window, cx);
                                })),
                        ),
                ),
        )
}

pub(super) fn render_open_with_card(
    path: &std::path::Path,
    apps: &[DesktopAppEntry],
    cursor: usize,
    scroll: &ScrollHandle,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let file_name: SharedString = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
        .into();

    modal_card("open-with-modal-card", 440., p, cx)
        .max_h(px(520.))
        .child(
            modal_title_bar("Open With", p.text_primary, p)
                .child(modal_close_button("open-with-close", cx)),
        )
        .child(
            div()
                .px_3p5()
                .py_2()
                .border_b_1()
                .border_color(solid(p.border_subtle))
                .text_xs()
                .truncate()
                .text_color(solid(p.text_secondary))
                .child(format!("Choose an application to open \"{file_name}\"")),
        )
        .child(
            crate::ui::scroll_pane(
                v_flex()
                    .id("open-with-app-list")
                    .track_scroll(scroll)
                    // Not overflow_y_scrollbar(): its wrapper tracks its own handle, which
                    // would ignore the tracked one and its scroll_to_item.
                    .overflow_y_scroll()
                    .p_2()
                    .gap_1()
                    .when(apps.is_empty(), |el| {
                        el.child(
                            div()
                                .p_4()
                                .text_xs()
                                .text_color(solid(p.text_muted))
                                .child("No installed .desktop applications found."),
                        )
                    })
                    .children(apps.iter().enumerate().map(|(i, app)| {
                        render_open_with_app_row(i, app, i == cursor, path, p, cx)
                    })),
                scroll,
            )
            .flex_1()
            .max_h(px(360.)),
        )
        .child(render_open_with_footer(path, p, cx))
}

/// One installed application; clicking it (or Enter on the highlighted one) opens `path` with
/// that app.
fn render_open_with_app_row(
    i: usize,
    app: &DesktopAppEntry,
    highlighted: bool,
    path: &std::path::Path,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let app_clone = app.clone();
    let target_path = path.to_path_buf();
    let id_str: SharedString = app.desktop_id.clone().into();
    picker_row(("open-with-app", i), highlighted, p, cx)
        .h(px(36.))
        .gap_2()
        .justify_between()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.launch_open_with_app(app_clone.clone(), target_path.clone(), cx);
        }))
        .child(open_with_app_label(app, p))
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(id_str),
        )
}

/// The app's icon (a terminal for terminal apps) and name.
fn open_with_app_label(app: &DesktopAppEntry, p: Palette) -> impl IntoElement {
    let icon = if app.terminal {
        LucideIcon::Terminal
    } else {
        LucideIcon::ExternalLink
    };
    let name: SharedString = app.name.clone().into();
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(Icon::new(icon).xsmall().text_color(solid(p.accent_primary)))
        .child(
            div()
                .truncate()
                .text_xs()
                .font_medium()
                .text_color(solid(p.text_primary))
                .child(name),
        )
}

/// "System Default" (the desktop's default app for `path`) and Cancel.
fn render_open_with_footer(
    path: &std::path::Path,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let path = path.to_path_buf();
    h_flex()
        .w_full()
        .px_3p5()
        .py_2p5()
        .justify_between()
        .items_center()
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .bg(solid(p.bg_elevated))
        .child(
            Button::new("open-with-default")
                .with_size(Size::Small)
                .secondary()
                .label("System Default")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_modal(cx);
                    this.open_item_local(path.clone());
                })),
        )
        .child(
            Button::new("open-with-cancel")
                .with_size(Size::Small)
                .label("Cancel")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_modal(cx);
                })),
        )
}

pub(super) fn render_replace_confirm_card(
    path: &std::path::Path,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let folder = path
        .parent()
        .map_or_else(String::new, |d| d.display().to_string());
    let summary: SharedString =
        format!("\"{name}\" already exists in \"{folder}\". Replace it?").into();
    modal_card("confirm-replace-card", 440., p, cx)
        .child(modal_title_bar("Replace File", p.status_warning, p))
        .child(
            v_flex()
                .p_4()
                .gap_4()
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_secondary))
                        .child(summary),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("confirm-replace-cancel")
                                .with_size(Size::Small)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_replace_prompt(window, cx);
                                })),
                        )
                        .child(
                            Button::new("confirm-replace-ok")
                                .with_size(Size::Small)
                                .danger()
                                .label("Replace")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_file_picker(cx);
                                })),
                        ),
                ),
        )
}

/// Quitting while `running` transfers go: cancel them (their `.part` files go) and quit,
/// or keep them running. `scope` names what ends: the application, or this window.
pub(super) fn render_quit_transfers_card(
    running: usize,
    scope: crate::ui::workspace::QuitScope,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let summary: SharedString = format!(
        "{} {} running. Cancel {} and quit? The partial copies will be removed.",
        file_manager_core::count_noun(running, "transfer"),
        if running == 1 { "is" } else { "are" },
        if running == 1 { "it" } else { "them" }
    )
    .into();

    modal_card("confirm-quit-card", 440., p, cx)
        .child(modal_title_bar("Transfers Running", p.status_warning, p))
        .child(
            v_flex()
                .p_4()
                .gap_4()
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_secondary))
                        .child(summary),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("confirm-quit-keep")
                                .with_size(Size::Small)
                                .label("Keep Running")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dismiss_quit_transfers_prompt(cx)
                                })),
                        )
                        .child(
                            Button::new("confirm-quit-ok")
                                .with_size(Size::Small)
                                .danger()
                                .label("Cancel Transfers and Quit")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.confirm_quit_transfers(scope, window, cx)
                                })),
                        ),
                ),
        )
}

/// Unmounting or ejecting while `count` jobs still use the drive: cancel them and go
/// on, or keep them (and the drive) as they are.
pub(super) fn render_unmount_jobs_card(
    mount_point: &std::path::Path,
    eject: bool,
    count: usize,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let action = if eject { "eject" } else { "unmount" };
    let summary: SharedString = format!(
        "{} {} {}. Cancel {} and {action}?",
        file_manager_core::count_noun(count, "job"),
        if count == 1 {
            "still uses"
        } else {
            "still use"
        },
        mount_point.display(),
        if count == 1 { "it" } else { "them" },
    )
    .into();
    let confirm_label = if eject {
        "Cancel Jobs and Eject".to_string()
    } else {
        "Cancel Jobs and Unmount".to_string()
    };

    modal_card("confirm-unmount-card", 440., p, cx)
        .child(modal_title_bar(
            if eject {
                "Eject Drive"
            } else {
                "Unmount Drive"
            },
            p.status_warning,
            p,
        ))
        .child(
            v_flex()
                .p_4()
                .gap_4()
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_secondary))
                        .child(summary),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("confirm-unmount-cancel")
                                .with_size(Size::Small)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))),
                        )
                        .child(
                            Button::new("confirm-unmount-ok")
                                .with_size(Size::Small)
                                .danger()
                                .label(confirm_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_unmount_jobs(window, cx)
                                })),
                        ),
                ),
        )
}

/// Asks before deleting `count` items, the first named `first`, permanently.
pub(super) fn render_delete_confirm_card(
    first: &str,
    count: usize,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let summary: SharedString = if count == 1 {
        format!("Permanently delete \"{first}\"? This cannot be undone.").into()
    } else {
        format!("Permanently delete {count} selected items? This cannot be undone.").into()
    };

    modal_card("confirm-del-card", 440., p, cx)
        .child(modal_title_bar("Delete Permanently", p.status_error, p))
        .child(
            v_flex()
                .p_4()
                .gap_4()
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_secondary))
                        .child(summary),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("confirm-del-cancel")
                                .with_size(Size::Small)
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_modal(cx);
                                })),
                        )
                        .child(
                            Button::new("confirm-del-ok")
                                .with_size(Size::Small)
                                .danger()
                                .label("Delete Forever")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.confirm_permanent_delete(cx)),
                                ),
                        ),
                ),
        )
}
