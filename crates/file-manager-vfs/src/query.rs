//! Everything-style search query parser & matcher.
//!
//! Supported syntax:
//! - Multiple space-separated terms (logical AND) and `"quoted phrases"`
//! - Negation with `!` on any term or filter (e.g. `!target`, `!ext:pdb`, `!size:>1mb`, `!in:tmp`)
//! - Extension filters: `ext:rs` or `ext:rs;toml;md`
//! - Entry type filters: `dir:` / `folder:` (folders only), `file:` (files only)
//! - Size comparisons: `size:>50mb`, `size:<10kb`, `size:>=1gib`, `size:0`
//! - Path filter: `path:src/ui` or `in:downloads`
//! - Case-insensitive regular expressions: `/^cargo.*\.toml$/`

use regex::{Regex, RegexBuilder};
use std::path::Path;

use crate::search::fold_case;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeOp {
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Equal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeComparison {
    pub op: SizeOp,
    pub bytes: u64,
    /// `!size:…`: keeps the sizes the comparison rejects.
    pub negated: bool,
}

impl SizeComparison {
    pub fn matches(self, size: u64) -> bool {
        self.compare(size) != self.negated
    }

    fn compare(self, size: u64) -> bool {
        match self.op {
            SizeOp::Greater => size > self.bytes,
            SizeOp::GreaterEq => size >= self.bytes,
            SizeOp::Less => size < self.bytes,
            SizeOp::LessEq => size <= self.bytes,
            SizeOp::Equal => size == self.bytes,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedQuery {
    pub include_terms: Vec<String>,
    pub exclude_terms: Vec<String>,
    pub include_exts: Vec<String>,
    pub exclude_exts: Vec<String>,
    pub only_dirs: bool,
    pub only_files: bool,
    pub size_filters: Vec<SizeComparison>,
    pub path_filters: Vec<String>,
    pub exclude_paths: Vec<String>,
    pub regexes: Vec<Regex>,
    pub exclude_regexes: Vec<Regex>,
}

/// Lightweight view of an indexed or walked filesystem entry evaluated against a `ParsedQuery`.
#[derive(Debug, Clone, Copy)]
pub struct QueryCandidate<'a> {
    /// The name as it is, for `/regex/` (which is case-insensitive itself).
    pub name: &'a str,
    pub name_lower: &'a str,
    pub is_dir: bool,
    pub size: u64,
}

impl ParsedQuery {
    /// Returns `true` when the query contains no filtering criteria at all.
    pub fn is_empty(&self) -> bool {
        self.include_terms.is_empty()
            && self.exclude_terms.is_empty()
            && self.include_exts.is_empty()
            && self.exclude_exts.is_empty()
            && !self.only_dirs
            && !self.only_files
            && self.size_filters.is_empty()
            && self.path_filters.is_empty()
            && self.exclude_paths.is_empty()
            && self.regexes.is_empty()
            && self.exclude_regexes.is_empty()
    }

    /// Fast pre-filter evaluated strictly on name, directory flag, and size before reconstructing full path.
    pub fn matches_fast(&self, cand: QueryCandidate<'_>) -> bool {
        self.matches_kind(cand.is_dir)
            && self.matches_size(cand)
            && self.matches_extension(cand)
            && self.matches_name_terms(cand.name_lower)
            && self.matches_regexes(cand.name)
    }

    /// `dir:` / `file:`.
    fn matches_kind(&self, is_dir: bool) -> bool {
        !(self.only_dirs && !is_dir) && !(self.only_files && is_dir)
    }

    /// Every `size:`; a size filter keeps files only (`parse_query` rejects it with `dir:`).
    fn matches_size(&self, cand: QueryCandidate<'_>) -> bool {
        self.size_filters.is_empty()
            || (!cand.is_dir && self.size_filters.iter().all(|sf| sf.matches(cand.size)))
    }

    /// `ext:` and `!ext:`; a folder has no extension.
    fn matches_extension(&self, cand: QueryCandidate<'_>) -> bool {
        if self.include_exts.is_empty() && self.exclude_exts.is_empty() {
            return true;
        }
        let ext = if cand.is_dir {
            ""
        } else {
            crate::local::extension_of(cand.name_lower)
        };
        (self.include_exts.is_empty() || self.include_exts.iter().any(|e| e == ext))
            && !self.exclude_exts.iter().any(|e| e == ext)
    }

    /// Every plain term in the name, no `!term` in it.
    fn matches_name_terms(&self, name_lower: &str) -> bool {
        self.include_terms
            .iter()
            .all(|term| name_lower.contains(term.as_str()))
            && !self
                .exclude_terms
                .iter()
                .any(|term| name_lower.contains(term.as_str()))
    }

    /// Every `/regex/` matches, no negated one does. On the real name: lowercased, `[A-Z]` or
    /// `(?-i)` would match the wrong names.
    fn matches_regexes(&self, name: &str) -> bool {
        self.regexes.iter().all(|re| re.is_match(name))
            && !self.exclude_regexes.iter().any(|re| re.is_match(name))
    }

    /// Evaluates path-level predicates: `path:` / `in:` against the full path; `!term`,
    /// `!path:` and `!in:` against the path below the searched folder, so the folder's own
    /// location (say `/tmp/…` with `!tmp`) never excludes everything.
    pub fn matches_path(&self, path: &Path, root: &Path) -> bool {
        if !self.path_filters.is_empty() {
            let full = fold_case(&path.to_string_lossy());
            if !self.path_filters.iter().all(|term| full.contains(term)) {
                return false;
            }
        }
        if self.exclude_terms.is_empty() && self.exclude_paths.is_empty() {
            return true;
        }
        let below_root = path.strip_prefix(root).unwrap_or(path);
        let below_root_lower = fold_case(&below_root.to_string_lossy());
        !self
            .exclude_terms
            .iter()
            .chain(&self.exclude_paths)
            .any(|ex| below_root_lower.contains(ex.as_str()))
    }

    /// Computes a lightweight relevance score (lower is better) for sorting top hits.
    pub fn relevance_rank(&self, name_lower: &str, is_dir: bool) -> u8 {
        if let Some(first) = self.include_terms.first() {
            if name_lower == first {
                return 0;
            }
            if name_lower.starts_with(first.as_str()) {
                return if is_dir { 1 } else { 2 };
            }
            return if is_dir { 3 } else { 4 };
        }
        if is_dir { 3 } else { 4 }
    }
}

/// Parses an Everything-style query string into structured predicates.
pub fn parse_query(raw: &str) -> Result<ParsedQuery, String> {
    let mut q = ParsedQuery::default();
    for token in tokenize_query(raw) {
        if token.body.is_empty() && token.negated {
            return Err("! needs a word or filter right after it, e.g. !draft".to_string());
        }
        if token.body.is_empty() {
            continue;
        }
        if token.quoted {
            // Quoted text is a name to find, never a filter: `"ext:rs"`, `"!draft"`.
            choose(&mut q.include_terms, &mut q.exclude_terms, token.negated)
                .push(fold_case(&token.body));
        } else {
            q.add_term(&token.body, token.negated)?;
        }
    }
    if q.only_dirs && q.only_files {
        return Err("dir: and file: exclude each other: nothing can match".to_string());
    }
    if q.only_dirs && !q.size_filters.is_empty() {
        return Err("size: applies to files only, so it cannot be used with dir:".to_string());
    }
    Ok(q)
}

impl ParsedQuery {
    /// Adds one query term; `negated` (a leading `!`) turns it into an exclusion.
    /// `dir:` (`folders`) or `file:`; negated, the other kind.
    fn keep_only(&mut self, folders: bool, negated: bool) {
        if folders != negated {
            self.only_dirs = true;
        } else {
            self.only_files = true;
        }
    }

    fn add_term(&mut self, body: &str, negated: bool) -> Result<(), String> {
        let lower = fold_case(body);
        if body.len() >= 3 && body.starts_with('/') && body.ends_with('/') {
            let re = parse_regex_literal(body)?;
            choose(&mut self.regexes, &mut self.exclude_regexes, negated).push(re);
        } else if matches!(lower.as_str(), "dir:" | "folder:" | "is:dir" | "is:folder") {
            self.keep_only(true, negated);
        } else if matches!(lower.as_str(), "file:" | "is:file") {
            self.keep_only(false, negated);
        } else if let Some(exts_raw) = lower.strip_prefix("ext:") {
            // `ext:rs;toml;md`
            let exts = parse_extension_list(exts_raw);
            if exts.is_empty() {
                return Err(format!("{body} needs an extension, e.g. ext:pdf;docx"));
            }
            choose(&mut self.include_exts, &mut self.exclude_exts, negated).extend(exts);
        } else if let Some(size_raw) = lower.strip_prefix("size:") {
            // `size:>50mb`, `size:<=10kb`, `size:0`
            let mut cmp = parse_size_comparison(size_raw)
                .ok_or_else(|| format!("Invalid size filter {body}, e.g. size:>10mb"))?;
            cmp.negated = negated;
            self.size_filters.push(cmp);
        } else if let Some(p_raw) = lower
            .strip_prefix("path:")
            .or_else(|| lower.strip_prefix("in:"))
        {
            let norm = p_raw.trim();
            if norm.is_empty() {
                return Err(format!("{body} needs part of a path, e.g. {body}src/ui"));
            }
            choose(&mut self.path_filters, &mut self.exclude_paths, negated).push(norm.to_string());
        } else {
            choose(&mut self.include_terms, &mut self.exclude_terms, negated).push(lower);
        }
        Ok(())
    }
}

/// The exclusion list for a negated term, otherwise the inclusion list.
fn choose<'a, T>(
    include: &'a mut Vec<T>,
    exclude: &'a mut Vec<T>,
    negated: bool,
) -> &'a mut Vec<T> {
    if negated { exclude } else { include }
}

/// The extensions of `ext:rs;toml,.md`, without dots; empty parts dropped.
fn parse_extension_list(raw: &str) -> Vec<String> {
    raw.split([';', ','])
        .map(|s| s.trim().trim_start_matches('.').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Compiles a `/pattern/` term, case-insensitive.
fn parse_regex_literal(body: &str) -> Result<Regex, String> {
    RegexBuilder::new(&body[1..body.len() - 1])
        .case_insensitive(true)
        .build()
        .map_err(|e| {
            // The last line names the cause; the ones above draw a caret under it.
            let cause = e.to_string();
            let cause = cause.lines().last().unwrap_or_default().trim().to_string();
            format!("Invalid regex {body}: {cause}")
        })
}

/// One word of a query.
#[derive(Debug, Default)]
struct Token {
    body: String,
    /// A `!` before it, outside quotes.
    negated: bool,
    /// Part of it was in quotes, so it is a literal name.
    quoted: bool,
}

fn tokenize_query(raw: &str) -> Vec<Token> {
    let mut words = Tokenizer::default();
    // Characters before `resume` are already in a `/regex/` token.
    let mut resume = 0;
    for (at, ch) in raw.char_indices() {
        if at < resume {
            continue;
        }
        if let Some(len) = words.regex_at(&raw[at..]) {
            words.cur.body.push_str(&raw[at..at + len]);
            words.started = true;
            resume = at + len;
            continue;
        }
        words.push_char(ch);
    }
    words.finish()
}

/// The words of a query read so far, and the one being read.
#[derive(Default)]
struct Tokenizer {
    out: Vec<Token>,
    cur: Token,
    started: bool,
    in_quotes: bool,
}

impl Tokenizer {
    /// The length of a `/regex/` starting `text`, when one can start here: a `/regex/` keeps
    /// its spaces, so it is taken whole (see [`regex_literal_len`]).
    fn regex_at(&self, text: &str) -> Option<usize> {
        let at_word_start = !self.in_quotes && self.cur.body.is_empty() && !self.cur.quoted;
        (at_word_start && text.starts_with('/'))
            .then(|| regex_literal_len(text))
            .flatten()
    }

    fn push_char(&mut self, ch: char) {
        match ch {
            '"' => {
                self.in_quotes = !self.in_quotes;
                self.cur.quoted = true;
                self.started = true;
            }
            c if c.is_whitespace() && !self.in_quotes => {
                if self.started {
                    self.out.push(std::mem::take(&mut self.cur));
                    self.started = false;
                }
            }
            '!' if !self.in_quotes && !self.started => {
                self.cur.negated = true;
                self.started = true;
            }
            other => {
                self.cur.body.push(other);
                self.started = true;
            }
        }
    }

    fn finish(mut self) -> Vec<Token> {
        if self.started {
            self.out.push(self.cur);
        }
        self.out
    }
}

/// The length of the `/regex/` at the start of `text`: up to the first later `/` that is not
/// escaped and ends a word (end of text or whitespace after it). `None` when no `/` closes it,
/// so `/home docs` stays two words.
fn regex_literal_len(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (at, ch) in text.char_indices().skip(1) {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '/' => {
                let end = at + 1;
                let ends_word = text[end..].chars().next().is_none_or(char::is_whitespace);
                if ends_word && end >= 3 {
                    return Some(end);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_size_comparison(raw: &str) -> Option<SizeComparison> {
    let s = raw.trim();
    let (op, rest) = if let Some(r) = s.strip_prefix(">=") {
        (SizeOp::GreaterEq, r)
    } else if let Some(r) = s.strip_prefix("<=") {
        (SizeOp::LessEq, r)
    } else if let Some(r) = s.strip_prefix('>') {
        (SizeOp::Greater, r)
    } else if let Some(r) = s.strip_prefix('<') {
        (SizeOp::Less, r)
    } else if let Some(r) = s.strip_prefix('=') {
        (SizeOp::Equal, r)
    } else {
        (SizeOp::Equal, s)
    };

    let bytes = parse_byte_literal(rest.trim())?;
    Some(SizeComparison {
        op,
        bytes,
        negated: false,
    })
}

fn parse_byte_literal(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let split_at = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let number = &s[..split_at];
    let mult: u64 = match s[split_at..].trim() {
        "" | "b" => 1,
        "k" | "kb" => 1_000,
        "m" | "mb" => 1_000_000,
        "g" | "gb" => 1_000_000_000,
        "t" | "tb" => 1_000_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        "tib" => 1 << 40,
        _ => return None,
    };
    // A size past u64 is malformed like any other. Whole numbers are exact up to u64::MAX;
    // `as` would quietly make a larger fraction u64::MAX.
    if let Ok(whole) = number.parse::<u64>() {
        return whole.checked_mul(mult);
    }
    let bytes = number.parse::<f64>().ok()? * mult as f64;
    (bytes < u64::MAX as f64).then_some(bytes as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kb_mb_gb_are_powers_of_1000_and_kib_mib_gib_of_1024() {
        let bytes = |query: &str| parse_query(query).unwrap().size_filters[0].bytes;
        assert_eq!(bytes("size:>1.5mb"), 1_500_000);
        assert_eq!(bytes("size:>2k"), 2_000);
        assert_eq!(bytes("size:>3gb"), 3_000_000_000);
        assert_eq!(bytes("size:>1tb"), 1_000_000_000_000);
        assert_eq!(bytes("size:>1.5mib"), 1_572_864);
        assert_eq!(bytes("size:>2kib"), 2_048);
        assert_eq!(bytes("size:>1gib"), 1 << 30);
        assert_eq!(bytes("size:>1tib"), 1 << 40);

        let over = parse_query("size:>1.5mb").unwrap();
        assert!(over.matches_fast(QueryCandidate {
            name: "a.bin",
            name_lower: "a.bin",
            is_dir: false,
            size: 1_550_000,
        }));
    }

    /// A `/regex/` keeps its spaces; a `/` that never closes leaves plain words, as before.
    #[test]
    fn a_regex_with_spaces_is_one_term() {
        let q = parse_query("/a b/ !/old copy/ docs").unwrap();
        assert_eq!(q.regexes.len(), 1);
        assert!(q.regexes[0].is_match("a b.txt"));
        assert_eq!(q.exclude_regexes.len(), 1);
        assert!(q.exclude_regexes[0].is_match("my old copy.txt"));
        assert_eq!(q.include_terms, ["docs"]);
        let q = parse_query("/home docs").unwrap();
        assert!(q.regexes.is_empty());
        assert_eq!(q.include_terms, ["/home", "docs"]);
        let q = parse_query(r"/a\/ b/").unwrap();
        assert!(q.regexes[0].is_match("a/ b"));
    }

    /// A `!` with nothing after it is an error, not dropped: `! draft` would otherwise find
    /// `draft` instead of leaving it out.
    #[test]
    fn a_bare_exclamation_mark_is_an_error() {
        for query in ["! draft", "!", "report !"] {
            let err = parse_query(query).unwrap_err();
            assert!(err.contains("! needs a word"), "{query}: {err}");
        }
        assert!(parse_query("!draft").is_ok());
    }

    #[test]
    fn quoted_text_is_a_literal_name() {
        let q = parse_query("\"ext:rs\" !\"draft copy\" \"!important\"").unwrap();
        assert_eq!(q.include_terms, ["ext:rs", "!important"]);
        assert_eq!(q.exclude_terms, ["draft copy"]);
        assert!(q.include_exts.is_empty());
        // Unquoted, the same words are still filters.
        let q = parse_query("ext:rs !draft").unwrap();
        assert_eq!(q.include_exts, ["rs"]);
        assert_eq!(q.exclude_terms, ["draft"]);
    }

    #[test]
    fn contradictory_type_filters_are_an_error() {
        assert!(parse_query("dir: file:").is_err());
        assert!(parse_query("dir: !dir:").is_err());
        assert!(parse_query("dir: size:>0").is_err());
        assert!(parse_query("dir: report").is_ok());
        assert!(parse_query("file: size:>1kb").is_ok());
    }

    #[test]
    fn path_filter_matches_slash_separated_fragments() {
        let q = parse_query("mod path:src/ui").unwrap();
        let root = Path::new("/repo");
        assert!(q.matches_path(Path::new("/repo/SRC/UI/mod.rs"), root));
        assert!(!q.matches_path(Path::new("/repo/src/core/mod.rs"), root));
        let by_name = parse_query("in:dat").unwrap();
        assert!(by_name.matches_path(Path::new("/repo/x.dat"), root));
        let exclude = parse_query("!in:dat").unwrap();
        assert!(!exclude.matches_path(Path::new("/repo/x.DAT"), root));
        assert!(exclude.matches_path(Path::new("/data/x.txt"), Path::new("/data")));
    }

    #[test]
    fn parses_and_matches_everything_syntax() {
        let q = parse_query("invoice ext:pdf;docx size:>1mb !draft path:finance").unwrap();
        assert_eq!(q.include_terms, vec!["invoice"]);
        assert_eq!(q.exclude_terms, vec!["draft"]);
        assert_eq!(q.include_exts, vec!["pdf", "docx"]);
        assert_eq!(q.path_filters, vec!["finance"]);
        assert_eq!(q.size_filters.len(), 1);
        assert_eq!(q.size_filters[0].bytes, 1_000_000);

        assert!(q.matches_fast(QueryCandidate {
            name: "invoice_2026.pdf",
            name_lower: "invoice_2026.pdf",
            is_dir: false,
            size: 2 * 1024 * 1024,
        }));
        assert!(!q.matches_fast(QueryCandidate {
            name: "invoice_draft.pdf",
            name_lower: "invoice_draft.pdf",
            is_dir: false,
            size: 2 * 1024 * 1024,
        }));
        assert!(!q.matches_fast(QueryCandidate {
            name: "invoice_2026.pdf",
            name_lower: "invoice_2026.pdf",
            is_dir: false,
            size: 512,
        }));
        let root = Path::new("/docs");
        assert!(q.matches_path(Path::new("/docs/finance/invoice_2026.pdf"), root));
        assert!(!q.matches_path(Path::new("/docs/personal/invoice_2026.pdf"), root));
        assert!(!q.matches_path(Path::new("/docs/finance/draft/invoice_2026.pdf"), root));
    }

    #[test]
    fn supports_dir_file_and_regex_filters() {
        let q_dir = parse_query("dir: src").unwrap();
        assert!(q_dir.matches_fast(QueryCandidate {
            name: "src",
            name_lower: "src",
            is_dir: true,
            size: 0,
        }));
        assert!(!q_dir.matches_fast(QueryCandidate {
            name: "src.rs",
            name_lower: "src.rs",
            is_dir: false,
            size: 100,
        }));

        let q_re = parse_query(r"/^cargo\.(toml|lock)$/").unwrap();
        assert!(q_re.matches_fast(QueryCandidate {
            name: "cargo.toml",
            name_lower: "cargo.toml",
            is_dir: false,
            size: 100,
        }));
        assert!(!q_re.matches_fast(QueryCandidate {
            name: "my_cargo.toml",
            name_lower: "my_cargo.toml",
            is_dir: false,
            size: 100,
        }));
    }

    #[test]
    fn regex_sees_the_real_name_and_a_dotfile_has_no_extension() {
        let matches = |query: &str, name: &str| {
            parse_query(query).unwrap().matches_fast(QueryCandidate {
                name,
                name_lower: &name.to_lowercase(),
                is_dir: false,
                size: 1,
            })
        };
        // Case-insensitive as before...
        assert!(matches("/^CARGO/", "Cargo.toml"));
        // ...but a case class or (?-i) sees the real letters.
        assert!(matches("/^[A-Z]/", "Cargo.toml"));
        assert!(!matches("/(?-i)^[A-Z]/", "cargo.toml"));
        assert!(matches("/(?-i)^Cargo/", "Cargo.toml"));
        // As in folder listings: ".bashrc" has no extension, "a.tar.gz" has "gz".
        assert!(!matches("ext:bashrc", ".bashrc"));
        assert!(matches("ext:gz", "a.tar.gz"));
    }

    #[test]
    fn a_malformed_filter_is_an_error_not_a_name_that_never_matches() {
        let err = |q: &str| parse_query(q).err().unwrap();
        assert_eq!(err("/foo(/"), "Invalid regex /foo(/: error: unclosed group");
        assert_eq!(
            err("a size:big"),
            "Invalid size filter size:big, e.g. size:>10mb"
        );
        assert_eq!(
            err("size:>99999999999999999999tb"),
            "Invalid size filter size:>99999999999999999999tb, e.g. size:>10mb"
        );
        assert_eq!(err("ext:"), "ext: needs an extension, e.g. ext:pdf;docx");
        assert_eq!(err("in:"), "in: needs part of a path, e.g. in:src/ui");
        assert_eq!(err("path:"), "path: needs part of a path, e.g. path:src/ui");
        assert_eq!(
            err("!size:big"),
            "Invalid size filter size:big, e.g. size:>10mb"
        );
        assert!(parse_query("size:>1mb ext:rs in:src /^a/").is_ok());
        // The largest size is exact; one past it, or a whole number that overflows with its
        // unit, is invalid. A fraction still works.
        assert_eq!(parse_byte_literal("18446744073709551615"), Some(u64::MAX));
        assert_eq!(parse_byte_literal("18446744073709551616"), None);
        assert_eq!(parse_byte_literal("16777216tib"), None);
        assert_eq!(parse_byte_literal("16777215tib"), Some(16_777_215 << 40));
        assert_eq!(parse_byte_literal("18446745tb"), None);
        assert_eq!(
            parse_byte_literal("18446744tb"),
            Some(18_446_744_000_000_000_000)
        );
        assert_eq!(parse_byte_literal("1.5kib"), Some(1536));
    }
}
