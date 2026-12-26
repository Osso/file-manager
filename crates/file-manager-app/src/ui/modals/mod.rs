//! Modal dialogs and their shared interfaces.

use std::path::PathBuf;

use file_manager_core::{AccentPreset, IconStyle, SidebarSection, SizeUnit, ThemePreset, ViewMode};
use file_manager_platform::DesktopAppEntry;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::{
    Context, Div, Entity, MouseDownEvent, ScrollHandle, SharedString, Stateful, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, input::InputState,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use gpui_widgets::{Button, Metal as _};

use crate::theme::{InputWell, Palette, known_folder_icon, soft_tint, solid};
use crate::ui::sidebar::{
    DraggedPinnedFolder, DraggedQuickAccessItem, DraggedSidebarSection, reorder_drag,
};
use crate::ui::workspace::Workspace;

mod appearance;
mod favorites;
mod interface;
mod prompts;
mod properties;
mod search;
mod settings;
mod state;
mod widgets;

use appearance::render_appearance_section;
use favorites::render_favorites_card;
use interface::render_interface_section;
use prompts::{
    render_delete_confirm_card, render_open_with_card, render_quit_transfers_card,
    render_replace_confirm_card, render_text_prompt_card, render_unmount_jobs_card,
};
use properties::render_properties_card;
use search::render_search_section;
use settings::render_settings;
pub use state::{ActiveModal, ArchivePasswordRetry, SettingsCategory, TextPromptKind};
use widgets::{
    drag_grip_handle, picker_row, setting_label, setting_label_shared, setting_section,
    setting_switch,
};

pub fn render_active_modal(
    ws: &Workspace,
    modal: &ActiveModal,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let card = render_modal_card(ws, modal, p, cx);

    div()
        .id("modal-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .when(modal.interrupts_settings(), |overlay| {
            overlay.child(render_settings(ws, p, cx))
        })
        .child(modal_backdrop(
            "modal-backdrop",
            p,
            cx,
            Workspace::dismiss_modal,
        ))
        .child(
            div()
                .relative()
                .occlude()
                .focus_trap("modal-focus-trap", ws.modal_focus())
                .when(matches!(modal, ActiveModal::Settings), Styled::size_full)
                .child(card),
        )
}

/// The card of `modal`.
fn render_modal_card(
    ws: &Workspace,
    modal: &ActiveModal,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    match modal {
        ActiveModal::Settings => render_settings(ws, p, cx).into_any_element(),
        ActiveModal::TextPrompt {
            title,
            confirm_label,
            kind,
            input,
        } => render_text_prompt_card(title, confirm_label, kind, input, p, cx).into_any_element(),
        ActiveModal::ConfirmPermanentDelete { paths } => {
            render_delete_confirm_card(paths, p, cx).into_any_element()
        }
        ActiveModal::ConfirmReplace { path } => {
            render_replace_confirm_card(path, p, cx).into_any_element()
        }
        ActiveModal::ConfirmQuitTransfers { running, scope, .. } => {
            render_quit_transfers_card(*running, *scope, p, cx).into_any_element()
        }
        ActiveModal::ConfirmUnmountJobs {
            mount_point,
            eject,
            count,
        } => render_unmount_jobs_card(mount_point, *eject, *count, p, cx).into_any_element(),
        ActiveModal::OpenWithPicker {
            path,
            apps,
            cursor,
            scroll,
        } => render_open_with_card(path, apps, *cursor, scroll, p, cx).into_any_element(),
        ActiveModal::Favorites { cursor, scroll } => {
            render_favorites_card(ws, *cursor, scroll, p, cx).into_any_element()
        }
        ActiveModal::Properties { path } => {
            render_properties_card(ws, path, p, cx).into_any_element()
        }
    }
}

/// Display the last component, or the path itself for a root.
pub(super) fn modal_file_name(path: &std::path::Path) -> SharedString {
    let name = path.file_name().unwrap_or(path.as_os_str());
    crate::ui::single_line_name(name.to_string_lossy().into_owned().into())
}

/// Dimmed full-window layer behind a modal card. It swallows scrolling; any mouse button
/// pressed on it (outside the card) runs `dismiss`.
pub fn modal_backdrop(
    id: &'static str,
    p: Palette,
    cx: &mut Context<Workspace>,
    dismiss: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .bg(gpui_kit::hsla(0.0, 0.0, 0.0, p.backdrop_alpha()))
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
            dismiss(this, window, cx);
        }))
}

/// Bevelled, rounded surface of a modal card or floating panel, `width` pixels wide.
pub fn modal_card(id: &'static str, width: f32, cx: &gpui_kit::App) -> Stateful<Div> {
    let wp = gpui_widgets::Palette::of(cx);
    v_flex()
        .id(id)
        .w(px(width))
        .plate(&wp)
        .rounded(cx.theme().radius_lg)
        .overflow_hidden()
        .occlude()
}

/// 40 px title bar of a modal card; callers append right-aligned controls.
fn modal_title_bar(title: &'static str, title_hex: u32, p: Palette) -> Div {
    h_flex()
        .w_full()
        .h(px(40.))
        .px_3p5()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(title_hex))
                .child(title),
        )
}

/// Ghost "×" button that closes the active modal.
fn modal_close_button(id: &'static str, cx: &mut Context<Workspace>) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .tooltip("Close")
        .icon(Icon::new(LucideIcon::X).xsmall())
        .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))
}
