//! Miller columns use the pane's compact list for the interactive middle column.
use std::ops::Range;

use file_manager_core::PaneModel;
use gpui_kit::{AnyElement, DefiniteLength, Div, relative, uniform_list};

use super::*;
use crate::theme::soft_tint;
use crate::ui::inline_preview::render_inline_preview;
use crate::ui::views::{render_compact_entry_name, render_compact_view};
use gpui_kit::component::ActiveTheme as _;

#[derive(Debug, Clone, Copy)]
pub(super) enum ColumnSide {
    Parent,
    Preview,
}

#[derive(Clone, PartialEq, Eq)]
enum Request {
    Directory {
        path: PathBuf,
        sort: SortSpec,
        show_hidden: bool,
    },
    File {
        path: PathBuf,
        kind: FileKind,
    },
}

pub(super) enum ColumnContent {
    Listing(Result<Vec<FileEntry>, String>),
    Preview(PreviewPayload),
}

#[derive(Default)]
struct ColumnSlot {
    key: Option<(u64, Request)>,
    generation: u64,
    content: Option<ColumnContent>,
    /// Follows the listed folder, so a change there shows without a reload of the pane.
    watcher: Option<DirectoryWatcher>,
}

impl ColumnSlot {
    fn request(
        &mut self,
        load_generation: u64,
        request: Option<Request>,
    ) -> Option<(u64, Request)> {
        let key = request.map(|request| (load_generation, request));
        if self.key == key {
            return None;
        }
        let same_request = self.key.as_ref().map(|(_, r)| r) == key.as_ref().map(|(_, r)| r);
        self.key = key;
        if same_request {
            // The pane reloaded (a change in its folder): the column shows its content and
            // keeps its watcher while the fresh one loads, instead of going blank.
            return self.reload();
        }
        self.generation = self.generation.wrapping_add(1);
        self.content = None;
        self.watcher = None;
        self.key
            .as_ref()
            .map(|(_, request)| (self.generation, request.clone()))
    }

    /// The same request again, under a new generation; the old content shows until it lands.
    fn reload(&mut self) -> Option<(u64, Request)> {
        let (_, request) = self.key.as_ref()?;
        self.generation = self.generation.wrapping_add(1);
        Some((self.generation, request.clone()))
    }

    fn accept(&mut self, generation: u64, content: ColumnContent) -> bool {
        if self.generation != generation || self.key.is_none() {
            return false;
        }
        self.content = Some(content);
        true
    }
}

#[derive(Default)]
pub(super) struct ColumnsState {
    parent: ColumnSlot,
    preview: ColumnSlot,
    parent_scroll: UniformListScrollHandle,
    preview_scroll: UniformListScrollHandle,
}

impl ColumnsState {
    fn slot(&self, column: ColumnSide) -> &ColumnSlot {
        match column {
            ColumnSide::Parent => &self.parent,
            ColumnSide::Preview => &self.preview,
        }
    }

    fn slot_mut(&mut self, column: ColumnSide) -> &mut ColumnSlot {
        match column {
            ColumnSide::Parent => &mut self.parent,
            ColumnSide::Preview => &mut self.preview,
        }
    }

    fn scroll(&self, column: ColumnSide) -> &UniformListScrollHandle {
        match column {
            ColumnSide::Parent => &self.parent_scroll,
            ColumnSide::Preview => &self.preview_scroll,
        }
    }
}

fn directory_request(pane: &PaneModel, path: PathBuf) -> Request {
    Request::Directory {
        path,
        sort: pane.sort,
        show_hidden: pane.show_hidden,
    }
}

fn requests(pane: &PaneModel) -> (Option<Request>, Option<Request>) {
    if pane.view_mode.for_location(&pane.location) != ViewMode::Columns {
        return (None, None);
    }
    let parent = pane.location.parent().and_then(|location| {
        location
            .as_local_path()
            .map(|path| directory_request(pane, path.to_path_buf()))
    });
    // While a new folder loads its selection is empty; a reload keeps the selected item.
    let preview = pane.primary_selected_entry().and_then(|entry| {
        let path = entry.location.as_local_path()?.to_path_buf();
        Some(if entry.is_dir() {
            directory_request(pane, path)
        } else {
            Request::File {
                path,
                kind: entry.kind,
            }
        })
    });
    (parent, preview)
}

