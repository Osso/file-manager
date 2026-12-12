use crate::ui::modals::{modal_backdrop, modal_card};
use crate::ui::views::{RowIconAppearance, render_row_entry_icon};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use file_manager_core::{FileEntry, SearchScope, SizeUnit};
use gpui_kit::{
    Context, Div, Entity, KeyDownEvent, MouseButton, MouseDownEvent, RenderImage, SharedString,
    Stateful, UniformListScrollHandle, Window,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _, Size, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::*,
    px, uniform_list,
};

use crate::theme::{
    Palette, file_kind_visual, format_size, format_timestamp, full_hit_input, soft_tint, solid,
};
use crate::ui::workspace::{ToggleSearchScope, Workspace};
use gpui_kit::component::ActiveTheme as _;

/// Interactive state for the `Ctrl+K` Global Search overlay.
pub struct GlobalSearchState {
    pub input: Entity<InputState>,
    pub scroll_handle: UniformListScrollHandle,
    pub scope: SearchScope,
    pub active_folder: Option<PathBuf>,
    pub query_text: String,
    pub results: Vec<FileEntry>,
    /// The match count, "801+" when the search stopped before counting all.
    pub total_text: String,
    pub elapsed_ms: u64,
    pub truncated: bool,
    /// "3 folders not fully searched" after a read error or the depth limit.
    pub unreadable_note: Option<String>,
    pub searching: bool,
    /// The error toast of the last search, dismissed when the query is edited.
    pub error_toast: Option<u64>,
    pub selected_idx: usize,
    pub generation: u64,
    pub cancel_flag: Arc<AtomicBool>,
}

impl GlobalSearchState {
    /// No query yet, searching `active_folder` when there is one, else everywhere.
    pub fn new(input: Entity<InputState>, active_folder: Option<PathBuf>, generation: u64) -> Self {
        Self {
            input,
            scroll_handle: UniformListScrollHandle::new(),
            scope: active_folder
                .clone()
                .map_or(SearchScope::Global, SearchScope::Folder),
            active_folder,
            query_text: String::new(),
            results: Vec::new(),
            total_text: String::new(),
            elapsed_ms: 0,
            truncated: false,
            unreadable_note: None,
            searching: false,
            error_toast: None,
            selected_idx: 0,
            generation,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// No results, no counts and no search running, as after a query that is empty or could not
    /// run: the status line must not keep the previous search's "Showing N of M" or its time.
    pub fn clear_results(&mut self) {
        self.searching = false;
        self.results.clear();
        self.total_text.clear();
        self.elapsed_ms = 0;
        self.truncated = false;
        self.unreadable_note = None;
    }
}

/// Renders the Everything-style `Ctrl+K` Global Search modal with scope switching and
/// virtualized hit rows.
pub fn render_global_search_modal(
    ws: &Workspace,
    state: &GlobalSearchState,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = ws.palette();
    div()
        .id("global-search-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(76.))
        .occlude()
        .key_context("GlobalSearch")
        .on_action(cx.listener(|this, _: &ToggleSearchScope, _, cx| {
            this.toggle_global_search_scope(cx);
        }))
        .on_key_down(cx.listener(handle_search_key))
        .child(modal_backdrop(
            "global-search-backdrop",
            p,
            cx,
            |this, window, cx| this.close_global_search(window, cx),
        ))
        .child(render_search_card(state, p, cx))
}

/// Up / Down move the selection, Escape closes, Alt+Enter shows the hit in its folder.
fn handle_search_key(
    this: &mut Workspace,
    ev: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match ev.keystroke.key.as_str() {
        "up" => this.move_global_search_selection(-1, cx),
        "down" => this.move_global_search_selection(1, cx),
        "escape" => this.close_global_search(window, cx),
        "enter" if ev.keystroke.modifiers.alt => this.reveal_global_search_selected(window, cx),
        _ => return,
    }
    cx.stop_propagation();
}

/// The card: query bar, status line, hits and the shortcut line.
fn render_search_card(
    state: &GlobalSearchState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    modal_card("global-search-card", 760., p, cx)
        .relative()
        .h(px(540.))
        .child(render_search_bar(state, p, cx))
        .child(render_status_strip(state, p, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(solid(p.bg_base))
                .child(render_results(state, p, cx)),
        )
        .child(render_shortcut_line(p))
}

fn render_shortcut_line(p: Palette) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(32.))
        .px_3p5()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(solid(p.bg_elevated))
        .border_t_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child("↑ / ↓ Navigate   •   Enter Open   •   Alt+Enter Show in Folder   •   Shift+Enter Open in Tab   •   Tab Scope   •   Esc Close"),
        )
}

/// Query input, Everywhere / current-folder scope switch, and close button.
fn render_search_bar(
    state: &GlobalSearchState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(48.))
        .px_3p5()
        .gap_2p5()
        .flex_shrink_0()
        .items_center()
        .bg(solid(p.bg_elevated))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
            Icon::new(LucideIcon::Search)
                .small()
                .text_color(solid(p.accent_primary)),
        )
        .child(
            full_hit_input(
                "global-search-input-hit",
                &state.input,
                Input::new(&state.input)
                    .with_size(Size::Small)
                    .appearance(false),
            )
            .flex_1()
            .min_w_0(),
        )
        .child(render_scope_switch(state, p, cx))
        .child(
            Button::new("gs-close")
                .with_size(Size::XSmall)
                .ghost()
                .icon(LucideIcon::X)
                .on_click(cx.listener(|this, _, window, cx| this.close_global_search(window, cx))),
        )
}

