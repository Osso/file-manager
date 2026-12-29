//! Each area's background events, dispatched to their handlers.

use super::*;

/// The dispatch of each area's events.
impl Workspace {
    pub(super) fn handle_listing_event(
        &mut self,
        event: ListingEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListingEvent::ColumnLoaded {
                tab_id,
                pane_id,
                column,
                generation,
                content,
            } => {
                self.apply_column_result(tab_id, pane_id, column, generation, content, cx);
            }
            ListingEvent::PaneWatched {
                tab_id,
                ticket,
                watcher,
            } => self.apply_pane_watch(tab_id, ticket, watcher, cx),
            ListingEvent::ColumnWatched {
                tab_id,
                column,
                generation,
                watcher,
            } => self.apply_column_watch(tab_id, column, generation, watcher, cx),
            ListingEvent::ColumnFolderChanged { tab_id, column } => {
                self.reload_column(tab_id, column);
            }
            ListingEvent::DirectoryLoaded {
                tab_id,
                generation,
                sort,
                result,
            } => self.apply_directory_loaded(tab_id, generation, sort, result, window, cx),
            ListingEvent::DirectoryChanged { tab_id, directory } => {
                self.reload_changed_directory(tab_id, directory, window, cx)
            }
            ListingEvent::FolderSizesReady {
                tab_id,
                generation,
                sizes,
            } => self.apply_folder_sizes(tab_id, generation, sizes, cx),
        }
    }

    pub(super) fn handle_drive_event(
        &mut self,
        event: DriveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DriveEvent::UnmountFinished {
                mount_point,
                moved,
                result,
            } => self.apply_unmount_result(&mount_point, moved, result, window, cx),
            DriveEvent::MountsChanged(points) => self.reload_panes_on_mounts(&points, cx),
            DriveEvent::VolumesListed {
                started,
                volumes,
                unmounted,
            } => self.apply_volumes_listed(started, volumes, unmounted, cx),
            DriveEvent::MountFinished { tab_id, result } => {
                self.apply_mount_result(tab_id, result, window, cx)
            }
        }
    }

    pub(super) fn handle_trash_event(&mut self, event: TrashEvent, cx: &mut Context<Self>) {
        match event {
            TrashEvent::Loaded { generation, result } => {
                self.apply_trash_loaded(generation, result, cx)
            }
            TrashEvent::EmptyProgress(progress) => {
                self.trash_emptying = Some(progress);
                cx.notify();
            }
            TrashEvent::EmptyDone { result } => {
                self.trash_emptying = None;
                self.show_result_toast(result, ToastKind::Info, cx);
                self.refresh_trash_items(cx);
                self.relist_drives();
            }
            TrashEvent::ActionDone { result } => {
                self.show_result_toast(result, ToastKind::Info, cx);
                self.refresh_trash_items(cx);
                self.relist_drives();
            }
        }
    }

    pub(super) fn handle_media_event(
        &mut self,
        event: MediaEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            MediaEvent::ThumbnailReady { key, image } => {
                self.apply_thumbnail(key, image, window, cx)
            }
            MediaEvent::SystemIconReady {
                generation,
                key,
                image,
            } => self.apply_system_icon(generation, key, image, window, cx),
            MediaEvent::PreviewReady {
                generation,
                location,
                payload,
            } => self.apply_preview_result(generation, location, payload, window, cx),
            MediaEvent::PdfPageReady {
                generation,
                location,
                page_index,
                result,
            } => self.apply_pdf_page_result(generation, location, page_index, result, cx),
            MediaEvent::VideoNotify { generation, notify } => {
                self.apply_video_notification(generation, notify, window, cx)
            }
        }
    }

    pub(super) fn handle_disk_event(&mut self, event: DiskEvent, cx: &mut Context<Self>) {
        match event {
            DiskEvent::Scan { generation, event } => {
                self.apply_disk_scan_event(generation, event, cx)
            }
            DiskEvent::PickedFolder { generation, res } => match res {
                Ok(Some(_)) if generation != self.disk_analyzer.scan_generation => {}
                Ok(Some(folder)) => self.start_disk_scan(DiskScanTarget::Folder(folder), cx),
                Ok(None) => {}
                Err(err) => self.show_toast(err, ToastKind::Error, cx),
            },
            DiskEvent::TrashFinished {
                path,
                name,
                permanent,
                undo,
                deleted,
                result,
            } => {
                if let Some(undo) = undo {
                    self.record_trash_action(undo, cx);
                } else if permanent {
                    // `deleted` holds what the worker actually removed, so a
                    // partly failed permanent delete still drops its pins.
                    self.forget_pins_after_deletes(&deleted, cx);
                    self.relist_drives();
                }
                self.apply_disk_trash_result((path, name), permanent, result, cx)
            }
        }
    }

    /// A shell operation ended: refreshes the pane when asked, then its message, if any.
    pub(super) fn finish_shell_op(
        &mut self,
        result: Result<Option<String>, String>,
        refresh: bool,
        cx: &mut Context<Self>,
    ) {
        if refresh {
            self.refresh_pane(cx);
        }
        match result {
            Ok(Some(msg)) => self.show_toast(msg, ToastKind::Success, cx),
            Ok(None) => {}
            Err(err) => self.show_toast(err, ToastKind::Error, cx),
        }
    }
}
