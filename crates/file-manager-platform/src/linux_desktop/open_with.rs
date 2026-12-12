//! Open With: `.desktop` entries, their `Exec` field codes, and the apps `mimeapps.list`
//! associates with a file's MIME type.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{
    MimeDb, file_uri, key_file_entries, mime_db, mime_type_for_path, refresh_mime_db_if_changed,
    xdg_dirs,
};

/// Parsed Freedesktop `.desktop` application descriptor for Linux "Open With...".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAppEntry {
    pub desktop_id: String,
    /// The `.desktop` file, for the `%k` field code.
    pub location: PathBuf,
    pub name: String,
    /// The `Icon` key, for the `%i` field code.
    pub icon: Option<String>,
    pub exec: String,
    pub mime_types: Vec<String>,
    pub terminal: bool,
    /// The `Path` key: the folder the app runs in.
    pub working_dir: Option<PathBuf>,
    /// `NoDisplay=true`: kept out of menus, but offered for the types it lists (the Desktop
    /// Entry spec: such an entry exists to open those files, e.g. Java for `.jar`).
    pub no_display: bool,
}

/// Parses a Freedesktop `.desktop` file into a `DesktopAppEntry` if it is a launchable
/// Application shown on `current_desktop` (the `$XDG_CURRENT_DESKTOP` list).
pub fn parse_desktop_entry(
    desktop_id: &str,
    location: &Path,
    content: &str,
    current_desktop: &str,
) -> Option<DesktopAppEntry> {
    let mut keys = DesktopKeys {
        app: DesktopAppEntry {
            desktop_id: desktop_id.to_string(),
            location: location.to_path_buf(),
            name: String::new(),
            icon: None,
            exec: String::new(),
            mime_types: Vec::new(),
            terminal: false,
            working_dir: None,
            no_display: false,
        },
        entry_type: String::new(),
        hidden: false,
        only_show_in: None,
        not_show_in: Vec::new(),
    };
    for (section, key, val) in key_file_entries(content) {
        if section == "[Desktop Entry]" {
            keys.apply(key.trim(), val.trim());
        }
    }
    let shown = keys.shown_on(current_desktop);
    let DesktopKeys {
        app,
        entry_type,
        hidden,
        ..
    } = keys;
    let launchable = entry_type == "Application" && !app.name.is_empty() && !app.exec.is_empty();
    (launchable && shown && !hidden).then_some(app)
}

/// The `[Desktop Entry]` keys read so far.
struct DesktopKeys {
    app: DesktopAppEntry,
    entry_type: String,
    hidden: bool,
    only_show_in: Option<Vec<String>>,
    not_show_in: Vec<String>,
}

impl DesktopKeys {
    /// Whether `OnlyShowIn`/`NotShowIn` allow the app on `current_desktop`, as GLib decides:
    /// the first of its desktops either key names wins; with no match, only an app without
    /// `OnlyShowIn` shows.
    fn shown_on(&self, current_desktop: &str) -> bool {
        let only = self.only_show_in.as_deref().unwrap_or_default();
        // GLib ignores a name that is not [A-Za-z0-9_-]+.
        let valid = |name: &&str| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        current_desktop
            .split(':')
            .filter(valid)
            .find_map(|desktop| {
                let listed = |list: &[String]| list.iter().any(|d| d == desktop);
                if listed(only) {
                    Some(true)
                } else {
                    listed(&self.not_show_in).then_some(false)
                }
            })
            .unwrap_or(self.only_show_in.is_none())
    }

