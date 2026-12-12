//! Archive selection, compression, and extraction.

use super::*;
use file_manager_core::count_noun;
use file_manager_ops::conflict::{unique_file_path_excluding, unique_folder_path, zip_output_name};
use std::os::unix::fs::MetadataExt;

/// A running compression has a name but no visible ZIP yet. Match the parent
/// directory by identity so windows reached through different paths agree.
#[derive(Default)]
struct ZipNames(HashMap<Uuid, (u64, u64, OsString)>);

impl Global for ZipNames {}

impl ZipNames {
    fn reserve(&mut self, job_id: Uuid, dir: &Path, name: OsString) -> Result<PathBuf, String> {
        let parent = dir
            .metadata()
            .map_err(|e| format!("Cannot inspect {}: {e}", dir.display()))?;
        let output = unique_file_path_excluding(&dir.join(name), |path| {
            self.0.values().any(|(dev, ino, name)| {
                (*dev, *ino) == (parent.dev(), parent.ino()) && path.ends_with(name)
            })
        });
        let name = output.file_name().expect("a ZIP name has a file name");
        self.0
            .insert(job_id, (parent.dev(), parent.ino(), name.to_owned()));
        Ok(output)
    }
}

impl Workspace {
    pub fn selected_archive_inner_paths(&self, archive_path: &Path) -> Vec<ArchivePath> {
        self.iter_selected_entries()
            .filter_map(|e| match &e.location {
                Location::Archive {
                    archive_path: ap,
                    inner_path,
                } if ap == archive_path => Some(inner_path.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn compress_selected_to_zip(&mut self, cx: &mut Context<Self>) {
        let Some((sources, dest_dir, name)) = zip_selection(self.iter_selected_entries()) else {
            return self.show_toast(
                "Select local files or folders to compress.",
                ToastKind::Info,
                cx,
            );
        };
        let job_id = Uuid::new_v4();
        let names = cx.default_global::<ZipNames>();
        let output_zip = match names.reserve(job_id, &dest_dir, name) {
            Ok(path) => path,
            Err(err) => return self.show_toast(err, ToastKind::Error, cx),
        };
        let zip_label = output_zip
            .file_name()
            .expect("reserved ZIP name")
            .to_string_lossy()
            .into_owned();

        let cancel = self.begin_compression_job(job_id, &sources, &output_zip, &dest_dir, cx);
        self.show_toast(
            crate::ui::single_line_name(format!("Compressing to \"{zip_label}\"...").into()),
            ToastKind::Info,
            cx,
        );

        self.spawn_zip_compression(sources, output_zip, zip_label, job_id, cancel);
    }

    /// Compresses `sources` into `output_zip` in the background; reports the result (named
    /// `zip_label`) as `ArchiveOpFinished`, carrying `job_id` so the
    /// drawer row ends like a finished extraction (and a pending quit or unmount proceeds).
    fn spawn_zip_compression(
        &self,
        sources: Vec<PathBuf>,
        output_zip: PathBuf,
        zip_label: String,
        job_id: Uuid,
        cancel: Arc<AtomicBool>,
    ) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let summary = compress_to_zip_cancellable(&sources, &output_zip, &cancel)?;
                Ok(zip_created_message(&zip_label, &summary))
            })
            .await
            .unwrap_or_else(|e| Err(format!("Compression task failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::ArchiveOpFinished { job_id, result });
        });
    }

    /// Adds the compression to the drawer and returns its cancel flag.
    fn begin_compression_job(
        &mut self,
        job_id: Uuid,
        sources: &[PathBuf],
        output_zip: &Path,
        dest_dir: &Path,
        cx: &mut Context<Self>,
    ) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        self.transfers.push(TransferJobState {
            snapshot: TransferSnapshot {
                job_id,
                kind: TransferKind::Compress,
                title: format!("Compressing \"{}\"", output_zip.display()),
                target_dir: dest_dir.to_path_buf(),
                status: TransferStatus::Running,
                files_done: 0,
                files_total: sources.len() as u64,
                bytes_done: 0,
                bytes_total: 0,
                speed_bytes_per_sec: 0.0,
                current_item: output_zip
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| output_zip.display().to_string()),
                permissions_not_kept: Vec::new(),
            },
            control: Arc::new(TransferControl::new()),
            sources: sources.to_vec(),
            archive_path: Some(output_zip.to_path_buf()),
            selection_at_start: None,
        });
        self.archive_job_cancels.insert(job_id, cancel.clone());
        cx.notify();
        cancel
    }

