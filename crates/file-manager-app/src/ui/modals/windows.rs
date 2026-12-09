//! Windows Explorer integration options.

use super::*;
use gpui_kit::component::ActiveTheme as _;

pub(super) fn render_windows_section(
    ws: &Workspace,
    p: Palette,
    is_windows: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let status = &ws.default_explorer_status;
    let (status_label, status_hex): (&'static str, u32) = match status {
        DefaultExplorerStatus::Enabled => ("Active", p.status_success),
        DefaultExplorerStatus::OutdatedPath(_) => ("Needs Update", p.status_warning),
        DefaultExplorerStatus::Disabled => ("Windows Default", p.text_secondary),
        DefaultExplorerStatus::UnsupportedPlatform => ("Windows Only", p.text_muted),
    };

    let is_enabled = matches!(status, DefaultExplorerStatus::Enabled);

    v_flex()
        .gap_2()
        .child(section_heading("WINDOWS INTEGRATION", p))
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
                        .border_b_1()
                        .border_color(solid(p.border_subtle))
                        .child(setting_label(
                            "Set File Manager as Default File Manager",
                            "Registers per-user HKCU folder handlers (no UAC). Keeps taskbar, desktop, and Control Panel untouched.",
                            p,
                        ))
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(cx.theme().radius)
                                        .bg(soft_tint(status_hex, 0.14))
                                        .text_size(px(13.))
                                        .font_medium()
                                        .text_color(solid(status_hex))
                                        .child(status_label),
                                )
                                .when(is_windows && !is_enabled, |el| {
                                    el.child(
                                        Button::new("win-enable-default")
                                            .with_size(Size::XSmall)
                                            .primary()
                                            .label("Enable")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.enable_default_file_manager(cx);
                                            })),
                                    )
                                })
                                .when(is_windows && is_enabled, |el| {
                                    el.child(
                                        Button::new("win-restore-default")
                                            .with_size(Size::XSmall)
                                            .danger()
                                            .label("Restore Windows Explorer")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.restore_default_file_manager(cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .when(is_windows, |el| {
                    let daemon_running = file_manager_platform::is_win_e_daemon_running();
                    el.child(
                        h_flex()
                            .p_3()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .border_b_1()
                            .border_color(solid(p.border_subtle))
                            .child(setting_label(
                                "Intercept Win+E Shortcut",
                                "Opens File Manager on Win+E across all Windows 10 & Windows 11 versions (including 26H2) via HKCU Shell routing and a tiny background shortcut listener (no reboot or UAC).",
                                p,
                            ))
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2()
                                    .when(daemon_running, |row| {
                                        row.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(cx.theme().radius)
                                                .bg(soft_tint(p.status_success, 0.14))
                                                .text_size(px(13.))
                                                .font_medium()
                                                .text_color(solid(p.status_success))
                                                .child("Active"),
                                        )
                                    })
                                    .child(choice_pill(
                                        "win-e-toggle",
                                        if ws.settings.intercept_win_e {
                                            "Enabled"
                                        } else {
                                            "Disabled"
                                        },
                                        ws.settings.intercept_win_e,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_intercept_win_e(cx);
                                        }), cx,
                                    )),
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
                                "Native Windows Context Menu by Default",
                                "Swaps Right-click and Shift + Right-click on local files and folders: Right-click opens the native Windows Shell menu directly, and Shift + Right-click opens File Manager's menu.",
                                p,
                            ))
                            .child(choice_pill(
                                "win-native-ctx-toggle",
                                if ws.settings.native_context_menu_default {
                                    "Enabled"
                                } else {
                                    "Disabled"
                                },
                                ws.settings.native_context_menu_default,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_native_context_menu_default(cx);
                                }), cx,
                            )),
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
                                "Instant Launch (Keep Running in System Tray)",
                                "Closing the last window hides File Manager in the System Tray (0% idle CPU/GPU) so Win+E and relaunches open instantaneously (~15 ms). Right-click the tray icon or press Ctrl+Q to exit.",
                                p,
                            ))
                            .child(choice_pill(
                                "win-bg-prewarm-toggle",
                                if ws.settings.keep_running_in_background {
                                    "Enabled"
                                } else {
                                    "Disabled"
                                },
                                ws.settings.keep_running_in_background,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_keep_running_in_background(cx);
                                }), cx,
                            )),
                    )
                    .child(
                        h_flex()
                            .p_3()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(setting_label(
                                "Pre-warm File Manager at Windows Sign-in",
                                "Starts File Manager silently hidden in the System Tray when you sign in to Windows so even your very first Win+E opens instantly.",
                                p,
                            ))
                            .child(choice_pill(
                                "win-startup-prewarm-toggle",
                                if ws.settings.start_minimized_with_windows {
                                    "Enabled"
                                } else {
                                    "Disabled"
                                },
                                ws.settings.start_minimized_with_windows,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.toggle_start_minimized_with_windows(window, cx);
                                }), cx,
                            )),
                    )
                }),
        )
}
