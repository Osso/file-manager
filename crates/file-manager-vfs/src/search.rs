//! Everything-style search over a multi-threaded `rayon` filesystem walk.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use file_manager_core::{FileEntry, PickerEntryFilter, SearchScope, count_noun, format_count};
use rayon::prelude::*;

use crate::local::{entry_from_metadata, preview_metadata};
use crate::query::{ParsedQuery, QueryCandidate, parse_query};

/// Result batch of one search.
#[derive(Debug, Clone)]
pub struct SearchOutcome {
    pub entries: Vec<FileEntry>,
    /// Matches found; a lower bound when `stopped_early`.
    pub total_matches: usize,
    pub elapsed_ms: u64,
    pub truncated: bool,
    /// Cancellation or the collection cap stopped the walk. The count is a lower bound.
    pub stopped_early: bool,
    /// Folders not fully searched because of a read error or the depth limit.
    pub unreadable_dirs: usize,
}

impl SearchOutcome {
    /// The match count as shown: "2,345", or "801+" when the walk stopped before counting all.
    pub fn total_text(&self) -> String {
        let more = if self.stopped_early { "+" } else { "" };
        format!("{}{more}", format_count(self.total_matches as u64))
    }

    /// Report both read errors and the depth limit without implying a permission problem.
    pub fn unreadable_note(&self) -> Option<String> {
        match self.unreadable_dirs {
            0 => None,
            n => Some(format!("{} not fully searched", count_noun(n, "folder"))),
        }
    }
}

/// Executes an Everything-style search across `scope` with a parallel filesystem walk.
pub fn execute_search(
    raw_query: &str,
    scope: &SearchScope,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<SearchOutcome, String> {
    execute_search_listing(raw_query, scope, limit, cancel, None)
}

/// [`execute_search`] for a list that shows only the files `shown` accepts (a picker's type
/// filter), so the files it leaves out take no place among the hits.
pub fn execute_search_listing(
    raw_query: &str,
    scope: &SearchScope,
    limit: usize,
    cancel: &AtomicBool,
    shown: Option<PickerEntryFilter>,
) -> Result<SearchOutcome, String> {
    let query = parse_query(raw_query)?;
    if query.is_empty() {
        return Ok(SearchOutcome {
            entries: Vec::new(),
            total_matches: 0,
            elapsed_ms: 0,
            truncated: false,
            stopped_early: false,
            unreadable_dirs: 0,
        });
    }

    parallel_search(&query, scope, limit.clamp(1, 2_000), cancel, shown)
}

fn parallel_search(
    query: &ParsedQuery,
    scope: &SearchScope,
    limit: usize,
    cancel: &AtomicBool,
    shown: Option<PickerEntryFilter>,
) -> Result<SearchOutcome, String> {
    let started = Instant::now();
    let root = match scope {
        SearchScope::Folder(dir) => dir.as_path(),
        SearchScope::Global => Path::new("/"),
    };
    let walker = Walker {
        shown,
        ..Walker::new(root, query, cancel, limit)
    };
    if let Ok(meta) = std::fs::metadata(root) {
        walker.first_visit(&meta);
    }
    let seed_dirs = walker.seed_folders()?;
    if !walker.should_stop() {
        seed_dirs.into_par_iter().for_each(|seed| walker.walk(seed));
    }
    Ok(walker.into_outcome(limit, started))
}

struct SearchHit {
    rank: u8,
    lowercase: Option<String>,
    entry: FileEntry,
}

impl SearchHit {
    fn name_lower(&self) -> &str {
        self.lowercase.as_deref().unwrap_or(&self.entry.name)
    }
}

/// `text` as search compares it. Lowercasing writes a sigma at a word's end as `ς`, elsewhere
/// as `σ`; a search for one finds the other.
pub(crate) fn fold_case(text: &str) -> String {
    text.to_lowercase().replace('ς', "σ")
}

/// Lowercase ASCII names already contain their search key. Keep Unicode casing whole.
fn lowercase_key(name: &str) -> Option<String> {
    name.bytes()
        .any(|b| !b.is_ascii() || b.is_ascii_uppercase())
        .then(|| fold_case(name))
}

/// Path breaks ties because the walker threads record matches in no set order.
fn rank_matches(mut matches: Vec<SearchHit>, limit: usize) -> Vec<FileEntry> {
    let compare = |a: &SearchHit, b: &SearchHit| {
        a.rank
            .cmp(&b.rank)
            .then_with(|| a.entry.name.len().cmp(&b.entry.name.len()))
            .then_with(|| a.name_lower().cmp(b.name_lower()))
            .then_with(|| {
                a.entry
                    .location
                    .as_local_path()
                    .cmp(&b.entry.location.as_local_path())
            })
    };
    if matches.len() > limit {
        matches.select_nth_unstable_by(limit, compare);
        matches.truncate(limit);
    }
    matches.sort_unstable_by(compare);
    matches.into_iter().map(|hit| hit.entry).collect()
}

/// Shared state of one parallel search walk.
struct Walker<'a> {
    /// The searched folder; exclusions look only at the path below it.
    root: &'a Path,
    query: &'a ParsedQuery,
    cancel: &'a AtomicBool,
    shown: Option<PickerEntryFilter>,
    /// Matches kept for ranking; the walk stops at the first match past it.
    collect_cap: usize,
    matches: Mutex<Vec<SearchHit>>,
    total_found: AtomicUsize,
    hit_cap_reached: AtomicBool,
    unreadable_dirs: AtomicUsize,
    /// `(device, inode)` of each folder walked: a bind mount shows a folder again under
    /// another path (or inside itself), and it is searched once.
    seen_dirs: Mutex<HashSet<(u64, u64)>>,
}