    /// Extracts the selected archive beside it, or, inside an archive, the selected entries
    /// (all of them when none is selected), as the context menu does.
    pub fn extract_selected_archive_here(&mut self, cx: &mut Context<Self>) {
        let archive_opt = self.active_tab().and_then(|t| {
            let pane = &t.model.pane;
            if let Some(entry) = pane.primary_selected_entry()
                && !entry.is_dir()
                && let Some(local) = entry.location.as_local_path()
                && is_supported_archive(local)
            {
                return Some(local.to_path_buf());
            }
            if let Location::Archive { archive_path, .. } = &pane.location {
                return Some(archive_path.clone());
            }
            None
        });
        if let Some(archive_path) = archive_opt {
            // Empty for an archive file: entries of an archive are selected only inside it.
            let inner_paths = self.selected_archive_inner_paths(&archive_path);
            self.extract_archive_beside(archive_path, inner_paths, cx);
        } else {
            self.show_toast(
                "Select a .zip, .7z, .tar, or .tar.gz archive to extract.",
                ToastKind::Info,
                cx,
            );
        }
    }

    /// Extracts `inner_paths` (all entries when empty) into a new folder next to the archive,
    /// named after it; an existing folder of that name gets a ` (2)` suffix instead of being
    /// written into.
    pub fn extract_archive_beside(
        &mut self,
        archive_path: PathBuf,
        inner_paths: Vec<ArchivePath>,
        cx: &mut Context<Self>,
    ) {
        let Some(dest_dir) = extraction_folder(&archive_path) else {
            return;
        };
        self.extract_archive_entries_into(archive_path, inner_paths, dest_dir, cx);
    }

