//! The file-type filters an external file picker shows (the portal's
//! `filters` / `current_filter`).

use serde::{Deserialize, Serialize};

/// One way a file can match a [`PickerFilter`]: by name glob or by MIME type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterRule {
    /// A glob matched against the file name, case-sensitively.
    Glob(String),
    /// A MIME type (the file's is derived from its name, see the platform crate).
    Mime(String),
}

/// A named set of [`FilterRule`]s; a file matches when any rule matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickerFilter {
    pub name: String,
    pub rules: Vec<FilterRule>,
}

/// The `TERMFILECHOOSER_FILTERS` text: one filter per line, `<name>\t<rule>...`, a rule being
/// `glob:<pattern>` or `mime:<type>`. `Err` names the first malformed line.
pub fn parse_filters(text: &str) -> Result<Vec<PickerFilter>, String> {
    text.split('\n').map(parse_filter_line).collect()
}

/// One line of the filters text.
fn parse_filter_line(line: &str) -> Result<PickerFilter, String> {
    let mut fields = line.split('\t');
    let name = fields.next().unwrap_or_default();
    if name.is_empty() {
        return Err(format!("invalid filter {line:?}: empty name"));
    }
    let rules = fields
        .map(parse_filter_rule)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PickerFilter {
        name: name.to_string(),
        rules,
    })
}

/// One `TERMFILECHOOSER_FILTERS` rule field.
fn parse_filter_rule(field: &str) -> Result<FilterRule, String> {
    if let Some(pattern) = field.strip_prefix("glob:") {
        return Ok(FilterRule::Glob(pattern.to_string()));
    }
    if let Some(mime) = field.strip_prefix("mime:") {
        return Ok(FilterRule::Mime(mime.to_string()));
    }
    Err(format!(
        "invalid filter rule {field:?}: expected glob: or mime:"
    ))
}

/// The listed filters with the active one chosen: `current` when it equals (name and rules) a
/// listed filter, else appended and active; the first listed when `current` is absent;
/// `(vec![], None)` when neither was given.
pub fn resolve_filters(
    listed: Vec<PickerFilter>,
    current: Option<PickerFilter>,
) -> (Vec<PickerFilter>, Option<usize>) {
    let Some(current) = current else {
        let active = (!listed.is_empty()).then_some(0);
        return (listed, active);
    };
    match listed.iter().position(|filter| filter == &current) {
        Some(index) => (listed, Some(index)),
        None => {
            let index = listed.len();
            let mut listed = listed;
            listed.push(current);
            (listed, Some(index))
        }
    }
}

/// The index `step` filters from `active`, wrapping both ways; `active` when there is none.
pub fn stepped_filter(active: Option<usize>, len: usize, step: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    // Keep the full unsigned index and signed step until after wrapping.
    let active = active.unwrap_or(0) as i128;
    let stepped = (active + step as i128).rem_euclid(len as i128);
    Some(stepped as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(name: &str, rules: &[FilterRule]) -> PickerFilter {
        PickerFilter {
            name: name.to_string(),
            rules: rules.to_vec(),
        }
    }

    fn images() -> PickerFilter {
        filter(
            "Images",
            &[
                FilterRule::Mime("image/png".into()),
                FilterRule::Glob("*.gif".into()),
            ],
        )
    }

    #[test]
    fn parses_filters_one_per_line_with_tabs() {
        let text = "Images\tmime:image/png\tglob:*.gif\nTexts\tglob:*.txt";
        assert_eq!(
            parse_filters(text),
            Ok(vec![
                images(),
                filter("Texts", &[FilterRule::Glob("*.txt".into())]),
            ])
        );
    }

    #[test]
    fn a_rule_without_a_glob_or_mime_prefix_is_an_error() {
        assert_eq!(
            parse_filters("Images\t*.png"),
            Err("invalid filter rule \"*.png\": expected glob: or mime:".to_string())
        );
        assert_eq!(
            parse_filters("Images\tmime:image/png\t*.gif"),
            Err("invalid filter rule \"*.gif\": expected glob: or mime:".to_string())
        );
        assert_eq!(
            parse_filters("\tmime:image/png"),
            Err("invalid filter \"\\tmime:image/png\": empty name".to_string())
        );
        // An empty filters text is one empty line, and so an empty name.
        assert_eq!(
            parse_filters(""),
            Err("invalid filter \"\": empty name".to_string())
        );
    }

    #[test]
    fn the_active_filter_is_the_current_one_listed_otherwise_first() {
        let listed = || {
            vec![
                images(),
                filter("Texts", &[FilterRule::Glob("*.txt".into())]),
            ]
        };
        let texts = filter("Texts", &[FilterRule::Glob("*.txt".into())]);
        assert_eq!(resolve_filters(listed(), None), (listed(), Some(0)));
        assert_eq!(
            resolve_filters(listed(), Some(texts.clone())),
            (listed(), Some(1))
        );
        // The same name with different rules is not the current filter: appended, active.
        let other = filter("Texts", &[FilterRule::Glob("*.md".into())]);
        let mut appended = listed();
        appended.push(other.clone());
        assert_eq!(resolve_filters(listed(), Some(other)), (appended, Some(2)));
        assert_eq!(resolve_filters(Vec::new(), None), (Vec::new(), None));
        assert_eq!(
            resolve_filters(Vec::new(), Some(texts.clone())),
            (vec![texts], Some(0))
        );
    }

    #[test]
    fn stepping_the_active_filter_wraps_both_ways() {
        assert_eq!(stepped_filter(Some(0), 3, 1), Some(1));
        assert_eq!(stepped_filter(Some(2), 3, 1), Some(0));
        assert_eq!(stepped_filter(Some(0), 3, -1), Some(2));
        assert_eq!(stepped_filter(Some(1), 3, -1), Some(0));
        assert_eq!(stepped_filter(None, 2, 1), Some(1));
        assert_eq!(stepped_filter(Some(0), 0, 1), None);
        assert_eq!(stepped_filter(Some(2), 3, isize::MAX), Some(0));
        assert_eq!(
            stepped_filter(Some(0), usize::MAX, -1),
            Some(usize::MAX - 1)
        );
    }
}
