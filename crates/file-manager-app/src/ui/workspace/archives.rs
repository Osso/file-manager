//! Archive selection, compression, and extraction.

use super::*;

impl Workspace {
    pub fn selected_archive_inner_paths(&self, side: PaneSide, archive_path: &Path) -> Vec<String> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        tab.model
            .pane(side)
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

    pub fn compress_selected_to_zip(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = self.selected_local_paths(side);
        if sources.is_empty() {
            self.show_toast(
                "Select local files or folders to compress.",
                ToastKind::Info,
                window,
                cx,
            );
            return;
        }
        let Some(dest_dir) = sources[0].parent().map(|p| p.to_path_buf()) else {
            return;
        };
        let base_name = if sources.len() == 1 {
            let stem = sources[0]
                .file_stem()
                .or_else(|| sources[0].file_name())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Archive".to_string());
            format!("{stem}.zip")
        } else {
            "Archive.zip".to_string()
        };
        let output_zip = unique_keep_both_path(&dest_dir.join(base_name));
        let zip_label = output_zip
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Archive.zip".to_string());

        self.show_toast(
            format!("Compressing to \"{zip_label}\"..."),
            ToastKind::Info,
            window,
            cx,
        );

        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let count = compress_to_zip(&sources, &output_zip)?;
                Ok((
                    format!("Created \"{zip_label}\" ({count} file(s))"),
                    dest_dir,
                ))
            })
            .await
            .unwrap_or_else(|e| Err(format!("Compression task failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::ArchiveOpFinished {
                result,
                retry_extract: None,
            });
        });
    }

    pub fn extract_selected_archive_here(
        &mut self,
        side: PaneSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let archive_opt = self.active_tab().and_then(|t| {
            let pane = t.model.pane(side);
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
            self.extract_archive_here(archive_path, window, cx);
        } else {
            self.show_toast(
                "Select a .zip, .7z, .tar, or .tar.gz archive to extract.",
                ToastKind::Info,
                window,
                cx,
            );
        }
    }

    pub fn extract_archive_here(
        &mut self,
        archive_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = archive_path.parent() else {
            return;
        };
        let dest_dir = parent.join(archive_stem_name(&archive_path));
        self.extract_archive_entries_into(archive_path, Vec::new(), dest_dir, window, cx);
    }

    pub fn extract_archive_item_to_target(
        &mut self,
        archive_path: PathBuf,
        inner_paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // When Dual-Pane is open and the opposite pane points to a local folder, extract straight into it;
        // otherwise extract into a clean sibling folder next to the archive.
        let dest_dir = self
            .active_tab()
            .filter(|t| t.model.split_enabled)
            .and_then(|t| {
                let opp = t.model.active_pane.opposite();
                t.model
                    .pane(opp)
                    .location
                    .as_local_path()
                    .map(|p| p.to_path_buf())
            })
            .unwrap_or_else(|| {
                archive_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(archive_stem_name(&archive_path))
            });

        self.extract_archive_entries_into(archive_path, inner_paths, dest_dir, window, cx);
    }

    pub fn extract_archive_entries_into(
        &mut self,
        archive_path: PathBuf,
        inner_paths: Vec<String>,
        dest_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dest_label = dest_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dest_dir.display().to_string());
        self.show_toast(
            format!("Extracting to \"{dest_label}\"..."),
            ToastKind::Info,
            window,
            cx,
        );

        let tx = self.bg_tx.clone();
        let retry_archive = archive_path.clone();
        let retry_inner = inner_paths.clone();
        let retry_dest = dest_dir.clone();
        tokio_runtime().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let count = if inner_paths.is_empty() {
                    extract_archive_all(&archive_path, &dest_dir)?
                } else {
                    extract_archive_entries(&archive_path, &inner_paths, &dest_dir)?
                };
                Ok((
                    format!("Extracted {count} file(s) into \"{dest_label}\""),
                    dest_dir,
                ))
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
