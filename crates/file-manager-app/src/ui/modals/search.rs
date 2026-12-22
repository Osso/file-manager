//! Search and indexing options.

use super::*;

pub(super) fn render_search_section(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let wp = gpui_widgets::Palette::of(cx);
    v_flex()
        .gap_2()
        .child(section_heading("SEARCH & INDEXING", p))
        .child(
            v_flex()
                .plate(&wp)
                .rounded(cx.theme().radius_lg)
                .overflow_hidden()
                .child(
                    h_flex()
                        .p_3()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(setting_label(
                            "Calculate Folder Sizes",
                            "Resolve recursive folder byte totals in Details view via multi-threaded background walk.",
                            p,
                        ))
                        .child(setting_switch(
                            "set-folder-sizes",
                            ws.settings.calculate_folder_sizes,
                            "Calculate Folder Sizes",
                            |this, _, _, cx| this.toggle_calculate_folder_sizes(cx),
                            cx,
                        )),
                ),
        )
}
