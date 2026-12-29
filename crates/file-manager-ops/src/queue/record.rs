//! What a job did, recorded for its undo entry.

use super::*;

#[derive(Default)]
pub(super) struct Completed {
    pub copies: Vec<CopiedItem>,
    pub moves: Vec<(PathBuf, PathBuf)>,
}

pub(super) fn undo_for_transfer(state: &mut WorkerState, done: Completed) -> Option<UndoAction> {
    let replaced = std::mem::take(&mut state.replaced);
    let merged_folders = std::mem::take(&mut state.merged_folders);
    if done.moves.is_empty()
        && done.copies.is_empty()
        && replaced.is_empty()
        && merged_folders.is_empty()
    {
        return None;
    }
    Some(match state.kind {
        TransferKind::Copy => UndoAction::Copy {
            created: done.copies,
            replaced,
            trashed_copies: Vec::new(),
        },
        TransferKind::Move => UndoAction::Move {
            pairs: done.moves,
            replaced,
            merged_folders,
        },
        TransferKind::Extract | TransferKind::Compress => return None,
    })
}

/// Records `copy` for undo; `trashed` is what it replaced. Sources of one name from different
/// folders can meet at one destination: a copy that replaced an earlier copy of this job takes
/// over its record, and one inside a folder this job made goes with that folder. Undo then has
/// nothing to restore for it, so what it replaced only stays in the Trash.
pub(super) fn record_copy(
    state: &mut WorkerState,
    items: &mut Vec<CopiedItem>,
    copy: CopiedItem,
    trashed: Option<&CopiedItem>,
) {
    let in_new_folder = items
        .iter()
        .any(|item| item.path != copy.path && copy.path.starts_with(&item.path));
    let replaced_own = trashed.is_some_and(|old| {
        items
            .iter()
            .any(|item| item.path == copy.path && item.same_file(old))
    });
    if trashed.is_some() && (in_new_folder || replaced_own) {
        state.replaced.pop();
    }
    if !in_new_folder {
        items.retain(|item| item.path != copy.path);
        items.push(copy);
    }
}
