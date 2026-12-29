//! Linux Freedesktop desktop integration: icon themes and thumbnails ([`icons`]), Open With
//! ([`open_with`], [`mime`]), shared GTK3/GTK4 bookmarks, key files and `file://` URIs.

mod icon_theme;
mod icons;
mod mime;
mod mime_cache;
mod open_with;
mod thumbnail_cache;
mod thumbnailer;

pub use icons::{
    decode_image_file_to_bgra, decode_oriented_bytes, decode_oriented_image,
    extract_linux_system_icon, extract_linux_thumbnail, freedesktop_icon_candidates,
    parse_gtk_settings_icon_theme, parse_index_theme_inherits, parse_kde_icon_theme,
    redetect_system_icon_theme, set_linux_icon_theme,
};
pub use mime::{FilterMatcher, MimeDb, mime_type_for_path};
pub use mime_cache::{mime_db, refresh_mime_db_if_changed};
pub use open_with::{
    DesktopAppEntry, MimeAssociations, expand_desktop_exec, launch_with_desktop_app,
    list_open_with_apps, parse_desktop_entry, parse_mimeapps,
};

pub(crate) use open_with::split_exec;
pub(crate) use thumbnailer::needs_thumbnailer;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The `key=value` lines of a Freedesktop key file (`.desktop`, `mimeapps.list`,
/// `index.theme`, `kdeglobals`), each with the `[Section]` line above it (`""` before the
/// first). Keys and values are as written; blank lines and `#` comments are skipped.
fn key_file_entries(content: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut section = "";
    content.lines().filter_map(move |raw_line| {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((section, key, value))
    })
}

/// Parses GTK3/GTK4 bookmarks format (`file:///path/to/dir Optional Label`).
pub fn parse_gtk_bookmarks_str(raw: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (uri, custom_label) = match trimmed.split_once(' ') {
            Some((u, l)) => (u.trim(), Some(l.trim().to_string())),
            None => (trimmed, None),
        };
        let Some(path) = file_uri_to_path(uri) else {
            continue;
        };
        if !seen.insert(path.clone()) {
            continue;
        }
        let label = custom_label
            .filter(|l| !l.is_empty())
            .or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| path.display().to_string());
        out.push((label, path));
    }
    out
}

/// Reads shared Linux GTK3/GTK4 bookmarks (`~/.config/gtk-3.0/bookmarks`, `gtk-4.0/bookmarks`)
/// returning existing local directories, and why a bookmarks file that exists could not be read.
pub fn list_gtk_bookmarks() -> (Vec<(String, PathBuf)>, Option<String>) {
    let Some(cfg) = dirs::config_dir() else {
        return (Vec::new(), None);
    };
    let mut results = Vec::new();
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    for rel in ["gtk-3.0/bookmarks", "gtk-4.0/bookmarks"] {
        let file = cfg.join(rel);
        let raw = match std::fs::read_to_string(&file) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                errors.push(format!(
                    "Cannot read GTK bookmarks {}: {err}",
                    file.display()
                ));
                continue;
            }
        };
        for (label, path) in parse_gtk_bookmarks_str(&raw) {
            if path.is_dir() && seen.insert(path.clone()) {
                results.push((label, path));
            }
        }
    }
    (results, (!errors.is_empty()).then(|| errors.join("\n")))
}

/// The `file://` URI of `path` as GLib's `g_file_get_uri` writes it: every byte outside
/// `A-Za-z0-9`, `/` and ``-._~!$&'()*+,:=@`` percent-encoded. Apps expect it for `%u`, and
/// freedesktop thumbnail names are the MD5 of exactly this text, so another escape set misses
/// the thumbnails GNOME and XFCE write.
pub(crate) fn file_uri(path: &Path) -> String {
    let mut uri = String::with_capacity("file://".len() + path.as_os_str().len());
    append_file_uri(&mut uri, path);
    uri
}

/// Append one absolute file URI without allocating a string for each clipboard item.
pub(crate) fn append_file_uri(output: &mut String, path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~')
        .remove(b'/')
        .remove(b'!')
        .remove(b'$')
        .remove(b'&')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')')
        .remove(b'*')
        .remove(b'+')
        .remove(b',')
        .remove(b':')
        .remove(b'=')
        .remove(b'@');
    output.push_str("file://");
    output.extend(percent_encoding::percent_encode(
        path.as_os_str().as_bytes(),
        ESCAPE,
    ));
}

/// The local path a file URI names (`file:///…`, `file://localhost/…`, or `file:/…` without an
/// authority, as RFC 8089 allows and Java writes), or `None` for another scheme or host, a query
/// or fragment, a bad `%` escape or a NUL byte. Inverse of [`file_uri`]; the bytes are kept as
/// they are, so non-UTF-8 names survive.
pub(crate) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let (scheme, rest) = uri.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let (host, path) = match rest.strip_prefix("//") {
        Some(local) => local.split_at(local.find('/')?),
        None if rest.starts_with('/') => ("", rest),
        None => return None,
    };
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    if path.contains(['?', '#', '\0']) {
        return None;
    }
    if !path.contains('%') {
        return Some(PathBuf::from(path));
    }
    if !valid_percent_escapes(path) {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    bytes.extend(percent_encoding::percent_decode_str(path));
    if bytes.contains(&0) {
        return None;
    }
    use std::os::unix::ffi::OsStringExt as _;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn valid_percent_escapes(path: &str) -> bool {
    path.split('%').skip(1).all(|encoded| {
        encoded
            .as_bytes()
            .get(..2)
            .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

/// `home` followed by the folders in the `var` search path (`default` when it is unset or
/// empty), per the XDG Base Directory spec; relative entries are ignored, as it requires.
fn xdg_dirs(home: Option<PathBuf>, var: &str, default: &str) -> Vec<PathBuf> {
    let listed = std::env::var(var)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_string());
    home.into_iter()
        .chain(listed.split(':').map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_uris_preserve_leading_slashes_and_reject_incomplete_paths() {
        use std::os::unix::ffi::OsStrExt;
        for (uri, expected) in [
            ("FILE:/", "/"),
            ("file://LOCALHOST/a", "/a"),
            ("file:////a//b", "//a//b"),
            ("file://localhost//a%23b", "//a#b"),
        ] {
            let path = file_uri_to_path(uri).unwrap();
            assert_eq!(path.as_os_str().as_bytes(), expected.as_bytes(), "{uri}");
        }
        for uri in [
            "file://localhost",
            "file:relative",
            "file:/a\0b",
            "file:/end%2",
        ] {
            assert_eq!(file_uri_to_path(uri), None, "{uri:?}");
        }
    }

    #[test]
    fn parses_gtk_bookmarks_with_percent_encoding_and_labels() {
        let raw = r#"
file:///home/arch/Projects/file-manager
file:///home/arch/My%20Docs Personal Docs
file://localhost/mnt/data Data Drive
sftp://user@host/srv IgnoredRemote
file://otherhost/srv OtherHost
"#;
        let parsed = parse_gtk_bookmarks_str(raw);
        assert_eq!(parsed.len(), 3);
        assert_eq!(
            parsed[0],
            (
                "file-manager".to_string(),
                PathBuf::from("/home/arch/Projects/file-manager")
            )
        );
        assert_eq!(
            parsed[1],
            (
                "Personal Docs".to_string(),
                PathBuf::from("/home/arch/My Docs")
            )
        );
        assert_eq!(
            parsed[2],
            ("Data Drive".to_string(), PathBuf::from("/mnt/data"))
        );
    }
}
