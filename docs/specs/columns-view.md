# Columns view

Columns view is the default local view. It shows a directory and its context in three columns. The view is implemented in `crates/file-manager-app/src/ui/columns.rs`.

## What it must do

- [ ] Show the parent directory at 20% width, the current directory at 30%, and the preview in the remaining space. The current directory is the interactive column.
- [ ] Preview a selected directory as a listing and a selected file as an inline preview. Apply the pane's sort and hidden-file settings to directory listings.
- [ ] Use Up and Down to move the selection, Home and End to select the first and last item, and Page Up and Page Down to move 15 items. Right and Enter open the selected item.
- [ ] Use Left or Backspace to go to the parent directory and restore the selection to the directory just left.
- [ ] Select a matching name when the user types a prefix. Match ASCII letters without case sensitivity and clear the prefix after 750 ms without input.
- [ ] Use Columns as the default view; allow the user to select another default in settings.

## How it works

- [Columns view architecture](../wiki/systems/columns-view.md) (not yet written).

## Implementation inventory

- `crates/file-manager-app/src/ui/columns.rs` — column layout and preview content.
- `crates/file-manager-app/src/ui/workspace/keyboard.rs` — keyboard navigation and type-ahead.
- `crates/file-manager-core/src/workspace_model.rs` — selection, navigation, and prefix matching.
- `crates/file-manager-core/src/settings/mod.rs` — default view setting.

## Tests asserting this spec

- `crates/file-manager-core/src/workspace_model.rs` — navigation, selection restoration, and type-ahead tests.

## Known gaps (current cycle)

- [ ] The contract bullets remain unchecked until their backing tests are verified.

## Out of scope

- Other view modes and archive presentation: this spec covers the local Columns view.
