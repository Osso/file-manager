# Goal

- [ ] Continuously improve File Manager’s reliability, readability and responsiveness.

# PLAN

- [x] Add Settings → Keybindings, modeled on the email client: search, type a new key, move a used key after a question, reset one or all. `scripts/test-keybindings.py` checks recording, use, cancel, reset and live reload by keyboard.

## Glint comparison — first priorities

- [x] Precompute filename keys and sort indices. All 16 sort specifications preserved order on 62 mixed entries. On 25,228 shuffled names, median sort time over 31 samples fell from 11.9 to 9.9 ms (ASCII), 161.6 to 14.5 ms (accented), and 172.3 to 16.5 ms (CJK). Peak extra allocation fell from 5.65 MB to 1.01–1.56 MB.
- [x] Cancel queued Grid thumbnails after the last visible request disappears. Worker and cache tests cover shared requests, running work and retries. Headless Grid checks exercise rapid End/Home scrolling.
- [x] Show a still picture of a 3D model (`.glb` and other `model/*` types) from an installed Freedesktop thumbnailer such as F3D (user request 2026-12-27). Tests use a fake thumbnailer; other types keep their icons (user decision on TIFF/AVIF/HEIC).
- [x] Expand Quick Look from the selected Grid thumbnail and collapse back over 240 ms. `scripts/test-quicklook-motion.py` checks both directions, reduced motion and immediate keyboard selection after reversal.

## Follow-up measurements and proposals

- [x] Measure Grid navigation headlessly (`proof/first-paint/measure.py`, sampled every 9–12 ms). The listing painted after 17–26 ms for 114 and 5,097 items and 55–67 ms for 25,228. Visible solid-PNG thumbnails finished within 112 ms; revisits painted complete in 20–60 ms. With 4000×3000 JPEGs, one worker filled the 28 visible tiles after 3.0 s; four workers took 0.88–1.03 s. Page cache was warm throughout.
- [x] Profile local listing. `stat` dominated (87 of 116 ms at 100,000 items). Inspecting folders over 2,048 items on up to four threads cut `list_local_dir` from 26.6 to 11.7 ms (25,228 items) and 116 to 49 ms (100,000); warm ext4 cache (`proof/metadata`).
- [x] Sort folders of 4,096+ entries on the Rayon pool (keys and stable index sort). 31-sample medians: 25,228 names 10.1/13.9/15.4 → 3.9/5.9/6.2 ms and 100,000 names 60.5/74.7/89.2 → 13.1/18.2/22.0 ms (ASCII/accented/CJK). The 62-entry fixture order is identical for all 16 specs; 114-name sorts are unchanged.
- [ ] Evaluate bounded directory prefetch and adaptive refresh against the baseline. Measure extra reads and check freshness.
- [x] Add hover (70/160 ms), press (110 ms) and folder navigation (190 ms). The Details ↔ Grid ↔ Compact morph was removed: the user found it distracting (2026-12-18); a view switch is instant. `scripts/test-pane-motion.py` checks the folder fade and the Columns slide (animated and reduced) and that a view switch has no transition frames; unit tests cover hover and press timing. Folder entry fades and slides 10 px instead of scaling: GPUI divs cannot scale. In Columns it slides 28 px sideways: in from the right into a subfolder, from the left to a parent (user request 2026-12-18).
- [ ] Assess which paint operations need GPUI extensions before changing the renderer. Avoid a framework fork, persistent index or recursive prefetch.

## Readability reduction (audit 2026-12-10: 305 findings on master 4193175)

Tool: `readability-audit --json --exclude target,vendor,node_modules,generated,third_party,dist,build .`
Counts: LENGTH 124, CLARITY 171 (inline hex colours), COMPLEXITY 5, STATE 4, NESTING 1. Each slice is a behaviour-neutral refactor with A/B or dump proof.

- [x] Slice 1 (2026-12-11, 4c55ce6 25c7d3c 0a0ce16): NESTING `local_breadcrumbs` (core/location.rs); LENGTH `ui/modals/appearance.rs` (7) and `ui/bulk_rename.rs` (6)
- [x] Slice 2 (2026-12-11, a1adb18 68d9414 7faec61): LENGTH `ui/pane.rs`, `ui/sidebar.rs`, `ui/workspace/render.rs` (6 each)
- [x] Slice 3 (2026-12-11, 5f0e936 1bf00ac 2ac2c58): LENGTH `ui/global_search.rs`, `ui/transfers.rs`, `ui/views/details.rs` (5 each)
- [x] Slice 4 (2026-12-11, 1530a27): LENGTH `ui/disk_analyzer/{actions,mod,tree,treemap}.rs` (13)
- [x] Slice 5 (2026-12-11, aeb2695 4e354bf f341880): LENGTH + COMPLEXITY `ui/command_palette.rs` (sub-enums), `ui/modals/interface.rs`, `ui/header.rs` (11)
- [x] Slice 6 (2026-12-11, 2d24ee7): LENGTH `ui/quicklook/{mod,payloads,pdf,video}.rs`, `ui/workspace/quicklook.rs` (13)
- [x] Slice 7 (2026-12-11, ae8066e): LENGTH `ui/views/{grid,compact,trash}.rs`, `ui/columns.rs` (10)
- [x] Slice 8 (2026-12-11, 0ed36b6 aa95d51): LENGTH `ui/disk_analyzer/{extensions,top_files,toolbar}.rs`, `ui/context_menu/render.rs`, `ui/modals/{favorites,mod,prompts,settings}.rs`, `ui/views/{shared,layout}.rs` (11)
- [x] Slice 9 (2026-12-11, 644c1a4 2f16dd7 5c046c6 ae30d8b + volumes): LENGTH `ui/context_menu/entry.rs` (2), `config_toml/parse.rs`, disk `walk/unix.rs` and `scanner/mod.rs`, `svg.rs`, `volumes.rs` udisks_unlock (7)
- [x] Slice 10 (2026-12-11, b469781 d9e2b2c ec12056 d8a5b01 9d8fc0f): LENGTH + COMPLEXITY `single_instance::apply_flag`, workspace marquee/archives/background, app_startup run/key bindings, theme `apply_theme`, palette `resolve_palette` (consts)
- [x] Ungrouped Grid calculates the destination of vertical cursor moves directly, without building every display row.
- [x] Grouped Grid uses group header counts for cursor and scroll target lookups instead of building tile rows, with no change to navigation. Details and Compact use the same lookup for scroll targets.
- [x] Grouped Grid builds tile rows from group counts and reuses them when headers, counts, and row breaks match. The entries remain live.
- [x] Group listings classify each visible entry once during a rebuild. The order within each group is unchanged.
- [x] Quick filtering uses one reusable name buffer per pass. Case and accent handling are unchanged.
- [x] Skip Unicode folding when sorting identical names. The comparison result hash matched for 86,436 name pairs. Sorting 30,000 identical accented names needed no allocations.
- [x] MIME lookup checks only registered suffix lengths. Subclass checks borrow type names and skip traversal for types without explicit parents.
- [x] Inline address suggestions keep the first alphabetical match without sorting the directory. Tab still lists all matches in order.
- [x] Skip icon file probes in directories that cannot improve the current size/format match in the same theme root. Icon choices are unchanged.
- [x] Save selected locations directly in a vector. Restore a single selection or focus by full location without building a hash table for every visible entry.
- [x] COMPLEXITY `execute_palette_command`: split by command group in slice 5 (aeb2695)
- [x] COMPLEXITY dispatch matches split by area with nested enums: `handle_bg_event` (e07148b, BgEvent), `execute_action` (581f25d, MenuAction)
- Kept (audit 2026-12-11 after 581f25d: LENGTH 9, COMPLEXITY 2, STATE 4): data tables `language_label`, `icon_names_for_extension`, `is_text_or_code_extension`, syntax `for_extension`/`is_keyword`, `all_palette_items`, `ColorOverrides::named`; struct literals `Workspace::new`, `DiskAnalyzerState::new`, `AppSettings::default`; STATE: 4 small `contains`+`push` lists; CLARITY: hex colours in palette/preset/treemap data tables

## Disk analyzer hunt (2026-12-10) — deferred

