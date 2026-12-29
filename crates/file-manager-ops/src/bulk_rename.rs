//! Composable Bulk Rename engine with live preview, regex capture replacement,
//! template expansion (`{name}`, `{ext}`, `{n:03}`, `{date}`), casing transformations,
//! upfront collision detection, and atomic two-phase execution returning `UndoAction::BulkRename`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use file_manager_core::validate_entry_name;
use regex::RegexBuilder;

use crate::undo::{UndoAction, rename_pairs_two_phase};

/// Text casing transformation applied to the filename stem during Bulk Rename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenameCasing {
    #[default]
    Unchanged,
    Lowercase,
    Uppercase,
    TitleCase,
    SnakeCase,
    KebabCase,
}

impl RenameCasing {
    pub const ALL: [Self; 6] = [
        Self::Unchanged,
        Self::Lowercase,
        Self::Uppercase,
        Self::TitleCase,
        Self::SnakeCase,
        Self::KebabCase,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Unchanged => "Keep",
            Self::Lowercase => "lower",
            Self::Uppercase => "UPPER",
            Self::TitleCase => "Title",
            Self::SnakeCase => "snake_case",
            Self::KebabCase => "kebab-case",
        }
    }
}

/// Composable rule set controlling Bulk Rename transformations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkRenameSpec {
    pub find: String,
    pub replace: String,
    pub use_regex: bool,
    pub case_sensitive: bool,
    /// Optional template applied to the filename (`{name}`, `{ext}`, `{n}`, `{n:03}`, `{date}`).
    /// When empty, keeps the find/replace + casing output.
    pub template: String,
    pub counter_start: usize,
    pub counter_step: usize,
    pub casing: RenameCasing,
    /// Optional extension override (without leading dot; empty leaves original extension intact).
    pub extension_override: String,
}

impl Default for BulkRenameSpec {
    fn default() -> Self {
        Self {
            find: String::new(),
            replace: String::new(),
            use_regex: false,
            case_sensitive: false,
            template: String::new(),
            counter_start: 1,
            counter_step: 1,
            casing: RenameCasing::Unchanged,
            extension_override: String::new(),
        }
    }
}

/// Live preview row for one item in a Bulk Rename batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkRenamePreviewRow {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub old_name: String,
    pub new_name: String,
    pub changed: bool,
    pub conflict: Option<String>,
}

/// Evaluates `spec` across `sources` without touching disk, reporting exact collisions and validation errors.
pub fn preview_bulk_rename(
    sources: &[PathBuf],
    spec: &BulkRenameSpec,
) -> Result<Vec<BulkRenamePreviewRow>, String> {
    let compiled_find = compile_find(spec)?;
    let source_set: HashSet<&PathBuf> = sources.iter().collect();
    let mut rows: Vec<BulkRenamePreviewRow> = sources
        .iter()
        .enumerate()
        .map(|(idx, src)| {
            let counter_val = spec
                .counter_start
                .saturating_add(idx.saturating_mul(spec.counter_step.max(1)));
            preview_row(src, counter_val, spec, compiled_find.as_ref(), &source_set)
        })
        .collect();
    let mut target_counts: HashMap<PathBuf, usize> = HashMap::with_capacity(rows.len());
    for row in &rows {
        *target_counts.entry(row.destination.clone()).or_insert(0) += 1;
    }

    // Mark duplicate destination names inside the same batch.
    for row in &mut rows {
        if row.conflict.is_none() && target_counts.get(&row.destination).copied().unwrap_or(0) > 1 {
            row.conflict = Some("Duplicate target name in batch".to_string());
        }
    }
    mark_items_in_renamed_folders(&mut rows);
    Ok(rows)
}

/// An item renamed inside a folder renamed in the same batch is a conflict: the folder's
/// rename moves it away from the path its own rename uses.
fn mark_items_in_renamed_folders(rows: &mut [BulkRenamePreviewRow]) {
    let renamed: HashSet<PathBuf> = rows
        .iter()
        .filter(|row| row.changed)
        .map(|row| row.source.clone())
        .collect();
    for row in rows
        .iter_mut()
        .filter(|row| row.changed && row.conflict.is_none())
    {
        if row
            .source
            .ancestors()
            .skip(1)
            .any(|dir| renamed.contains(dir))
        {
            row.conflict = Some("Inside a folder renamed in this batch".to_string());
        }
    }
}

