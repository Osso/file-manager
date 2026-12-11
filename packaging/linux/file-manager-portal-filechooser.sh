#!/bin/sh
# XDG Desktop Portal FileChooser bridge for file-manager.
#
# Called by xdg-desktop-portal-termfilechooser (configured with terminal = "") as:
#   file-manager-portal-filechooser --chooser-file=<output-file> <start-dir>
# with the request in TERMFILECHOOSER_MODE (open | save | save-files),
# TERMFILECHOOSER_MULTIPLE, TERMFILECHOOSER_DIRECTORY (0 | 1),
# TERMFILECHOOSER_TITLE, TERMFILECHOOSER_CURRENT_NAME and the file-type filters
# TERMFILECHOOSER_FILTERS / TERMFILECHOOSER_CURRENT_FILTER.
#
# file-manager writes the chosen paths to the output file. The portal treats an
# empty output file after a successful exit as cancellation, so the picker's
# cancel exit status (1) becomes a successful exit here.
set -eu

case "${1:-}" in
    --chooser-file=*) out="${1#--chooser-file=}" ;;
    *) echo "usage: $0 --chooser-file=<output-file> [start-dir]" >&2; exit 2 ;;
esac
start="${2:-$HOME}"

set -- --output-file "$out"
case "${TERMFILECHOOSER_MODE:-open}" in
    save)
        set -- "$@" --save-picker
        if [ -n "${TERMFILECHOOSER_CURRENT_NAME:-}" ]; then
            set -- "$@" --initial-name "$TERMFILECHOOSER_CURRENT_NAME"
        fi
        ;;
    save-files) set -- "$@" --file-picker --directory ;;
    open)
        set -- "$@" --file-picker
        [ "${TERMFILECHOOSER_MULTIPLE:-0}" = 1 ] && set -- "$@" --multiple
        [ "${TERMFILECHOOSER_DIRECTORY:-0}" = 1 ] && set -- "$@" --directory
        ;;
    *) echo "unknown TERMFILECHOOSER_MODE: $TERMFILECHOOSER_MODE" >&2; exit 2 ;;
esac
if [ -n "${TERMFILECHOOSER_TITLE:-}" ]; then
    set -- "$@" --title "$TERMFILECHOOSER_TITLE"
fi
if [ -n "${TERMFILECHOOSER_FILTERS:-}" ]; then
    set -- "$@" --filters "$TERMFILECHOOSER_FILTERS"
fi
if [ -n "${TERMFILECHOOSER_CURRENT_FILTER:-}" ]; then
    set -- "$@" --current-filter "$TERMFILECHOOSER_CURRENT_FILTER"
fi

# The portal service PATH may not include ~/.local/bin; use the binary installed beside this script.
status=0
"$(dirname "$0")/file-manager" "$@" "$start" || status=$?
[ "$status" -eq 1 ] && exit 0
exit "$status"
