# Linux file clipboard

The Linux file clipboard exchanges local file paths and copy or cut intent with other Wayland applications. The implementation is in `crates/file-manager-platform/src/clipboard.rs`.

## What it must do

- [ ] Copy and cut the selected local paths with `Ctrl+C` and `Ctrl+X`; `Ctrl+V` adds a copy or move to the transfer queue.
- [x] When a move finishes, clear remaining Cut indicators only for paths reported missing at or within the move sources. Keep indicators for unrelated paths, skipped items that still exist, and paths that report a different error. Cut/Paste clears the indicators before it queues the move. Cleanup test: `moving_one_folder_keeps_unrelated_inaccessible_and_skipped_cut_items`.
- [x] When pasting into the same parent folder, including through a symlink or bind-mount alias, Copy creates a numbered sibling and Move does nothing. Neither prompts for a conflict. Test: `bind_mounted_self_targets_are_refused`.
- [ ] Pasting cut files empties the system clipboard, so a second `Ctrl+V` finds no files (as in Nautilus). Checked by hand with `scripts/smoke.sh`.
- [x] Offer `x-special/gnome-copied-files`, `text/uri-list`, `application/x-kde-cutselection`, `text/plain;charset=utf-8`, and `text/plain` on the system clipboard. Test: `private_wayland_round_trip` (round-trip mode).
- [x] Offer the two plain-text formats only when every path is UTF-8 without a line break; other names would be written as different paths. Test: `encodes_interoperable_formats`.
- [x] Copy Path (and Copy Folder Path, Copy Path of Selection) copies plain paths, one per line. A path that is not UTF-8 or holds a line break is refused: nothing is copied and an error toast names it. Test: `copy_path_refuses_a_path_it_cannot_copy_as_it_is`.
- [x] Encode absolute local paths as file URIs for the GNOME and URI-list formats. Include copy or cut intent in the GNOME format and `0` or `1` in the KDE format. Test: `encodes_interoperable_formats`, `preserves_non_utf8_file_names_in_uris`.
- [x] On paste, prefer the GNOME format when it is available. Only if it is absent, read the URI list and use the KDE cut flag; an absent or non-`1` flag means copy. An invalid GNOME payload does not cause a URI-list retry. Test: `paste_prefers_gnome_then_uri_list_with_kde_flag_and_ignores_plain_text`.
- [x] Accept local file URIs, including `localhost` and the `file:/path` form without an authority, and ignore unsupported or invalid URIs. Test: `parses_only_local_file_uris`, `preserves_non_utf8_file_names_in_uris`.
- [x] Do not treat plain text as a file list on paste. Test: `paste_prefers_gnome_then_uri_list_with_kde_flag_and_ignores_plain_text`.
- [ ] Report an error if Wayland data-control is unavailable. Report an empty or unsupported file clipboard as containing no files.
- [x] Report an error when a clipboard worker or a clipboard data read does not finish before its deadline. Test: `clipboard_operation_returns_at_deadline_when_compositor_hangs`, `read_times_out_if_sender_keeps_pipe_open`.
- [x] Limit the wait for a clipboard read or write to two seconds. Test: `unresponsive_compositor_times_out_and_refuses_overlapping_calls`.
- [x] Reject a new read or write while a previous one of the same kind is still in progress. This includes clearing the clipboard during a pending write. Test: `unresponsive_compositor_times_out_and_refuses_overlapping_calls`.

File copies and moves from Paste follow the shared [late destination conflict rules](drag-drop.md#late-destination-conflicts).

## How it works

- [Clipboard architecture](../wiki/systems/clipboard.md) (not yet written).

## Implementation inventory

- `crates/file-manager-platform/src/clipboard.rs` — Wayland clipboard formats, reads, writes, and timeouts.
- `crates/file-manager-platform/src/linux_desktop.rs` — File URI conversion.
- `crates/file-manager-app/src/app_startup.rs` — keyboard bindings.
- `crates/file-manager-app/src/ui/workspace/transfers.rs` — clipboard actions and transfer queue.
- `crates/file-manager-app/src/ui/workspace/transfers/cut_marks.rs` — shared Cut indicators and move cleanup.
- `crates/file-manager-app/src/ui/workspace/selection.rs` — selected local paths.
- `crates/file-manager-app/src/ui/workspace/render.rs` — workspace action handlers.

## Tests asserting this spec

- `crates/file-manager-app/src/ui/workspace/transfers/cut_marks.rs` — a partial move, an inaccessible item and an unrelated path.
- `crates/file-manager-platform/src/clipboard.rs` — format encoding and parsing unit tests; ignored private Wayland integration test.
- `crates/file-manager-platform/tests/clipboard_deadline.rs` — `unresponsive_compositor_times_out_and_refuses_overlapping_calls` checks the public `get` and `set` deadlines and rejection of repeated reads, repeated writes, and a clear while a write is pending, using a private unresponsive Wayland socket.
- Run the ignored Wayland test only in the private smoke session, for example:
  `scripts/smoke.sh target/release/file-manager /tmp /tmp/claude/cb "rt:@env FILE_MANAGER_CLIPBOARD_SMOKE=round-trip <platform test binary> --ignored --exact clipboard::linux::tests::private_wayland_round_trip"`.
  Its output goes to `/tmp/claude/cb/01-rt.txt`.

## Known gaps (current cycle)

- [ ] No test checks the keyboard shortcuts and the resulting clipboard and transfer actions together.
- [ ] The error test for unavailable Wayland data-control requires a private compositor and has not been verified in this audit.
- [ ] No test checks the no-files message for an empty or unsupported clipboard.
