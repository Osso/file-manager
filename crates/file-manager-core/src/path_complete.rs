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
    let mut names: Vec<_> = matching_directories(&parent, partial).collect();
    match names.len() {
        0 => unchanged(),
        1 => PathCompletion {
            text: format!("{parent_text}{}/", names[0]),
            candidates: Vec::new(),
        },
        _ => {
            names.sort_unstable();
            // Every name between the sorted endpoints shares their common prefix.
            let common = common_prefix(&names[0], &names[names.len() - 1]);
            PathCompletion {
                text: format!("{parent_text}{common}"),
                candidates: names,
            }
        }
    }
}

/// Inline suggestion for `typed`, like zsh-autosuggestions: the text to show after the cursor.
///
/// `recent` holds absolute directory paths, most relevant first (visited folders, favorites).
/// The first one that extends `typed` wins; otherwise the alphabetically first subdirectory
/// matching the last typed segment. `~/` input matches against the expanded home path.
pub fn suggest_path(
    typed: &str,
    recent: impl IntoIterator<Item = impl AsRef<str>>,
    home: Option<&Path>,
) -> Option<String> {
    // After a bare `~`, only a `/` continues the home folder: `/home/u2` does not extend `~`.
    let continues = |rest: &&str| {
        !rest.is_empty() && (typed != "~" || rest.starts_with('/')) && fits_address_bar(rest)
    };
    let from_recent = expand_home(typed, home).and_then(|expanded| {
        recent.into_iter().find_map(|path| {
            path.as_ref()
                .strip_prefix(expanded.as_ref())
                .filter(continues)
                .map(recent_suffix)
        })
    });
    from_recent.or_else(|| suggest_from_directory(typed, home))
}

/// Keep the address parser from trimming the end of the folder name.
fn recent_suffix(rest: &str) -> String {
    if rest.ends_with(char::is_whitespace) || rest.ends_with('"') {
        format!("{rest}/")
    } else {
        rest.to_owned()
    }
}

fn suggest_from_directory(typed: &str, home: Option<&Path>) -> Option<String> {
    let split = typed.rfind('/')?;
    let (parent_text, partial) = (&typed[..=split], &typed[split + 1..]);
    if partial.is_empty() {
        return None;
    }
    let parent = resolve_parent(parent_text, home)?;
    let name = matching_directories(&parent, partial)
        .filter(|name| name.len() > partial.len())
        .min()?;
    Some(format!("{}/", &name[partial.len()..]))
}

fn expand_home<'a>(typed: &'a str, home: Option<&'a Path>) -> Option<std::borrow::Cow<'a, str>> {
    if typed.starts_with('/') {
        return Some(typed.into());
    }
    let home = home?.to_str()?;
    let home = home.trim_end_matches('/');
    if typed == "~" {
        return Some(home.into());
    }
    Some(format!("{home}/{}", home_suffix(typed)?).into())
}

/// Repeated separators after `~` must not turn the suffix into an absolute path.
fn home_suffix(typed: &str) -> Option<&str> {
    Some(typed.strip_prefix("~/")?.trim_start_matches('/'))
}

fn resolve_parent(parent_text: &str, home: Option<&Path>) -> Option<PathBuf> {
    let parent = if parent_text.starts_with('/') {
        PathBuf::from(parent_text)
    } else {
        home?.join(home_suffix(parent_text)?)
    };
    // Enter resolves `..` before following links. Query that same directory.
    if parent
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Some(crate::location::resolve_dots(&parent));
    }
    Some(parent)
}

/// The single-line input drops these bytes, which can change the destination.
fn fits_address_bar(text: &str) -> bool {
    !text.contains(['\r', '\n'])
}

fn matching_directories(parent: &Path, partial: &str) -> impl Iterator<Item = String> {
    let show_hidden = partial.starts_with('.');
    // Unreadable or incomplete paths have no completions.
    let entries = std::fs::read_dir(parent).into_iter().flatten();
    entries.filter_map(move |entry| {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let visible = show_hidden || !name.starts_with('.');
        // `Path::is_dir` follows symlinks, so linked directories complete too.
        (visible && name.starts_with(partial) && fits_address_bar(&name) && entry.path().is_dir())
            .then_some(name)
    })
}