/// Everywhere, and the current folder's name when the search opened on a folder.
fn render_scope_switch(
    state: &GlobalSearchState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let is_global = matches!(state.scope, SearchScope::Global);
    let folder_chip = state
        .active_folder
        .clone()
        .map(|dir| folder_scope_chip(dir, !is_global, p, cx));
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .p_0p5()
        .rounded(cx.theme().radius)
        .bg(solid(p.bg_base))
        .border_1()
        .border_color(solid(p.border_subtle))
        .child(
            scope_chip("gs-scope-global", is_global, p)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_global_search_scope(SearchScope::Global, cx);
                }))
                .child("Everywhere"),
        )
        .children(folder_chip)
}

/// The current folder's scope chip, labelled with its name.
fn folder_scope_chip(
    dir: PathBuf,
    active: bool,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let label: SharedString = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Current Folder".to_string())
        .into();
    scope_chip("gs-scope-folder", active, p)
        .max_w(px(130.))
        .truncate()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_global_search_scope(SearchScope::Folder(dir.clone()), cx);
        }))
        .child(label)
}

fn scope_chip(id: &'static str, active: bool, p: Palette) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded(px(3.))
        .cursor_pointer()
        .text_size(px(13.))
        .font_medium()
        .bg(if active {
            soft_tint(p.accent_primary, 0.16)
        } else {
            gpui_kit::transparent_black()
        })
        .text_color(solid(if active {
            p.accent_primary
        } else {
            p.text_muted
        }))
}

/// Query syntax hint or match count, plus "Open in Tab" once a query is entered.
fn render_status_strip(
    state: &GlobalSearchState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let has_query = !state.query_text.trim().is_empty();
    h_flex()
        .w_full()
        .h(px(34.))
        .px_3p5()
        .gap_2()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .bg(solid(p.bg_surface))
        .border_b_1()
        .border_color(solid(p.border_subtle))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(solid(p.text_muted))
                .child(status_summary(state)),
        )
        .when(has_query, |el| el.child(render_open_in_tab_button(p, cx)))
}

/// The query syntax before a query, then "Searching..." or the match count and any note.
fn status_summary(state: &GlobalSearchState) -> SharedString {
    if state.query_text.trim().is_empty() {
        return "Syntax: ext:rs;toml  •  size:>10mb  •  dir:  •  file:  •  !exclude  •  /regex/"
            .into();
    }
    if state.searching {
        return "Searching...".into();
    }
    let counts = if state.truncated {
        format!(
            "Showing {} of {} matches ({} ms)",
            state.results.len(),
            state.total_text,
            state.elapsed_ms
        )
    } else if state.results.len() == 1 {
        format!("1 match ({} ms)", state.elapsed_ms)
    } else {
        format!("{} matches ({} ms)", state.results.len(), state.elapsed_ms)
    };
    match &state.unreadable_note {
        Some(note) => format!("{counts}  •  {note}").into(),
        None => counts.into(),
    }
}

fn render_open_in_tab_button(p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id("gs-open-tab")
        .flex_shrink_0()
        .px_2()
        .py_0p5()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .bg(solid(p.bg_elevated))
        .border_1()
        .border_color(solid(p.border_subtle))
        .text_size(px(12.))
        .font_medium()
        .text_color(solid(p.text_primary))
        .hover(move |s| s.bg(solid(p.bg_hover)))
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_global_search_in_tab(window, cx);
        }))
        .child("Open in Tab")
}

/// Syntax help before a query, "No matches" after an empty search, else the virtualized hits.
fn render_results(
    state: &GlobalSearchState,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> gpui_kit::AnyElement {
    let has_query = !state.query_text.trim().is_empty();
    let result_count = state.results.len();
    let searching = state.searching;
    if !has_query {
        render_search_hint(p).into_any_element()
    } else if result_count == 0 && !searching {
        render_no_matches(p).into_any_element()
    } else {
        uniform_list(
            "global-search-results-list",
            result_count,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                render_search_result_rows(this, range, cx)
            }),
        )
        .track_scroll(&state.scroll_handle)
        .size_full()
        .into_any_element()
    }
}

fn render_search_hint(p: Palette) -> impl IntoElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_1p5()
        .px_6()
        .child(
            Icon::new(LucideIcon::Search)
                .large()
                .text_color(solid(p.text_muted)),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child("Instant Global File Search"),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child("Type any filename or combine filters like ext:rs, size:>50mb, dir:, !target, or /regex/."),
        )
}

