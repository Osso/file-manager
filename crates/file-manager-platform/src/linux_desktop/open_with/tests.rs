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
        parse_desktop_entry("nvim.desktop", Path::new("/a/nvim.desktop"), desktop, "").unwrap();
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

    let ids: Vec<String> = installed_apps(vec![user.clone(), system.clone()], "")
        .into_iter()
        .map(|(_, app)| app.desktop_id)
        .filter(|id| id.starts_with("fm-"))
        .collect();
    assert_eq!(ids, ["fm-shown.desktop"]);
    std::fs::remove_dir_all(user).unwrap();
    std::fs::remove_dir_all(system).unwrap();
}

/// The Desktop Entry spec: a `NoDisplay=true` app is kept out of menus but opens the types it
/// lists (Java for `.jar`). It was left out of Open With entirely.
#[test]
fn a_no_display_app_is_offered_only_for_the_types_it_lists() {
    let entry = |name: &str, extra: &str| {
        let text =
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec={name} %f\n{extra}");
        let id = format!("{name}.desktop");
        (
            0,
            parse_desktop_entry(&id, Path::new("/a/x.desktop"), &text, "").unwrap(),
        )
    };
    let apps = || {
        vec![
            entry(
                "java",
                "NoDisplay=true\nMimeType=application/x-java-archive;\n",
            ),
            entry(
                "helper",
                "NoDisplay=true\nMimeType=x-scheme-handler/fm-test;\n",
            ),
            entry("ark", "MimeType=application/zip;\n"),
        ]
    };
    let names = |mime: &str| -> Vec<String> {
        offered_apps(apps(), mime, &[], crate::mime_db())
            .into_iter()
            .map(|app| app.name)
            .collect()
    };
    assert_eq!(names("application/x-java-archive"), ["java", "ark"]);
    assert_eq!(
        names("text/plain"),
        ["ark"],
        "listed nowhere: only shown apps"
    );
}

