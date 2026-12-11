use crate::linux_desktop::split_exec;
use std::ffi::OsString;
use std::io::Read;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Reports a launched program that exited with an error: the display name for the toast, the
/// exit status (code, or the signal that ended it) and the last non-empty line of its stderr.
/// A program that keeps running reports nothing.
pub type ExitFailure = (String, ExitStatus, Option<String>);

/// Opens a file or folder with the OS default handler (safe to invoke from background threads).
/// `xdg-open` runs the chosen app and may exit long after; when it fails (no app for the type,
/// a missing file), `on_failure` gets the reason.
pub fn open_item(
    path: &Path,
    on_failure: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let name = path.display().to_string();
    let report = move |status: ExitStatus, _line: Option<String>| {
        on_failure(match status.code() {
            Some(2) => format!("Cannot open \"{name}\": it does not exist"),
            Some(3) => format!("No application is set to open \"{name}\""),
            _ => format!("Opening \"{name}\" failed: xdg-open {status}"),
        });
    };
    spawn_reaped(Command::new("xdg-open").arg(path), report)
        .map_err(|e| format!("Failed to open item: {e}"))
}

/// Starts `cmd` without waiting for it. stdio set by the caller is overridden: stdin and
/// stdout go to null and stderr goes to a small helper process (see
/// [`spawn_stderr_helper`]), whose stdout a reader thread drains, keeping only its last
/// non-empty line (a few KiB at most), so a failed exit can be named. `on_failure`
/// receives the exit status and that line; it is never called for a program still running
/// or one that exits 0. Another thread waits for the child and for the helper, so neither
/// stays behind as a zombie.
pub(crate) fn spawn_reaped(
    cmd: &mut Command,
    on_failure: impl FnOnce(ExitStatus, Option<String>) + Send + 'static,
) -> std::io::Result<()> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut helper = spawn_stderr_helper()?;
    let helper_stdin = helper
        .stdin
        .take()
        .expect("the helper's stdin was just piped");
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(helper_stdin))
        .spawn();
    let child = match child {
        Ok(child) => child,
        Err(err) => {
            stop_and_reap_stderr_helper(helper);
            return Err(err);
        }
    };
    let helper_stdout = helper
        .stdout
        .take()
        .expect("the helper's stdout was just piped");
    let stderr = spawn_stderr_reader(helper_stdout);
    let reaper = std::thread::Builder::new()
        .name("file-manager-reap".to_string())
        .spawn(move || reap_and_report(child, helper, stderr, program, on_failure));
    // The program is running either way, so this is no launch failure: without a reaper it
    // only stays a zombie after it exits.
    if let Err(err) = reaper {
        eprintln!("file-manager: cannot start a thread to wait for a launched program: {err}");
    }
    Ok(())
}

