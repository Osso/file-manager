use std::path::{Path, PathBuf};

use file_manager_core::{KnownFolder, KnownFolderKind, Location, SidebarSection, VolumeInfo};
use file_manager_platform::UnmountedVolume;
use gpui_kit::{
    AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point, Render, Role, SharedString,
    Window,
    assets::IconName as LucideIcon,
    component::{ElementExt as _, StyledExt as _, h_flex, v_flex},
    div,
    prelude::*,
    px, relative,
};
use gpui_widgets::OwnPress as _;

use crate::theme::{
    Palette, drive_kind_icon, format_size, known_folder_icon, soft_tint, solid,
    unmounted_drive_icon, usage_bar_color,
};
use crate::ui::context_menu::ContextMenuTarget;
use crate::ui::pane::chrome_icon;
use crate::ui::views::{folder_drop_target, trash_drop_target};
use crate::ui::workspace::Workspace;
use crate::ui::{pressable, scroll_down_by, scroll_pane};
use gpui_kit::component::ActiveTheme as _;
use gpui_widgets::{
    NAV_ICON, Palette as WidgetPalette, dp, nav_label, nav_look, settings_entry, sidebar_footer,
};

mod current;
mod drag;

use current::FolderRow;

pub(super) use drag::reorder_drag;
use drag::sidebar_drop_highlight;
pub use drag::{DraggedPinnedFolder, DraggedQuickAccessItem, DraggedSidebarSection};

impl Workspace {
    /// The Quick Access folders the sidebar lists, in their order.
    fn visible_quick_access(&self) -> Vec<KnownFolder> {
        self.settings
            .ordered_quick_access(&self.known_folders)
            .into_iter()
            .filter(|f| self.settings.is_quick_access_visible(f.kind))
            .collect()
    }

    /// The GTK bookmarks listed after the pinned folders: those not pinned already, when
    /// synced.
    fn shown_gtk_bookmarks(&self) -> Vec<(String, PathBuf)> {
        if !self.settings.sync_gtk_bookmarks {
            return Vec::new();
        }
        self.gtk_bookmarks
            .iter()
            .filter(|(_, p)| !self.settings.pinned_folders.contains(p))
            .cloned()
            .collect()
    }

    /// The sidebar rows below Home, as (name, location): Trash and the rows of every shown
    /// section, collapsed ones included. The palette lists each as "Go to …".
    pub(crate) fn sidebar_places(&self) -> Vec<(String, Location)> {
        let mut places = vec![("Trash".to_string(), Location::Trash)];
        let sections = self.settings.normalized_sidebar_order().into_iter();
        for section in sections.filter(|&s| self.settings.is_sidebar_section_visible(s)) {
            match section {
                SidebarSection::QuickAccess => places.extend(
                    self.visible_quick_access()
                        .into_iter()
                        .map(|f| (f.name, Location::local(&f.path))),
                ),
                SidebarSection::Pinned => {
                    places.extend(self.settings.pinned_folders.iter().map(|path| {
                        let target = Location::local(path);
                        (target.tab_title(), target)
                    }));
                    places.extend(
                        self.shown_gtk_bookmarks()
                            .into_iter()
                            .map(|(label, path)| (label, Location::local(path))),
                    );
                }
                SidebarSection::Drives => places.extend(
                    self.volumes
                        .iter()
                        .map(|v| (v.display_name(), Location::local(&v.root_path))),
                ),
            }
        }
        places
    }
}

/// Renders the flat left navigation rail containing Home and customizable, collapsible,
/// drag-reorderable sections (Quick Access, Pinned folders and Drives), over Settings.
pub fn render_sidebar(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = ws.palette();
    v_flex()
        .id("explorer-sidebar")
        .size_full()
        .bg(p.sidebar_bg())
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                if !window.default_prevented() {
                    this.open_context_menu(ev.position, ContextMenuTarget::SidebarBackground, cx);
                }
            }),
        )
        .child(render_sidebar_rows(ws, cx))
        .child(render_settings_row(cx))
}

/// Settings, always in view under the scrolling rows.
fn render_settings_row(cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let wp = WidgetPalette::of(cx);
    sidebar_footer(&wp).child(
        settings_entry(&wp, "Settings", false)
            .on_click(cx.listener(|this, _, _, cx| this.open_settings_modal(cx))),
    )
}

