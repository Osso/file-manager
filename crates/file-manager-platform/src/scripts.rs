//! User custom script discovery (`<config_dir>/scripts/`) and execution engine.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use file_manager_core::{CustomScript, ScriptTarget};

/// Auto-discovers runnable user scripts inside `<config_dir>/scripts/`.
///
/// Any executable file (`mode & 0o111 != 0`) or `.sh`/`.py` file.
pub fn discover_directory_scripts(scripts_dir: &Path) -> Vec<CustomScript> {
    let Ok(entries) = std::fs::read_dir(scripts_dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        if !is_runnable_script_file(&path) {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name)
            .replace(['_', '-'], " ");
        found.push(CustomScript {
            name: stem,
            command: path.to_string_lossy().into_owned(),
            args: Vec::new(),
            extensions: Vec::new(),
            target: ScriptTarget::Any,
            terminal: false,
            confirm: false,
        });
    }
    found.sort_by_key(|a| a.name.to_lowercase());
    found
}

fn is_runnable_script_file(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path)
        && (meta.permissions().mode() & 0o111) != 0
    {
        return true;
    }
    matches!(ext.as_str(), "sh" | "bash" | "zsh" | "py")
}

/// Expands placeholders in `script.args`: `{dir}` and `{first}` anywhere in an argument,
/// `{files}` as a whole argument (one argument per selected path; inside other text it is
/// left as it is). Without `{first}` or `{files}`, appends `selected_paths` as trailing args.
/// Paths are passed as they are, so names that are not UTF-8 reach the script unchanged.
pub fn build_script_args(
    template_args: &[String],
    working_dir: &Path,
    selected_paths: &[PathBuf],
) -> Vec<OsString> {
    let first = selected_paths
        .first()
        .map_or(Path::new(""), PathBuf::as_path);
    let mut out = Vec::new();
    let mut used_selection_placeholder = false;

    for raw in template_args {
        if raw == "{files}" {
            used_selection_placeholder = true;
            out.extend(selected_paths.iter().map(OsString::from));
        } else {
            if raw.contains("{first}") {
                used_selection_placeholder = true;
            }
            out.push(replace_path_placeholders(raw, working_dir, first));
        }
    }

    if !used_selection_placeholder {
        out.extend(selected_paths.iter().map(OsString::from));
    }

    out
}

/// `raw` with each `{dir}` replaced by `dir` and each `{first}` by `first`.
fn replace_path_placeholders(raw: &str, dir: &Path, first: &Path) -> OsString {
    let mut out = OsString::new();
    let mut rest = raw;
    loop {
        let next = [("{dir}", dir), ("{first}", first)]
            .into_iter()
            .filter_map(|(key, value)| rest.find(key).map(|at| (at, key, value)))
            .min_by_key(|(at, _, _)| *at);
        let Some((at, key, value)) = next else {
            out.push(rest);
            return out;
        };
        out.push(&rest[..at]);
        out.push(value);
        rest = &rest[at + key.len()..];
    }
}

