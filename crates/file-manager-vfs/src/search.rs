//! Everything-style search over a multi-threaded `rayon` filesystem walk.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Instant, UNIX_EPOCH};

use file_manager_core::{EntryFlags, FileEntry, Location, SearchScope, classify_extension};
use rayon::prelude::*;

use crate::query::{ParsedQuery, QueryCandidate, parse_query};

/// Result batch of one search.
#[derive(Debug, Clone)]
pub struct SearchOutcome {
    pub entries: Vec<FileEntry>,
    pub total_matches: usize,
    pub elapsed_ms: u64,
    pub truncated: bool,
}

/// Executes an Everything-style search across `scope` with a parallel filesystem walk.
pub fn execute_search(
    raw_query: &str,
    scope: &SearchScope,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<SearchOutcome, String> {
    let query = parse_query(raw_query);
    if query.is_empty() {
        return Ok(SearchOutcome {
            entries: Vec::new(),
            total_matches: 0,
            elapsed_ms: 0,
            truncated: false,
        });
    }

    parallel_search(&query, scope, limit.clamp(1, 2_000), cancel)
}

fn parallel_search(
    query: &ParsedQuery,
    scope: &SearchScope,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<SearchOutcome, String> {
    let started = Instant::now();
    let root = match scope {
        SearchScope::Folder(dir) => dir.clone(),
        SearchScope::Global => PathBuf::from("/"),
    };
    let walker = Walker {
        query,
        cancel,
        collect_cap: (limit * 2).min(4_000),
        matches: Mutex::new(Vec::with_capacity(limit.min(256))),
        total_found: AtomicUsize::new(0),
        hit_cap_reached: AtomicBool::new(false),
    };

    // Collect level-1 seed directories so `rayon` spreads work smoothly across CPU cores.
    let mut seed_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for item in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let path = item.path();
            if is_linux_virtual_pseudo_dir(&path) {
                continue;
            }
            if let Ok(meta) = item.metadata() {
                walker.record(&path, &meta);
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    seed_dirs.push(path);
                }
            }
        }
    }

    seed_dirs.par_iter().for_each(|seed| walker.walk(seed));

    let total_matches = walker.total_found.load(Ordering::Relaxed);
    let hit_cap_reached = walker.hit_cap_reached.load(Ordering::Relaxed);
    let mut ranked = walker.matches.into_inner().unwrap_or_default();
    ranked.sort_by(|(ra, a), (rb, b)| {
        ra.cmp(rb)
            .then_with(|| a.name.len().cmp(&b.name.len()))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
    ranked.truncate(limit);

    let entries: Vec<FileEntry> = ranked.into_iter().map(|(_, e)| e).collect();
    let truncated = total_matches > entries.len() || hit_cap_reached;

    Ok(SearchOutcome {
        entries,
        total_matches,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated,
    })
}

/// Shared state of one parallel search walk.
struct Walker<'a> {
    query: &'a ParsedQuery,
    cancel: &'a AtomicBool,
    /// Matches kept for ranking; counting continues past it to report the total.
    collect_cap: usize,
    matches: Mutex<Vec<(u8, FileEntry)>>,
    total_found: AtomicUsize,
    hit_cap_reached: AtomicBool,
}

impl Walker<'_> {
    fn should_stop(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.hit_cap_reached.load(Ordering::Relaxed)
    }

    /// Depth-first walk below `start` (up to 64 levels), recording every match.
    fn walk(&self, start: &Path) {
        let mut stack: Vec<(PathBuf, u16)> = vec![(start.to_path_buf(), 1)];
        while let Some((dir, depth)) = stack.pop() {
            if self.should_stop() {
                return;
            }
            if depth > 64 {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for item in rd.flatten() {
                if self.should_stop() {
                    return;
                }
                let path = item.path();
                if is_linux_virtual_pseudo_dir(&path) {
                    continue;
                }
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                self.record(&path, &meta);
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    stack.push((path, depth + 1));
                }
            }
        }
    }

    /// Counts `path` if it matches the query and keeps it while under `collect_cap`.
    fn record(&self, path: &Path, meta: &std::fs::Metadata) {
        let query = self.query;
        let Some(name_os) = path.file_name() else {
            return;
        };
        let name = name_os.to_string_lossy();
        let name_lower = name.to_ascii_lowercase();
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };

        if !query.matches_fast(QueryCandidate {
            name_lower: &name_lower,
            is_dir,
            size,
        }) {
            return;
        }

        if !query.path_filters.is_empty() || !query.exclude_terms.is_empty() {
            let full_lower = path.to_string_lossy().to_ascii_lowercase();
            if !query.matches_full_path(&full_lower) {
                return;
            }
        }

        let prev = self.total_found.fetch_add(1, Ordering::Relaxed);
        if prev >= self.collect_cap {
            self.hit_cap_reached.store(true, Ordering::Relaxed);
            return;
        }

        let is_symlink = meta.file_type().is_symlink();
        let mut flags = EntryFlags::empty();
        if is_dir {
            flags |= EntryFlags::IS_DIR;
        }
        if is_symlink {
            flags |= EntryFlags::IS_SYMLINK;
        }

        let extension = if is_dir {
            String::new()
        } else {
            name.rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default()
        };
        let (kind, type_label) = classify_extension(&extension, is_dir, is_symlink);
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let created_secs = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(modified_secs);

        let rank = query.relevance_rank(&name_lower, is_dir);
        let entry = FileEntry {
            name: name.into_owned(),
            extension,
            location: Location::local(path),
            size: if is_dir { None } else { Some(size) },
            modified_secs,
            created_secs,
            flags,
            kind,
            type_label,
        };

        if let Ok(mut guard) = self.matches.lock()
            && guard.len() < self.collect_cap
        {
            guard.push((rank, entry));
        }
    }
}

fn is_linux_virtual_pseudo_dir(path: &Path) -> bool {
    matches!(path.to_str(), Some("/proc" | "/sys" | "/dev" | "/run"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_filters_by_extension_and_size() {
        let root =
            std::env::temp_dir().join(format!("file_manager_search_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sub = root.join("nested");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("alpha.rs"), vec![b'a'; 2048]).unwrap();
        std::fs::write(sub.join("tiny.rs"), b"hi").unwrap();
        std::fs::write(sub.join("notes.txt"), vec![b'b'; 4096]).unwrap();

        let cancel = AtomicBool::new(false);
        let res = execute_search(
            "ext:rs size:>1kb",
            &SearchScope::Folder(root.clone()),
            100,
            &cancel,
        )
        .unwrap();

        assert_eq!(res.entries.len(), 1);
        assert_eq!(res.entries[0].name, "alpha.rs");

        let _ = std::fs::remove_dir_all(&root);
    }
}