/// The scrolling column: Home, Trash, then the shown sections in their order.
fn render_sidebar_rows(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let visible_quick_access = ws.visible_quick_access();
    let current = ws.current_folder_row(&visible_quick_access);
    let ordered_sections: Vec<AnyElement> = ws
        .settings
        .normalized_sidebar_order()
        .into_iter()
        .filter(|&section| ws.settings.is_sidebar_section_visible(section))
        .filter_map(|section| {
            render_sidebar_section(ws, section, &visible_quick_access, current, cx)
        })
        .collect();
    let home = ("sb-home", LucideIcon::House, "Home", Location::home());
    let home_path = home.3.as_local_path().and_then(drop_destination);
    let trash = ("sb-trash", LucideIcon::Trash, "Trash", Location::Trash);
    let p = ws.palette();
    // Home takes drops like a pinned folder; a drop on Trash trashes, undoably.
    let home_row = sidebar_shortcut(ws, home, current == Some(FolderRow::Home), cx)
        .when_some(home_path, |row, path| {
            folder_drop_target(row, path, sidebar_drop_highlight(p), cx)
        });
    let trash_row = sidebar_shortcut(ws, trash, current == Some(FolderRow::Trash), cx)
        .map(|row| trash_drop_target(row, sidebar_drop_highlight(p), cx));
    let rows = v_flex()
        .flex_none()
        .p(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .child(home_row)
        .child(trash_row)
        .children(ordered_sections);
    let area = v_flex()
        .id("sidebar-rows")
        .overflow_y_scroll()
        .track_scroll(&ws.sidebar_scroll)
        .child(rows);
    scroll_pane(area, &ws.sidebar_scroll).flex_1().min_h_0()
}

/// After a keyboard step, scrolls the marked row into view.
fn reveal_marked_row(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    ws: &Workspace,
    active: bool,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    if !active || !ws.reveal_sidebar_row.take() {
        return row;
    }
    let scroll = ws.sidebar_scroll.clone();
    row.on_prepaint(move |bounds, window, _| {
        let view = scroll.bounds();
        let below = (bounds.bottom() - view.bottom()).max(px(0.));
        let above = (view.top() - bounds.top()).max(px(0.));
        if below != above {
            scroll_down_by(&scroll, below - above);
            window.on_next_frame(|window, _| window.refresh());
        }
    })
}

/// One section; an empty Quick Access or Pinned section is left out.
fn render_sidebar_section(
    ws: &Workspace,
    section: SidebarSection,
    visible_quick_access: &[KnownFolder],
    current: Option<FolderRow>,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = ws.palette();
    let collapsed = ws.settings.is_sidebar_section_collapsed(section);
    match section {
        SidebarSection::QuickAccess => {
            if visible_quick_access.is_empty() {
                return None;
            }
            let section =
                render_quick_access_section(ws, visible_quick_access, current, collapsed, p, cx);
            Some(section.into_any_element())
        }
        SidebarSection::Pinned => {
            // GTK bookmarks are listed in this section too.
            if ws.settings.pinned_folders.is_empty() && ws.shown_gtk_bookmarks().is_empty() {
                return None;
            }
            Some(render_pinned_section(ws, current, collapsed, p, cx).into_any_element())
        }
        SidebarSection::Drives => {
            Some(render_drives_section(ws, current, collapsed, p, cx).into_any_element())
        }
    }
}

/// A fixed top-of-sidebar entry (Home, Trash): highlighted while `active`.
fn sidebar_shortcut(
    ws: &Workspace,
    (id, icon, label, target): (&'static str, LucideIcon, &'static str, Location),
    active: bool,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    nav_look(div().id(id), &WidgetPalette::of(cx), active)
        .map(|row| reveal_marked_row(row, ws, active))
        .role(Role::Link)
        .aria_label(label)
        .aria_selected(active)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.navigate_pane(target.clone(), window, cx);
        }))
        .child(sidebar_row_icon(ws, icon, active, cx))
        .child(nav_label(label, None))
}

fn render_quick_access_section(
    ws: &Workspace,
    visible_quick_access: &[KnownFolder],
    current: Option<FolderRow>,
    collapsed: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(collapsible_section_header(
            ws,
            "sb-sec-quick-access",
            SidebarSection::QuickAccess,
            collapsed,
            p,
            cx,
        ))
        .when(!collapsed, |el| {
            el.children(
                visible_quick_access
                    .iter()
                    .enumerate()
                    .map(|(i, folder)| render_quick_access_row(ws, i, folder, current, p, cx)),
            )
        })
}