impl<'a> Walker<'a> {
    /// A walk below `root` that keeps up to twice `limit` matches (at most 4,000) for ranking.
    fn new(root: &'a Path, query: &'a ParsedQuery, cancel: &'a AtomicBool, limit: usize) -> Self {
        Walker {
            root,
            query,
            cancel,
            shown: None,
            collect_cap: (limit * 2).min(4_000),
            matches: Mutex::new(Vec::with_capacity(limit.min(256))),
            total_found: AtomicUsize::new(0),
            hit_cap_reached: AtomicBool::new(false),
            unreadable_dirs: AtomicUsize::new(0),
            seen_dirs: Mutex::new(HashSet::new()),
        }
    }

    /// Records the root's items and returns its folders, so `rayon` spreads the walk below
    /// them across CPU cores.
    fn seed_folders(&self) -> Result<Vec<PathBuf>, String> {
        let items = std::fs::read_dir(self.root)
            .map_err(|e| format!("Cannot search {}: {e}", self.root.display()))?;
        let mut seed_dirs = Vec::new();
        let mut unreadable_item = false;
        for item in items {
            if self.should_stop() {
                break;
            }
            seed_dirs.extend(self.visit(item, &mut unreadable_item));
        }
        self.count_unreadable(unreadable_item);
        Ok(seed_dirs)
    }

    /// The best `limit` matches found, with the counts, for a search begun at `started`.
    fn into_outcome(self, limit: usize, started: Instant) -> SearchOutcome {
        let total_matches = self.total_found.load(Ordering::Relaxed);
        let stopped_early = self.should_stop();
        // A poisoned lock only means a walker thread panicked; the matches it holds are whole.
        let matches = self
            .matches
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entries = rank_matches(matches, limit);
        let truncated = total_matches > entries.len() || stopped_early;
        SearchOutcome {
            entries,
            total_matches,
            elapsed_ms: started.elapsed().as_millis() as u64,
            truncated,
            stopped_early,
            unreadable_dirs: self.unreadable_dirs.load(Ordering::Relaxed),
        }
    }

    fn should_stop(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.hit_cap_reached.load(Ordering::Relaxed)
    }

    /// Depth-first walk below `start` (up to 64 levels), recording every match.
    fn walk(&self, start: PathBuf) {
        let mut stack: Vec<(PathBuf, u16)> = vec![(start, 1)];
        while let Some((dir, depth)) = stack.pop() {
            if self.should_stop() {
                return;
            }
            let Some(items) = self.open_folder(&dir, depth) else {
                continue;
            };
            let mut unreadable_item = false;
            for item in items {
                if self.should_stop() {
                    break;
                }
                if let Some(folder) = self.visit(item, &mut unreadable_item) {
                    stack.push((folder, depth + 1));
                }
            }
            self.count_unreadable(unreadable_item);
        }
    }

    /// The items of `dir`, `depth` folders below the search root; `None` when it is too deep
    /// or cannot be read (counted), or is gone since it was listed (nothing left unsearched).
    fn open_folder(&self, dir: &Path, depth: u16) -> Option<std::fs::ReadDir> {
        let unread = || {
            self.unreadable_dirs.fetch_add(1, Ordering::Relaxed);
            None
        };
        if depth > 64 {
            return unread();
        }
        match std::fs::read_dir(dir) {
            Ok(items) => Some(items),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => unread(),
        }
    }

