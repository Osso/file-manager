//! Type-ahead: jumping to an item by typing the start of its name.

use super::*;

impl PaneModel {
    /// Type-ahead search: finds the next visible item whose name starts with `prefix`, ignoring
    /// case and accents.
    /// One letter repeated ("aaa") searches for that letter, so each press cycles through the
    /// names that start with it.
    pub fn find_type_ahead(&self, prefix: &str) -> Option<usize> {
        let mut needle = match_key(prefix);
        if needle.is_empty() || self.filtered_indices.is_empty() {
            return None;
        }
        let mut chars = needle.chars();
        if let Some(first) = chars.next()
            && chars.all(|c| c == first)
        {
            needle = first.to_string();
        }
        // A first letter moves on from the current item; a longer prefix keeps it while it
        // still matches.
        let skip_current = usize::from(needle.chars().count() == 1);
        let start = self
            .selection
            .cursor
            .map(|c| (c + skip_current) % self.filtered_indices.len())
            .unwrap_or(0);

        for offset in 0..self.filtered_indices.len() {
            let vis_idx = (start + offset) % self.filtered_indices.len();
            if let Some(entry) = self.visible_entry(vis_idx)
                && match_key(&entry.name).starts_with(&needle)
            {
                return Some(vis_idx);
            }
        }
        None
    }
}
