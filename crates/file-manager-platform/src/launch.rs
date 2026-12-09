use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Opens a file or folder with the OS default handler (safe to invoke from background threads).
pub fn open_item(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open item: {e}"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open item: {e}"))
    }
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

/// Normalizes a filesystem directory path for passing to external Windows terminals (`wt.exe`,
/// `pwsh.exe`, `powershell.exe`): strips extended `\\?\` prefixes and trims redundant trailing
/// separators from non-root paths while preserving drive roots (`C:\`).
pub fn normalize_terminal_dir(path: &Path) -> PathBuf {
    let base = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let raw = base.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    let bytes = stripped.as_bytes();
    if bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return PathBuf::from(format!("{}:\\", bytes[0] as char));
    }
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return PathBuf::from(format!("{}:\\", bytes[0] as char));
    }
    let trimmed = stripped.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        base.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

/// Formats `-d "<dir>"` for Windows Terminal (`wt.exe`), safely escaping drive roots (`X:\`) so
/// `CommandLineToArgvW` never treats `\"` as an escaped quote.
pub fn format_wt_dir_args(dir: &Path) -> String {
    let raw = dir.to_string_lossy();
    let escaped = if raw.ends_with('\\') {
        format!("{raw}\\")
    } else {
        raw.into_owned()
    };
    format!("-d \"{}\"", escaped.replace('"', "\\\""))
}

/// Launches `file` via the desktop `explorer.exe` shell (`IShellDispatch2::ShellExecute`) so child
/// processes run under the normal non-elevated desktop user token and user environment even when
/// File Manager itself was launched elevated.
pub fn spawn_as_desktop_user(file: &str, args: &str, working_dir: &Path) -> Result<(), String> {
    let _ = (file, args, working_dir);
    Err("Desktop shell launch is only supported on Windows.".to_string())
}

/// Opens a native terminal in `path` (or its parent directory if `path` is a file).
/// Always spawns as the normal desktop user even if File Manager is running elevated.
pub fn open_terminal_here(path: &Path, preferred_cmd: &str) -> Result<(), String> {
    let dir = normalize_terminal_dir(path);

    let preferred = preferred_cmd.trim();
    let env_term = std::env::var("TERMINAL").ok();
    let mut candidates: Vec<String> = Vec::new();
    if !preferred.is_empty()
        && !preferred.eq_ignore_ascii_case("wt.exe")
        && !preferred.eq_ignore_ascii_case("wt")
    {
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
                cmd.arg("start").arg("--cwd").arg(&dir);
            }
            "konsole" => {
                cmd.arg("--workdir").arg(&dir);
            }
            "alacritty" | "kitty" | "ghostty" | "foot" | "gnome-terminal" | "xfce4-terminal"
            | "tilix" => {
                cmd.arg("--working-directory").arg(&dir);
            }
            _ => {
                cmd.current_dir(&dir);
            }
        }
        cmd.current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if cmd.spawn().is_ok() {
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

    Command::new(cmd)
        .arg(path)
        .spawn()
        .map(|_| ())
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

/// Moves one or more files/folders to the OS Recycle Bin / Trash.
///
/// On Windows, if the standard non-elevated deletion fails with `Access is denied` (e.g. inside
/// `C:\Program Files`), automatically retries remaining items via an elevated `IFileOperation`
/// triggering a single native Windows UAC prompt.
pub fn move_to_trash(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    match trash::delete_all(paths) {
        Ok(()) => Ok(()),
        Err(err) => {
            let err_str = err.to_string();
            if !crate::is_elevated() && crate::is_access_denied_message(&err_str) {
                let remaining: Vec<PathBuf> = paths
                    .iter()
                    .filter(|p| p.symlink_metadata().is_ok())
                    .cloned()
                    .collect();
                if remaining.is_empty() {
                    return Ok(());
                }
                return crate::elevated_delete_paths(&remaining, true)
                    .map_err(crate::ElevatedOpError::into_message);
            }
            Err(format!("Failed to move items to Recycle Bin: {err_str}"))
        }
    }
}

enum DeleteRawError {
    PermissionDenied(String),
    Other(String),
}

/// Permanently removes a single file, symlink, or directory iteratively without following symlinks,
/// falling back to an elevated Windows UAC `IFileOperation` on `Access is denied`.
pub fn delete_permanently(path: &Path) -> Result<(), String> {
    delete_permanently_batch(std::slice::from_ref(&path.to_path_buf()))
}

/// Permanently removes a batch of local paths, consolidating any `Access is denied` items into a
/// single elevated Windows UAC `IFileOperation` prompt.
pub fn delete_permanently_batch(paths: &[PathBuf]) -> Result<(), String> {
    let mut denied_paths: Vec<PathBuf> = Vec::new();
    let mut first_denied_msg: Option<String> = None;
    let mut first_other_err: Option<String> = None;

    for path in paths {
        match delete_permanently_local_raw(path) {
            Ok(()) => {}
            Err(DeleteRawError::PermissionDenied(msg)) => {
                if first_denied_msg.is_none() {
                    first_denied_msg = Some(msg);
                }
                denied_paths.push(path.clone());
            }
            Err(DeleteRawError::Other(msg)) => {
                if first_other_err.is_none() {
                    first_other_err = Some(msg);
                }
            }
        }
    }

    if !denied_paths.is_empty() {
        if !crate::is_elevated() {
            let remaining: Vec<PathBuf> = denied_paths
                .into_iter()
                .filter(|p| p.symlink_metadata().is_ok())
                .collect();
            if !remaining.is_empty() {
                crate::elevated_delete_paths(&remaining, false)
                    .map_err(crate::ElevatedOpError::into_message)?;
            }
        } else if let Some(msg) = first_denied_msg {
            return Err(msg);
        }
    }

    match first_other_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn delete_permanently_local_raw(path: &Path) -> Result<(), DeleteRawError> {
    let mut stack: Vec<(PathBuf, bool)> = vec![(path.to_path_buf(), false)];
    while let Some((cur, ready)) = stack.pop() {
        if ready {
            remove_dir_readonly(&cur)?;
            continue;
        }
        let meta = std::fs::symlink_metadata(&cur).map_err(|e| {
            classify_io_delete_err(format!("Failed to inspect \"{}\": {e}", cur.display()), &e)
        })?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            if let Err(file_err) = std::fs::remove_file(&cur)
                && remove_dir_readonly(&cur).is_err()
            {
                return Err(classify_io_delete_err(
                    format!("Failed to delete \"{}\": {file_err}", cur.display()),
                    &file_err,
                ));
            }
        } else if ft.is_dir() {
            stack.push((cur.clone(), true));
            for entry in std::fs::read_dir(&cur).map_err(|e| {
                classify_io_delete_err(format!("Failed to read \"{}\": {e}", cur.display()), &e)
            })? {
                let entry = entry.map_err(|e| {
                    classify_io_delete_err(format!("Failed enumerating directory: {e}"), &e)
                })?;
                stack.push((entry.path(), false));
            }
        } else {
            remove_file_readonly(&cur)?;
        }
    }
    Ok(())
}

fn classify_io_delete_err(msg: String, err: &std::io::Error) -> DeleteRawError {
    if err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5) {
        DeleteRawError::PermissionDenied(msg)
    } else {
        DeleteRawError::Other(msg)
    }
}