    fn apply(&mut self, key: &str, val: &str) {
        let app = &mut self.app;
        let is_true = || val.eq_ignore_ascii_case("true");
        match key {
            "Type" => self.entry_type = val.to_string(),
            "Name" if app.name.is_empty() => app.name = val.to_string(),
            "Icon" if !val.is_empty() => app.icon = Some(val.to_string()),
            "Exec" => app.exec = unescape_key_value(val),
            "Terminal" => app.terminal = is_true(),
            "Path" if !val.is_empty() => app.working_dir = Some(PathBuf::from(val)),
            "NoDisplay" => app.no_display = is_true(),
            "Hidden" => self.hidden = is_true(),
            "OnlyShowIn" => self.only_show_in = Some(desktop_list(val)),
            "NotShowIn" => self.not_show_in = desktop_list(val),
            "MimeType" => app.mime_types.extend(
                val.split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_ascii_lowercase),
            ),
            _ => {}
        }
    }
}

/// A key-file string value with its escapes resolved (`\s`, `\n`, `\t`, `\r`, `\\`), as
/// `g_key_file_get_string` does before `Exec` quoting applies. An invalid escape (or a
/// trailing backslash), which makes GLib reject the value, is kept as written.
fn unescape_key_value(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    let mut chars = val.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// The desktop names in a `;`-separated `OnlyShowIn`/`NotShowIn` value.
fn desktop_list(val: &str) -> Vec<String> {
    val.split(';')
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .collect()
}

/// Replaces the field codes in one `Exec` argument: `%f`/`%F` with `path`, `%u`/`%U` with
/// `uri`, `%c` with the app name, `%k` with its `.desktop` file, `%%` with `%`; the deprecated
/// codes expand to nothing. `%i` stands alone and is handled by the caller. An argument that
/// was only an empty code is dropped (`None`); `""` stays an empty argument. Sets
/// `used_target` when the file was inserted.
fn expand_field_codes(
    tok: &str,
    app: &DesktopAppEntry,
    path: &Path,
    uri: &str,
    used_target: &mut bool,
) -> Option<OsString> {
    let mut out = OsString::with_capacity(tok.len());
    let mut buf = [0u8; 4];
    let mut emptied_by_code = false;
    let mut chars = tok.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch.encode_utf8(&mut buf));
            continue;
        }
        match chars.next() {
            Some('f' | 'F') => {
                out.push(path);
                *used_target = true;
            }
            Some('u' | 'U') => {
                out.push(uri);
                *used_target = true;
            }
            Some('c') => out.push(&app.name),
            Some('k') => out.push(&app.location),
            Some('%') => out.push("%"),
            Some('i' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm') => emptied_by_code = true,
            Some(other) => {
                out.push("%");
                out.push(other.encode_utf8(&mut buf));
            }
            None => out.push("%"),
        }
    }
    (!(out.is_empty() && emptied_by_code)).then_some(out)
}

/// Splits an `Exec` value into arguments the way GLib does (`g_shell_parse_argv`): double and
/// single quotes group, a backslash escapes the next character outside quotes (inside double
/// quotes only `$`, `` ` ``, `"`, `\` and a newline; before others it stays), and a quoted
/// empty string is an empty argument.
pub(crate) fn split_exec(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = exec.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                push_escaped(&mut current, chars.next(), in_double);
                in_token = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                in_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                in_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            other => {
                current.push(other);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

/// Adds the character after a backslash to `current`: alone, except inside double quotes
/// where only `$`, `` ` ``, `"`, `\` and a newline lose the backslash. A trailing backslash
/// adds nothing.
fn push_escaped(current: &mut String, next: Option<char>, in_double: bool) {
    match next {
        Some(next) if !in_double || matches!(next, '$' | '`' | '"' | '\\' | '\n') => {
            current.push(next)
        }
        Some(next) => current.extend(['\\', next]),
        None => {}
    }
}

/// The argv that opens `file_path` with `app`: its `Exec` split into arguments with the field
/// codes expanded, and the file appended when `Exec` has no file code.
pub fn expand_desktop_exec(app: &DesktopAppEntry, file_path: &Path) -> Vec<OsString> {
    let uri_str = file_uri(file_path);
    let mut used_target = false;
    let mut expanded: Vec<OsString> = Vec::new();
    for tok in split_exec(&app.exec) {
        // `%i` is two arguments, `--icon <Icon>`, or none without an icon.
        if tok == "%i" {
            if let Some(icon) = &app.icon {
                expanded.push("--icon".into());
                expanded.push(icon.into());
            }
            continue;
        }
        expanded.extend(expand_field_codes(
            &tok,
            app,
            file_path,
            &uri_str,
            &mut used_target,
        ));
    }

    if !used_target && !expanded.is_empty() {
        expanded.push(file_path.into());
    }
    expanded
}

/// The `.desktop` IDs one `mimeapps.list` file associates with a MIME type.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MimeAssociations {
    /// `[Default Applications]`.
    pub defaults: Vec<String>,
    /// `[Added Associations]`.
    pub added: Vec<String>,
    /// `[Removed Associations]`.
    pub removed: Vec<String>,
}

/// Extracts the `.desktop` IDs associated with `mime` from a `mimeapps.list` file.
pub fn parse_mimeapps(content: &str, mime: &str) -> MimeAssociations {
    let mut found = MimeAssociations::default();
    let target = mime.to_ascii_lowercase();

    for (section, key, value) in key_file_entries(content) {
        let list = match section {
            "[Default Applications]" => &mut found.defaults,
            "[Added Associations]" => &mut found.added,
            "[Removed Associations]" => &mut found.removed,
            _ => continue,
        };
        if key.trim().to_ascii_lowercase() != target {
            continue;
        }
        for id in value.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if !list.iter().any(|existing| existing == id) {
                list.push(id.to_string());
            }
        }
    }
    found
}

