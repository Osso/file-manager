//! Disk item deletion confirmation.

use super::*;

pub(super) fn render_trash_confirm_bar(
    confirm: DiskTrashConfirm,
    trashing: bool,
    p: Palette,
    unit: SizeUnit,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let kind_str = if confirm.is_dir { "folder" } else { "file" };
    let trash_dest = if cfg!(target_os = "windows") {
        "Recycle Bin"
    } else {
        "Trash"
    };
    let headline: SharedString = if confirm.permanent {
        format!(
            "Permanently delete {kind_str} \"{}\" ({})? This cannot be undone.",
            confirm.name,
            format_size(confirm.size_bytes, unit)
        )
        .into()
    } else {
        format!(
            "Move {kind_str} \"{}\" ({}) to {trash_dest}?",
            confirm.name,
            format_size(confirm.size_bytes, unit)
        )
        .into()
    };
    let path_str: SharedString = confirm.path.to_string_lossy().into_owned().into();
    let confirm_label: SharedString = if confirm.permanent {
        if trashing {
            "Deleting...".into()
        } else {
            "Delete Permanently".into()
        }
    } else if trashing {
        "Moving...".into()
    } else {
        format!("Move to {trash_dest}").into()
    };

    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(soft_tint(
            p.status_error,
            if confirm.permanent { 0.16 } else { 0.11 },
        ))
        .border_b_1()
        .border_color(soft_tint(
            p.status_error,
            if confirm.permanent { 0.45 } else { 0.32 },
        ))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(LucideIcon::TriangleAlert)
                        .small()
                        .text_color(solid(p.status_error)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .font_semibold()
                                .text_color(solid(p.text_primary))
                                .child(headline),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(solid(p.text_secondary))
                                .child(path_str),
                        ),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .gap_1p5()
                .items_center()
                .child(
                    Button::new("da-trash-cancel")
                        .with_size(Size::XSmall)
                        .ghost()
                        .disabled(trashing)
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_trash_disk_node(cx);
                        })),
                )
                .child(
                    Button::new("da-trash-confirm")
                        .with_size(Size::XSmall)
                        .danger()
                        .disabled(trashing)
                        .icon(IconName::Delete)
                        .label(confirm_label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_trash_disk_node(window, cx);
                        })),
                ),
        )
}
