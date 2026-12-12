"""Check Ctrl+L and Enter against two paths that look identical in a single-line input."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.parse import unquote_to_bytes


def check(binary: Path, home: Path) -> None:
    original = home / "ne\r\nsted"
    sibling = home / "nested"
    original.mkdir()
    sibling.mkdir()
    marker = original / "original.txt"
    marker.touch()
    (sibling / "other.txt").touch()
    out = home / "screens"
    smoke = Path(__file__).resolve().with_name("smoke.sh")
    steps = [
        "edit:-M ctrl -k l -m ctrl",
        "submit:-k Return",
        "copy:-M ctrl -k c -m ctrl",
        "uri:@wl-paste -n -t text/uri-list",
    ]
    subprocess.run(
        ["dbus-run-session", "--", smoke, binary, original, out, *steps],
        env={**os.environ, "HOME": str(home), "SMOKE_SEED": "", "SMOKE_SESSION": ""},
        check=True,
        timeout=120,
    )
    uri = (out / "04-uri.txt").read_bytes().rstrip(b"\r\n")
    if unquote_to_bytes(uri) != b"file://" + bytes(marker):
        raise RuntimeError(f"Expected {marker!r} after Enter, got {uri!r}")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        check(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