/// One `mimeapps.list` file in lookup order.
#[derive(Debug, PartialEq, Eq)]
struct MimeappsFile {
    path: PathBuf,
    /// The application folder the file belongs to (an index into them; 0 for config
    /// folders). Its added and removed associations apply to desktop files found in this
    /// folder or a later one.
    level: usize,
    /// A `<desktop>-mimeapps.list`: only its defaults count.
    desktop_specific: bool,
}

/// What one `mimeapps.list` file says about the MIME type being opened.
struct MimeappsList {
    level: usize,
    found: MimeAssociations,
}

/// Reads `files` for `mime`. A missing or unreadable file counts as empty, as the spec says;
/// a desktop-specific file keeps only its defaults.
fn read_mimeapps(files: &[MimeappsFile], mime: &str) -> Vec<MimeappsList> {
    files
        .iter()
        .filter_map(|file| {
            let raw = read_listed_file(&file.path, &[std::io::ErrorKind::NotFound])?;
            let mut found = parse_mimeapps(&raw, mime);
            if file.desktop_specific {
                found.added.clear();
                found.removed.clear();
            }
            Some(MimeappsList {
                level: file.level,
                found,
            })
        })
        .collect()
}

/// The text of `path`; `None` when it cannot be read, logged unless the error is one of
/// `expected` (a list file that is not there). A file that is not UTF-8 breaks the spec and is
/// skipped whole, with a log line naming it.
fn read_listed_file(path: &Path, expected: &[std::io::ErrorKind]) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) => {
            if !expected.contains(&e.kind()) {
                eprintln!("file-manager: skipping {}: {e}", path.display());
            }
            None
        }
    }
}

/// Where the app `id`, found in application folder `level`, comes in the Open With list:
/// defaults first (by file, then by place in the list); then the associated apps in the
/// spec's order, folder by folder, each folder's added associations before its own desktop
/// files that list the type; then apps that list the type's family (`text/*`); then the
/// rest. Added and removed associations count only from files of the app's folder or an
/// earlier one, and the first such file that names the app decides; a removed app goes with
/// the rest. A default counts whether or not the app lists the type, unless it was removed.
fn handler_rank(
    lists: &[MimeappsList],
    id: &str,
    level: usize,
    lists_type: bool,
    lists_family: bool,
) -> (u8, usize, usize, usize) {
    let listed = lists
        .iter()
        .enumerate()
        .filter(|(_, list)| list.level <= level)
        .find_map(|(file, list)| {
            if let Some(pos) = list.found.added.iter().position(|a| a == id) {
                Some(Some((file, pos)))
            } else {
                list.found.removed.iter().any(|r| r == id).then_some(None)
            }
        });
    let default = || {
        lists.iter().enumerate().find_map(|(file, list)| {
            let pos = list.found.defaults.iter().position(|d| d == id)?;
            Some((file, pos))
        })
    };
    match listed {
        Some(None) => (3, 0, 0, 0),
        _ if let Some((file, pos)) = default() => (0, file, pos, 0),
        Some(Some((file, pos))) => (1, lists[file].level, file, pos),
        // After every list of its folder.
        None if lists_type => (1, level, usize::MAX, 0),
        None if lists_family => (2, 0, 0, 0),
        None => (3, 0, 0, 0),
    }
}

