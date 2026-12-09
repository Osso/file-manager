//! Search and indexing options.

use super::*;
use gpui_kit::component::ActiveTheme as _;

pub(super) fn render_search_section(
    ws: &Workspace,
    p: Palette,
    is_windows: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let svc_state = ws.service_install_state;
    let svc_busy = ws.service_busy;
    let (svc_badge_label, svc_badge_hex): (SharedString, u32) = match svc_state {
        IndexServiceInstallState::Running => {
            if let Some(live) = &ws.service_live_status {
                if live.indexing {
                    ("Indexing MFT...".into(), p.status_info)
                } else if live.total_entries > 0 {
                    (
                        format!("Active ({} items)", live.total_entries).into(),
                        p.status_success,
                    )
                } else {
                    ("Active".into(), p.status_success)
                }
            } else {
                ("Active".into(), p.status_success)
            }
        }
        IndexServiceInstallState::Stopped => ("Stopped".into(), p.status_warning),
        IndexServiceInstallState::NotInstalled => ("Not Installed".into(), p.text_secondary),
        IndexServiceInstallState::Unavailable => ("Windows Only".into(), p.text_muted),
    };
    let svc_supported = svc_state != IndexServiceInstallState::Unavailable;
    let svc_running = svc_state == IndexServiceInstallState::Running;
    let svc_stopped = svc_state == IndexServiceInstallState::Stopped;
    let svc_not_installed = svc_state == IndexServiceInstallState::NotInstalled;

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
                .when(is_windows, |el| {
                    el.child(
                        h_flex()
                            .p_3()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .border_b_1()
                            .border_color(solid(p.border_subtle))
                            .child(setting_label(
                                "NTFS MFT + USN Index Service",
                                "Read-only background service for <10 ms global search (Ctrl+K) and instant folder sizes without UAC.",
                                p,
                            ))
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(cx.theme().radius)
                                            .bg(soft_tint(svc_badge_hex, 0.14))
                                            .text_size(px(13.))
                                            .font_medium()
                                            .text_color(solid(svc_badge_hex))
                                            .child(svc_badge_label),
                                    )
                                    .when(svc_supported && svc_not_installed, |el| {
                                        el.child(
                                            Button::new("svc-install")
                                                .with_size(Size::XSmall)
                                                .primary()
                                                .disabled(svc_busy)
                                                .label("Install & Start")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.install_mft_service(cx);
                                                })),
                                        )
                                    })
                                    .when(svc_supported && svc_stopped, |el| {
                                        el.child(
                                            Button::new("svc-start")
                                                .with_size(Size::XSmall)
                                                .primary()
                                                .disabled(svc_busy)
                                                .label("Start")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.start_mft_service(cx);
                                                })),
                                        )
                                    })
                                    .when(svc_supported && svc_running, |el| {
                                        el.child(
                                            Button::new("svc-rebuild")
                                                .with_size(Size::XSmall)
                                                .disabled(svc_busy)
                                                .label("Rebuild")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.rebuild_mft_index(cx);
                                                })),
                                        )
                                        .child(
                                            Button::new("svc-uninstall")
                                                .with_size(Size::XSmall)
                                                .danger()
                                                .disabled(svc_busy)
                                                .label("Uninstall")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.uninstall_mft_service(cx);
                                                })),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .p_3()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .border_b_1()
                            .border_color(solid(p.border_subtle))
                            .child(setting_label(
                                "Use MFT Index Service",
                                "Prefer the background NTFS index service over multi-threaded fallback walk when available.",
                                p,
                            ))
                            .child(choice_pill(
                                "set-use-mft",
                                if ws.settings.use_mft_service {
                                    "Enabled"
                                } else {
                                    "Disabled"
                                },
                                ws.settings.use_mft_service,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_use_mft_service(cx);
                                }), cx,
                            )),
                    )
                })
                .child(
                    h_flex()
                        .p_3()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(setting_label(
                            "Calculate Folder Sizes",
                            if is_windows {
                                "Resolve recursive folder byte totals in Details view (instant via MFT Service or background walk)."
                            } else {
                                "Resolve recursive folder byte totals in Details view via multi-threaded background walk."
                            },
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
