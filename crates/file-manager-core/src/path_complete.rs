//! Shell-style directory completion for the address bar.

use std::path::{Path, PathBuf};

/// Result of completing a typed path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCompletion {
    /// The typed text, extended as far as all matches agree.
    pub text: String,
    /// Matching directory names when more than one remains, sorted.
    pub candidates: Vec<String>,
}

/// Completes the last segment of `typed` against the subdirectories of its parent.
///
/// `typed` is absolute (`/syncthing/Sy`) or home-relative (`~/Dow`); other input is returned
/// unchanged. Matching is case-sensitive. Hidden directories match only when the typed segment
/// starts with `.`. A single match gets a trailing `/`.
pub fn complete_directory_path(typed: &str, home: Option<&Path>) -> PathCompletion {
    let unchanged = || PathCompletion {
        text: typed.to_string(),
        candidates: Vec::new(),
    };
    if typed == "~" {
        return PathCompletion {
            text: "~/".to_string(),
            candidates: Vec::new(),
        };
    }
    let Some(split) = typed.rfind('/') else {
        return unchanged();
    };
    let (parent_text, partial) = (&typed[..=split], &typed[split + 1..]);
    let Some(parent) = resolve_parent(parent_text, home) else {
        return unchanged();
    };
    let mut names = matching_directories(&parent, partial);
    match names.len() {
        0 => unchanged(),
        1 => PathCompletion {
            text: format!("{parent_text}{}/", names[0]),
            candidates: Vec::new(),
        },
        _ => {
            names.sort();
            let common = longest_common_prefix(&names);
            PathCompletion {
                text: format!("{parent_text}{common}"),
                candidates: names,
            }
        }
    }
}

fn resolve_parent(parent_text: &str, home: Option<&Path>) -> Option<PathBuf> {
    if parent_text.starts_with('/') {
        return Some(PathBuf::from(parent_text));
    }
    let rest = parent_text.strip_prefix("~/")?;
    home.map(|h| h.join(rest))
}

fn matching_directories(parent: &Path, partial: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let show_hidden = partial.starts_with('.');
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let visible = show_hidden || !name.starts_with('.');
            // `Path::is_dir` follows symlinks, so linked directories complete too.
            (visible && name.starts_with(partial) && entry.path().is_dir()).then_some(name)
        })
        .collect()
}

fn longest_common_prefix(names: &[String]) -> &str {
    let first = names[0].as_str();
    let len = names[1..].iter().fold(first.len(), |len, name| {
        first
            .char_indices()
            .zip(name.chars())
            .take_while(|((i, a), b)| *i < len && a == b)
            .last()
            .map_or(0, |((i, a), _)| i + a.len_utf8())
    });
    &first[..len]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Temporary directory removed on drop.
    struct Fixture(PathBuf);

    impl Fixture {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> Fixture {
        let dir =
            Fixture(std::env::temp_dir().join(format!("fm-complete-{}", uuid::Uuid::new_v4())));
        std::fs::create_dir(dir.path()).unwrap();
        for sub in [
            "Downloads",
            "Documents",
            "Desktop",
            "Music",
            ".config",
            "music-lower",
        ] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
        }
        std::fs::write(dir.path().join("Doc-file.txt"), "x").unwrap();
        std::os::unix::fs::symlink(dir.path().join("Music"), dir.path().join("Mlink")).unwrap();
        dir
    }

    fn complete(typed: &str, home: &Path) -> PathCompletion {
        complete_directory_path(typed, Some(home))
    }

    #[test]
    fn single_match_completes_with_trailing_slash() {
        let dir = fixture();
        let root = dir.path().display();
        let result = complete(&format!("{root}/Dow"), dir.path());
        assert_eq!(result.text, format!("{root}/Downloads/"));
        assert!(result.candidates.is_empty());
    }

    #[test]
    fn several_matches_extend_to_common_prefix_and_list_directories_only() {
        let dir = fixture();
        let root = dir.path().display();
        let result = complete(&format!("{root}/Do"), dir.path());
        assert_eq!(result.text, format!("{root}/Do"));
        assert_eq!(result.candidates, vec!["Documents", "Downloads"]);

        let result = complete(&format!("{root}/D"), dir.path());
        assert_eq!(result.text, format!("{root}/D"));
        assert_eq!(result.candidates, vec!["Desktop", "Documents", "Downloads"]);
    }

    #[test]
    fn matching_is_case_sensitive_follows_symlinks_and_hides_dotdirs() {
        let dir = fixture();
        let root = dir.path().display();
        assert_eq!(
            complete(&format!("{root}/m"), dir.path()).text,
            format!("{root}/music-lower/")
        );
        assert_eq!(
            complete(&format!("{root}/M"), dir.path()).candidates,
            vec!["Mlink", "Music"]
        );
        assert_eq!(
            complete(&format!("{root}/"), dir.path()).candidates.len(),
            6
        );
        assert_eq!(
            complete(&format!("{root}/.c"), dir.path()).text,
            format!("{root}/.config/")
        );
    }

    #[test]
    fn home_relative_paths_keep_the_tilde() {
        let dir = fixture();
        assert_eq!(complete("~", dir.path()).text, "~/");
        assert_eq!(complete("~/Mu", dir.path()).text, "~/Music/");
    }

    #[test]
    fn unknown_input_is_unchanged() {
        let dir = fixture();
        let root = dir.path().display();
        for typed in [
            "Home",
            "relative/Dow",
            &format!("{root}/zzz"),
            "/no/such/dir/x",
        ] {
            let result = complete(typed, dir.path());
            assert_eq!(result.text, typed);
            assert!(result.candidates.is_empty());
        }
    }
}