    /// Adds the extraction `archive_path` -> `dest_dir` to the drawer and returns its job id
    /// and cancel flag. A password request retires this job before starting its retry.
    fn begin_extraction_job(
        &mut self,
        archive_path: &Path,
        dest_dir: &Path,
        cx: &mut Context<Self>,
    ) -> (Uuid, Arc<AtomicBool>) {
        let job_id = Uuid::new_v4();
        let title = format!(
            "Extracting \"{}\"",
            archive_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| archive_path.display().to_string())
        );
        let cancel = Arc::new(AtomicBool::new(false));
        self.transfers.push(TransferJobState {
            snapshot: TransferSnapshot {
                job_id,
                kind: TransferKind::Extract,
                title,
                target_dir: dest_dir.to_path_buf(),
                status: TransferStatus::Running,
                files_done: 0,
                files_total: 0,
                bytes_done: 0,
                bytes_total: 0,
                speed_bytes_per_sec: 0.0,
                current_item: dest_dir_name(dest_dir),
                permissions_not_kept: Vec::new(),
            },
            control: Arc::new(TransferControl::new()),
            sources: vec![archive_path.to_path_buf()],
            archive_path: Some(archive_path.to_path_buf()),
            selection_at_start: None,
        });
        self.archive_job_cancels.insert(job_id, cancel.clone());
        cx.notify();
        (job_id, cancel)
    }

    /// Ends the drawer row for the archive job `job_id` (`begin_extraction_job` or
    /// `begin_compression_job`): the status follows `result` (Cancelled for a cancel, as a
    /// cancelled transfer), the toast is the one the job gets, and a finished row clears
    /// itself after 3 s.
    pub(super) fn finish_archive_job(
        &mut self,
        job_id: Uuid,
        result: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.archive_job_cancels.remove(&job_id);
        cx.default_global::<ZipNames>().0.remove(&job_id);
        // A job no longer in the drawer (dismissed while it ran) still ends a pending
        // quit or unmount that waits for it.
        let Some(job) = self
            .transfers
            .iter_mut()
            .find(|j| j.snapshot.job_id == job_id)
        else {
            self.show_result_toast(result, ToastKind::Success, cx);
            self.proceed_with_quit(window, cx);
            self.proceed_with_unmount(window, cx);
            return;
        };
        let target_dir = job.snapshot.target_dir.clone();
        let (status, msg, kind) = match result {
            Ok(msg) => {
                job.snapshot.files_total = job.snapshot.files_done.max(1);
                job.snapshot.files_done = job.snapshot.files_total;
                (TransferStatus::Completed, msg, ToastKind::Success)
            }
            Err(err) if err.starts_with(EXTRACT_CANCELLED) || err == COMPRESS_CANCELLED => {
                (TransferStatus::Cancelled, err, ToastKind::Info)
            }
            Err(err) => {
                let err = strip_archive_password_prefix(&err).to_string();
                (TransferStatus::Failed(err.clone()), err, ToastKind::Error)
            }
        };
        let completed = status == TransferStatus::Completed;
        job.snapshot.status = status;
        self.refresh_panes_showing(&target_dir, cx);
        if completed && let Some(parent) = target_dir.parent() {
            self.refresh_panes_showing(parent, cx);
        }
        self.show_toast(crate::ui::single_line_name(msg.into()), kind, cx);
        self.dismiss_transfer_later(job_id, window, cx);
        self.relist_drives();
        // A quit, window close or unmount that cancelled this job waits for it to end.
        self.proceed_with_quit(window, cx);
        self.proceed_with_unmount(window, cx);
        cx.notify();
    }

    /// Unlike Extract Here, a drop must not create a missing destination.
    pub(crate) fn extract_dropped_entries(
        &mut self,
        drag: &DraggedArchiveEntries,
        dest: &Path,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = file_manager_ops::queue::check_transfer_destination(dest) {
            return self.show_error_toast(err, cx);
        }
        self.extract_archive_entries_into(
            drag.archive_path.clone(),
            drag.inner_paths().to_vec(),
            dest.to_owned(),
            cx,
        );
    }

    pub fn extract_archive_entries_into(
        &mut self,
        archive_path: PathBuf,
        inner_paths: Vec<ArchivePath>,
        dest_dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let (job_id, cancel) = self.begin_extraction_job(&archive_path, &dest_dir, cx);
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let mut resolve = ask_conflict_dialog(tx.clone());
            let event = tokio::task::spawn_blocking(move || {
                let result = extract_archive_entries(
                    &archive_path,
                    &inner_paths,
                    &dest_dir,
                    &mut resolve,
                    &cancel,
                );
                extraction_event(job_id, result, archive_path, inner_paths, dest_dir)
            })
            .await
            .unwrap_or_else(|e| BgEvent::ArchiveOpFinished {
                job_id,
                result: Err(format!("Extraction task failed: {e}")),
            });
            let _ = tx.unbounded_send(event);
        });
    }
}

/// Only a password prompt needs the selection again. Move it back from the worker
/// in that case instead of copying it before every extraction.
fn extraction_event(
    job_id: Uuid,
    result: Result<ExtractSummary, String>,
    archive_path: PathBuf,
    inner_paths: Vec<ArchivePath>,
    dest_dir: PathBuf,
) -> BgEvent {
    if let Err(err) = &result
        && is_archive_password_error(err)
    {
        return BgEvent::ExtractionNeedsPassword {
            job_id,
            message: strip_archive_password_prefix(err).to_owned(),
            archive_path,
            inner_paths,
            dest_dir,
        };
    }
    BgEvent::ArchiveOpFinished {
        job_id,
        result: result.map(|summary| extraction_message(&summary, &dest_dir_name(&dest_dir))),
    }
}

/// The folder name shown as an extraction row's current item (the destination), or its
/// full path when it has no name (the root).
fn dest_dir_name(dest_dir: &Path) -> String {
    dest_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dest_dir.display().to_string())
}

