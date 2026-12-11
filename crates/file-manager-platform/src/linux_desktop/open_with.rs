//! Open With: `.desktop` entries, their `Exec` field codes, and the apps `mimeapps.list`
//! associates with a file's MIME type.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{file_uri, key_file_entries, mime_type_for_path, xdg_dirs};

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
}

/// Parses a Freedesktop `.desktop` file into a `DesktopAppEntry` if it is a launchable Application.
pub fn parse_desktop_entry(
    desktop_id: &str,
    location: &Path,
    content: &str,
) -> Option<DesktopAppEntry> {
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut icon = None;
    let mut exec = String::new();
    let mut mime_types = Vec::new();
    let mut terminal = false;
    let mut working_dir = None;
    let mut no_display = false;
    let mut hidden = false;

    for (section, key, val) in key_file_entries(content) {
        if section != "[Desktop Entry]" {
            continue;
        }
        let val = val.trim();
        match key.trim() {
            "Type" => entry_type = val.to_string(),
            "Name" if name.is_empty() => name = val.to_string(),
            "Icon" if !val.is_empty() => icon = Some(val.to_string()),
            "Exec" => exec = val.to_string(),
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            "Path" if !val.is_empty() => working_dir = Some(PathBuf::from(val)),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "MimeType" => mime_types.extend(
                val.split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_ascii_lowercase),
            ),
            _ => {}
        }
    }

    if entry_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }

    Some(DesktopAppEntry {
        desktop_id: desktop_id.to_string(),
        location: location.to_path_buf(),
        name,
        icon,
        exec,
        mime_types,
        terminal,
        working_dir,
    })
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
/// single quotes group, a backslash escapes the next character outside single quotes, and a
/// quoted empty string is an empty argument.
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
                if let Some(next) = chars.next() {
                    current.push(next);
                }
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
            let raw = std::fs::read_to_string(&file.path).ok()?;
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
fn installed_apps(app_dirs: Vec<PathBuf>) -> Vec<(usize, DesktopAppEntry)> {
    // Flatpak's profile script adds its exports to XDG_DATA_DIRS; a session started without
    // it still finds the installed apps.
    let mut search_dirs = app_dirs;
    if let Some(data_dir) = dirs::data_dir() {
        search_dirs.push(data_dir.join("flatpak/exports/share/applications"));
    }
    search_dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));

    // An id found again in a later folder is hidden by the first one, even when that first
    // file is no app to offer (`Hidden=true`, `NoDisplay=true`): that is how a user hides one.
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
            let Ok(content) = std::fs::read_to_string(&entry_path) else {
                continue;
            };
            if let Some(app) = parse_desktop_entry(&id, &entry_path, &content) {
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
    let mime = mime_type_for_path(path);
    let mime = mime.as_str();
    let mime_prefix = mime.split('/').next().unwrap_or("");
    let wildcard_mime = format!("{mime_prefix}/*");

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

    let mut apps = installed_apps(app_dirs);
    apps.sort_by_cached_key(|(level, app)| {
        let lists_type = app.mime_types.iter().any(|m| m == mime);
        let lists_family = app.mime_types.iter().any(|m| {
            *m == wildcard_mime
                // Every text/* type is a kind of text/plain, so a plain-text editor fits it.
                || (mime.starts_with("text/") && m == "text/plain")
                || (mime == "text/plain" && m.starts_with("text/"))
        });
        let rank = handler_rank(&lists, &app.desktop_id, *level, lists_type, lists_family);
        (rank, app.name.to_ascii_lowercase())
    });
    apps.into_iter().take(40).map(|(_, app)| app).collect()
}