/// A Quick Access folder: opens on click, reorders by drag and drop, has a context menu.
fn render_quick_access_row(
    ws: &Workspace,
    i: usize,
    folder: &KnownFolder,
    current: Option<FolderRow>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let active = current == Some(FolderRow::QuickAccess(i));
    let kind = folder.kind;
    let folder_ctx = folder.clone();
    let label: SharedString = folder.name.clone().into();
    sidebar_nav_row(
        ws,
        ("sb-known", i),
        folder.name.clone(),
        folder.path.clone(),
        active,
        cx,
    )
    .map(|row| {
        reorder_drag(
            row,
            DraggedQuickAccessItem { kind },
            label.clone(),
            sidebar_drop_highlight(p),
            |this, drag, target, cx| this.reorder_quick_access(drag.kind, target.kind, cx),
            p,
            cx,
        )
    })
    .map(|row| open_menu_on_right_click(row, ContextMenuTarget::KnownFolder(folder_ctx), cx))
    .child(sidebar_row_icon(ws, known_folder_icon(kind), active, cx))
    .child(nav_label(label, None))
}

fn render_pinned_section(
    ws: &Workspace,
    current: Option<FolderRow>,
    collapsed: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(collapsible_section_header(
            ws,
            "sb-sec-pinned",
            SidebarSection::Pinned,
            collapsed,
            p,
            cx,
        ))
        .when(!collapsed, |el| {
            el.children(
                ws.settings
                    .pinned_folders
                    .iter()
                    .enumerate()
                    .map(|(i, path)| render_pinned_row(ws, i, path, current, p, cx)),
            )
            .children(ws.shown_gtk_bookmarks().into_iter().enumerate().map(
                |(gi, (label, path))| render_gtk_bookmark_row(ws, gi, label, path, current, p, cx),
            ))
        })
}

fn render_drives_section(
    ws: &Workspace,
    current: Option<FolderRow>,
    collapsed: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(collapsible_section_header(
            ws,
            "sb-sec-drives",
            SidebarSection::Drives,
            collapsed,
            p,
            cx,
        ))
        .when(!collapsed, |el| {
            el.children(ws.volumes.iter().enumerate().map(|(i, vol)| {
                let active = current == Some(FolderRow::Drive(i));
                render_drive_row(ws, i, vol, active, cx)
            }))
            .children(
                ws.unmounted_volumes
                    .iter()
                    .enumerate()
                    .map(|(i, drive)| render_unmounted_row(ws, i, drive, cx)),
            )
        })
}

/// A mounted drive: opens on click, has a context menu, shows its name, its free and total
/// space, and a usage bar.
fn render_drive_row(
    ws: &Workspace,
    i: usize,
    vol: &VolumeInfo,
    active: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    let vol_ctx = vol.clone();
    sidebar_nav_row(
        ws,
        ("sb-drive", i),
        vol.display_name(),
        vol.root_path.clone(),
        active,
        cx,
    )
    .h(dp(48.)) // two lines of text and the bar
    .map(|row| open_menu_on_right_click(row, ContextMenuTarget::Volume(vol_ctx), cx))
    .child(sidebar_row_icon(ws, drive_kind_icon(vol.kind), active, cx))
    .child(drive_name_and_usage(ws, vol, p))
}

/// The drive name, its free and total space, and a thin bar filled to its used fraction.
fn drive_name_and_usage(ws: &Workspace, vol: &VolumeInfo, p: Palette) -> impl IntoElement + use<> {
    let frac = vol.used_fraction();
    let bar_hex = usage_bar_color(frac, p);
    let title: SharedString = vol.display_name().into();
    let unit = ws.settings.size_unit;
    let space = if vol.total_bytes == 0 {
        "Not responding".to_string()
    } else {
        format!(
            "{} free of {}",
            format_size(vol.free_bytes, unit),
            format_size(vol.total_bytes, unit)
        )
    };
    v_flex()
        .flex_1()
        .min_w_0()
        .child(div().w_full().truncate().child(title))
        .child(
            div()
                .w_full()
                .truncate()
                .text_size(ws.ui_px(10.))
                .text_color(solid(p.text_secondary))
                .child(space),
        )
        .child(
            div()
                .w_full()
                .mt(px(2.))
                .h(px(2.))
                .rounded(px(1.))
                .bg(solid(p.border_subtle))
                .overflow_hidden()
                .child(div().h_full().w(relative(frac)).bg(solid(bar_hex))),
        )
}

