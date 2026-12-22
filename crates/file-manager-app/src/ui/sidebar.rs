use std::path::{Path, PathBuf};

use file_manager_core::{KnownFolder, KnownFolderKind, Location, SidebarSection, VolumeInfo};
use file_manager_platform::LockedLuksVolume;
use gpui_kit::{
    AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point, Render, SharedString, Window,
    assets::IconName as LucideIcon,
    base::Button as BaseButton,
    component::{StyledExt as _, h_flex, scroll::ScrollableElement as _, v_flex},
    div,
    prelude::*,
    px, relative,
};
use gpui_widgets::OwnPress as _;

use crate::theme::{
    Palette, drive_kind_icon, known_folder_icon, soft_tint, solid, usage_bar_color,
};
use crate::ui::context_menu::ContextMenuTarget;
use crate::ui::pane::{ICON_SIZE, chrome_icon};
use crate::ui::views::{folder_drop_target, trash_drop_target};
use crate::ui::workspace::Workspace;
use gpui_kit::component::ActiveTheme as _;
use gpui_widgets::{Palette as WidgetPalette, list_row};

mod drag;

pub(super) use drag::reorder_drag;
use drag::sidebar_drop_highlight;
pub use drag::{DraggedPinnedFolder, DraggedQuickAccessItem, DraggedSidebarSection};

/// A folder row of the sidebar, by its place in its section.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FolderRow {
    Home,
    QuickAccess(usize),
    Pinned(usize),
    Bookmark(usize),
    Drive(usize),
}

impl Workspace {
    /// The one folder row marked as the current place: of the rows on show, the nearest at or
    /// above the folder of the active tab.
    fn current_folder_row(&self, visible_quick_access: &[KnownFolder]) -> Option<FolderRow> {
        let location = &self.active_tab()?.model.pane.location;
        let mut rows = Vec::new();
        let open = |section| {
            self.settings.is_sidebar_section_visible(section)
                && !self.settings.is_sidebar_section_collapsed(section)
        };
        if open(SidebarSection::Pinned) {
            let pinned = self.settings.pinned_folders.iter().cloned();
            rows.extend(number_rows(pinned, FolderRow::Pinned));
            let bookmarks = self.shown_gtk_bookmarks().into_iter().map(|(_, path)| path);
            rows.extend(number_rows(bookmarks, FolderRow::Bookmark));
        }
        if open(SidebarSection::QuickAccess) {
            let folders = visible_quick_access.iter().map(|f| f.path.clone());
            rows.extend(number_rows(folders, FolderRow::QuickAccess));
        }
        let home = Location::home().as_local_path().map(Path::to_path_buf);
        rows.extend(home.map(|path| (FolderRow::Home, path)));
        if open(SidebarSection::Drives) {
            let roots = self.volumes.iter().map(|vol| vol.root_path.clone());
            rows.extend(number_rows(roots, FolderRow::Drive));
        }
        nearest_row(&rows, location.as_local_path()?)
    }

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

fn number_rows(
    paths: impl Iterator<Item = PathBuf>,
    row: fn(usize) -> FolderRow,
) -> impl Iterator<Item = (FolderRow, PathBuf)> {
    paths.enumerate().map(move |(i, path)| (row(i), path))
}

/// The row with the longest path at or above `current`; the first of equals.
fn nearest_row(rows: &[(FolderRow, PathBuf)], current: &Path) -> Option<FolderRow> {
    rows.iter()
        .rev()
        .filter(|(_, path)| current.starts_with(path))
        .max_by_key(|(_, path)| path.components().count())
        .map(|(row, _)| *row)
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
        .child(render_settings_row(ws, cx))
}

/// Settings, always in view under the scrolling rows, with its key.
fn render_settings_row(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let p = ws.palette();
    let wp = WidgetPalette::of(cx);
    let row = BaseButton::new("sb-settings")
        .accessibility_label("Settings")
        .flex()
        .items_center()
        .justify_start()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .hover(move |style| style.bg(wp.hover))
        .focus_visible(move |style| style.border_color(wp.accent))
        .w_full()
        .h(ws.ui_px(30.))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .rounded(ws.radius())
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| this.open_settings_modal(cx)))
        .child(sidebar_row_icon(
            ws,
            LucideIcon::Settings,
            false,
            p.text_secondary,
            p,
        ))
        .child(
            sidebar_row_label("Settings".into(), false, p)
                .font_semibold()
                .text_color(solid(p.text_primary)),
        )
        .children(crate::shortcuts::hint("settings").map(|key| gpui_widgets::kbd(&wp, &key)));
    div()
        .flex_shrink_0()
        .p(ws.ui_px(8.))
        .border_t_1()
        .border_color(p.border_cut())
        .child(row)
}