/// The helper that reads a launched program's stderr: `tail -c 4096` forwards only the
/// last `STDERR_LINE_CAP` bytes, and only once its input reaches end-of-file. That timing
/// is the point: when the file manager quits, the read end of the helper's stdout pipe
/// closes, but the helper is still draining its stdin, so the program's next stderr write
/// succeeds instead of raising SIGPIPE. A streaming forwarder (`tee`, `cat`) would write
/// to its dead stdout on the program's next line and die then, closing the program's
/// stderr early. The helper exits when the program (and any descendant still holding
/// stderr) closes it, so a failure after the file manager is gone leaves no reader
/// behind. `tail` is coreutils, present on every Linux desktop this app targets.
fn spawn_stderr_helper() -> std::io::Result<Child> {
    Command::new("tail")
        .args(["-c", &STDERR_LINE_CAP.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// Stops a stderr helper whose program never started (its stdin may never reach
/// end-of-file, so waiting for it could hang), then reaps it.
fn stop_and_reap_stderr_helper(mut helper: Child) {
    if let Err(err) = helper.kill() {
        eprintln!(
            "file-manager: cannot stop the stderr helper ({}): {err}",
            helper.id()
        );
    }
    reap_stderr_helper(helper);
}

/// Waits for the stderr helper, naming it if the wait itself fails. The helper ends at
/// end-of-file on its stdin; an error here is this process's problem to report.
fn reap_stderr_helper(mut helper: Child) {
    if let Err(err) = helper.wait() {
        eprintln!(
            "file-manager: failed to wait for the stderr helper ({}): {err}",
            helper.id()
        );
    }
}

/// Waits for `child`; a non-zero exit (or a signal) is reported with the last stderr line
/// the reader kept. A descendant that inherited the child's stderr can keep the pipe open
/// long after the child exits, so the wait for the reader to finish is bounded: the exit
/// is still reported, with the last line seen so far. The helper is waited for on a
/// separate thread, so reaping it never delays the report.
fn reap_and_report(
    mut child: Child,
    helper: Child,
    stderr: StderrCapture,
    program: String,
    on_failure: impl FnOnce(ExitStatus, Option<String>) + Send + 'static,
) {
    let helper_id = helper.id();
    if let Err(err) = std::thread::Builder::new()
        .name("file-manager-stderr.helper".to_string())
        .spawn(move || reap_stderr_helper(helper))
    {
        eprintln!(
            "file-manager: cannot start a thread to reap the stderr helper ({helper_id}): {err}"
        );
    }
    match child.wait() {
        Ok(status) if !status.success() => {
            // Wait briefly for the reader to see the pipe close, so the last line is in
            // the slot; a grandchild holding the pipe open only delays this, never the
            // report itself.
            let _ = stderr.done.recv_timeout(Duration::from_millis(250));
            let line = stderr
                .slot
                .lock()
                .expect("the stderr slot is only written by its reader thread")
                .clone();
            on_failure(status, line);
        }
        Ok(_) => {}
        Err(err) => eprintln!(
            "file-manager: failed to wait for {program} ({}): {err}",
            child.id()
        ),
    }
}

/// What a child's stderr reader has seen: its last non-empty line so far, and a signal
/// when its pipe has closed.
struct StderrCapture {
    slot: Arc<Mutex<Option<String>>>,
    done: mpsc::Receiver<()>,
}

/// Drains a child's stderr, storing each completed non-empty line in the shared slot and
/// signalling `done` when the pipe closes. Only the last line is kept, and only up to
/// `STDERR_LINE_CAP` bytes of it, so a chatty app cannot grow memory without bound — and
/// the pipe is always drained, so the app cannot block on a full one.
fn spawn_stderr_reader<R: Read + Send + 'static>(mut reader: R) -> StderrCapture {
    let slot = Arc::new(Mutex::new(None));
    let (done_tx, done_rx) = mpsc::channel();
    let shared = Arc::clone(&slot);
    let spawned = std::thread::Builder::new()
        .name("file-manager-stderr".to_string())
        .spawn(move || {
            drain_stderr(&mut reader, &shared);
            let _ = done_tx.send(());
        });
    if let Err(err) = spawned {
        eprintln!("file-manager: cannot start a thread to read a launched program's stderr: {err}");
    }
    StderrCapture {
        slot,
        done: done_rx,
    }
}

/// How much of one stderr line a toast keeps at most, in bytes.
const STDERR_LINE_CAP: usize = 4096;

/// Reads `reader` to its end, storing each completed non-empty line in `slot`.
fn drain_stderr<R: Read>(reader: &mut R, slot: &Mutex<Option<String>>) {
    let mut current: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => absorb_stderr(&chunk[..n], slot, &mut current),
            Err(_) => break,
        }
    }
    store_line(slot, &mut current);
}

/// Takes one read chunk into the line being built, storing each completed line.
fn absorb_stderr(data: &[u8], slot: &Mutex<Option<String>>, current: &mut Vec<u8>) {
    let mut start = 0;
    for (i, &byte) in data.iter().enumerate() {
        if byte == b'\n' {
            push_capped(current, &data[start..i]);
            store_line(slot, current);
            start = i + 1;
        }
    }
    push_capped(current, &data[start..]);
}

/// Appends `part` to `line`, keeping at most `STDERR_LINE_CAP` bytes of it.
fn push_capped(line: &mut Vec<u8>, part: &[u8]) {
    let room = STDERR_LINE_CAP.saturating_sub(line.len());
    line.extend_from_slice(&part[..room.min(part.len())]);
}

/// Stores `line` in `slot` when it is not empty (a trailing '\r' goes with the newline),
/// and clears it either way.
fn store_line(slot: &Mutex<Option<String>>, line: &mut Vec<u8>) {
    while line.last() == Some(&b'\r') {
        line.pop();
    }
    if !line.is_empty() {
        let text = String::from_utf8_lossy(line).into_owned();
        *slot
            .lock()
            .expect("the stderr slot is only written by its reader thread") = Some(text);
    }
    line.clear();
}

/// Names a failed exit for a toast: the app, its exit code (or the signal that ended it), and
/// the last non-empty stderr line when there is one.
pub(crate) fn exit_failure_message((app, status, line): ExitFailure) -> String {
    let ended = match status.code() {
        Some(code) => format!("exited with code {code}"),
        None => match status.signal() {
            Some(signal) => format!(
                "was killed by signal {signal}{}",
                signal_name(signal)
                    .map(|name| format!(" ({name})"))
                    .unwrap_or_default()
            ),
            None => format!("ended with {status}"),
        },
    };
    match line.filter(|line| !line.trim().is_empty()) {
        Some(line) => format!("\"{app}\" {ended}. {line}"),
        None => format!("\"{app}\" {ended}."),
    }
}

