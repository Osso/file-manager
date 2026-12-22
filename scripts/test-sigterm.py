"""SIGTERM waits for a transfer, then File Manager quits. Runs in a private headless session."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile

# The name conflict keeps the copy unfinished until it is answered. pkill and pgrep see only
# this private session (-s 0).
STEPS = [
    'copy:@wl-copy -t text/uri-list "file://$HOME/source/note.txt"',
    "paste:-M ctrl -k v -m ctrl",
    "sigterm:@pkill -TERM -s 0 -x file-manager",
    "waiting:@pgrep -s 0 -x file-manager",
    "overwrite:-k o",
    "ended:@pgrep -s 0 -x file-manager",
    'session:@cat "$XDG_CONFIG_HOME/file-manager/session.json"',
]


def check(binary: Path, home: Path) -> None:
    source, folder, out = home / "source", home / "sample", home / "screens"
    for path, text in ((source, "new"), (folder, "old")):
        path.mkdir()
        (path / "note.txt").write_text(text)
    env = {
        **os.environ,
        "HOME": str(home),
        "SMOKE_SESSION": "",
        "SMOKE_STARTUP": "8",
        "SMOKE_STEP": "2",
        "XDG_RUNTIME_DIR": str(home),
    }
    smoke = Path(__file__).resolve().with_name("smoke.sh")
    subprocess.run(
        ["dbus-run-session", "--", smoke, binary, folder, out, *STEPS],
        cwd=folder, env=env, check=True, timeout=120,
    )
    waiting = (out / "04-waiting.txt").read_text()
    if not waiting.strip().isdigit():
        raise RuntimeError(f"File Manager did not wait for the copy: {waiting!r}")
    if (folder / "note.txt").read_text() != "new":
        raise RuntimeError("the copy did not finish")
    ended = (out / "06-ended.txt").read_text()
    if ended != "exit=1\n":
        raise RuntimeError(f"File Manager still runs after the copy: {ended!r}")
    if str(folder) not in (out / "07-session.txt").read_text():
        raise RuntimeError("the session was not saved")
    print("SIGTERM waited for the copy, then File Manager saved its session and quit")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: python3 scripts/test-sigterm.py <file-manager-binary>")
    app = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp:
        check(app, Path(tmp).resolve())