/// Resolves each clashing extracted file with the copy conflict dialog, blocking the extraction
/// thread until the user answers; "Apply to all" answers the remaining clashes.
fn ask_conflict_dialog(
    bg_tx: UnboundedSender<BgEvent>,
) -> impl FnMut(&ExtractClash<'_>) -> Result<Option<PathBuf>, String> {
    let mut apply_to_all: Option<ConflictResolution> = None;
    move |clash| {
        let resolution = match apply_to_all {
            Some(resolution) => resolution,
            None => {
                let (answer_tx, answer_rx) = futures_channel::oneshot::channel();
                let prompt = ConflictPrompt::incoming(
                    clash.target,
                    clash.size,
                    clash.modified_secs,
                    false,
                    answer_tx,
                );
                bg_tx
                    .unbounded_send(BgEvent::Transfer(TransferEvent::Conflict(prompt)))
                    .map_err(|_| "Extraction stopped: the window closed.".to_string())?;
                let decision = tokio::runtime::Handle::current()
                    .block_on(answer_rx)
                    .map_err(|_| "Extraction cancelled.".to_string())?;
                if decision.apply_to_all {
                    apply_to_all = Some(decision.resolution);
                }
                decision.resolution
            }
        };
        match resolution {
            ConflictResolution::Overwrite => Ok(Some(clash.target.to_path_buf())),
            ConflictResolution::Skip => Ok(None),
            ConflictResolution::KeepBoth => Ok(Some(unique_keep_both_path(clash.target))),
            ConflictResolution::Cancel => Err(EXTRACT_CANCELLED.to_string()),
        }
    }
}

fn extraction_folder(path: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let name = path.file_name()?.as_bytes();
    let stem = if name.len() > 7 && name[name.len() - 7..].eq_ignore_ascii_case(b".tar.gz") {
        std::ffi::OsStr::from_bytes(&name[..name.len() - 7])
    } else {
        path.file_stem()?
    };
    // A stem made of . or .. does not name a child of the archive's parent.
    let folder = match stem.as_bytes() {
        b"." | b".." => std::ffi::OsStr::new("Extracted"),
        _ => stem,
    };
    Some(unique_folder_path(&path.with_file_name(folder)))
}

/// The toast after an extraction: what was written, and what was left out and why.
fn extraction_message(summary: &ExtractSummary, dest_label: &str) -> String {
    let mut message = format!(
        "Extracted {} into \"{dest_label}\"",
        count_noun(summary.written, "file")
    );
    if summary.special_left_out > 0 {
        message.push_str(&format!(
            "; {} left out (devices, pipes)",
            count_noun(summary.special_left_out, "special file")
        ));
    }
    if !summary.type_clashes.is_empty() {
        message.push_str(&format!(
            "; not replaced, because a folder and a file have the same name: {}",
            summary.type_clashes.join(", ")
        ));
    }
    if !summary.outside_left_out.is_empty() {
        message.push_str(&format!(
            "; left out, as they would land outside the folder: {}",
            summary.outside_left_out.join(", ")
        ));
    }
    message
}

/// Compress beside the first local selection. Only a real folder keeps its full name:
/// a link to a folder goes into the ZIP as a link, not as the folder it points to.
fn zip_selection<'a>(
    entries: impl Iterator<Item = &'a FileEntry>,
) -> Option<(Vec<PathBuf>, PathBuf, OsString)> {
    let mut local = entries.filter_map(|entry| Some((entry.location.as_local_path()?, entry)));
    let (first, entry) = local.next()?;
    let parent = first.parent()?.to_owned();
    let mut sources = vec![first.to_owned()];
    sources.extend(local.map(|(path, _)| path.to_owned()));
    let base = if sources.len() > 1 {
        None
    } else if entry.is_dir() && !entry.is_symlink() {
        first.file_name()
    } else {
        first.file_stem()
    };
    let name = zip_output_name(base.unwrap_or_else(|| std::ffi::OsStr::new("Archive")));
    Some((sources, parent, name))
}