- [x] #11(a) Disk Analyzer keeps distinct extensions separate beyond 65,534 types. The Extensions table and the Top Files filter use the same groups.
- [x] Selecting a suffix preserves whitespace. Keyboard and mouse showed the 16 KiB nonbreaking-space prefix, 8 KiB space-only, 4 KiB line-feed and 1 KiB plain groups separately. Name filtering and F5 kept the chosen group. Extension labels and delete prompts show line breaks as `␍` and `␊`.
- [x] Reuse the extension lookup buffer in a scan. After initial insertion, 500,000 repeated lookups needed no allocations. Mixed-case totals and Top Files filters matched the previous build.
- [x] #11(b) Extensions and Top Files distinguish `\xff`, `\xfe` and valid `�` suffixes. Keyboard and mouse filters agree. File names and paths are unchanged.
- [x] Extensions: after clicking `.md`, returning from Top Files and pressing Enter selected `.md` again. Down then Enter selected the next suffix. Clicking `(no extension)` did nothing. All eight mouse and keyboard views matched.
- [x] CR/LF in three nested folders stayed on one line in tabs, breadcrumbs, treemap headers, scan target, progress and Top Files. Enter revealed the original 64 KiB file. Clicking its parent and going Back restored the selection. All 11 ordinary-name captures matched.
- [x] #12 Disk Analyzer’s Copy Full Path and Copy Path follow the [clipboard rules](docs/specs/clipboard.md). A non-UTF-8 path leaves the clipboard unchanged.

## Approved changes (user decisions, 2026-12-09)

