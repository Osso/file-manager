use crate::linux_desktop::split_exec;
use file_manager_core::count_noun;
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

/// Creates a filesystem hard link at `link_path` pointing to the file `target`. A symlink
/// `target` is followed: the link is to the file it points at (`link(2)` would link the
/// symlink itself, a copy of its relative text that may point nowhere from the new place).
pub fn create_hardlink(target: &Path, link_path: &Path) -> Result<(), String> {
    let target = std::fs::canonicalize(target)
        .map_err(|e| format!("Cannot create a hardlink to \"{}\": {e}", target.display()))?;
    if target.is_dir() {
        return Err("Hardlinks can only be created for files, not folders.".to_string());
    }
    if link_path.exists() || link_path.symlink_metadata().is_ok() {
        return Err(format!(
            "Destination already exists: \"{}\"",
            link_path.display()
        ));
    }
    std::fs::hard_link(&target, link_path).map_err(|e| format!("Failed creating hardlink: {e}"))
}

/// Moves files and folders to the Trash one at a time, so one that cannot go does not stop the
/// rest. The error names every item that stayed.
pub fn move_to_trash(paths: &[PathBuf]) -> Result<(), String> {
    move_to_trash_recorded(paths).1
}

/// Whether the current process can modify the directory containing `item`.
pub(crate) fn check_parent_access(item: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let parent = item
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = std::ffi::CString::new(parent.as_os_str().as_bytes())?;
    // SAFETY: `path` remains a valid NUL-terminated string throughout the call.
    let result = unsafe {
        libc::faccessat(
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::W_OK | libc::X_OK,
            libc::AT_EACCESS,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Moves `paths` to the Trash one at a time, going on past failures. Returns the paths that
/// moved, as the Trash records them (the folder with links resolved), and an error naming
/// every item that did not.
pub fn move_to_trash_recorded(paths: &[PathBuf]) -> (Vec<PathBuf>, Result<(), String>) {
    let mut moved = Vec::new();
    let mut failures = Vec::new();
    for path in paths {
        // trash 5.4 leaves a placeholder on rename failure. Reject read-only folders
        // until it cleans up its own reservations. Permissions may still change later.
        if let Err(err) = check_parent_access(path) {
            failures.push(format!("\"{}\" (parent folder: {err})", path.display()));
            continue;
        }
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
        "Moved {} of {} to Trash. Not moved: {}",
        moved.len(),
        count_noun(paths.len(), "item"),
        failures.join("; ")
    );
    (moved, Err(message))
}

/// Report each removal, including children of a folder that could only be partly deleted.
/// The error counts successful top-level items and names every failure. An item that is or holds
/// a mount point is refused before anything in it goes.
pub fn delete_permanently_batch(
    paths: &[PathBuf],
    mut on_deleted: impl FnMut(&Path),
) -> Result<(), String> {
    let mounts = crate::mount_guard::MountGuard::read()?;
    let mut failures = Vec::new();
    // A search result can list a folder and an item in it: the item may go with its folder.
    let mut remaining: std::collections::HashSet<&Path> =
        paths.iter().map(PathBuf::as_path).collect();
    for path in paths {
        if !remaining.contains(path.as_path()) {
            continue;
        }
        if let Err(err) = mounts.check(path) {
            failures.push(err);
            continue;
        }
        delete_tree(path, &mut failures, &mut |gone| {
            remaining.remove(gone);
            on_deleted(gone);
        });
    }
    let deleted = paths.len() - remaining.len();
    if failures.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Deleted {} of {}. Not deleted: {}",
        deleted,
        count_noun(paths.len(), "item"),
        failures.join("; ")
    ))
}

/// Returns true only when this operation removed `path`. Links are not followed.
fn delete_tree(
    path: &Path,
    failures: &mut Vec<String>,
    on_deleted: &mut impl FnMut(&Path),
) -> bool {
    let removed = match std::fs::symlink_metadata(path) {
        Err(e) => Err(format!("Failed to inspect \"{}\": {e}", path.display())),
        Ok(meta) if meta.is_dir() => {
            if !delete_folder_contents(path, failures, on_deleted) {
                return false;
            }
            std::fs::remove_dir(path)
                .map_err(|e| format!("Failed to delete folder \"{}\": {e}", path.display()))
        }
        Ok(_) => std::fs::remove_file(path)
            .map_err(|e| format!("Failed to delete \"{}\": {e}", path.display())),
    };
    if let Err(err) = removed {
        failures.push(err);
        return false;
    }
    on_deleted(path);
    true
}

/// Deletes every item in the folder `dir`; says whether all of them went.
fn delete_folder_contents(
    dir: &Path,
    failures: &mut Vec<String>,
    on_deleted: &mut impl FnMut(&Path),
) -> bool {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            failures.push(format!("Failed to read \"{}\": {e}", dir.display()));
            return false;
        }
    };
    let mut all_gone = true;
    for entry in entries {
        all_gone &= match entry {
            Ok(entry) => delete_tree(&entry.path(), failures, on_deleted),
            Err(e) => {
                failures.push(format!("Failed to read \"{}\": {e}", dir.display()));
                false
            }
        };
    }
    all_gone
}

#[cfg(test)]
mod tests;
