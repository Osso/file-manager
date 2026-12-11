//! Command palette state and execution.

use super::*;
use crate::ui::command_palette::{PaletteCommand, PaletteContext, PaletteItem, palette_row_of};

impl Workspace {
    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlays();

        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command... (search, rename, zip, theme)")
        });
        input.update(cx, |s, cx| s.focus(window, cx));

        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let q = state.read(cx).value().to_string();
                    if let Some(cp) = this.command_palette.as_mut() {
                        cp.query = q;
                        cp.selected_idx = 0;
                        cp.scroll.set_offset(gpui_kit::Point::default());
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.execute_selected_palette_command(window, cx);
                }
                _ => {}
            },
        );

        self.command_palette_subs = vec![sub];
        self.command_palette = Some(CommandPaletteState {
            input,
            query: String::new(),
            selected_idx: 0,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_palette.take().is_some() {
            self.command_palette_subs.clear();
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn move_command_palette_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(query) = self.command_palette.as_ref().map(|cp| cp.query.clone()) else {
            return;
        };
        let total = self.palette_items(&query).len();
        let Some(cp) = self.command_palette.as_mut().filter(|_| total > 0) else {
            return;
        };
        let next = cp
            .selected_idx
            .saturating_add_signed(delta)
            .min(total.saturating_sub(1));
        if next != cp.selected_idx {
            cp.selected_idx = next;
            cp.scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    /// The palette entries matching `query`, the sidebar rows included.
    pub(crate) fn palette_items(&self, query: &str) -> Vec<PaletteItem> {
        let places = self.sidebar_places();
        filtered_palette_items(
            query,
            &self.volumes,
            &self.locked_luks_volumes,
            &places,
            self.palette_context(),
        )
    }

    /// What the palette's commands could act on now.
    fn palette_context(&self) -> PaletteContext {
        let running = || {
            self.transfers
                .iter()
                .filter(|j| !j.snapshot.status.is_terminal())
        };
        PaletteContext {
            analyzer_active: self.is_disk_analyzer_active(),
            has_selection: self
                .active_tab()
                .is_some_and(|t| t.model.pane.primary_selected_entry().is_some()),
            pausable_jobs: running().any(|j| j.snapshot.kind.pausable()),
            running_jobs: running().next().is_some(),
            finished_jobs: self
                .transfers
                .iter()
                .any(|j| j.snapshot.status.is_terminal()),
        }
    }

    /// The highlighted command; `None` when the palette is closed or nothing matches.
    fn selected_palette_command(&self) -> Option<PaletteCommand> {
        let cp = self.command_palette.as_ref()?;
        let items = self.palette_items(&cp.query);
        let idx = cp.selected_idx.min(items.len().saturating_sub(1));
        items.into_iter().nth(idx).map(|i| i.cmd)
    }

    /// Lists the drives `volumes` and `locked_luks`. An open palette keeps the command it
    /// highlights, or the first row when that drive is gone, since drive rows can move the
    /// others.
    pub(super) fn set_volumes(
        &mut self,
        volumes: Option<Vec<VolumeInfo>>,
        locked_luks: Option<Vec<LockedLuksVolume>>,
    ) {
        let highlighted = self.selected_palette_command();
        if let Some(volumes) = volumes {
            self.volumes = volumes;
        }
        if let Some(locked_luks) = locked_luks {
            self.locked_luks_volumes = locked_luks;
        }
        let Some(query) = self.command_palette.as_ref().map(|cp| cp.query.clone()) else {
            return;
        };
        let items = self.palette_items(&query);
        if let Some(cp) = self.command_palette.as_mut() {
            cp.selected_idx = palette_row_of(&items, highlighted.as_ref());
            cp.scroll.scroll_to_item(cp.selected_idx);
        }
    }

    /// Runs the highlighted command. With no match, Enter keeps the palette open so the query
    /// can be edited.
    fn execute_selected_palette_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cmd) = self.selected_palette_command() else {
            return;
        };
        self.close_command_palette(window, cx);
        execute_palette_command(self, cmd, window, cx);
    }
}
