//! Favorites modal card: pinned folders and their jump keys.

use super::*;
use gpui_kit::component::ActiveTheme as _;

pub(super) fn render_favorites_card(
    ws: &Workspace,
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
        .map(|(i, (key, path))| render_favorite_row(i, key, path, p, cx))
        .collect();

    v_flex()
        .id("favorites-modal-card")
        .w(px(520.))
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
                        .child("Favorites"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(solid(p.text_muted))
                        .child("Press a key to jump \u{b7} Esc to close"),
                ),
        )
        .child(
            v_flex()
                .id("favorites-list")
                .flex_1()
                .max_h(px(460.))
                .overflow_y_scrollbar()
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
        )
}

fn render_favorite_row(
    index: usize,
    key: Option<char>,
    path: PathBuf,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let name: SharedString = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
        .into();
    let full_path: SharedString = path.display().to_string().into();
    let key_label: SharedString = key.map(String::from).unwrap_or_default().into();
    h_flex()
        .id(("favorite-row", index))
        .w_full()
        .h(px(34.))
        .px_2p5()
        .gap_3()
        .items_center()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .hover(move |s| s.bg(solid(p.bg_hover)))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_favorite(path.clone(), window, cx);
        }))
        .child(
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
                .child(key_label),
        )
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
                .child(full_path),
        )
}
