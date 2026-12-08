#!/usr/bin/env sh
# XDG Desktop Portal FileChooser bridge for File Manager
# Compatible with xdg-desktop-portal-termfilechooser (Hyprland, Sway, Niri, River, i3, etc.)
#
# Arguments passed by xdg-desktop-portal-termfilechooser:
#   $1 = multiple (1 or 0)
#   $2 = directory (1 or 0)
#   $3 = save (1 or 0)
#   $4 = initial path (file or directory)
#   $5 = output file path (write chosen path(s), one per line)

set -eu

MULTIPLE="${1:-0}"
DIRECTORY="${2:-0}"
SAVE="${3:-0}"
INITIAL_PATH="${4:-$HOME}"
OUT_FILE="${5:-}"

set --
if [ "$SAVE" = "1" ]; then
    set -- "$@" --save-picker
else
    set -- "$@" --file-picker
fi

if [ "$MULTIPLE" = "1" ]; then
    set -- "$@" --multiple
fi

if [ "$DIRECTORY" = "1" ]; then
    set -- "$@" --directory
fi

if [ -n "$OUT_FILE" ]; then
    set -- "$@" --output-file "$OUT_FILE"
fi

if [ -n "$INITIAL_PATH" ]; then
    set -- "$@" "$INITIAL_PATH"
fi

exec file-manager "$@"
