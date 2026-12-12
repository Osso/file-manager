# Columns view

Columns view is the default local view. It shows a directory and its context in three columns. The view is implemented in `crates/file-manager-app/src/ui/columns.rs`.

## What it must do

- [x] File labels show `␍` for carriage return and `␊` for line feed on a single line. Displaying these markers does not change the name used for file operations. Test: `file_labels_show_each_line_break_without_changing_the_name`.
- [ ] Show the parent directory at 20% width, the current directory at 30%, and the preview in the remaining space. The current directory handles keyboard selection.
- [x] One click on a file in the parent column shows the parent in the middle column, selects only that file and previews it, even if two names display the same text. One click on a sibling folder enters it directly. The right column stays a preview.
- [ ] Preview a selected directory as a listing and a selected file as an inline preview. Apply the pane's sort and hidden-file settings to directory listings.
- [x] If a folder preview starts without read permission and the target's parent can be watched, reload it when access returns. This includes links to folders outside the current directory. Keep the same selection and show later changes inside the folder.
- [ ] Use Up and Down to move the selection, Home and End to select the first and last item, and Page Up and Page Down to move 15 items. Right and Enter open the selected item.
- [ ] Use Left to go to the parent directory and restore the selection to the directory just left. Backspace never goes up (user decision 2026-12-11).
- [x] When the location changes, including Back and Forward, clear the middle column immediately. Commands such as Bulk Rename must not act on the previous folder’s entries. Refreshing the same folder keeps the listing usable. Test: `a_pane_loads_only_until_its_location_is_listed`.
- [ ] Typing in the list appends to the filter without moving focus or selecting a match. Backspace removes the last filter character. Only matching names remain visible. Arrows and Enter retain their list actions. Enter has no filter action. There is no type-ahead jump (user decision 2026-12-11). The filter matches Unicode letters without case sensitivity and without accents (`e` finds `Éclair`), as the name sort does (test: `the_filter_ignores_case_and_accents`). `/` opens the filter without typing into it; the picker focuses it with Ctrl+F.
- [x] Use Columns as the default view, and read another default from `config.toml`. Test: `columns_config_round_trip`, `parses_sectioned_config_toml_with_colors_and_scripts`.
- [ ] Allow the user to select another default view in Settings.

## How it works

- [Columns view architecture](../wiki/systems/columns-view.md) (not yet written).

## Implementation inventory

- `crates/file-manager-app/src/ui/columns.rs` — column layout and preview content.
- `crates/file-manager-app/src/ui/views/compact.rs` — interactive current-directory listing.
- `crates/file-manager-app/src/ui/inline_preview.rs` — inline file preview.
- `crates/file-manager-app/src/ui/workspace/keyboard.rs` — keyboard navigation and quick-filter edits without moving focus from the list.
- `crates/file-manager-app/src/ui/workspace/navigation.rs` — parent navigation and item opening.
- `crates/file-manager-core/src/workspace_model.rs` — selection, navigation, and the quick filter.
- `crates/file-manager-core/src/settings/mod.rs` — default view setting.
- `crates/file-manager-app/src/ui/modals/appearance.rs` — default view selection in settings.
- `crates/file-manager-app/src/ui/workspace/settings.rs` — applies the default view setting.
- `crates/file-manager-core/src/config_toml/parse.rs` — reads the default view setting.
- `crates/file-manager-core/src/config_toml/render.rs` — saves the default view setting.

## Tests asserting this spec

- `crates/file-manager-core/src/workspace_model.rs` — navigation, selection restoration, and filter tests.
- `crates/file-manager-core/src/workspace_model/filter_tests.rs` — `columns_filter_hiding_the_selection_selects_no_match` checks that a filter which hides the selected item leaves the model selection empty even when matches remain, including after a listing refresh.
- `crates/file-manager-app/src/ui/columns.rs` — `directory_preview_follows_the_pane_sort_and_hidden_setting` checks the selected folder’s preview in name order, then by descending size with hidden files off and on.
- `crates/file-manager-core/src/config_toml/render.rs` — Columns default and configuration test.
- `crates/file-manager-core/src/config_toml/parse.rs` — alternative default view setting test.

## Known gaps (current cycle)

- [ ] No test asserts column widths or which column accepts input.
- [x] `parent_click_enters_a_folder_but_selects_a_file_for_preview` checks the navigation target and the file selected for preview.
- [ ] Selection movement has tests, but no test asserts the keyboard bindings, a full 15-item page step, or opening the selected item with Right or Enter.
- [ ] Parent navigation and selection restoration have tests, but no test asserts the Left binding.
- [ ] The quick-filter model tests cover matching and selection, but do not check that the file list retains keyboard focus when the user types a filter in the GUI.
- [ ] Configuration tests cover the default view setting, but no test asserts the settings dialog or that new tabs use the changed default.

## Out of scope

- Other view modes and archive presentation: this spec covers the local Columns view.