fn render_no_matches(p: Palette) -> impl IntoElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(solid(p.text_primary))
                .child("No matches found"),
        )
        .child(
            div()
                .text_xs()
                .text_color(solid(p.text_muted))
                .child("Try broadening your search terms or switching scope to Everywhere."),
        )
}

fn render_search_result_rows(
    ws: &mut Workspace,
    range: Range<usize>,
    cx: &mut Context<Workspace>,
) -> Vec<gpui_kit::AnyElement> {
    let p = ws.palette();
    let unit = ws.settings.size_unit;
    let mut visible_items = Vec::with_capacity(range.len());
    if let Some(state) = ws.global_search.as_ref() {
        let selected_idx = state.selected_idx;
        for idx in range {
            if let Some(entry) = state.results.get(idx) {
                visible_items.push((idx, entry.clone(), idx == selected_idx));
            }
        }
    }

    let mut sys_icons = Vec::with_capacity(visible_items.len());
    for (_, entry, _) in &visible_items {
        sys_icons.push(ws.get_or_request_entry_icon(entry, 32));
    }

    visible_items
        .into_iter()
        .zip(sys_icons)
        .map(|((idx, entry, selected), sys_icon)| {
            render_search_result_row(idx, &entry, selected, sys_icon, unit, p, cx)
                .into_any_element()
        })
        .collect()
}

/// One hit: icon, name over parent folder, size over date, and a reveal-in-pane button.
/// Double-click opens it.
fn render_search_result_row(
    idx: usize,
    entry: &FileEntry,
    selected: bool,
    sys_icon: Option<Arc<RenderImage>>,
    unit: SizeUnit,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let has_folder = entry.location.as_local_path().is_some();
    let (bg, border) = if selected {
        let tint = if p.is_dark { 0.16 } else { 0.12 };
        (soft_tint(p.accent_primary, tint), solid(p.accent_primary))
    } else {
        (solid(p.bg_base), solid(p.border_subtle))
    };
    h_flex()
        .id(("gs-row", idx))
        .w_full()
        .h(px(50.))
        .px_3()
        .gap_2p5()
        .items_center()
        .cursor_pointer()
        .bg(bg)
        .border_b_1()
        .border_color(border)
        .hover(move |s| if selected { s } else { s.bg(solid(p.bg_hover)) })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                this.click_global_search_row(idx, ev, window, cx);
            }),
        )
        .child(render_hit_icon(entry, sys_icon, p))
        .child(render_name_and_folder(entry, p))
        .child(render_size_and_date(entry, unit, p))
        .when(has_folder, |el| el.child(render_reveal_button(idx, p, cx)))
}

/// The hit's system icon, else the icon of its kind.
fn render_hit_icon(
    entry: &FileEntry,
    sys_icon: Option<Arc<RenderImage>>,
    p: Palette,
) -> impl IntoElement {
    let (icon, icon_hex) = file_kind_visual(entry.kind, p);
    render_row_entry_icon(
        sys_icon,
        RowIconAppearance {
            fallback_icon: icon,
            icon_hex,
            px_size: 16.,
            small: true,
            is_hidden: false,
            is_cut: false,
        },
        p,
    )
}

/// The hit's name over the folder it is in.
fn render_name_and_folder(entry: &FileEntry, p: Palette) -> impl IntoElement {
    let name: SharedString = entry.name.clone().into();
    let parent_dir: SharedString = entry
        .location
        .as_local_path()
        .and_then(|path| path.parent())
        .map(|par| par.display().to_string())
        .unwrap_or_default()
        .into();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            crate::ui::file_name_label(name)
                .text_xs()
                .font_semibold()
                .text_color(solid(p.text_primary)),
        )
        .child(
            div()
                .truncate()
                .text_size(px(12.))
                .text_color(solid(p.text_muted))
                .child(parent_dir),
        )
}

/// The hit's size ("Folder" for a folder) over its modification date.
fn render_size_and_date(entry: &FileEntry, unit: SizeUnit, p: Palette) -> impl IntoElement {
    let size_label: SharedString = match entry.size {
        Some(bytes) => format_size(bytes, unit).into(),
        None => "Folder".into(),
    };
    let mod_label: SharedString = format_timestamp(entry.modified_secs).into();
    v_flex()
        .flex_shrink_0()
        .items_end()
        .gap_0p5()
        .child(
            div()
                .text_size(px(13.))
                .text_color(solid(p.text_secondary))
                .child(size_label),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(solid(p.text_muted))
                .child(mod_label),
        )
}

/// Folder button that closes the search and shows the hit in its folder.
fn render_reveal_button(idx: usize, p: Palette, cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id(("gs-reveal", idx))
        .w(px(24.))
        .h(px(24.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .text_color(solid(p.text_muted))
        .hover(move |s| {
            s.bg(solid(p.bg_elevated))
                .text_color(solid(p.accent_primary))
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                window.prevent_default();
                if let Some(gs) = this.global_search.as_mut() {
                    gs.selected_idx = idx;
                }
                this.reveal_global_search_selected(window, cx);
            }),
        )
        .child(Icon::new(LucideIcon::FolderOpen).xsmall())
}
