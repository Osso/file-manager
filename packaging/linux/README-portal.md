# Using TExplorer as Your Linux File Picker (XDG Desktop Portal)

TExplorer includes built-in Open File, Open Folder, and Save File picker flags:

```bash
texplorer --file-picker [--multiple] [--directory] [--output-file /tmp/out] [initial_dir]
texplorer --save-picker [--initial-name report.pdf] [--output-file /tmp/out] [initial_dir]
```

On Wayland / X11 desktops (Arch Linux, Hyprland, Sway, Niri, i3, etc.), you can route every application's **Open / Save** dialog (Firefox, Chromium, Electron apps, OBS, GIMP, etc.) straight to TExplorer using [`xdg-desktop-portal-termfilechooser`](https://github.com/hboetes/xdg-desktop-portal-termfilechooser):

### 1. Install the wrapper script

```bash
install -Dm755 packaging/linux/texplorer-portal-filechooser.sh \
  ~/.local/bin/texplorer-portal-filechooser.sh
```

### 2. Configure `xdg-desktop-portal-termfilechooser`

Create `~/.config/xdg-desktop-portal-termfilechooser/config`:

```ini
[filechooser]
cmd=/home/<you>/.local/bin/texplorer-portal-filechooser.sh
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

From now on, every browser upload, file save, and folder picker opens **TExplorer** natively with your configured `config.toml` theme!
