//! Lightweight source code syntax highlighting.

use super::*;

/// Lightweight per-line syntax highlighter producing sorted, non-overlapping byte ranges
/// guaranteed safe for GPUI `StyledText::with_highlights`.
pub fn highlight_code_lines(
    text: &str,
    ext: &str,
    max_lines: usize,
    palette: Palette,
) -> Vec<HighlightedLine> {
    let comments = LineComments::for_extension(ext);
    let styles = SyntaxStyles::new(palette);
    text.lines()
        .take(max_lines)
        .enumerate()
        .map(|(idx, raw_line)| highlight_line(idx + 1, raw_line, &comments, &styles))
        .collect()
}

struct LineComments {
    hash: bool,
    slash: bool,
    dash: bool,
    semicolon: bool,
}

impl LineComments {
    fn for_extension(ext: &str) -> Self {
        let hash = matches!(
            ext,
            "py" | "toml"
                | "yaml"
                | "yml"
                | "sh"
                | "bash"
                | "zsh"
                | "ps1"
                | "rb"
                | "env"
                | "conf"
                | "cfg"
        );
        let slash = matches!(
            ext,
            "rs" | "js"
                | "mjs"
                | "cjs"
                | "ts"
                | "mts"
                | "tsx"
                | "jsx"
                | "c"
                | "h"
                | "cpp"
                | "cc"
                | "cxx"
                | "hpp"
                | "cs"
                | "go"
                | "java"
                | "swift"
                | "kt"
                | "zig"
                | "jsonc"
                | "css"
                | "scss"
        );

        Self {
            hash,
            slash,
            dash: matches!(ext, "sql" | "lua"),
            semicolon: matches!(ext, "iss" | "ini"),
        }
    }

    fn starts_at(&self, bytes: &[u8], i: usize) -> bool {
        let b = bytes[i];
        let next = bytes.get(i + 1);
        (self.slash && b == b'/' && next == Some(&b'/'))
            || (self.hash && b == b'#')
            || (self.dash && b == b'-' && next == Some(&b'-'))
            || (self.semicolon && b == b';')
    }
}

struct SyntaxStyles {
    keyword: HighlightStyle,
    string: HighlightStyle,
    number: HighlightStyle,
    type_name: HighlightStyle,
    comment: HighlightStyle,
}

impl SyntaxStyles {
    fn new(palette: Palette) -> Self {
        let keyword = HighlightStyle {
            color: Some(solid(palette.syntax_keyword)),
            ..Default::default()
        };
        let string = HighlightStyle {
            color: Some(solid(palette.syntax_string)),
            ..Default::default()
        };
        let number = HighlightStyle {
            color: Some(solid(palette.syntax_number)),
            ..Default::default()
        };
        let type_name = HighlightStyle {
            color: Some(solid(palette.syntax_type)),
            ..Default::default()
        };
        let comment = HighlightStyle {
            color: Some(solid(palette.syntax_comment)),
            ..Default::default()
        };

        Self {
            keyword,
            string,
            number,
            type_name,
            comment,
        }
    }

    fn identifier_style(&self, word: &str) -> Option<HighlightStyle> {
        if is_keyword(word) {
            Some(self.keyword)
        } else if word.len() >= 2
            && word.as_bytes()[0].is_ascii_uppercase()
            && word.bytes().any(|c| c.is_ascii_lowercase())
        {
            Some(self.type_name)
        } else {
            None
        }
    }
}

fn highlight_line(
    line_number: usize,
    raw_line: &str,
    comments: &LineComments,
    styles: &SyntaxStyles,
) -> HighlightedLine {
    // Normalize tabs to 4 spaces so columns align cleanly in monospace rendering.
    let line = raw_line.replace('\t', "    ");
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if comments.starts_at(bytes, i) {
            spans.push((i..bytes.len(), styles.comment));
            break;
        }
        let start = i;
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            i = quoted_end(bytes, i);
            spans.push((start..i, styles.string));
        } else if starts_number(bytes, i) {
            i = token_end(bytes, i, |b| {
                b.is_ascii_alphanumeric() || b == b'.' || b == b'_'
            });
            spans.push((start..i, styles.number));
        } else if b.is_ascii_alphabetic() || b == b'_' {
            i = token_end(bytes, i, |b| b.is_ascii_alphanumeric() || b == b'_');
            if let Some(style) = styles.identifier_style(&line[start..i]) {
                spans.push((start..i, style));
            }
        } else {
            i += 1;
        }
    }
    HighlightedLine {
        line_number,
        text: line,
        spans,
    }
}

fn quoted_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    i
}

fn starts_number(bytes: &[u8], i: usize) -> bool {
    bytes[i].is_ascii_digit()
        && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_')
}

fn token_end(bytes: &[u8], mut i: usize, is_token_byte: impl Fn(u8) -> bool) -> usize {
    while i < bytes.len() && is_token_byte(bytes[i]) {
        i += 1;
    }
    i
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "fn" | "pub"
            | "let"
            | "mut"
            | "const"
            | "static"
            | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "for"
            | "in"
            | "while"
            | "loop"
            | "if"
            | "else"
            | "match"
            | "return"
            | "use"
            | "mod"
            | "async"
            | "await"
            | "move"
            | "where"
            | "type"
            | "self"
            | "Self"
            | "true"
            | "false"
            | "null"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "function"
            | "export"
            | "import"
            | "from"
            | "class"
            | "interface"
            | "def"
            | "elif"
            | "try"
            | "except"
            | "catch"
            | "finally"
            | "throw"
            | "new"
            | "var"
            | "package"
            | "func"
            | "select"
            | "SELECT"
            | "FROM"
            | "WHERE"
            | "INSERT"
            | "UPDATE"
            | "DELETE"
            | "unsafe"
            | "extern"
            | "crate"
            | "super"
    )
}
