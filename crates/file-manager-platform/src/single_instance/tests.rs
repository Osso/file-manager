use super::*;

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

fn parse(args: &[OsString]) -> (LaunchIntent, bool) {
    let (intent, force_new_window, _) = parse_cli_args(args).expect("valid arguments");
    (intent, force_new_window)
}

#[test]
fn an_unknown_option_is_an_error_but_after_double_dash_it_is_a_path() {
    assert_eq!(
        parse_cli_args(&args(&["--file-pikcer", "/tmp"])),
        Err("Unknown option: --file-pikcer".to_string())
    );
    assert_eq!(
        parse(&args(&["--new-window", "--", "/srv/-photos"])),
        (
            LaunchIntent::OpenLocation(PathBuf::from("/srv/-photos")),
            true
        )
    );
    assert_eq!(
        parse(&args(&["--select", "--", "/srv/-weird.pdf"])),
        (
            LaunchIntent::SelectFile(PathBuf::from("/srv/-weird.pdf")),
            false
        )
    );
}

/// The report: `file-manager .` from a terminal opened the running instance's own folder.
#[test]
fn a_relative_path_is_made_absolute_from_the_current_folder() {
    let cwd = std::env::current_dir().unwrap();
    let parent = cwd.parent().unwrap().to_path_buf();
    assert_eq!(
        parse(&args(&["."])).0,
        LaunchIntent::OpenLocation(cwd.clone())
    );
    assert_eq!(
        parse(&args(&["../x/./y", "--new-window"])),
        (LaunchIntent::OpenLocation(parent.join("x/y")), true)
    );
    assert_eq!(
        parse(&args(&["--select", "notes.txt"])).0,
        LaunchIntent::SelectFile(cwd.join("notes.txt"))
    );
}

/// The finding: `file-manager file:///tmp` opened `<current folder>/file:/tmp`.
#[test]
fn a_file_uri_opens_the_path_it_names() {
    assert_eq!(
        parse(&args(&["file:///srv/My%20Photos"])).0,
        LaunchIntent::OpenLocation(PathBuf::from("/srv/My Photos"))
    );
    assert_eq!(
        parse(&args(&["--select", "FILE://localhost/srv/a%23b.pdf"])).0,
        LaunchIntent::SelectFile(PathBuf::from("/srv/a#b.pdf"))
    );
    assert_eq!(
        parse_cli_args(&args(&["file://nas/share"])),
        Err("Not a local file: file://nas/share".to_string())
    );
}

/// The report: `--select` took the next argument as its file, even a flag.
#[test]
fn select_does_not_take_the_next_flag_as_its_file() {
    assert_eq!(
        parse(&args(&["--select", "--new-window", "/srv/data/a.pdf"])),
        (
            LaunchIntent::SelectFile(PathBuf::from("/srv/data/a.pdf")),
            true
        )
    );
    assert_eq!(
        parse(&args(&["/srv/data/a.pdf", "--select", "/srv/b.pdf"])).0,
        LaunchIntent::SelectFile(PathBuf::from("/srv/data/a.pdf"))
    );
}

#[test]
fn a_path_argument_is_taken_byte_for_byte() {
    use std::os::unix::ffi::OsStringExt as _;
    let odd = OsString::from_vec(b"/srv/caf\xe9 ".to_vec());
    assert_eq!(
        parse(std::slice::from_ref(&odd)),
        (LaunchIntent::OpenLocation(PathBuf::from(odd)), false)
    );
}

#[test]
fn open_picker_keeps_the_exact_file_argument_or_explicit_initial_name() {
    use std::os::unix::ffi::OsStringExt;
    let dir = std::env::temp_dir().join(format!("fm-picker-start-{}", std::process::id()));
    let name = OsString::from_vec(b"note-\x80.txt".to_vec());
    let other = OsString::from_vec(b"note-\x81.txt".to_vec());
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join(&name);
    std::fs::write(&path, b"picked").unwrap();
    let mut args = vec![OsString::from("--file-picker"), path.into_os_string()];
    let positional = parse(&args);
    args.extend(["--initial-name".into(), other.clone()]);
    let explicit = parse(&args);
    std::fs::remove_dir_all(&dir).unwrap();

    for ((intent, _), expected) in [(positional, name), (explicit, other)] {
        let LaunchIntent::FilePicker(opts) = intent else {
            panic!("not a picker")
        };
        assert_eq!(opts.initial_dir.as_ref(), Some(&dir));
        assert_eq!(opts.initial_name, Some(expected));
    }
}

