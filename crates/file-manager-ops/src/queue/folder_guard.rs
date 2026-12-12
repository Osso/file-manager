//! A bind mount gives a directory another canonical path. Compare paths within
//! the underlying filesystem as well as the paths visible in this namespace.

use super::{Path, PathBuf, WorkerStop, fs};
use file_manager_core::mount_table::{mount_fields, unescape_proc_mount_field};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Default)]
pub(super) struct FolderGuard {
    mounts: OnceLock<Result<HashMap<PathBuf, PathBuf>, String>>,
    source_root: Option<PathBuf>,
}

impl FolderGuard {
    /// A nested merge may point to a different part of the same source tree.
    pub fn start_folder(&mut self, source: &Path) {
        self.source_root = Some(source.to_owned());
    }

    pub fn containing_source<'a>(
        &'a self,
        source: &'a Path,
        destination: &Path,
    ) -> Result<Option<&'a Path>, WorkerStop> {
        let destination = real_path(destination)?;
        if self.inside(source, &destination)? {
            return Ok(Some(source));
        }
        if let Some(root) = &self.source_root
            && root != source
            && self.inside(root, &destination)?
        {
            return Ok(Some(root));
        }
        Ok(None)
    }

    fn inside(&self, source: &Path, destination: &Path) -> Result<bool, WorkerStop> {
        let source = real_path(source)?;
        if destination.starts_with(&source) {
            return Ok(true);
        }
        let mounts = self
            .mounts
            .get_or_init(read_mounts)
            .as_ref()
            .map_err(|error| WorkerStop::Failed(error.clone()))?;
        let source = filesystem_path(&source, mounts)?;
        Ok(filesystem_path(destination, mounts)?.starts_with(source))
    }
}

fn real_path(path: &Path) -> Result<PathBuf, WorkerStop> {
    fs::canonicalize(path)
        .map_err(|e| WorkerStop::Failed(format!("Cannot resolve \"{}\": {e}", path.display())))
}

/// Index each mount point by its filesystem number and mount root. E.g. a bind
/// of `/data/projects` on `/alias` maps `/alias` to `8:1/data/projects`.
fn read_mounts() -> Result<HashMap<PathBuf, PathBuf>, String> {
    let table = fs::read("/proc/self/mountinfo")
        .map_err(|e| format!("Cannot check folder aliases in /proc/self/mountinfo: {e}"))?;
    Ok(table
        .split(|&b| b == b'\n')
        .filter_map(|line| {
            let mut fields = mount_fields(line).skip(2);
            let mut root = unescape_proc_mount_field(fields.next()?);
            root.push(unescape_proc_mount_field(fields.next()?));
            let point = unescape_proc_mount_field(fields.next()?);
            Some((PathBuf::from(point), PathBuf::from(root)))
        })
        .collect())
}

fn filesystem_path(path: &Path, mounts: &HashMap<PathBuf, PathBuf>) -> Result<PathBuf, WorkerStop> {
    for parent in path.ancestors() {
        if let Some(root) = mounts.get(parent) {
            return Ok(root.join(path.strip_prefix(parent).expect("ancestor")));
        }
    }
    Err(WorkerStop::Failed(format!(
        "Cannot identify the mount for \"{}\".",
        path.display()
    )))
}
