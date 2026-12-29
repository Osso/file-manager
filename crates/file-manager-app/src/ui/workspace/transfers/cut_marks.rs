//! Cut items appear dimmed in every window until a paste or a new copy or cut.

use super::*;

#[derive(Default)]
struct CutItems {
    here: HashSet<PathBuf>,
    /// Cut items another job (a drag) moved away since. The clipboard still names their old
    /// paths, where another item can be by the time of the paste.
    moved: HashSet<PathBuf>,
}

impl Global for CutItems {}

impl CutItems {
    /// A folder merge can move some children and leave others. Only check paths
    /// under this job's sources. An inspection error does not establish removal.
    fn note_move(&mut self, sources: &[PathBuf]) {
        if self.here.is_empty() {
            return;
        }
        let roots: HashSet<&Path> = sources.iter().map(PathBuf::as_path).collect();
        let gone = self.here.extract_if(|path| {
            path.ancestors().any(|p| roots.contains(p))
                && path
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        });
        self.moved.extend(gone);
    }

    /// Leaves the moved items out of `paths`, when those are the items cut here and not what
    /// another app put on the clipboard since.
    fn drop_moved(&self, paths: &mut Vec<PathBuf>) {
        let cut_here = paths.len() == self.here.len() + self.moved.len()
            && paths
                .iter()
                .all(|path| self.here.contains(path) || self.moved.contains(path));
        if cut_here {
            paths.retain(|path| !self.moved.contains(path));
        }
    }
}

pub(crate) fn is_path_cut(path: &Path, cx: &App) -> bool {
    cx.try_global::<CutItems>()
        .is_some_and(|cut| cut.here.contains(path))
}

/// The clipboard now holds `paths` cut; none when it holds no cut files any more.
pub(crate) fn set_cut_items(paths: Vec<PathBuf>, cx: &mut App) {
    cx.set_global(CutItems {
        here: paths.into_iter().collect(),
        moved: HashSet::new(),
    });
    cx.refresh_windows();
}

pub(super) fn note_cut_items_moved(sources: &[PathBuf], cx: &mut App) {
    cx.default_global::<CutItems>().note_move(sources);
    cx.refresh_windows();
}

pub(super) fn drop_moved_cut_items(paths: &mut Vec<PathBuf>, cx: &App) {
    if let Some(cut) = cx.try_global::<CutItems>() {
        cut.drop_moved(paths);
    }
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
        let mut cut = CutItems {
            here: expected.clone(),
            ..Default::default()
        };
        cut.here.insert(moved.clone());
        fs::rename(&moved, dir.join("moved")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let denied = hidden.symlink_metadata();
        cut.note_move(&[source]);
        let mut pasted: Vec<_> = expected.iter().cloned().chain([moved.clone()]).collect();
        cut.drop_moved(&mut pasted);
        // Another app's cut of a new item at the old path is not this one.
        let mut other_app = vec![moved.clone()];
        cut.drop_moved(&mut other_app);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            denied.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(cut.here, expected);
        assert_eq!(HashSet::from_iter(pasted), expected);
        assert_eq!(other_app, [moved]);
    }
}