/// The `mimeapps.list` files in spec lookup order: in each config folder, then each application
/// folder, `<desktop>-mimeapps.list` for every desktop in `current_desktop` (the
/// `$XDG_CURRENT_DESKTOP` list), then `mimeapps.list`.
fn mimeapps_files(
    config_dirs: &[PathBuf],
    app_dirs: &[PathBuf],
    current_desktop: &str,
) -> Vec<MimeappsFile> {
    let desktops: Vec<String> = current_desktop
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| format!("{}-mimeapps.list", d.to_ascii_lowercase()))
        .collect();
    let dirs = config_dirs
        .iter()
        .map(|dir| (dir, 0))
        .chain(app_dirs.iter().enumerate().map(|(level, dir)| (dir, level)));
    dirs.flat_map(|(dir, level)| {
        let specific = desktops.iter().map(move |name| MimeappsFile {
            path: dir.join(name),
            level,
            desktop_specific: true,
        });
        specific.chain([MimeappsFile {
            path: dir.join("mimeapps.list"),
            level,
            desktop_specific: false,
        }])
    })
    .collect()
}

/// Lists Linux `.desktop` applications capable of opening `path`, ordered by `mimeapps.list`
/// defaults and MIME matches first. Returns an empty list on non-Linux platforms.
/// Every app in `app_dirs` and the Flatpak export folders, each with the index of the folder
/// it was found in; the first folder holding an id wins.
fn installed_apps(app_dirs: Vec<PathBuf>, current_desktop: &str) -> Vec<(usize, DesktopAppEntry)> {
    // Flatpak's profile script adds its exports to XDG_DATA_DIRS; a session started without
    // it still finds the installed apps.
    let mut search_dirs = app_dirs;
    if let Some(data_dir) = dirs::data_dir() {
        search_dirs.push(data_dir.join("flatpak/exports/share/applications"));
    }
    search_dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));

    // An id found again in a later folder is hidden by the first one, even when that first
    // file is no app to offer (`Hidden=true`): that is how a user hides one.
    let mut seen_ids = HashSet::new();
    let mut apps = Vec::new();
    for (level, dir) in search_dirs.into_iter().enumerate() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry_path in read_dir.flatten().map(|entry| entry.path()) {
            let Some(id) = desktop_file_id(&entry_path) else {
                continue;
            };
            if seen_ids.contains(&id) {
                continue;
            }
            // Only a desktop file read hides the same id further on; a folder of that name
            // (or a file that cannot be read) does not.
            let expected = [
                std::io::ErrorKind::NotFound,
                std::io::ErrorKind::IsADirectory,
            ];
            let Some(content) = read_listed_file(&entry_path, &expected) else {
                continue;
            };
            if let Some(app) = parse_desktop_entry(&id, &entry_path, &content, current_desktop) {
                apps.push((level, app));
            }
            seen_ids.insert(id);
        }
    }
    apps
}

/// The desktop id (file name) of a `.desktop` file; `None` for other files.
fn desktop_file_id(path: &Path) -> Option<String> {
    if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
        return None;
    }
    Some(path.file_name()?.to_str()?.to_string())
}

