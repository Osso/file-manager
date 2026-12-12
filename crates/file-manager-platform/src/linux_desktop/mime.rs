//! The MIME type of a file name, from the shared-mime-info `globs2` patterns, and the
//! `mime/subclasses` / `mime/aliases` relations the FileChooser filter matching needs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use file_manager_core::PickerFilter;

use super::mime_cache::{mime_data_dirs, refreshed_mime_db};

/// The MIME type shared-mime-info gives `path` by its name, as xdg-open and GIO do: the best
/// match among the `mime/globs2` patterns of the XDG data folders. A folder is
/// `inode/directory`; a name no pattern matches is `application/octet-stream`.
pub fn mime_type_for_path(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".to_string();
    }
    refreshed_mime_db(&mime_data_dirs())
        .type_of_file(path)
        .to_owned()
}

/// One `globs2` line: `weight:type:pattern[:flags]`.
struct GlobRule {
    weight: u32,
    mime: String,
    pattern: glob::Pattern,
    /// Flagged `cs`: the pattern never matches ignoring case.
    case_sensitive: bool,
}

/// The rules of `files` in order. A pattern listed again for the same type keeps its first line,
/// as in xdgmime: update-mime-database repeats each `cs` line without the flag for old readers.
fn parse_globs2<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<GlobRule> {
    let mut seen = HashSet::new();
    let mut rules = Vec::new();
    for line in files.into_iter().flat_map(str::lines) {
        let mut fields = line.split(':');
        // Comment lines (`#`) have no number first.
        let (Some(Ok(weight)), Some(mime), Some(pattern)) = (
            fields.next().map(str::parse::<u32>),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        // A pattern the glob syntax rejects cannot match any name.
        let Ok(compiled) = glob::Pattern::new(pattern) else {
            continue;
        };
        if !seen.insert((mime.to_string(), pattern.to_string())) {
            continue;
        }
        let case_sensitive = fields
            .next()
            .is_some_and(|flags| flags.split(',').any(|f| f == "cs"));
        rules.push(GlobRule {
            weight,
            mime: mime.to_string(),
            pattern: compiled,
            case_sensitive,
        });
    }
    rules
}

/// The `globs2` rules indexed by pattern shape, so a name is checked against the few rules
/// that can match it instead of all of them: literal names and `*<text>` suffixes are hash
/// lookups, only the other patterns are matched one by one.
struct GlobIndex {
    rules: Vec<GlobRule>,
    /// A pattern without wildcards -> its rules, in file order.
    literals: HashMap<String, Vec<usize>>,
    /// The text after `*` in a pattern with no other wildcard (`*.tar.gz` -> `.tar.gz`) -> its
    /// rules, in file order.
    suffixes: HashMap<String, Vec<usize>>,
    /// Distinct byte lengths in `suffixes`, shortest first.
    suffix_lengths: Vec<usize>,
    /// Every other pattern's rule, in file order.
    others: Vec<usize>,
}

impl GlobIndex {
    fn new(rules: Vec<GlobRule>) -> Self {
        let mut literals: HashMap<String, Vec<usize>> = HashMap::new();
        let mut suffixes: HashMap<String, Vec<usize>> = HashMap::new();
        let mut others = Vec::new();
        for (index, rule) in rules.iter().enumerate() {
            let pattern = rule.pattern.as_str();
            match pattern.strip_prefix('*') {
                _ if is_literal_pattern(pattern) => {
                    literals.entry(pattern.to_string()).or_default().push(index)
                }
                Some(suffix) if is_literal_pattern(suffix) => {
                    suffixes.entry(suffix.to_string()).or_default().push(index)
                }
                _ => others.push(index),
            }
        }
        let mut suffix_lengths: Vec<_> = suffixes.keys().map(String::len).collect();
        suffix_lengths.sort_unstable();
        suffix_lengths.dedup();
        Self {
            rules,
            literals,
            suffixes,
            suffix_lengths,
            others,
        }
    }

    /// Try literal names before globs. Within each group, try the name as written first,
    /// then its lowercase form against patterns not flagged `cs`. A lowercase literal can
    /// therefore beat a glob that matches the original name. Patterns keep their case.
    fn best_match(&self, name: &str) -> Option<&str> {
        let lower = name.to_lowercase();
        let folded = (lower != name).then_some(lower.as_str());
        let literal = |candidate: &str, folded: bool| {
            let indices = self.literals.get(candidate)?;
            indices
                .iter()
                .find(|&&index| !(folded && self.rules[index].case_sensitive))
                .copied()
        };
        literal(name, false)
            .or_else(|| folded.and_then(|text| literal(text, true)))
            .or_else(|| self.best_glob(name, false))
            .or_else(|| folded.and_then(|text| self.best_glob(text, true)))
            .map(|index| self.rules[index].mime.as_str())
    }

    /// The matching non-literal rule with the highest weight, then the longest pattern, then
    /// the first in file order; `folded` skips the rules flagged `cs`.
    fn best_glob(&self, candidate: &str, folded: bool) -> Option<usize> {
        // A byte length can cut through a UTF-8 character. Such a suffix cannot match.
        let by_suffix = self
            .suffix_lengths
            .iter()
            .take_while(|&&len| len <= candidate.len())
            .filter_map(|&len| candidate.get(candidate.len() - len..))
            .filter_map(|suffix| self.suffixes.get(suffix))
            .flatten();
        let by_pattern = self
            .others
            .iter()
            .filter(|&&index| self.rules[index].pattern.matches(candidate));
        by_suffix
            .chain(by_pattern)
            .copied()
            .filter(|&index| !(folded && self.rules[index].case_sensitive))
            .max_by_key(|&index| {
                let rule = &self.rules[index];
                let length = rule.pattern.as_str().len();
                (rule.weight, length, std::cmp::Reverse(index))
            })
    }
}

/// A pattern without `*`, `?` or `[`: it matches only the name it spells.
fn is_literal_pattern(pattern: &str) -> bool {
    !pattern.contains(['*', '?', '['])
}

/// The MIME database: the `globs2` rules, the subclass relations and the aliases.
/// [`super::mime_cache::mime_db`] hands out the process copy, refreshed by
/// `super::mime_cache::refresh_mime_db_if_changed` when its source files move.
/// [`mime_type_for_path`] and the picker's filter matching share it: a folder listing
/// judges every file against it, not only the picker.
pub struct MimeDb {
    globs: GlobIndex,
    /// type -> the types it is a subclass of (from `mime/subclasses`).
    parents: HashMap<String, Vec<String>>,
    /// alias -> the type it stands for (from `mime/aliases`).
    aliases: HashMap<String, String>,
}

impl MimeDb {
    fn from_texts(globs: &[&str], subclasses: &[&str], aliases: &[&str]) -> Self {
        Self {
            globs: GlobIndex::new(parse_globs2(globs.iter().copied())),
            parents: parse_subclasses(subclasses),
            aliases: parse_aliases(aliases),
        }
    }

    /// The database of the XDG data folders in `dirs` (the data home first, then the data
    /// dirs): every folder's patterns take part, and the subclass and alias files merge.
    pub fn from_dirs(dirs: &[PathBuf]) -> Self {
        let read = |file: &str| {
            dirs.iter()
                .filter_map(|dir| read_mime_file(&dir.join("mime").join(file)))
                .collect::<Vec<_>>()
        };
        let globs = read("globs2");
        let subclasses = read("subclasses");
        let aliases = read("aliases");
        Self::from_texts(
            &str_refs(&globs),
            &str_refs(&subclasses),
            &str_refs(&aliases),
        )
    }

    /// Classify a non-directory path using this snapshot's filename rules.
    pub(super) fn type_of_file(&self, path: &Path) -> &str {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.type_of_name(&name)
    }

    /// The MIME type of a file `name`: a name no pattern matches is
    /// `application/octet-stream`, as GIO reports it (the content is not sniffed here).
    pub fn type_of_name(&self, name: &str) -> &str {
        self.globs
            .best_match(name)
            .unwrap_or("application/octet-stream")
    }

    /// `mime` with every alias of it resolved to the real type; no alias is `mime` itself.
    pub fn canonical<'a>(&'a self, mime: &'a str) -> &'a str {
        let mut current = mime;
        let mut seen = HashSet::new();
        while let Some(real) = self.aliases.get(current) {
            if !seen.insert(current) {
                break;
            }
            current = real.as_str();
        }
        current
    }

    /// Whether `file_type` is `rule_type` or a subclass of it: an exact type, a transitive
    /// subclass, or an implicit parent (every `text/*` is under `text/plain`, everything but
    /// `inode/*` under `application/octet-stream`). Both sides are alias-resolved first, so
    /// an `application/ics` rule matches a `text/calendar` file. A `type/*` rule matches by
    /// major type.
    pub fn type_matches(&self, file_type: &str, rule_type: &str) -> bool {
        let file = self.canonical(file_type);
        let rule = self.canonical(rule_type);
        if let Some(major) = rule.strip_suffix("/*") {
            return file.split('/').next() == Some(major);
        }
        file == rule || self.is_subclass(file, rule)
    }

    /// Whether `file` is a subclass of `ancestor`: following `mime/subclasses` transitively,
    /// or an implicit parent (see [`MimeDb::type_matches`]).
    fn is_subclass(&self, file: &str, ancestor: &str) -> bool {
        if is_implicit_subclass(file, ancestor) {
            return true;
        }
        let Some(parents) = self.parents.get(file) else {
            return false;
        };
        let mut pending = vec![parents];
        let mut seen = HashSet::new();
        while let Some(parents) = pending.pop() {
            for parent in parents {
                let parent = self.canonical(parent);
                if parent == ancestor || is_implicit_subclass(parent, ancestor) {
                    return true;
                }
                if seen.insert(parent)
                    && let Some(next) = self.parents.get(parent)
                {
                    pending.push(next);
                }
            }
        }
        false
    }
}

/// The parents shared-mime-info gives every type without saying so.
fn is_implicit_subclass(file: &str, ancestor: &str) -> bool {
    (ancestor == "text/plain" && file.starts_with("text/"))
        || (ancestor == "application/octet-stream" && !file.starts_with("inode/"))
}

/// `mime/subclasses`: `subclass parent` lines; a type listed again gathers more parents.
fn parse_subclasses(files: &[&str]) -> HashMap<String, Vec<String>> {
    let mut parents: HashMap<String, Vec<String>> = HashMap::new();
    for line in files.iter().flat_map(|text| text.lines()) {
        let Some((subclass, parent)) = line.split_once(' ') else {
            continue;
        };
        let parent = parent.trim();
        if subclass.is_empty() || parent.is_empty() {
            continue;
        }
        parents
            .entry(subclass.to_string())
            .or_default()
            .push(parent.to_string());
    }
    parents
}

/// `mime/aliases`: `alias real` lines; the first folder's alias for a type wins.
fn parse_aliases(files: &[&str]) -> HashMap<String, String> {
    let mut aliases = HashMap::new();
    for line in files.iter().flat_map(|text| text.lines()) {
        let Some((alias, real)) = line.split_once(' ') else {
            continue;
        };
        let real = real.trim();
        if !alias.is_empty() && !real.is_empty() {
            aliases
                .entry(alias.to_string())
                .or_insert_with(|| real.to_string());
        }
    }
    aliases
}

/// One shared-mime-info file of a data folder; a missing one is normal, an unreadable one is
/// reported (the type lookups then fall back to `application/octet-stream` for its patterns).
fn read_mime_file(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            eprintln!("file-manager: cannot read {}: {err}", path.display());
            None
        }
    }
}