fn load_listing(
    path: PathBuf,
    sort: SortSpec,
    show_hidden: bool,
) -> Result<Vec<FileEntry>, String> {
    let mut entries = file_manager_vfs::list_location(&Location::local(path))?;
    if !show_hidden {
        entries.retain(|entry| !entry.is_hidden());
    }
    sort_entries(&mut entries, sort);
    Ok(entries)
}

fn load_column(request: Request, worker: ShellWorker, palette: Palette) -> ColumnContent {
    match request {
        Request::Directory {
            path,
            sort,
            show_hidden,
        } => ColumnContent::Listing(load_listing(path, sort, show_hidden)),
        Request::File { path, kind } => {
            ColumnContent::Preview(load_preview_blocking(path, kind, worker, palette))
        }
    }
}

impl Workspace {
    // Synchronize the visible pane. The request keys make repeated renders inexpensive.
    pub(super) fn sync_columns(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.model.id;
        let pane = &tab.model.pane;
        let pane_id = pane.id;
        let load_generation = pane.load_generation;
        let (parent, preview) = requests(pane);
        let state = &mut tab.ui.columns;
        let jobs: Vec<_> = [(ColumnSide::Parent, parent), (ColumnSide::Preview, preview)]
            .into_iter()
            .filter_map(|(column, request)| {
                let slot = state.slot_mut(column);
                let (generation, request) = slot.request(load_generation, request)?;
                // A reload keeps the content on show and its scroll position; a folder not
                // watched yet, or no longer (it could not be read, or was made again), is
                // watched.
                let unwatched = slot
                    .watcher
                    .as_ref()
                    .is_none_or(|watcher| !watcher.watches_current_folder());
                let shown = slot.content.is_some();
                if !shown {
                    state.scroll(column).scroll_to_item(0, ScrollStrategy::Top);
                }
                Some((column, generation, request, unwatched))
            })
            .collect();
        for (column, generation, request, unwatched) in jobs {
            if unwatched && let Request::Directory { path, .. } = &request {
                self.watch_column_folder(tab_id, column, path.clone(), cx);
            }
            self.spawn_column_load(tab_id, pane_id, column, generation, request);
        }
    }

