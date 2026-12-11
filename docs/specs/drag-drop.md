# Drag and drop

Dragging files inside the app moves them into the drop target folder. Holding Ctrl at the
drop copies instead; the drag badge names the operation and follows Ctrl while dragging.
Files dropped from other apps always copy. The implementation is in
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
- [x] The drag badge shows "Move: …" or "Copy: …" and follows Ctrl while dragging.
- [x] Files dropped from other apps (external drops) stay a copy.
- [x] Dropping into the source folder itself, onto the folder itself, or into a descendant
  of a dragged folder does nothing; with Ctrl held, a same-folder drop copies (the
  self-nesting guard still applies). Test:
  `ignores_dropping_items_back_into_same_directory_or_self`.
- [x] Sidebar places (pinned folders, Quick Access entries, drives, GTK bookmarks) accept
  drops into their folder with the same move/copy rule and the sidebar hover tint; a place
  whose folder is missing accepts nothing.
- [x] Tabs accept drops into the tab's current folder with the same rule, only when the tab
  shows a local folder that exists.
- [ ] Archive members dragged out of a browsed archive extract into the drop folder.

## How it works

- [Drag and drop architecture](../wiki/systems/drag-drop.md) (not yet written).

## Implementation inventory

- `crates/file-manager-app/src/ui/workspace/transfers.rs` — `drop_kind`,
  `filter_effective_transfer_sources`, `is_valid_internal_drop_target`,
  `handle_dropped_paths`.
- `crates/file-manager-app/src/ui/views/drag.rs` — drag sources and badge,
  `folder_drop_target` (entry rows and the pane background), `place_drop_target`
  (sidebar places and tabs).
- `crates/file-manager-app/src/ui/workspace/selection.rs` — keeps Ctrl state in step while
  dragging.
- `crates/file-manager-app/src/ui/sidebar.rs` — places pass their folder to
  `place_drop_target`.
- `crates/file-manager-app/src/ui/header.rs` — tabs pass their current folder.

## Tests asserting this spec

- `crates/file-manager-app/src/ui/workspace/tests.rs` —
  `ignores_dropping_items_back_into_same_directory_or_self`.

## Known gaps (current cycle)

- [ ] Sidebar places and tabs as drop targets are wired and compile-checked, not yet
  exercised by a headless drag (the harness drag helper reaches pane rows first).

## Out of scope

- Shift-held drops (force move) and asking per drop: the user rule is Move, or Copy with
  Ctrl.
- Dropping onto Trash, Search, Disk Analyzer or archive tabs: no folder to receive files.
