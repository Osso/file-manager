# Interface size and toolbar layout

The interface size scales the whole interface, and the navigation toolbar uses the full window width so long paths fit.

## What it must do

- [x] Settings → Appearance offers five interface sizes: Smallest, Small, Normal, Big and Biggest. If the save succeeds, the choice applies at once to all windows.
- [x] The size is stored as `interface_size` (`smallest` | `small` | `normal` | `big` | `biggest`) under `[appearance]` in `config.toml` and survives a restart. The default is `normal`. It replaces the former `ui_scale_pct`.
- [x] The size scales the text (the base `font_size_px` and the monospace font), the title bar and tabs, the toolbar and path bar, the filter, view and sidebar controls, list rows and file icons. The multipliers are 0.85, 0.92, 1.0, 1.15 and 1.3.
- [x] One navigation toolbar (back, forward, up, path bar, filter, view buttons) is drawn across the full window width, between the title bar and the sidebar.
- [x] In an 828 px window at Normal, the path bar shows `/home/osso/.local/state/remote-agent/sessions/pi-desktop` completely when editing.
- [x] The Open/Save picker keeps its keys and results.
- [x] Grid fits its columns to the space beside the sidebar, with or without groups. At Normal with 116 px items, a full window on a 1280 px display shows seven columns with the default sidebar and six with a 377 px sidebar. Down moves to the tile below, and mouse selection follows the new layout. Grouping, ungrouping or clearing a filter brings the cursor into view at the new width. Resizing alone does not scroll back to the cursor.

## Implementation inventory

- `crates/file-manager-core/src/settings/presets.rs` — `InterfaceSize` and its multipliers.
- `crates/file-manager-core/src/config_toml/{parse,render,starter}.rs` — `interface_size` in `config.toml`.
- `crates/file-manager-app/src/ui/workspace/layout.rs` — `ui_scale_factor` and `ui_px` for fixed controls, `grid_columns` and `measured_pane_width` for Grid.
- `crates/file-manager-app/src/ui/pane.rs` — `render_pane_toolbar`.
- `crates/file-manager-app/src/ui/views/grid.rs` — `render_grid_view` requests a new frame when a resize changes the column count.
- `crates/file-manager-app/src/ui/modals/appearance.rs` — the Interface Size choice.

## Tests asserting this spec

- `crates/file-manager-core/src/config_toml/parse.rs` — `interface_size = "big"` parses.
- `crates/file-manager-core/src/config_toml/render.rs` — a saved `interface_size` reparses unchanged and keeps user comments.
- `crates/file-manager-app/src/ui/workspace/marquee/tests.rs` — Down and marquee selection reach the first tile in the second row on either side of the seven-column boundary.
- Private-display Grid check: with 26 numbered files, widen the sidebar from 256 to 377 px. Down from item 1 selects item 7. Clicking the next tile previews item 8. Restoring the sidebar makes Down from item 1 select item 8. Test both ungrouped and grouped by type.
- `crates/file-manager-app/src/ui/workspace/layout.rs` — a pending scroll to the cursor uses the final column count. Later redraws preserve manual scrolling.
- Private-display check with `item001.txt` through `item210.txt`: widen the sidebar, press End and change grouping. The last tile stays visible both when grouping and when returning to an ungrouped Grid. Filtering for `210` and clearing the filter shows the same last row. Press Home, scroll to the bottom and narrow the sidebar. The last row stays visible and Quick Look still opens `item001.txt`.
- Private-display smoke runs (`scripts/smoke.sh`, `SMOKE_WIDTH=828`) at Normal and Biggest: toolbar, sidebar, rows, settings, filter and address completion.

## Known gaps

- Fixed pixel sizes in modals, QuickLook, the disk analyzer and bulk rename are not scaled; their text follows the base size. Exception: the disk analyzer's table columns are sized in rem, so they grow with the text.
