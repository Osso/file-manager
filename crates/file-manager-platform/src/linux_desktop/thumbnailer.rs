//! Pictures of 3D model files, made by the thumbnailer programs other packages install
//! (`thumbnailers/*.thumbnailer` in the XDG data folders, e.g. F3D's).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::mime_cache::mime_data_dirs;
use super::thumbnail_cache::{CacheEntry, save_rendered_thumbnail};
use super::{file_uri, key_file_entries, mime_type_for_path, split_exec};

/// The edge length asked for: the `large` cache size, which Grid and the previews both use.
const RENDER_PX: u32 = 256;

/// A 100 MB model takes one to two seconds; a program still running after this hangs.
const RENDER_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether a picture of `path` must first be made by a thumbnailer program, which can take
/// seconds: a 3D model without a current picture in the cache.
pub(crate) fn needs_thumbnailer(path: &Path, size_px: i32) -> bool {
    is_model(&mime_type_for_path(path))
        && CacheEntry::of(path)
            .and_then(|entry| entry.find(size_px))
            .is_none()
}

/// Only 3D models: File Manager draws the other types it shows itself, and TIFF, AVIF and HEIC
/// keep their icons although thumbnailers for them exist.
fn is_model(mime: &str) -> bool {
    mime.starts_with("model/")
}

/// The picture an installed thumbnailer makes of the 3D model `path`, saved in the shared
/// thumbnail cache; `None` for another type, or when no thumbnailer can draw it.
pub(super) fn render_model_thumbnail(path: &Path) -> Option<image::DynamicImage> {
    let mime = mime_type_for_path(path);
    // A program that opens a FIFO named like a model would wait for a writer.
    if !is_model(&mime) || !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let entry = CacheEntry::of(path);
    let image = thumbnailer_commands(&mime_data_dirs(), &mime)
        .iter()
        .find_map(|exec| match run_thumbnailer(exec, path, RENDER_TIMEOUT) {
            Ok(image) => Some(image),
            Err(e) => {
                eprintln!("file-manager: no picture of {}: {e}", path.display());
                None
            }
        })?;
    if let Some(entry) = &entry {
        save_rendered_thumbnail(entry, path, &image);
    }
    Some(image)
}

/// The `Exec` lines of the thumbnailers in `data_dirs` that list `mime`, by file name. A file in
/// an earlier folder hides one of the same name further on, as for `.desktop` files.
fn thumbnailer_commands(data_dirs: &[PathBuf], mime: &str) -> Vec<String> {
    let mut files = BTreeMap::new();
    for dir in data_dirs {
        let Ok(entries) = std::fs::read_dir(dir.join("thumbnailers")) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().is_some_and(|ext| ext == "thumbnailer")
                && let Some(name) = path.file_name()
            {
                files.entry(name.to_owned()).or_insert(path);
            }
        }
    }
    files
        .values()
        .filter_map(|file| match std::fs::read_to_string(file) {
            Ok(raw) => exec_for_type(&raw, mime),
            Err(e) => {
                eprintln!("file-manager: skipping {}: {e}", file.display());
                None
            }
        })
        .collect()
}

/// The `Exec` line of the `.thumbnailer` file text `raw` when its `MimeType` lists `mime`.
fn exec_for_type(raw: &str, mime: &str) -> Option<String> {
    let value = |wanted: &str| {
        key_file_entries(raw)
            .find(|&(section, key, _)| section == "[Thumbnailer Entry]" && key.trim() == wanted)
            .map(|(_, _, value)| value.trim())
    };
    value("MimeType")?
        .split(';')
        .any(|listed| listed.trim() == mime)
        .then(|| value("Exec").map(str::to_owned))?
}

/// Runs the thumbnailer command line `exec` for `path` and reads the picture it writes.
fn run_thumbnailer(
    exec: &str,
    path: &Path,
    timeout: Duration,
) -> Result<image::DynamicImage, String> {
    let dir = create_private_dir().map_err(|e| format!("cannot create a folder for it: {e}"))?;
    let output = dir.join("thumbnail.png");
    let argv = expand_exec(exec, path, &output);
    let result = run_to_end(&argv, timeout).and_then(|status| {
        if !status.success() {
            return Err(format!("`{exec}` failed: {status}"));
        }
        image::open(&output).map_err(|e| format!("`{exec}` wrote no picture: {e}"))
    });
    if let Err(e) = std::fs::remove_dir_all(&dir) {
        eprintln!("file-manager: cannot remove {}: {e}", dir.display());
    }
    result
}

/// A new folder only this user can read, for the picture a thumbnailer writes.
fn create_private_dir() -> std::io::Result<PathBuf> {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let name = format!("file-manager-thumbnail-{}-{run}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(dir)
}

/// The arguments of `exec` with its codes replaced: `%i` the file, `%u` its URI, `%o` the
/// picture to write, `%s` the edge length, `%%` a percent sign.
fn expand_exec(exec: &str, path: &Path, output: &Path) -> Vec<OsString> {
    split_exec(exec)
        .iter()
        .map(|arg| {
            let mut parts = arg.split('%');
            let mut out = OsString::from(parts.next().unwrap_or_default());
            while let Some(part) = parts.next() {
                let mut rest = part.chars();
                match rest.next() {
                    Some('i') => out.push(path),
                    Some('u') => out.push(file_uri(path)),
                    Some('o') => out.push(output),
                    Some('s') => out.push(RENDER_PX.to_string()),
                    Some(_) => {}
                    // `%%`: the text up to the next `%` follows the sign.
                    None => {
                        out.push("%");
                        out.push(parts.next().unwrap_or_default());
                    }
                }
                out.push(rest.as_str());
            }
            out
        })
        .collect()
}

/// Runs `argv` and waits for it; a program still running after `timeout` is killed.
fn run_to_end(argv: &[OsString], timeout: Duration) -> Result<ExitStatus, String> {
    let (program, args) = argv.split_first().ok_or("its Exec line is empty")?;
    let name = program.display();
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start {name}: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                child
                    .kill()
                    .and_then(|()| child.wait())
                    .map_err(|e| format!("cannot stop {name}: {e}"))?;
                return Err(format!("{name} did not finish in {timeout:?}"));
            }
            Err(e) => return Err(format!("cannot wait for {name}: {e}")),
        }
    }
}

#[cfg(test)]
mod tests;
