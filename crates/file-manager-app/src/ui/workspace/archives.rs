//! Archive selection, compression, and extraction.

use super::*;

impl Workspace {
    pub fn selected_archive_inner_paths(&self, archive_path: &Path) -> Vec<String> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        tab.model
            .pane
            .selected_entries()
            .into_iter()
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
        let sources = self.selected_local_paths();
        if sources.is_empty() {
            self.show_toast(
                "Select local files or folders to compress.",
                ToastKind::Info,
                cx,
            );
            return;
        }
        let Some(dest_dir) = sources[0].parent().map(|p| p.to_path_buf()) else {
            return;
        };
        let output_zip = unique_keep_both_path(&dest_dir.join(zip_name_for(&sources)));
        let zip_label = output_zip
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Archive.zip".to_string());

        self.show_toast(
            format!("Compressing to \"{zip_label}\"..."),
            ToastKind::Info,
            cx,
        );

        self.spawn_zip_compression(sources, output_zip, zip_label, dest_dir);
    }

    /// Compresses `sources` into `output_zip` in the background; reports the result (named
    /// `zip_label`, refreshing `dest_dir`) as `ArchiveOpFinished`.
    fn spawn_zip_compression(
        &self,
        sources: Vec<PathBuf>,
        output_zip: PathBuf,
        zip_label: String,
        dest_dir: PathBuf,
    ) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let summary = compress_to_zip(&sources, &output_zip)?;
                Ok((zip_created_message(&zip_label, &summary), dest_dir))
            })
            .await
            .unwrap_or_else(|e| Err(format!("Compression task failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::ArchiveOpFinished {
                result,
                retry_extract: None,
            });
        });
    }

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
            self.extract_archive_beside(archive_path, Vec::new(), cx);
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
        inner_paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = archive_path.parent() else {
            return;
        };
        let dest_dir = unique_keep_both_path(&parent.join(archive_stem_name(&archive_path)));
        self.extract_archive_entries_into(archive_path, inner_paths, dest_dir, cx);
    }

    pub fn extract_archive_entries_into(
        &mut self,
        archive_path: PathBuf,
        inner_paths: Vec<String>,
        dest_dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let dest_label = dest_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dest_dir.display().to_string());
        self.show_toast(
            format!("Extracting to \"{dest_label}\"..."),
            ToastKind::Info,
            cx,
        );

        let tx = self.bg_tx.clone();
        let retry_archive = archive_path.clone();
        let retry_inner = inner_paths.clone();
        let retry_dest = dest_dir.clone();
        tokio_runtime().spawn(async move {
            let mut resolve = ask_conflict_dialog(tx.clone());
            let result = tokio::task::spawn_blocking(move || {
                let summary =
                    extract_archive_entries(&archive_path, &inner_paths, &dest_dir, &mut resolve)?;
                Ok((extraction_message(&summary, &dest_label), dest_dir))
            })
            .await
            .unwrap_or_else(|e| Err(format!("Extraction task failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::ArchiveOpFinished {
                result,
                retry_extract: Some((retry_archive, retry_inner, retry_dest)),
            });
        });
    }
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
            ConflictResolution::Cancel => Err("Extraction cancelled.".to_string()),
        }
    }
}

fn archive_stem_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Extracted".to_string());
    let lower = raw.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") && raw.len() > 7 {
        return raw[..raw.len() - 7].to_string();
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Extracted".to_string())
}

/// The toast after an extraction: what was written, and what was left out and why.
fn extraction_message(summary: &ExtractSummary, dest_label: &str) -> String {
    let mut message = format!(
        "Extracted {} file(s) into \"{dest_label}\"",
        summary.written
    );
    if summary.special_left_out > 0 {
        message.push_str(&format!(
            "; {} device(s) or pipe(s) left out",
            summary.special_left_out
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

/// "photo.zip" for one source photo.jpg (a folder keeps its whole name), "Archive.zip" for
/// several.
fn zip_name_for(sources: &[PathBuf]) -> std::ffi::OsString {
    let [one] = sources else {
        return "Archive.zip".into();
    };
    let mut name = one
        .file_stem()
        .or_else(|| one.file_name())
        .map_or_else(|| "Archive".into(), std::ffi::OsStr::to_os_string);
    name.push(".zip");
    name
}

/// "Created \"a.zip\" (3 file(s))", followed by what the zip left out.
fn zip_created_message(zip_label: &str, summary: &ZipSummary) -> String {
    let mut message = format!("Created \"{zip_label}\" ({} file(s))", summary.stored);
    if summary.special_left_out > 0 {
        message.push_str(&format!(
            "; {} special file(s) (sockets, FIFOs, devices) left out",
            summary.special_left_out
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
    fn zip_names_and_the_created_message_say_what_was_left_out() {
        let name = |paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            zip_name_for(&paths)
        };
        assert_eq!(name(&["/d/photo.jpg"]), "photo.zip");
        assert_eq!(name(&["/d/notes"]), "notes.zip");
        assert_eq!(name(&["/d/a", "/d/b"]), "Archive.zip");

        let mut summary = ZipSummary {
            stored: 3,
            special_left_out: 0,
            not_utf8: Vec::new(),
        };
        assert_eq!(
            zip_created_message("a.zip", &summary),
            "Created \"a.zip\" (3 file(s))"
        );
        summary.special_left_out = 1;
        summary.not_utf8 = vec!["x".into(), "y".into()];
        assert_eq!(
            zip_created_message("a.zip", &summary),
            "Created \"a.zip\" (3 file(s)); 1 special file(s) (sockets, FIFOs, devices) left \
             out; left out, as ZIP cannot store a name or link target that is not UTF-8: x, y"
        );
    }
}