/// The customary name of a signal, for a toast.
fn signal_name(signal: i32) -> Option<&'static str> {
    Some(match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        6 => "SIGABRT",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        15 => "SIGTERM",
        _ => return None,
    })
}

/// The directory a terminal opens in: `path` itself, or its parent when `path` is a file.
fn terminal_dir(path: &Path) -> &Path {
    if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    }
}

/// Terminals to try, in order: Settings `terminal_command`, `$TERMINAL`, `xdg-terminal-exec`.
fn terminal_candidates(configured: &str, env_terminal: &str) -> Vec<String> {
    [configured, env_terminal, XDG_TERMINAL_EXEC]
        .into_iter()
        .map(str::trim)
        .filter(|term| !term.is_empty())
        .map(String::from)
        .collect()
}

const XDG_TERMINAL_EXEC: &str = "xdg-terminal-exec";

/// The argv that starts `terminal` (a command line, e.g. `kitty --single-instance`) running
/// `command` (a shell when `command` is empty). `xdg-terminal-exec` takes the command directly;
/// other terminals take it after `-e`.
fn terminal_argv(terminal: &str, command: &[OsString]) -> Vec<OsString> {
    let mut argv: Vec<OsString> = split_exec(terminal)
        .into_iter()
        .map(OsString::from)
        .collect();
    if !command.is_empty() {
        let program = argv.first().map(Path::new).and_then(Path::file_name);
        if program != Some(XDG_TERMINAL_EXEC.as_ref()) {
            argv.push("-e".into());
        }
        argv.extend_from_slice(command);
    }
    argv
}

/// Starts `command` (a shell when empty) in the first terminal that launches. `configure`
/// sets the working directory and environment of the terminal process (its stdio is set by
/// [`spawn_reaped`]: stderr is captured, never inherited). When the terminal process exits
/// with an error, `on_failure` gets the toast text naming the program in `label` — the app
/// run inside the terminal, or the terminal itself for a plain shell.
pub fn spawn_in_terminal(
    configured: &str,
    command: &[OsString],
    label: &str,
    on_failure: impl FnOnce(String) + Send + 'static,
    configure: impl Fn(&mut Command),
) -> Result<(), String> {
    let env_terminal = std::env::var("TERMINAL").unwrap_or_default();
    let label = label.to_string();
    // Can be spent only once: the first terminal that starts takes it.
    let report = Arc::new(Mutex::new(Some(on_failure)));
    let mut failures = Vec::new();
    for terminal in terminal_candidates(configured, &env_terminal) {
        let argv = terminal_argv(&terminal, command);
        let Some(program) = argv.first() else {
            failures.push(format!("{terminal}: no program"));
            continue;
        };
        let mut cmd = Command::new(program);
        cmd.args(&argv[1..]);
        configure(&mut cmd);
        let sink = Arc::clone(&report);
        let name = label.clone();
        let spend = move |status: ExitStatus, line: Option<String>| {
            let callback = sink
                .lock()
                .expect("the exit reporter is only spent by a reaper thread")
                .take();
            if let Some(callback) = callback {
                callback(exit_failure_message((name, status, line)));
            }
        };
        match spawn_reaped(&mut cmd, spend) {
            Ok(()) => return Ok(()),
            Err(err) => failures.push(format!("{terminal}: {err}")),
        }
    }
    Err(format!(
        "No terminal could start ({}). Set terminal_command in Settings or $TERMINAL.",
        failures.join("; ")
    ))
}

/// Opens a terminal in `path` (or its parent directory if `path` is a file).
pub fn open_terminal_here(
    path: &Path,
    configured: &str,
    on_failure: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let dir = terminal_dir(path);
    spawn_in_terminal(configured, &[], "terminal", on_failure, |cmd| {
        cmd.current_dir(dir);
    })
}

/// Opens `path` in the configured external code editor, a command line such as `code` or
/// `code --new-window`.
pub fn open_in_editor(
    path: &Path,
    editor_cmd: &str,
    on_failure: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let cmd = if editor_cmd.trim().is_empty() {
        "code"
    } else {
        editor_cmd.trim()
    };
    let argv = split_exec(cmd);
    let Some((program, args)) = argv.split_first() else {
        return Err(format!("The editor command \"{cmd}\" names no program."));
    };
    let name = program.clone();
    spawn_reaped(
        Command::new(program).args(args).arg(path),
        move |status, line| on_failure(exit_failure_message((name, status, line))),
    )
    .map_err(|e| format!("Failed to launch editor \"{cmd}\": {e}"))
}

