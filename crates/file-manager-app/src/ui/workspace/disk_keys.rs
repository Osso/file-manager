//! Disk analyzer keyboard navigation.

use super::*;
use crate::ui::{step_wrapping, stepped_row};
use file_manager_disk::VisibleRow;

impl Workspace {
    /// ↑ / ↓ / Home / End move through the active tab's list; in the tree → expands or steps
    /// into a folder and ← collapses or steps out; Enter acts like a double-click (Extensions:
    /// filter by that extension; on the start screen: scan); Ctrl+PageUp / Ctrl+PageDown
    /// switch tabs, and so do ← / → outside the tree; `/` focuses the filter (Shift too, for layouts where `/` needs it).
    pub(super) fn handle_disk_analyzer_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        if mods.alt || mods.platform {
            return;
        }
        if key == "/" && !mods.control {
            let input = self.disk_analyzer.filter_input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        if mods.shift {
            return;
        }
        if mods.control {
            match key {
                "pageup" => self.step_disk_analyzer_tab(-1, cx),
                "pagedown" => self.step_disk_analyzer_tab(1, cx),
                _ => {}
            }
            return;
        }
        self.handle_plain_disk_key(key, window, cx);
    }

    /// A disk analyzer key pressed without modifiers.
    fn handle_plain_disk_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.disk_analyzer.active_tab;
        match key {
            "enter" if self.disk_analyzer.tree.is_none() => self.run_primary_disk_scan(cx),
            "up" | "down" | "home" | "end" | "pageup" | "pagedown"
                if tab == DiskAnalyzerTab::Extensions =>
            {
                self.step_disk_ext_cursor(key, cx);
            }
            "up" | "down" | "home" | "end" | "pageup" | "pagedown" => {
                self.step_disk_selection(key, cx);
            }
            "right" if tab == DiskAnalyzerTab::Tree => self.expand_or_enter_disk_node(cx),
            "left" if tab == DiskAnalyzerTab::Tree => self.collapse_or_leave_disk_node(cx),
            "left" => self.step_disk_analyzer_tab(-1, cx),
            "right" => self.step_disk_analyzer_tab(1, cx),
            "enter" if tab == DiskAnalyzerTab::Extensions => self.filter_by_ext_under_cursor(cx),
            "enter" => {
                if let Some(id) = self.disk_analyzer.selected_node {
                    self.activate_disk_node(id, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Enter before any result: the start screen's primary button, Retry Scan after a failed
    /// scan or Scan All Drives; nothing while a scan runs.
    fn run_primary_disk_scan(&mut self, cx: &mut Context<Self>) {
        let da = &self.disk_analyzer;
        if da.scanning {
            return;
        }
        if da.error.is_some() {
            self.rescan_disk_analyzer(cx);
        } else {
            self.start_disk_scan(DiskScanTarget::AllFixedDrives, cx);
        }
    }

    /// Shows the next (`delta` 1) or previous (-1) tab, wrapping around.
    fn step_disk_analyzer_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        let tab = step_wrapping(DiskAnalyzerTab::ALL, self.disk_analyzer.active_tab, delta);
        self.set_disk_analyzer_tab(tab, cx);
    }

    /// Enter on the Extensions tab: shows only the files with the extension under the cursor
    /// (nothing for the "(no extension)" row).
    fn filter_by_ext_under_cursor(&mut self, cx: &mut Context<Self>) {
        let ext = self
            .disk_analyzer
            .ext_stats
            .get(self.disk_analyzer.ext_cursor)
            .filter(|stat| stat.ext != "(no extension)")
            .map(|stat| stat.ext.trim_start_matches('.').to_string());
        if ext.is_some() {
            self.set_disk_ext_filter(ext, true, cx);
        }
    }

    /// Double-click / Enter: a folder with children becomes the treemap root, and expands (or
    /// collapses) unless the list is filtered (flat); anything else is shown in a file pane.
    pub fn activate_disk_node(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let da = &self.disk_analyzer;
        let show_hidden = self.settings.show_hidden_files;
        let has_children = da
            .tree
            .as_ref()
            .is_some_and(|tree| tree.has_shown_children(id, show_hidden));
        if da.active_tab != DiskAnalyzerTab::Tree || !has_children {
            self.show_disk_node_in_pane(id, window, cx);
            return;
        }
        if da
            .visible_rows
            .iter()
            .any(|row| row.id == id && row.has_children)
        {
            self.toggle_disk_node_expand(id, cx);
        }
        self.set_disk_treemap_root(id, cx);
    }

    fn step_disk_selection(&mut self, key: &str, cx: &mut Context<Self>) {
        let da = &self.disk_analyzer;
        let target = match da.active_tab {
            DiskAnalyzerTab::Tree => {
                stepped_disk_row(&da.visible_rows, da.selected_node, key, |row| row.id)
            }
            DiskAnalyzerTab::TopFiles => {
                stepped_disk_row(&da.top_files, da.selected_node, key, |id| *id)
            }
            DiskAnalyzerTab::Extensions => None,
        };
        if let Some((id, index)) = target {
            self.select_disk_row(id, index, cx);
        }
    }

    /// Selects the node shown at `index` of the active list and scrolls it into view.
    fn select_disk_row(&mut self, id: NodeId, index: usize, cx: &mut Context<Self>) {
        self.select_disk_node(id, false, cx);
        let scroll = match self.disk_analyzer.active_tab {
            DiskAnalyzerTab::TopFiles => &self.disk_analyzer.files_scroll,
            _ => &self.disk_analyzer.tree_scroll,
        };
        scroll.scroll_to_item(index, ScrollStrategy::Nearest);
    }

    fn step_disk_ext_cursor(&mut self, key: &str, cx: &mut Context<Self>) {
        let da = &mut self.disk_analyzer;
        let current = (!da.ext_stats.is_empty()).then_some(da.ext_cursor);
        if let Some(index) = stepped_row(current, da.ext_stats.len(), key) {
            da.ext_cursor = index;
            da.ext_scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// → on a collapsed folder expands it; on an expanded one selects its first child.
    fn expand_or_enter_disk_node(&mut self, cx: &mut Context<Self>) {
        let Some((index, row)) = self.selected_disk_row() else {
            return;
        };
        if !row.has_children {
            return;
        }
        if !row.is_expanded {
            self.toggle_disk_node_expand(row.id, cx);
        } else if let Some(child) = self.disk_analyzer.visible_rows.get(index + 1).copied() {
            self.select_disk_row(child.id, index + 1, cx);
        }
    }

    /// ← on an expanded folder collapses it; otherwise selects the parent row.
    fn collapse_or_leave_disk_node(&mut self, cx: &mut Context<Self>) {
        let Some((_, row)) = self.selected_disk_row() else {
            return;
        };
        if row.is_expanded {
            self.toggle_disk_node_expand(row.id, cx);
            return;
        }
        let parent = self
            .disk_analyzer
            .tree
            .as_ref()
            .and_then(|tree| tree.get(row.id))
            .and_then(|node| node.parent);
        let parent_row = parent.and_then(|parent| {
            self.disk_analyzer
                .visible_rows
                .iter()
                .position(|r| r.id == parent)
                .map(|index| (parent, index))
        });
        if let Some((parent, index)) = parent_row {
            self.select_disk_row(parent, index, cx);
        }
    }

    fn selected_disk_row(&self) -> Option<(usize, VisibleRow)> {
        let id = self.disk_analyzer.selected_node?;
        self.disk_analyzer
            .visible_rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.id == id)
            .map(|(index, row)| (index, *row))
    }
}

/// Navigate in display order without copying the full list of node IDs on each key.
fn stepped_disk_row<T>(
    rows: &[T],
    selected: Option<NodeId>,
    key: &str,
    id: impl Fn(&T) -> NodeId,
) -> Option<(NodeId, usize)> {
    let current = selected.and_then(|node| rows.iter().position(|row| id(row) == node));
    let next = stepped_row(current, rows.len(), key)?;
    Some((id(&rows[next]), next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_keys_follow_display_order_and_start_on_the_first_visible_node() {
        let step = |selected, key| stepped_disk_row(&[91, 3, 70], selected, key, |id| *id);
        assert_eq!(step(Some(91), "down"), Some((3, 1)));
        assert_eq!(step(Some(70), "up"), Some((3, 1)));
        assert_eq!(step(Some(3), "pagedown"), Some((70, 2)));
        assert_eq!(step(Some(42), "end"), Some((91, 0)));
        assert_eq!(step(None, "up"), Some((91, 0)));
        assert_eq!(
            stepped_disk_row(&[], None, "down", |row: &VisibleRow| row.id),
            None
        );
    }
}