/// Launches `path` using a selected Freedesktop `DesktopAppEntry`; a `Terminal=true` app runs in
/// the terminal chosen by `launch::spawn_in_terminal`.
pub fn launch_with_desktop_app(
    app: &DesktopAppEntry,
    path: &Path,
    terminal_command: &str,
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
        return crate::launch::spawn_in_terminal(terminal_command, &args, configure);
    }
    let mut cmd = std::process::Command::new(&args[0]);
    cmd.args(&args[1..]);
    configure(&mut cmd);
    crate::launch::spawn_detached(&mut cmd)
        .map_err(|e| format!("Failed launching \"{}\": {e}", app.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_entries_exec_and_mimeapps() {
        let desktop = r#"
[Desktop Entry]
Type=Application
Name=Neovim
Exec=nvim %F
Terminal=true
MimeType=text/plain;text/x-rust;application/json;
"#;
        let app =
            parse_desktop_entry("nvim.desktop", Path::new("/a/nvim.desktop"), desktop).unwrap();
        assert_eq!(app.name, "Neovim");
        assert!(app.terminal);
        assert!(app.mime_types.contains(&"text/plain".to_string()));

        let expanded = expand_desktop_exec(&app, Path::new("/tmp/hello world.rs"));
        assert_eq!(expanded, vec!["nvim", "/tmp/hello world.rs"]);

        let mimeapps = concat!(
            "[Default Applications]\ntext/plain=code.desktop;nvim.desktop;\n",
            "[Removed Associations]\ntext/plain=gedit.desktop;\n",
        );
        assert_eq!(
            parse_mimeapps(mimeapps, "text/plain"),
            MimeAssociations {
                defaults: vec!["code.desktop".into(), "nvim.desktop".into()],
                added: Vec::new(),
                removed: vec!["gedit.desktop".into()],
            }
        );
    }

    #[test]
    fn mimeapps_rank_follows_the_spec_levels() {
        let dir = std::env::temp_dir().join(format!("fm-mimeapps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, raw: &str| {
            std::fs::write(dir.join(name), raw).unwrap();
            dir.join(name)
        };
        let file = |path, level, desktop_specific| MimeappsFile {
            path,
            level,
            desktop_specific,
        };
        let files = [
            // A desktop-specific list: only its defaults count.
            file(
                write(
                    "niri.list",
                    "[Default Applications]\ntext/plain=zed.desktop;\n\
                     [Removed Associations]\ntext/plain=kate.desktop;\n",
                ),
                0,
                true,
            ),
            file(
                write(
                    "user.list",
                    "[Added Associations]\ntext/plain=kate.desktop;\n\
                     [Removed Associations]\ntext/plain=gedit.desktop;\n",
                ),
                0,
                false,
            ),
            file(
                write(
                    "system.list",
                    "[Default Applications]\ntext/plain=gedit.desktop;nano.desktop;\n\
                     [Added Associations]\ntext/plain=mousepad.desktop;\n\
                     [Removed Associations]\ntext/plain=vim.desktop;\n",
                ),
                1,
                false,
            ),
            file(dir.join("missing.list"), 1, false),
        ];
        let lists = read_mimeapps(&files, "text/plain");
        std::fs::remove_dir_all(&dir).unwrap();
        let rank = |id, level, lists_type| handler_rank(&lists, id, level, lists_type, false);

        assert_eq!(
            rank("zed.desktop", 1, false),
            (0, 0, 0, 0),
            "desktop-specific default"
        );
        assert_eq!(
            rank("nano.desktop", 1, false),
            (0, 2, 1, 0),
            "lower default before added"
        );
        assert_eq!(
            rank("kate.desktop", 1, false),
            (1, 0, 1, 0),
            "not removed by niri.list"
        );
        assert_eq!(
            rank("gedit.desktop", 1, true),
            (3, 0, 0, 0),
            "user removal beats a default"
        );
        // The system list applies to apps in its folder or a later one only.
        assert_eq!(rank("vim.desktop", 1, true), (3, 0, 0, 0));
        assert_eq!(
            rank("vim.desktop", 0, true),
            (1, 0, usize::MAX, 0),
            "a user copy"
        );
        assert_eq!(rank("mousepad.desktop", 1, false), (1, 1, 2, 0));
        assert_eq!(
            rank("mousepad.desktop", 0, false),
            (3, 0, 0, 0),
            "a user copy shadows it"
        );
        // Folder order: a user app that lists the type comes before a system addition, which
        // comes before a system app that lists the type.
        let user_native = rank("user-editor.desktop", 0, true);
        assert!(user_native < rank("mousepad.desktop", 1, false));
        assert!(rank("mousepad.desktop", 1, false) < rank("system-editor.desktop", 1, true));
    }

    #[test]
    fn mimeapps_files_put_desktop_specific_lists_first_in_each_folder() {
        let files = mimeapps_files(
            &[PathBuf::from("/c")],
            &[PathBuf::from("/a"), PathBuf::from("/b")],
            "niri:GNOME",
        );
        let names: Vec<(String, usize, bool)> = files
            .into_iter()
            .map(|f| (f.path.display().to_string(), f.level, f.desktop_specific))
            .collect();
        let expect = |p: &str, level, specific| (p.to_string(), level, specific);
        assert_eq!(
            names,
            vec![
                expect("/c/niri-mimeapps.list", 0, true),
                expect("/c/gnome-mimeapps.list", 0, true),
                expect("/c/mimeapps.list", 0, false),
                expect("/a/niri-mimeapps.list", 0, true),
                expect("/a/gnome-mimeapps.list", 0, true),
                expect("/a/mimeapps.list", 0, false),
                expect("/b/niri-mimeapps.list", 1, true),
                expect("/b/gnome-mimeapps.list", 1, true),
                expect("/b/mimeapps.list", 1, false),
            ]
        );
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A `Hidden=true` copy in the user's folder hides the system app of the same id.
    #[test]
    fn a_hidden_user_copy_hides_the_system_app() {
        let (user, system) = (temp_dir("apps-user"), temp_dir("apps-system"));
        let app = "[Desktop Entry]\nType=Application\nName=Masked\nExec=masked %f\n";
        std::fs::write(system.join("fm-masked.desktop"), app).unwrap();
        std::fs::write(system.join("fm-shown.desktop"), app).unwrap();
        std::fs::write(
            user.join("fm-masked.desktop"),
            format!("{app}Hidden=true\n"),
        )
        .unwrap();
        // A folder with an app's name is no desktop file: it hides nothing.
        std::fs::create_dir_all(user.join("fm-shown.desktop")).unwrap();

        let ids: Vec<String> = installed_apps(vec![user.clone(), system.clone()])
            .into_iter()
            .map(|(_, app)| app.desktop_id)
            .filter(|id| id.starts_with("fm-"))
            .collect();
        assert_eq!(ids, ["fm-shown.desktop"]);
        std::fs::remove_dir_all(user).unwrap();
        std::fs::remove_dir_all(system).unwrap();
    }

    /// `Path=` is the folder the app runs in, so an `Exec` relative to it starts.
    #[test]
    fn an_app_runs_in_its_path_folder() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp_dir("app-path");
        let script = dir.join("run.sh");
        std::fs::write(&script, "#!/bin/sh\npwd > \"$1.out\"\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Rel\nExec=./run.sh %f\nPath={}\n",
            dir.display()
        );
        let app = parse_desktop_entry("rel.desktop", &dir.join("rel.desktop"), &entry).unwrap();
        // In another folder: an app without `Path` runs in the file's folder.
        let docs = dir.join("docs");
        std::fs::create_dir_all(&docs).unwrap();

        launch_with_desktop_app(&app, &docs.join("in.txt"), "").unwrap();
        let out = docs.join("in.txt.out");
        for _ in 0..100 {
            if std::fs::read_to_string(&out).is_ok_and(|text| text.ends_with('\n')) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            std::fs::read_to_string(&out).unwrap().trim(),
            dir.to_str().unwrap()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exec_field_codes_encode_uris_and_unescape_percent() {
        let file = Path::new("/tmp/my file#1.mp4");
        let app = |exec: &str, icon: Option<&str>| DesktopAppEntry {
            desktop_id: "app.desktop".into(),
            location: "/usr/share/applications/app.desktop".into(),
            name: "My App".into(),
            icon: icon.map(String::from),
            exec: exec.into(),
            mime_types: Vec::new(),
            terminal: false,
            working_dir: None,
        };
        let expand = |exec: &str| expand_desktop_exec(&app(exec, Some("app-icon")), file);
        assert_eq!(
            expand("vlc --started-from-file %U"),
            vec![
                "vlc",
                "--started-from-file",
                "file:///tmp/my%20file%231.mp4"
            ]
        );
        // %i is `--icon <Icon>` (nothing without one), %c the name, %k the .desktop file.
        assert_eq!(
            expand("app %i --title=%c -k %k %f"),
            vec![
                "app",
                "--icon",
                "app-icon",
                "--title=My App",
                "-k",
                "/usr/share/applications/app.desktop",
                "/tmp/my file#1.mp4"
            ]
        );
        assert_eq!(
            expand_desktop_exec(&app("app %i %f", None), file),
            vec!["app", "/tmp/my file#1.mp4"]
        );
        assert_eq!(
            expand("sh -c 'echo 100%%'"),
            vec!["sh", "-c", "echo 100%", "/tmp/my file#1.mp4"]
        );
        // A backslash escapes outside quotes too; a quoted empty string is an argument.
        assert_eq!(
            expand(r#"app a\ b "" "x\"y" %f"#),
            vec!["app", "a b", "", "x\"y", "/tmp/my file#1.mp4"]
        ); // The thumbnail-spec form: unchanged so existing ~/.cache/thumbnails names still match.
        use std::os::unix::ffi::OsStrExt as _;
        let latin1 = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9.txt"));
        let args = expand_desktop_exec(&app("app --file=%f", None), latin1);
        assert_eq!(
            args[1].as_bytes(),
            b"--file=/tmp/caf\xe9.txt",
            "a name that is not UTF-8 reaches the app unchanged"
        );
        assert_eq!(
            file_uri(Path::new("/home/a b/é~x.png")),
            "file:///home/a%20b/%C3%A9~x.png"
        );
    }
}
