//! Settings: a title bar over the shared panel of pages.

use gpui_widgets::{SettingsPage, SettingsPanel};

use super::*;

const WIDTH: f32 = 820.;

pub(super) fn render_settings_card(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let content = match ws.settings_category {
        SettingsCategory::Appearance => render_appearance_section(ws, p, cx).into_any_element(),
        SettingsCategory::Interface => render_interface_section(ws, p, cx).into_any_element(),
        SettingsCategory::Search => render_search_section(ws, p, cx).into_any_element(),
        SettingsCategory::Keybindings => {
            div().children(ws.shortcuts_page.clone()).into_any_element()
        }
    };
    let scroll = ws.settings_scroll();
    let panel = settings_panel(ws.settings_category, cx)
        .track_scroll(scroll)
        .child(content);
    modal_card("settings-modal-card", WIDTH, cx)
        .h(px(560.))
        .child(settings_title_bar(p, cx))
        .child(
            crate::ui::scroll_pane(div().id("settings-panel").child(panel), scroll)
                .flex_1()
                .min_h_0(),
        )
}

/// The list of pages, with `picked` on show.
fn settings_panel(
    picked: SettingsCategory,
    cx: &mut Context<Workspace>,
) -> SettingsPanel<SettingsCategory> {
    let workspace = cx.entity();
    let pages = SettingsCategory::ALL.iter().map(|category| {
        SettingsPage::new(*category, category.label()).icon(Icon::new(category.icon()).small())
    });
    SettingsPanel::new(pages.collect(), picked, move |category, _, cx| {
        workspace.update(cx, |this, cx| this.set_settings_category(category, cx));
    })
    .width(px(WIDTH))
}

fn settings_title_bar(p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    modal_title_bar("Settings", p.text_primary, p)
        .flex_shrink_0()
        .child(modal_close_button("settings-close", cx))
}