    fn watch_column_folder(
        &mut self,
        tab_id: Uuid,
        column: ColumnSide,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let tx = self.bg_tx.clone();
        // A folder whose listing is denied is watched through its parent, so restored
        // access is reported; None means there is nothing to watch.
        let watcher = DirectoryWatcher::start_listing(path, move |_| {
            let _ = tx.unbounded_send(BgEvent::Listing(ListingEvent::ColumnFolderChanged {
                tab_id,
                column,
            }));
        });
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.model.id == tab_id) else {
            return;
        };
        match watcher {
            Ok(watcher) => tab.ui.columns.slot_mut(column).watcher = watcher,
            Err(err) => self.show_toast(
                format!("Changes made outside will not show in this column until F5: {err}"),
                ToastKind::Error,
                cx,
            ),
        }
    }

    pub(super) fn reload_column(
        &mut self,
        tab_id: Uuid,
        column: ColumnSide,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.model.id == tab_id) else {
            return;
        };
        let pane_id = tab.model.pane.id;
        let slot = tab.ui.columns.slot_mut(column);
        let Some((generation, request)) = slot.reload() else {
            return;
        };
        // A watcher in the parent (access was denied) or on a replaced folder cannot
        // report changes inside; rebind it before reloading, so later changes are seen.
        let needs_rebind = slot
            .watcher
            .as_ref()
            .is_some_and(|watcher| !watcher.watches_current_folder());
        if needs_rebind && let Request::Directory { path, .. } = &request {
            self.watch_column_folder(tab_id, column, path.clone(), cx);
        }
        self.spawn_column_load(tab_id, pane_id, column, generation, request);
    }

    fn spawn_column_load(
        &self,
        tab_id: Uuid,
        pane_id: Uuid,
        column: ColumnSide,
        generation: u64,
        request: Request,
    ) {
        let tx = self.bg_tx.clone();
        let worker = self.shell_worker.clone();
        let palette = self.palette();
        tokio_runtime().spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || load_column(request, worker, palette)).await;
            let content = result.unwrap_or_else(|error| {
                ColumnContent::Listing(Err(format!("Column worker failed: {error}")))
            });
            let _ = tx.unbounded_send(BgEvent::Listing(ListingEvent::ColumnLoaded {
                tab_id,
                pane_id,
                column,
                generation,
                content,
            }));
        });
    }

    pub(super) fn apply_column_result(
        &mut self,
        tab_id: Uuid,
        pane_id: Uuid,
        column: ColumnSide,
        generation: u64,
        content: ColumnContent,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.model.id == tab_id) else {
            return;
        };
        let pane = &tab.model.pane;
        if pane.id != pane_id {
            return;
        }
        let current = pane.location.clone();
        let (parent, preview) = requests(pane);
        let request = match column {
            ColumnSide::Parent => parent,
            ColumnSide::Preview => preview,
        };
        let key = request.map(|request| (pane.load_generation, request));
        let state = &mut tab.ui.columns;
        let slot = state.slot_mut(column);
        if slot.key != key || !slot.accept(generation, content) {
            return;
        }
        if let ColumnSide::Parent = column
            && let Some(ColumnContent::Listing(Ok(entries))) = &slot.content
            && let Some(index) = entries.iter().position(|entry| entry.location == current)
        {
            state
                .parent_scroll
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        cx.notify();
    }

    pub(super) fn columns_active(&self) -> bool {
        self.active_view_mode() == Some(ViewMode::Columns)
    }

    /// The view the active pane shows (a location can force one).
    pub(super) fn active_view_mode(&self) -> Option<ViewMode> {
        let pane = &self.active_tab()?.model.pane;
        Some(pane.view_mode.for_location(&pane.location))
    }
}

pub(crate) fn render_columns_view(
    ws: &Workspace,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    h_flex()
        .size_full()
        .overflow_hidden()
        .child(column_slot(relative(0.2), p).child(render_column(ws, ColumnSide::Parent, p, cx)))
        .child(column_slot(relative(0.3), p).child(render_compact_view(ws, p, cx)))
        .child(
            div()
                .flex_1()
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .child(render_column(ws, ColumnSide::Preview, p, cx)),
        )
}

/// A fixed-width column of the view with a divider on its right.
fn column_slot(width: DefiniteLength, p: Palette) -> Div {
    div()
        .w(width)
        .h_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .border_r_1()
        .border_color(p.border_cut())
}

fn render_column(
    ws: &Workspace,
    column: ColumnSide,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let Some(tab) = ws.active_tab() else {
        return div().into_any_element();
    };
    let id = column_id(column);
    div()
        .id(id)
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .bg(p.canvas_bg())
        .child(render_column_body(ws, tab, column, p, cx))
        .into_any_element()
}

fn column_id(column: ColumnSide) -> &'static str {
    match column {
        ColumnSide::Parent => "columns-parent",
        ColumnSide::Preview => "columns-preview",
    }
}

/// The listing, preview, message or nothing that the column's slot holds.
fn render_column_body(
    ws: &Workspace,
    tab: &TabUiState,
    column: ColumnSide,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let state = &tab.ui.columns;
    let slot = state.slot(column);
    match &slot.content {
        Some(ColumnContent::Listing(Ok(entries))) if !entries.is_empty() => uniform_list(
            column_id(column),
            entries.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                render_listing_rows(this, column, range, p, cx)
            }),
        )
        .track_scroll(state.scroll(column))
        .size_full()
        .into_any_element(),
        Some(ColumnContent::Listing(Ok(_))) => column_message(p, "Empty folder"),
        Some(ColumnContent::Listing(Err(error))) => column_message(p, error),
        Some(ColumnContent::Preview(payload)) => render_file_preview(
            &tab.model.pane,
            payload,
            slot.generation,
            ws.settings.size_unit,
            p,
            cx,
        ),
        None if slot.key.is_some() => column_message(p, "Loading…"),
        None => div().into_any_element(),
    }
}

