use crate::ui::modals::{modal_backdrop, modal_card};
use file_manager_core::SizeUnit;
use file_manager_ops::{ConflictPrompt, ConflictResolution, TransferSnapshot, TransferStatus};
use gpui_kit::{
    Context, Div, MouseButton, MouseDownEvent, SharedString, Stateful,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div,
    prelude::*,
    px, relative,
};

use crate::theme::{Palette, format_size, format_timestamp, soft_tint, solid};
use crate::ui::workspace::{TransferJobState, Workspace};
use gpui_kit::component::ActiveTheme as _;

/// Renders the bottom-right floating Transfer Queue drawer showing active and recent copy/move jobs.
pub fn render_transfer_drawer(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let has_finished = ws.transfers.iter().any(|t| t.snapshot.status.is_terminal());
    let cursor = ws.transfer_cursor();

    modal_card("transfer-queue-drawer", 380., p, cx)
        .absolute()
        .right(px(16.))
        .bottom(px(34.))
        .child(render_drawer_header(cursor.is_some(), has_finished, p, cx))
        .children(ws.transfers.iter().enumerate().map(|(idx, job)| {
            render_transfer_row(idx, job, unit, p, cx).when(cursor == Some(idx), |row| {
                row.bg(soft_tint(p.accent_primary, 0.12))
            })
        }))
}

/// "TRANSFERS", the keys while a job has the keyboard cursor, and "Clear finished".
fn render_drawer_header(
    has_cursor: bool,
    has_finished: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(36.))
        .px_3()
        .items_center()
        .justify_between()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .text_size(px(13.))
                .font_semibold()
                .text_color(solid(p.text_secondary))
                .child("TRANSFERS"),
        )
        .when(has_cursor, |el| {
            el.child(
                div()
                    .flex_1()
                    .px_2()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(solid(p.text_muted))
                    .child("↑↓ · P pause · Del cancel · Esc"),
            )
        })
        .when(has_finished, |el| {
            el.child(render_clear_finished_button(p, cx))
        })
}

fn render_clear_finished_button(p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    gpui_kit::base::Button::new("xfer-clear-done")
        // Button sets a line height of 1; keep the text default.
        .line_height(gpui_kit::phi())
        .px_1p5()
        .py_0p5()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(solid(p.text_muted))
        .hover(move |s| s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary)))
        .focus_visible(move |s| s.bg(solid(p.bg_hover)).text_color(solid(p.text_primary)))
        .on_click(cx.listener(|this, _, _, cx| {
            this.clear_finished_transfers(cx);
        }))
        .child("Clear finished")
}

/// Status text and progress-bar color for one transfer.
fn transfer_status_line(
    snap: &TransferSnapshot,
    unit: SizeUnit,
    p: Palette,
) -> (SharedString, u32) {
    match &snap.status {
        TransferStatus::Queued => ("Queued...".into(), p.text_muted),
        TransferStatus::Running => {
            let speed = if snap.speed_bytes_per_sec > 1.0 {
                format!(
                    " • {}/s",
                    format_size(snap.speed_bytes_per_sec as u64, unit)
                )
            } else {
                String::new()
            };
            (
                format!(
                    "{}/{} items ({:.0}%){speed}",
                    snap.files_done,
                    snap.files_total.max(1),
                    snap.fraction() * 100.0
                )
                .into(),
                p.accent_primary,
            )
        }
        TransferStatus::Paused => ("Paused".into(), p.status_warning),
        TransferStatus::WaitingConflict => {
            ("Waiting for conflict decision...".into(), p.status_warning)
        }
        TransferStatus::Completed => ("Completed".into(), p.status_success),
        TransferStatus::Cancelled => ("Cancelled".into(), p.text_muted),
        TransferStatus::Failed(err) => (err.clone().into(), p.status_error),
    }
}

/// One job: title, pause/cancel (or dismiss when finished), progress bar, status and current item.
fn render_transfer_row(
    idx: usize,
    job: &TransferJobState,
    unit: SizeUnit,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let snap = &job.snapshot;
    let (status_text, bar_hex) = transfer_status_line(snap, unit, p);
    v_flex()
        .id(("xfer-item", idx))
        .w_full()
        .p_2p5()
        .gap_1p5()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(render_job_title(idx, snap, p, cx))
        .child(
            div()
                .w_full()
                .h(px(4.))
                .rounded(px(2.))
                .bg(solid(p.bg_base))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(snap.fraction()))
                        .bg(solid(bar_hex)),
                ),
        )
        .child(render_job_status(snap, status_text, p))
}