pub fn list_open_with_apps(path: &Path) -> Vec<DesktopAppEntry> {
    refresh_mime_db_if_changed();
    let mime = mime_type_for_path(path);
    let mime = mime.as_str();

    // The mimeapps.list lookup order of the MIME Applications Associations spec.
    let config_dirs = xdg_dirs(dirs::config_dir(), "XDG_CONFIG_DIRS", "/etc/xdg");
    let data_dirs = xdg_dirs(
        dirs::data_dir(),
        "XDG_DATA_DIRS",
        "/usr/local/share:/usr/share",
    );
    let app_dirs: Vec<PathBuf> = data_dirs.iter().map(|d| d.join("applications")).collect();
    let current_desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let lists = read_mimeapps(
        &mimeapps_files(&config_dirs, &app_dirs, &current_desktop),
        mime,
    );

    offered_apps(installed_apps(app_dirs, &current_desktop), mime, &lists)
}

/// The apps Open With offers for a `mime` file, best first: ranked by the mimeapps `lists`
/// and the types each app lists; a `NoDisplay` app only when it lists the type or its family.
fn offered_apps(
    apps: Vec<(usize, DesktopAppEntry)>,
    mime: &str,
    lists: &[MimeappsList],
) -> Vec<DesktopAppEntry> {
    let db = mime_db();
    let mut ranked: Vec<_> = apps
        .into_iter()
        .filter_map(|(level, app)| {
            let lists_type = app.mime_types.iter().any(|m| m == mime);
            let lists_family = app
                .mime_types
                .iter()
                .any(|m| lists_family_type(db, mime, m));
            if app.no_display && !lists_type && !lists_family {
                return None;
            }
            let rank = handler_rank(lists, &app.desktop_id, level, lists_type, lists_family);
            Some(((rank, app.name.to_ascii_lowercase()), app))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    ranked.into_iter().take(40).map(|(_, app)| app).collect()
}

/// Whether an app that lists `listed` fits a `mime` file through the type's family, as the
/// MIME Applications spec looks up each parent type in turn: a parent (`application/yaml`
/// is a kind of `text/plain`), an alias, a `type/*` wildcard; and any text type fits a
/// plain-text file. `application/octet-stream`, the implicit parent of every file, does not
/// count: as in GIO, a hex editor is not offered as a fit for every file.
fn lists_family_type(db: &MimeDb, mime: &str, listed: &str) -> bool {
    (listed != "application/octet-stream" && db.type_matches(mime, listed))
        || (mime == "text/plain" && listed.starts_with("text/"))
}

/// Launches `path` using a selected Freedesktop `DesktopAppEntry`; a `Terminal=true` app runs in
/// the terminal chosen by `launch::spawn_in_terminal`. When the launched process exits with an
/// error, `on_failure` gets the toast text naming the app.
pub fn launch_with_desktop_app(
    app: &DesktopAppEntry,
    path: &Path,
    terminal_command: &str,
    on_failure: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let args = expand_desktop_exec(app, path);
    if args.is_empty() {
        return Err(format!(
            "Application \"{}\" has an empty Exec command.",
            app.name
        ));
    }
    let configure = |cmd: &mut std::process::Command| {
        if let Some(dir) = &app.working_dir {
            cmd.current_dir(dir);
        } else if let Some(parent) = path.parent()
            && parent.is_dir()
        {
            cmd.current_dir(parent);
        }
    };
    if app.terminal {
        return crate::launch::spawn_in_terminal(
            terminal_command,
            &args,
            &app.name,
            on_failure,
            configure,
        );
    }
    let name = app.name.clone();
    let mut cmd = std::process::Command::new(&args[0]);
    cmd.args(&args[1..]);
    configure(&mut cmd);
    crate::launch::spawn_reaped(&mut cmd, move |status, line| {
        on_failure(crate::launch::exit_failure_message((name, status, line)))
    })
    .map_err(|e| format!("Failed launching \"{}\": {e}", app.name))
}

#[cfg(test)]
mod tests;
