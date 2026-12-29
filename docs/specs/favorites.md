# Favorites

Favorites let the user open a pinned folder with one key. They replace the yazi `g`+letter jumps.

## What it must do

- [x] Use the sidebar's pinned folders as the favorites list. Give every pinned folder a one-character key.
- [x] When a folder is pinned, assign the first free alphanumeric character of its name (lowercase), then the first free letter or digit.
- [x] When a folder is unpinned, release its key.
- [x] When the app itself renames or moves a pinned folder, or a folder that contains a pinned folder, the pin and its key follow to the new path and are saved. This covers single rename (F2), Bulk Rename, Move transfers (cut/paste, drag move) and Group into New Folder, and undo/redo of those (an undo moves the pin back). A pinned folder merged into an existing folder of the same name counts as moved there: its pin follows, or goes when that folder is pinned already. Undo of a merge makes the folder again but leaves the pin on the existing one. A sibling whose path only shares a name prefix (`/a/pin` vs `/a/pin2`) does not follow. Renames made outside the app do not move the pin.
- [x] When the app itself trashes or permanently deletes a pinned folder, or a folder that contains one, the pin and its key are removed and saved. Undoing the Trash restores the folder, not the pin. Undo of New Folder removes a pin on that folder. If Redo moves only some folders to the Trash, remove only their pins and keys. Keep the pins and keys of folders that did not move. After a partial permanent delete, remove pins and keys for deleted subfolders but keep them for surviving folders, including folders the app cannot inspect.
- [x] Persist keys in `config.toml` as `[favorite_keys]` (`key = "path"`). Keys are case-sensitive. Saves from the GUI keep the keys. Reject a key longer than one character with a config error.
- [x] `Ctrl+F` opens the Favorites modal in the normal window. It lists each key, folder name and path. In the Open/Save picker, `Ctrl+F` still focuses the folder filter.
- [x] Show carriage returns (CR) as `␍` and line feeds (LF) as `␊` in pinned folder names in the sidebar, Favorites, and Settings, and in paths shown in Favorites. This changes only the display, not the pin destinations.
- [x] In the modal, a listed key or a click opens that folder in the active pane and closes the modal. Other keys do nothing. `Escape` or a click outside closes it without navigation.
- [x] In the modal, `Up`/`Down`/`Home`/`End` move a highlight and `Enter` opens the highlighted folder. `Delete` unpins it. `Alt+Up`/`Alt+Down` move it up or down in the list, which is also the sidebar order.
- [x] When pins change while Favorites is open, keep the same folder highlighted by path. If it disappears, keep the row or use the last remaining row. An empty list has no highlight. When folders return, highlight the first. This also applies to configuration reloads and changes from another window.
- [x] `/` in the file pane of the normal window focuses the folder filter (previously `Ctrl+F`). The Open/Save picker keeps its original keys, and `/` does nothing there. Typing in the list updates the [quick filter](columns-view.md) without moving focus.
- [x] In the normal window the filter box is visible while focused or non-empty. Escape or a change of folder clears and hides it. Enter in the field has no effect. A filter that hides the selected items drops them from the selection; it does not select others. The Open/Save picker always shows it.
- [x] Ctrl+L and Tab completion keep the end of a long path visible in the address bar.

If a file operation changes pins but the preference save fails, the app keeps the previous pins and keys. The completed file operation stays in effect. See [Configuration](../../README.md#configuration).

## Implementation inventory

- `crates/file-manager-core/src/settings/sidebar.rs` — key assignment, lookup, normalization, pin rewrite/removal after app moves/deletes, and tests.
- `crates/file-manager-core/src/config_toml/{parse,render}.rs` — `[favorite_keys]` persistence and round-trip tests.
- `crates/file-manager-app/src/ui/workspace/favorites.rs` — opening the modal, key handling, navigation, `/` filter focus.
- `crates/file-manager-app/src/ui/modals/favorites.rs` — modal card.

## Verification

Private display, 2026-12-09: with alpha, beta, gamma pinned, `Down`, `Alt+Down` gave alpha, gamma, beta. `Alt+Up` twice put beta first. `Delete` unpinned beta; config.toml kept alpha and gamma, and the folder stayed on disk. `Enter` opened alpha.


Private display (`scripts/smoke.sh`), 2026-12-08:
- `Ctrl+F` listed `b beta` (assigned) and `G gamma` (from config). `G` opened gamma.
- `f` and `g` type-ahead still selected `ftest.txt` and `gtest.txt`. `/` then `bet` filtered the list to beta.
- An unbound key kept the modal open, and `Escape` closed it.
- With the owner's config, `m` opened `/mnt`.
- Real-portal picker cases were unchanged: single, multiple, directory, save, save-files and cancel. In picker mode, `Ctrl+F` then `sub` filtered the list to `sub`. `/` did not focus the filter; type-ahead `b` then Enter returned `b.txt`.
