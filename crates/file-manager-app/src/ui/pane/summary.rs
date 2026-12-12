use file_manager_core::{PaneModel, SizeUnit, count_noun, format_count};
use gpui_kit::SharedString;

use crate::theme::format_known_size;

/// "12 items  •  2 selected (3.4 MB)", the pane error, or the loading notice.
pub(super) fn pane_summary(model: &PaneModel, unit: SizeUnit) -> SharedString {
    if let Some(err) = &model.error {
        return err.clone().into();
    }
    if model.loading {
        return "Loading directory...".into();
    }
    let mut items = count_noun(model.filtered_indices.len(), "item");
    if let Some(note) = &model.listing_note {
        items.push_str(note);
    }
    if model.selection.is_empty() {
        return items.into();
    }
    let n = format_count(model.selection.len() as u64);
    if model.selected_bytes == 0 {
        return format!("{items}  •  {n} selected").into();
    }
    let size = format_known_size(model.selected_bytes, model.selected_size_partial, unit);
    format!("{items}  •  {n} selected ({size})").into()
}

#[cfg(test)]
mod tests;