/// Creates a filesystem symbolic link at `link_path` pointing to `target`.
pub fn create_symlink(target: &Path, link_path: &Path) -> Result<(), String> {
    if link_path.exists() || link_path.symlink_metadata().is_ok() {
        return Err(format!(
            "Destination already exists: \"{}\"",
            link_path.display()
        ));
    }
    std::os::unix::fs::symlink(target, link_path)
        .map_err(|e| format!("Failed creating symlink: {e}"))
}

/// Creates a filesystem hard link at `link_path` pointing to the file `target`.
pub fn create_hardlink(target: &Path, link_path: &Path) -> Result<(), String> {
    if target.is_dir() {
        return Err("Hardlinks can only be created for files, not folders.".to_string());
    }
    if link_path.exists() || link_path.symlink_metadata().is_ok() {
        return Err(format!(
            "Destination already exists: \"{}\"",
            link_path.display()
        ));
    }
    std::fs::hard_link(target, link_path).map_err(|e| format!("Failed creating hardlink: {e}"))
}

/// Moves files and folders to the Trash one at a time, so one that cannot go does not stop the
/// rest. The error names every item that stayed.
pub fn move_to_trash(paths: &[PathBuf]) -> Result<(), String> {
    move_to_trash_recorded(paths).1
}

/// Moves `paths` to the Trash one at a time, going on past failures. Returns the paths that
/// moved, as the Trash records them (the folder with links resolved), and an error naming
/// every item that did not.
pub fn move_to_trash_recorded(paths: &[PathBuf]) -> (Vec<PathBuf>, Result<(), String>) {
    let mut moved = Vec::new();
    let mut failures = Vec::new();
    for path in paths {
        // The Trash records the canonical folder; a restore must name the item the same way.
        let recorded = path
            .parent()
            .zip(path.file_name())
            .and_then(|(parent, name)| Some(parent.canonicalize().ok()?.join(name)));
        match trash::delete(path) {
            Ok(()) => moved.push(recorded.unwrap_or_else(|| path.clone())),
            Err(err) => failures.push(format!(
                "\"{}\" ({})",
                path.display(),
                crate::trash_bin::describe_trash_error(&err)
            )),
        }
    }
    if failures.is_empty() {
        return (moved, Ok(()));
    }
    let message = format!(
        "Moved {} of {} item(s) to Trash. Not moved: {}",
        moved.len(),
        paths.len(),
        failures.join("; ")
    );
    (moved, Err(message))
}

/// Permanently removes a batch of local paths, going on past failures. The error counts what
/// was deleted and names every item that was not.
pub fn delete_permanently_batch(paths: &[PathBuf]) -> Result<(), String> {
    let failures: Vec<String> = paths
        .iter()
        .filter_map(|path| delete_permanently_local(path).err())
        .collect();
    if failures.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Deleted {} of {} item(s). Not deleted: {}",
        paths.len() - failures.len(),
        paths.len(),
        failures.join("; ")
    ))
}

fn delete_permanently_local(path: &Path) -> Result<(), String> {
    let mut stack: Vec<(PathBuf, bool)> = vec![(path.to_path_buf(), false)];
    while let Some((cur, ready)) = stack.pop() {
        if ready {
            std::fs::remove_dir(&cur)
                .map_err(|e| format!("Failed to delete folder \"{}\": {e}", cur.display()))?;
            continue;
        }
        let meta = std::fs::symlink_metadata(&cur)
            .map_err(|e| format!("Failed to inspect \"{}\": {e}", cur.display()))?;
        if meta.is_dir() {
            stack.push((cur.clone(), true));
            let entries = std::fs::read_dir(&cur)
                .map_err(|e| format!("Failed to read \"{}\": {e}", cur.display()))?;
            for entry in entries {
                let entry =
                    entry.map_err(|e| format!("Failed to read \"{}\": {e}", cur.display()))?;
                stack.push((entry.path(), false));
            }
        } else {
            std::fs::remove_file(&cur)
                .map_err(|e| format!("Failed to delete \"{}\": {e}", cur.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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

        let result = delete_permanently_batch(&[
            locked1.join("in.txt"),
            root.join("a.txt"),
            locked2.join("in.txt"),
        ]);
        let a_left = root.join("a.txt").exists();
        for locked in [&locked1, &locked2] {
            std::fs::set_permissions(locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::remove_dir_all(&root).unwrap();

        let err = result.unwrap_err();
        assert!(
            err.starts_with("Deleted 1 of 3 item(s). Not deleted: "),
            "{err}"
        );
        assert!(
            err.contains("locked1/in.txt") && err.contains("locked2/in.txt"),
            "{err}"
        );
        assert!(!a_left);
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
        let dir =
            std::env::temp_dir().join(format!("file-manager-link-test-{}", std::process::id()));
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
}
