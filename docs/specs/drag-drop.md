# Drag and drop

Dragging local files inside the app moves them into the target folder. Holding Ctrl at the
drop copies instead. Dropping archive members into a folder extracts them. Files from
other apps copy into folders. The sidebar Trash row moves files to Trash instead. The implementation is in
`crates/file-manager-app/src/ui/workspace/transfers.rs` (the move/copy decision) and
`crates/file-manager-app/src/ui/views/drag.rs` (drag sources, the badge and drop targets).

## What it must do

- [x] An internal drag onto a folder moves, on every filesystem: the target filesystem
  never changes the result (this replaces the 2026-12-09 st_dev same-drive rule).
  Test: `ignores_dropping_items_back_into_same_directory_or_self` (`/proc` sources and
  targets count as moves).
- [x] Ctrl held at the moment of the drop copies; without Ctrl the drop moves. One pure
  decision, `drop_kind(control_held)`, feeds the drop, the hover highlight and the badge.
  Test: `ignores_dropping_items_back_into_same_directory_or_self`.
- [x] The local file drag badge shows "Move: …" or "Copy: …" and follows Ctrl. The archive badge shows "Extract …" with or without Ctrl.
- [x] Dragging a selected path carries the selected paths in visible order, including
  duplicates. This also applies to an unselected row for the same path. A path outside
  the selection travels alone. Archive drags use only members of that archive and
  distinguish stored names that display alike.
- [x] Files dropped from other apps into a folder always copy.
- [x] Dropping into the source folder itself, onto the folder itself, or into a descendant
  of a dragged folder does nothing; with Ctrl held, a same-folder drop copies (the
  self-nesting guard still applies). Test:
  `ignores_dropping_items_back_into_same_directory_or_self`.
- [x] A mixed internal drop highlights a folder if any source is eligible. The drop keeps eligible sources in their original order, including duplicates. Test: `a_mixed_drop_keeps_eligible_sources_in_order`.
- [x] Copy and Move refuse to place or merge a folder into itself or a descendant
  through a bind mount before asking about file conflicts there. This includes a nested
  folder in the destination that leads back into the original source. Other entries
  still transfer.
  Test: `bind_mounted_self_targets_are_refused`.
- [x] Sidebar places (pinned folders, Quick Access entries, drives, GTK bookmarks) accept
  drops into their folder with the same move/copy rule and the sidebar hover tint; a place
  whose folder is missing accepts nothing.
  Test: `sidebar_drop_destination_follows_folder_availability` (missing path, folder,
  and regular file).
- [x] For a file drop on an active target, report the path and reason if the destination
  becomes inaccessible, goes missing or changes into a file. Test:
  `failed_transfers_distinguish_locked_missing_and_nonfolder_destinations`.
- [x] The sidebar Home row accepts drops into the home folder with the same move/copy rule
  and hover tint as a pinned place.
- [x] The sidebar Trash row accepts internal and external drops and moves the dropped
  items to the Trash, undoable like Delete/Move to Trash; Ctrl changes nothing. Archive
  members dragged out of an archive are not trashable. Test:
  `a_trash_drop_trashes_every_named_source_and_nothing_else`.
- [x] Tabs accept drops into the tab's current folder with the same rule, only when the tab
  shows a local folder that exists.
- [x] Dragging archive members onto a local folder tab or a sidebar folder extracts
  the dragged member or its selection into that folder, with or without Ctrl. Keep the archive intact
  and use the normal extraction conflict prompt. Missing folders, Trash and tabs that
  do not show a local folder are not extraction targets.
- [x] If Overwrite or Overwrite All would replace the source archive, stop extraction
  with an error. Keep earlier extracted files. Skip, Keep Both and Cancel remain available.
  An archive or folder name containing `password` or `ARCHIVE_PASSWORD_REQUIRED:`
  must not change this error into a password prompt.

### Late destination conflicts

These rules apply to file copies and moves, not archive extraction.

- [x] If overlapping transfers in the same File Manager process both find the same
  destination path free, the last to place its file wins without a prompt, as long as
  the file from the first transfer has not been replaced.
- [x] Any other file that appears at a previously free destination, including a file
  placed by a separate File Manager process, goes through normal conflict handling.
  Apply to all, Overwrite, and type mismatch behavior do not change.
- [x] If a Keep Both suffix is taken before placement, use the next free suffix without
  moving the competing file to Trash. Undo follows the name used for the copy or move.

### Transfer completion

- [x] Only the `Finished` event carries the accumulated `permissions_not_kept` paths,
  in order and with duplicates. Every `Progress` event carries an empty list.
  Test: `permissions_not_kept_only_on_finished_events`.
- [x] When Copy or Move ends, refresh affected folder sizes automatically in the same
  File Manager process, including in other windows when folder size calculation is on.
  This covers the destination, the source side of a move, folders changed by a merge,
  and their ancestors. For external changes inside subfolders, press F5 to refresh.
  Private two-window test: copying 80 B into a 20 B folder showed 100 B before F5
  for direct, nested and merged copies. Moving 80 B changed 100 B to 20 B at the
  source and 10 B to 90 B at the destination.

## How it works

