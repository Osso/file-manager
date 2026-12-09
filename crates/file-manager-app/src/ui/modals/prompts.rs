//! Text input, open-with and deletion confirmation cards.

use super::*;
use gpui_kit::component::ActiveTheme as _;

pub(super) fn render_text_prompt_card(
    title: &'static str,
    confirm_label: &'static str,
    subtitle: Option<String>,
    masked: bool,
    input: &Entity<InputState>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let mut input_el = Input::new(input).with_size(Size::Small).appearance(false);
    if masked {
        input_el = input_el.mask_toggle();
    }
    v_flex()
        .id("prompt-modal-card")
        .w(px(420.))
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(p.border))
        .rounded(cx.theme().radius_lg)
        .overflow_hidden()
        .occlude()
        .child(
            h_flex()
                .w_full()
                .h(px(40.))
                .px_3p5()
                .items_center()
                .justify_between()
                .bg(solid(p.bg_elevated))
                .border_b_1()
                .border_color(solid(p.border_subtle))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(solid(p.text_primary))
                        .child(title),
                )
                .child(
                    Button::new("prompt-close")
                        .with_size(Size::XSmall)
                        .ghost()
                        .icon(LucideIcon::X)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_modal(cx);
                        })),
                ),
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
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let file_name: SharedString = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
        .into();
    let fallback_path = path.to_path_buf();

    v_flex()
        .id("open-with-modal-card")
        .w(px(440.))
        .max_h(px(520.))
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(p.border))
        .rounded(cx.theme().radius_lg)
        .overflow_hidden()
        .occlude()
        .child(
            h_flex()
                .w_full()
                .h(px(40.))
                .px_3p5()
                .items_center()
                .justify_between()
                .bg(solid(p.bg_elevated))
                .border_b_1()
                .border_color(solid(p.border_subtle))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(solid(p.text_primary))
                        .child("Open With"),
                )
                .child(
                    Button::new("open-with-close")
                        .with_size(Size::XSmall)
                        .ghost()
                        .icon(LucideIcon::X)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_modal(cx);
                        })),
                ),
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
            v_flex()
                .id("open-with-app-list")
                .flex_1()
                .max_h(px(360.))
                .overflow_y_scrollbar()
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
                    let app_clone = app.clone();
                    let target_path = path.to_path_buf();
                    let name: SharedString = app.name.clone().into();
                    let id_str: SharedString = app.desktop_id.clone().into();
                    h_flex()
                        .id(("open-with-app", i))
                        .w_full()
                        .h(px(36.))
                        .px_2p5()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .rounded(cx.theme().radius)
                        .cursor_pointer()
                        .hover(move |s| s.bg(solid(p.bg_hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.launch_open_with_app(
                                app_clone.clone(),
                                target_path.clone(),
                                window,
                                cx,
                            );
                        }))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(
                                    Icon::new(if app.terminal {
                                        LucideIcon::Terminal
                                    } else {
                                        LucideIcon::ExternalLink
                                    })
                                    .xsmall()
                                    .text_color(solid(p.accent_primary)),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(solid(p.text_primary))
                                        .child(name),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(solid(p.text_muted))
                                .child(id_str),
                        )
                })),
        )
        .child(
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
                            this.open_item_local(fallback_path.clone());
                        })),
                )
                .child(
                    Button::new("open-with-cancel")
                        .with_size(Size::Small)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_modal(cx);
                        })),
                ),
        )
}

pub(super) fn render_delete_confirm_card(
    paths: &[PathBuf],
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let summary: SharedString = if paths.len() == 1 {
        format!(
            "Permanently delete \"{}\"? This cannot be undone.",
            paths[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| paths[0].display().to_string())
        )
        .into()
    } else {
        format!(
            "Permanently delete {} selected items? This cannot be undone.",
            paths.len()
        )
        .into()
    };

    v_flex()
        .id("confirm-del-card")
        .w(px(440.))
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(p.border))
        .rounded(cx.theme().radius_lg)
        .overflow_hidden()
        .occlude()
        .child(
            h_flex()
                .w_full()
                .h(px(40.))
                .px_3p5()
                .items_center()
                .justify_between()
                .bg(solid(p.bg_elevated))
                .border_b_1()
                .border_color(solid(p.border_subtle))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(solid(p.status_error))
                        .child("Delete Permanently"),
                ),
        )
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
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_permanent_delete(window, cx);
                                })),
                        ),
                ),
        )
}
