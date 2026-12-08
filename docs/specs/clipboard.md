# Linux file clipboard

The Linux file clipboard exchanges local file paths and copy or cut intent with other Wayland applications. The implementation is in `crates/file-manager-platform/src/clipboard.rs`.

## What it must do

- [ ] Copy and cut the selected local paths with `Ctrl+C` and `Ctrl+X`; `Ctrl+V` adds a copy or move to the transfer queue.
- [ ] Offer `x-special/gnome-copied-files`, `text/uri-list`, `application/x-kde-cutselection`, `text/plain;charset=utf-8`, and `text/plain` on the system clipboard.
- [ ] Encode absolute local paths as file URIs for the GNOME and URI-list formats. Include copy or cut intent in the GNOME format and `0` or `1` in the KDE format.
- [ ] On paste, prefer the GNOME format when it is available. Only if it is absent, read the URI list and use the KDE cut flag; an absent or non-`1` flag means copy. An invalid GNOME payload does not cause a URI-list retry.
- [ ] Accept local file URIs, including `localhost`, and ignore unsupported or invalid URIs. Do not treat plain text as a file list on paste.
- [ ] Report an error if Wayland data-control is unavailable. Report an empty or unsupported file clipboard as containing no files.
- [x] Limit a clipboard read or write to two seconds and report an error on timeout. Reject a new read or write while a previous one of the same kind is still in progress. Test: `clipboard_operation_returns_at_deadline_when_compositor_hangs`.

## How it works

- [Clipboard architecture](../wiki/systems/clipboard.md) (not yet written).

## Implementation inventory

- `crates/file-manager-platform/src/clipboard.rs` — Wayland clipboard formats and reads.
- `crates/file-manager-app/src/app_startup.rs` — keyboard bindings.
- `crates/file-manager-app/src/ui/workspace/transfers.rs` — clipboard actions and transfer queue.
- `crates/file-manager-app/src/ui/workspace/render.rs` — workspace action handlers.

## Tests asserting this spec

- `crates/file-manager-platform/src/clipboard.rs` — format encoding and parsing unit tests; ignored private Wayland integration test.

## Known gaps (current cycle)

- [ ] The contract bullets remain unchecked until their backing tests are verified. The Wayland integration test requires a private compositor.

## Out of scope

- Windows clipboard behavior: this spec covers Linux only.