- [Drag and drop architecture](../wiki/systems/drag-drop.md) (not yet written).

## Implementation inventory

- `crates/file-manager-ops/src/queue.rs` — destination checks at drop time and when the transfer starts.
- `crates/file-manager-app/src/ui/workspace/transfers.rs` — `drop_kind`,
  `drop_sources`, `clipboard_sources`, `is_valid_internal_drop_target`,
  `handle_dropped_paths`, `trash_drop_sources`, `is_valid_trash_drop_target`.
- `crates/file-manager-app/src/ui/workspace/file_operations.rs` — `trash_paths` (the shared
  undoable trash action behind Delete/Move to Trash and a Trash-row drop).
- `crates/file-manager-app/src/ui/views/drag.rs` — drag sources and badge,
  `folder_drop_target` (entry rows, pane background, sidebar places and tabs),
  `trash_drop_target` (the sidebar Trash row).
- `crates/file-manager-app/src/ui/workspace/archives.rs` — `extract_dropped_entries`
  checks that the drop destination is an existing folder, then starts extraction of the
  dragged members with the normal extraction conflict dialog.
- `crates/file-manager-vfs/src/archive/extract.rs` — rejects a conflict resolution that
  would replace the source archive or its backing file. Extraction stops with an error
  and keeps items written before that error.
- `crates/file-manager-app/src/ui/workspace/selection.rs` — keeps Ctrl state in step while
  dragging.
- `crates/file-manager-app/src/ui/sidebar.rs` — places pass their folder to
  `folder_drop_target`; Home passes the home folder the same way; Trash passes no folder.
- `crates/file-manager-app/src/ui/header.rs` — tabs pass their current folder.

## Tests asserting this spec

- `crates/file-manager-app/src/ui/views/drag/tests.rs` — drag selection order, duplicates,
  single items and archive member identity.
- `crates/file-manager-ops/src/queue/tests/late_files.rs` — late outside files, overlapping
  transfers, and replacement of the first transfer's file.
- `crates/file-manager-ops/src/queue/tests/late_keep_both.rs` — a late suffix conflict
  and undo for copy and move.
- `crates/file-manager-ops/src/queue/tests.rs` —
  `failed_transfers_distinguish_locked_missing_and_nonfolder_destinations`.
- `crates/file-manager-app/src/ui/workspace/tests.rs` —
  `ignores_dropping_items_back_into_same_directory_or_self`,
  `a_trash_drop_trashes_every_named_source_and_nothing_else`.
- `crates/file-manager-vfs/src/archive/member_clash_tests.rs` — VFS extraction tests:
  - `overwriting_own_source_archive_via_aliases_errors_and_preserves_it` — refuses
    replacement through symlink aliases and preserves the archive bytes.
  - `overwrite_replaces_a_separate_hard_link_but_not_the_source_archive` — permits
    replacement of a separate hard link but refuses replacement of the source entry.
  - `skip_and_keep_both_leave_own_source_archive_intact` — Skip writes nothing;
    Keep Both writes to a sibling path. Neither changes the archive bytes.
  - `a_password_marker_in_a_filename_does_not_request_a_password` and
    `a_sevenz_source_conflict_in_a_password_folder_is_not_a_password_request` —
    a password-like ZIP filename or 7z parent folder does not turn a source archive
    conflict into a password request.
- `crates/file-manager-vfs/src/archive/extract_cancel_tests.rs` — 7z cancellation:
  - `cancelling_a_7z_before_writing_or_at_a_conflict_reports_cancellation` — early
    cancellation creates no output folder; cancellation at a conflict preserves the
    existing file and does not extract the next entry.
  - `cancel_inside_a_7z_file_removes_the_partial_file` — cancellation leaves no
    partial output and preserves the existing file.

### Private display checks

- In Details, select `b.txt` and `c.txt` from three files. Drag `b.txt` onto another
  local folder tab. Repeat with a pinned folder. Only `a.txt` remains at the source;
  the target contains both selected files with their original bytes.
- Drag a single file onto Home and a GTK bookmark in separate runs. Each receives
  the file. A missing pin rejects the drop and leaves the source intact.
- Repeat the two-item drag from a browsed ZIP onto a folder tab and a pin. Only
  the selected files appear. Ctrl keeps the **Extract** badge for archive items and
  shows **Copy** for local items. A missing pin, the archive tab and Trash accept no
  archive members.
- In Compact, select `alpha.txt` and `beta.txt`. Drag `alpha.txt` onto Home. Both files arrive. Repeat from the same initial selection but drag `gamma.txt`. Only `gamma.txt` arrives. Check local moves with Undo and ZIP extraction with unchanged archive bytes.
- Drop a ZIP member named `archive.zip` beside its own `archive.zip`. Overwrite and
  Overwrite All report an error without changing the ZIP bytes. An earlier file written
  with Overwrite All stays. Keep Both writes `archive (2).zip`; Skip continues with the
  next file; Cancel stops.

## Out of scope

- Shift-held drops (force move) and asking per drop: the user rule is Move, or Copy with
  Ctrl.
- Dropping onto Search, Disk Analyzer or archive tabs: no folder to receive files.
  The sidebar Trash row is a separate target, as described above.