/// Spawns a user `CustomScript` against `working_dir` and `selected_paths`.
/// Exposes `FILE_MANAGER_DIR`, `FILE_MANAGER_COUNT`, and `FILE_MANAGER_SELECTED` environment variables.
pub fn run_custom_script(
    script: &CustomScript,
    working_dir: &Path,
    selected_paths: &[PathBuf],
    terminal_command: &str,
) -> Result<(), String> {
    let cmd_str = script.command.trim();
    if cmd_str.is_empty() {
        return Err("Custom script has an empty command.".to_string());
    }

    let resolved_dir = script_working_dir(working_dir);
    let args = build_script_args(&script.args, &resolved_dir, selected_paths);
    let selected_env = selected_paths
        .iter()
        .map(|p| p.as_os_str())
        .collect::<Vec<_>>()
        .join(std::ffi::OsStr::new("\n"));

    let argv = script_argv(cmd_str, &args);
    let configure = |cmd: &mut Command| {
        cmd.current_dir(&resolved_dir)
            .env("FILE_MANAGER_DIR", &resolved_dir)
            .env("FILE_MANAGER_COUNT", selected_paths.len().to_string())
            .env("FILE_MANAGER_SELECTED", &selected_env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    };
    if script.terminal {
        return crate::launch::spawn_in_terminal(terminal_command, &argv, configure);
    }
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    configure(&mut cmd);
    crate::launch::spawn_detached(&mut cmd)
        .map_err(|e| format!("Failed launching script \"{}\": {e}", script.name))
}

/// The folder a script runs in: `working_dir`, else its parent, else the current folder.
fn script_working_dir(working_dir: &Path) -> PathBuf {
    if working_dir.is_dir() {
        working_dir.to_path_buf()
    } else {
        working_dir
            .parent()
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

/// The argv for a script: `.sh` runs under `sh`, `.bash` under `bash`, `.zsh` under `zsh`,
/// `.py` under `python3` (the kinds the scripts folder lists without the executable bit),
/// anything else directly.
fn script_argv(command: &str, args: &[OsString]) -> Vec<OsString> {
    let lower = command.to_ascii_lowercase();
    let interpreter = [
        (".sh", "sh"),
        (".bash", "bash"),
        (".zsh", "zsh"),
        (".py", "python3"),
    ]
    .into_iter()
    .find_map(|(suffix, program)| lower.ends_with(suffix).then_some(program));
    interpreter
        .into_iter()
        .map(OsString::from)
        .chain(std::iter::once(OsString::from(command)))
        .chain(args.iter().cloned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_inside_other_text_is_not_a_placeholder() {
        let dir = PathBuf::from("/tmp/work");
        let files = vec![PathBuf::from("/tmp/work/a.png")];
        let args = build_script_args(&["--in={files}".to_string()], &dir, &files);
        assert_eq!(args, vec!["--in={files}", "/tmp/work/a.png"]);
    }

    #[test]
    fn expands_script_placeholders_and_appends_selection_by_default() {
        let dir = PathBuf::from("/tmp/work");
        let files = vec![
            PathBuf::from("/tmp/work/a.png"),
            PathBuf::from("/tmp/work/b.png"),
        ];

        let default_args = build_script_args(&["-o".to_string(), "4".to_string()], &dir, &files);
        assert_eq!(
            default_args,
            vec!["-o", "4", "/tmp/work/a.png", "/tmp/work/b.png"]
        );

        let explicit_args = build_script_args(
            &[
                "--cwd={dir}".to_string(),
                "--input".to_string(),
                "{first}".to_string(),
            ],
            &dir,
            &files,
        );
        assert_eq!(
            explicit_args,
            vec!["--cwd=/tmp/work", "--input", "/tmp/work/a.png"]
        );

        use std::os::unix::ffi::OsStrExt as _;
        let latin1 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/work/caf\xe9.png"));
        let args = build_script_args(&["--in={first}!".to_string()], &dir, &[latin1]);
        assert_eq!(
            args[0].as_bytes(),
            b"--in=/tmp/work/caf\xe9.png!",
            "a name that is not UTF-8 reaches the script unchanged"
        );
    }

    #[test]
    fn matches_script_targets_and_extensions() {
        let png_only = CustomScript {
            name: "Optimize PNG".to_string(),
            command: "oxipng".to_string(),
            extensions: vec!["png".to_string()],
            target: ScriptTarget::Files,
            ..Default::default()
        };
        assert!(png_only.matches_selection(false, true, false, &["png".to_string()]));
        assert!(!png_only.matches_selection(false, true, false, &["jpg".to_string()]));
        assert!(!png_only.matches_selection(false, false, true, &[]));
        assert!(!png_only.matches_selection(true, false, false, &[]));
    }

    /// Every kind the scripts folder lists without the executable bit runs under its shell.
    #[test]
    fn listed_script_kinds_run_under_their_interpreter() {
        let argv = |command: &str| script_argv(command, &[OsString::from("/a/x")]);
        assert_eq!(argv("/s/t.bash"), ["bash", "/s/t.bash", "/a/x"]);
        assert_eq!(argv("/s/t.zsh"), ["zsh", "/s/t.zsh", "/a/x"]);
        assert_eq!(argv("/s/t.sh"), ["sh", "/s/t.sh", "/a/x"]);
        assert_eq!(argv("/s/t.py"), ["python3", "/s/t.py", "/a/x"]);
        assert_eq!(argv("/s/tool"), ["/s/tool", "/a/x"]);
    }
}