/// The preview of renaming `src` by `spec`, with `counter_val` for its counter token; a
/// name that is not valid, or a target taken by an item outside `source_set`, is its conflict.
fn preview_row(
    src: &Path,
    counter_val: usize,
    spec: &BulkRenameSpec,
    compiled_find: Option<&regex::Regex>,
    source_set: &HashSet<&PathBuf>,
) -> BulkRenamePreviewRow {
    let old_name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let raw_name = renamed_name(src, &old_name, spec, compiled_find, counter_val);
    // Like F2, validate a new name only. Existing names can contain spaces or control bytes.
    let (new_name, invalid) = if raw_name == old_name {
        (raw_name, None)
    } else {
        match validate_entry_name(&raw_name) {
            Ok(name) => (name.to_string(), None),
            Err(err) => (raw_name, Some(err)),
        }
    };
    let changed = new_name != old_name;
    // Unchanged rows keep their original bytes, not the preview's replacement characters.
    let destination = if changed {
        src.with_file_name(&new_name)
    } else {
        src.to_path_buf()
    };
    let conflict = invalid.or_else(|| rename_conflict(src, &destination, changed, source_set));
    BulkRenamePreviewRow {
        source: src.to_path_buf(),
        destination,
        old_name,
        new_name,
        changed,
        conflict,
    }
}

/// The Find pattern as a regex; plain text is matched as an escaped regex, so "ignore case"
/// folds every letter (É, é). `None` when Find is empty.
fn compile_find(spec: &BulkRenameSpec) -> Result<Option<regex::Regex>, String> {
    if spec.find.is_empty() {
        return Ok(None);
    }
    let pattern = if spec.use_regex {
        spec.find.clone()
    } else {
        regex::escape(&spec.find)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!spec.case_sensitive)
        .build()
        .map(Some)
        .map_err(|e| format!("Invalid regular expression: {e}"))
}

/// The new name of `src` (now `old_name`) by the rules in order: find and replace, template,
/// casing, extension.
fn renamed_name(
    src: &Path,
    old_name: &str,
    spec: &BulkRenameSpec,
    compiled_find: Option<&regex::Regex>,
    counter_val: usize,
) -> String {
    let working_name = match compiled_find {
        None => old_name.to_string(),
        Some(re) if spec.use_regex => re.replace_all(old_name, spec.replace.as_str()).into_owned(),
        Some(re) => re
            .replace_all(old_name, regex::NoExpand(&spec.replace))
            .into_owned(),
    };

    let ext_override = spec.extension_override.trim().trim_start_matches('.');
    let has_template = !spec.template.trim().is_empty();
    // Splitting and rejoining an untouched name such as `notes.` would lose the dot.
    if !has_template && spec.casing == RenameCasing::Unchanged && ext_override.is_empty() {
        return working_name;
    }
    let is_dir = src.is_dir();
    let (mut stem, mut ext) = split_name_ext(&working_name, is_dir);
    if has_template {
        let date_str = file_modified_date_ymd(src);
        let expanded = expand_template(&spec.template, &stem, &ext, counter_val, &date_str);
        if spec.template.to_ascii_lowercase().contains("{ext}") || is_dir {
            (stem, ext) = split_name_ext(&expanded, is_dir);
        } else {
            stem = expanded;
        }
    }

    stem = apply_casing(&stem, spec.casing);
    if !is_dir && !ext_override.is_empty() {
        ext = ext_override.to_string();
        // `notes.` becomes `notes.txt`.
        stem.truncate(stem.strip_suffix('.').map_or(stem.len(), str::len));
    }

    if !is_dir && !ext.is_empty() {
        format!("{stem}.{ext}")
    } else {
        stem
    }
}