/// A drive that is not mounted: a click mounts and opens it, a LUKS volume asks for its
/// passphrase first.
fn render_unmounted_row(
    ws: &Workspace,
    i: usize,
    drive: &UnmountedVolume,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    let title: SharedString = drive.display_title().into();
    let to_mount = drive.clone();
    let icon_color = if drive.locked {
        p.status_warning
    } else {
        p.text_muted
    };
    nav_look(div().id(("sb-unmounted", i)), &WidgetPalette::of(cx), false)
        .h(dp(40.)) // two lines of text
        .cursor_pointer()
        .map(|el| {
            pressable(
                el,
                Role::Button,
                title.clone(),
                cx,
                move |this, _, window, cx| {
                    this.mount_drive(to_mount.clone(), window, cx);
                },
            )
        })
        .child(chrome_icon(ws, unmounted_drive_icon(drive), NAV_ICON).text_color(solid(icon_color)))
        .child(unmounted_drive_name(ws, title, p))
        .when(drive.locked, |el| el.child(luks_badge(ws, p)))
}

/// The dimmed drive name above "Not mounted", where a mounted drive has its usage bar.
fn unmounted_drive_name(
    ws: &Workspace,
    title: SharedString,
    p: Palette,
) -> impl IntoElement + use<> {
    v_flex()
        .flex_1()
        .min_w_0()
        .text_color(solid(p.text_muted))
        .child(div().w_full().truncate().child(title))
        .child(div().text_size(ws.ui_px(10.)).child("Not mounted"))
}

fn luks_badge(ws: &Workspace, p: Palette) -> impl IntoElement + use<> {
    div()
        .px_1()
        .rounded(px(3.))
        .bg(soft_tint(p.status_warning, 0.16))
        .text_color(solid(p.status_warning))
        .text_size(ws.ui_px(9.))
        .child("LUKS")
}

fn collapsible_section_header(
    ws: &Workspace,
    id: &'static str,
    section: SidebarSection,
    collapsed: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let chevron = if collapsed {
        LucideIcon::ChevronRight
    } else {
        LucideIcon::ChevronDown
    };

    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(section.header_label())
        .aria_expanded(!collapsed)
        .w_full()
        .h(ws.ui_px(28.))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .items_center()
        .rounded(ws.radius())
        .cursor_pointer()
        .text_color(solid(p.text_muted))
        .hover(move |s| s.bg(solid(p.bg_elevated)).text_color(solid(p.text_primary)))
        .map(|row| reorder_section_by_drag(row, section, p, cx))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_sidebar_section_collapsed(section, cx);
        }))
        .map(|row| open_menu_on_right_click(row, ContextMenuTarget::SidebarSection(section), cx))
        .child(chrome_icon(ws, chevron, 12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_semibold()
                .child(section.header_label()),
        )
}

/// Dragging a section header onto another moves the section there.
fn reorder_section_by_drag(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    section: SidebarSection,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    reorder_drag(
        row,
        DraggedSidebarSection { section },
        section.label().into(),
        sidebar_drop_highlight(p),
        |this, drag, target, cx| this.reorder_sidebar_section(drag.section, target.section, cx),
        p,
        cx,
    )
}

/// A right click on `row` opens the context menu of `target`.
fn open_menu_on_right_click(
    row: gpui_kit::Stateful<gpui_kit::Div>,
    target: ContextMenuTarget,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    row.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
            window.prevent_default();
            this.open_context_menu(ev.position, target.clone(), cx);
        }),
    )
}

fn drop_destination(path: &Path) -> Option<PathBuf> {
    path.is_dir().then(|| path.to_owned())
}

#[test]
fn sidebar_drop_destination_follows_folder_availability() {
    let root = std::env::temp_dir().join(format!("fm-place-{}", uuid::Uuid::new_v4()));
    let place = root.join("pinned");
    std::fs::create_dir(&root).unwrap();
    assert_eq!(drop_destination(&place), None);
    std::fs::create_dir(&place).unwrap();
    assert_eq!(drop_destination(&place).as_deref(), Some(place.as_path()));
    std::fs::remove_dir(&place).unwrap();
    std::fs::write(&place, "not a folder").unwrap();
    assert_eq!(drop_destination(&place), None);
    std::fs::remove_dir_all(root).unwrap();
}