/// The job's title and its buttons.
fn render_job_title(
    idx: usize,
    snap: &TransferSnapshot,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let title: SharedString = snap.title.clone().into();
    h_flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_medium()
                .text_color(solid(p.text_primary))
                .child(title),
        )
        .child(render_job_buttons(idx, snap, cx))
}

/// Pause or Resume and Cancel while the job runs; Dismiss once it has ended.
fn render_job_buttons(
    idx: usize,
    snap: &TransferSnapshot,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let job_id = snap.job_id;
    let is_terminal = snap.status.is_terminal();
    h_flex()
        .flex_shrink_0()
        .gap_0p5()
        .when(!is_terminal && snap.kind.pausable(), |el| {
            el.child(render_pause_button(idx, snap, cx))
        })
        .when(!is_terminal, |el| {
            el.child(
                job_button(("xfer-cancel", idx), "Cancel")
                    .on_click(cx.listener(move |this, _, _, cx| this.cancel_transfer(job_id, cx))),
            )
        })
        .when(is_terminal, |el| {
            el.child(
                job_button(("xfer-dismiss", idx), "Dismiss")
                    .on_click(cx.listener(move |this, _, _, cx| this.dismiss_transfer(job_id, cx))),
            )
        })
}

/// Pause, or Resume while paused.
fn render_pause_button(
    idx: usize,
    snap: &TransferSnapshot,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let job_id = snap.job_id;
    let (icon, tooltip) = if matches!(snap.status, TransferStatus::Paused) {
        (LucideIcon::Play, "Resume")
    } else {
        (LucideIcon::Pause, "Pause")
    };
    Button::new(("xfer-pause", idx))
        .with_size(Size::XSmall)
        .ghost()
        .icon(icon)
        .tooltip(tooltip)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_pause_transfer(job_id, cx);
        }))
}

/// A small ghost × button with `tooltip`.
fn job_button(id: (&'static str, usize), tooltip: &'static str) -> Button {
    Button::new(id)
        .with_size(Size::XSmall)
        .ghost()
        .icon(LucideIcon::X)
        .tooltip(tooltip)
}

/// The status line, and the item being copied while the job runs; a finished job whose
/// permission bits a drive refused also gets a warning line under the status.
fn render_job_status(
    snap: &TransferSnapshot,
    status_text: SharedString,
    p: Palette,
) -> impl IntoElement {
    let warning: SharedString = snap
        .permissions_not_kept_summary()
        .unwrap_or_default()
        .into();
    v_flex()
        .gap_1()
        .child(render_status_row(snap, status_text, p))
        .when(!warning.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(12.))
                    .text_color(solid(p.status_warning))
                    .child(warning),
            )
        })
}

/// The status text and, while the job runs, the item being copied beside it.
fn render_status_row(
    snap: &TransferSnapshot,
    status_text: SharedString,
    p: Palette,
) -> impl IntoElement {
    let current: SharedString = snap.current_item.clone().into();
    h_flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child(status_text),
        )
        .when(!current.is_empty() && !snap.status.is_terminal(), |el| {
            el.child(
                div()
                    .max_w(px(130.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(solid(p.text_secondary))
                    .child(current),
            )
        })
}

/// Renders the interactive File Conflict Resolution modal (`Overwrite | Skip | Keep Both | Cancel`).
pub fn render_conflict_modal(
    ws: &Workspace,
    prompt: &ConflictPrompt,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    div()
        .id("conflict-modal-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .child(modal_backdrop("conflict-backdrop", p, cx, |_, _, _| {}))
        .child(
            modal_card("conflict-card", 500., p, cx)
                .relative()
                .child(render_conflict_header(p))
                .child(render_conflict_body(ws, prompt, cx)),
        )
}

/// The clashing name, the two items side by side, "apply to all" and the buttons.
fn render_conflict_body(
    ws: &Workspace,
    prompt: &ConflictPrompt,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let item_name: SharedString = prompt
        .dest_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| prompt.dest_path.display().to_string())
        .into();
    v_flex()
        .p_4()
        .gap_3()
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(format!(
                    "The destination already contains an item named \"{item_name}\"."
                )),
        )
        .child(render_compare_cards(prompt, ws.settings.size_unit, p, cx))
        .child(render_apply_all_toggle(ws.conflict_apply_to_all, p, cx))
        .child(render_conflict_actions(p, cx))
}

