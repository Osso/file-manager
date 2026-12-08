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
    let hash_comments = matches!(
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
    let slash_comments = matches!(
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

    let kw_style = HighlightStyle {
        color: Some(solid(palette.syntax_keyword)),
        ..Default::default()
    };
    let str_style = HighlightStyle {
        color: Some(solid(palette.syntax_string)),
        ..Default::default()
    };
    let num_style = HighlightStyle {
        color: Some(solid(palette.syntax_number)),
        ..Default::default()
    };
    let type_style = HighlightStyle {
        color: Some(solid(palette.syntax_type)),
        ..Default::default()
    };
    let comment_style = HighlightStyle {
        color: Some(solid(palette.syntax_comment)),
        ..Default::default()
    };

    text.lines()
        .take(max_lines)
        .enumerate()
        .map(|(idx, raw_line)| {
            // Normalize tabs to 4 spaces so columns align cleanly in monospace rendering.
            let line = raw_line.replace('\t', "    ");
            let bytes = line.as_bytes();
            let mut spans = Vec::new();
            let mut i = 0usize;

            while i < bytes.len() {
                let b = bytes[i];

                // Single-line comments (`//`, `#`, `--` for SQL/Lua, `;` for Inno/INI)
                if (slash_comments && b == b'/' && bytes.get(i + 1) == Some(&b'/'))
                    || (hash_comments && b == b'#')
                    || (matches!(ext, "sql" | "lua")
                        && b == b'-'
                        && bytes.get(i + 1) == Some(&b'-'))
                    || (matches!(ext, "iss" | "ini") && b == b';')
                {
                    spans.push((i..bytes.len(), comment_style));
                    break;
                }

                // Quoted string literals
                if b == b'"' || b == b'\'' {
                    let quote = b;
                    let start = i;
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == b'\\' && i + 1 < bytes.len() {
                            i += 2;
                            continue;
                        }
                        if bytes[i] == quote {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                    spans.push((start..i, str_style));
                    continue;
                }

                // Numeric literals
                if b.is_ascii_digit()
                    && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_')
                {
                    let start = i;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric()
                            || bytes[i] == b'.'
                            || bytes[i] == b'_')
                    {
                        i += 1;
                    }
                    spans.push((start..i, num_style));
                    continue;
                }

                // Identifiers, keywords, and PascalCase types
                if b.is_ascii_alphabetic() || b == b'_' {
                    let start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_')
                    {
                        i += 1;
                    }
                    let word = &line[start..i];
                    if is_keyword(word) {
                        spans.push((start..i, kw_style));
                    } else if word.len() >= 2
                        && word.as_bytes()[0].is_ascii_uppercase()
                        && word.bytes().any(|c| c.is_ascii_lowercase())
                    {
                        spans.push((start..i, type_style));
                    }
                    continue;
                }

                i += 1;
            }

            HighlightedLine {
                line_number: idx + 1,
                text: line,
                spans,
            }
        })
        .collect()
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
