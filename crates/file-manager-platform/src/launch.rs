use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Opens a file or folder with the OS default handler (safe to invoke from background threads).
pub fn open_item(path: &Path) -> Result<(), String> {
    spawn_detached(Command::new("xdg-open").arg(path))
        .map_err(|e| format!("Failed to open item: {e}"))
}

/// Starts `cmd` without waiting for it. A thread reaps the child when it exits, so launched
/// helpers such as `xdg-open` do not stay behind as zombie processes.
pub(crate) fn spawn_detached(cmd: &mut Command) -> std::io::Result<()> {
    let mut child = cmd.spawn()?;
    std::thread::Builder::new()
        .name("file-manager-reap".to_string())
        .spawn(move || {
            if let Err(err) = child.wait() {
                eprintln!("Failed to wait for launched process {}: {err}", child.id());
            }
        })
        .expect("failed to spawn file-manager-reap thread");
    Ok(())
}

/// Reveals `path` in the desktop's file manager (`org.freedesktop.FileManager1.ShowItems`),
/// falling back to opening the containing folder.
pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    if path.is_file() {
        let uri = format!("file://{}", path.to_string_lossy());
        let dbus_ok = Command::new("dbus-send")
            .args([
                "--session",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
                &format!("array:string:{uri}"),
                "string:",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if dbus_ok {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            return open_item(parent);
        }
    }
    open_item(path)
}

/// The directory a terminal opens in: `path` itself, or its parent when `path` is a file.
fn terminal_dir(path: &Path) -> &Path {
    if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    }
}

/// Opens a native terminal in `path` (or its parent directory if `path` is a file).
pub fn open_terminal_here(path: &Path, preferred_cmd: &str) -> Result<(), String> {
    let dir = terminal_dir(path);

    let preferred = preferred_cmd.trim();
    let env_term = std::env::var("TERMINAL").ok();
    let mut candidates: Vec<String> = Vec::new();
    if !preferred.is_empty() {
        candidates.push(preferred.to_string());
    }
    if let Some(term) = env_term.filter(|s| !s.trim().is_empty()) {
        candidates.push(term.trim().to_string());
    }
    for fallback in [
        "xdg-terminal-exec",
        "ghostty",
        "kitty",
        "alacritty",
        "wezterm",
        "konsole",
        "gnome-terminal",
        "xfce4-terminal",
        "foot",
        "tilix",
        "x-terminal-emulator",
        "xterm",
    ] {
        candidates.push(fallback.to_string());
    }

    for bin in candidates {
        let mut cmd = Command::new(&bin);
        match bin.as_str() {
            "wezterm" => {
                cmd.arg("start").arg("--cwd").arg(dir);
            }
            "konsole" => {
                cmd.arg("--workdir").arg(dir);
            }
            "alacritty" | "kitty" | "ghostty" | "foot" | "gnome-terminal" | "xfce4-terminal"
            | "tilix" => {
                cmd.arg("--working-directory").arg(dir);
            }
            _ => {
                cmd.current_dir(dir);
            }
        }
        cmd.current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if spawn_detached(&mut cmd).is_ok() {
            return Ok(());
        }
    }
    Err("No supported Linux terminal emulator found in PATH (set $TERMINAL or configure one in Settings).".to_string())
}

/// Opens `path` in the configured external code editor (e.g. `code`).
pub fn open_in_editor(path: &Path, editor_cmd: &str) -> Result<(), String> {
    let cmd = if editor_cmd.trim().is_empty() {
        "code"
    } else {
        editor_cmd.trim()
    };

    spawn_detached(Command::new(cmd).arg(path))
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

/// Moves one or more files/folders to the Trash.
pub fn move_to_trash(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    trash::delete_all(paths).map_err(|err| format!("Failed to move items to Trash: {err}"))
}

/// Permanently removes a batch of local paths, continuing past failures and returning the first
/// error.
pub fn delete_permanently_batch(paths: &[PathBuf]) -> Result<(), String> {
    let mut first_err = None;
    for path in paths {
        if let Err(err) = delete_permanently_local(path) {
            first_err.get_or_insert(err);
        }
    }
    first_err.map_or(Ok(()), Err)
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
                let entry = entry.map_err(|e| format!("Failed enumerating directory: {e}"))?;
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
}
