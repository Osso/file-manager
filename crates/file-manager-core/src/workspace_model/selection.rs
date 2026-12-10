//! The selection of a list: selected positions, the range anchor and the keyboard cursor.

use super::*;

/// Multi-selection state supporting single-click, Ctrl-toggle, Shift-range, and keyboard navigation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionSet {
    pub selected: BTreeSet<usize>,
    pub anchor: Option<usize>,
    pub cursor: Option<usize>,
}

impl SelectionSet {
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn len(&self) -> usize {
        self.selected.len()
    }

    pub fn contains(&self, idx: usize) -> bool {
        self.selected.contains(&idx)
    }

    pub fn select_only(&mut self, idx: usize) {
        self.selected.clear();
        self.selected.insert(idx);
        self.anchor = Some(idx);
        self.cursor = Some(idx);
    }

    pub fn toggle(&mut self, idx: usize) {
        if !self.selected.remove(&idx) {
            self.selected.insert(idx);
        }
        self.anchor = Some(idx);
        self.cursor = Some(idx);
    }

    pub fn select_range(&mut self, to_idx: usize, keep_existing: bool) {
        let from_idx = self.anchor.unwrap_or(to_idx);
        if !keep_existing {
            self.selected.clear();
        }
        let (start, end) = if from_idx <= to_idx {
            (from_idx, to_idx)
        } else {
            (to_idx, from_idx)
        };
        for i in start..=end {
            self.selected.insert(i);
        }
        if self.anchor.is_none() {
            self.anchor = Some(from_idx);
        }
        self.cursor = Some(to_idx);
    }

    pub fn select_all(&mut self, total: usize) {
        self.selected = (0..total).collect();
        if total > 0 {
            self.anchor = Some(0);
            self.cursor = Some(total - 1);
        } else {
            self.anchor = None;
            self.cursor = None;
        }
    }

    /// Moves the cursor to `next`, selecting only it, or extending the range from the anchor.
    pub fn move_cursor_to(&mut self, next: usize, extend: bool) {
        if extend {
            self.select_range(next, false);
        } else {
            self.select_only(next);
        }
    }

    /// Moves the selection cursor by `delta` rows, optionally extending the selection range.
    pub fn move_cursor(&mut self, delta: isize, total: usize, extend: bool) -> Option<usize> {
        if total == 0 {
            self.clear();
            return None;
        }
        let next = self.cursor_moved_by(delta, total);
        self.move_cursor_to(next, extend);
        Some(next)
    }

    /// Moves the cursor (and the Shift anchor) by `delta` rows and leaves the selection as it
    /// is, so Ctrl+Space can toggle items that are not next to each other.
    pub fn move_focus(&mut self, delta: isize, total: usize) -> Option<usize> {
        if total == 0 {
            return None;
        }
        let next = self.cursor_moved_by(delta, total);
        self.focus(next);
        Some(next)
    }

    /// Puts the cursor (and the Shift anchor) on `idx` without changing the selection.
    pub fn focus(&mut self, idx: usize) {
        self.anchor = Some(idx);
        self.cursor = Some(idx);
    }

    /// Selects or unselects the item under the cursor.
    pub fn toggle_at_cursor(&mut self) -> Option<usize> {
        let idx = self.cursor?;
        self.toggle(idx);
        Some(idx)
    }

    fn cursor_moved_by(&self, delta: isize, total: usize) -> usize {
        match self.cursor {
            Some(cur) => cur
                .saturating_add_signed(delta)
                .min(total.saturating_sub(1)),
            None if delta >= 0 => 0,
            None => total.saturating_sub(1),
        }
    }

    /// Jumps to the first (`to_end = false`) or last (`to_end = true`) item in the list.
    /// When `extend` is `true` (e.g. `Ctrl+Shift+Down` / `Ctrl+Shift+Up` / `Shift+End` / `Shift+Home`),
    /// selects every item between the current anchor/cursor and that boundary.
    pub fn select_to_boundary(
        &mut self,
        to_end: bool,
        total: usize,
        extend: bool,
    ) -> Option<usize> {
        if total == 0 {
            self.clear();
            return None;
        }
        let target = if to_end { total - 1 } else { 0 };
        if extend {
            if self.anchor.is_none() {
                self.anchor = self.cursor.or(Some(if to_end { 0 } else { total - 1 }));
            }
            self.select_range(target, false);
        } else {
            self.select_only(target);
        }
        Some(target)
    }
}
