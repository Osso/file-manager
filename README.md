# file-manager

file-manager is a Linux-focused file explorer derived from [Textic/TExplorer](https://github.com/Textic/TExplorer), licensed under the [MIT License](LICENSE). It is a Rust file explorer built with GPUI. Its default local view uses keyboard-driven Miller columns: parent directory, current directory, and preview.

Build this fork from source on Linux. It supports Linux only; the upstream Windows code was removed.

## Features

- Browse local files with Columns, Details, Grid, or Compact views. If File Manager cannot read the names in a folder, it shows an error instead of an incomplete listing. Press F5 to retry. Files that vanish individually are still skipped. If a folder opens without read permission and its parent can be watched, its listing reloads when you regain access.
- After Grid determines which tiles to draw for a frame, File Manager cancels queued thumbnail lookups for items it no longer needs to draw. Lookups that already started finish and their results go into the cache. Cancellation does not count as a missing thumbnail, so Grid can retry when the item returns. This does not cancel Quick Look or system icon lookups.
- Thumbnails come from the shared Freedesktop cache (`$XDG_CACHE_HOME/thumbnails`, normally `~/.cache/thumbnails`) when another app or an earlier session made a current one. When File Manager decodes an image larger than the cache size, it saves a 128 px (`normal`) or 256 px (`large`) PNG there with the `Thumb::URI` and `Thumb::MTime` stamps, so later sessions and other apps can reuse it. A changed file gets a new thumbnail. For a 3D model (`model/*` types, such as `.glb`) without a current thumbnail, File Manager runs an installed thumbnailer that lists the type in `thumbnailers/*.thumbnailer` of the XDG data folders, for example F3D's, and saves its 256 px picture there. Two threads do this apart from other thumbnails, without a file size limit; a run that takes more than 30 s is stopped. Quick Look and the Columns preview show the same picture; a model in a text format, such as `.gltf` or `.obj`, shows its text there.
- Single-line file labels, folder tabs, breadcrumbs, and Disk Analyzer labels show carriage returns as `␍` and line feeds as `␊`. The underlying names and paths do not change.
- **Group** in the toolbar opens a menu: No Grouping, Type or Date Modified. The button shows the grouping in effect.
- Each mounted drive in the sidebar shows its free and total space, such as `112 GiB free of 476 GiB`, and a usage bar. A network share that does not answer within 2 seconds says "Not responding".
- The sidebar marks one row as the current place: the nearest shown folder or drive that contains the open folder. **Settings** is at the bottom of the sidebar; `Ctrl+,` opens it also when the sidebar is hidden. It covers the whole window; **Done**, `Escape` or `Ctrl+,` closes it.
- Screen readers and agents can find and press file rows, tabs, path segments, sidebar places, menu items and search results by name (AT-SPI). The first press on a file selects it and the second opens it. A search result opens at the first press.
- Group by Date Modified puts files without a known date in the last group, **Unknown date**. Known date groups follow the Modified sort direction. Dates before 1970 are valid, and future dates stay in **Today**.
- If File Manager detects that a tab’s local folder was deleted, the tab moves to the nearest parent that still exists. This also applies when you first select a restored tab. Back skips the deleted folder.
- Open more windows (`file-manager --new-window`). All windows share settings and pinned folders: a change you save in one window appears in the others at once. At the next start, File Manager uses the saved session to restore open windows and their tabs. It does not restore a window you closed while others stayed open. A tab whose folder is not there, for example on a drive that is not mounted, shows the nearest folder above it; the session keeps the saved folder for the next start until you go to another folder in that tab. If `session.json` contains invalid UTF-8, File Manager does not restore that session. It renames the file to `session.json.invalid` or reports that the rename failed. The JSON v2 session file does not store locations with invalid UTF-8. For example, a tab open in an archive whose filename contains invalid UTF-8 saves the archive’s parent folder instead.
- One toolbar with the path bar spans the full window width above the sidebar.
- When you drag to reorder Quick Access folders, missing folders keep their saved positions for when they are available again.
- Set the Interface Size (Smallest, Small, Normal, Big, Biggest) in Settings → Appearance. It scales text, the toolbar, buttons, rows and icons.
- Preview files with QuickLook. If QuickLook cannot count a folder's items, it shows a read error instead of an item count. Refresh the active pane or reopen QuickLook to update a local folder summary or retry a failed local read. PDFs need poppler (`pdfinfo`, `pdftoppm`). Videos play with sound (`ffmpeg` and `ffprobe` required; sound goes to PulseAudio / PipeWire). Browse `.zip`, `.7z`, `.tar`, `.tar.gz`, and `.tgz` archives. File Manager recognizes these suffixes regardless of case, even if the filename stem contains invalid UTF-8 bytes. Drag selected archive items onto a local folder tab or a sidebar folder to extract them there.
- Compress to ZIP uses the folder name as the stem for a single folder (`release.1.2.zip` for `release.1.2`). For a single file or symbolic link it replaces the last extension with `.zip`. For multiple items it uses `Archive.zip`. It shortens the output stem as needed to fit the complete filename, including `.zip` and any number suffix, in 255 bytes. The original member names inside the ZIP stay intact.
- Compress to ZIP writes a hidden `.part` file and publishes the archive only when complete. Overlapping jobs in the app reserve separate names such as `photo.zip` and `photo (2).zip`. If a folder already uses the name `photo.zip`, the first available archive name is `photo (2).zip`. If another process takes a name, Compress reports an error without replacing its file. Cancellation or failure removes the partial file. A forced stop can leave the `.part` file behind.
- QuickLook counts a folder’s immediate entries, including hidden items. A symbolic link counts as a file, even if it points to a folder. The summary includes the link’s own size, not the target’s contents.
- If File Manager cannot decode encrypted 7z data, it shows the reason and lets you retry or cancel. A wrong password and damaged data can cause the same read error. If you cancel the password request, Quick Look shows the read error. Reopen Quick Look with Space, Enter, or the menu to read the archive again. Quick Look asks for a password only if needed.
- QuickLook and single-file extraction distinguish names that look identical because of invalid UTF-8 bytes in TAR or TAR.GZ, or because of different separators in supported archives. If you extract both `a/b` and `a\b`, Extract asks how to handle the file conflict. A repeated TAR member, including one with a leading `./` added to its name, updates its earlier copy.
- Copy and move files with a local transfer queue and conflict resolution. As with `cp -r`, links are copied as links, sockets, FIFOs and devices are left out, and a folder never replaces a file of the same name (or the other way round); a toast names what was left. The Linux Wayland file clipboard works with Nautilus, Dolphin, and terminals. Undo and redo rename, move, copy, new folder/file and Delete.
  - `Ctrl+Z` after Delete restores only the Trash entries created by that Delete. The app reports missing entries and still tries to restore the others. It does not substitute another version from the same path.
  - Delete Permanently, Empty Trash and Delete in the Trash leave a folder that holds a mounted drive or bind mount as it is, and name the mount to unmount first.
  - If a move with Overwrite fails to rename the source, the app restores only that move's destination from the Trash. A move to another drive copies first: if the source changes during the copy or cannot be deleted, it stays, the copy is removed and the replaced file is restored. Undo and redo of such a move also keep an item that changes during the copy. Earlier moves stay in place. If the restore fails, the app reports that error.
  - Before `Ctrl+Z` moves anything for a Copy operation, it checks the identity of the recorded copies. If a check finds a replacement, Undo stops for the whole operation and names the path. A missing copy without a replacement does not block Undo. A newly copied folder is checked as one item: Undo can move the whole folder to the Trash, including later changes inside it. For a merge, Undo checks the recorded items copied into the existing folder, not the existing folder itself. Edits that do not replace a recorded item do not block Undo; Redo restores what Undo moved to the Trash.
  - Before undoing an overwrite or redoing a copy, the app checks the required Trash entries. If a file is missing or its Trash folder is read-only, it leaves the current files in place and removes the failed action from the history. For example, if you move a copy elsewhere before Undo, Redo keeps the restored original in place.
  - For overwrites and their undo and redo actions, the app identifies new Trash entries by ID, not by deletion time. If an overwrite redo or copy undo fails, the app tries to put back the files it moved to the Trash. It reports files it cannot identify or restore and leaves occupied paths alone.
- Serve as the system Open / Save dialog through the XDG FileChooser portal. See [packaging/linux/README-portal.md](packaging/linux/README-portal.md).
- Search files, analyze disk usage, and restore or delete items in Trash. Empty Trash shows a progress bar (entries deleted of the total).
- In Settings → Appearance → Accent Color, **System** (the default) follows Noctalia’s `mPrimary` and `mOnPrimary` live when `$XDG_CONFIG_HOME/noctalia/` exists at startup. Without a Noctalia accent, System uses Blue. **Blue** (`pi_blue`) uses `#366ffb` with white text on every theme. Other presets also ignore Noctalia. Both `blue` and `files_blue` still select Files Blue. Explicit `[colors]` or theme-file overrides take priority: `accent` replaces the pair, while `accent_fg` alone replaces only the text color. On light themes, icons, links and text in the accent color are darkened to a 4.5:1 contrast; fills and selections keep the color.
- Customize themes and settings in `config.toml`. The `pi_dark` theme and `pi_blue` accent match pi-desktop; `pi_system` uses pi Dark or pi Light, as the desktop's light/dark mode asks. The pi colors come from the shared [pi-theme](https://github.com/Osso/pi-theme) crate, which also bundles DM Sans (SIL OFL).

## Building from source

Install a Rust toolchain that supports edition 2024. On Debian or Ubuntu, install the development libraries:

```bash
sudo apt-get update && sudo apt-get install -y \
  pkg-config clang libdbus-1-dev libfontconfig1-dev libssl-dev \
  libvulkan-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
```

From the repository root:

```bash
./deploy.sh
# For development:
cargo run -p file-manager-app
```

`deploy.sh` builds the release binary and installs it at `~/.local/bin/file-manager`. It also installs the `io.osso.file-manager.desktop` entry and the application icon under `~/.local/share`. The build output is `target/release/file-manager`.

Use `./deploy.sh --build-only` to build without installing. It still removes stale build directories and records build times. It skips debug and test profiles while Cargo is building them. Before cleanup or installation, the script checks that Cargo reported a successful build, the expected release binary, and the build directories it used. If Cargo writes the binary elsewhere, the script stops without replacing the installed copy.

If File Manager is running, `deploy.sh` restarts it with the new version, and the saved tabs open again. It waits up to 10 minutes for running transfers, and it does not touch open file pickers. If File Manager is not running, the script does not start it.

## Keyboard shortcuts

Change shortcuts in Settings → Keybindings. Select an action's keys and press new ones; `Escape` cancels. If another action has the key, File Manager asks before it moves the key. **Reset** restores one action and **Reset all** restores every action. A shortcut needs `Ctrl`, `Alt` or `Super`, or must be a function key, `Delete` or `Insert`, because other keys type in the file list. Tab numbers, `Escape`, list movement and dialog keys are fixed. Menus, tooltips and the command palette show the current keys. The tables below list the defaults.

Changes are saved in `config.toml` as lists of keys. An empty list removes the shortcut. File Manager names and ignores entries it cannot use:

```toml
[keybindings]
rename = ["f2", "ctrl-e"]
bulk_rename = []
```

These shortcuts apply when the file list or workspace has focus. In Columns view:

| Shortcut | Action |
| :--- | :--- |
| `Up` / `Down` | Move the selection |
| `Home` / `End` | Select the first / last item |
| `Page Up` / `Page Down` | Move the selection up / down by 15 items |
| `Right` / `Enter` | Enter the selected directory or open the selected file |
| `Left` | Go to the parent directory and select the previous directory |
| Type in the file list | Filter names as you type. The list keeps focus: arrows move the selection, and `Enter` opens only a selected item. `Backspace` removes the last filter character. `Escape` clears the filter. |
| `/` | Edit the filter directly. Changes apply immediately. `Enter` in the field does nothing. The Open/Save picker always shows the field and uses `Ctrl+F` to edit it. |
| `Space` | Toggle Quick Look. In Grid, if the selected tile shows a thumbnail or a system icon, Quick Look opens from that image and closes back to it. Each full transition takes 240 ms. Press `Space` during the transition to reverse it. Quick Look opens and closes without this transition if there is no such image or `reduce_motion = true` is set under `[appearance]` in `config.toml`. |
| `+` / `-` / `0` | QuickLook PDF: zoom in / zoom out / fit |
| `Shift+←` / `Shift+→` | QuickLook PDF zoomed wider than the card: move the page sideways |
| `Left` / `Right` or `Page Up` / `Page Down` | QuickLook PDF: previous / next page |
| `Shift+↑` / `Shift+↓` / `Shift+Page Up` / `Shift+Page Down` | QuickLook text, code, Markdown or zoomed PDF: scroll a line / a screen |
| `K` or `P` / `M` / `+` `-` / `Left` / `Right` | QuickLook video: play or pause / mute / volume up or down 5% / seek 5 s back / forward |
| Trash view: `↑` `↓` `Home` `End` (`Shift` extends, `Ctrl+↑` `Ctrl+↓` move only the cursor, `Ctrl+A` selects all) / `Ctrl+Space` / `Enter` / `Delete` | Select items / select or unselect the cursor item / restore the selected items / delete them permanently (Restore All and Empty Trash are in the command palette) |
| Command palette `Sort by …` | Sort the file list by Name, Date Modified, Type or Size (again: reverse) |
| Command palette `Copy Path of Selection` / `Open Selected Folder in New Tab` / `Pin Selected Folder to Sidebar` | The right-click entries, for the selection |
| Command palette `Transfers: …` | Pause / resume all, cancel all, clear finished transfers |
| Command palette `Analyze Space: …` | Scan All Drives, one drive, or a chosen folder in the disk analyzer. Extensions and Top Files show invalid UTF-8 bytes as hex escapes, such as `\xff`. The filter compares the selected suffix byte for byte, ignoring ASCII case, without trimming it. The analyzer counts a hard-linked file once. If you delete its counted path in the analyzer, the next remaining link in the scan takes its size. Undo or redo a move to Trash and affected results show **Out of date**. Press `F5` or click **Rescan** to update them. |
| Command palette `Go to …` | Open a sidebar row: Trash, Quick Access, pinned folders, GTK bookmarks, drives. A local folder shows its path in parentheses if another sidebar row has the same label but a different destination |
| Command palette `Unmount Drive: …` / `Eject Drive: …` | Unmount a drive (panes on it go Home first); Eject also powers it off. Also in the sidebar drive menu. Needs udisks2 |
| Command palette `Mount Drive: …` / `Unlock Encrypted Drive: …` | Mount a drive that is not mounted and open it. The sidebar shows these under Drives, a click does the same: unmounted file systems on removable drives, and locked LUKS volumes on all drives. Their rows are dimmed and say "Not mounted". Plugging a drive in lists it but does not mount it; removing it takes it off the list. Needs udisks2 |
| Command palette `Disk Analyzer: …` | Sort by a column (again: reverse), show / hide the treemap, folders not read only, clear filters |
| Disk analyzer: `↑` `↓` `Home` `End` / `→` `←` / `Enter` / `Ctrl+←` `Ctrl+→` / `/` | Move (the treemap outlines the selected item and its header names it) / Tree: expand or collapse a folder, Top Files and Extensions: switch tab / open (Extensions: filter) / switch tab / filter |
| Disk Analyzer Trash or permanent-delete prompt: `Enter` / `Escape` | Confirm / cancel the inline prompt. These keys work on the prompt only when its analyzer tab is active and no overlay is open. Closing Disk Analyzer discards the unconfirmed request. Selecting a different file or folder, including by right-click, also cancels the unconfirmed request. |

Other workspace shortcuts:

| Shortcut | Action |
| :--- | :--- |
| `Alt+Left` / `Alt+Right` / `Alt+Up` | Go back / forward / to the parent directory |
| `Ctrl+PageUp` / `Ctrl+PageDown` | Open the previous / next sidebar row, from top to bottom and around the end. Collapsed sections, drives that are not mounted and Settings are passed over. A folder with more than one row is one stop. From the disk analyzer the row opens in a new tab, as a click does. |
| `Ctrl+T` / `Ctrl+W` | Open / close a tab (closing the last tab closes the window). In a [picker with two or more file-type filters](docs/specs/file-picker-filters.md), `Ctrl+T` selects the next filter instead. |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Select the next / previous tab. The tab strip scrolls only as far as needed to show it. |
| `Ctrl+1` … `Ctrl+9` | Select tab 1–9 |
| `Ctrl+L` / `Alt+D` | Edit the path in the address bar. Press the shortcut again to restore the current path and clear suggestions. Press `Enter` to open a folder, including one inside a supported archive (for example, `/demo.zip/inner`). If the displayed text is unchanged, `Enter` keeps the original path without navigating, even if the single-line editor omits line breaks or shows replacement characters. If access to a typed path fails (for example, permission is denied), the app reports the filesystem error instead of `Path not found`. When the field closes, focus returns to the workspace. |
| `Tab` (address bar) | Complete the folder name and list the matches when several remain. Like `Enter`, `Tab` and inline disk lookup resolve `..` before following symbolic links. For example, `/work/link/../` looks in `/work`, not in the parent of the link target. |
| `Right` / `End` (address bar, at the end) | Accept the grey suggestion (recent folders, favorites, then the first matching directory) and dismiss the previous `Tab` matches. A recent or favorite suggestion includes a trailing `/` when needed to preserve whitespace or quotes at the end of the folder name. This does not change how typed paths are interpreted. `Tab` and inline suggestions skip folder names that contain CR, LF, or invalid UTF-8 because the single-line field cannot preserve them. |
| `Ctrl+F` | Open Favorites: press a folder's key to open it in the active pane (in the Open/Save picker: focus the folder filter) |
| `Ctrl+K` | Open global search |
| `Ctrl+J` | Move the keys to the Transfers drawer: `↑` `↓` `Home` `End` pick a job, `P` / `Space` pause or resume it, `Delete` / `C` cancel it (a finished one: clear it), `Escape` or `Ctrl+J` give the keys back |
| `Ctrl+B` / `Ctrl+H` | Toggle the sidebar / hidden files |
| `F5` / `Ctrl+R` | Refresh the active pane and reload system icons. In Grid, retry missing thumbnails, including ones another app has since created. After Copy or Move finishes, File Manager updates affected folder sizes, including parent folders, in all windows of the same process. Use `F5` after an external change inside a subfolder or to a link target. |
| `Ctrl+Shift+P` / `Ctrl+Shift+R` | Open the command palette / Bulk Rename. With no rules, names stay unchanged. Find and Replace leaves unmatched names alone. `snake_case` and `kebab-case` keep names such as `---.txt` unchanged unless another rule changes them. |
| Bulk rename: `Alt+R` / `Alt+C` / `Alt+T` / `Enter` / `Escape` | Find as a regex or as text / match case or not / next casing rule / rename / close |
| Grid view: `↑` `↓` / `PageUp` `PageDown` / `←` `→` | Move one row / 15 rows / one item (`Shift` extends; `Enter` opens) |
| `Ctrl+Home` / `Ctrl+End` | Select the first / last item (`Shift` extends) |
| `Ctrl+↑` `Ctrl+↓` (Grid: also `Ctrl+←` `Ctrl+→`) / `Ctrl+Space` | Move the cursor without changing the selection / select or unselect the item under the cursor (also in the file picker) |
| `Ctrl+A` | Select all items |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut selected files to the system clipboard / paste into the transfer queue (pasting cut files empties the clipboard) |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` | Undo / redo. When you undo or redo a rename, selected items stay selected under their new names if they are still listed. |
| `Ctrl+Shift+N` / `F2` | Create a folder / rename the selected item. Single and bulk renames, including their Undo and Redo actions, refuse to overwrite another item, even if it appears during the rename. A filesystem that does not support atomic no-replace renames returns an error. |
| `Shift+F10` / `Menu` | Open the context menu of the selected item (of the folder when nothing is selected); `↑` `↓` `Home` `End` move, `Enter` runs, `Escape` closes |
| `Alt+Enter` | Open With: choose an app for the selected file (also in the disk analyzer); `↑` `↓` `Home` `End` move, `Enter` launches, `Escape` closes. Opening another dialog or overlay cancels the pending list. An app without `Path=` in its desktop entry starts in the folder File Manager runs in, not that of the file, so it does not keep a drive busy. |
| `Delete` / `Shift+Delete` | Move to Trash / delete permanently |
| `Ctrl+,` / `Escape` / `Ctrl+Q` | Open settings / cancel or dismiss (also an error message, which stays until dismissed or clicked) / quit |
| `↑` `↓` or `Ctrl+PageUp` `Ctrl+PageDown` / `PageUp` `PageDown` (Settings) | Previous / next Settings category / scroll the category |
| `Alt+V` (password prompt) | Show or hide the password |
| `Tab` / `Shift+Tab` (a dialog without a text field) | Move through its buttons and stay inside it; its keys and `Escape` keep working |

If `Ctrl+Q` or closing a window opens **Transfers Running**, choose **Keep Running**, press `Escape`, or click outside the question to continue the transfers. If this question or a file conflict interrupted typing, you can resume in the address bar or dialog (such as **New Folder** or **Rename**) after the last question closes.

## Search

`Ctrl+K` searches the active folder or everywhere; `Tab` switches between them. Every word must match, in any case (`résumé` finds `Résumé.pdf`):

| Term | Matches |
| :--- | :--- |
| `word` | Names that contain `word` |
| `!word` | Names, and paths below the searched folder, that do not contain `word` |
| `"two words"` | One term with a space. Quoted text is always a name, never a filter: `"ext:rs"` finds a file named `ext:rs` |
| `ext:pdf;docx` / `!ext:pdf` | Files with one of these extensions / everything else, folders included |
| `size:>10mb` | Size compared with `>`, `>=`, `<`, `<=` or `=`; units `b`, `kb`, `mb`, `gb`, `tb` (powers of 1000; `k`, `m`, `g`, `t` alike) and `kib`, `mib`, `gib`, `tib` (powers of 1024). Files only; with `dir:` it is an error |
| `path:src/ui` / `in:downloads` | Items whose full path contains the text, including the item's own name |
| `dir:` / `file:` (`!dir:`, `!file:`) | Only folders / only files |
| `/regex/` | Names that match the regular expression |

`!` negates any term: `!in:node_modules` (checked below the searched folder) and `!/regex/` keep everything else; `!size:>1mb` keeps files of 1 MB or less. A malformed filter (for example `size:big` or `/foo(/`), or filters that exclude each other (`dir: file:`), show an error instead of an empty result. Search reads folder contents through depth 64, with the searched folder at depth 0. A folder at depth 65 can match, but search does not read its contents. The “folders not fully searched” count includes these folders and folders with read errors. A folder counts once even if several of its items cannot be read.

In the results, `↑`/`↓` move, `Enter` opens the hit, `Alt+Enter` shows it in its folder, and `Shift+Enter` (or `Ctrl+Enter`) opens the search as a tab.

## Favorites

Favorites are the sidebar's pinned folders. Pinning a folder gives it a one-character key: the first free character of its name, then the first free letter or digit. Unpinning releases the key. `Ctrl+F` lists the favorites; press a key or click a row to open that folder in the active pane. `Escape` or a click outside closes the list. Change keys in `config.toml`:

```toml
[layout]
pinned_folders = ["/home/you/Projects", "/home/you/Documents"]

[favorite_keys]
p = "/home/you/Projects"
d = "/home/you/Documents"
```

Keys are case-sensitive and must be one character.

## Configuration

On Linux, settings are stored in `~/.config/file-manager/config.toml`, or under `$XDG_CONFIG_HOME` when set. External themes are stored in the `themes` directory under the configuration directory. Settings reload when the file changes. If `config.toml` is a link, a change to only its target does not reload them: use Reload. If File Manager cannot save a preference, it shows an error and restores the last settings it loaded or saved. A failed settings save does not undo a completed file operation.

If the app reports `config.toml: unknown keys`, correct or remove the listed settings. If an existing `config.toml` cannot be loaded, the app uses defaults at startup or keeps the previous settings on reload. It does not save over an invalid `config.toml`. If the optional `theme_file` cannot be loaded, the app reports the theme error but still uses the valid settings from `config.toml`. After you save the correction, press `Escape` to dismiss the old error.

Older configurations can contain these obsolete keys. Remove the assignments, not the sections:

- `[appearance]`: `window_backdrop`, `backdrop_opacity`.
- `[behavior]`: `use_mft_service`, `replace_default_explorer`, `intercept_win_e`, `win_e_new_window`, `keep_running_in_background`, `start_minimized_with_windows`, `native_context_menu_default`.
- `[layout]`: `show_tabs`. Tabs are always visible.

```toml
[appearance]
interface_size = "normal" # smallest | small | normal | big | biggest
font_size_px = 15           # base text size; interface_size scales it
# pi-desktop's look: theme "pi_dark" ("pi_system" also follows light/dark mode), accent "pi_blue" and the bundled DM Sans font
theme = "pi_dark"
accent = "pi_blue"
font_family = "DM Sans"
mono_font_family = "Liberation Mono"
# Turn off hover fades (70/160 ms), click flashes (110 ms), the folder fade-in and Columns slide (190 ms),
# and the Quick Look zoom (240 ms).
reduce_motion = false

[layout]
default_view_mode = "columns" # columns | details | grid | compact
show_sidebar = true

[tools]
terminal_command = "kitty"  # else $TERMINAL, else xdg-terminal-exec; commands run as `<terminal> -e <cmd>`
editor_command = "nvim"     # a command line: "code --new-window" works; the file is added last
```

## Architecture

The Cargo workspace has six crates:

| Crate | Responsibility |
| :--- | :--- |
| [`file-manager-app`](crates/file-manager-app) | GPUI application, views, and previews |
| [`file-manager-core`](crates/file-manager-core) | File and pane models, settings, and session state |
| [`file-manager-platform`](crates/file-manager-platform) | Linux desktop integration |
| [`file-manager-vfs`](crates/file-manager-vfs) | Local and archive filesystem operations, search, and hashing |
| [`file-manager-ops`](crates/file-manager-ops) | File operations, transfer queue, and undo/redo |
| [`file-manager-disk`](crates/file-manager-disk) | Disk scanning and treemap data |

## Testing

Run the workspace tests with `cargo test --workspace`. Development and test builds omit debug symbols and incremental caches to keep the main `target` directory within its 30 GB budget. The 60 GB project budget includes worktrees and their build outputs. For a private headless GUI smoke run, install the tools named in the header of `scripts/smoke.sh`, then run:

```bash
XDG_RUNTIME_DIR=$(mktemp -d) dbus-run-session -- scripts/smoke.sh target/release/file-manager "$HOME" /path/to/smoke-output 'down:-k Down'
```

The private `XDG_RUNTIME_DIR` keeps services on the private bus from replacing your session's sockets. The harness runs cage, a nested niri compositor, and the app in a private session. It saves screenshots and logs in the output directory. See the script header for more steps and timing options.

## License

[MIT](LICENSE).
