#!/bin/bash
# Build file-manager and install the binary, desktop entry and icon for the
# current user. The desktop entry uses the absolute binary path, so the
# position of ~/.local/bin in PATH does not matter for launchers. A running File Manager is
# restarted with the new binary; none is started when none runs.
set -euo pipefail
cd "$(dirname "$0")"
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --build-only ) ]]; then
    echo "Usage: $0 [--build-only]" >&2
    exit 64
fi

# The PIDs of the installed File Manager ($1). File pickers run on their own: stopping one would
# cancel the user's open or save dialog, and it ends with that dialog.
running_instances() {
    local pid exe args
    for pid in $(pgrep -x -U "$UID" file-manager); do
        exe=$(readlink "/proc/$pid/exe") && args=$(tr '\0' '\n' <"/proc/$pid/cmdline") || continue
        [[ ${exe% (deleted)} == "$1" ]] || continue
        grep -qxE -e '--(file-picker|save-picker|dir-picker|directory|standalone|no-single-instance)' \
            <<<"$args" || echo "$pid"
    done
}

# Stops the instances $2.. and starts the installed binary $1 in the user's session.
restart() {
    local bin=$1 pid
    shift
    kill -TERM "$@"
    for pid in "$@"; do
        # It quits when its transfers are done. Never SIGKILL: that would cut one off.
        timeout 600 tail --pid="$pid" -f /dev/null || {
            echo "file-manager $pid still runs: a transfer is long, paused or waits for an answer." \
                "It quits after that; then start $bin." >&2
            return 1
        }
    done
    # KillMode=process: apps opened from File Manager stay open when it quits.
    systemd-run --user --collect --quiet --service-type=exec --unit="file-manager-$(date +%s)" \
        --property=KillMode=process --property=SendSIGKILL=no -- "$bin"
    sleep 3
    pid=$(running_instances "$bin")
    if [[ ! $pid =~ ^[0-9]+$ ]] || ! cmp -s "/proc/$pid/exe" "$bin"; then
        echo "file-manager did not restart as one process with the new binary (PIDs: ${pid:-none})" >&2
        return 1
    fi
    echo "restarted file-manager as $pid"
}

# Build times, one line per run: epoch start, cargo seconds, total seconds, rebuilt crates.
time_log="${XDG_STATE_HOME:-$HOME/.local/state}/file-manager/deploy-times.log"
start=$(date +%s.%N)
cargo_out=$(mktemp)
cargo_json=$(mktemp)
trap 'rm -f "$cargo_out" "$cargo_json"' EXIT
# The JSON messages name every build folder this build used (prune-stale-build-dirs.py).
cargo build --release --locked -p file-manager-app --message-format json-render-diagnostics \
    >"$cargo_json" 2> >(tee "$cargo_out" >&2)
cargo_end=$(date +%s.%N)

# Validate Cargo's output before installing: a different target directory can leave
# an old binary at the expected path. Only prune after validation succeeds.
python3 scripts/prune-stale-build-dirs.py target "$cargo_json"

if [[ $# -eq 0 ]]; then
    bin="$HOME/.local/bin/file-manager"
    apps="$HOME/.local/share/applications"
    icons="$HOME/.local/share/icons/hicolor/scalable/apps"

    old=$(running_instances "$bin")
    install -Dm755 target/release/file-manager "$bin"
    # File picker bridge for xdg-desktop-portal-termfilechooser (packaging/linux/README-portal.md).
    install -Dm755 packaging/linux/file-manager-portal-filechooser.sh "$(dirname "$bin")/file-manager-portal-filechooser"
    mkdir -p "$apps"
    { grep -v '^Exec=' packaging/linux/io.osso.file-manager.desktop; echo "Exec=$bin %F"; } \
        >"$apps/io.osso.file-manager.desktop"
    install -Dm644 assets/file-manager.svg "$icons/file-manager.svg"
    update-desktop-database "$apps"

    echo "installed $(stat -c %s "$bin") bytes to $bin"
    if [[ -n $old ]]; then
        # shellcheck disable=SC2086 # one PID per word
        restart "$bin" $old
    fi
fi

end=$(date +%s.%N)
crates=$(awk '/^ *Compiling /{printf "%s%s", sep, $2; sep=","}' "$cargo_out")
mkdir -p "$(dirname "$time_log")"
awk -v s="$start" -v c="$cargo_end" -v e="$end" -v k="${crates:--}" \
    'BEGIN{printf "%d %.1f %.1f %s\n", s, c-s, e-s, k}' >>"$time_log"
