# Use file-manager as a Linux file picker

file-manager includes flags to open file, folder, and save dialogs:

```bash
file-manager --file-picker [--multiple] [--directory] [--output-file /tmp/out] [initial_dir]
file-manager --save-picker [--initial-name report.pdf] [--output-file /tmp/out] [initial_dir]
```

On Wayland / X11 desktops (Arch Linux, Hyprland, Sway, Niri, i3, etc.), you can route every application's **Open / Save** dialog (Firefox, Chromium, Electron apps, OBS, GIMP, etc.) to file-manager with [`xdg-desktop-portal-termfilechooser`](https://github.com/hboetes/xdg-desktop-portal-termfilechooser):

### 1. Install the wrapper script

```bash
install -Dm755 packaging/linux/file-manager-portal-filechooser.sh \
  ~/.local/bin/file-manager-portal-filechooser.sh
```

### 2. Configure `xdg-desktop-portal-termfilechooser`

Create `~/.config/xdg-desktop-portal-termfilechooser/config`:

```ini
[filechooser]
cmd=/home/<you>/.local/bin/file-manager-portal-filechooser.sh
default_dir=$HOME
```

### 3. Route `org.freedesktop.impl.portal.FileChooser` to it

Create `~/.config/xdg-desktop-portal/portals.conf` (or `hyprland-portals.conf` / `sway-portals.conf`):

```ini
[preferred]
default=gtk
org.freedesktop.impl.portal.FileChooser=termfilechooser
```

Restart the portal services:

```bash
systemctl --user restart xdg-desktop-portal xdg-desktop-portal-termfilechooser
```

Applications that use this portal can open their file dialogs in file-manager. The app uses its configured `config.toml` theme.
