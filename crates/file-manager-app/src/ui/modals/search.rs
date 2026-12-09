//! Search and indexing options.

use super::*;
use gpui_kit::component::ActiveTheme as _;

pub(super) fn render_search_section(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    v_flex()
        .gap_2()
        .child(section_heading("SEARCH & INDEXING", p))
        .child(
            v_flex()
                .rounded(cx.theme().radius_lg)
                .bg(solid(p.bg_base))
                .border_1()
                .border_color(solid(p.border_subtle))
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
                        .child(choice_pill(
                            "set-folder-sizes",
                            if ws.settings.calculate_folder_sizes {
                                "Enabled"
                            } else {
                                "Disabled"
                            },
                            ws.settings.calculate_folder_sizes,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_calculate_folder_sizes(cx);
                            }), cx,
                        )),
                ),
        )
}
