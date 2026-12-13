#!/bin/bash
# Build file-manager and install the binary, desktop entry and icon for the
# current user. The desktop entry uses the absolute binary path, so the
# position of ~/.local/bin in PATH does not matter for launchers.
set -euo pipefail
cd "$(dirname "$0")"
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --build-only ) ]]; then
    echo "Usage: $0 [--build-only]" >&2
    exit 64
fi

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

    install -Dm755 target/release/file-manager "$bin"
    # File picker bridge for xdg-desktop-portal-termfilechooser (packaging/linux/README-portal.md).
    install -Dm755 packaging/linux/file-manager-portal-filechooser.sh "$(dirname "$bin")/file-manager-portal-filechooser"
    mkdir -p "$apps"
    { grep -v '^Exec=' packaging/linux/io.osso.file-manager.desktop; echo "Exec=$bin %F"; } \
        >"$apps/io.osso.file-manager.desktop"
    install -Dm644 assets/file-manager.svg "$icons/file-manager.svg"
    update-desktop-database "$apps"

    echo "installed $(stat -c %s "$bin") bytes to $bin"
fi

end=$(date +%s.%N)
crates=$(awk '/^ *Compiling /{printf "%s%s", sep, $2; sep=","}' "$cargo_out")
mkdir -p "$(dirname "$time_log")"
awk -v s="$start" -v c="$cargo_end" -v e="$end" -v k="${crates:--}" \
    'BEGIN{printf "%d %.1f %.1f %s\n", s, c-s, e-s, k}' >>"$time_log"
