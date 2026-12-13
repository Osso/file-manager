#!/usr/bin/env bash
# Private headless GUI smoke run. Never touches the host session.
#
# Stack: cage (headless, pixman) -> nested niri (winit) -> app on Lavapipe Vulkan.
# Niri provides the protocols the tests need: virtual keyboard (wtype),
# screencopy (grim) and wlr data-control (wl-copy / wl-paste, file clipboard).
#
# Usage: scripts/smoke.sh <binary> <start-dir> <out-dir> [steps...]
#   "name:wtype-args"   send keys, e.g. "down:-k Down", "copy:-M ctrl -k c -m ctrl"
#   "name:@shell cmd"   run a command in the private session, e.g. "seed:@wl-copy -t text/uri-list <uri>"
# A screenshot <out-dir>/NN-name.png follows each step; command output goes to NN-name.txt.
# Env: SMOKE_STARTUP (seconds before first step, default 20), SMOKE_STEP (seconds after each step, default 2),
#      SMOKE_WIDTH (window width in px; default: the full 1280 px output),
#      SMOKE_SEED (shell command run before the app starts, with the private XDG_* dirs exported).
set -euo pipefail
# Own session/process group, so cleanup also reaps daemons the steps start (wl-copy forks).
if [ -z "${SMOKE_SESSION:-}" ]; then
  SMOKE_SESSION=1 exec setsid --wait "$0" "$@"
fi
bin=$1 start=$2 out=$3; shift 3
mkdir -p "$out"
rt=$(mktemp -d /tmp/smoke-rt-XXXXXXXX)
# Until cage starts, only the private directories need cleanup.
home=
trap 'rm -rf -- "$rt" "$home"' EXIT
chmod 700 "$rt"
home=$(mktemp -d /tmp/smoke-home-XXXXXXXX)
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY NIRI_SOCKET
export XDG_RUNTIME_DIR=$rt WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
  WLR_LIBINPUT_NO_DEVICES=1 LIBGL_ALWAYS_SOFTWARE=1 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json \
  XDG_CONFIG_HOME=$home/config XDG_DATA_HOME=$home/data XDG_CACHE_HOME=$home/cache XDG_STATE_HOME=$home/state

if [ -n "${SMOKE_WIDTH:-}" ]; then column_width="fixed ${SMOKE_WIDTH}"; else column_width="proportion 1.0"; fi
cat >"$home/niri.kdl" <<EOF
output "winit" {
    mode "1280x720"
    scale 1
}
layout {
    gaps 0
    default-column-width { ${column_width}; }
    border { off; }
    focus-ring { off; }
}
prefer-no-csd
hotkey-overlay { skip-at-startup; }
gestures {
    hot-corners {
        off
    }
}
EOF

wait_for_socket() { # <name-regex> -> prints first matching socket in $rt
  for _ in $(seq 60); do
    local s; s=$(ls "$rt" | grep -E "^$1\$" | head -1 || true)
    [ -n "$s" ] && { echo "$s"; return 0; }
    sleep 0.5
  done
  return 1
}

niri validate --config "$home/niri.kdl" >"$out/niri-validate.log" 2>&1 \
  || { cat "$out/niri-validate.log"; exit 1; }

group_pids() { pgrep -g $$ | grep -vx $$ || true; }
cleanup() {
  trap - EXIT
  set +e
  local pids; pids=$(group_pids)
  if [ -n "$pids" ]; then kill $pids 2>/dev/null; sleep 1; fi
  pids=$(group_pids)
  if [ -n "$pids" ]; then kill -9 $pids 2>/dev/null; fi
  # D-Bus-activated portal services (document portal, gvfsd-fuse) live outside the
  # process group until dbus-run-session ends; detach their FUSE mounts so rm succeeds.
  awk -v rt="$rt/" 'index($2, rt) == 1 {print $2}' /proc/mounts | xargs -r -n1 fusermount3 -uz
  # A step may have made a folder unreadable (permission tests); rm needs it back.
  chmod -R u+rwx "$home"
  rm -rf "$rt" "$home"
}
trap cleanup EXIT
cage -s -- niri --config "$home/niri.kdl" >"$out/compositor.log" 2>&1 &
cage_sock=$(wait_for_socket 'wayland-[0-9]+') || { echo "cage socket missing"; exit 1; }
niri_sock=$(for _ in $(seq 60); do
  ls "$rt" | grep -E '^wayland-[0-9]+$' | grep -vx "$cage_sock" | head -1 && break; sleep 0.5
done) || true
[ -n "$niri_sock" ] || { echo "niri socket missing"; tail -20 "$out/compositor.log"; exit 1; }
export WAYLAND_DISPLAY=$niri_sock

if [ -n "${SMOKE_SEED:-}" ]; then sh -c "$SMOKE_SEED"; fi
"$bin" "$start" >"$out/app.log" 2>&1 &
app_pid=$!
sleep "${SMOKE_STARTUP:-20}"
kill -0 $app_pid || { echo "app exited"; tail -30 "$out/app.log"; exit 1; }
# The first wtype call creates the seat's first keyboard; its key can race the
# compositor's keyboard enter/keymap and get dropped. Send a no-op key first.
wtype -k Shift_L; sleep 1
grim "$out/00-start.png"
i=1
for step in "$@"; do
  name=${step%%:*} args=${step#*:}
  label=$(printf %02d-%s $i "$name")
  if [ "${args:0:1}" = "@" ]; then
    timeout 15 sh -c "${args:1}" >"$out/$label.txt" 2>&1 </dev/null || echo "exit=$?" >>"$out/$label.txt"
  else
    # shellcheck disable=SC2086
    wtype $args
  fi
  sleep "${SMOKE_STEP:-2}"
  grim "$out/$label.png"
  i=$((i+1))
done
echo "ok $out"
