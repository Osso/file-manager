//! One published copy per destination name, shared by overlapping jobs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

pub(super) struct Slot {
    pub(super) published: Mutex<Option<super::CopiedItem>>,
    key: PathBuf,
}

static SLOTS: LazyLock<Mutex<HashMap<PathBuf, Weak<Slot>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn slot_for(path: &Path) -> Arc<Slot> {
    // Resolve the key before locking; canonicalization touches the filesystem.
    let key = super::with_real_parent(path);
    let mut slots = SLOTS.lock().expect("transfer slots");
    if let Some(slot) = slots.get(&key).and_then(Weak::upgrade) {
        return slot;
    }
    let slot = Arc::new(Slot {
        published: Mutex::new(None),
        key: key.clone(),
    });
    slots.insert(key, Arc::downgrade(&slot));
    slot
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut slots = SLOTS.lock().expect("transfer slots");
        // A replacement created after this slot died keeps its own entry.
        if slots
            .get(&self.key)
            .is_some_and(|slot| std::ptr::eq(slot.as_ptr(), self))
        {
            slots.remove(&self.key);
        }
    }
}