/// `Path=` is the folder the app runs in, so an `Exec` relative to it starts. Without it the
/// app does not run in the file's folder, where it would keep a USB drive busy.
#[test]
fn an_app_runs_in_its_path_folder_or_in_that_of_file_manager() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = temp_dir("app path");
    let script = dir.join("run.sh");
    std::fs::write(&script, "#!/bin/sh\npwd -P > \"$1.out\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let docs = dir.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let escaped = dir
        .to_str()
        .unwrap()
        .replace('\\', r"\\")
        .replace(' ', r"\s");

    let with_path = format!("Exec=./run.sh %f\nPath={escaped}\n");
    assert_eq!(
        folder_an_app_runs_in(&with_path, &docs.join("a.txt")),
        dir.canonicalize().unwrap()
    );
    let without_path = format!("Exec=\"{}\" %f\n", script.display());
    assert_eq!(
        folder_an_app_runs_in(&without_path, &docs.join("b.txt")),
        std::env::current_dir().unwrap().canonicalize().unwrap()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Opens `file` with an app of the desktop entry lines `keys`, which writes its working
/// directory to `<file>.out`.
fn folder_an_app_runs_in(keys: &str, file: &Path) -> PathBuf {
    let entry = format!("[Desktop Entry]\nType=Application\nName=Rel\n{keys}");
    let app = parse_desktop_entry("rel.desktop", Path::new("/a/rel.desktop"), &entry, "").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    launch_with_desktop_app(&app, file, "", move |msg| {
        let _ = tx.send(msg);
    })
    .unwrap();
    let mut out = file.as_os_str().to_owned();
    out.push(".out");
    for _ in 0..100 {
        if std::fs::read_to_string(&out).is_ok_and(|text| text.ends_with('\n')) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // A clean exit reports nothing.
    assert!(rx.try_recv().is_err(), "a clean exit must not be reported");
    PathBuf::from(std::fs::read_to_string(&out).unwrap().trim_end())
}

/// An Open With app that exits non-zero reports the app, its exit code and its last stderr
/// line; the report arrives exactly when the process exits.
#[test]
fn a_failing_open_with_app_reports_its_name_exit_code_and_last_stderr_line() {
    let dir = temp_dir("app-fail");
    let docs = dir.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let file = docs.join("in.txt");
    std::fs::write(&file, b"hello").unwrap();
    let desktop = "[Desktop Entry]\nType=Application\nName=Boom App\nExec=sh -c 'echo first >&2; echo boom >&2; exit 3'\n";
    let app = parse_desktop_entry("boom.desktop", &dir.join("boom.desktop"), desktop, "").unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    launch_with_desktop_app(&app, &file, "", move |msg| {
        let _ = tx.send(msg);
    })
    .unwrap();

    let msg = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a non-zero Open With exit must be reported");
    assert_eq!(msg, "\"Boom App\" exited with code 3. boom", "{msg}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn escaped_desktop_strings_stay_single_arguments() {
    let desktop = r"[Desktop Entry]
Type=Application
Name=Example\sViewer
Icon=folder\\symbols\sicon
Exec=viewer %c %i %f
";
    let app = parse_desktop_entry("v.desktop", Path::new("/a/v.desktop"), desktop, "").unwrap();
    assert_eq!(app.name, "Example Viewer");
    assert_eq!(
        expand_desktop_exec(&app, Path::new("/a/document")),
        [
            "viewer",
            "Example Viewer",
            "--icon",
            r"folder\symbols icon",
            "/a/document"
        ]
    );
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
        no_display: false,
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
    // The escape set of g_file_get_uri (GLib 2.86, Gio.File.new_for_path(...).get_uri()).
    assert_eq!(
        file_uri(Path::new(
            "/t/Report (1) a'b:c,d!e+f=g@h&i$j*k;l#m?n%o[p].pdf"
        )),
        "file:///t/Report%20(1)%20a'b:c,d!e+f=g@h&i$j*k%3Bl%23m%3Fn%25o%5Bp%5D.pdf"
    );
}

/// An app for another desktop (`OnlyShowIn=KDE;` under niri) was offered in Open With.
#[test]
fn only_show_in_and_not_show_in_follow_the_current_desktop() {
    let shown = |keys: &str, current: &str| {
        let entry = format!("[Desktop Entry]\nType=Application\nName=A\nExec=a %f\n{keys}\n");
        parse_desktop_entry("a.desktop", Path::new("/a/a.desktop"), &entry, current).is_some()
    };
    assert!(shown("", "niri"));
    assert!(!shown("OnlyShowIn=KDE;", "niri"));
    assert!(!shown("OnlyShowIn=KDE;", ""));
    assert!(shown("OnlyShowIn=KDE;GNOME;", "ubuntu:GNOME"));
    assert!(!shown("NotShowIn=GNOME;", "ubuntu:GNOME"));
    assert!(shown("NotShowIn=GNOME;", "niri"));
    // The first current desktop either key names decides.
    assert!(shown(
        "OnlyShowIn=ubuntu;\nNotShowIn=GNOME;",
        "ubuntu:GNOME"
    ));
    assert!(!shown(
        "OnlyShowIn=GNOME;\nNotShowIn=ubuntu;",
        "ubuntu:GNOME"
    ));
    // As GLib, a current desktop name with other characters is ignored.
    assert!(!shown("OnlyShowIn=A.B;", "A.B:GNOME"));
    assert!(shown("OnlyShowIn=GNOME;\nNotShowIn=A.B;", "A.B:GNOME"));
}

/// An app for a parent type or an alias fits the file's family, as do `type/*` and text types
/// for plain text; an unrelated type does not.
#[test]
fn an_app_for_a_parent_type_fits_the_family() {
    let dir = std::env::temp_dir().join(format!("fm-openwith-mime-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("mime")).unwrap();
    std::fs::write(
        dir.join("mime/subclasses"),
        "application/yaml text/plain\nimage/svg+xml application/xml\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("mime/aliases"),
        "application/x-yaml application/yaml\n",
    )
    .unwrap();
    let db = MimeDb::from_dirs(std::slice::from_ref(&dir));
    std::fs::remove_dir_all(&dir).unwrap();

    let fits = |mime: &str, listed: &str| lists_family_type(&db, mime, listed);
    assert!(fits("application/yaml", "text/plain"));
    assert!(fits("image/svg+xml", "application/xml"));
    assert!(fits("application/yaml", "application/x-yaml"));
    assert!(fits("image/png", "image/*"));
    assert!(fits("text/x-rust", "text/plain"));
    assert!(fits("text/plain", "text/x-python"));
    assert!(!fits("image/png", "text/plain"));
    assert!(!fits("application/yaml", "application/json"));
    assert!(!fits("image/png", "application/octet-stream"));
}

/// Exec goes through the key-file escapes first, then the quoting: four backslashes are one
/// literal backslash, `\\$` is a literal `$` for the shell, and inside double quotes a
/// backslash before another character stays; `\s` is a space before quoting, so it splits.
#[test]
fn exec_resolves_key_file_escapes_before_quoting() {
    let entry = |exec: &str| {
        let desktop = format!("[Desktop Entry]\nType=Application\nName=A\nExec={exec}\n");
        let app =
            parse_desktop_entry("a.desktop", Path::new("/a/a.desktop"), &desktop, "").unwrap();
        split_exec(&app.exec)
    };
    assert_eq!(
        entry(r#"wine C:\\\\windows\\\\x.exe"#),
        ["wine", r"C:\windows\x.exe"]
    );
    assert_eq!(
        entry(r#"sh -c "echo \\$HOME %f""#),
        ["sh", "-c", "echo $HOME %f"]
    );
    assert_eq!(entry(r#"a "x\ty""#), ["a", "x\ty"]);
    assert_eq!(entry(r#"a "x\\qy" b\sc"#), ["a", r"x\qy", "b", "c"]);
}

fn write_snapshot_mime(data_home: &Path, mime: &str, parent: &str) {
    let dir = data_home.join("mime");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("globs2"), format!("50:{mime}:*.demo\n")).unwrap();
    std::fs::write(dir.join("subclasses"), format!("{mime} {parent}\n")).unwrap();
}

fn build_snapshot_fixture(root: &Path) {
    write_snapshot_mime(
        &root.join("data-home"),
        "application/x-first",
        "application/x-alpha",
    );
    let apps = root.join("data-home/applications");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::write(
        apps.join("fm-first.desktop"),
        "[Desktop Entry]\nType=Application\nName=First\nExec=first %f\nNoDisplay=true\nMimeType=application/x-alpha;\n",
    )
    .unwrap();
    std::fs::write(root.join("sample.demo"), b"demo").unwrap();
    for dir in ["data-dirs", "config-dirs", "config"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
}

fn wait_fifo_writer(fifo: &Path) -> std::fs::File {
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut writer = std::fs::File::options();
    writer.write(true).custom_flags(libc::O_NONBLOCK);
    loop {
        match writer.open(fifo) {
            Ok(file) => return file,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("waiting for mimeapps.list reader: {e}"),
        }
    }
}

fn check_open_with_snapshot(root: &Path) {
    use std::os::unix::ffi::OsStrExt as _;
    assert_eq!(root.parent(), Some(std::env::temp_dir().as_path()));
    let fifo = root.join("config/mimeapps.list");
    let path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let sample = root.join("sample.demo");
    let query = sample.clone();
    let running = std::thread::spawn(move || list_open_with_apps(&query));
    // The writer connects only once the query reads mimeapps.list, after classifying.
    let writer = wait_fifo_writer(&fifo);
    write_snapshot_mime(
        &root.join("data-home"),
        "application/x-second",
        "application/x-bravo",
    );
    crate::refresh_mime_db_if_changed();
    std::fs::remove_file(&fifo).unwrap();
    drop(writer);
    let first = running.join().unwrap();
    let offers = |apps: &[DesktopAppEntry]| apps.iter().any(|a| a.desktop_id == "fm-first.desktop");
    assert!(
        offers(&first),
        "query must offer with its classifying database"
    );
    assert!(
        !offers(&list_open_with_apps(&sample)),
        "next query must refresh"
    );
}

#[test]
fn open_with_uses_one_mime_snapshot_per_query() {
    const CHILD: &str = "FM_OPEN_WITH_SNAPSHOT_CHILD";
    const PATH: &str =
        "linux_desktop::open_with::tests::open_with_uses_one_mime_snapshot_per_query";
    if let Some(root) = std::env::var_os(CHILD) {
        return check_open_with_snapshot(Path::new(&root));
    }
    let root = temp_dir("openwith-snapshot");
    build_snapshot_fixture(&root);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", PATH, "--nocapture"])
        .env(CHILD, &root)
        .env("XDG_DATA_HOME", root.join("data-home"))
        .env("XDG_DATA_DIRS", root.join("data-dirs"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CONFIG_DIRS", root.join("config-dirs"))
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    let passed = out.status.success() && log.contains("test result: ok. 1 passed");
    std::fs::remove_dir_all(&root).unwrap();
    assert!(passed, "{log}{}", String::from_utf8_lossy(&out.stderr));
}
