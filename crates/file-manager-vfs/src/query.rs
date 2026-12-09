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

#[derive(Debug, Clone)]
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
        if self.only_dirs && !cand.is_dir {
            return false;
        }
        if self.only_files && cand.is_dir {
            return false;
        }
        if !self.size_filters.is_empty() {
            // Size filters exclude directories unless `dir:` was explicitly combined.
            if cand.is_dir && !self.only_dirs {
                return false;
            }
            for sf in &self.size_filters {
                if !sf.matches(cand.size) {
                    return false;
                }
            }
        }
        if !self.include_exts.is_empty() || !self.exclude_exts.is_empty() {
            let ext = if cand.is_dir {
                ""
            } else {
                cand.name_lower
                    .rsplit_once('.')
                    .map(|(_, e)| e)
                    .unwrap_or("")
            };
            if !self.include_exts.is_empty() && !self.include_exts.iter().any(|e| e == ext) {
                return false;
            }
            if !self.exclude_exts.is_empty() && self.exclude_exts.iter().any(|e| e == ext) {
                return false;
            }
        }
        for term in &self.include_terms {
            if !cand.name_lower.contains(term.as_str()) {
                return false;
            }
        }
        for term in &self.exclude_terms {
            if cand.name_lower.contains(term.as_str()) {
                return false;
            }
        }
        if !self.regexes.iter().all(|re| re.is_match(cand.name_lower)) {
            return false;
        }
        !self
            .exclude_regexes
            .iter()
            .any(|re| re.is_match(cand.name_lower))
    }

    /// Evaluates path-level predicates: `path:` / `in:` against the full path; `!term`,
    /// `!path:` and `!in:` against the path below the searched folder, so the folder's own
    /// location (say `/tmp/…` with `!tmp`) never excludes everything.
    pub fn matches_full_path(&self, full_path_lower: &str, below_root_lower: &str) -> bool {
        for pf in &self.path_filters {
            if !full_path_lower.contains(pf.as_str()) {
                return false;
            }
        }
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
    let mut q = ParsedQuery {
        include_terms: Vec::new(),
        exclude_terms: Vec::new(),
        include_exts: Vec::new(),
        exclude_exts: Vec::new(),
        only_dirs: false,
        only_files: false,
        size_filters: Vec::new(),
        path_filters: Vec::new(),
        exclude_paths: Vec::new(),
        regexes: Vec::new(),
        exclude_regexes: Vec::new(),
    };

    for token in tokenize_query(raw) {
        if token.is_empty() {
            continue;
        }
        let (negated, body) = if let Some(rest) = token.strip_prefix('!') {
            (true, rest)
        } else {
            (false, token.as_str())
        };
        if body.is_empty() {
            continue;
        }

        let lower = body.to_lowercase();
        let is_regex = body.len() >= 3 && body.starts_with('/') && body.ends_with('/');
        // Regex literal `/pattern/`
        if is_regex {
            let pattern = &body[1..body.len() - 1];
            let re = RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|e| {
                    // The last line names the cause; the ones above draw a caret under it.
                    let cause = e.to_string();
                    let cause = cause.lines().last().unwrap_or_default().trim().to_string();
                    format!("Invalid regex {body}: {cause}")
                })?;
            if negated {
                q.exclude_regexes.push(re);
            } else {
                q.regexes.push(re);
            }
            continue;
        }

        // Type shortcuts (`dir:`, `folder:`, `file:`)
        if matches!(lower.as_str(), "dir:" | "folder:" | "is:dir" | "is:folder") {
            if negated {
                q.only_files = true;
            } else {
                q.only_dirs = true;
            }
            continue;
        }
        if matches!(lower.as_str(), "file:" | "is:file") {
            if negated {
                q.only_dirs = true;
            } else {
                q.only_files = true;
            }
            continue;
        }

        // Extension filter (`ext:rs;toml;md`)
        if let Some(exts_raw) = lower.strip_prefix("ext:") {
            let exts: Vec<String> = exts_raw
                .split([';', ','])
                .map(|s| s.trim().trim_start_matches('.').to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if exts.is_empty() {
                return Err(format!("{body} needs an extension, e.g. ext:pdf;docx"));
            }
            if negated {
                q.exclude_exts.extend(exts);
            } else {
                q.include_exts.extend(exts);
            }
            continue;
        }

        // Size filter (`size:>50mb`, `size:<=10kb`, `size:0`)
        if let Some(size_raw) = lower.strip_prefix("size:") {
            let mut cmp = parse_size_comparison(size_raw)
                .ok_or_else(|| format!("Invalid size filter {body}, e.g. size:>10mb"))?;
            cmp.negated = negated;
            q.size_filters.push(cmp);
            continue;
        }

        // Path filter (`path:src/ui` or `in:downloads`)
        if let Some(p_raw) = lower
            .strip_prefix("path:")
            .or_else(|| lower.strip_prefix("in:"))
        {
            let norm = p_raw.trim();
            if norm.is_empty() {
                return Err(format!("{body} needs a folder name, e.g. path:src/ui"));
            }
            if negated {
                q.exclude_paths.push(norm.to_string());
            } else {
                q.path_filters.push(norm.to_string());
            }
            continue;
        }

        if negated {
            q.exclude_terms.push(lower);
        } else {
            q.include_terms.push(lower);
        }
    }

    Ok(q)
}

