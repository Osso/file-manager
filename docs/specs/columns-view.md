# Columns view

Columns view is the default local view. It shows a directory and its context in three columns. The view is implemented in `crates/file-manager-app/src/ui/columns.rs`.

## What it must do

- [ ] Show the parent directory at 20% width, the current directory at 30%, and the preview in the remaining space. The current directory is the interactive column.
- [ ] Preview a selected directory as a listing and a selected file as an inline preview. Apply the pane's sort and hidden-file settings to directory listings.
- [ ] Use Up and Down to move the selection, Home and End to select the first and last item, and Page Up and Page Down to move 15 items. Right and Enter open the selected item.
- [ ] Use Left or Backspace to go to the parent directory and restore the selection to the directory just left.
- [ ] Select a matching name when the user types a prefix. Match Unicode letters without case sensitivity and without accents (`e` finds `Éclair`), as the name sort does; the `/` filter matches the same way. Start a new prefix if more than 750 ms has elapsed since the last input. A first letter moves to the next match; a further letter keeps the current item while it still matches (test: `a_longer_type_ahead_prefix_keeps_the_item_that_still_matches`).
- [x] Use Columns as the default view, and read another default from `config.toml`. Test: `columns_config_round_trip`, `parses_sectioned_config_toml_with_colors_and_scripts`.
- [ ] Allow the user to select another default view in Settings.

## How it works

- [Columns view architecture](../wiki/systems/columns-view.md) (not yet written).

## Implementation inventory

- `crates/file-manager-app/src/ui/columns.rs` — column layout and preview content.
- `crates/file-manager-app/src/ui/views/compact.rs` — interactive current-directory listing.
- `crates/file-manager-app/src/ui/inline_preview.rs` — inline file preview.
- `crates/file-manager-app/src/ui/workspace/keyboard.rs` — keyboard navigation and type-ahead.
- `crates/file-manager-app/src/ui/workspace/navigation.rs` — parent navigation and item opening.
- `crates/file-manager-core/src/workspace_model.rs` — selection, navigation, and prefix matching.
- `crates/file-manager-core/src/settings/mod.rs` — default view setting.
- `crates/file-manager-app/src/ui/modals/appearance.rs` — default view selection in settings.
- `crates/file-manager-app/src/ui/workspace/settings.rs` — applies the default view setting.
- `crates/file-manager-core/src/config_toml/parse.rs` — reads the default view setting.
- `crates/file-manager-core/src/config_toml/render.rs` — saves the default view setting.

## Tests asserting this spec

- `crates/file-manager-core/src/workspace_model.rs` — navigation, selection restoration, and type-ahead matching tests.
- `crates/file-manager-app/src/ui/columns.rs` — directory listing sort and hidden-file tests.
- `crates/file-manager-core/src/config_toml/render.rs` — Columns default and configuration test.
- `crates/file-manager-core/src/config_toml/parse.rs` — alternative default view setting test.

## Known gaps (current cycle)

- [ ] No test asserts column widths or which column accepts input.
- [ ] The listing helper has a test, but no test asserts that the selected item determines the preview or that the pane settings reach the preview listing.
- [ ] Selection movement has tests, but no test asserts the keyboard bindings, a full 15-item page step, or opening the selected item with Right or Enter.
- [ ] Parent navigation and selection restoration have tests, but no test asserts the Left and Backspace bindings.
- [ ] Unicode prefix matching has a test, but no test asserts selection from typed input or the 750 ms timeout.
- [ ] Configuration tests cover the default view setting, but no test asserts the settings dialog or that new tabs use the changed default.

## Out of scope

- Other view modes and archive presentation: this spec covers the local Columns view.