/// The strings of `texts` as references, for [`MimeDb::from_texts`].
fn str_refs(texts: &[String]) -> Vec<&str> {
    texts.iter().map(String::as_str).collect()
}

/// A [`PickerFilter`] compiled against a [`MimeDb`]: its globs once, its MIME rules as types.
/// Matches a file name (folders never reach it: the listing always shows them).
pub struct FilterMatcher<'a> {
    db: &'a MimeDb,
    globs: Vec<glob::Pattern>,
    mimes: Vec<String>,
}

impl<'a> FilterMatcher<'a> {
    /// The matcher for `filter` in `db`. An invalid glob is reported and never matches.
    pub fn new(db: &'a MimeDb, filter: &PickerFilter) -> Self {
        let (globs, mimes) = compile_filter(filter);
        Self { db, globs, mimes }
    }

    /// Whether the file named `name` matches: any glob on the name (case-sensitive), or any
    /// MIME rule on the type the database gives the name.
    pub fn matches(&self, name: &str) -> bool {
        if self.globs.iter().any(|pattern| pattern.matches(name)) {
            return true;
        }
        if self.mimes.is_empty() {
            return false;
        }
        let file_type = self.db.type_of_name(name);
        self.mimes
            .iter()
            .any(|rule| self.db.type_matches(file_type, rule))
    }
}

