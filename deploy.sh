#!/bin/sh
# Build file-manager and install the binary, desktop entry and icon for the
# current user. The desktop entry uses the absolute binary path, so the
# position of ~/.local/bin in PATH does not matter for launchers.
set -eu
cd "$(dirname "$0")"

cargo build --release --locked -p file-manager-app

bin="$HOME/.local/bin/file-manager"
apps="$HOME/.local/share/applications"
icons="$HOME/.local/share/icons/hicolor/scalable/apps"

install -Dm755 target/release/file-manager "$bin"
# File picker bridge for xdg-desktop-portal-termfilechooser (packaging/linux/README-portal.md).
install -Dm755 packaging/linux/file-manager-portal-filechooser.sh "$(dirname "$bin")/file-manager-portal-filechooser"
mkdir -p "$apps"
{ grep -v '^Exec=' packaging/linux/io.osso.file-manager.desktop; echo "Exec=$bin %F"; } \
    >"$apps/io.osso.file-manager.desktop"
install -Dm644 assets/file-manager.svg "$icons/file-manager.svg"
update-desktop-database "$apps"

echo "installed $(stat -c %s "$bin") bytes to $bin"
# Each rebuild leaves a new build-hash folder per changed crate; drop the stale ones.
python3 scripts/prune-stale-build-dirs.py target