/// Why `src` cannot be renamed to `destination` (a valid name), if it cannot.
fn rename_conflict(
    src: &Path,
    destination: &Path,
    changed: bool,
    source_set: &HashSet<&PathBuf>,
) -> Option<String> {
    // The rules see U+FFFD for bytes a name has that are not UTF-8; writing that back
    // would replace those bytes.
    if changed && src.file_name().is_some_and(|n| n.to_str().is_none()) {
        return Some("Name is not valid UTF-8; rename it on its own".to_string());
    }
    // An existing target is only a collision when it is not itself renamed in this batch.
    if changed
        && destination.symlink_metadata().is_ok()
        && !source_set.contains(&destination.to_path_buf())
        && !file_manager_core::is_case_alias(src, destination)
    {
        return Some("Target already exists on disk".to_string());
    }
    None
}

/// Executes a conflict-free Bulk Rename batch atomically using a two-phase temporary staging
/// strategy so overlapping/swapped names (`a -> b`, `b -> a`) never collide.
pub fn execute_bulk_rename(rows: &[BulkRenamePreviewRow]) -> Result<UndoAction, String> {
    if let Some(bad) = rows.iter().find(|r| r.conflict.is_some()) {
        return Err(format!(
            "Cannot apply Bulk Rename: \"{}\" — {}",
            bad.old_name,
            bad.conflict.as_deref().unwrap_or("conflict")
        ));
    }

    let active: Vec<&BulkRenamePreviewRow> = rows.iter().filter(|r| r.changed).collect();
    if active.is_empty() {
        return Err("No items would be renamed with the current rules.".to_string());
    }

    let pairs: Vec<(PathBuf, PathBuf)> = active
        .iter()
        .map(|row| (row.source.clone(), row.destination.clone()))
        .collect();
    rename_pairs_two_phase(&pairs)?;
    Ok(UndoAction::BulkRename { pairs })
}

fn split_name_ext(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (name.to_string(), String::new());
    }
    if let Some((stem, ext)) = name.rsplit_once('.')
        && !stem.is_empty()
        && !ext.is_empty()
    {
        return (stem.to_string(), ext.to_string());
    }
    (name.to_string(), String::new())
}