/// A sidebar row for a folder: highlighted when `active`; left click opens `path` in the active
/// pane, middle click opens it in a new tab. Missing folders are dimmed and reject drops.
fn sidebar_nav_row(
    ws: &Workspace,
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    path: PathBuf,
    active: bool,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let path_mid = path.clone();
    let destination = drop_destination(&path);
    let p = ws.palette();
    nav_look(div().id(id), &WidgetPalette::of(cx), active)
        .map(|row| reveal_marked_row(row, ws, active))
        .aria_selected(active)
        .when(destination.is_none(), |row| row.opacity(0.45))
        .cursor_pointer()
        .map(|el| {
            pressable(el, Role::Link, label, cx, move |this, _, window, cx| {
                this.navigate_pane(Location::local(&path), window, cx);
            })
        })
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.open_tab_with_selection(Location::local(&path_mid), None, window, cx);
            }),
        )
        .when_some(destination, |row, path| {
            folder_drop_target(row, path, sidebar_drop_highlight(p), cx)
        })
}

/// A pinned folder: opens on click, reorders by drag and drop, unpins with its × button.
fn render_pinned_row(
    ws: &Workspace,
    i: usize,
    path: &PathBuf,
    current: Option<FolderRow>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let target = Location::local(path);
    let active = current == Some(FolderRow::Pinned(i));
    let name = super::single_line_name(target.tab_title().into());
    let path_unpin = path.clone();
    let path_menu = path.clone();

    sidebar_nav_row(ws, ("sb-pinned", i), name.clone(), path.clone(), active, cx)
        .map(|row| open_menu_on_right_click(row, ContextMenuTarget::PinnedFolder(path_menu), cx))
        .map(|row| {
            reorder_drag(
                row,
                DraggedPinnedFolder { path: path.clone() },
                name.clone(),
                sidebar_drop_highlight(p),
                |this, drag, target, cx| {
                    this.reorder_pinned_folder(drag.path.clone(), target.path.clone(), cx)
                },
                p,
                cx,
            )
        })
        .child(sidebar_row_icon(ws, LucideIcon::Pin, active, cx))
        .child(nav_label(name, None))
        .child(render_unpin_button(ws, i, path_unpin, cx))
}

/// The × of a pinned folder: unpins it without opening it.
fn render_unpin_button(
    ws: &Workspace,
    i: usize,
    path: PathBuf,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let side = ws.ui_px(18.);
    gpui_widgets::Button::new(("sb-unpin", i))
        .ghost()
        .w(side)
        .h(side)
        .tooltip("Unpin folder")
        .icon(chrome_icon(ws, LucideIcon::X, 12.))
        .own_press()
        .on_click(cx.listener(move |this, _, _, cx| this.unpin_folder(&path, cx)))
}

/// A GTK bookmark that is not also pinned, tagged "GTK".
fn render_gtk_bookmark_row(
    ws: &Workspace,
    gi: usize,
    label: String,
    path: PathBuf,
    current: Option<FolderRow>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let active = current == Some(FolderRow::Bookmark(gi));
    let path_menu = path.clone();
    sidebar_nav_row(ws, ("sb-gtk-bm", gi), label.clone(), path, active, cx)
        .map(|row| open_menu_on_right_click(row, ContextMenuTarget::BookmarkFolder(path_menu), cx))
        .child(sidebar_row_icon(ws, LucideIcon::Folder, active, cx))
        .child(nav_label(label, None))
        .child(
            div()
                .px_1()
                .rounded(px(3.))
                .bg(solid(p.bg_surface))
                .text_size(ws.ui_px(9.))
                .text_color(solid(p.text_muted))
                .child("GTK"),
        )
}

/// The icon of a [`nav_look`] row, in the colours of `nav_row`.
fn sidebar_row_icon(
    ws: &Workspace,
    icon: LucideIcon,
    active: bool,
    cx: &Context<Workspace>,
) -> impl IntoElement + use<> {
    let wp = WidgetPalette::of(cx);
    chrome_icon(ws, icon, NAV_ICON).text_color(if active {
        wp.accent_text()
    } else {
        wp.text_secondary
    })
}
