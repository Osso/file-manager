//! Settings card shell and category navigation.

use super::*;
use gpui_kit::component::ActiveTheme as _;

pub(super) fn render_settings_card(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let active_category = ws.settings_category;
    let status = &ws.default_explorer_status;
    let is_windows = !matches!(status, DefaultExplorerStatus::UnsupportedPlatform);

    let appearance_section = render_appearance_section(ws, p, is_windows, cx);
    let interface_section = render_interface_section(ws, p, is_windows, cx);
    let search_section = render_search_section(ws, p, is_windows, cx);
    let windows_section = render_windows_section(ws, p, is_windows, cx);

    let active_content = match active_category {
        SettingsCategory::Appearance => appearance_section.into_any_element(),
        SettingsCategory::Interface => interface_section.into_any_element(),
        SettingsCategory::Search => search_section.into_any_element(),
        SettingsCategory::Windows => windows_section.into_any_element(),
    };

    v_flex()
        .id("settings-modal-card")
        .w(px(820.))
        .h(px(560.))
        .bg(solid(p.bg_surface))
        .border_1()
        .border_color(solid(p.border))
        .rounded(cx.theme().radius_lg)
        .overflow_hidden()
        .occlude()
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
                .child(
                    Button::new("settings-close")
                        .with_size(Size::XSmall)
                        .ghost()
                        .icon(LucideIcon::X)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_modal(cx);
                        })),
                ),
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
                        .children(SettingsCategory::ALL.iter().copied().map(|cat| {
                            let selected = active_category == cat;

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
                                .bg(if selected {
                                    soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .border_1()
                                .border_color(if selected {
                                    soft_tint(p.accent_primary, 0.35)
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .hover(move |s| if selected { s } else { s.bg(solid(p.bg_hover)) })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_settings_category(cat, cx);
                                }))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_2()
                                        .items_center()
                                        .child(Icon::new(cat.icon()).xsmall().text_color(
                                            if selected {
                                                solid(p.accent_primary)
                                            } else {
                                                solid(p.text_secondary)
                                            },
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(if selected {
                                                    solid(p.text_primary)
                                                } else {
                                                    solid(p.text_secondary)
                                                })
                                                .child(cat.label()),
                                        ),
                                )
                        })),
                )
                // Right Scrollable Settings Content Pane
                .child(
                    v_flex()
                        .id("settings-content-pane")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scrollbar()
                        .p_4()
                        .gap_4()
                        .bg(solid(p.bg_surface))
                        .child(active_content),
                ),
        )
}