- [x] Copy Path copies plain paths, one per line (d486c3e)
- [x] Keep file labels on one line with [visible CR and LF markers](docs/specs/columns-view.md), without changing the names used in file operations.
- [x] Drag onto a folder: copy when the target is on another filesystem (st_dev), move otherwise — superseded 2026-12-11 by "always moves; Ctrl at drop copies" (branch drag-move-copy)
- [x] Remove "Reveal in File Manager" (file and disk-analyzer context menus)
- [x] Enter confirms the permanent-delete dialog and the disk-analyzer trash/delete confirmation (disk path smoke-tested with the analyzer keys)
- [x] Disk Analyzer: Enter in a folder opens the folder instead of confirming a hidden Trash or permanent-delete prompt after switching or closing tabs. Escape closes Settings before the visible prompt. Headless regression: `python3 scripts/test-analyzer-confirmation.py target/release/file-manager`.
- [x] Disk Analyzer regression: in Top Files, press Shift+Delete on A, right-click B, press Escape, then Enter. B is revealed without deleting A. Right-clicking A instead keeps its confirmation. With a five-second delete, moving to B or Extensions kept the status bar until the result arrived.
- [x] Permanent delete: use confirmed removals to update [Favorites](docs/specs/favorites.md), including subfolders removed during a partial failure. An inspection error must not unpin a folder.
- [x] Trash rows use icons for Restore and Delete permanently, with tooltips. The header keeps its text buttons.
- [x] Open picker: preserve the filename bytes from a file argument or `--initial-name` so the picker selects only that file.
- [x] Bulk Rename keeps the exact paths of unchanged items for conflict checks and selection, even when their displayed names are identical.
- [x] Select by full location after navigation or a file operation. Rename, Bulk Rename and their Undo/Redo actions must not transfer a selection to an unrelated search result with the same name.
- [x] [Columns](docs/specs/columns-view.md): click a file in the parent column to select and preview it, or click a sibling folder to enter it.
- [x] Config reload toast only for external edits, not the app's own saves (the stamp of the last write/load replaces the 700 ms window)
- [x] config.toml: drop flat top-level keys; unknown keys are an error (serde_ignored; shown as a toast at startup)
- [x] Delete the legacy settings.json migration
- [x] Keyboard: Trash view (↑/↓/Home/End highlight, Enter restore, Delete/Shift+Delete delete permanently; palette: Trash: Restore All / Empty Trash)
- [x] Keyboard: transfer drawer (palette: Transfers: Pause / Resume All, Cancel All, Clear Finished)
- [x] Keyboard: disk analyzer navigation (arrows, →/← expand or collapse, Enter on a folder with children sets the treemap root, Ctrl+←/→ tabs, / filter; F5 rescans). Backspace does not zoom or navigate.
- [x] Keyboard: disk analyzer sort / treemap / denied-only / clear filters (palette)
- [x] Keyboard: disk analyzer scan targets (palette: Analyze Space: All Drives / each drive / Choose Folder...)
- [x] Unmount / Eject drives (sidebar drive menu, palette "Unmount Drive: …" / "Eject Drive: …") via udisksctl: panes on the drive go Home first, an unlocked LUKS drive is locked again, Eject powers the drive off; errors (busy, no udisks2) are toasts
- [x] A failed undo or redo is removed from its list. The error names the action and the list. If redoing Delete moves only some items to the Trash, Ctrl+Z can restore those items. After a partial Delete undo or redo, the app refreshes the active search tab, or refreshes it when you next open it if it is inactive. Undo does not restore pins. If the preference save succeeds, Redo removes only [pins](docs/specs/favorites.md) for paths moved to the Trash.
- [x] Ctrl+Z after Delete tries to restore only the exact Trash entries from that Delete; Ctrl+Y records fresh entries for the items it moves to the Trash (transfer hunt #5, user decision 2026-12-11). See [Delete undo](README.md).
- [x] QuickLook video: audio playback via ffmpeg -f pulse (mute button, volume slider, M key); process lifecycle smoke-tested, sound not heard (agent-server has no audio server)

- [x] The quick filter ignores accents as the name sort does (`e` finds `Éclair`).
- [x] Palette "Bulk Rename (selection or folder)": with nothing selected it renames the visible items (2026-12-09)
- [x] Grid view: Up/Down move by row, PageUp/PageDown by 15 rows, Left/Right by item (2026-12-09)
- [x] Palette "Go to …" entry for every sidebar row: Quick Access, pinned folders, drives, GTK bookmarks (2026-12-09)
- [x] Group by shows group headers in Compact too; Columns ignores grouping (2026-12-10)
- [x] Sidebar: dim pinned folders and GTK bookmarks whose folder is missing (no removal of GTK rows) (2026-12-10)
- [x] Ctrl+1–9 jumps to window tab N
- [x] Settings categories: Ctrl+PageUp / Ctrl+PageDown
- [x] Command palette: Group By: None / Type / Date Modified
- [x] Archive drag into a folder: show the copy conflict prompt on a name clash (Overwrite / Skip / Keep both / Cancel, Apply to all)
- [x] Extract selected archive members onto local folder tabs and sidebar folders using the [folder drop rules](docs/specs/drag-drop.md).
- [x] Stop extraction and report an error if Overwrite or Overwrite All would replace the source archive.

- [x] PDF zoom in QuickLook: + / − / 0 (Fit)
- [x] One terminal resolver (Settings, $TERMINAL, xdg-terminal-exec; error when none) for Open Terminal, terminal scripts, Open With
- [x] Open With from the keyboard: Alt+Enter (selected file or disk-analyzer file); ↑/↓/Home/End/Enter in the app list
- [x] Palette: Sort by Name / Date Modified / Type / Size (again: reverse); Copy Path of Selection; Open Selected Folder in New Tab; Pin Selected Folder to Sidebar
- [x] PDF preview: poppler only, piped; real errors instead of a 1-page guess (mutool fallback removed; Supervisor answer under the No Fallbacks rule)
- [x] Search: `!` on size:, path:/in: and /regex/ (exclude instead of an error)
- [x] Extract: symlinks and tar hard links are created as links (user-approved 2026-12-09); nothing is written through a link (a linked folder in the path is an error, an existing link is replaced); devices/FIFOs are an error
- [x] Name sort: accented letters sort with their base letter (é as e), numbers stay natural — folder views and disk analyzer (`cmp_names`)
- [x] Disk analyzer: a hard-linked file counts its size once, on the first path the scan reaches (like du); other paths show 0
- [x] Palette: Unlock Encrypted Drive: <label> for each locked LUKS drive (opens the passphrase prompt)
- [x] Typing filters the list without taking keyboard focus. Enter has no filter action. A hidden selection is not replaced, including in Columns.
- [x] QuickLook video: + / - change volume by 5% (shown in the hint bar)
- [x] 7z: read PPMd, BZip2 and Deflate archives (sevenz-rust2 features, pure Rust)
- [x] Compress to ZIP: store symlinks as links (inside folders and selected at the top level); targets kept as written
- [x] Compress to ZIP: sockets, FIFOs and devices are left out and counted in the result toast
- [x] Compress to ZIP: items whose name or link target is not UTF-8 are left out and named in the result toast (the zip writer cannot store the bytes; user-approved 2026-12-09)
- [x] Search: folders that cannot be read are counted in the result line (Ctrl+K strip and search tab footer); the search tab footer also says when its 1000 results are not all matches
- [x] Folder size column: "≥" when some subfolders could not be read (Details, Compact, QuickLook)
- [x] config.toml: unknown sidebar section names are dropped and named in the startup toast
- [x] Favorites modal: ↑/↓/Home/End highlight, Enter opens, Delete unpins, Alt+↑/↓ reorder (user-approved 2026-12-09)
- [x] Keep the [Favorites](docs/specs/favorites.md) highlight on its folder when pins change, including a config reload while the dialog is open.
- [x] Windows share one state (user-approved 2026-12-09): a settings save reaches every window; session.json v2 stores every open window and the next start reopens them all; closing one of several windows drops it
- [x] Live views: Trash view follows the home Trash; Columns parent and preview columns follow their folders; QuickLook reloads a file edited on disk (a video restarts); an open archive reloads when it is replaced. Search results stay a snapshot (F5 searches again)
- [x] Group by is not saved per tab (user decision 2026-12-09: start ungrouped); superseded 2026-12-11: each tab saves it
- [x] Ctrl+K search: Tab switches the scope (Everywhere / the folder it was opened from)
- [x] Save dialog: ask before replacing an existing file (user-approved 2026-12-09)
- [x] Tar extraction: names that are not UTF-8 keep their real bytes; a repeated file member updates its earlier copy without a prompt (user-approved 2026-12-09). `a/b` and `./a/b` identify the same TAR member.
- [x] Search: `kb`/`mb`/`gb`/`tb` (and `k`/`m`/`g`/`t`) are powers of 1000, `kib`/`mib`/`gib`/`tib` powers of 1024 (user-approved 2026-12-10)
- [x] Ctrl+Space toggles the item under the cursor, in the picker and the normal window; Ctrl+arrows move the cursor without changing the selection, and the cursor shows on an unselected item (user-approved 2026-12-10)
- [x] Transfers: an item that fails (for example an unreadable folder) does not stop the job; the other items go on and the end toast names every failed item (user-approved 2026-12-10)
- Transfers: overlapping Copy and Move jobs in one process keep running. If they both found a name free, the last to finish wins the clash (user decision 2026-12-10).
- [x] A file that appears at a previously free destination triggers normal conflict handling unless another overlapping job in the same process put that file there. This includes files created by a separate `--standalone` process.
- [x] Keep Both inserted ` (2)` before a 249-letter extension at exactly 255 bytes. Both original files kept their contents. The previous build appended the number after the extension.
- [x] Keep Both retained 247 raw stem bytes plus ` (2).txt` instead of only the suffix. The installed copy preserved both original files. A regression also checks a valid multibyte character after invalid bytes.
- [x] Copy and Move with Keep Both claim a free sibling without replacing another file. If the name is taken before the transfer finishes, use the next free name. Undo follows the name actually used.
- [x] Extract: an entry that would land outside the destination (`../`) is skipped, the rest is extracted, the skipped names are in the result; browsing does not show a `..` folder (user-approved 2026-12-10)
- [x] Modals: Tab stays inside the open modal; Escape and arrows keep working after Tab (user-approved 2026-12-10). Settings, Favorites, Open With and the confirmations take the focus when they open; the text prompt keeps it in its field
- [x] Transfers drawer: a keyboard cursor over jobs with keys to pause/resume and cancel the job under it (user-approved 2026-12-10): Ctrl+J, ↑/↓, P/Space, Delete/C, Escape
- [x] Disk analyzer: ←/→ switch tabs (Top Files and Extensions; in Tree they stay expand/collapse); the treemap header names the selected item when nothing is hovered (the cell outline was already drawn) (user-approved 2026-12-10)
- [x] Settings: focus on open, ↑/↓ move through categories, PageUp/PageDown scroll the content (user-approved 2026-12-10)
- [x] File picker: show only files matching the app's current filter, footer names it, Ctrl+T switches to the next filter (user-approved 2026-12-09). Done 2026-12-11 (branch picker-filters): `--filters`/`--current-filter` (globs case-sensitive, MIME from shared-mime-info incl. subclasses/aliases), folders always shown, Ctrl+T/Ctrl+Shift+T cycle; backend exports TERMFILECHOOSER_FILTERS / TERMFILECHOOSER_CURRENT_FILTER (xdg-desktop-portal-termfilechooser 5031652)
  - [x] Quick Look follows the selection after a [picker filter](docs/specs/file-picker-filters.md) change by type or name. It closes when nothing remains selected.
  - [x] End-to-end portal test on agent-server (2026-12-11, headless, `scripts/portal-request.sh` under `dbus-run-session`, backend 5031652 installed from GitHub): OpenFile with filters Texts (`*.txt`) / Images (`image/png`), current Texts: lists sub, a.txt, b.txt; Ctrl+T -> Images lists sub, c.png; Ctrl+Enter returns `file://.../c.png`. The backend does not return `current_filter` in the response (optional in the portal API)
  - [x] Fix (5975619): a tab opened in the picker gets the active filter; a folder picker resolves no filters (Ctrl+T opens a tab, no name); glob-only filters skip the MIME lookup
  - [x] `mime:` filters cost ~179 µs per non-matching name (globs2 scanned linearly): now 1.7 µs, literal and `*<text>` rules indexed (9cfed58)
  - [x] [Picker globs](docs/specs/file-picker-filters.md) keep the `glob` crate's dialect, not GTK fnmatch (user decision 2026-12-11).

- [x] Password prompts (archive, LUKS): Alt+V shows or hides the password; the eye button is not in the Tab order (user-approved 2026-12-10)
- [x] Trash view: Shift+↑/↓ and Ctrl+Space select several items; Delete removes them permanently at once, with no question (user decision 2026-12-10)
- [x] Bulk Rename: the renamed items stay selected, the cursor on the first one, scrolled into view (user-approved 2026-12-10, hunt prompts-rename #5)
- [x] Create Symlink/Hardlink Here and Paste as Link: Ctrl+Z moves the created links to the Trash (as for copies); the new link is selected (user-approved 2026-12-10, hunt #6)
- [x] If a new or renamed item is not listed (hidden dotfile, or the quick filter excludes it), the selection does not stay at the old cursor position. The selection is empty unless Columns selects the first visible item for its preview when the quick filter is empty (user-approved 2026-12-10, hunt #4).

- [x] Trash view: after a permanent delete nothing is selected, so holding Delete cannot empty the Trash (user decision 2026-12-11)
- [x] Trash view: a click selects the row; Ctrl+click toggles, Shift+click extends, as in the file list (user-approved 2026-12-11)
- [x] Open With: list a NoDisplay=true app when it lists the file's type (user-approved 2026-12-11)
- [x] Open With decodes key-file escapes in `Name`, `Icon` and `Path`. Spaces in the working folder and in `%c` and `%i` arguments are preserved.
- [x] Discard a pending Open With list when another dialog or overlay opens, even if it closes before the list arrives. A fresh Alt+Enter still works.
- [x] Open With, Open in Editor, Open in Terminal: an app that exits with an error shows an error toast with the exit code and the last stderr line (user decision 2026-12-11)
- [x] Remove custom scripts entirely: [[scripts]] and the scripts folder (user decision 2026-12-11; supersedes the scripts answers on shebang, working dir and folder watch)
- [x] Closing the last tab closes the window (user decision 2026-12-11)
- [x] Group by Date: the group order follows the sort direction (user-approved 2026-12-11)
- [x] Disk analyzer: closing the last analyzer tab cancels its scan (user decision 2026-12-11)
- [x] Quit or last-window close while transfers run: ask "Cancel them and quit / Keep running"; cancelling removes the .part files (user-approved 2026-12-11, paste hunt #4)
- [x] Finished paste/drop selects the new items in the target folder when shown and the selection was not moved since (user-approved 2026-12-11, paste hunt #7)
- [x] Icon themes: follow index.theme directories and draw SVG icons (user-approved 2026-12-11, thumbnail hunt #7)
- [x] Recursive folder totals exclude nested file and directory mounts identified by the mount list. Btrfs subvolumes still count unless separately mounted. This exclusion does not change the sizes shown for listed files (user-approved 2026-12-11). If the mount table cannot be read, folder sizes remain unknown, the app logs the cause, and the next refresh retries the read (`78d8531`).
- [x] Drive usage bars / free space refresh after transfers end (user-approved 2026-12-11)
- [x] Trash keys match the file list: PageUp/PageDown, Ctrl+Shift+↑/↓ extend, Ctrl+Home/End select the first/last item as in the file list (user-approved 2026-12-11; the earlier wording "move only the cursor" did not match the file list, which selects)
- [x] A conflict prompt raised while typing in the address bar keeps the typed address; it is back when the prompt is answered (user-approved 2026-12-11)
- [x] Settings Accent / Theme pills show the value config.toml [colors] or theme_file overrides with (user-approved 2026-12-11). Done 2026-12-11 (branch override-pills): the Theme row names a theme_file mode override ("forces dark/light mode"), the Accent row names the winning `[colors]` or theme_file accent with its hex; pills stay clickable
- [x] Disk analyzer palette items (sort, treemap, filters) are listed only when the analyzer is the active pane (user-approved 2026-12-11)
- [x] Move completion leaves existing Cut indicators for unrelated and inaccessible paths in place. See [Clipboard](docs/specs/clipboard.md).
- [x] Copy Path refuses non-UTF-8 paths and line breaks, including carriage returns. It leaves the clipboard unchanged and names the item in an error toast (user decision 2026-12-11). See [clipboard rules](docs/specs/clipboard.md).
- [x] New File/Folder hidden by the view (dotfile with hidden off, or the quick filter): a toast says it was created but is not shown (user-approved 2026-12-11)
- [x] Extraction: a Cancel in its progress row stops mid-file and removes the partial file (user-approved 2026-12-11)
- [x] Sidebar places (pinned, Quick Access, drives) and tabs are drop targets (user-approved 2026-12-11, branch drag-move-copy)
- [x] Share the [drag selection](docs/specs/drag-drop.md) across visible rows and tiles instead of copying it for each item.
- [x] Resolve the pane palette once per render for Grid, Compact, Details and Columns. Reuse it for visible rows, group headers and previews.
- [x] Iterate selected entries in visible order without an intermediate list. Check whether an opened file belongs to the picker selection without copying every selected path.
- [x] Copy with Overwrite trashes the old file first; Ctrl+Z restores it (user-approved 2026-12-11, paste hunt #1)
- [x] Keep a matching icon in the active theme even when a parent has an exact size. This follows [Icon Theme Specification §5](https://specifications.freedesktop.org/icon-theme/latest/#icon_lookup), not a defect (verifier batch 84).
- [x] Folder sizes exclude nested mounts even through a symlinked ancestor. Sizing a mount itself still counts its contents (verifier batch 84).
- [x] Refresh reloads system icons in the current window. The next lookup detects the desktop theme again in Auto mode and reads fresh indexes and paths in either mode. An older lookup cannot restore stale results (verifier batch 83).
- [x] Cancel at the initial ZIP or 7z password prompt leaves no empty output folder, including a ZIP with folder entries before the protected file (verifier batch 84).
- [x] Return the original extraction selection from the worker only when a password retry needs it. Keep the selection on empty input and move it back to the worker on submission without a copy.
- [x] The transfer drawer and ZIP notification displayed CR/LF as `␍␊`. Reading the ZIP confirmed the original archive and member names and contents. The ordinary-name capture matched.
- [x] Private Niri reported `File Manager - line␍␊break` at startup and after Back instead of raw CR/LF. Alt+Up showed `File Manager - normal`.
- [x] The tab and breadcrumb both showed `bad�.zip` instead of a generic `Archive` tab. Alt+Up and Copy returned `bad%FF.zip`. The ordinary ZIP capture matched.
- [x] Enter listed `member.txt` in `bad\xFF.ZiP` and `bad\xFE.TAR.GZ`. Extract Here preserved the distinct stem bytes and member contents. Detection tests also cover `.7z`, `.tar` and `.tgz`.
- [x] Extract Here created `release.2 (2)` beside a file named `release.2`, `release.3` for `release.3.TAR.GZ`, and `Extracted` for `...zip`. All member bytes matched and the existing file stayed intact.
- [x] Compressing `photo.txt` beside a folder called `photo.zip` created `photo (2).zip` instead of `photo.zip (2)`. The ZIP member, original file and folder contents matched.
- [x] Compressing a 254-byte UTF-8 name produced a 254-byte ZIP name with or without ` (2)`. Both archives retained the original member name and contents. The existing destination was unchanged.
- [x] Keep dots in a folder name when compressing it to ZIP. Preserve file, symbolic link and multiple-item naming.
- [x] Do not prompt for a password because an archive error quotes a password-like path. Preserve 7z extraction errors and report cancellation before output or at a conflict.
- [x] Offer a password retry for encrypted 7z data read failures in preview and extraction. Explain possible damage and keep the decoder reason. Do not retry plain reads or output errors as passwords.
- [x] After cancelling a password request, keep the error visible. Reopen Quick Look with Space, Enter or the menu to retry the archive read and prompt only if needed.
- [x] A copy whose permissions the target drive rejects (vfat, exfat, FUSE) ends with a warning in the finished job (user-approved 2026-12-11)
- [x] The MIME database reloads when its files change (user decision 2026-12-11), including rewrites that preserve size and modification time but change the inode’s change time. Each Open With lookup uses the same refreshed MIME database snapshot to classify the filename and rank apps, even if another lookup refreshes the cache at the same time. Tabs without a picker filter skip the picker’s MIME lookup. See [picker filters](docs/specs/file-picker-filters.md).
- Drag move vs copy by drive: user asked "isn't it weird that behavior randomly changes without the user knowing? a mounted path is just path" (2026-12-11); see the follow-up question
- [x] Drag onto a folder always moves; Ctrl held at drop copies; the drag shows Move or Copy; files from other apps stay a copy (user decision 2026-12-11, replaces the 2026-12-09 st_dev rule)
- [x] A cold `--new-window` restores the saved windows plus the new one (user-approved 2026-12-11; cold `--new-window` restores the saved windows and opens one more with the launch intent, so its first save keeps them all)
- [x] Each tab saves its Group By, like its sort (user-approved 2026-12-11)
- [x] A file path typed in the address bar opens its folder and selects the file (user decision 2026-12-11)
- [x] A session saves all open tabs. Each window restores at most 8 (was 32). If the active tab is beyond the first 8, it replaces the eighth tab on restore (user decision 2026-12-11).
- [x] Folder picker returns only a folder the user picked (click or keyboard), else the folder shown: no automatic selection from `--initial-name`, the first Columns entry, or Up/Back (user-approved 2026-12-11)
- config.toml deleted while running: every window resets to defaults and a starter file is written (user decision 2026-12-11: keep)
- Transfers into one folder at once: the later file replaces the earlier, as cp/mv do (user decision 2026-12-11, confirms 2026-12-10 "keep as is"; paste hunt #3)

Declined (2026-12-09): palette entries for custom scripts, paste as link, Group into New Folder, Open Drive.

Declined (2026-12-09): keyboard reordering of Settings sidebar sections, Quick Access and pinned folders (stays drag-only; the Favorites modal has Alt+↑/↓).

## Known keyboard gaps (open)

- [ ] Settings: Tab reaches every pill and swatch, but the content pane does not scroll to the focused one (stock gpui `div` and gpui-kit `Scrollable` ignore autoscroll requests)
- [x] An open context menu takes no keys but Escape (no arrows/Enter); pinned-folder and bookmark rows have no context menu (ctxmenu hunt #3/#5). User 2026-12-11 (reversing an earlier decline): Shift+F10 and the Menu key open the menu of the selection, or of the folder with nothing selected (done 2026-12-11; not in the Trash view or the disk analyzer). User 2026-12-11: Up/Down/Enter in the menu (done 2026-12-11, branch menu-keys: Up/Down wrap, Home/End, Enter runs, hover shares the highlight); pinned/bookmark row menu with Open in New Tab, Open in New Window, Unpin, Properties (done 2026-12-11, branch pinned-menu; Properties is a new read-only dialog). Undo stays per window (user 2026-12-11)
- [x] Share the selected paths between Copy Paths and New Folder with Selection for each menu build. Keep display order and rebuild from the current selection when the menu changes.
- [ ] Command palette and global search: Tab is not kept inside the overlay, and Home/End/PageUp/PageDown move the text caret, not the list (palette hunt #6; where Tab lands not checked)
- [x] QuickLook: Shift+↑/↓ scroll a zoomed PDF page or a text, code or Markdown preview by a line, Shift+PageUp/PageDown by a screen (user choice 2026-12-10); ↑/↓ still change the file


- [x] Empty Trash deletes everything with no question: kept, the Trash view asks no confirmations (user decision 2026-12-10)
- [x] Error toasts stay until clicked or dismissed with Escape (after any open layer); other toasts still clear after 3.2 s (user-approved 2026-12-10)

- [x] File names cut in the middle (Finder style), so the extension stays visible (user request 2026-12-10)
- [x] Full name in a tooltip on a cut file name, only when it is cut (user-approved 2026-12-10). It shows at the pointer: the gpui tooltip cannot be placed over the text as Finder does
- [x] QuickLook, the Columns preview and Grid thumbnails draw an .svg/.svgz as a picture, not its XML text or a generic icon (user-approved 2026-12-10); generic font families come from fontconfig. TIFF/AVIF/HEIC stay icons (user decision 2026-12-10)
- [x] A symlink to a file keeps the link's own size and date in the list (user decision 2026-12-10)
- [x] A folder that changes all the time refreshes at most once a second, plus once when it stops (user-approved 2026-12-10)
- [x] A failed Unmount/Eject moves the tabs it moved to Home back to their folders (user-approved 2026-12-10)
- [x] A tab whose folder is deleted outside the app goes to the nearest parent that exists (user-approved 2026-12-10)
- [x] Only the instance that owns the single-instance socket restores and saves session.json (user-approved 2026-12-10)
- [x] `confirm = true` on a [[scripts]] entry asks before running: script name and item count, Enter runs, Escape cancels (user-approved 2026-12-10)
- [x] `quick_access_order` and `hidden_quick_access` use lowercase names like the other lists (user-approved 2026-12-10)
- [x] External subfolder changes are not watched; sizes update on F5 (user decision 2026-12-10)

## Deferred (low value)

- [ ] Typed letters do nothing in the Trash view (no filter there); the disk analyzer only takes `/` (filter hunt #6)
- [ ] IME commits longer than one character (IBus/fcitx CJK) are dropped while the list has focus, as the workspace has no input handler; `/` first works (filter hunt #7, inferred; dead keys and compose work)
- [ ] Shift+F10 / Menu key do nothing in the disk analyzer (its own key handler) (2026-12-11).
- [ ] GTK bookmarks (and XDG folders) to a folder missing at startup are dropped for the session; pins are kept dimmed instead (sidebar hunt #1; with multiwindow #7)
- [ ] A GTK bookmark to a Quick Access folder shows twice, and several rows (Quick Access, bookmark, the drive) light up for one folder (sidebar hunt #2; behaviour choice)
- [ ] Sidebar sections cannot be collapsed or hidden from the keyboard; the palette has no "Customize Sidebar" (sidebar hunt #3)
- [x] Flat and grouped Grid use the measured pane width after a sidebar resize. Keyboard navigation and selection follow the new rows (sidebar hunt #4).
- [x] Reveal the cursor after Grid installs its rows at the measured width. Grouping, ungrouping or clearing a filter must not leave the selected file offscreen, even after a sidebar resize. Ordinary redraws preserve manual scrolling.
- [ ] The dragged sidebar width is not saved (sidebar hunt #4).
- [x] Sidebar and Quick Access toggles work with repeated names in config.toml. Reset is available when only the collapsed sections differ (sidebar hunt #7).
- [x] When you reorder Quick Access, folders that are missing keep their saved positions (sidebar hunt #8).
- [ ] A `font_size_px` of 26+ makes Big and Biggest the same text size (clamped at 32 px) while rows keep growing; row height ignores `font_size_px`, so a large base font is clipped at Normal (format hunt #6)
- [x] The pane footer groups thousands consistently in item, match, incomplete-folder and selection counts (format hunt).
- [x] Keep Running, Escape, or a click outside Transfers Running restores the previous dialog and its text while transfers continue (Ctrl+Q or window close; multiwindow hunt #2).
- [x] After a Copy or Move, refresh affected folder sizes and their ancestors in every window of this process (multiwindow hunt #4).
- [ ] GTK bookmarks are read at startup and at a config reload only, not when `~/.config/gtk-3.0/bookmarks` changes (multiwindow hunt #7)
- [x] ZIP previews read the selected member by its raw stored name. A damaged earlier local header does not block a direct read of an intact member. Listing still checks all headers.
- [x] TAR and TAR.GZ browsing, QuickLook and selective extraction use the original path bytes. Names that look identical must not merge folders, preview another entry or extract unselected files (archive hunt #4).
- [ ] The sidebar checks each row's folder with `is_dir()` while drawing, and a pane's watcher setup lists its folder on the UI thread: a hung network or USB mount freezes the window (volumes hunt #5); needs the state cached off the UI thread
- [x] [Columns](docs/specs/columns-view.md) reloads an unreadable folder preview when access returns, even through a link whose target is outside the current pane (watch hunt #6).
- [ ] A request forwarded to the running instance while it quits is dropped, and the sender has exited 0 (IPC hunt #7); needs an acknowledgement
- [x] Check duplicate drag identities only for the dragged row. Keep the original selection order and copy only eligible drop sources.
- [x] Borrow listed entries while drawing Grid, Compact, Columns, Details and search results. Preserve thumbnail refresh, theme icons, previews and row actions.
- [x] Refresh retries failed Grid thumbnail lookups without discarding decoded pictures. A freedesktop thumbnail added later can appear without a change to its source file (preview hunt #5).
- [x] On reload, Quick Look and Grid use the local link target's preview stamp. The list still shows the link's own date and size. Press F5 for target changes outside the watched folder (preview hunt #4).
- [ ] Archive passwords are cached by the exact path: the same archive reached by another spelling (through a symlinked folder) asks again (hunt archive #10)
- [x] Revert preference edits when saving fails. Keep completed file operations and report the error (user decision 2026-12-12, config hunt #2).
- [ ] Two windows saving settings at nearly the same time: the later save writes its own copy and can drop the other's change (config hunt #7; inferred)
- [ ] config.toml saves keep comments but normalize some forms: CRLF line ends, inline tables; `~` in `pinned_folders` is not expanded (the palette `theme_file` path is) (config hunt #8; low value)
- [x] Outside the watched folder, a 42 KiB pinned folder became a 123-byte file and then a link. Properties showed `123 B` and then `—`, not the cached 42 KiB.
- [x] Replace or Skip Item showed both 1969 dates and `one␍␊two.txt` on one line. Escape preserved the source and destination bytes. The modern-date control capture matched.
- [x] Properties and Disk Analyzer showed `1969-07-19 19:00` and `1969-12-31 17:59` (−500 ms) in America/Chicago instead of dashes. Both retained `2025-05-05 05:05`.
- [x] Properties distinguished file, broken and folder links in three sidebar pins. Previously all three showed `Folder (symbolic link)`.
- [x] Properties showed `Permission denied (os error 13)` below a mode `000` parent and `Folder` after access returned. A missing pin still showed `Does not exist`. The path displayed CR/LF as `␍␊`.
- [x] Open With and Delete Permanently show `one␍␊two.txt` without a forced break. Escape preserved both files and the copied URI kept `%0D%0A`. The SaveFile portal replacement prompt showed the same markers in the parent path.
- [x] A CR/LF pin stayed on one line in the sidebar, Favorites and Settings. Ctrl+F then `m` opened the original folder, confirmed by `%0D%0A` in the copied file URI. The ordinary Favorites capture matched.
- [x] Ctrl+K: CR/LF in the scope folder and nested folder no longer split the scope or overlap result rows. Ctrl+Enter, Ctrl+A and Ctrl+C preserved all three `%0D%0A` pairs in the nested file URI. The ordinary search screenshot matched.
- [x] Search stops at the same collection limit in the starting folder and a single subfolder. With 1,200 files, Ctrl+K showed 400 of 801+ matches, then exactly 100 for a narrower query. An uncancelled search can report an exact count at twice the display limit. If a VFS search is cancelled, it reports the count as a lower bound (`293ba5c`).
- [x] Search: the combined count for read errors and the 64-level limit says “folders not fully searched” (search hunt #5).
- [x] Address suggestions skip visited and pinned folders that cannot be entered as UTF-8, as Tab completion does (search hunt #6). Never insert replacement characters for invalid bytes.
- [x] Tab and inline suggestions skip CR/LF names. In a private session, Tab left `bad` unchanged for `bad\nonly`. Right opened `document` instead of completing `doc\r\nfile`, and End preserved `keep me`.
- [x] Right and End preserve recent folders with a final space or double quote. Private clipboard URIs changed from the trimmed siblings to `space%20/exact` and `quote%22/exact`. The ordinary folder was unchanged.
- [x] With byte `FF` in `HOME`, `~/Dow` then Right and Enter opened `bad%FF/Downloads/exact` in the installed app. The core test rejects recent suggestions from a different home with a literal `�`.
- [x] Address completion treats repeated separators after `~/` as home-relative. Recent suggestions also work when the home path ends in `/`.
- [x] Ctrl+L and Enter keep `ne\r\nsted` even with `nested` beside it. Private clipboard URIs verified Alt+D restart, typed sibling navigation and Back with CR/LF, a trailing space and invalid bytes. Regression: `python3 scripts/test-unchanged-address.py target/release/file-manager`.
- [x] Address bar: accepting an inline suggestion with `Right` or `End` dismisses the previous `Tab` matches. `Ctrl+L` and `Alt+D` reset both the matches and the suggestion when restarting an edit.
- [x] Quick filter after Ctrl+arrow (search hunt #8): in Columns, filtering out the selection kept the cursor on `c.keep` when it moved from row 3 to row 2. Ctrl+Space selected `c.keep`.
- [x] Undo Copy refuses the whole operation before moving anything if it detects a replacement at a recorded path. It checks a new folder as one item, not its contents; for a merge, it checks recorded copies inside the existing folder. In-place edits and missing copies without replacements do not block Undo. See [copy history](README.md) (transfer hunt #1b).
- [x] Trash Undo and Redo mark affected Disk Analyzer results **Out of date**. Keep the results until a manual rescan succeeds. Do not start a scan automatically.
- [x] Disk analyzer: a rescan of another target showed the new target's capacity on the old tree (analyzer hunt #5, 2026-12-11)
- [x] Disk analyzer is a tab of its own; folders opened from it open in other tabs (analyzer hunt #6; user decision 2026-12-11)
- [x] Analyze Folder keeps walking into drives mounted inside the folder (analyzer hunt #4; user decision 2026-12-11: keep, no change)
- [x] Disk Analyzer: after deleting or trashing the counted hard link, count its bytes on the next surviving path in scan order without a rescan (analyzer hunt #2).
- [x] Disk Analyzer prepares Tree, Top Files and Extensions off the UI thread when a scan finishes. With the worker paused, cancellation, replacement scans, filter edits and Trash preserved the correct results (analyzer hunt #1).
- [x] Keep interactive filtering of displayed Disk Analyzer results synchronous (user decision 2026-12-12; analyzer hunt #1).
- [x] Match names once when Disk Analyzer needs both filtered lists. Ordered results matched the previous build for seven queries on 300,000 files and 20 UI comparisons.
- [x] Rebuild only the Disk Analyzer lists affected by expansion, sorting, or filtering. All three tabs matched the previous build in 42 pane comparisons.
- [x] Reuse a buffer for ASCII names in Disk Analyzer filters. On 500,000 files, a no-match query took 3,031 allocations across Tree and Top Files instead of 1,001,527. Unicode lowercasing and accent handling are unchanged.
- [x] Skip ASCII names when the lowercased query contains non-ASCII text or exceeds the name length. Ordered results matched for 12 queries and 30 UI comparisons. In alternating matcher-only trials on 300,000 files, `报告` fell from 8.0 to 2.0 ms; short ASCII queries ranged from unchanged to 1.5% slower.
- [x] Avoid rebuilding unchanged Disk Analyzer lists after outer whitespace edits, empty Escape, selecting the same suffix, or Clear Filters. All 41 pane comparisons matched. The clear button kept the suffix; the palette cleared combined filters.
- [x] Navigate the Disk Analyzer tree and Top Files without copying all node IDs on each key.
- [ ] Disk analyzer: All Drives skips btrfs subvolumes and internal mounts (analyzer hunt #3)
- [ ] Disk analyzer: the tree does not follow changes made outside the analyzer until Rescan (analyzer hunt #7)
- [x] A watched folder deleted and made again keeps a dead watcher until F5 (nav hunt #6; fixed, see watcher: watch a folder made again)
- [x] Single and bulk renames, their Undo/Redo actions, and rename rollback claim destinations without replacing existing entries. If a later rename fails after a swap, rollback attempts to restore the original names and reports any restore failures (rename hunt #6).
- [ ] F2 during a Columns load does nothing, silently (rename hunt #7a)
- [x] Bulk Rename: snake_case and kebab-case leave a stem with no letters or digits unchanged. Other rules still apply (user decision 2026-12-12, rename hunt #8a).
- [x] Bulk Rename with no rules or a Find that does not match keeps surrounding spaces, trailing dots and control characters in existing names (rename hunt #8b).
- [x] If a restored tab’s folder disappears before first activation, the tab opens the nearest surviving parent without adding the deleted path to Back history (nav hunt #8).
- [x] After a successful save, Settings clears notices about corrected config.toml values in every window. Theme errors and existing error toasts remain (settings hunt).
- [x] The command palette includes paths when the same sidebar name leads to different folders (settings hunt).
- [ ] `show_hidden_files` edited in config.toml applies to new tabs only; the reload toast does not say so (settings hunt)
- [x] Themes that follow the system (`files_system`, `pi_system`) change open windows when the desktop's light/dark mode changes (settings hunt). `scripts/test-system-mode.py` checks it with a stand-in settings portal.
- [x] Drive rows in the sidebar show free and total space as text; it is measured again also after a permanent delete and Empty Trash (user request 2026-12-28).
- [x] Ctrl+PageUp / Ctrl+PageDown open the previous / next sidebar row, also from Trash and the disk analyzer, whose tabs moved to Ctrl+← / Ctrl+→ (user request 2026-12-29).
- [ ] With the next release, pin gpui-widgets `b66545f3b6d5d5a9add20a850b0f7d8a941c1b0a` (darker focus borders, ring and text cursor in light mode; `Button::option`).
  - [ ] Use `Palette::accent_mark()` for the app's own focus borders.
  - [ ] Use `Button::option(on)` for the choices in `ui/modals/appearance.rs`, now grey pressed buttons: a pale accent tint with a check mark (user decision). The app must serve the check icon from `gpui_widgets::icon_asset`.
- [ ] Trashing to a per-mount Trash writes an absolute `Path=` (the spec wants it relative to the top dir), so a drive mounted elsewhere restores to the old path (trash hunt #4); written by the `trash` crate
- [x] A failed Trash refresh hides stale counts and bulk buttons, prevents actions on hidden rows and keeps Refresh available. An inaccessible home Trash `info` folder is a read error, not an empty Trash (trash hunt #8).
- [ ] A Trash reload keeps the cursor row number, not the item, and resets the Shift anchor (trash hunt #5; the row rule is documented)
- [ ] A Trash restore that races Empty Trash on the same item can partly restore it
- [ ] Terminal=true apps always get `<terminal> -e argv...`; terminals that want `--` or one string may fail (open-with hunt #3; inferred)
- [ ] Open With ignores `TryExec`, localized `Name[xx]`, DBusActivatable-only entries and `applications/` subfolders (open-with hunt #6/#7)
- [x] A quick click on a parent breadcrumb or a middle-click closing the first tab discards the pending path tooltip. With the pointer still, neither old path appeared. Hovering again showed the parent or remaining tab’s path. Two tabs on the same folder stayed independently selectable.
- [x] Opening, selecting, closing or restoring tabs reveals the active tab with minimal scrolling, including when the window manager assigns a narrower width at startup. Ordinary redraws preserve manual scrolling (tabs hunt #3).
- [x] With the tab bar hidden, extra tabs still exist and Ctrl+W/Ctrl+Tab act on them (tabs hunt #5): the tab bar can no longer be hidden
- [x] Disk Analyzer counted a file on a 4,123-byte path after F5: 42 KiB logical, 44 KiB allocated, 38 folders. The old release reported zero files and one unreadable folder.
- [x] Listing and search return the same long-path file without an incomplete-search warning. The installed listing changed from zero items to one 42 KiB file on a 4,123-byte path, including after F5.
- [x] Recursive sizes include files beyond the absolute path limit when their parent can be opened. A 4,128-byte path gave no selection total before the fix and 42 KiB after it, including after F5.
- [ ] Size sort in a busy folder: each watcher reload drops cached folder sizes, so rows jump as sizes come back; a change deep in a subfolder leaves its size stale (sort hunt #6; inferred). If a reload is already queued when a listing finishes, that listing skips the size walk. A later reload can still cancel a walk that has started, so frequent changes can delay size results.
- [x] Group by Date Modified keeps "Unknown date" last in both sort directions (sort hunt #7; decision in `03d5e41`).
- [x] Archive folders show the latest known date from the folder and its contents, including dates before 1970. Missing or out-of-range dates do not replace a known date.
- [ ] Date groups are day ranges (2-6 days "This Week"), not calendar weeks/months (sort hunt #8)
- [ ] `photo (2).jpg` sorts before `photo.jpg`: names compare with the extension (sort hunt, cosmetic)
- [ ] Picker killed by SIGTERM/SIGHUP exits 143/129, which the portal script reports as a failure, not a cancel (picker hunt #3; inferred, backend source not on disk)
- [x] Save picker: keep the exact name chosen from the list or supplied at launch until the first edit. Trim and validate typed names as before (picker hunt #4).
- [x] Save picker: report a failed target lookup instead of skipping the Replace prompt on permission errors (picker hunt #5).
- [ ] Save picker: no check that the folder is writable (picker hunt #5).
- [x] CLI: `--standalone` and `--no-single-instance` are literal picker option values and literal paths after `--` (picker hunt #6).
- [ ] Picker CLI: no `--opt=value`; picker-only flags without a picker flag are ignored silently; contradictory flags accepted (picker hunt #6)
- [ ] A malformed `--filters` (an empty line) exits 2 even for a folder picker that ignores filters (picker hunt #7)
- [ ] A save start path that is a file name, not a folder, shows Home (picker hunt #8; depends on what the backend passes)
- [ ] Extracted folders get umask modes, not their stored mode (a 0700 folder becomes 0755); setting it needs to wait until the folder is filled (create hunt #3)
- [x] Compress publishes only finished ZIPs, reserves numbered names across windows and never replaces a late arrival (create hunt #5). See [Compress to ZIP](README.md#features).
- [x] Extract asks how to handle a file clash when `a/b` and `a\b` map to the same output file in ZIP, 7z and TAR archives. A repeated TAR member still updates its own copy (create hunt #2).
- [x] When different separators make two archive files share a displayed path, QuickLook and single-file extraction use the selected member. Selecting the folder for extraction still includes both.
- [ ] No ~/Templates for New File (create hunt #8, feature)
- [x] The status bar marks a nonzero selection total with “≥” if a selected size is partial or unknown (properties hunt #6).
- [ ] The status bar counts a hard link once per selected item (properties hunt #6).
- [x] After Ctrl+H hides the item in Quick Look, the preview follows the new selection or closes if nothing is selected.
- [x] Quick Look counts all immediate entries, including hidden items. It counts a symbolic link to a folder as a file, using the link’s byte length (user decision 2026-12-12, properties hunt #7).
- [ ] Drive "used" includes reserved blocks (total - bavail), about 5% more than df's Used on ext4 (properties hunt #8)
- [ ] Thumbnail and icon jobs share one FIFO worker with no cancellation: rows scrolled past and folders left still decode first (thumbnail hunt #1)
- [ ] A panicking decoder ends the shell worker: no thumbnails or icons until restart (thumbnail hunt #4; trigger inferred, so not fixed speculatively)
- [ ] Thumbnail cache lookup canonicalizes the path (GNOME hashes the path as given) and reads only normal/ and large/ (thumbnail hunt #3)
- [ ] A ZIP entry flagged as made on DOS loses its Unix type bits in the zip crate, so a crafted DOS-flagged FIFO is extracted as an empty file (verifier batch 82)
- [x] A second transfer conflict leaves the active prompt’s “Apply to all” checked. Answering the active prompt clears the box for the next transfer (paste hunt #5).
- [x] Copy and Move refuse to place or merge a folder into itself through a bind mount of that folder or a descendant. Nested merges also check for a path back into the original source tree (paste hunt #2).
- [x] Pasting a file into a bind mount of its parent follows the [same-folder rules](docs/specs/clipboard.md). A separate hard link in another folder still prompts.
- [x] Internal drag hover checks paths and Ctrl without reading source or target metadata (`519ab07`, paste hunt #6). Sidebar rows share one folder check for dimming and drop availability.
- [ ] The watch follows the folder's inode: after an ancestor is renamed, the pane keeps the old path until the next change, then jumps to the nearest existing parent instead of following (watch hunt 2026-12-11 #4); a repointed symlinked folder is not noticed
- [ ] A write through mmap sends no inotify modify event, so the listing keeps the old date until F5 (watch hunt #5)
- [x] When a folder opens without read permission, watch its entry in the readable parent. Reload and watch the folder directly when access returns (watch hunt #6).
- [ ] Preview: the wait for a shell-worker thumbnail has no bound (`loaders.rs` `rx.recv()`), so a preview queued behind many grid thumbnails or a hung mount stays on Loading (preview-fav hunt #4; inferred)
- [x] On reload, Quick Look and Grid can detect equal-size local edits even when the modification time (`mtime`) is restored. The local preview stamp includes the inode change time (`ctime`). Archive entries use the archive file's stamp. External changes inside subfolders that are not watched still need F5 (preview-fav hunt #5).
- [x] Reopening Quick Look or pressing F5 recalculates a local folder summary even if an edit inside the folder did not change its timestamp (preview-fav hunt #5).
- [ ] PDF preview: pdfinfo/pdftoppm run with no timeout or kill; a PDF that hangs them leaves the process running (preview-fav hunt #6; inferred)
- [ ] TAR / TAR.GZ entry previews read the archive from its start for each entry; fast Up/Down queues full reads that cannot be cancelled (preview-fav hunt #7)
- [x] Palette: Quick Look, Pause/Resume/Cancel All and Clear Finished are listed only when they have something to act on (palette hunt #7; user decision 2026-12-11)
- [x] Toasts stack: errors stay listed until clicked or Escape (newest first), at most 5; a toast that times out shows above them and replaces the previous one (quicklook hunt #2; user decision 2026-12-11)
- [x] Ctrl+A moves the cursor: the preview and Quick Look follow it (quicklook hunt #1)
- [x] Quick Look: a held K or M acts once (quicklook hunt #5)
- [x] Repeating Create Link on a 254-byte file kept ` - symlink (2).txt` and ` - hardlink (2).txt` instead of cutting the labels to `syml` and `hard`. Both pairs resolved to the source.
- [x] Create Symlink Here produced `release.1.2 - symlink`. For a 254-byte UTF-8 file, the 254-byte symlink and 255-byte hardlink kept `.txt` and resolved to the original file.
- [x] Create Link keeps a non-UTF-8 target name (quicklook hunt #6)
- [ ] Quick Look video: the two ffprobe runs of a start cannot be stopped (a stopped start now skips the poster decode); on a hung mount they stay (quicklook hunt #3)
- [x] The sound ffmpeg of a playing video outlives a crash or SIGKILL of the app (quicklook hunt #4; fixed with PR_SET_PDEATHSIG)
- [x] A click on the old folder's rows while a new folder loads no longer selects the new folder's item at that row (selection hunt #4)
- [x] Changing folders clears the old rows immediately. Ctrl+Shift+R during a load cannot offer the previous folder’s files for Bulk Rename (selection hunt #4).
- [ ] Grouped Grid view has no rubber-band selection and a click on empty space does not clear the selection; the grid marquee math ignores group headers (selection hunt #1)
- [x] Ctrl+arrow focus on an unselected item: deleting the selected item selects the item at the cursor's old row, not the focused item (selection hunt #3): a deleted selection now selects the item just below it (user decision 2026-12-11)
- [x] Press without modifiers on an item in a multi-selection: if a watcher reload or sort occurs before release, release selects only the item originally pressed. If that item is gone, release does not collapse the selection (selection hunt #6).
- [x] Ctrl+marquee keeps the original selection by location, not by previous row number, through a reload or re-sort. The current rectangle selects the items it now covers (selection hunt #6).
- [ ] After a marquee the keyboard anchor is the lowest hit, not where the drag started; an empty non-Ctrl drag drops the cursor (selection hunt #7; behaviour choice, low)
- [ ] Search shows and matches non-UTF-8 names in their lossy form; two names that differ only in such bytes look the same (palette hunt #8)
- [x] Only the final transfer event carries the list of paths whose permissions the drive refused (verifier batch 85).
- [ ] The Theme row's "Overridden by theme_file" note shows even when the saved pill already matches the forced mode (verifier batch 85)
- [ ] A launched app that fails while a child it started still holds its stderr gets a toast without the last stderr line: the `tail -c` helper forwards only at end-of-file, and the reaper waits 250 ms (verifier batch 87 #3, run: `sh -c 'echo boom >&2; (sleep 4 &); exit 3'`). A streaming reader that ignores EPIPE (for example a helper mode of the app binary) would fix it
- [x] Unmount/Eject does not check running transfers, extractions or compressions on the drive; a paused or prompting job can lose its drive mid-way (unmount hunt #1); windows do not see each other's jobs. User 2026-12-11: ask "cancel jobs and unmount?". Done 2026-12-11 (branch unmount-jobs): a dialog lists the jobs on the drive, confirming cancels them and unmounts once they stopped; compressions are drawer jobs now so they can be cancelled
- [x] Unmount hunt #3 (`3f4851d`): If the mount ID at the same path changes between mount-table reads, File Manager reloads affected panes and rebinds their directory watchers. A replacement that reuses the same ID at the same path between reads is not detected. The `3f4851d` check in a private mount namespace showed `replacement.txt` in place of `original.txt`, then `watch.txt`, without F5.
  - `858cbc7`: A detected mount change clears cached folder sizes under the mount point and reloads the local parent listing to refresh the mount entry’s metadata, even when folder size calculation is off. With folder size calculation on, it also reloads local ancestor listings to refresh recursive totals. Private bind mount and unmount checks showed the entry change from 2 to 42 to 2 KiB and its ancestor from 3 to 1 to 3 KiB. Symlink aliases outside the mount path are not covered.
- [ ] The disk analyzer is not cancelled or marked stale when its drive is unmounted; folders that vanish mid-scan count as empty, not unreadable (unmount hunt #4; inferred)
- [x] Two mounts stacked on one mount point: the sidebar row shows the first (hidden) device, Unmount acts on the last (unmount hunt #5). Done 2026-12-11: only the mount in effect is listed
- [x] No in-flight guard for Unmount: a second Unmount/Eject of a drive while the first runs is ignored (unmount hunt #6, 2026-12-11). LUKS unlock left as is: a second unlock needs the password prompt again
- [ ] A LUKS drive unlocked but not mounted has no row anywhere; Unmount can leave one when the backing device is not found (lock step skipped silently) (unmount hunt #7; inferred)
- [x] Unmount/Eject are offered for network and FUSE mounts, which unmount_volume rejects as "not a mounted drive" (unmount hunt #8). Done 2026-12-11 (Supervisor decision: hide them; another unmount backend is new scope)
- [x] A failed redo of an overwriting Move or Copy has already trashed the replaced files it restored on undo; the entry is dropped (ctxmenu hunt #2). Done 2026-12-11: redo checks first; it also refreshes the replaced files' Trash ids
- [x] Check for missing Trash records and data before undoing an overwrite or redoing a copy (ctxmenu hunt #6). See [overwrite behavior](README.md).
- [x] Restore identified files moved to the Trash by a failed overwrite redo or copy undo, including when a later destination cannot be trashed (ctxmenu hunt #6).
- [x] Check access to the source folder before trashing an item. A denied rename in a read-only folder left an unlisted empty file in the Trash (permissions hunt #6).
- [ ] A multi-item restore can still fail after some items are back in place (ctxmenu hunt #6; the drop-on-failure rule is approved)
- [ ] Undo of one move of same-name items from two folders with Overwrite fails (bug hunt 2026-12-28 #5, move variant; reproduced). The last item stays at the destination, the others stay in the Trash. The fix must alternate moving back and restoring.
- [ ] Second bug hunt (2026-12-29), left open because harm is small and a refresh, rescan or restart corrects it:
  - A scan blocked on a stalled share keeps the shared walker threads, so a new scan waits (#14).
  - Folder sizes seen through a symlinked ancestor stay old until F5 after a transfer by the real path (#28).
  - A folder deleted through a linked parent keeps its pin (#35).
- [x] Pin to Sidebar on a pinned folder does nothing, with no message (ctxmenu hunt #4). Done 2026-12-11: info toast
- [x] Empty `in:` / `path:` filters ask for part of a path, not a folder name (palette hunt #5). See [Search](README.md#search).

## Waiting for user decisions (asked 2026-12-11)

- [x] Copy/Move with Overwrite destroys the replaced file, and Ctrl+Z then trashes the copy (transfer hunt #1). Done 2026-12-11 (branch overwrite-undo): the replaced file is trashed first and Ctrl+Z restores it
- [x] A cold `--new-window` (no instance running) opens one window and its first save drops the other saved windows from session.json (nav hunt #1, traced): restore them plus the new one, or never save (done 2026-12-11: restore them plus the new one)
- [ ] A session keeps 32 tabs per window: tabs past 32 are dropped at the next start and the active one can change (nav hunt #2, run)
- [x] Restored tabs start ungrouped: neither the tab's Group By nor `default_group_by` applies (nav hunt #3)
- [x] A file path typed in the address bar opens a listing error (nav hunt #5): open the parent with the file selected, or open the file
- [x] ~~Script/app failures show only "Launched"; exit status goes to stderr (scripts hunt #2)~~ (scripts removed 2026-12-11)
- [x] ~~A background script gets the folder appended as an argument (`git pull <dir>`) (scripts hunt #3)~~ (scripts removed 2026-12-11)
- [x] ~~.sh/.py scripts ignore their shebang (scripts hunt #4a)~~ (scripts removed 2026-12-11)
- [x] ~~A script's working dir and {dir} depend on which selected item was right-clicked (scripts hunt #5)~~ (scripts removed 2026-12-11)
- [x] Trash view: no PageUp/PageDown, Ctrl+Shift+arrows do not extend, Ctrl+Home/End replace the selection (keys hunt #5)
- [x] After the last transfer conflict or Transfers Running question is dismissed, focus returns to the address bar or input dialog (New Folder, Rename) with typed text intact (keys hunt #4).
- [x] A copy to a drive that rejects chmod (vfat, exfat, some FUSE) warns in the finished Transfers row instead of only stderr; job still Completed (transfer hunt #8)
- [x] Drag: Ctrl copy at drop, always move otherwise (views hunt #1; Shift not bound); drop on sidebar places and tabs (views hunt #2)
- [x] An Accent/Theme pill is saved but a [colors] or theme_file override wins, silently (settings hunt #1). Done 2026-12-11 (branch override-pills): the rows now say which override wins and what it forces
- [x] Launched apps get SIGPIPE when the file manager quits: their stderr is a pipe read by a file manager thread since launch-errors (verifier batch 85, run); asked 2026-12-11. Done 2026-12-11 (branch stderr-reader): a `tail -c 4096` helper reads the app's stderr and forwards its last bytes only at EOF, so it keeps draining after the file manager exits and the app never sees SIGPIPE from the missing reader; the failure toast still gets the exit code and last stderr line
- [x] Sidebar Home (and Trash) rows take no drops (verifier batch 85); asked 2026-12-11. Done 2026-12-11 (branch home-trash-drop): Home takes drops like a pinned place (move, Ctrl copies); Trash trashes undoably; archive members are not trashable
- [x] A pin and its Ctrl+F key keep the old path after the app renames or moves the pinned folder (preview-fav hunt #2, run); asked 2026-12-11. Done 2026-12-11 (branch pin-follow): see [Favorites](docs/specs/favorites.md) for when pins follow or are removed.
- [x] A non-UTF-8 text file previews as a generic icon with no reason (preview-fav hunt #3, run); asked 2026-12-11. Done 2026-12-11 (branch lossy-text): a text/code file that is not UTF-8 previews lossily (U+FFFD) with the note "Not UTF-8: some characters cannot be shown"; NUL-binary files keep the binary behaviour
- [ ] config.toml deleted while running resets every window to defaults and writes a starter file (settings hunt #2)
- [x] Disk Analyzer palette items change hidden state outside the analyzer (settings hunt #4)
- [x] ~~The scripts/ folder is not watched: new scripts show after a config save, Reload or restart (settings hunt #7)~~ (scripts removed 2026-12-11)
- [ ] Trash: the Delete key, the row’s Delete permanently icon, and Empty Trash have no confirmation (trash hunt #1). The cursor stays on a row, but a deleted selection does not transfer to the next item.
- [x] Trash rows ignore mouse clicks (trash hunt #7)
- [x] Open With hides NoDisplay=true apps that handle the type (open-with hunt #5)
- [x] Open With / editor / terminal launches that exit non-zero report nothing but stderr (open-with hunt #2). Done 2026-12-11 (branch launch-errors): a toast with the exit code and the last stderr line
- [x] Closing the only tab navigates it Home (tabs hunt #2). Done 2026-12-11: closing the last tab closes the window
- [x] Group by Date ignores the sort direction (sort hunt #4). Done (branch date-group-order)
- [x] Closing the Disk Analyzer tab does not cancel its scan (tabs hunt #4)
- [x] Folder picker returns the auto-selected first subfolder (Columns) or the folder left by Up/Back, not the folder shown (picker hunt #1/#2)
- [x] A new item hidden by the view is created silently (create hunt #7)
- [x] No mid-extraction cancel (create hunt #1; Cancel added 2026-12-11, no size limit)
- [x] Folder sizes cross into mounted drives (properties hunt #1)
- [x] Copy Path refuses non-UTF-8 names instead of copying lossy text (properties hunt #5).
- [x] Drive free space is measured only at startup and on mount changes (properties hunt #4)

## Blocked

- Deploy to aso only (user, 2026-12-18): run `./deploy.sh` in `~/.worktrees/file-manager-master` on aso and check the installed sha there. File Manager is not installed on agent-server; test there headlessly only.