fn tokenize_query(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;

    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            other => cur.push(other),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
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
    let num: f64 = s[..split_at].parse().ok()?;
    let unit = s[split_at..].trim();
    let mult: f64 = match unit {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult).max(0.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_filter_matches_slash_separated_fragments() {
        let q = parse_query("mod path:src/ui").unwrap();
        assert!(q.matches_full_path("/repo/src/ui/mod.rs", "/repo/src/ui/mod.rs"));
        assert!(!q.matches_full_path("/repo/src/core/mod.rs", "/repo/src/core/mod.rs"));
    }

    #[test]
    fn parses_and_matches_everything_syntax() {
        let q = parse_query("invoice ext:pdf;docx size:>1mb !draft path:finance").unwrap();
        assert_eq!(q.include_terms, vec!["invoice"]);
        assert_eq!(q.exclude_terms, vec!["draft"]);
        assert_eq!(q.include_exts, vec!["pdf", "docx"]);
        assert_eq!(q.path_filters, vec!["finance"]);
        assert_eq!(q.size_filters.len(), 1);
        assert_eq!(q.size_filters[0].bytes, 1024 * 1024);

        assert!(q.matches_fast(QueryCandidate {
            name_lower: "invoice_2026.pdf",
            is_dir: false,
            size: 2 * 1024 * 1024,
        }));
        assert!(!q.matches_fast(QueryCandidate {
            name_lower: "invoice_draft.pdf",
            is_dir: false,
            size: 2 * 1024 * 1024,
        }));
        assert!(!q.matches_fast(QueryCandidate {
            name_lower: "invoice_2026.pdf",
            is_dir: false,
            size: 512,
        }));
        assert!(q.matches_full_path(
            "/docs/finance/invoice_2026.pdf",
            "/docs/finance/invoice_2026.pdf"
        ));
        assert!(!q.matches_full_path(
            "/docs/personal/invoice_2026.pdf",
            "/docs/personal/invoice_2026.pdf"
        ));
        assert!(!q.matches_full_path(
            "/docs/finance/draft/invoice_2026.pdf",
            "/docs/finance/draft/invoice_2026.pdf"
        ));
    }

    #[test]
    fn supports_dir_file_and_regex_filters() {
        let q_dir = parse_query("dir: src").unwrap();
        assert!(q_dir.matches_fast(QueryCandidate {
            name_lower: "src",
            is_dir: true,
            size: 0,
        }));
        assert!(!q_dir.matches_fast(QueryCandidate {
            name_lower: "src.rs",
            is_dir: false,
            size: 100,
        }));

        let q_re = parse_query(r"/^cargo\.(toml|lock)$/").unwrap();
        assert!(q_re.matches_fast(QueryCandidate {
            name_lower: "cargo.toml",
            is_dir: false,
            size: 100,
        }));
        assert!(!q_re.matches_fast(QueryCandidate {
            name_lower: "my_cargo.toml",
            is_dir: false,
            size: 100,
        }));
    }

    #[test]
    fn a_malformed_filter_is_an_error_not_a_name_that_never_matches() {
        let err = |q: &str| parse_query(q).err().unwrap();
        assert_eq!(err("/foo(/"), "Invalid regex /foo(/: error: unclosed group");
        assert_eq!(
            err("a size:big"),
            "Invalid size filter size:big, e.g. size:>10mb"
        );
        assert_eq!(err("ext:"), "ext: needs an extension, e.g. ext:pdf;docx");
        assert_eq!(err("in:"), "in: needs a folder name, e.g. path:src/ui");
        assert_eq!(
            err("!size:big"),
            "Invalid size filter size:big, e.g. size:>10mb"
        );
        assert!(parse_query("size:>1mb ext:rs in:src /^a/").is_ok());
    }
}
