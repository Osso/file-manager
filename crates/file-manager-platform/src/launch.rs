use crate::linux_desktop::split_exec;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Opens a file or folder with the OS default handler (safe to invoke from background threads).
/// `xdg-open` runs the chosen app and may exit long after; when it fails (no app for the type,
/// a missing file), `on_failure` gets the reason.
pub fn open_item(
    path: &Path,
    on_failure: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let name = path.display().to_string();
    let report = move |status: std::process::ExitStatus| {
        on_failure(match status.code() {
            Some(2) => format!("Cannot open \"{name}\": it does not exist"),
            Some(3) => format!("No application is set to open \"{name}\""),
            _ => format!("Opening \"{name}\" failed: xdg-open {status}"),
        });
    };
    spawn_reaped(Command::new("xdg-open").arg(path), report)
        .map_err(|e| format!("Failed to open item: {e}"))
}

/// Starts `cmd` without waiting for it. A thread reaps the child when it exits, so launched
/// helpers such as `xdg-open` do not stay behind as zombie processes; a failed exit goes to
/// stderr.
pub(crate) fn spawn_detached(cmd: &mut Command) -> std::io::Result<()> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    spawn_reaped(cmd, move |status| {
        eprintln!("file-manager: {program} {status}")
    })
}

/// Like [`spawn_detached`]; a failed exit goes to `on_failure`.
fn spawn_reaped(
    cmd: &mut Command,
    on_failure: impl FnOnce(std::process::ExitStatus) + Send + 'static,
) -> std::io::Result<()> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn()?;
    let reaper = std::thread::Builder::new()
        .name("file-manager-reap".to_string())
        .spawn(move || match child.wait() {
            Ok(status) if !status.success() => on_failure(status),
            Ok(_) => {}
            Err(err) => eprintln!(
                "file-manager: failed to wait for {program} ({}): {err}",
                child.id()
            ),
        });
    // The program is running either way, so this is no launch failure: without a reaper it
    // only stays a zombie after it exits.
    if let Err(err) = reaper {
        eprintln!("file-manager: cannot start a thread to wait for a launched program: {err}");
    }
    Ok(())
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

/// Starts `command` (a shell when empty) in the first terminal that launches. `configure` sets
/// the working directory, environment and stdio of the terminal process.
pub fn spawn_in_terminal(
    configured: &str,
    command: &[OsString],
    configure: impl Fn(&mut Command),
) -> Result<(), String> {
    let env_terminal = std::env::var("TERMINAL").unwrap_or_default();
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
        match spawn_detached(&mut cmd) {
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
pub fn open_terminal_here(path: &Path, configured: &str) -> Result<(), String> {
    let dir = terminal_dir(path);
    spawn_in_terminal(configured, &[], |cmd| {
        cmd.current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    })
}

/// Opens `path` in the configured external code editor, a command line such as `code` or
/// `code --new-window`.
pub fn open_in_editor(path: &Path, editor_cmd: &str) -> Result<(), String> {
    let cmd = if editor_cmd.trim().is_empty() {
        "code"
    } else {
        editor_cmd.trim()
    };
    let argv = split_exec(cmd);
    let Some((program, args)) = argv.split_first() else {
        return Err(format!("The editor command \"{cmd}\" names no program."));
    };
    spawn_detached(Command::new(program).args(args).arg(path))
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
        open_in_editor(&file, &format!("{editor} --new-window")).unwrap();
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
        spawn_in_terminal(&fake_terminal, &command, |cmd| {
            cmd.current_dir(&dir);
        })
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !log.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let logged = std::fs::read_to_string(&log).unwrap();
        assert_eq!(logged, format!("{}\n-e\nvim\nnotes.txt\n", dir.display()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
