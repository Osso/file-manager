//! Modal dialogs and their shared interfaces.

use std::path::PathBuf;

use file_manager_core::{
    AccentPreset, IconStyle, PaneSide, SidebarSection, SizeUnit, ThemePreset, ViewMode,
    WindowBackdrop,
};
use file_manager_mft::IndexServiceInstallState;
use file_manager_platform::{DefaultExplorerStatus, DesktopAppEntry, supports_native_mica};
use gpui_kit::{
    Context, DragMoveEvent, Entity, MouseButton, MouseDownEvent, MouseUpEvent, Render, ScrollDelta,
    ScrollEvent, SharedString, Window,
    assets::IconName as LucideIcon,
    canvas,
    component::{
        Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    px, relative,
};

use crate::theme::{
    Palette, RADIUS_CONTROL, RADIUS_ROW, full_hit_input, known_folder_icon, soft_tint, solid,
};
use crate::ui::sidebar::{
    DraggedPinnedFolder, DraggedQuickAccessItem, DraggedSidebarSection, SidebarDragGhost,
};
use crate::ui::workspace::Workspace;

mod appearance;
mod favorites;
mod interface;
mod prompts;
mod search;
mod settings;
mod state;
mod widgets;
mod windows;

use appearance::render_appearance_section;
use favorites::render_favorites_card;
use interface::render_interface_section;
use prompts::{render_delete_confirm_card, render_open_with_card, render_text_prompt_card};
use search::render_search_section;
use settings::render_settings_card;
pub use state::{ActiveModal, ArchivePasswordRetry, SettingsCategory, TextPromptKind};
use widgets::{
    choice_pill, drag_grip_handle, section_heading, setting_label, setting_label_shared,
};
use windows::render_windows_section;

pub fn render_active_modal(
    ws: &Workspace,
    modal: &ActiveModal,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    let card = match modal {
        ActiveModal::Settings => render_settings_card(ws, p, cx).into_any_element(),
        ActiveModal::TextPrompt {
            title,
            confirm_label,
            kind,
            input,
        } => {
            let subtitle = match kind {
                TextPromptKind::GroupIntoNewFolder { sources, .. } => {
                    let n = sources.len();
                    Some(if n == 1 {
                        "Create a new folder and move 1 selected item into it.".to_string()
                    } else {
                        format!("Create a new folder and move {n} selected items into it.")
                    })
                }
                TextPromptKind::ArchivePassword { archive_path, .. } => {
                    let name = archive_path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| archive_path.display().to_string());
                    Some(format!("Enter the password to unlock \"{name}\"."))
                }
                TextPromptKind::LuksUnlock { device, label } => Some(format!(
                    "Enter LUKS passphrase to unlock and mount \"{label}\" ({device})."
                )),
                _ => None,
            };
            render_text_prompt_card(
                title,
                confirm_label,
                subtitle,
                kind.is_masked(),
                input,
                p,
                cx,
            )
            .into_any_element()
        }
        ActiveModal::ConfirmPermanentDelete { paths, .. } => {
            render_delete_confirm_card(paths, p, cx).into_any_element()
        }
        ActiveModal::OpenWithPicker { path, apps } => {
            render_open_with_card(path, apps, p, cx).into_any_element()
        }
        ActiveModal::Favorites => render_favorites_card(ws, p, cx).into_any_element(),
    };

    div()
        .id("modal-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .child(
            div()
                .id("modal-backdrop")
                .absolute()
                .inset_0()
                .bg(gpui_kit::hsla(0.0, 0.0, 0.0, p.backdrop_alpha()))
                .occlude()
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_modal(cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_modal(cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_modal(cx);
                    }),
                ),
        )
        .child(div().relative().occlude().child(card))
}
