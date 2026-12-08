//! Clipboard, transfer operations, conflicts, and undo history.

use super::*;

impl Workspace {
    pub fn is_path_cut(&self, path: &Path) -> bool {
        self.cut_paths.contains(path)
    }

    pub(super) fn cleanup_stage_dir_async(stage_dir: Option<PathBuf>) {
        if let Some(dir) = stage_dir {
            tokio_runtime().spawn(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = std::fs::remove_dir_all(&dir);
                })
                .await;
            });
        }
    }

    // --- Phase 2: Clipboard (CF_HDROP), Drag & Drop, Transfer Queue, Conflicts, Undo/Redo, QuickLook ---

    pub fn copy_or_cut_selected(
        &mut self,
        side: PaneSide,
        is_cut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = self.selected_local_paths(side);
        if paths.is_empty() {
            return;
        }
        match set_clipboard_files(&paths, is_cut) {
            Ok(()) => {
                self.cut_paths.clear();
                if is_cut {
                    self.cut_paths.extend(paths.iter().cloned());
                }
                let verb = if is_cut { "Cut" } else { "Copied" };
                let msg = if paths.len() == 1 {
                    format!("{verb} 1 item to clipboard")
                } else {
                    format!("{verb} {} items to clipboard", paths.len())
                };
                self.show_toast(msg, ToastKind::Success, window, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, window, cx),
        }
    }

    pub fn paste_clipboard_into(
        &mut self,
        dest_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match get_clipboard_files() {
            Ok(Some(clip)) => {
                let kind = if clip.is_cut {
                    TransferKind::Move
                } else {
                    TransferKind::Copy
                };
                let effective =
                    filter_effective_transfer_sources(kind, clip.paths, &dest_dir, false);
                if effective.is_empty() {
                    if clip.is_cut && !self.cut_paths.is_empty() {
                        self.cut_paths.clear();
                        cx.notify();
                    }
                    return;
                }
                self.enqueue_transfer(kind, effective, dest_dir, cx);
            }
            Ok(None) => {
                self.show_toast(
                    "Clipboard does not contain files.",
                    ToastKind::Info,
                    window,
                    cx,
                );
            }
            Err(err) => self.show_toast(err, ToastKind::Error, window, cx),
        }
    }

    pub fn handle_dropped_paths(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        force_copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() || !dest_dir.is_dir() {
            return;
        }
        let kind = if force_copy || !same_volume(&sources[0], &dest_dir) {
            TransferKind::Copy
        } else {
            TransferKind::Move
        };
        let effective = filter_effective_transfer_sources(kind, sources, &dest_dir, true);
        if effective.is_empty() {
            return;
        }
        self.enqueue_transfer(kind, effective, dest_dir, cx);
        let _ = window;
    }

    fn enqueue_transfer(
        &mut self,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_transfer_with_cleanup(kind, sources, dest_dir, None, cx);
    }

    pub(super) fn enqueue_transfer_with_cleanup(
        &mut self,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        cleanup_stage_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let sources = filter_effective_transfer_sources(kind, sources, &dest_dir, false);
        if sources.is_empty() {
            Self::cleanup_stage_dir_async(cleanup_stage_dir);
            return;
        }
        let (xfer_tx, mut xfer_rx) = unbounded::<TransferEvent>();
        let (job_id, control) =
            spawn_transfer_job(kind, sources.clone(), dest_dir.clone(), xfer_tx);

        let title = if sources.len() == 1 {
            let name = sources[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("{} \"{name}\"", kind.verb_present())
        } else {
            format!("{} {} items", kind.verb_present(), sources.len())
        };

        self.transfers.push(TransferJobState {
            snapshot: TransferSnapshot {
                job_id,
                kind,
                title,
                target_dir: dest_dir,
                status: TransferStatus::Queued,
                files_done: 0,
                files_total: sources.len() as u64,
                bytes_done: 0,
                bytes_total: 0,
                speed_bytes_per_sec: 0.0,
                current_item: String::new(),
            },
            control,
            sources,
            cleanup_stage_dir,
        });

        let bg_tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            while let Some(ev) = xfer_rx.next().await {
                if bg_tx.unbounded_send(BgEvent::Transfer(ev)).is_err() {
                    break;
                }
            }
        });
        cx.notify();
    }

    pub fn toggle_pause_transfer(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        if let Some(job) = self.transfers.iter().find(|j| j.snapshot.job_id == job_id) {
            job.control.toggle_pause();
            cx.notify();
        }
    }

    pub fn cancel_transfer(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        if let Some(job) = self.transfers.iter().find(|j| j.snapshot.job_id == job_id) {
            job.control.cancel();
            cx.notify();
        }
    }

    pub fn dismiss_transfer(&mut self, job_id: Uuid, cx: &mut Context<Self>) {
        self.transfers.retain(|j| j.snapshot.job_id != job_id);
        cx.notify();
    }

    pub fn clear_finished_transfers(&mut self, cx: &mut Context<Self>) {
        self.transfers.retain(|j| !j.snapshot.status.is_terminal());
        cx.notify();
    }

    pub fn toggle_conflict_apply_all(&mut self, cx: &mut Context<Self>) {
        self.conflict_apply_to_all = !self.conflict_apply_to_all;
        cx.notify();
    }

    pub fn resolve_active_conflict(
        &mut self,
        resolution: ConflictResolution,
        cx: &mut Context<Self>,
    ) {
        if let Some(mut prompt) = self.conflict_queue.pop_front() {
            prompt.respond(ConflictDecision {
                resolution,
                apply_to_all: self.conflict_apply_to_all,
            });
            self.conflict_apply_to_all = false;
            cx.notify();
        }
    }

    pub fn undo_last_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.undo_history.undo() {
            Ok(msg) => {
                self.refresh_visible_panes(cx);
                self.show_toast(msg, ToastKind::Info, window, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, window, cx),
        }
    }

    pub fn redo_last_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.undo_history.redo() {
            Ok(msg) => {
                self.refresh_visible_panes(cx);
                self.show_toast(msg, ToastKind::Info, window, cx);
            }
            Err(err) => self.show_toast(err, ToastKind::Error, window, cx),
        }
    }

    pub fn copy_text_to_clipboard(&mut self, text: &str, notice: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.set_toast_simple(notice, ToastKind::Success, cx);
    }

    /// Copies a single path wrapped in double quotes (`"C:\path\file.ext"`), matching Windows Explorer's "Copy as path".
    pub fn copy_path_to_clipboard(&mut self, raw_path: &str, cx: &mut Context<Self>) {
        let quoted = quote_path_for_clipboard(raw_path);
        self.copy_text_to_clipboard(&quoted, "Path copied", cx);
    }

    /// Copies one or more local paths wrapped in double quotes (newline-separated for multi-select).
    pub fn copy_paths_to_clipboard(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let joined = format_quoted_paths_for_clipboard(paths);
        let notice = if paths.len() > 1 {
            format!("{} paths copied", paths.len())
        } else {
            "Path copied".to_string()
        };
        self.copy_text_to_clipboard(&joined, &notice, cx);
    }

    pub fn create_link_beside(
        &mut self,
        side: PaneSide,
        target: PathBuf,
        hardlink: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = target.parent() else {
            return;
        };
        let suffix = if hardlink { "hardlink" } else { "symlink" };
        let stem = target
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("link");
        let ext = target.extension().and_then(|e| e.to_str());
        let candidate_name = match ext {
            Some(e) if !target.is_dir() => format!("{stem} - {suffix}.{e}"),
            _ => format!("{stem} - {suffix}"),
        };
        let dest = unique_keep_both_path(&parent.join(candidate_name));
        let res = if hardlink {
            create_hardlink(&target, &dest)
        } else {
            create_symlink(&target, &dest)
        };
        match res {
            Ok(()) => {
                let kind_label = if hardlink { "Hardlink" } else { "Symlink" };
                self.set_toast_simple(
                    format!(
                        "Created {kind_label} \"{}\"",
                        dest.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    ToastKind::Info,
                    cx,
                );
                self.refresh_pane(side, window, cx);
            }
            Err(err) => {
                self.set_toast_simple(err, ToastKind::Error, cx);
            }
        }
    }

    pub fn paste_clipboard_as_links(
        &mut self,
        side: PaneSide,
        dest_dir: PathBuf,
        hardlink: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(Some(clip)) = get_clipboard_files() else {
            self.set_toast_simple(
                "Clipboard does not contain local files.",
                ToastKind::Error,
                cx,
            );
            return;
        };
        let mut created = 0usize;
        let mut first_err = None;
        for src in clip.paths {
            let Some(name) = src.file_name() else {
                continue;
            };
            let dest = unique_keep_both_path(&dest_dir.join(name));
            let res = if hardlink {
                create_hardlink(&src, &dest)
            } else {
                create_symlink(&src, &dest)
            };
            match res {
                Ok(()) => created += 1,
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        if created > 0 {
            let label = if hardlink { "hardlink" } else { "symlink" };
            self.set_toast_simple(format!("Created {created} {label}(s)"), ToastKind::Info, cx);
            self.refresh_pane(side, window, cx);
        } else if let Some(err) = first_err {
            self.set_toast_simple(err, ToastKind::Error, cx);
        }
    }
}

fn same_volume(a: &Path, b: &Path) -> bool {
    use std::path::Component;
    match (a.components().next(), b.components().next()) {
        (Some(Component::Prefix(pa)), Some(Component::Prefix(pb))) => pa
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&pb.as_os_str().to_string_lossy()),
        _ => true,
    }
}

fn normalize_path_key(path: &Path) -> String {
    #[cfg(target_os = "windows")]
    {
        let s = path.to_string_lossy().replace('/', "\\");
        let trimmed = if s.len() > 3 {
            s.trim_end_matches('\\')
        } else {
            s.as_str()
        };
        trimmed.to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let s = path.to_string_lossy();
        if s.len() > 1 {
            s.trim_end_matches('/').to_string()
        } else {
            s.into_owned()
        }
    }
}

pub(super) fn paths_same(a: &Path, b: &Path) -> bool {
    normalize_path_key(a) == normalize_path_key(b)
}

pub(super) fn is_same_or_descendant_path(candidate: &Path, ancestor: &Path) -> bool {
    let c = normalize_path_key(candidate);
    let a = normalize_path_key(ancestor);
    if c == a {
        return true;
    }
    #[cfg(target_os = "windows")]
    let sep = '\\';
    #[cfg(not(target_os = "windows"))]
    let sep = '/';

    if a.ends_with(sep) {
        c.starts_with(&a)
    } else {
        c.starts_with(&format!("{a}{sep}"))
    }
}

pub(super) fn filter_effective_transfer_sources(
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dest_dir: &Path,
    ignore_self_nesting: bool,
) -> Vec<PathBuf> {
    sources
        .into_iter()
        .filter(|src| {
            let Some(name) = src.file_name() else {
                return false;
            };
            if kind == TransferKind::Move && paths_same(src, &dest_dir.join(name)) {
                return false;
            }
            if ignore_self_nesting && is_same_or_descendant_path(dest_dir, src) {
                return false;
            }
            true
        })
        .collect()
}

/// Resolves the transfer kind and effective source paths for an incoming native OLE drop.
///
/// Guarantees that dragging a file out of File Manager (e.g. over Chrome) and bringing it back to
/// drop onto its own folder never duplicates the file unless `Ctrl` is explicitly held, while
/// still allowing drops into subfolders, the opposite split pane, and WinRAR/7-Zip extracts.
pub(super) fn resolve_native_drop_transfer(
    sources: Vec<PathBuf>,
    dest_dir: &Path,
    from_self_drag: bool,
    ctrl_held: bool,
    has_stage_dir: bool,
) -> Option<(TransferKind, Vec<PathBuf>)> {
    if sources.is_empty() {
        return None;
    }
    let kind = if from_self_drag && !has_stage_dir {
        if ctrl_held || !same_volume(&sources[0], dest_dir) {
            TransferKind::Copy
        } else {
            TransferKind::Move
        }
    } else {
        TransferKind::Copy
    };

    let filtered: Vec<PathBuf> = if !has_stage_dir && !ctrl_held {
        sources
            .into_iter()
            .filter(|src| {
                let Some(name) = src.file_name() else {
                    return false;
                };
                !paths_same(src, &dest_dir.join(name))
            })
            .collect()
    } else {
        sources
    };

    let effective = filter_effective_transfer_sources(kind, filtered, dest_dir, true);
    if effective.is_empty() {
        None
    } else {
        Some((kind, effective))
    }
}

/// Returns `true` when dropping `sources` into `dest_dir` via internal drag-and-drop
/// would actually move or copy at least one item.
pub fn is_valid_internal_drop_target(sources: &[PathBuf], dest_dir: &Path) -> bool {
    if sources.is_empty() {
        return false;
    }
    let kind = if !same_volume(&sources[0], dest_dir) {
        TransferKind::Copy
    } else {
        TransferKind::Move
    };
    !filter_effective_transfer_sources(kind, sources.to_vec(), dest_dir, true).is_empty()
}

/// Wraps a path string in double quotes (`"..."`) matching Windows Explorer's "Copy as path".
pub(super) fn quote_path_for_clipboard(raw: &str) -> String {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        raw.to_string()
    } else {
        format!("\"{raw}\"")
    }
}

/// Formats one or more local paths wrapped in double quotes (CRLF-separated on Windows).
pub(super) fn format_quoted_paths_for_clipboard(paths: &[PathBuf]) -> String {
    let sep = if cfg!(target_os = "windows") {
        "\r\n"
    } else {
        "\n"
    };
    paths
        .iter()
        .map(|p| quote_path_for_clipboard(&p.display().to_string()))
        .collect::<Vec<_>>()
        .join(sep)
}
