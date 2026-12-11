# File picker filters

The external picker (`--file-picker` / `--save-picker`) can be given file-type filters: only
files matching the active filter are listed, folders always are (navigation), and a folder
picker ignores filters entirely.

## What it must do

- [x] `--filters <text>` / `--current-filter <text>` on the command line. The text is one filter
  per line (`<name>\t<rule>...`); a rule is `glob:<pattern>` (case-sensitive, on the file name)
  or `mime:<type>`. Malformed text (empty name, a rule without `glob:`/`mime:`) is a CLI error.
  Test: `parse_filters`, `malformed_filter_text_is_a_cli_error`.
- [x] The active filter is the current one when it equals (name and rules) a listed filter;
  given but unlisted it is appended and active; with none given the first listed is active.
  No filters at all: behaviour unchanged. Test: `resolve_filters`, `parses_picker_filters_and_the_current_one`.
- [x] A file matches when any rule matches. `mime:` rules use the type shared-mime-info gives
  the name (alias-resolved, transitive subclasses, `type/*`, and the implicit parents:
  `text/*` is under `text/plain`, everything but `inode/*` under `application/octet-stream`).
  Test: `a_filter_matches_by_exact_alias_subclass_and_implicit_types` (fixture MIME db in a
  temp XDG data dir).
- [x] The filter applies where the listing is built, so selection, cursor, type-ahead, item
  counts and the quick filter all respect it. Test: `a_picker_listing_hides_non_matching_files_but_keeps_folders`.
- [x] The picker footer names the active filter and hints `Ctrl+T` when there are 2+ filters.
  `Ctrl+T` / `Ctrl+Shift+T` step the filter (wrapping), keeping the cursor on its item when it
  is still listed; with fewer than 2 filters the keys keep their usual behaviour. Tested by
  unit tests (`switching_filter_keeps_the_cursor_on_a_still_visible_item`) and a headless
  smoke probe (`scripts/smoke.sh` with a wrapper adding the flags).
- [ ] The portal backend passes `TERMFILECHOOSER_FILTERS` / `TERMFILECHOOSER_CURRENT_FILTER`
  (being changed in parallel); the bridge script forwards them when non-empty.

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
