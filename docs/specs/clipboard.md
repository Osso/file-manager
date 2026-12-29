# Linux file clipboard

The Linux file clipboard exchanges local file paths and copy or cut intent with other Wayland applications. The implementation is in `crates/file-manager-platform/src/clipboard.rs`.

## What it must do

- [x] Copy and cut the selected local paths with `Ctrl+C` and `Ctrl+X`; `Ctrl+V` adds a copy or move to the transfer queue. Test: [private keyboard smoke test](#private-keyboard-smoke-test).
- [x] When a move finishes, clear remaining Cut indicators only for paths reported missing at or within the move sources. Keep indicators for unrelated paths, skipped items that still exist, and paths that report a different error. Cut/Paste clears the indicators before it queues the move. Cleanup test: `moving_one_folder_keeps_unrelated_inaccessible_and_skipped_cut_items`.
- [x] A cut item that a drag moved before the paste is left out of the paste, so another item now at its old path stays. If no cut item is left, a message asks to cut again. Test: `moving_one_folder_keeps_unrelated_inaccessible_and_skipped_cut_items`.
- [x] When pasting into the same parent folder, including through a symlink or bind-mount alias, Copy creates a numbered sibling and Move does nothing. Neither prompts for a conflict. Test: `bind_mounted_self_targets_are_refused`.
- [x] Pasting cut files into another folder empties the system clipboard, so a second `Ctrl+V` finds no files. Test: [private keyboard smoke test](#private-keyboard-smoke-test).
- [x] Offer `x-special/gnome-copied-files`, `text/uri-list`, and `application/x-kde-cutselection` on the system clipboard. Test: `private_wayland_round_trip` (round-trip mode).
- [x] Offer `text/plain;charset=utf-8` and `text/plain` only when every path is UTF-8 without a carriage return (`\r`) or line feed (`\n`). Otherwise, offer only the three file formats above. A trailing `\r` would merge with the next separator into a CRLF line ending. File URIs preserve both bytes. Tests: `encodes_interoperable_formats`, `carriage_returns_survive_file_copy_without_ambiguous_text`, `private_wayland_round_trip`.
- [x] Copy Path (and Copy Folder Path, Copy Path of Selection) copies plain paths, one per line. A path that is not UTF-8 or contains `\r` or `\n` is refused: nothing is copied and an error toast names it. Test: `copy_path_refuses_a_path_it_cannot_copy_as_it_is`.
- [x] Encode absolute local paths as file URIs for the GNOME and URI-list formats. Include copy or cut intent in the GNOME format and `0` or `1` in the KDE format. Test: `encodes_interoperable_formats`, `preserves_non_utf8_file_names_in_uris`.
- [x] On paste, prefer the GNOME format when it is available. Only if it is absent, read the URI list and use the KDE cut flag; an absent or non-`1` flag means copy. An invalid GNOME payload does not cause a URI-list retry. Test: `paste_prefers_gnome_then_uri_list_with_kde_flag_and_ignores_plain_text`.
- [x] If the clipboard changes between the read of the URI list and a set KDE cut flag, move nothing and show an error. Test: `a_cut_that_replaces_a_copy_during_the_read_moves_nothing`.
- [x] Accept local file URIs, including `localhost` and the `file:/path` form without an authority, and ignore unsupported or invalid URIs. Test: `parses_only_local_file_uris`, `preserves_non_utf8_file_names_in_uris`.
- [x] Do not treat plain text as a file list on paste. Test: `paste_prefers_gnome_then_uri_list_with_kde_flag_and_ignores_plain_text`.
- [x] Report an error if Wayland data-control is unavailable. Test: `private_wayland_round_trip` (`missing-data-control` mode).
- [x] Report an empty or unsupported file clipboard as containing no files. Test: [private keyboard smoke test](#private-keyboard-smoke-test).
- [x] Report an error when a clipboard worker or a clipboard data read does not finish before its deadline. Test: `clipboard_operation_returns_at_deadline_when_compositor_hangs`, `read_times_out_if_sender_keeps_pipe_open`.
- [x] Limit the wait for a clipboard read or write to two seconds. Test: `unresponsive_compositor_times_out_and_refuses_overlapping_calls`.
- [x] Reject a new read or write while a previous one of the same kind is still in progress. This includes clearing the clipboard during a pending write. Test: `unresponsive_compositor_times_out_and_refuses_overlapping_calls`.

File copies and moves from Paste follow the shared [late destination conflict rules](drag-drop.md#late-destination-conflicts) and [transfer completion rules](drag-drop.md#transfer-completion).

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

- `crates/file-manager-app/src/ui/workspace/context_actions.rs` — Copy Path preserves spaces and refuses invalid text or line breaks.
- `crates/file-manager-app/src/ui/workspace/transfers/cut_marks.rs` — a partial move, an inaccessible item and an unrelated path.
- `crates/file-manager-platform/src/clipboard.rs` — format encoding and parsing unit tests; ignored private Wayland integration test.
- `crates/file-manager-platform/tests/clipboard_deadline.rs` — `unresponsive_compositor_times_out_and_refuses_overlapping_calls` checks the public `get` and `set` deadlines and rejection of repeated reads, repeated writes, and a clear while a write is pending, using a private unresponsive Wayland socket.
- Run the ignored Wayland test only in the private smoke session, for example:
  `scripts/smoke.sh target/release/file-manager /tmp /tmp/claude/cb "rt:@env FILE_MANAGER_CLIPBOARD_SMOKE=round-trip <platform test binary> --ignored --exact clipboard::linux::tests::private_wayland_round_trip"`.
  Its output goes to `/tmp/claude/cb/01-rt.txt`.

- To test missing data-control, run the same test with `FILE_MANAGER_CLIPBOARD_SMOKE=missing-data-control` on the private outer Cage socket, not the nested Niri socket. Confirm both read and write errors name the unsupported protocol and the test reports `1 passed`.

### Private keyboard smoke test

Run these checks only inside `scripts/smoke.sh`. Use Details view in a fresh folder with `source.txt` and an empty `dest` folder. Read the private selection with `wl-paste -n -t x-special/gnome-copied-files`.

1. Press `End`, then `Ctrl+C`. Check for `copy` followed by the file URI of `source.txt`.
2. Press `Ctrl+V`. Check that `source (2).txt` appears and is selected.
3. Press `Ctrl+X`. Check for `cut` followed by the URI ending in `source%20(2).txt`.
4. Press `Home`, `Enter`, then `Ctrl+V`. Check that the numbered file moved to `dest`, the original stayed in place and their contents match. `wl-paste --list-types` must report an empty clipboard.
5. Press `Ctrl+V` again. Repeat with only `text/plain` on the clipboard. Both attempts must show “Clipboard does not contain files.” without creating another file.
