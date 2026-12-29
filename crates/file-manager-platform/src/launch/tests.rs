use super::*;
use std::time::Instant;

#[test]
fn a_batch_delete_names_every_item_it_could_not_delete() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("fm_del_batch_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (locked1, locked2) = (root.join("locked1"), root.join("locked2"));
    for locked in [&locked1, &locked2] {
        std::fs::create_dir_all(locked).unwrap();
        std::fs::write(locked.join("in.txt"), b"x").unwrap();
        std::fs::set_permissions(locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    }
    std::fs::write(root.join("a.txt"), b"a").unwrap();
    // A 0400 folder cannot be searched (no x), so inspecting its child fails.
    let hidden = root.join("hidden");
    std::fs::create_dir_all(&hidden).unwrap();
    std::fs::write(hidden.join("in.txt"), b"x").unwrap();
    std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o400)).unwrap();

    let mut deleted = Vec::new();
    let result = delete_permanently_batch(
        &[
            locked1.join("in.txt"),
            root.join("a.txt"),
            locked2.join("in.txt"),
            hidden.join("in.txt"),
        ],
        |p| deleted.push(p.to_path_buf()),
    );
    let a_left = root.join("a.txt").exists();
    for locked in [&locked1, &locked2, &hidden] {
        std::fs::set_permissions(locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let preserved = std::fs::read(hidden.join("in.txt")).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(preserved, b"x");

    let err = result.unwrap_err();
    assert!(
        err.starts_with("Deleted 1 of 4 items. Not deleted: "),
        "{err}"
    );
    assert!(
        err.contains("locked1/in.txt") && err.contains("locked2/in.txt"),
        "{err}"
    );
    assert!(err.contains("hidden/in.txt"), "{err}");
    assert!(err.contains("Failed to inspect"), "{err}");
    assert!(!a_left);
    assert_eq!(deleted, [root.join("a.txt")]);
}

/// A folder with items that cannot go (inside two read-only subfolders) still loses
/// everything else, whatever the order read_dir returns; the error names both items left.
#[test]
fn a_permanent_delete_goes_on_past_an_item_it_cannot_delete() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("fm_del_tree_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tree = root.join("tree");
    let ro = [tree.join("m_ro"), tree.join("n_ro")];
    for dir in &ro {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("stuck.txt"), b"x").unwrap();
    }
    for name in ["a.txt", "b.txt", "y.txt", "z.txt"] {
        std::fs::write(tree.join(name), b"x").unwrap();
    }
    std::fs::create_dir_all(tree.join("sub")).unwrap();
    std::fs::write(tree.join("sub/in.txt"), b"x").unwrap();
    let set_mode = |mode| {
        for dir in &ro {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    let outside = root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("keep"), b"not followed").unwrap();
    std::os::unix::fs::symlink(&outside, tree.join("link")).unwrap();
    set_mode(0o500);
    let mut reported = Vec::new();
    let result = delete_permanently_batch(std::slice::from_ref(&tree), |path| {
        reported.push(path.strip_prefix(&tree).unwrap().to_owned());
    });
    set_mode(0o755);
    let mut left = walk_names(&tree);
    left.sort();
    let kept = std::fs::read(outside.join("keep")).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(kept, b"not followed");

    let err = result.unwrap_err();
    assert!(
        err.contains("m_ro/stuck.txt") && err.contains("n_ro/stuck.txt"),
        "{err}"
    );
    assert!(!err.contains("Directory not empty"), "{err}");
    assert_eq!(left, ["m_ro", "m_ro/stuck.txt", "n_ro", "n_ro/stuck.txt"]);
    reported.sort();
    let removed = [
        "a.txt",
        "b.txt",
        "link",
        "sub",
        "sub/in.txt",
        "y.txt",
        "z.txt",
    ];
    assert_eq!(reported, removed.map(PathBuf::from));
}

/// Every path under `dir`, relative to it.
fn walk_names(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push(path.strip_prefix(dir).unwrap().display().to_string());
        if path.is_dir() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            out.extend(walk_names(&path).into_iter().map(|n| format!("{name}/{n}")));
        }
    }
    out
}