fn column_message(p: Palette, message: &str) -> AnyElement {
    div()
        .p_2()
        .text_xs()
        .text_color(solid(p.text_muted))
        .child(message.to_string())
        .into_any_element()
}

fn render_file_preview(
    pane: &PaneModel,
    payload: &PreviewPayload,
    generation: u64,
    unit: SizeUnit,
    p: Palette,
    cx: &gpui_kit::App,
) -> AnyElement {
    let Some(entry) = pane.primary_selected_entry() else {
        return div().into_any_element();
    };
    v_flex()
        .size_full()
        .p_2()
        .gap_2()
        .min_w_0()
        .overflow_hidden()
        .child(render_inline_preview(
            payload, generation, entry.kind, unit, p, cx,
        ))
        .child(
            crate::ui::file_name_label(entry.name.clone())
                .text_xs()
                .text_color(solid(p.text_secondary)),
        )
        .into_any_element()
}

fn render_listing_rows(
    ws: &mut Workspace,
    column: ColumnSide,
    range: Range<usize>,
    p: Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let Some(tab) = ws.active_tab() else {
        return Vec::new();
    };
    let Some(ColumnContent::Listing(Ok(entries))) = &tab.ui.columns.slot(column).content else {
        return Vec::new();
    };
    let parent = matches!(column, ColumnSide::Parent);
    let items: Vec<_> = range
        .filter_map(|index| {
            let entry = entries.get(index)?;
            let selected = parent && tab.model.pane.location == entry.location;
            Some((index, entry.clone(), selected))
        })
        .collect();
    items
        .into_iter()
        .map(|(index, entry, selected)| {
            let row = render_listing_row(ws, &entry, selected, p, cx);
            if !parent || selected {
                return row.into_any_element();
            }
            let (target, select) = parent_row_target(&entry);
            row.id(("parent-entry", index))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.navigate_pane_selecting(target.clone(), select.clone(), window, cx);
                }))
                .into_any_element()
        })
        .collect()
}

/// Enter a sibling folder directly. For a file, show it selected in its own folder.
fn parent_row_target(entry: &FileEntry) -> (Location, Option<Location>) {
    if let Location::Local(path) = &entry.location
        && !entry.is_dir()
    {
        return parent_selecting(path);
    }
    (entry.location.clone(), None)
}