/// A filter's rules split into compiled globs and MIME types.
fn compile_filter(filter: &PickerFilter) -> (Vec<glob::Pattern>, Vec<String>) {
    use file_manager_core::FilterRule;
    let mut globs = Vec::new();
    let mut mimes = Vec::new();
    for rule in &filter.rules {
        match rule {
            FilterRule::Glob(pattern) => match glob::Pattern::new(pattern) {
                Ok(compiled) => globs.push(compiled),
                Err(err) => {
                    eprintln!(
                        "file-manager: invalid glob in filter {:?}: {err}",
                        filter.name
                    )
                }
            },
            FilterRule::Mime(mime) => mimes.push(mime.clone()),
        }
    }
    (globs, mimes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use file_manager_core::FilterRule;

    /// Lines as /usr/share/mime/globs2 has them (update-mime-database 2.4).
    const GLOBS2: &str = "# This file was automatically generated\n\
        50:text/rust:*.rs\n\
        50:text/markdown:*.md\n\
        50:application/gzip:*.gz\n\
        50:application/vnd.oasis.opendocument.text:*.odt\n\
        50:application/x-compressed-tar:*.tar.gz\n\
        50:text/x-c++src:*.C:cs\n\
        50:text/x-c++src:*.C\n\
        50:text/x-csrc:*.c:cs\n\
        50:text/x-csrc:*.c\n\
        50:application/x-core:core:cs\n\
        50:application/x-core:core\n\
        10:application/x-genesis-rom:*.md\n\
        10:text/x-readme:readme*\n";

    fn glob_type(name: &str) -> Option<String> {
        GlobIndex::new(parse_globs2([GLOBS2]))
            .best_match(name)
            .map(str::to_string)
    }

    /// Open With looks types up as xdg-open does; a fixed table of 40 extensions made an
    /// .odt (or any other unlisted type) application/octet-stream, so its defaults were missed.
    #[test]
    fn file_names_get_the_shared_mime_info_type() {
        assert_eq!(
            glob_type("Report.ODT"),
            Some("application/vnd.oasis.opendocument.text".to_string())
        );
        assert_eq!(glob_type("main.rs"), Some("text/rust".to_string()));
        // The higher weight wins over the shorter rule; the longer pattern on equal weight.
        assert_eq!(glob_type("README.md"), Some("text/markdown".to_string()));
        assert_eq!(
            glob_type("a.tar.gz"),
            Some("application/x-compressed-tar".to_string())
        );
        assert_eq!(glob_type("readme"), Some("text/x-readme".to_string()));
        assert_eq!(glob_type("photo.zzqq"), None);
    }

    /// A pattern as written goes first, so `x.c` is C and `x.C` C++; a `cs` pattern never
    /// matches ignoring case, even though the file repeats it without the flag.
    #[test]
    fn case_sensitive_patterns_match_only_as_written() {
        assert_eq!(glob_type("x.c"), Some("text/x-csrc".to_string()));
        assert_eq!(glob_type("x.C"), Some("text/x-c++src".to_string()));
        assert_eq!(glob_type("core"), Some("application/x-core".to_string()));
        assert_eq!(glob_type("CORE"), None);
    }

    /// A literal file name pattern wins over any glob, whatever the weights (xdgmime checks
    /// literals first).
    #[test]
    fn a_literal_name_pattern_wins_over_globs() {
        let globs = "50:text/markdown:*.md\n10:text/x-readme:README.md\n\
                     50:text/x-makefile:makefile\n50:text/x-other:Makefile:cs\n\
                     10:text/x-changes:changes.md\n";
        let index = GlobIndex::new(parse_globs2([globs]));
        let matched = |name: &str| index.best_match(name).map(str::to_string);
        assert_eq!(matched("README.md"), Some("text/x-readme".to_string()));
        // As in xdgmime, only the name is lower-cased: `README.md` does not match `readme.md`.
        assert_eq!(matched("readme.MD"), Some("text/markdown".to_string()));
        assert_eq!(matched("notes.md"), Some("text/markdown".to_string()));
        assert_eq!(matched("CHANGES.md"), Some("text/x-changes".to_string()));
        assert_eq!(matched("Makefile"), Some("text/x-other".to_string()));
        assert_eq!(matched("MAKEFILE"), Some("text/x-makefile".to_string()));
    }

    #[test]
    fn compound_suffixes_and_wildcards_match_unicode_names_by_weight() {
        let globs = "10:application/x-any:*\n\
                     50:application/gzip:*.gz\n\
                     70:text/x-cafe:café*\n\
                     80:application/x-compressed-tar:*.tar.gz\n\
                     90:text/x-split:*.éar.gz\n";
        let index = GlobIndex::new(parse_globs2([globs]));
        // The eight-byte suffix starts inside the `é` of `café.tar.gz`.
        assert_eq!(
            index.best_match("café.tar.gz"),
            Some("application/x-compressed-tar")
        );
        assert_eq!(index.best_match("café.txt"), Some("text/x-cafe"));
        assert_eq!(index.best_match("backup.gz"), Some("application/gzip"));
        assert_eq!(index.best_match("photo.zzqq"), Some("application/x-any"));
    }

    const FIXTURE_GLOBS2: &str = "50:image/png:*.png\n50:image/jpeg:*.jpg\n\
        50:text/rust:*.rs\n50:text/x-csrc:*.c\n50:application/pdf:*.pdf\n\
        50:application/ics:*.ics\n50:application/x-foo:*.foo\n50:application/x-bar:*.bar\n";
    const FIXTURE_SUBCLASSES: &str = "application/x-foo application/x-bar\n\
        application/x-bar application/x-baz\ntext/rust text/x-code\n";
    const FIXTURE_ALIASES: &str = "application/ics text/calendar\n\
        application/pdfx application/pdf\n";

    /// A shared-mime-info database in a temp XDG data dir, and the dir to remove afterwards.
    fn fixture_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("fm-mime-{label}-{}-{nanos}", std::process::id()));
        let mime = dir.join("mime");
        std::fs::create_dir_all(&mime).unwrap();
        std::fs::write(mime.join("globs2"), FIXTURE_GLOBS2).unwrap();
        std::fs::write(mime.join("subclasses"), FIXTURE_SUBCLASSES).unwrap();
        std::fs::write(mime.join("aliases"), FIXTURE_ALIASES).unwrap();
        dir
    }

    fn fixture_db(label: &str) -> (PathBuf, MimeDb) {
        let dir = fixture_dir(label);
        let db = MimeDb::from_dirs(std::slice::from_ref(&dir));
        (dir, db)
    }

    fn mime_filter(mime: &str) -> PickerFilter {
        PickerFilter {
            name: mime.to_string(),
            rules: vec![FilterRule::Mime(mime.to_string())],
        }
    }

    /// The database is read from the given XDG data dir (never the user's), and a filter
    /// matches as GIO does: exact type, alias on either side, transitive subclass, the
    /// implicit `text/plain` and `application/octet-stream` parents, and `type/*`.
    #[test]
    fn a_filter_matches_by_exact_alias_subclass_and_implicit_types() {
        let (dir, db) = fixture_db("types");
        assert_eq!(db.type_of_name("photo.png"), "image/png");
        assert_eq!(db.type_of_name("photo.zzq"), "application/octet-stream");
        let matches =
            |rule: &str, name: &str| FilterMatcher::new(&db, &mime_filter(rule)).matches(name);
        // Exact type.
        assert!(matches("image/png", "photo.png"));
        assert!(!matches("image/png", "photo.jpg"));
        assert!(!matches("image/png", "notes.rs"));
        // An alias on the file side: *.ics is application/ics, an alias of text/calendar.
        assert!(matches("text/calendar", "meet.ics"));
        assert!(!matches("text/calendar", "photo.png"));
        // An alias on the rule side: application/pdfx stands for application/pdf.
        assert!(matches("application/pdfx", "doc.pdf"));
        // Transitive subclasses: x-foo -> x-bar -> x-baz.
        assert!(matches("application/x-bar", "a.foo"));
        assert!(matches("application/x-baz", "a.foo"));
        assert!(matches("application/x-baz", "a.bar"));
        assert!(!matches("application/x-baz", "photo.png"));
        // A direct subclass from the file (text/rust -> text/x-code).
        assert!(matches("text/x-code", "main.rs"));
        // Implicit: every text/* is a text/plain.
        assert!(matches("text/plain", "main.rs"));
        assert!(matches("text/plain", "main.c"));
        assert!(!matches("text/plain", "photo.png"));
        // Implicit: everything but inode/* is under application/octet-stream.
        assert!(matches("application/octet-stream", "photo.png"));
        assert!(matches("application/octet-stream", "main.rs"));
        assert!(matches("application/octet-stream", "photo.zzq"));
        assert!(!db.type_matches("inode/directory", "application/octet-stream"));
        // type/* matches by major type.
        assert!(matches("image/*", "photo.png"));
        assert!(matches("image/*", "photo.jpg"));
        assert!(!matches("image/*", "main.rs"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Filter globs match the file name case-sensitively, unlike the database's own lookups.
    #[test]
    fn a_filter_glob_matches_the_name_case_sensitively() {
        let (dir, db) = fixture_db("globs");
        let filter = PickerFilter {
            name: "Rust and C".to_string(),
            rules: vec![
                FilterRule::Glob("*.rs".to_string()),
                FilterRule::Glob("*.C".to_string()),
            ],
        };
        let matcher = FilterMatcher::new(&db, &filter);
        assert!(matcher.matches("main.rs"));
        assert!(matcher.matches("main.C"));
        assert!(!matcher.matches("main.RS"), "case differs");
        assert!(
            !matcher.matches("main.c"),
            "the *.C glob does not fold case"
        );
        assert!(!matcher.matches("photo.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn picker_globs_use_rust_glob_syntax() {
        let db = MimeDb::from_dirs(&[]);
        let matches = |pattern: &str, name: &str| {
            let filter = PickerFilter {
                name: "Documents".to_string(),
                rules: vec![FilterRule::Glob(pattern.to_string())],
            };
            FilterMatcher::new(&db, &filter).matches(name)
        };
        assert!(matches("[!a].txt", "b.txt"));
        assert!(!matches("[!a].txt", "a.txt"));
        assert!(matches("[^a].txt", "a.txt"));
        assert!(matches("[^a].txt", "^.txt"));
        assert!(!matches("[^a].txt", "b.txt"));
        assert!(matches(r"\*", r"\demo"));
        assert!(!matches(r"\*", "*"));
        assert!(!matches("**.txt", "file.txt"));
    }

    /// A filter with an invalid glob skips that rule (reported at build) and still matches
    /// by its other rules, rather than hiding every file.
    #[test]
    fn an_invalid_glob_rule_is_skipped() {
        let (dir, db) = fixture_db("badglob");
        let filter = PickerFilter {
            name: "Mixed".to_string(),
            rules: vec![
                FilterRule::Glob("[abc".to_string()),
                FilterRule::Mime("image/png".to_string()),
            ],
        };
        let matcher = FilterMatcher::new(&db, &filter);
        assert!(matcher.matches("photo.png"));
        assert!(!matcher.matches("notes.rs"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn subclass_and_alias_parsing_takes_the_first_alias() {
        let parents = parse_subclasses(&["a/b c/d\n\nbrokenline\n a/b "]);
        assert_eq!(
            parents,
            HashMap::from([("a/b".to_string(), vec!["c/d".to_string()])])
        );
        let aliases = parse_aliases(&["one two\none three\n\n flag"]);
        assert_eq!(
            aliases,
            HashMap::from([("one".to_string(), "two".to_string())])
        );
    }

    #[test]
    fn subclass_cycle_terminates_and_resolves_aliased_parents() {
        let db = MimeDb::from_texts(
            &[],
            &["application/x-leaf application/x-mid-alias\n\
              application/x-mid application/x-root\n\
              application/x-root application/x-leaf\n"],
            &["application/x-mid-alias application/x-mid\n"],
        );
        assert!(db.type_matches("application/x-leaf", "application/x-mid"));
        assert!(db.type_matches("application/x-leaf", "application/x-root"));
        assert!(!db.type_matches("application/x-leaf", "application/x-unrelated"));
    }
}
