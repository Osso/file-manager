//! Resolve a name before copying, then check who owns it at publication.

use super::keep_both::claim_sibling;
use super::slot::{Slot, slot_for};
use super::*;
use file_manager_core::rename_no_replace;
use std::io::ErrorKind;

pub(super) struct Target {
    pub path: PathBuf,
    pub keep_both: bool,
    overwrite: Option<CopiedItem>,
    /// What `publish` moved to the Trash to make room.
    pub trashed: Option<CopiedItem>,
    slot: Arc<Slot>,
}

pub(super) enum Placement {
    Written(CopiedItem),
    Skipped,
    CrossDevice,
}

impl Target {
    pub fn new(path: PathBuf) -> Self {
        Self {
            slot: slot_for(&path),
            path,
            keep_both: false,
            overwrite: None,
            trashed: None,
        }
    }

    pub fn keep_both(path: PathBuf) -> Self {
        Self {
            keep_both: true,
            ..Self::new(path)
        }
    }

    pub fn occupant(&self) -> Result<Option<CopiedItem>, WorkerStop> {
        match self.path.symlink_metadata() {
            Ok(meta) => Ok(Some(CopiedItem::from_metadata(&self.path, &meta))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(WorkerStop::Failed(format!(
                "Cannot inspect \"{}\": {e}",
                self.path.display()
            ))),
        }
    }

    /// No destination lock is held while the user chooses.
    pub fn resolve(
        &mut self,
        state: &mut WorkerState,
        src: &Path,
        occupant: CopiedItem,
    ) -> Result<bool, WorkerStop> {
        match state.resolve_conflict(src, &self.path, false)? {
            ConflictResolution::Overwrite => self.overwrite = Some(occupant),
            ConflictResolution::KeepBoth => self.keep_both = true,
            ConflictResolution::Skip => return Ok(false),
            ConflictResolution::Cancel => return Err(WorkerStop::Cancelled),
        }
        Ok(true)
    }

    /// A concurrent transfer that published this exact item wins until we finish.
    /// A different file, even at a previously approved name, needs a new decision.
    pub fn publish(
        &mut self,
        state: &mut WorkerState,
        src: &Path,
        staged: &Path,
    ) -> Result<Placement, WorkerStop> {
        let incoming = CopiedItem::record(staged).map_err(WorkerStop::Failed)?;
        loop {
            if self.keep_both {
                return self.publish_sibling(staged, incoming);
            }
            let mut published = self.slot.published.lock().expect("transfer slot");
            let current = self.occupant()?;
            if let Some(item) = &current
                && !self.approved(item, published.as_ref())
            {
                drop(published);
                if !self.resolve_late(state, src, item.clone())? {
                    return Ok(Placement::Skipped);
                }
                continue;
            }
            let Some(result) = self.try_place(state, &incoming, current.is_some())? else {
                continue;
            };
            if let Placement::Written(item) = &result {
                *published = Some(item.clone());
                self.trashed = current;
            }
            return Ok(result);
        }
    }

    /// None means the free name was claimed between the lookup and the rename.
    fn try_place(
        &self,
        state: &mut WorkerState,
        incoming: &CopiedItem,
        replace: bool,
    ) -> Result<Option<Placement>, WorkerStop> {
        let prior = state.replaced.len();
        let path = if replace {
            crate::undo::trash_replaced(&self.path, &mut state.replaced)
                .map_err(WorkerStop::Failed)?
        } else {
            self.path.clone()
        };
        match rename_no_replace(&incoming.path, &path) {
            Ok(()) => {
                let mut placed = incoming.clone();
                placed.path = if state.kind == TransferKind::Move {
                    path
                } else {
                    self.path.clone()
                };
                Ok(Some(Placement::Written(placed)))
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists && !replace => Ok(None),
            Err(e) => failed_placement(state, prior, &path, e).map(Some),
        }
    }

    fn approved(&self, current: &CopiedItem, published: Option<&CopiedItem>) -> bool {
        self.overwrite.as_ref() == Some(current)
            || published.is_some_and(|item| item.same_file(current))
    }

    fn resolve_late(
        &mut self,
        state: &mut WorkerState,
        src: &Path,
        item: CopiedItem,
    ) -> Result<bool, WorkerStop> {
        if self.path.is_dir() || src.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            state.left_out.type_clashes.push(self.path.clone());
            return Ok(false);
        }
        self.resolve(state, src, item)
    }

    fn publish_sibling(
        &mut self,
        staged: &Path,
        mut incoming: CopiedItem,
    ) -> Result<Placement, WorkerStop> {
        let claimed = claim_sibling(&self.path, |path| {
            let slot = slot_for(path);
            let mut published = slot.published.lock().expect("transfer slot");
            rename_no_replace(staged, path)?;
            *published = Some(incoming.clone());
            Ok(())
        });
        match claimed {
            Ok(path) => {
                incoming.path = path.clone();
                self.path = path;
                Ok(Placement::Written(incoming))
            }
            Err(e) if e.kind() == ErrorKind::CrossesDevices => Ok(Placement::CrossDevice),
            Err(e) => Err(WorkerStop::Failed(format!(
                "Cannot keep both at \"{}\": {e}",
                self.path.display()
            ))),
        }
    }
}

/// Puts back the file one overwrite trashed (the entry past `prior`, if any) and forgets it.
pub(super) fn restore_replaced_since(state: &mut WorkerState, prior: usize) -> Result<(), String> {
    if let Some(item) = state.replaced.get(prior) {
        file_manager_platform::restore_deleted_items(std::slice::from_ref(item))?;
        state.replaced.pop();
    }
    Ok(())
}

/// Restore only this attempt's replacement before a cross-device copy or an error.
fn failed_placement(
    state: &mut WorkerState,
    prior: usize,
    path: &Path,
    error: std::io::Error,
) -> Result<Placement, WorkerStop> {
    let failure = format!(
        "Failed {} \"{}\": {error}",
        state.kind.verb_present().to_lowercase(),
        path.display()
    );
    restore_replaced_since(state, prior).map_err(|restore| {
        WorkerStop::Failed(format!(
            "{failure}. Could not restore \"{}\" from Trash: {restore}",
            path.display()
        ))
    })?;
    match error.kind() {
        ErrorKind::CrossesDevices => Ok(Placement::CrossDevice),
        _ => Err(WorkerStop::Failed(failure)),
    }
}
