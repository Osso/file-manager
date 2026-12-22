# Use file-manager as the Linux file picker

file-manager has flags for open, folder and save dialogs:

```bash
file-manager --file-picker [--multiple] [--directory] [--initial-name NAME] [--filters F] [--current-filter F] [--title T] [--output-file /tmp/out] [--] [initial_path]
file-manager --save-picker [--initial-name report.pdf] [--filters F] [--current-filter F] [--title T] [--output-file /tmp/out] [--] [initial_path]
```

An option that takes a value uses the next argument even if it looks like a flag.
For example, `--initial-name --standalone` sets the name to `--standalone`.
Put `--` before a path that starts with a dash, as in `file-manager --file-picker -- --no-single-instance`.

In an Open file dialog, an existing file as `initial_path` opens its parent folder and
selects that file if it is listed. `--initial-name` sets the name to select and overrides
the name from the path. Selection uses the original filename bytes, not the displayed text.

A folder dialog ignores `--initial-name`. Until you select a folder, `Ctrl+Enter` returns
the folder shown.

In a Save dialog, a name from `--initial-name`, an existing file argument, or a file you
choose in the list keeps its original bytes, including spaces, until you edit the field.
After an edit, the picker uses the text in the field and trims surrounding whitespace.

`--filters` is one filter per line (`<name>\t<rule>...`, a rule being `glob:<pattern>` or
`mime:<type>`); `--current-filter` is one such line. The picker then shows only files matching
the active filter (folders stay visible for navigation), the footer names the filter, and
`Ctrl+T` / `Ctrl+Shift+T` step to the next / previous one (wrapping). A current filter that is
not listed is appended. With no file-type filters, or in a folder dialog, there is no
file-type restriction. The quick name filter still applies.

The picker writes the chosen paths, one per line, to `--output-file` (or stdout) and exits 0. Paths are written as raw bytes, so names that are not UTF-8 come back unchanged; a name with a line break cannot be returned and shows an error. Cancel, closing the window and Ctrl+Q exit 1. A save name must be a plain name (no `/`, not `.` or `..`). Save asks before replacing an existing file or dangling link. If the picker cannot check the target because of a permission error, it stays open and reports the error.

## Keys

| Key | Action |
| --- | --- |
| Arrows, Shift+arrows | Move, extend the selection |
| Enter on a folder | Open the folder |
| Enter on a file | Confirm the selection (open dialogs); nothing in folder dialogs |
| Ctrl+Enter | Confirm, also from the filter: the selected folder or the current folder in folder dialogs, the name in save dialogs. In single-selection Open and Folder dialogs, prefer the item under the cursor if it is selected, local, and of the required kind. Otherwise, use the first selected local item of that kind in visible order |
| Ctrl+T / Ctrl+Shift+T | Picker with 2+ file-type filters: next / previous filter (wrapping). Otherwise Ctrl+T opens a new tab as usual |
| Escape | Cancel |

Save dialogs start in the name field with the suggested name selected, so typing replaces it and Enter saves into the current folder. A name that exists asks first: Enter again or Replace returns it, Escape goes back to the name. A folder's name is an error.

## Route every application's Open / Save dialog to file-manager

This uses the `xdg-desktop-portal-termfilechooser` backend (`/syncthing/Sync/Projects/system/xdg-desktop-portal-termfilechooser`). With `terminal = ""` it runs the chooser directly and exports the request as `TERMFILECHOOSER_*` variables. `file-manager-portal-filechooser` maps these variables to the picker flags: `MODE` → `--file-picker` / `--save-picker`, `MULTIPLE` → `--multiple`, `DIRECTORY` → `--directory`, `TITLE` → `--title`, `CURRENT_NAME` → `--initial-name`, and `FILTERS` / `CURRENT_FILTER` → `--filters` / `--current-filter` (each only when non-empty).

1. Install file-manager and the bridge with `./deploy.sh`. It installs `~/.local/bin/file-manager-portal-filechooser`.
2. Set `~/.config/xdg-desktop-portal-termfilechooser/config.toml`:

   ```toml
   [filechooser]
   terminal = ""
   chooser = "/home/<you>/.local/bin/file-manager-portal-filechooser --chooser-file"
   default_dir = "/home/<you>"
   ```

3. Route `org.freedesktop.impl.portal.FileChooser` in `~/.config/xdg-desktop-portal/portals.conf`:

   ```ini
   [preferred]
   default=gtk
   org.freedesktop.impl.portal.FileChooser=termfilechooser
   ```

4. Restart the portal: `systemctl --user restart xdg-desktop-portal`.

## Test

`scripts/portal-request.sh` sends one real portal request on a private bus and display, through `scripts/smoke.sh`:

```bash
PORTAL_DIR=/tmp/fixture PORTAL_LOG=/tmp/out/response.txt PORTAL_OPTIONS="{'multiple': <true>}" \
  XDG_RUNTIME_DIR=$(mktemp -d) dbus-run-session -- scripts/smoke.sh scripts/portal-request.sh OpenFile /tmp/out \
  "down:-k Down" "ext:-M shift -k Down -m shift" "enter:-k Return"
cat /tmp/out/response.txt   # 0 {'uris': [...]}; 1 = cancelled
```
