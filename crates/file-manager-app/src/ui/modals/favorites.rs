//! Favorites modal card: pinned folders and their jump keys.

use super::*;

pub(super) fn render_favorites_card(
    ws: &Workspace,
    cursor: usize,
    scroll: &ScrollHandle,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let favorites: Vec<(Option<char>, PathBuf)> = ws
        .settings
        .pinned_folders
        .iter()
        .map(|path| (ws.settings.favorite_key(path), path.clone()))
        .collect();
    let is_empty = favorites.is_empty();
    let rows: Vec<_> = favorites
        .into_iter()
        .enumerate()
        .map(|(i, (key, path))| render_favorite_row(i, key, path, i == cursor, p, cx))
        .collect();

    modal_card("favorites-modal-card", 520., p, cx)
        .max_h(px(520.))
        .child(
            modal_title_bar("Favorites", p.text_primary, p).child(
                div()
                    .text_xs()
                    .text_color(solid(p.text_muted))
                    .child("Key or \u{2191}\u{2193} Enter to jump \u{b7} Del unpin \u{b7} Alt+\u{2191}\u{2193} move \u{b7} Esc"),
            ),
        )
        .child(
            crate::ui::scroll_pane(v_flex()
                .id("favorites-list")
                .track_scroll(scroll)
                // Not overflow_y_scrollbar(): its wrapper tracks its own handle, which would
                // ignore the tracked one and its scroll_to_item.
                .overflow_y_scroll()
                .p_2()
                .gap_0p5()
                .when(is_empty, |el| {
                    el.child(
                        div()
                            .p_4()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child("No favorites yet. Pin a folder to add it here."),
                    )
                })
                .children(rows),
                scroll)
                .flex_1()
                .max_h(px(460.)),
        )
}

fn render_favorite_row(
    index: usize,
    key: Option<char>,
    path: PathBuf,
    highlighted: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let name = favorite_name(&path);
    let full_path: SharedString = path.display().to_string().into();
    let key_label: SharedString = key.map(String::from).unwrap_or_default().into();
    picker_row(("favorite-row", index), highlighted, p, cx)
        .h(px(34.))
        .gap_3()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_favorite(path.clone(), window, cx);
        }))
        .child(favorite_key_badge(key_label, p, cx))
        .child(
            div()
                .w(px(150.))
                .truncate()
                .text_sm()
                .font_medium()
                .text_color(solid(p.text_primary))
                .child(name),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child(crate::ui::single_line_name(full_path)),
        )
}

/// The folder's name, or its whole path when it has none (`/`).
pub(super) fn favorite_name(path: &std::path::Path) -> SharedString {
    let name = path.file_name().unwrap_or(path.as_os_str());
    crate::ui::single_line_name(name.to_string_lossy().into_owned().into())
}

/// The favorite's key in a small box.
fn favorite_key_badge(key_label: SharedString, p: Palette, cx: &gpui_kit::App) -> impl IntoElement {
    div()
        .w(px(22.))
        .h(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(solid(p.bg_elevated))
        .border_1()
        .border_color(solid(p.border))
        .text_xs()
        .font_semibold()
        .text_color(solid(p.accent_primary))
        .child(key_label)
}