fn clear_readonly(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

fn remove_file_readonly(path: &Path) -> Result<(), DeleteRawError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            clear_readonly(path);
            std::fs::remove_file(path).map_err(|err| {
                classify_io_delete_err(
                    format!("Failed to delete \"{}\": {err}", path.display()),
                    &err,
                )
            })
        }
        Err(e) => Err(classify_io_delete_err(
            format!("Failed to delete \"{}\": {e}", path.display()),
            &e,
        )),
    }
}

fn remove_dir_readonly(path: &Path) -> Result<(), DeleteRawError> {
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            clear_readonly(path);
            std::fs::remove_dir(path).map_err(|err| {
                classify_io_delete_err(
                    format!("Failed to delete folder \"{}\": {err}", path.display()),
                    &err,
                )
            })
        }
        Err(e) => Err(classify_io_delete_err(
            format!("Failed to delete folder \"{}\": {e}", path.display()),
            &e,
        )),
    }
}

/// Launches an executable with Windows UAC elevation via `ShellExecuteW("runas")` (no PowerShell).
pub fn launch_executable_elevated(
    exe: &Path,
    args_line: &str,
    working_dir: Option<&Path>,
) -> Result<(), String> {
    let _ = (exe, args_line, working_dir);
    Err("Elevated executable launch is only supported on Windows.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_terminal_dir_and_wt_quotes() {
        assert_eq!(
            normalize_terminal_dir(Path::new(r"\\?\Z:\NonExistent\Project\")),
            PathBuf::from(r"Z:\NonExistent\Project")
        );
        assert_eq!(
            normalize_terminal_dir(Path::new(r"\\?\C:\")),
            PathBuf::from(r"C:\")
        );
        let temp_file =
            std::env::temp_dir().join(format!("file_manager_term_test_{}.txt", std::process::id()));
        let _ = std::fs::write(&temp_file, b"ok");
        assert_eq!(
            normalize_terminal_dir(&temp_file),
            normalize_terminal_dir(&std::env::temp_dir())
        );
        let _ = std::fs::remove_file(&temp_file);
        assert_eq!(format_wt_dir_args(Path::new(r"X:\")), r#"-d "X:\\""#);
        assert_eq!(
            format_wt_dir_args(Path::new(r"C:\Users\My Folder")),
            r#"-d "C:\Users\My Folder""#
        );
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
}
