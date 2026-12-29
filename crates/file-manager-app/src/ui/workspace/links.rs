//! Symlinks and hardlinks: Create Link beside an item, Paste as Link.

use super::*;
use file_manager_core::count_noun;
use file_manager_ops::conflict::link_path_beside;

impl Workspace {
    pub fn create_link_beside(&mut self, target: PathBuf, hardlink: bool) {
        let Some(dir) = target.parent().map(Path::to_path_buf) else {
            return;
        };
        self.make_links(dir, move || {
            let dest = link_path_beside(&target, hardlink);
            if let Err(err) = make_link(&target, &dest, hardlink) {
                return (Vec::new(), Err(err));
            }
            let kind_label = if hardlink { "Hardlink" } else { "Symlink" };
            let name = dest.file_name().unwrap_or_default().to_string_lossy();
            let message = format!("Created {kind_label} \"{name}\"");
            (vec![dest], Ok(message))
        });
    }

    pub fn paste_clipboard_as_links(
        &mut self,
        dest_dir: PathBuf,
        hardlink: bool,
        cx: &mut Context<Self>,
    ) {
        let clip = match get_clipboard_files() {
            Ok(Some(clip)) => clip,
            Ok(None) => {
                self.show_toast("Clipboard does not contain files.", ToastKind::Info, cx);
                return;
            }
            Err(err) => {
                self.show_toast(err, ToastKind::Error, cx);
                return;
            }
        };
        self.make_links(dest_dir.clone(), move || {
            let total = clip.paths.len();
            let (created, failures) = link_into(clip.paths, &dest_dir, hardlink);
            let label = if hardlink { "hardlink" } else { "symlink" };
            let message = match failures.first() {
                None => Ok(format!("Created {}", count_noun(created.len(), label))),
                Some(first) => Err(format!(
                    "Created {} of {}. First error: {first}",
                    created.len(),
                    count_noun(total, label)
                )),
            };
            (created, message)
        });
    }

    /// Runs `make` on a worker: a share that does not answer must not stop the window. It
    /// returns the links it made in `dir` and the message to show.
    fn make_links(
        &self,
        dir: PathBuf,
        make: impl FnOnce() -> (Vec<PathBuf>, Result<String, String>) + Send + 'static,
    ) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn_blocking(move || {
            let (created, result) = make();
            let _ = tx.unbounded_send(BgEvent::LinksCreated {
                dir,
                created,
                result,
            });
        });
    }

    /// Makes the links created in `dir` undoable (Ctrl+Z moves them to the Trash) and selects
    /// them when the active pane shows `dir`.
    pub(super) fn finish_created_links(
        &mut self,
        dir: &Path,
        created: Vec<PathBuf>,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        if !created.is_empty() {
            if let Some(tab) = self.active_tab_mut()
                && tab.model.pane.location.as_local_path() == Some(dir)
            {
                tab.model.pane.pending_selection = created.iter().map(Location::local).collect();
            }
            self.undo_history.push(UndoAction::CreateLinks { created });
            self.refresh_panes_showing(dir, cx);
        }
        match result {
            Ok(message) => self.show_toast(message, ToastKind::Info, cx),
            Err(message) => self.show_toast(message, ToastKind::Error, cx),
        }
    }
}

fn make_link(target: &Path, dest: &Path, hardlink: bool) -> Result<(), String> {
    if hardlink {
        create_hardlink(target, dest)
    } else {
        create_symlink(target, dest)
    }
}

/// Links each of `sources` into `dest_dir` under its own name (a free one when it is taken).
/// Returns the links made and the errors.
fn link_into(
    sources: Vec<PathBuf>,
    dest_dir: &Path,
    hardlink: bool,
) -> (Vec<PathBuf>, Vec<String>) {
    let mut created = Vec::new();
    let mut failures = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else {
            failures.push(format!("\"{}\" has no file name", src.display()));
            continue;
        };
        let dest = unique_keep_both_path(&dest_dir.join(name));
        match make_link(&src, &dest, hardlink) {
            Ok(()) => created.push(dest),
            Err(err) => failures.push(err),
        }
    }
    (created, failures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn dotted_folder_and_long_file_links_keep_their_targets() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let folder = root.join("release.1.2");
        std::fs::create_dir_all(&folder).unwrap();
        let file = root.join(format!("{}.txt", "é".repeat(125)));
        std::fs::write(&file, b"content").unwrap();
        for (target, hardlink, expected) in [
            (&folder, false, "release.1.2 - symlink".to_string()),
            (&file, false, format!("{} - symlink.txt", "é".repeat(120))),
            (&file, true, format!("{} - hardlink.txt", "é".repeat(120))),
        ] {
            let dest = link_path_beside(target, hardlink);
            assert_eq!(dest, root.join(expected));
            make_link(target, &dest, hardlink).unwrap();
            if hardlink {
                assert_eq!(std::fs::read(dest).unwrap(), b"content");
            } else {
                assert_eq!(std::fs::read_link(dest).unwrap(), *target);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_links_keep_the_label_and_counter_at_the_length_limit() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&root).unwrap();
        let target = root.join(format!("{}.txt", "é".repeat(125)));
        std::fs::write(&target, b"content").unwrap();
        for (hardlink, label) in [(false, "symlink"), (true, "hardlink")] {
            let first = link_path_beside(&target, hardlink);
            make_link(&target, &first, hardlink).unwrap();
            let second = link_path_beside(&target, hardlink);
            assert_eq!(
                second,
                root.join(format!("{} - {label} (2).txt", "é".repeat(118)))
            );
            make_link(&target, &second, hardlink).unwrap();
            assert_eq!(std::fs::read(second).unwrap(), b"content");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A link beside a file keeps its name and extension, also a name that is not UTF-8.
    #[test]
    fn link_names_keep_the_target_name() {
        assert_eq!(
            link_path_beside(Path::new("/nonexistent/photo.jpg"), false),
            Path::new("/nonexistent/photo - symlink.jpg")
        );
        let latin1 = Path::new(OsStr::from_bytes(b"/nonexistent/caf\xe9.txt"));
        assert_eq!(
            link_path_beside(latin1, true)
                .file_name()
                .unwrap()
                .as_bytes(),
            b"caf\xe9 - hardlink.txt"
        );
    }
}
