#!/usr/bin/env bash
# Private headless smoke run: cage (headless, pixman) + Lavapipe Vulkan.
# Usage: scripts/smoke.sh <binary> <start-dir> <out-dir> [key-steps...]
# Each key step is "name:wtype-args" (e.g. "down:-k Down"); a screenshot follows each step.
set -euo pipefail
bin=$1 start=$2 out=$3; shift 3
mkdir -p "$out"
rt=$(mktemp -d /tmp/claude/txp-rt-XXXX); chmod 700 "$rt"
home=$(mktemp -d /tmp/claude/txp-home-XXXX)
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY NIRI_SOCKET
export XDG_RUNTIME_DIR=$rt WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
  WLR_LIBINPUT_NO_DEVICES=1 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json \
  XDG_CONFIG_HOME=$home/config XDG_DATA_HOME=$home/data XDG_CACHE_HOME=$home/cache XDG_STATE_HOME=$home/state
cage -s -- "$bin" "$start" >"$out/app.log" 2>&1 &
cage_pid=$!
trap 'kill $cage_pid 2>/dev/null; wait $cage_pid 2>/dev/null; rm -rf "$rt" "$home"' EXIT
for _ in $(seq 60); do
  sock=$(ls "$rt" | grep -E '^wayland-[0-9]+$' | head -1 || true)
  [ -n "$sock" ] && break; sleep 0.5
done
[ -n "${sock:-}" ] || { echo "no wayland socket"; exit 1; }
export WAYLAND_DISPLAY=$sock
sleep "${SMOKE_STARTUP:-20}"
kill -0 $cage_pid || { echo "app exited"; tail -30 "$out/app.log"; exit 1; }
# The first wtype call creates the seat's first keyboard; its key can race the
# compositor's keyboard enter/keymap and get dropped. Send a no-op key first.
wtype -k Shift_L; sleep 1
grim "$out/00-start.png"
i=1
for step in "$@"; do
  name=${step%%:*} args=${step#*:}
  # shellcheck disable=SC2086
  wtype $args
  sleep "${SMOKE_STEP:-2}"
  grim "$out/$(printf %02d $i)-$name.png"
  i=$((i+1))
done
echo "ok $out"
