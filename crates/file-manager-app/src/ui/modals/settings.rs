//! Settings: the shared panel of pages, over the whole window.

use gpui_widgets::{SettingsPage, SettingsPanel};

use super::*;

/// Drawn over the rest of the window rather than in its place, so that the sidebar's width and
/// every scroll position are as they were when Settings close.
pub(super) fn render_settings(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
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
        .done("Done", cx.listener(|this, _, _, cx| this.close_modal(cx)))
        .track_scroll(scroll)
        .child(content);
    div()
        .id("settings")
        .absolute()
        .inset_0()
        .bg(p.window_bg())
        .occlude()
        .child(crate::ui::scroll_pane(div().id("settings-panel").child(panel), scroll).size_full())
}

/// The list of pages, with `picked` on show.
fn settings_panel(
    picked: SettingsCategory,
    cx: &mut Context<Workspace>,
) -> SettingsPanel<SettingsCategory> {
    let workspace = cx.entity();
    let pages = SettingsCategory::ALL
        .iter()
        .map(|category| SettingsPage::new(*category, category.label(), category.icon()));
    SettingsPanel::new(pages.collect(), picked, move |category, _, cx| {
        workspace.update(cx, |this, cx| this.set_settings_category(category, cx));
    })
}
