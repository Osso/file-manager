//! Track application saves for the configuration watcher.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static LAST_SELF_SAVE_MS: AtomicU64 = AtomicU64::new(0);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Marks that File Manager itself just wrote `config.toml` so the live-reload watcher skips
/// redundant reloads caused by GUI edits.
pub fn note_self_save() {
    LAST_SELF_SAVE_MS.store(now_epoch_ms(), Ordering::Release);
}

/// Returns `true` when `config.toml` was saved by File Manager itself within the last `window_ms`.
pub fn is_recent_self_save(window_ms: u64) -> bool {
    let last = LAST_SELF_SAVE_MS.load(Ordering::Acquire);
    if last == 0 {
        return false;
    }
    now_epoch_ms().saturating_sub(last) <= window_ms
}