/// The scrolling column: Home, Trash, then the shown sections in their order.
fn render_sidebar_rows(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let visible_quick_access = ws.visible_quick_access();
    let current = ws.current_folder_row(&visible_quick_access);
    let in_trash = ws
        .active_tab()
        .is_some_and(|tab| tab.model.pane.location == Location::Trash);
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
    let trash_row = sidebar_shortcut(ws, trash, in_trash, cx)
        .map(|row| trash_drop_target(row, sidebar_drop_highlight(p), cx));
    v_flex()
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .p(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .child(home_row)
        .child(trash_row)
        .children(ordered_sections)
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
    let p = ws.palette();
    let wp = WidgetPalette::of(cx);
    list_row(id, &wp, active)
        .w_full()
        .h(ws.ui_px(30.))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .rounded(ws.radius())
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.navigate_pane(target.clone(), window, cx);
        }))
        .child(sidebar_row_icon(ws, icon, active, p.text_secondary, p))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child(label),
        )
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
    sidebar_nav_row(ws, ("sb-known", i), folder.path.clone(), active, cx)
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
        .child(sidebar_row_icon(
            ws,
            known_folder_icon(kind),
            active,
            p.text_secondary,
            p,
        ))
        .child(sidebar_row_label(label, active, p))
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
                ws.locked_luks_volumes
                    .iter()
                    .enumerate()
                    .map(|(i, luks)| render_locked_luks_row(ws, i, luks, cx)),
            )
        })
}

/// A mounted drive: opens on click, has a context menu, shows its name over a usage bar.
fn render_drive_row(
    ws: &Workspace,
    i: usize,
    vol: &VolumeInfo,
    active: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    let vol_ctx = vol.clone();
    sidebar_nav_row(ws, ("sb-drive", i), vol.root_path.clone(), active, cx)
        .h(ws.ui_px(36.))
        .map(|row| open_menu_on_right_click(row, ContextMenuTarget::Volume(vol_ctx), cx))
        .child(sidebar_row_icon(
            ws,
            drive_kind_icon(vol.kind),
            active,
            p.text_secondary,
            p,
        ))
        .child(drive_name_and_usage(vol, active, p))
}

/// The drive name above a thin bar filled to its used fraction.
fn drive_name_and_usage(vol: &VolumeInfo, active: bool, p: Palette) -> impl IntoElement + use<> {
    let frac = vol.used_fraction();
    let bar_hex = usage_bar_color(frac, p);
    let title: SharedString = vol.display_name().into();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(3.))
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .text_color(if active {
                    solid(p.text_primary)
                } else {
                    solid(p.text_secondary)
                })
                .child(title),
        )
        .child(
            div()
                .w_full()
                .h(px(2.))
                .rounded(px(1.))
                .bg(solid(p.border_subtle))
                .overflow_hidden()
                .child(div().h_full().w(relative(frac)).bg(solid(bar_hex))),
        )
}

/// A LUKS volume not yet unlocked: a click asks for its passphrase.
fn render_locked_luks_row(
    ws: &Workspace,
    i: usize,
    luks: &LockedLuksVolume,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = ws.palette();
    let title: SharedString = luks.display_title().into();
    let luks_click = luks.clone();
    let wp = WidgetPalette::of(cx);
    h_flex()
        .id(("sb-luks", i))
        .w_full()
        .h(ws.ui_px(30.))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .items_center()
        .rounded(ws.radius())
        .cursor_pointer()
        .hover(move |s| s.bg(wp.hover))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.open_luks_unlock_prompt(luks_click.clone(), window, cx);
            }),
        )
        .child(chrome_icon(ws, LucideIcon::Lock, ICON_SIZE).text_color(solid(p.status_warning)))
        .child(sidebar_row_label(title, false, p))
        .child(luks_badge(ws, p))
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
    path: PathBuf,
    active: bool,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let path_mid = path.clone();
    let destination = drop_destination(&path);
    let p = ws.palette();
    let wp = WidgetPalette::of(cx);
    list_row(id, &wp, active)
        .when(destination.is_none(), |row| row.opacity(0.45))
        .w_full()
        .h(ws.ui_px(30.))
        .px(ws.ui_px(8.))
        .gap(ws.ui_px(8.))
        .rounded(ws.radius())
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.navigate_pane(Location::local(&path), window, cx);
            }),
        )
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

    sidebar_nav_row(ws, ("sb-pinned", i), path.clone(), active, cx)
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
        .child(sidebar_row_icon(
            ws,
            LucideIcon::Pin,
            active,
            p.text_muted,
            p,
        ))
        .child(sidebar_row_label(name, active, p))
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
    sidebar_nav_row(ws, ("sb-gtk-bm", gi), path, active, cx)
        .map(|row| open_menu_on_right_click(row, ContextMenuTarget::BookmarkFolder(path_menu), cx))
        .child(sidebar_row_icon(
            ws,
            LucideIcon::Folder,
            active,
            p.text_muted,
            p,
        ))
        .child(sidebar_row_label(label.into(), active, p))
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

/// Row icon: accent colour when the row is the current location, `inactive_hex` otherwise.
fn sidebar_row_icon(
    ws: &Workspace,
    icon: LucideIcon,
    active: bool,
    inactive_hex: u32,
    p: Palette,
) -> impl IntoElement {
    chrome_icon(ws, icon, ICON_SIZE).text_color(solid(if active {
        p.accent_primary
    } else {
        inactive_hex
    }))
}

fn sidebar_row_label(text: SharedString, active: bool, p: Palette) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_xs()
        .text_color(solid(if active {
            p.text_primary
        } else {
            p.text_secondary
        }))
        .child(text)
}

#[cfg(test)]
mod tests;