#[test]
fn parses_open_select_new_window_and_picker_args() {
    assert_eq!(parse(&[]), (LaunchIntent::OpenDefault, false));
    assert_eq!(
        parse_cli_args(&args(&["--file-picker", "--title", "First", "--title"])),
        Err("--title needs a value".to_string())
    );
    assert_eq!(
        LaunchIntent::OpenLocation(PathBuf::from("/srv/data")).into_new_window(),
        LaunchIntent::OpenNewWindow {
            location: Some(PathBuf::from("/srv/data")),
            select_file: None,
        }
    );
    assert_eq!(
        parse(&args(&["--new-window", "/srv/data"])),
        (LaunchIntent::OpenLocation(PathBuf::from("/srv/data")), true)
    );
    assert_eq!(
        parse(&args(&["--select", "/srv/data/Cargo.toml"])),
        (
            LaunchIntent::SelectFile(PathBuf::from("/srv/data/Cargo.toml")),
            false
        )
    );
    assert_eq!(
        parse(&args(&[
            "--save-picker",
            "--initial-name",
            "report.pdf",
            "--output-file",
            "/tmp/out.txt",
            "/tmp",
        ])),
        (
            LaunchIntent::FilePicker(FilePickerOptions {
                save: true,
                multiple: false,
                directory: false,
                initial_dir: Some(PathBuf::from("/tmp")),
                initial_name: Some("report.pdf".into()),
                output_file: Some(PathBuf::from("/tmp/out.txt")),
                title: None,
                filters: Vec::new(),
                current_filter: None,
            }),
            true
        )
    );
}

#[test]
fn standalone_flags_only_apply_in_option_position() {
    let cwd = std::env::current_dir().unwrap();
    for flag in ["--STANDALONE", "--No-Single-Instance"] {
        assert_eq!(
            parse_cli_args(&args(&[flag, "--new-window"])),
            Ok((LaunchIntent::OpenDefault, true, true))
        );
        assert_eq!(
            parse_cli_args(&args(&["--select", "--", flag])),
            Ok((LaunchIntent::SelectFile(cwd.join(flag)), false, false))
        );
    }
}

#[test]
fn save_picker_with_value_flags_and_no_single_instance_keeps_exact_values() {
    assert_eq!(
        parse_cli_args(&args(&[
            "--save-picker",
            "--initial-name",
            "--standalone",
            "--title",
            "--no-single-instance",
        ])),
        Ok((
            LaunchIntent::FilePicker(FilePickerOptions {
                save: true,
                initial_name: Some(OsString::from("--standalone")),
                title: Some("--no-single-instance".to_string()),
                ..FilePickerOptions::default()
            }),
            true,
            true,
        ))
    );
}

#[test]
fn parses_picker_filters_and_the_current_one() {
    let filters = "Images\tmime:image/png\tglob:*.gif\nTexts\tglob:*.txt";
    let current = "Texts\tglob:*.txt";
    let (intent, _) = parse(&args(&[
        "--file-picker",
        "--filters",
        filters,
        "--current-filter",
        current,
        "/tmp",
    ]));
    let LaunchIntent::FilePicker(opts) = intent else {
        panic!("a picker launch");
    };
    let texts = PickerFilter {
        name: "Texts".to_string(),
        rules: vec![file_manager_core::FilterRule::Glob("*.txt".to_string())],
    };
    assert_eq!(opts.current_filter, Some(texts.clone()));
    assert_eq!(opts.filters.len(), 2);
    assert_eq!(opts.filters[1], texts);
    let (resolved, active) = resolve_picker_filters(&opts);
    assert_eq!(resolved.len(), 2);
    assert_eq!(active, Some(1));
}

