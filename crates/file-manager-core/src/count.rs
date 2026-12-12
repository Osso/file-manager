//! Counts in messages: "1 item", "2 items", "1,234 files".

/// `count` `noun`s, singular only for one, with thousands separators: "1,234 files".
pub fn count_noun(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{} {noun}{plural}", format_count(count as u64))
}

/// `n` with thousands separators: "1,234".
pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::count_noun;

    #[test]
    fn count_noun_uses_singular_only_for_one() {
        assert_eq!(count_noun(0, "item"), "0 items");
        assert_eq!(count_noun(1, "item"), "1 item");
        assert_eq!(count_noun(2, "folder"), "2 folders");
        assert_eq!(count_noun(1234, "file"), "1,234 files");
    }
}