/// A hardlink made from a symlink links the file it points at; a broken symlink is refused.
#[test]
fn a_hardlink_to_a_symlink_links_the_file_it_points_at() {
    use std::os::unix::fs::MetadataExt as _;
    let root = std::env::temp_dir().join(format!("fm_hardlink_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(root.join("t.txt"), b"t").unwrap();
    std::os::unix::fs::symlink("t.txt", root.join("lnk")).unwrap();
    std::os::unix::fs::symlink("gone.txt", root.join("broken")).unwrap();

    let made = create_hardlink(&root.join("lnk"), &root.join("other/hl"));
    let hl = std::fs::symlink_metadata(root.join("other/hl"));
    let file_ino = std::fs::metadata(root.join("t.txt")).unwrap().ino();
    let broken = create_hardlink(&root.join("broken"), &root.join("other/hl2"));
    let hl2_made = root.join("other/hl2").symlink_metadata().is_ok();
    std::fs::remove_dir_all(&root).unwrap();

    made.unwrap();
    let hl = hl.unwrap();
    assert!(
        hl.is_file(),
        "a hardlink to the file, not a copy of the symlink"
    );
    assert_eq!(hl.ino(), file_ino);
    assert!(broken.is_err());
    assert!(!hl2_made);
}

#[test]
fn a_failed_xdg_open_is_reported() {
    let (tx, rx) = std::sync::mpsc::channel();
    let missing = std::env::temp_dir().join("file-manager-no-such-file.txt");
    open_item(&missing, move |err| tx.send(err).unwrap()).unwrap();
    let err = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    assert!(err.contains("does not exist"), "{err}");
}

#[test]
fn creates_hardlink_for_file_and_rejects_folder() {
    let dir = std::env::temp_dir().join(format!("file-manager-link-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("orig.txt");
    let dst = dir.join("hard.txt");
    std::fs::write(&src, b"hello-link").unwrap();

    create_hardlink(&src, &dst).unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), b"hello-link");
    assert!(create_hardlink(&dir, &dir.join("bad")).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn terminal_order_is_settings_then_env_then_xdg_terminal_exec() {
    assert_eq!(
        terminal_candidates(" foot ", "kitty"),
        ["foot", "kitty", "xdg-terminal-exec"]
    );
    assert_eq!(terminal_candidates("", "  "), ["xdg-terminal-exec"]);
}

#[test]
fn command_follows_dash_e_except_for_xdg_terminal_exec() {
    let vim = [OsString::from("vim"), OsString::from("a b.txt")];
    assert_eq!(
        terminal_argv("foot", &vim),
        ["foot", "-e", "vim", "a b.txt"]
    );
    assert_eq!(
        terminal_argv("/usr/bin/xdg-terminal-exec", &vim),
        ["/usr/bin/xdg-terminal-exec", "vim", "a b.txt"]
    );
    assert_eq!(terminal_argv("foot", &[]), ["foot"]);
    // A terminal command line keeps its own arguments.
    assert_eq!(
        terminal_argv("kitty --single-instance -o 'font_size=12'", &vim),
        [
            "kitty",
            "--single-instance",
            "-o",
            "font_size=12",
            "-e",
            "vim",
            "a b.txt"
        ]
    );
}

#[test]
fn an_editor_command_with_arguments_runs_with_the_file_last() {
    let dir = std::env::temp_dir().join(format!("fm-editor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("argv");
    // An inline `sh -c` script, not a script file: a file just written can still be open
    // for writing in a process another test thread forks, and exec then fails (ETXTBSY).
    let editor = format!(
        "sh -c 'printf \"%s\\n\" \"$@\" > \"{0}.tmp\" && mv \"{0}.tmp\" \"{0}\"' fake-editor",
        log.display()
    );

    let file = dir.join("my file.txt");
    open_in_editor(&file, &format!("{editor} --new-window"), |_msg| {
        panic!("a clean editor exit must not be reported")
    })
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !log.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let argv = std::fs::read_to_string(&log).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(argv, format!("--new-window\n{}\n", file.display()));
}

#[test]
fn spawns_the_configured_terminal_with_the_command_in_the_directory() {
    let dir = std::env::temp_dir().join(format!("fm-term-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("argv.txt");
    // Inline, like the fake editor above (a script file can fail with ETXTBSY).
    let fake_terminal = format!(
        "sh -c '{{ pwd; printf \"%s\\n\" \"$@\"; }} > \"{0}.tmp\" && mv \"{0}.tmp\" \"{0}\"' fake-term",
        log.display()
    );

    let command = [OsString::from("vim"), OsString::from("notes.txt")];
    spawn_in_terminal(
        &fake_terminal,
        &command,
        "vim",
        |_msg| panic!("a clean terminal exit must not be reported"),
        |cmd| {
            cmd.current_dir(&dir);
        },
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !log.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let logged = std::fs::read_to_string(&log).unwrap();
    assert_eq!(logged, format!("{}\n-e\nvim\nnotes.txt\n", dir.display()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Waits for a failure report for up to `timeout`; `None` when nothing arrives.
fn failure_within(rx: &mpsc::Receiver<String>, timeout: Duration) -> Option<String> {
    rx.recv_timeout(timeout).ok()
}

#[test]
fn a_failing_editor_reports_its_name_exit_code_and_last_stderr_line() {
    let (tx, rx) = mpsc::channel();
    let dir = std::env::temp_dir().join(format!("fm-editor-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, b"hello").unwrap();

    // `sh -c '...'`: the editor command is split by split_exec, so the program named
    // in the report is `sh`.
    open_in_editor(&file, "sh -c 'echo boom >&2; exit 3'", move |msg| {
        let _ = tx.send(msg);
    })
    .unwrap();

    let msg = failure_within(&rx, Duration::from_secs(5))
        .expect("a non-zero editor exit must be reported");
    assert_eq!(msg, "\"sh\" exited with code 3. boom", "{msg}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_killed_editor_reports_the_signal() {
    let (tx, rx) = mpsc::channel();
    let dir = std::env::temp_dir().join(format!("fm-editor-kill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, b"hello").unwrap();

    open_in_editor(&file, "sh -c 'kill -TERM $$'", move |msg| {
        let _ = tx.send(msg);
    })
    .unwrap();

    let msg = failure_within(&rx, Duration::from_secs(5))
        .expect("a signalled editor exit must be reported");
    assert_eq!(msg, "\"sh\" was killed by signal 15 (SIGTERM).", "{msg}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_long_running_editor_blocks_nothing_and_reports_when_it_exits() {
    let (tx, rx) = mpsc::channel();
    let dir = std::env::temp_dir().join(format!("fm-editor-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, b"hello").unwrap();

    let started = Instant::now();
    open_in_editor(
        &file,
        "sh -c 'echo still running >&2; sleep 2; exit 7'",
        move |msg| {
            let _ = tx.send(msg);
        },
    )
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "launching a running app must not block, took {:?}",
        started.elapsed()
    );
    // Not reported while it is still running.
    assert!(
        failure_within(&rx, Duration::from_millis(300)).is_none(),
        "a running editor must not report an exit"
    );
    let msg = failure_within(&rx, Duration::from_secs(10))
        .expect("the editor must be reported once it exits non-zero");
    assert_eq!(msg, "\"sh\" exited with code 7. still running", "{msg}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_chatty_failing_editor_keeps_only_its_last_stderr_line() {
    let (tx, rx) = mpsc::channel();
    let dir = std::env::temp_dir().join(format!("fm-editor-chatty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, b"hello").unwrap();

    // Far more stderr than a pipe holds: the app must not block on a full pipe, and
    // only the last line is kept for the report.
    open_in_editor(
        &file,
        "sh -c 'i=0; while [ $i -lt 5000 ]; do echo noisy-$i >&2; i=$((i+1)); done; echo boom >&2; exit 3'",
        move |msg| {
            let _ = tx.send(msg);
        },
    )
    .unwrap();

    let msg = failure_within(&rx, Duration::from_secs(10))
        .expect("a chatty failing editor must be reported");
    assert_eq!(msg, "\"sh\" exited with code 3. boom", "{msg}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// When the reader of a launched program's stderr is gone (this process exits),
/// the program must not die from SIGPIPE on its next stderr write: the helper
/// keeps draining until the program closes stderr. The child role launches
/// `app_after_reader_gone` through `spawn_reaped` and returns at once; the app
/// writes to stderr, waits, writes again, then leaves its marker file. A wrong
/// test name runs nothing and still exits 0 in the child, so the parent checks
/// for the child's own `1 passed` line.
#[test]
fn a_launched_program_survives_the_reader_of_its_stderr_going_away() {
    const CHILD_ENV: &str = "FM_LAUNCH_SURVIVES_READER_CHILD";
    const MARKER_ENV: &str = "FM_LAUNCH_SURVIVES_READER_MARKER";
    const TEST_PATH: &str =
        "launch::tests::a_launched_program_survives_the_reader_of_its_stderr_going_away";
    if std::env::var_os(CHILD_ENV).is_some() {
        // The app: stderr write, a pause for the reader to go away, another
        // stderr write, then the marker. SIGPIPE would end it before the marker.
        // The marker's parent dir holding `ready` tells the parent this process
        // has launched the app (and holds the path to the marker).
        let marker = PathBuf::from(std::env::var(MARKER_ENV).unwrap());
        let script = format!(
            "echo first >&2; sleep 2; echo second >&2; printf survived > \"{}\"",
            marker.display()
        );
        spawn_reaped(Command::new("sh").args(["-c", &script]), |_, _| {}).unwrap();
        let ready = marker.parent().unwrap().join("ready");
        std::fs::write(&ready, b"ready").unwrap();
        return;
    }
    let dir = std::env::temp_dir().join(format!("fm-stderr-survive-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("survived");
    let ready = dir.join("ready");
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_PATH, "--nocapture"])
        .env(CHILD_ENV, "1")
        .env(MARKER_ENV, &marker)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "the child role must run this one test: {log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The child exiting is the reader going away. The app writes to stderr
    // again after that and must still reach its marker file.
    let deadline = Instant::now() + Duration::from_secs(15);
    while !marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let survived = marker.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        survived,
        "the launched program died before writing its marker after the reader of its stderr went away (ready: {})",
        ready.exists()
    );
}

#[test]
fn the_stderr_drain_keeps_the_last_non_empty_line() {
    let slot = Mutex::new(None);
    let mut reader: &[u8] = b"first line\nsecond line\n\n\n";
    drain_stderr(&mut reader, &slot);
    assert_eq!(
        slot.lock().unwrap().as_deref(),
        Some("second line"),
        "later blank lines must not erase the last text"
    );

    let mut reader: &[u8] = b"one\r\ntwo\r\n";
    drain_stderr(&mut reader, &slot);
    assert_eq!(
        slot.lock().unwrap().as_deref(),
        Some("two"),
        "a trailing \\r goes"
    );

    // A final line without a newline is kept; a long line is capped.
    let long = format!("{}\n", "x".repeat(STDERR_LINE_CAP + 100));
    let mut reader: &[u8] = long.as_bytes();
    drain_stderr(&mut reader, &slot);
    let kept = slot.lock().unwrap().clone().unwrap();
    assert_eq!(
        kept.len(),
        STDERR_LINE_CAP,
        "one line is capped: {}",
        kept.len()
    );
    let mut reader: &[u8] = b"no newline at end";
    drain_stderr(&mut reader, &slot);
    assert_eq!(slot.lock().unwrap().as_deref(), Some("no newline at end"));
}

/// Runs the test named `test` again as root of its own mount namespace, where it can mount.
/// Returns the scratch folder in that run, `None` in the outer one.
fn mount_test_root(test: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("FM_MOUNT_TEST_ROOT") {
        return Some(root.into());
    }
    let root = std::env::temp_dir().join(format!("fm-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let out = Command::new("unshare")
        .args(["-rm", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", &format!("launch::tests::{test}"), "--nocapture"])
        .env("FM_MOUNT_TEST_ROOT", &root)
        .env("XDG_DATA_HOME", root.join("data"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    None
}

/// Deleting a folder that holds a bind mount, or the mount itself, erased the mounted files
/// before it failed. A link to the mounted folder is only a link and goes.
#[test]
fn a_permanent_delete_leaves_a_folder_with_a_mount_inside() {
    let Some(root) = mount_test_root("a_permanent_delete_leaves_a_folder_with_a_mount_inside")
    else {
        return;
    };
    let (kept, project, plain) = (root.join("kept"), root.join("project"), root.join("plain"));
    let mount = project.join("sub/mounted here");
    let trashed = root.join("data/Trash/files/old/mounted");
    for dir in [
        &kept,
        &mount,
        &plain,
        &trashed,
        &root.join("data/Trash/info"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(kept.join("precious.txt"), "keep").unwrap();
    std::fs::write(project.join("own.txt"), "own").unwrap();
    std::os::unix::fs::symlink(&kept, plain.join("link")).unwrap();
    std::os::unix::fs::symlink(&root, root.join("alias")).unwrap();
    let info = root.join("data/Trash/info/old.trashinfo");
    std::fs::write(
        &info,
        "[Trash Info]\nPath=/tmp/old\nDeletionDate=2026-01-01T10:00:00\n",
    )
    .unwrap();
    for target in [&mount, &trashed] {
        let status = Command::new("mount")
            .arg("--bind")
            .args([&kept, target])
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
    }

    let paths = [root.join("alias/project"), mount.clone(), plain.clone()];
    let err = delete_permanently_batch(&paths, |_| {}).unwrap_err();
    assert!(err.starts_with("Deleted 1 of 3 items."), "{err}");
    assert!(err.contains("sub/mounted here\". Unmount it"), "{err}");
    assert!(!plain.exists() && project.join("own.txt").exists());

    let listed = crate::list_trash_items().unwrap();
    let purge = crate::purge_trash_items(&listed).unwrap_err();
    assert!(purge.contains("Unmount it first"), "{purge}");
    let empty = crate::empty_trash(|_| {}).unwrap_err();
    assert!(empty.contains("Unmount it first"), "{empty}");
    assert!(info.exists());
    assert_eq!(
        std::fs::read_to_string(kept.join("precious.txt")).unwrap(),
        "keep"
    );
}

/// A search lists a folder and an item in it: the item was reported as not deleted.
#[test]
fn a_selected_item_deleted_with_its_folder_is_no_failure() {
    let root = std::env::temp_dir().join(format!("fm-delete-child-{}", std::process::id()));
    let folder = root.join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    let child = folder.join("child");
    std::fs::write(&child, b"x").unwrap();
    let missing = root.join("missing");

    let both = delete_permanently_batch(&[folder.clone(), child.clone()], |_| {});
    let gone_before = delete_permanently_batch(std::slice::from_ref(&missing), |_| {});
    let left = folder.exists();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(both, Ok(()));
    assert!(gone_before.unwrap_err().starts_with("Deleted 0 of 1 item"));
    assert!(!left);
}