/// A folder picker ignores the filters it is given: none resolve, so none is active, none
/// is named in the bar, and Ctrl+T keeps opening a tab.
#[test]
fn a_folder_picker_resolves_no_filters() {
    let texts = PickerFilter {
        name: "Texts".to_string(),
        rules: vec![file_manager_core::FilterRule::Glob("*.txt".to_string())],
    };
    let pics = PickerFilter {
        name: "Pics".to_string(),
        rules: vec![file_manager_core::FilterRule::Mime("image/*".to_string())],
    };
    let opts = FilePickerOptions {
        directory: true,
        filters: vec![texts.clone(), pics],
        current_filter: Some(texts),
        ..FilePickerOptions::default()
    };
    assert_eq!(resolve_picker_filters(&opts), (Vec::new(), None));
}

/// A current filter that is not listed is appended by the resolution and made active.
#[test]
fn an_unlisted_current_filter_is_appended_and_active() {
    let (intent, _) = parse(&args(&[
        "--file-picker",
        "--current-filter",
        "Docs\tglob:*.pdf",
        "/tmp",
    ]));
    let LaunchIntent::FilePicker(opts) = intent else {
        panic!("a picker launch");
    };
    let docs = PickerFilter {
        name: "Docs".to_string(),
        rules: vec![file_manager_core::FilterRule::Glob("*.pdf".to_string())],
    };
    assert_eq!(opts.current_filter, Some(docs.clone()));
    assert!(opts.filters.is_empty());
    let (resolved, active) = resolve_picker_filters(&opts);
    assert_eq!(resolved, vec![docs]);
    assert_eq!(active, Some(0));
}

#[test]
fn malformed_filter_text_is_a_cli_error() {
    assert_eq!(
        parse_cli_args(&args(&["--file-picker", "--filters", "Images\t*.png"])),
        Err("--filters: invalid filter rule \"*.png\": expected glob: or mime:".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--file-picker", "--current-filter", "\tglob:*.md"])),
        Err("--current-filter: invalid filter \"\\tglob:*.md\": empty name".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--file-picker", "--filters"])),
        Err("--filters needs a value".to_string())
    );
}

/// Launches that start their servers at once (one binds the socket first): exactly one
/// serves, and every other one learns that an instance listens, so it hands its launch
/// over instead of running as a second app with the saved windows open again.
#[test]
fn of_simultaneous_launches_one_serves_and_the_others_hand_over() {
    let dir = std::env::temp_dir().join(format!("fm-sock-race-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("fm.sock");
    for _ in 0..20 {
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let starts: Vec<ServerStart> = (0..4)
            .map(|_| {
                let (barrier, sock) = (barrier.clone(), sock.clone());
                thread::spawn(move || {
                    barrier.wait();
                    start_server_at(sock, |_| {})
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        let serving = starts
            .iter()
            .filter(|s| matches!(s, ServerStart::Serving(_)))
            .count();
        let handed_over = starts
            .iter()
            .filter(|s| matches!(s, ServerStart::OtherInstance))
            .count();
        assert_eq!((serving, handed_over), (1, 3));
        // The guard removes the socket when it drops.
        drop(starts);
        assert!(!sock.exists());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A server that shuts down while a new launch starts never removes the new launch's
/// socket: the new server stays reachable.
#[test]
fn a_server_shutting_down_leaves_the_next_servers_socket() {
    let dir = std::env::temp_dir().join(format!("fm-sock-handover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("fm.sock");
    let ServerStart::Serving(mut old) = start_server_at(sock.clone(), |_| {}) else {
        panic!("the first server must serve");
    };
    for _ in 0..30 {
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let closing = {
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                drop(old);
            })
        };
        barrier.wait();
        let next = loop {
            match start_server_at(sock.clone(), |_| {}) {
                ServerStart::Serving(guard) => break guard,
                ServerStart::OtherInstance => thread::yield_now(),
                ServerStart::Unavailable => panic!("the socket must stay usable"),
            }
        };
        closing.join().unwrap();
        assert!(
            std::os::unix::net::UnixStream::connect(&sock).is_ok(),
            "the new server must be reachable"
        );
        old = next;
    }
    drop(old);
    std::fs::remove_dir_all(&dir).unwrap();
}