/// "Created \"a.zip\" (3 files)", followed by what the zip left out.
fn zip_created_message(zip_label: &str, summary: &ZipSummary) -> String {
    let mut message = format!(
        "Created \"{zip_label}\" ({})",
        count_noun(summary.stored, "file")
    );
    if summary.special_left_out > 0 {
        message.push_str(&format!(
            "; {} (sockets, FIFOs, devices) left out",
            count_noun(summary.special_left_out, "special file")
        ));
    }
    if !summary.not_utf8.is_empty() {
        message.push_str(&format!(
            "; left out, as ZIP cannot store a name or link target that is not UTF-8: {}",
            summary.not_utf8.join(", ")
        ));
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extraction_numbers_the_whole_folder_and_keeps_dot_stems_beside_the_archive() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("release.2"), b"existing").unwrap();
        let folder = |name: &str| extraction_folder(&dir.join(name)).unwrap();
        for name in ["release.2.zip", "release.2.TAR.GZ"] {
            assert_eq!(folder(name), dir.join("release.2 (2)"));
        }
        for name in ["..zip", "...zip", "..tar.gz", "...tar.gz"] {
            assert_eq!(folder(name), dir.join("Extracted"));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlapping_compressions_reserve_names_even_through_a_folder_link() {
        let dir = std::env::temp_dir().join(format!("fm-zip-names-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let link = dir.join("alias");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let mut names = ZipNames::default();
        let first = Uuid::new_v4();
        let name = || OsString::from("photo.zip");
        assert_eq!(
            names.reserve(first, &dir, name()).unwrap(),
            dir.join("photo.zip")
        );
        let next = names.reserve(Uuid::new_v4(), &link, name()).unwrap();
        assert_eq!(next, link.join("photo (2).zip"));
        names.0.remove(&first);
        let freed = names.reserve(Uuid::new_v4(), &dir, name()).unwrap();
        assert_eq!(freed, dir.join("photo.zip"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn zip_reservations_keep_the_extension_when_a_folder_has_the_same_name() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(dir.join("photo.zip")).unwrap();
        let mut names = ZipNames::default();
        for number in [2, 3] {
            let output = names
                .reserve(Uuid::new_v4(), &dir, "photo.zip".into())
                .unwrap();
            assert_eq!(output, dir.join(format!("photo ({number}).zip")));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn long_zip_names_fit_before_reservation_without_shortening_sources() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let source = dir.join("é".repeat(127));
        std::fs::create_dir_all(&source).unwrap();
        let entries = file_manager_vfs::local::list_local_dir(&dir).unwrap();
        let (sources, parent, name) = zip_selection(entries.iter()).unwrap();
        assert_eq!(sources, [source]);
        let mut names = ZipNames::default();
        let first = names
            .reserve(Uuid::new_v4(), &parent, name.clone())
            .unwrap();
        let second = names.reserve(Uuid::new_v4(), &parent, name).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first, dir.join(format!("{}.zip", "é".repeat(125))));
        assert_eq!(second, dir.join(format!("{} (2).zip", "é".repeat(123))));
    }

    #[test]
    fn zip_selection_keeps_dotted_folder_names_but_strips_file_and_link_extensions() {
        let dir = std::env::temp_dir().join(format!("fm-zip-selection-{}", Uuid::new_v4()));
        let folder = dir.join("release.1.2");
        std::fs::create_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(&folder, dir.join("alias.2")).unwrap();
        std::fs::write(dir.join("photo.jpg"), b"image").unwrap();
        std::fs::write(dir.join("notes"), b"text").unwrap();
        let entries = file_manager_vfs::local::list_local_dir(&dir).unwrap();
        let entry = |name: &str| entries.iter().find(|e| e.name == name).unwrap();
        let name = |source: &str| zip_selection(std::iter::once(entry(source))).unwrap().2;
        assert_eq!(name("release.1.2"), "release.1.2.zip");
        assert_eq!(name("alias.2"), "alias.zip");
        assert_eq!(name("photo.jpg"), "photo.zip");
        assert_eq!(name("notes"), "notes.zip");
        let multiple = [entry("release.1.2"), entry("notes")];
        let (sources, parent, name) = zip_selection(multiple.into_iter()).unwrap();
        assert_eq!(name, "Archive.zip");
        assert_eq!(parent, dir);
        assert_eq!(sources, [folder, dir.join("notes")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn zip_created_message_says_what_was_left_out() {
        let mut summary = ZipSummary {
            stored: 3,
            special_left_out: 0,
            not_utf8: Vec::new(),
        };
        assert_eq!(
            zip_created_message("a.zip", &summary),
            "Created \"a.zip\" (3 files)"
        );
        summary.special_left_out = 1;
        summary.not_utf8 = vec!["x".into(), "y".into()];
        assert_eq!(
            zip_created_message("a.zip", &summary),
            "Created \"a.zip\" (3 files); 1 special file (sockets, FIFOs, devices) left \
             out; left out, as ZIP cannot store a name or link target that is not UTF-8: x, y"
        );
    }
}
