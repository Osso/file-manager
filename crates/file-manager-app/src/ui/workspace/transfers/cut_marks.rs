//! Cut items appear dimmed in every window until a paste or a new copy or cut.

use super::*;

#[derive(Default)]
struct CutMarks(HashSet<PathBuf>);

impl Global for CutMarks {}

pub(crate) fn is_path_cut(path: &Path, cx: &App) -> bool {
    cx.try_global::<CutMarks>()
        .is_some_and(|marks| marks.0.contains(path))
}

pub(super) fn update_cut_marks(cx: &mut App, change: impl FnOnce(&mut HashSet<PathBuf>)) {
    change(&mut cx.default_global::<CutMarks>().0);
    cx.refresh_windows();
}

/// A folder merge can move some children and leave others. Only check paths
/// under this job's sources. An inspection error does not establish removal.
pub(super) fn clear_moved_marks(marks: &mut HashSet<PathBuf>, sources: &[PathBuf]) {
    if marks.is_empty() {
        return;
    }
    let roots: HashSet<&Path> = sources.iter().map(PathBuf::as_path).collect();
    marks.retain(|path| {
        if !path.ancestors().any(|p| roots.contains(p)) {
            return true;
        }
        match path.symlink_metadata() {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn moving_one_folder_keeps_unrelated_inaccessible_and_skipped_cut_items() {
        let dir = std::env::temp_dir().join(format!("fm-cut-{}", std::process::id()));
        let source = dir.join("source");
        let locked = source.join("locked");
        fs::create_dir_all(&locked).unwrap();
        let hidden = locked.join("inside");
        let unrelated = dir.join("source-other/item");
        let skipped = source.join("link");
        let moved = source.join("moved");
        fs::write(&hidden, b"stay").unwrap();
        symlink("absent", &skipped).unwrap();
        fs::write(&moved, b"move").unwrap();
        let expected = HashSet::from([hidden.clone(), unrelated, skipped]);
        let mut marks = expected.clone();
        marks.insert(moved.clone());
        fs::rename(&moved, dir.join("moved")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let denied = hidden.symlink_metadata();
        clear_moved_marks(&mut marks, &[source]);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            denied.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(marks, expected);
    }
}
