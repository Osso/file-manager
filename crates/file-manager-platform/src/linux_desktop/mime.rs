//! The MIME type of a file name, from the shared-mime-info `globs2` patterns.

use std::collections::HashSet;
use std::path::Path;

use super::xdg_dirs;

/// The MIME type shared-mime-info gives `path` by its name, as xdg-open and GIO do: the best
/// match among the `mime/globs2` patterns of the XDG data folders. A folder is
/// `inode/directory`; a name no pattern matches is `application/octet-stream`.
pub fn mime_type_for_path(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".to_string();
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let data_dirs = xdg_dirs(
        dirs::data_dir(),
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    );
    let globs: Vec<String> = data_dirs
        .iter()
        .filter_map(|dir| std::fs::read_to_string(dir.join("mime/globs2")).ok())
        .collect();
    let rules = parse_globs2(globs.iter().map(String::as_str));
    best_glob_match(&rules, &name)
        .unwrap_or("application/octet-stream")
        .to_string()
}

/// One `globs2` line: `weight:type:pattern[:flags]`.
struct GlobRule<'a> {
    weight: u32,
    mime: &'a str,
    pattern: glob::Pattern,
    /// Flagged `cs`: the pattern never matches ignoring case.
    case_sensitive: bool,
}

/// The rules of `files` in order. A pattern listed again for the same type keeps its first line,
/// as in xdgmime: update-mime-database repeats each `cs` line without the flag for old readers.
fn parse_globs2<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<GlobRule<'a>> {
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
        if !seen.insert((mime, pattern)) {
            continue;
        }
        let case_sensitive = fields
            .next()
            .is_some_and(|flags| flags.split(',').any(|f| f == "cs"));
        rules.push(GlobRule {
            weight,
            mime,
            pattern: compiled,
            case_sensitive,
        });
    }
    rules
}

/// The type xdgmime gives `name`: a literal pattern (no wildcard) that equals it wins at once.
/// Otherwise the glob that matches with the highest weight, then the longest pattern (the
/// first such rule on a tie). Each is tried first with the name as written and, only when
/// nothing matches, with the name lower-cased against the rules not flagged `cs` (patterns are
/// compared as written, as xdgmime does), so `x.c` is C, not the C++ `*.C`.
fn best_glob_match<'a>(rules: &[GlobRule<'a>], name: &str) -> Option<&'a str> {
    let lower = name.to_lowercase();
    let matching = |literal: bool, folded: bool| {
        let candidate = if folded { lower.as_str() } else { name };
        rules.iter().filter(move |rule| {
            is_literal_pattern(rule.pattern.as_str()) == literal
                && !(folded && rule.case_sensitive)
                && rule.pattern.matches(candidate)
        })
    };
    let literal = |folded| matching(true, folded).next();
    let best_glob = |folded| {
        matching(false, folded)
            // `max_by_key` keeps the last of equals; the reversed scan makes that the first.
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .max_by_key(|rule| (rule.weight, rule.pattern.as_str().len()))
    };
    literal(false)
        .or_else(|| literal(true))
        .or_else(|| best_glob(false))
        .or_else(|| best_glob(true))
        .map(|rule| rule.mime)
}

/// A pattern without `*`, `?` or `[`: it matches only the name it spells.
fn is_literal_pattern(pattern: &str) -> bool {
    !pattern.contains(['*', '?', '['])
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn glob_type(name: &str) -> Option<&'static str> {
        best_glob_match(&parse_globs2([GLOBS2]), name)
    }

    /// Open With looks types up as xdg-open does; a fixed table of 40 extensions made an
    /// .odt (or any other unlisted type) application/octet-stream, so its defaults were missed.
    #[test]
    fn file_names_get_the_shared_mime_info_type() {
        assert_eq!(
            glob_type("Report.ODT"),
            Some("application/vnd.oasis.opendocument.text")
        );
        assert_eq!(glob_type("main.rs"), Some("text/rust"));
        // The higher weight wins over the shorter rule; the longer pattern on equal weight.
        assert_eq!(glob_type("README.md"), Some("text/markdown"));
        assert_eq!(glob_type("a.tar.gz"), Some("application/x-compressed-tar"));
        assert_eq!(glob_type("readme"), Some("text/x-readme"));
        assert_eq!(glob_type("photo.zzqq"), None);
    }

    /// A pattern as written goes first, so `x.c` is C and `x.C` C++; a `cs` pattern never
    /// matches ignoring case, even though the file repeats it without the flag.
    #[test]
    fn case_sensitive_patterns_match_only_as_written() {
        assert_eq!(glob_type("x.c"), Some("text/x-csrc"));
        assert_eq!(glob_type("x.C"), Some("text/x-c++src"));
        assert_eq!(glob_type("core"), Some("application/x-core"));
        assert_eq!(glob_type("CORE"), None);
    }

    /// A literal file name pattern wins over any glob, whatever the weights (xdgmime checks
    /// literals first).
    #[test]
    fn a_literal_name_pattern_wins_over_globs() {
        let globs = "50:text/markdown:*.md\n10:text/x-readme:README.md\n\
                     50:text/x-makefile:makefile\n50:text/x-other:Makefile:cs\n";
        let rules = parse_globs2([globs]);
        assert_eq!(best_glob_match(&rules, "README.md"), Some("text/x-readme"));
        // As in xdgmime, only the name is lower-cased: `README.md` does not match `readme.md`.
        assert_eq!(best_glob_match(&rules, "readme.MD"), Some("text/markdown"));
        assert_eq!(best_glob_match(&rules, "notes.md"), Some("text/markdown"));
        assert_eq!(best_glob_match(&rules, "Makefile"), Some("text/x-other"));
        assert_eq!(best_glob_match(&rules, "MAKEFILE"), Some("text/x-makefile"));
    }
}
