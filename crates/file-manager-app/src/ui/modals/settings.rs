//! Settings card shell and category navigation.

use super::*;

pub(super) fn render_settings_card(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let active_category = ws.settings_category;
    let active_content = match active_category {
        SettingsCategory::Appearance => render_appearance_section(ws, p, cx).into_any_element(),
        SettingsCategory::Interface => render_interface_section(ws, p, cx).into_any_element(),
        SettingsCategory::Search => render_search_section(ws, p, cx).into_any_element(),
        SettingsCategory::Keybindings => render_keybindings_section(ws, p, cx).into_any_element(),
    };

    modal_card("settings-modal-card", 820., p, cx)
        .h(px(560.))
        // Header
        .child(
            h_flex()
                .w_full()
                .h(px(44.))
                .px_4()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .bg(solid(p.bg_elevated))
                .border_b_1()
                .border_color(solid(p.border_subtle))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(LucideIcon::Settings)
                                .small()
                                .text_color(solid(p.accent_primary)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(solid(p.text_primary))
                                .child("Settings"),
                        ),
                )
                .child(modal_close_button("settings-close", cx)),
        )
        // Two-column split body: left category rail + right scrollable section content
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                // Left Category Sidebar
                .child(
                    v_flex()
                        .id("settings-category-rail")
                        .w(px(214.))
                        .h_full()
                        .flex_shrink_0()
                        .p_2p5()
                        .gap_1()
                        .bg(solid(p.bg_base))
                        .border_r_1()
                        .border_color(solid(p.border_subtle))
                        .children(
                            SettingsCategory::ALL
                                .iter()
                                .copied()
                                .map(|cat| render_category_row(cat, active_category == cat, p, cx)),
                        ),
                )
                // Right Scrollable Settings Content Pane
                .child(
                    crate::ui::scroll_pane(
                        v_flex()
                            .id("settings-content-pane")
                            // Not overflow_y_scrollbar(): its wrapper tracks its own handle, and
                            // PageUp / PageDown scroll through `settings_scroll`.
                            .track_scroll(&ws.settings_scroll)
                            .overflow_y_scroll()
                            .p_4()
                            .gap_4()
                            .bg(solid(p.bg_surface))
                            .child(active_content),
                        &ws.settings_scroll,
                    )
                    .flex_1()
                    .min_w_0()
                    .h_full(),
                ),
        )
}

/// One entry of the left category rail.
fn render_category_row(
    cat: SettingsCategory,
    selected: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let (bg, border) = if selected {
        (
            soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 }),
            soft_tint(p.accent_primary, 0.35),
        )
    } else {
        (gpui_kit::transparent_black(), gpui_kit::transparent_black())
    };
    h_flex()
        .id(cat.id())
        .w_full()
        .h(px(36.))
        .px_2p5()
        .gap_2()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(bg)
        .border_1()
        .border_color(border)
        .hover(move |s| if selected { s } else { s.bg(solid(p.bg_hover)) })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_settings_category(cat, cx);
        }))
        .child(category_row_label(cat, selected, p))
}

/// The category's icon and name: accent icon and primary text when `selected`.
fn category_row_label(cat: SettingsCategory, selected: bool, p: Palette) -> impl IntoElement {
    let (icon_hex, text_hex) = if selected {
        (p.accent_primary, p.text_primary)
    } else {
        (p.text_secondary, p.text_secondary)
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(Icon::new(cat.icon()).xsmall().text_color(solid(icon_hex)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_medium()
                .text_color(solid(text_hex))
                .child(cat.label()),
        )
}