    /// Records one folder item if it matches; returns it when it is a folder to search (not a
    /// link to one). An item that cannot be read sets `unreadable_item`.
    fn visit(
        &self,
        item: std::io::Result<std::fs::DirEntry>,
        unreadable_item: &mut bool,
    ) -> Option<PathBuf> {
        let Ok(item) = item else {
            *unreadable_item = true;
            return None;
        };
        let path = item.path();
        if is_linux_virtual_pseudo_dir(&path) {
            return None;
        }
        let meta = item_metadata(&item, unreadable_item)?;
        self.record(&path, &meta);
        (meta.is_dir() && !meta.file_type().is_symlink() && self.first_visit(&meta)).then_some(path)
    }

    /// Whether the folder `meta` describes is walked for the first time (see `seen_dirs`).
    fn first_visit(&self, meta: &std::fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt as _;
        self.seen_dirs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert((meta.dev(), meta.ino()))
    }

    /// A folder with items that could not be read counts once as not fully searched.
    fn count_unreadable(&self, unreadable_item: bool) {
        if unreadable_item {
            self.unreadable_dirs.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn reserve_hit(&self) -> bool {
        if self.total_found.fetch_add(1, Ordering::Relaxed) < self.collect_cap {
            return true;
        }
        self.hit_cap_reached.store(true, Ordering::Relaxed);
        false
    }

    /// Counts `path` if it matches the query and keeps it while under `collect_cap`.
    fn record(&self, path: &Path, meta: &std::fs::Metadata) {
        let query = self.query;
        let Some(name_os) = path.file_name() else {
            return;
        };
        let name = name_os.to_string_lossy();
        let lowercase = lowercase_key(&name);
        let name_lower = lowercase.as_deref().unwrap_or(&name);
        // As the result entry has it: a link to a folder is a folder to dir:, file: and ext:.
        let (is_dir, stamp) = preview_metadata(path, meta);
        let size = if is_dir { 0 } else { meta.len() };

        if !query.matches_fast(QueryCandidate {
            name: &name,
            name_lower,
            is_dir,
            size,
        }) {
            return;
        }

        if !query.matches_path(path, self.root) {
            return;
        }
        if !is_dir && self.shown.as_ref().is_some_and(|f| !f.accepts(&name)) {
            return;
        }

        if !self.reserve_hit() {
            return;
        }

        let rank = query.relevance_rank(name_lower, is_dir);
        let entry = entry_from_metadata(path.to_owned(), name.into_owned(), meta, (is_dir, stamp));

        self.matches
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(SearchHit {
                rank,
                lowercase,
                entry,
            });
    }
}

/// Read relative to the open directory without following links. A vanished item is not an error.
fn item_metadata(
    item: &std::fs::DirEntry,
    unreadable_item: &mut bool,
) -> Option<std::fs::Metadata> {
    match item.metadata() {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => {
            *unreadable_item = true;
            None
        }
    }
}

/// `/proc`, `/sys`, `/dev` and `/run`: kernel and runtime trees, not files a user keeps. Search
/// and folder sizes do not walk them.
pub(crate) fn is_linux_virtual_pseudo_dir(path: &Path) -> bool {
    matches!(path.to_str(), Some("/proc" | "/sys" | "/dev" | "/run"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder bind-mounted inside itself is searched, and sized, once: a file in it is found
    /// once and counted once. Runs itself again in a user and mount namespace (`unshare -rm`)
    /// that holds the mount.
    #[test]
    fn a_folder_bind_mounted_inside_itself_is_walked_once() {
        let name = "search::tests::a_folder_bind_mounted_inside_itself_is_walked_once";
        if let Some(root) = std::env::var_os("FM_BIND_LOOP_ROOT") {
            let root = PathBuf::from(root);
            let cancel = AtomicBool::new(false);
            let found =
                execute_search("needle", &SearchScope::Folder(root.clone()), 100, &cancel).unwrap();
            let paths: Vec<_> = found
                .entries
                .iter()
                .map(|e| e.location.as_local_path().unwrap().to_path_buf())
                .collect();
            assert_eq!(paths, [root.join("sub/needle.bin")]);
            assert_eq!(found.unreadable_dirs, 0);
            let size = crate::folder_size::compute_folder_size_blocking(&root, &cancel).unwrap();
            assert_eq!((size.bytes, size.partial), (1000, false));
            return;
        }
        let root = std::env::temp_dir().join(format!("fm-bind-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join("loop")).unwrap();
        std::fs::write(root.join("sub/needle.bin"), vec![0u8; 1000]).unwrap();
        let out = std::process::Command::new("unshare")
            .args([
                "-rm",
                "sh",
                "-c",
                r#"mount --bind "$1" "$1/loop" && exec "$2" --exact "$3""#,
                "sh",
            ])
            .arg(&root)
            .arg(std::env::current_exe().unwrap())
            .arg(name)
            .env("FM_BIND_LOOP_ROOT", &root)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        // A wrong test name runs nothing and still exits 0.
        assert!(
            out.status.success() && log.contains("test result: ok. 1 passed"),
            "{log}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn search_ranks_by_relevance_then_original_byte_length_then_lowercase_name() {
        let root = std::env::temp_dir().join(format!("fm-rank-{}", std::process::id()));
        std::fs::create_dir_all(root.join("hit-folder")).unwrap();
        for name in ["hit", "hitZZ", "hitaa", "hitβ", "xhit", "hitA", "hitÄ"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let scope = SearchScope::Folder(root.clone());
        let found = execute_search("hit", &scope, 7, &AtomicBool::new(false)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        let names: Vec<_> = found
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "hit",
                "hit-folder",
                "hitA",
                "hitaa",
                "hitZZ",
                "hitÄ",
                "hitβ"
            ]
        );
        assert_eq!(found.total_matches, 8);
        assert!(found.truncated);
    }

    #[test]
    fn a_greek_word_is_found_whatever_the_form_of_its_sigma() {
        let root = std::env::temp_dir().join(format!("fm-sigma-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for name in ["ΟΣ", "οσ", "ος", "other"] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        let scope = SearchScope::Folder(root.clone());
        let count = |query: &str| {
            let found = execute_search(query, &scope, 9, &AtomicBool::new(false)).unwrap();
            found.total_matches
        };
        let counts = ["σ", "ΟΣ", "ος", "!ς"].map(count);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(counts, [3, 3, 3, 1]);
    }

    #[test]
    fn a_cancelled_walk_does_not_claim_an_exact_total() {
        let scope = SearchScope::Folder(std::env::temp_dir());
        let outcome = execute_search("hit", &scope, 10, &AtomicBool::new(true)).unwrap();
        assert!(outcome.stopped_early && outcome.truncated);
        assert_eq!(outcome.total_text(), "0+");
    }

    /// Hits with the same name in many folders come in path order, whichever walker thread
    /// found them first.
    #[test]
    fn equal_hits_are_ordered_by_path() {
        let root =
            std::env::temp_dir().join(format!("file_manager_search_ties_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for i in 0..40 {
            std::fs::create_dir_all(root.join(format!("d{i:02}"))).unwrap();
            std::fs::write(root.join(format!("d{i:02}/quota.txt")), b"x").unwrap();
        }
        let cancel = AtomicBool::new(false);
        let found = execute_search("quota", &SearchScope::Folder(root.clone()), 20, &cancel)
            .unwrap()
            .entries;
        std::fs::remove_dir_all(&root).unwrap();
        let folders: Vec<String> = found
            .iter()
            .map(|e| {
                e.location
                    .as_local_path()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .display()
                    .to_string()
            })
            .collect();
        let expected: Vec<_> = (0..20)
            .map(|i| root.join(format!("d{i:02}")).display().to_string())
            .collect();
        assert_eq!(folders, expected);
    }

    /// In a picker for PDFs the other files took all places, and the PDF was not listed.
    #[test]
    fn files_a_picker_leaves_out_take_no_place_among_the_hits() {
        let root =
            std::env::temp_dir().join(format!("file_manager_search_type_{}", std::process::id()));
        std::fs::create_dir_all(root.join("find.bin")).unwrap();
        for i in 0..30 {
            std::fs::write(root.join(format!("find{i}.bin")), b"x").unwrap();
        }
        std::fs::write(root.join("find-the-target.pdf"), b"x").unwrap();
        let only_pdf = PickerEntryFilter::new(|name| name.ends_with(".pdf"));
        let scope = SearchScope::Folder(root.clone());
        let found =
            execute_search_listing("find", &scope, 5, &AtomicBool::new(false), Some(only_pdf));
        std::fs::remove_dir_all(&root).unwrap();
        let mut names: Vec<_> = found.unwrap().entries.into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, ["find-the-target.pdf", "find.bin"]);
    }

    #[test]
    fn a_search_that_stops_at_the_cap_says_its_total_is_a_lower_bound() {
        let root =
            std::env::temp_dir().join(format!("file_manager_search_cap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("nested")).unwrap();
        for i in 0..30 {
            std::fs::write(root.join(format!("nested/hit{i}.txt")), b"x").unwrap();
        }
        let cancel = AtomicBool::new(false);
        let scope = SearchScope::Folder(root.clone());
        let capped = execute_search("hit", &scope, 5, &cancel).unwrap();
        let flat = SearchScope::Folder(root.join("nested"));
        let direct = execute_search("hit", &flat, 5, &cancel).unwrap();
        let exact = execute_search("hit", &flat, 15, &cancel).unwrap();
        let all = execute_search("hit", &scope, 100, &cancel).unwrap();
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(capped.entries.len(), 5);
        assert!(capped.truncated && capped.stopped_early);
        assert_eq!(capped.total_text(), "11+");
        assert_eq!(direct.total_text(), "11+");
        assert_eq!(direct.entries.len(), 5);
        assert_eq!(exact.total_text(), "30");
        assert!(exact.truncated && !exact.stopped_early);
        assert!(!all.truncated && !all.stopped_early);
        assert_eq!(all.total_text(), "30");
    }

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

    #[test]
    fn search_includes_level_64_and_reports_the_next_folder_as_incomplete() {
        let root = std::env::temp_dir().join(format!("fm-depth-{}", std::process::id()));
        let limit = root.join("d/".repeat(64));
        let beyond = limit.join("beyond");
        std::fs::create_dir_all(&beyond).unwrap();
        std::fs::write(limit.join("found.dat"), b"one").unwrap();
        std::fs::write(beyond.join("skipped.dat"), b"two").unwrap();
        let scope = SearchScope::Folder(root.clone());
        let result = execute_search("ext:dat", &scope, 100, &AtomicBool::new(false));
        std::fs::remove_dir_all(root).unwrap();
        let result = result.unwrap();
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.entries[0].name, "found.dat");
        assert_eq!(
            result.unreadable_note().as_deref(),
            Some("1 folder not fully searched")
        );
    }

    #[test]
    fn folders_that_cannot_be_read_are_counted() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_search_denied_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let locked = root.join("open/locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(locked.join("hidden.txt"), b"x").unwrap();
        std::fs::write(root.join("open/seen.txt"), b"x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root can read any folder; the case does not exist then.
        let readable_anyway = std::fs::read_dir(&locked).is_ok();

        let cancel = AtomicBool::new(false);
        let res = execute_search("txt", &SearchScope::Folder(root.clone()), 100, &cancel);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let res = res.unwrap();
        if !readable_anyway {
            let names: Vec<&str> = res.entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, ["seen.txt"]);
            assert_eq!(
                res.unreadable_note().as_deref(),
                Some("1 folder not fully searched")
            );
        }
    }

    /// A file that cannot be examined makes its folder count once, not once per file.
    #[test]
    fn a_folder_with_unreadable_items_counts_once() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("fm-search-noexec-{}", std::process::id()));
        let open = root.join("open");
        std::fs::create_dir_all(&open).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(open.join(name), b"x").unwrap();
        }
        // Read but not search permission: the names list, their metadata does not.
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o444)).unwrap();
        let stat_fails = std::fs::symlink_metadata(open.join("a.txt")).is_err();
        let cancel = AtomicBool::new(false);
        let res = execute_search("txt", &SearchScope::Folder(root.clone()), 100, &cancel);
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        if stat_fails {
            assert_eq!(
                res.unwrap().unreadable_note().as_deref(),
                Some("1 folder not fully searched")
            );
        }
    }

    /// A link to a folder is a folder to `dir:`, `file:` and `ext:`, as its result row says.
    #[test]
    fn a_folder_link_is_a_folder_to_the_type_filters() {
        let root = std::env::temp_dir().join(format!("fm-search-link-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Music")).unwrap();
        std::fs::write(root.join("zzz.txt"), b"x").unwrap();
        std::os::unix::fs::symlink(root.join("Music"), root.join("zzz-link")).unwrap();
        std::os::unix::fs::symlink(root.join("Music"), root.join("dir.rs")).unwrap();
        let cancel = AtomicBool::new(false);
        let scope = SearchScope::Folder(root.clone());
        let names = |query: &str| -> Vec<String> {
            let found = execute_search(query, &scope, 100, &cancel).unwrap().entries;
            let mut names: Vec<String> = found.into_iter().map(|e| e.name).collect();
            names.sort();
            names
        };
        let dirs = names("dir: zzz");
        let files = names("file: zzz");
        let rust = names("ext:rs");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(dirs, ["zzz-link"]);
        assert_eq!(files, ["zzz.txt"]);
        assert!(rust.is_empty(), "{rust:?}");
    }

    #[test]
    fn negated_filters_keep_everything_else() {
        let root = std::env::temp_dir().join(format!("fm_not_{}", std::process::id()));
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        std::fs::write(root.join("big.bin"), vec![0u8; 4096]).unwrap();
        std::fs::write(root.join("small.bin"), b"x").unwrap();
        std::fs::write(root.join("tmp").join("cache.bin"), b"x").unwrap();

        let cancel = AtomicBool::new(false);
        let scope = SearchScope::Folder(root.clone());
        let names = |q: &str| -> Vec<String> {
            let mut names: Vec<String> = execute_search(q, &scope, 100, &cancel)
                .unwrap()
                .entries
                .into_iter()
                .map(|e| e.name)
                .collect();
            names.sort();
            names
        };
        assert_eq!(names("ext:bin !size:>1kb"), ["cache.bin", "small.bin"]);
        assert_eq!(names("ext:bin !in:tmp"), ["big.bin", "small.bin"]);
        assert_eq!(names("ext:bin !/^(big|cache)/"), ["small.bin"]);
        // The searched folder lives under /tmp, yet `!tmp` drops only the tmp/ below it.
        assert_eq!(names("ext:bin !tmp"), ["big.bin", "small.bin"]);
        assert_eq!(
            names("ext:bin path:fm_not !in:fm_not !tmp"),
            ["big.bin", "small.bin"]
        );
        let missing = SearchScope::Folder(root.join("gone"));
        let err = execute_search("x", &missing, 10, &cancel).unwrap_err();
        assert!(err.starts_with("Cannot search "), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn accented_letters_match_in_either_case() {
        let root =
            std::env::temp_dir().join(format!("file_manager_search_case_{}", std::process::id()));
        std::fs::create_dir_all(root.join("Étés")).unwrap();
        std::fs::write(root.join("Étés").join("Résumé.pdf"), b"x").unwrap();
        std::fs::write(root.join("resume.pdf"), b"x").unwrap();
        std::fs::write(root.join("Kit.txt"), b"x").unwrap();
        std::fs::write(root.join("kit.txt"), b"x").unwrap();

        let cancel = AtomicBool::new(false);
        let scope = SearchScope::Folder(root.clone());
        let names = |q: &str| -> Vec<String> {
            let mut names: Vec<String> = execute_search(q, &scope, 100, &cancel)
                .unwrap()
                .entries
                .into_iter()
                .map(|e| e.name)
                .collect();
            names.sort();
            names
        };
        assert_eq!(names("KIT"), ["kit.txt", "Kit.txt"]);
        assert_eq!(names("RÉSUMÉ"), ["Résumé.pdf"]);
        assert_eq!(names("ext:pdf in:éTÉs"), ["Résumé.pdf"]);
        assert_eq!(names("ext:pdf !ÉTÉS"), ["resume.pdf"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn search_hits_match_directory_listing_entries() {
        let root =
            std::env::temp_dir().join(format!("file_manager_search_same_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(".bashrc"), b"x").unwrap();
        std::fs::write(root.join("Bash.TXT"), b"yy").unwrap();

        let cancel = AtomicBool::new(false);
        let mut hits = execute_search("bash", &SearchScope::Folder(root.clone()), 100, &cancel)
            .unwrap()
            .entries;
        let mut listed = crate::local::list_local_dir(&root).unwrap();
        hits.sort_by(|a, b| a.name.cmp(&b.name));
        listed.sort_by(|a, b| a.name.cmp(&b.name));

        // A dotfile is hidden and has no extension, in search results as in the folder view.
        assert_eq!(hits, listed);
        assert!(hits[0].is_hidden());
        assert_eq!(hits[0].extension, "");
        assert_eq!(hits[1].extension, "txt");

        let _ = std::fs::remove_dir_all(&root);
    }
}