fn common_prefix<'a>(first: &'a str, last: &str) -> &'a str {
    let len = first
        .char_indices()
        .zip(last.chars())
        .take_while(|((_, a), b)| a == b)
        .last()
        .map_or(0, |((i, a), _)| i + a.len_utf8());
    &first[..len]
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_RECENT: &[&str] = &[];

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
    fn unicode_tab_matches_and_inline_suggestions_agree_on_name_order() {
        let dir = fixture();
        for name in ["caféβ", "caféα", "café", "caféδ"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        let result = complete("~/ca", dir.path());
        assert_eq!(result.text, "~/café");
        assert_eq!(result.candidates, ["café", "caféα", "caféβ", "caféδ"]);
        assert_eq!(
            suggest_path("~/café", NO_RECENT, Some(dir.path())).as_deref(),
            Some("α/")
        );
    }

    #[test]
    fn completions_skip_line_breaks_in_directory_names_and_recent_paths() {
        let dir = fixture();
        let home = dir.path();
        for name in ["doc\rfile", "doc\nfile", "doc safe", "bad\r\nonly"] {
            std::fs::create_dir(home.join(name)).unwrap();
        }
        let recent = ["doc\rfile", "doc\nfile", "doc safe/child"]
            .map(|name| home.join(name).display().to_string());
        assert_eq!(complete("~/doc", home).text, "~/doc safe/");
        assert_eq!(
            suggest_path("~/doc", NO_RECENT, Some(home)).as_deref(),
            Some(" safe/")
        );
        assert_eq!(
            suggest_path("~/doc", &recent, Some(home)).as_deref(),
            Some(" safe/child")
        );
        assert_eq!(complete("~/bad", home).text, "~/bad");
        assert_eq!(suggest_path("~/bad", NO_RECENT, Some(home)), None);
    }

    #[test]
    fn home_relative_paths_keep_the_tilde() {
        let dir = fixture();
        assert_eq!(complete("~", dir.path()).text, "~/");
        assert_eq!(complete("~/Mu", dir.path()).text, "~/Music/");
    }

    #[test]
    fn completion_resolves_parent_segments_before_following_links() {
        let dir = fixture();
        let home = dir.path();
        std::fs::create_dir_all(home.join("target/child")).unwrap();
        std::fs::create_dir(home.join("target/Downstream")).unwrap();
        std::os::unix::fs::symlink(home.join("target/child"), home.join("link")).unwrap();
        for prefix in ["~".to_owned(), home.display().to_string()] {
            let typed = format!("{prefix}/link/../Dow");
            assert_eq!(complete(&typed, home).text, format!("{typed}nloads/"));
            assert_eq!(
                suggest_path(&typed, NO_RECENT, Some(home)).as_deref(),
                Some("nloads/")
            );
        }
    }

    #[test]
    fn repeated_separators_keep_completion_inside_home() {
        let dir = fixture();
        let home = dir.path();
        assert_eq!(complete("~//Dow", home).text, "~//Downloads/");
        assert_eq!(
            suggest_path("~///Dow", NO_RECENT, Some(home)).as_deref(),
            Some("nloads/")
        );
        let recent = [format!("{}/Music/albums", home.display())];
        assert_eq!(
            suggest_path("~//Mu", &recent, Some(home)).as_deref(),
            Some("sic/albums")
        );
    }

    #[test]
    fn non_utf8_home_uses_its_own_directories_not_a_lossy_recent_path() {
        use std::os::unix::ffi::OsStrExt;
        let dir = fixture();
        let home = dir.path().join(std::ffi::OsStr::from_bytes(b"bad\xff"));
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        let recent = [format!("{}/bad�/Downloads", dir.path().display())];
        assert_eq!(
            suggest_path("~/Do", &recent, Some(&home)).as_deref(),
            Some("cuments/")
        );
        assert_eq!(suggest_path("~", &recent, Some(&home)), None);
    }

    #[test]
    fn home_with_trailing_separator_keeps_recent_suggestions() {
        for home in [Path::new("/"), Path::new("/home/user/")] {
            let recent = [home.join("Music/albums").display().to_string()];
            assert_eq!(
                suggest_path("~", &recent, Some(home)).as_deref(),
                Some("/Music/albums")
            );
            assert_eq!(
                suggest_path("~/Mu", &recent, Some(home)).as_deref(),
                Some("sic/albums")
            );
        }
    }

    #[test]
    fn accepted_recent_suggestions_parse_as_the_original_folder() {
        for name in [
            "space ",
            "space\u{a0}",
            "space\"",
            "space\" ",
            "space inside",
        ] {
            let path = format!("/data/{name}");
            let typed = "/data/sp";
            let suffix = suggest_path(typed, std::slice::from_ref(&path), None).unwrap();
            assert_eq!(
                crate::Location::parse_user_input(&format!("{typed}{suffix}"), None),
                Some(crate::Location::local(path))
            );
        }
    }

    #[test]
    fn suggestion_prefers_recent_paths_then_first_matching_directory() {
        let dir = fixture();
        let root = dir.path().display().to_string();
        let recent = vec!["/elsewhere".to_string(), format!("{root}/Music/albums")];
        assert_eq!(
            suggest_path(&format!("{root}/Mu"), &recent, Some(dir.path())),
            Some("sic/albums".to_string())
        );
        assert_eq!(
            suggest_path(&format!("{root}/Do"), &recent, Some(dir.path())),
            Some("cuments/".to_string())
        );
        assert_eq!(
            suggest_path("~/Mu", &recent, Some(dir.path())),
            Some("sic/albums".to_string())
        );
    }

    /// `~` suggests only inside the home folder, not a sibling whose name starts the same.
    #[test]
    fn a_bare_tilde_suggests_only_inside_home() {
        let dir = fixture();
        let home = dir.path().join("u");
        let sibling = format!("{}2/Music", home.display());
        let inside = format!("{}/Music", home.display());
        assert_eq!(
            suggest_path("~", std::slice::from_ref(&sibling), Some(&home)),
            None
        );
        assert_eq!(
            suggest_path("~", &[sibling, inside], Some(&home)),
            Some("/Music".to_string())
        );
    }

    #[test]
    fn no_suggestion_without_a_longer_match() {
        let dir = fixture();
        let root = dir.path().display().to_string();
        let recent = vec![format!("{root}/Music")];
        assert_eq!(
            suggest_path(&format!("{root}/Music"), &recent, Some(dir.path())),
            None
        );
        assert_eq!(
            suggest_path(&format!("{root}/"), NO_RECENT, Some(dir.path())),
            None
        );
        assert_eq!(
            suggest_path(&format!("{root}/zz"), NO_RECENT, Some(dir.path())),
            None
        );
        assert_eq!(suggest_path("Home", &recent, Some(dir.path())), None);
        assert_eq!(suggest_path("~user/Mu", &recent, Some(dir.path())), None);
        assert_eq!(suggest_path("", &recent, Some(dir.path())), None);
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
