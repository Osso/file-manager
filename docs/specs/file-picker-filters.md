# File picker filters

The external picker (`--file-picker` / `--save-picker`) can be given file-type filters: only
files must match the active file-type filter. Folders are not subject to that filter, and a
folder picker ignores file-type filters. The quick name filter still applies.

## What it must do

- [x] `--filters <text>` / `--current-filter <text>` on the command line. The text is one filter
  per line (`<name>\t<rule>...`); a rule is `glob:<pattern>` (case-sensitive, on the file name)
  or `mime:<type>`. Malformed text (empty name, a rule without `glob:`/`mime:`) is a CLI error.
  Test: `parse_filters`, `malformed_filter_text_is_a_cli_error`.
- [x] The active filter is the current one when it equals (name and rules) a listed filter;
  given but unlisted it is appended and active; with none given the first listed is active.
  No filters at all: behaviour unchanged. A folder picker resolves no filters, so it names
  none and `Ctrl+T` opens a tab. Test: `resolve_filters`,
  `parses_picker_filters_and_the_current_one`, `a_folder_picker_resolves_no_filters`.
- [x] A file matches when any rule matches. `mime:` rules use the type shared-mime-info gives
  the name (alias-resolved, transitive subclasses, `type/*`, and the implicit parents:
  `text/*` is under `text/plain`, everything but `inode/*` under `application/octet-stream`).
  Test: `a_filter_matches_by_exact_alias_subclass_and_implicit_types` (fixture MIME db in a
  temp XDG data dir).
- [x] The filter applies where the listing is built, so selection, cursor, item
  counts and the quick filter all respect it, in every tab (a tab opened in the picker gets
  the active filter). Test: `a_picker_listing_hides_non_matching_files_but_keeps_folders`;
  the new tab by a headless smoke probe.
- [x] The picker footer names the active filter and hints `Ctrl+T` when there are 2+ filters.
  `Ctrl+T` / `Ctrl+Shift+T` step the filter (wrapping), keeping the cursor on its item when it
  is still listed; with fewer than 2 filters the keys keep their usual behaviour. Tested by
  unit tests (`switching_filter_keeps_the_cursor_on_a_still_visible_item`) and a headless
  smoke probe (`scripts/smoke.sh` with a wrapper adding the flags).
- [x] While Quick Look is open, a file-type change or an edit to the quick name filter can
  change the primary selection. Quick Look then previews the new item or closes if nothing
  remains selected. `Ctrl+F` focuses the quick name filter. Clearing it does not reopen Quick Look.
- [x] The portal backend passes `TERMFILECHOOSER_FILTERS` / `TERMFILECHOOSER_CURRENT_FILTER`
  (xdg-desktop-portal-termfilechooser 5031652, OpenFile and SaveFile); the bridge script
  forwards each when non-empty.

## How it works

- The database (`globs2`, `subclasses`, `aliases`) is loaded once per process
  (`mime_db()`), shared with `mime_type_for_path`.
- The listing predicate is installed on the pane (`entry_filter`); core owns only the
  folders-always rule.

## Implementation inventory

- `crates/file-manager-core/src/picker_filter.rs` — filter types, parsing, resolution, stepping.
- `crates/file-manager-platform/src/linux_desktop/mime.rs` — `MimeDb`, `FilterMatcher`.
- `crates/file-manager-platform/src/single_instance.rs` — `--filters` / `--current-filter`.
- `crates/file-manager-app/src/ui/workspace/file_picker.rs` — install/switch the active filter.

## Tests asserting this spec

- `crates/file-manager-core/src/picker_filter.rs`, `crates/file-manager-platform`
  (`single_instance`, `linux_desktop::mime`), `crates/file-manager-app` (`ui::workspace::file_picker`).