/// The incoming and the existing item's size ("Folder" for folders) and date.
fn render_compare_cards(
    prompt: &ConflictPrompt,
    unit: SizeUnit,
    p: Palette,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let size_label = |bytes: u64| -> SharedString {
        if prompt.is_dir {
            "Folder".into()
        } else {
            format_size(bytes, unit).into()
        }
    };
    h_flex()
        .gap_2p5()
        .child(compare_card(
            "Source (Incoming)",
            size_label(prompt.source_size),
            format_timestamp(prompt.source_modified_secs).into(),
            p.status_info,
            p,
            cx,
        ))
        .child(compare_card(
            "Destination (Existing)",
            size_label(prompt.dest_size),
            format_timestamp(prompt.dest_modified_secs).into(),
            p.status_warning,
            p,
            cx,
        ))
}

fn render_conflict_header(p: Palette) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(42.))
        .px_4()
        .items_center()
        .gap_2()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
            Icon::new(LucideIcon::TriangleAlert)
                .small()
                .text_color(solid(p.status_warning)),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child("Replace or Skip Item?"),
        )
}

/// "Apply this decision to all remaining conflicts" checkbox row.
fn render_apply_all_toggle(
    apply_all: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .id("conflict-apply-all")
        .py_1()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.toggle_conflict_apply_all(cx);
            }),
        )
        .child(render_check_box(apply_all, p))
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child("Apply this decision to all remaining conflicts"),
        )
}

/// A 14 px box, accent-tinted with a check mark when `checked`.
fn render_check_box(checked: bool, p: Palette) -> impl IntoElement {
    let (box_bg, box_border) = if checked {
        (soft_tint(p.accent_primary, 0.22), solid(p.accent_primary))
    } else {
        (solid(p.bg_base), solid(p.border))
    };
    div()
        .w(px(14.))
        .h(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .bg(box_bg)
        .border_1()
        .border_color(box_border)
        .when(checked, |el| {
            el.child(
                Icon::new(LucideIcon::Check)
                    .xsmall()
                    .text_color(solid(p.accent_primary)),
            )
        })
}

/// Key hint plus the Cancel / Skip / Keep Both / Overwrite buttons.
fn render_conflict_actions(p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    h_flex()
        .pt_1()
        .items_center()
        .justify_end()
        .gap_2()
        .child(
            div()
                .flex_1()
                .text_size(px(12.))
                .text_color(solid(p.text_muted))
                .child("O / S / K  •  A all  •  Esc"),
        )
        .children(
            [
                ("cfl-cancel", "Cancel", ConflictResolution::Cancel),
                ("cfl-skip", "Skip", ConflictResolution::Skip),
                ("cfl-keep", "Keep Both", ConflictResolution::KeepBoth),
                ("cfl-overwrite", "Overwrite", ConflictResolution::Overwrite),
            ]
            .map(|(id, label, resolution)| {
                let button = Button::new(id).with_size(Size::Small).label(label);
                match resolution {
                    ConflictResolution::Cancel => button.secondary(),
                    ConflictResolution::Overwrite => button.primary(),
                    _ => button,
                }
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.resolve_active_conflict(resolution, window, cx);
                }))
            }),
        )
}

fn compare_card(
    heading: &'static str,
    size_text: SharedString,
    time_text: SharedString,
    dot_hex: u32,
    p: Palette,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .p_2p5()
        .gap_1()
        .rounded(cx.theme().radius_lg)
        .bg(solid(p.bg_base))
        .border_1()
        .border_color(solid(p.border_subtle))
        .child(render_card_heading(heading, dot_hex, p))
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_secondary))
                .child(size_text),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child(time_text),
        )
}

/// A coloured dot before the card's heading.
fn render_card_heading(heading: &'static str, dot_hex: u32, p: Palette) -> impl IntoElement {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .rounded(px(999.))
                .bg(solid(dot_hex)),
        )
        .child(
            div()
                .text_size(px(13.))
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(heading),
        )
}