fn expand_template(template: &str, stem: &str, ext: &str, counter: usize, date: &str) -> String {
    let mut out = String::with_capacity(template.len() + stem.len() + 16);
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;

    while i < chars.len() {
        if chars[i] == '{'
            && let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '}')
        {
            let token: String = chars[i + 1..i + 1 + rel_end].iter().collect();
            let replaced = if token.eq_ignore_ascii_case("name") {
                Some(stem.to_string())
            } else if token.eq_ignore_ascii_case("ext") {
                Some(ext.to_string())
            } else if token.eq_ignore_ascii_case("date") {
                Some(date.to_string())
            } else if token.eq_ignore_ascii_case("n") {
                Some(counter.to_string())
            } else if let Some(pad_spec) = token
                .strip_prefix("n:")
                .or_else(|| token.strip_prefix("N:"))
                && let Ok(width) = pad_spec.parse::<usize>()
            {
                Some(format!("{counter:0width$}", width = width.min(12)))
            } else {
                None
            };
            if let Some(val) = replaced {
                out.push_str(&val);
                i += rel_end + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    out
}

fn apply_casing(s: &str, casing: RenameCasing) -> String {
    match casing {
        RenameCasing::Unchanged => s.to_string(),
        RenameCasing::Lowercase => s.to_lowercase(),
        RenameCasing::Uppercase => s.to_uppercase(),
        RenameCasing::TitleCase => title_case(s),
        RenameCasing::SnakeCase => join_words(s, '_'),
        RenameCasing::KebabCase => join_words(s, '-'),
    }
}

/// Each run of letters and digits starts upper-case and continues lower-case.
fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cap_next = true;
    let mut after_letter = false;
    for ch in s.chars() {
        // An apostrophe inside a word does not start one: "don't", not "Don'T".
        let inside_word = after_letter && matches!(ch, '\'' | '\u{2019}');
        after_letter = ch.is_alphanumeric();
        if inside_word {
            out.push(ch);
        } else if !ch.is_alphanumeric() {
            out.push(ch);
            cap_next = true;
        } else if cap_next {
            out.extend(ch.to_uppercase());
            cap_next = false;
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

fn join_words(s: &str, sep: char) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower_or_digit = false;

    for ch in s.chars() {
        if !ch.is_alphanumeric() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            prev_lower_or_digit = false;
        } else {
            if ch.is_uppercase() && prev_lower_or_digit && !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            cur.extend(ch.to_lowercase());
            prev_lower_or_digit = ch.is_lowercase() || ch.is_ascii_digit();
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    // Removing a punctuation-only stem would turn `---.txt` into a hidden `.txt`.
    if words.is_empty() {
        return s.to_owned();
    }
    words.join(&sep.to_string())
}

fn file_modified_date_ymd(path: &Path) -> String {
    let mtime = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .unwrap_or(UNIX_EPOCH);
    let mtime = jiff::Timestamp::try_from(mtime).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    jiff::tz::TimeZone::system()
        .to_datetime(mtime)
        .strftime("%Y-%m-%d")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::UndoHistory;

    #[test]
    fn an_uppercase_ext_token_is_the_extension_and_a_non_utf8_name_is_not_renamed() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let root =
            std::env::temp_dir().join(format!("file_manager_bulk_ext_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let archive = root.join("archive.tar.gz");
        let latin1 = root.join(OsStr::from_bytes(b"caf\xe9.txt"));
        std::fs::write(&archive, b"a").unwrap();
        std::fs::write(&latin1, b"b").unwrap();

        let spec = BulkRenameSpec {
            template: "b.{EXT}".to_string(),
            ..Default::default()
        };
        let rows = preview_bulk_rename(&[archive, latin1], &spec).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(rows[0].new_name, "b.gz");
        assert_eq!(rows[0].conflict, None);
        assert_eq!(
            rows[1].conflict.as_deref(),
            Some("Name is not valid UTF-8; rename it on its own")
        );
    }

    #[test]
    fn unchanged_names_with_identical_labels_do_not_conflict_with_a_rename() {
        use std::os::unix::ffi::OsStrExt;
        let root = std::env::temp_dir().join(format!("fm-bulk-raw-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let paths = [
            root.join("old.txt"),
            root.join(std::ffi::OsStr::from_bytes(b"b-\x80.txt")),
            root.join(std::ffi::OsStr::from_bytes(b"b-\x81.txt")),
        ];
        for (index, path) in paths.iter().enumerate() {
            std::fs::write(path, index.to_string()).unwrap();
        }
        let spec = BulkRenameSpec {
            find: "old".into(),
            replace: "new".into(),
            ..Default::default()
        };
        let rows = preview_bulk_rename(&paths, &spec).unwrap();
        execute_bulk_rename(&rows).unwrap();
        assert_eq!(std::fs::read(root.join("new.txt")).unwrap(), b"0");
        for index in [1, 2] {
            assert_eq!(rows[index].destination, paths[index]);
            assert_eq!(
                std::fs::read_to_string(&paths[index]).unwrap(),
                index.to_string()
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bulk_rename_leaves_unmatched_names_alone_even_when_they_would_not_validate() {
        let root = std::env::temp_dir().join(format!("fm-bulk-noop-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let paths = ["alpha.txt", " space.txt ", "trailing.", "a\tb.txt"].map(|n| root.join(n));
        for path in &paths {
            std::fs::write(path, path.file_name().unwrap().as_encoded_bytes()).unwrap();
        }
        let initial = preview_bulk_rename(&paths, &BulkRenameSpec::default()).unwrap();
        assert!(initial.iter().all(|r| !r.changed && r.conflict.is_none()));
        let spec = BulkRenameSpec {
            find: "alpha".into(),
            replace: "bravo".into(),
            ..Default::default()
        };
        let rows = preview_bulk_rename(&paths, &spec).unwrap();
        execute_bulk_rename(&rows).unwrap();
        assert_eq!(std::fs::read(root.join("bravo.txt")).unwrap(), b"alpha.txt");
        for path in &paths[1..] {
            assert_eq!(
                std::fs::read(path).unwrap(),
                path.file_name().unwrap().as_encoded_bytes()
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_names_lose_surrounding_spaces_and_may_not_pass_255_bytes() {
        let root =
            std::env::temp_dir().join(format!("file_manager_bulk_trim_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::write(root.join("b.txt"), b"b").unwrap();

        let spec = |template: &str| BulkRenameSpec {
            template: template.to_string(),
            ..Default::default()
        };
        let spaced = preview_bulk_rename(&[root.join("a.txt")], &spec("  {name}x")).unwrap();
        let long = "\u{20ac}".repeat(85);
        let too_long =
            preview_bulk_rename(&[root.join("b.txt")], &spec(&format!("{long}{{name}}"))).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(spaced[0].new_name, "ax.txt");
        assert_eq!(spaced[0].destination, root.join("ax.txt"));
        assert_eq!(spaced[0].conflict, None);
        assert_eq!(
            too_long[0].conflict.as_deref(),
            Some("Name is 260 bytes long; the most is 255.")
        );
    }

    #[test]
    fn a_target_is_taken_by_a_dangling_link_and_by_a_hard_link_to_the_source() {
        let root =
            std::env::temp_dir().join(format!("file_manager_bulk_taken_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::write(root.join("b.txt"), b"b").unwrap();
        std::os::unix::fs::symlink(root.join("nowhere"), root.join("A.txt")).unwrap();
        // The same file under the target name, but an entry of its own (vfat would show "B.txt"
        // for "b.txt" without a second entry).
        std::fs::hard_link(root.join("b.txt"), root.join("B.txt")).unwrap();

        let spec = BulkRenameSpec {
            casing: RenameCasing::Uppercase,
            extension_override: "txt".to_string(),
            ..Default::default()
        };
        let rows = preview_bulk_rename(&[root.join("a.txt"), root.join("b.txt")], &spec).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let found: Vec<_> = rows
            .iter()
            .map(|r| (r.new_name.as_str(), r.conflict.as_deref()))
            .collect();
        assert_eq!(
            found,
            [
                ("A.txt", Some("Target already exists on disk")),
                ("B.txt", Some("Target already exists on disk"))
            ]
        );
    }

    #[test]
    fn casing_keeps_a_dot_at_the_end_of_a_name() {
        let renamed = |extension: &str| {
            let spec = BulkRenameSpec {
                casing: RenameCasing::Uppercase,
                extension_override: extension.to_string(),
                ..Default::default()
            };
            let rows = preview_bulk_rename(&[PathBuf::from("/nowhere/notes.")], &spec).unwrap();
            rows[0].new_name.clone()
        };
        assert_eq!([renamed(""), renamed("txt")], ["NOTES.", "NOTES.txt"]);
    }

    /// A folder and an item inside it renamed together left the item under a temporary name.
    #[test]
    fn an_item_inside_a_renamed_folder_is_a_conflict() {
        let dir = std::env::temp_dir().join(format!("fm-bulk-nested-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/f.txt"), "x").unwrap();
        let spec = BulkRenameSpec {
            casing: RenameCasing::Uppercase,
            ..BulkRenameSpec::default()
        };
        let sources = [dir.join("sub/f.txt"), dir.join("sub")];
        let rows = preview_bulk_rename(&sources, &spec).unwrap();
        let conflicts: Vec<_> = rows.iter().map(|r| r.conflict.as_deref()).collect();
        let result = execute_bulk_rename(&rows);
        let left: Vec<_> = std::fs::read_dir(dir.join("sub"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            conflicts,
            [Some("Inside a folder renamed in this batch"), None]
        );
        assert!(result.is_err());
        assert_eq!(left, ["f.txt"]);
    }

    #[test]
    fn word_casing_preserves_stems_without_words_and_applies_other_rules() {
        let paths = ["---.txt", "🎵.txt", "Two Words.txt"].map(PathBuf::from);
        for (casing, expected) in [
            (RenameCasing::SnakeCase, "two_words.txt"),
            (RenameCasing::KebabCase, "two-words.txt"),
        ] {
            let mut spec = BulkRenameSpec {
                casing,
                ..Default::default()
            };
            let rows = preview_bulk_rename(&paths, &spec).unwrap();
            assert!(rows.iter().all(|r| r.conflict.is_none()));
            assert!(!rows[0].changed && !rows[1].changed);
            assert_eq!(rows[2].new_name, expected);
            spec.find = "---".into();
            spec.replace = "!!!".into();
            spec.extension_override = "md".into();
            let rows = preview_bulk_rename(&paths, &spec).unwrap();
            assert_eq!(rows[0].new_name, "!!!.md");
        }
    }

    /// Title case starts a word after a space or a dash, not after an apostrophe in a word.
    #[test]
    fn title_case_keeps_apostrophes_inside_words() {
        let title = |s: &str| apply_casing(s, RenameCasing::TitleCase);
        assert_eq!(title("don't stop"), "Don't Stop");
        assert_eq!(title("rock\u{2019}n-roll"), "Rock\u{2019}n-Roll");
        assert_eq!(title("'quoted' text"), "'Quoted' Text");
    }

    #[test]
    fn previews_templates_regex_casing_and_detects_collisions() {
        let root =
            std::env::temp_dir().join(format!("file_manager_bulk_ren_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let f1 = root.join("PhotoOne.JPG");
        let f2 = root.join("PhotoTwo.JPG");
        std::fs::write(&f1, b"1").unwrap();
        std::fs::write(&f2, b"2").unwrap();

        let spec = BulkRenameSpec {
            template: "trip_{n:03}_{name}".to_string(),
            casing: RenameCasing::SnakeCase,
            extension_override: "jpg".to_string(),
            ..Default::default()
        };
        let rows = preview_bulk_rename(&[f1.clone(), f2.clone()], &spec).unwrap();
        assert_eq!(rows[0].new_name, "trip_001_photo_one.jpg");
        assert_eq!(rows[1].new_name, "trip_002_photo_two.jpg");
        assert!(rows.iter().all(|r| r.conflict.is_none()));

        let undo_act = execute_bulk_rename(&rows).unwrap();
        assert!(root.join("trip_001_photo_one.jpg").exists());
        assert!(root.join("trip_002_photo_two.jpg").exists());

        let mut hist = UndoHistory::default();
        hist.push(undo_act);
        hist.undo().unwrap();
        assert!(f1.exists() && f2.exists());
        hist.redo().unwrap();
        assert!(root.join("trip_001_photo_one.jpg").exists());

        // Verify duplicate collision detection
        let dup_spec = BulkRenameSpec {
            template: "same_name".to_string(),
            ..Default::default()
        };
        let dup_rows = preview_bulk_rename(
            &[
                root.join("trip_001_photo_one.jpg"),
                root.join("trip_002_photo_two.jpg"),
            ],
            &dup_spec,
        )
        .unwrap();
        assert!(dup_rows.iter().all(|r| r.conflict.is_some()));
        assert!(execute_bulk_rename(&dup_rows).is_err());

        // Names differing only in case are distinct files, so an existing one is a collision.
        let upper = root.join("TRIP_001_PHOTO_ONE.jpg");
        std::fs::write(&upper, b"u").unwrap();
        let case_spec = BulkRenameSpec {
            casing: RenameCasing::Uppercase,
            ..Default::default()
        };
        let case_rows =
            preview_bulk_rename(&[root.join("trip_001_photo_one.jpg")], &case_spec).unwrap();
        assert_eq!(case_rows[0].new_name, "TRIP_001_PHOTO_ONE.jpg");
        assert_eq!(
            case_rows[0].conflict.as_deref(),
            Some("Target already exists on disk")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn plain_find_ignores_case_for_every_letter_and_replaces_literally() {
        let sources = [
            PathBuf::from("/data/Été (1).TXT"),
            PathBuf::from("/data/été.txt"),
        ];
        let names = |find: &str, replace: &str, case_sensitive: bool| -> Vec<String> {
            let spec = BulkRenameSpec {
                find: find.to_string(),
                replace: replace.to_string(),
                case_sensitive,
                ..Default::default()
            };
            preview_bulk_rename(&sources, &spec)
                .unwrap()
                .into_iter()
                .map(|row| row.new_name)
                .collect()
        };
        assert_eq!(
            names("ÉTÉ", "summer", false),
            ["summer (1).TXT", "summer.txt"]
        );
        assert_eq!(names("été", "summer", true), ["Été (1).TXT", "summer.txt"]);
        // Regex characters in Find and `$` in Replace are plain text.
        assert_eq!(names(" (1)", "$1", false), ["Été$1.TXT", "été.txt"]);
    }
}