fn render_listing_row(
    ws: &mut Workspace,
    entry: &FileEntry,
    selected: bool,
    p: Palette,
    cx: &gpui_kit::App,
) -> Div {
    let sys_icon = ws.get_or_request_entry_icon(entry, 32);
    div()
        .w_full()
        .h(px(ws.compact_row_height()))
        .px(px(6.))
        .child(
            h_flex()
                .size_full()
                .px_2p5()
                .items_center()
                .rounded(cx.theme().radius)
                .bg(if selected {
                    soft_tint(p.accent_primary, if p.is_dark { 0.16 } else { 0.12 })
                } else {
                    p.row_even_bg()
                })
                .child(render_compact_entry_name(ws, entry, sys_icon, p, cx)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_click_enters_a_folder_but_selects_a_file_for_preview() {
        let parent = std::env::temp_dir().join(format!("fm-parent-{}", Uuid::new_v4()));
        let folder = parent.join("other");
        use std::os::unix::ffi::OsStrExt;
        std::fs::create_dir_all(&folder).unwrap();
        for raw in [b"note-\x80.txt", b"note-\x81.txt"] {
            std::fs::write(parent.join(std::ffi::OsStr::from_bytes(raw)), raw).unwrap();
        }
        let entries = load_listing(parent.clone(), SortSpec::default(), false).unwrap();
        std::fs::remove_dir_all(&parent).unwrap();
        assert_eq!(
            parent_row_target(&entries[0]),
            (Location::local(folder), None)
        );
        assert_eq!(entries[1].name, entries[2].name);
        let file = entries[2].location.as_local_path().unwrap().to_owned();
        let (target, select) = parent_row_target(&entries[2]);
        assert_eq!(target, Location::local(&parent));
        let mut pane = PaneModel::new(target, ViewMode::Columns, false);
        pane.pending_selection = select.into_iter().collect();
        pane.set_entries(entries);
        assert_eq!(pane.selected_entries().len(), 1);
        assert!(matches!(requests(&pane).1, Some(Request::File { path, .. }) if path == file));
    }

    #[test]
    fn directory_preview_follows_the_pane_sort_and_hidden_setting() {
        let root = std::env::temp_dir().join(format!("fm-columns-{}", Uuid::new_v4()));
        let folder = root.join("selected");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, body) in [
            ("zeta", "zz"),
            ("alpha", "a"),
            ("middle", "mmm"),
            (".hidden", "hhhh"),
        ] {
            std::fs::write(folder.join(name), body).unwrap();
        }
        let mut pane = PaneModel::new(Location::local(&root), ViewMode::Columns, false);
        pane.set_entries(file_manager_vfs::local::list_local_dir(&root).unwrap());
        pane.selection.select_only(0);
        assert_eq!(preview_names(&pane), ["alpha", "middle", "zeta"]);
        pane.sort.toggle_column(SortColumn::Size);
        assert_eq!(preview_names(&pane), ["middle", "zeta", "alpha"]);
        pane.show_hidden = true;
        assert_eq!(preview_names(&pane), [".hidden", "middle", "zeta", "alpha"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn preview_names(pane: &PaneModel) -> Vec<String> {
        let Some(Request::Directory {
            path,
            sort,
            show_hidden,
        }) = requests(pane).1
        else {
            panic!("expected a directory preview");
        };
        load_listing(path, sort, show_hidden)
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect()
    }

    #[test]
    fn columns_slots_reject_replaced_requests() {
        let mut slot = ColumnSlot::default();
        let first = Request::File {
            path: PathBuf::from("alpha.txt"),
            kind: FileKind::Document,
        };
        let second = Request::File {
            path: PathBuf::from("beta.txt"),
            kind: FileKind::Document,
        };
        let (old_generation, _) = slot.request(1, Some(first)).unwrap();
        let (new_generation, _) = slot.request(1, Some(second.clone())).unwrap();
        assert!(slot.request(1, Some(second)).is_none());
        assert!(!slot.accept(
            old_generation,
            ColumnContent::Preview(PreviewPayload::Loading)
        ));
        assert!(slot.accept(
            new_generation,
            ColumnContent::Preview(PreviewPayload::Loading)
        ));
        slot.request(2, None);
        assert!(!slot.accept(
            new_generation,
            ColumnContent::Preview(PreviewPayload::Loading)
        ));
    }

    /// A reload of the pane asks the same column again: the column keeps what it shows until
    /// the new content lands, and the old answer is dropped.
    #[test]
    fn a_pane_reload_keeps_the_column_content_until_the_new_one_lands() {
        let mut slot = ColumnSlot::default();
        let file = Request::File {
            path: PathBuf::from("alpha.txt"),
            kind: FileKind::Document,
        };
        let (first, _) = slot.request(1, Some(file.clone())).unwrap();
        assert!(slot.accept(first, ColumnContent::Preview(PreviewPayload::Loading)));
        let (second, _) = slot.request(2, Some(file)).unwrap();
        assert!(slot.content.is_some(), "shown until the reload lands");
        assert!(!slot.accept(first, ColumnContent::Preview(PreviewPayload::Loading)));
        assert!(slot.accept(second, ColumnContent::Preview(PreviewPayload::Loading)));
    }
}
