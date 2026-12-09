# Interface size and toolbar layout

The interface size scales the whole interface, and the navigation toolbar uses the full window width so long paths fit.

## What it must do

- [x] Settings → Appearance offers five interface sizes: Smallest, Small, Normal, Big and Biggest. The choice applies at once to all windows.
- [x] The size is stored as `interface_size` (`smallest` | `small` | `normal` | `big` | `biggest`) under `[appearance]` in `config.toml` and survives a restart. The default is `normal`. It replaces the former `ui_scale_pct`.
- [x] The size scales the text (the base `font_size_px` and the monospace font), the title bar and tabs, the toolbar and path bar, the filter, view and sidebar controls, list rows and file icons. The multipliers are 0.85, 0.92, 1.0, 1.15 and 1.3.
- [x] One navigation toolbar (back, forward, up, refresh, path bar, filter, view buttons) is drawn across the full window width, between the title bar and the sidebar. It controls the active pane.
- [x] In split view each pane has a slim header with its path. The path is cut at the start, so its last folders stay visible. The active pane has an accent line.
- [x] In an 828 px window at Normal, the path bar shows `/home/osso/.local/state/remote-agent/sessions/pi-desktop` completely when editing.
- [x] The Open/Save picker keeps its keys and results.

## Implementation inventory

- `crates/file-manager-core/src/settings/presets.rs` — `InterfaceSize` and its multipliers.
- `crates/file-manager-core/src/config_toml/{parse,render,starter}.rs` — `interface_size` in `config.toml`.
- `crates/file-manager-app/src/ui/workspace/layout.rs` — `ui_scale_factor` and `ui_px` for fixed control sizes.
- `crates/file-manager-app/src/ui/pane.rs` — `render_pane_toolbar` and the split pane header.
- `crates/file-manager-app/src/ui/modals/appearance.rs` — the Interface Size choice.

## Tests asserting this spec

- `crates/file-manager-core/src/config_toml/parse.rs` — `interface_size = "big"` parses.
- `crates/file-manager-core/src/config_toml/render.rs` — a saved `interface_size` reparses unchanged and keeps user comments.
- Private-display smoke runs (`scripts/smoke.sh`, `SMOKE_WIDTH=828`) at Normal and Biggest: toolbar, sidebar, rows, settings, split headers, filter and address completion.

## Known gaps

- Fixed pixel sizes in modals, QuickLook, the disk analyzer and bulk rename are not scaled; their text follows the base size.
