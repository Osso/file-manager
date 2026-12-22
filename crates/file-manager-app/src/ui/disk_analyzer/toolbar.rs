//! Scan target selection and progress.

use super::*;

pub(super) fn render_target_toolbar(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let da = &ws.disk_analyzer;
    let is_all_drives = matches!(da.target, Some(DiskScanTarget::AllFixedDrives));
    let is_custom_folder = matches!(da.target, Some(DiskScanTarget::Folder(_)));
    let custom_folder_label: Option<SharedString> = match &da.target {
        Some(DiskScanTarget::Folder(path)) => Some(path.to_string_lossy().into_owned().into()),
        _ => None,
    };
    let has_target = da.target.is_some();
    let scanning = da.scanning;

    h_flex()
        .w_full()
        .h(gpui_widgets::dp(42.))
        .px_2p5()
        .gap_2()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(p.chrome_bg())
        .border_b_1()
        .border_color(p.border_cut())
        .child(
            h_flex()
                .id("da-targets-strip")
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .overflow_x_scroll()
                .child(target_chip(
                    "da-target-all",
                    "All Drives",
                    LucideIcon::Monitor,
                    is_all_drives,
                    cx.listener(|this, _, _, cx| {
                        this.start_disk_scan(DiskScanTarget::AllFixedDrives, cx);
                    }),
                ))
                .children(ws.volumes.iter().enumerate().map(|(idx, vol)| {
                    let selected = da
                        .target
                        .as_ref()
                        .is_some_and(|t| t.is_same_volume(&vol.root_path));
                    let vol_clone = vol.clone();
                    let label: SharedString = if vol.label.is_empty() {
                        vol.short_name.clone().into()
                    } else {
                        format!("{} ({})", vol.label, vol.short_name).into()
                    };
                    target_chip(
                        ("da-target-vol", idx),
                        label,
                        LucideIcon::HardDrive,
                        selected,
                        cx.listener(move |this, _, _, cx| {
                            this.start_disk_scan(DiskScanTarget::Volume(vol_clone.clone()), cx);
                        }),
                    )
                }))
                .child(target_chip(
                    "da-target-folder",
                    "Folder...",
                    LucideIcon::FolderOpen,
                    is_custom_folder,
                    cx.listener(|this, _, _, cx| {
                        this.pick_disk_analyzer_folder(cx);
                    }),
                ))
                .when_some(custom_folder_label, |el, folder_text| {
                    el.child(
                        div()
                            .max_w(px(260.))
                            .truncate()
                            .px_1p5()
                            .text_xs()
                            .text_color(solid(p.text_muted))
                            .child(crate::ui::single_line_name(folder_text)),
                    )
                }),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .when(da.tree.is_some() && da.out_of_date, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(solid(p.status_warning))
                            .child("Out of date"),
                    )
                })
                .child(if scanning {
                    Button::new("da-cancel-scan")
                        .xsmall()
                        .danger()
                        .icon(Icon::new(LucideIcon::X).xsmall())
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_disk_scan(cx);
                        }))
                        .into_any_element()
                } else {
                    Button::new("da-rescan-btn")
                        .xsmall()
                        .primary()
                        .disabled(!has_target)
                        .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                        .label("Rescan")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.rescan_disk_analyzer(cx);
                        }))
                        .into_any_element()
                }),
        )
}

fn target_chip(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    icon: LucideIcon,
    active: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    Button::new(id)
        .xsmall()
        .h(gpui_widgets::dp(26.))
        .when(!active, |button| button.ghost())
        .selected(active)
        .icon(Icon::new(icon).xsmall())
        .label(label)
        .on_click(on_click)
}

pub(super) fn render_scan_progress_bar(
    ws: &Workspace,
    p: Palette,
    unit: SizeUnit,
) -> impl IntoElement {
    let prog = ws.disk_analyzer.progress.as_ref();
    let stats_line: SharedString = if let Some(pr) = prog {
        format!(
            "{}  •  {}  •  {}  •  {:.1}s",
            count_noun(pr.files_scanned as usize, "file"),
            count_noun(pr.dirs_scanned as usize, "folder"),
            format_size(pr.bytes_scanned, unit),
            pr.elapsed_ms as f64 / 1000.0
        )
        .into()
    } else {
        "Preparing scan...".into()
    };
    let current_path: SharedString = prog
        .map(|pr| pr.current_path.clone())
        .unwrap_or_default()
        .into();

    h_flex()
        .w_full()
        .h(px(30.))
        .px_3()
        .gap_2p5()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(soft_tint(p.accent_primary, 0.10))
        .border_b_1()
        .border_color(soft_tint(p.accent_primary, 0.28))
        .child(
            h_flex().flex_shrink_0().items_center().gap_2().child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(solid(p.text_primary))
                    .child(stats_line),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(crate::ui::single_line_name(current_path)),
        )
}
