"""Check the exact folders opened by unchanged and completed address submissions."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.parse import unquote_to_bytes


def address_cases(home: Path) -> tuple[Path, dict[Path, list[str]]]:
    original = home / "ne\r\nsted"
    sibling = home / "nested"
    original.mkdir()
    sibling.mkdir()
    marker = original / "original.txt"
    marker.touch()
    (sibling / "other.txt").touch()
    cases = {marker: []}

    # Enter resolves .. before following links. Both completion keys must do the same.
    child = home / "target" / "child"
    child.mkdir(parents=True)
    (home / "link").symlink_to(child)
    for key, prefix in [("Tab", "pic"), ("Right", "mus")]:
        (child.parent / f"{prefix}-wrong").mkdir()
        folder = home / f"{prefix}-right"
        folder.mkdir()
        target = folder / "marker.txt"
        target.touch()
        cases[target] = [f"type:-d 40 ~/link/../{prefix}", f"accept:-k {key}"]
    return original, cases


def check(binary: Path, home: Path) -> None:
    out = home / "screens"
    smoke = Path(__file__).resolve().with_name("smoke.sh")
    steps: list[str] = []
    expected: dict[Path, Path] = {}

    original, cases = address_cases(home)
    for target, edits in cases.items():
        steps.extend([
            "edit:-M ctrl -k l -m ctrl",
            *edits,
            "submit:-k Return",
            "copy:-M ctrl -k c -m ctrl",
            "uri:@wl-paste -n -t text/uri-list",
        ])
        expected[out / f"{len(steps):02}-uri.txt"] = target

    subprocess.run(
        ["dbus-run-session", "--", smoke, binary, original, out, *steps],
        env={
            **os.environ,
            "HOME": str(home),
            "SMOKE_SEED": "",
            "SMOKE_SESSION": "",
            "XDG_RUNTIME_DIR": str(home),
        },
        check=True,
        timeout=120,
    )
    for result, target in expected.items():
        uri = result.read_bytes().rstrip(b"\r\n")
        if unquote_to_bytes(uri) != b"file://" + bytes(target):
            raise RuntimeError(f"Expected {target!r} after Enter, got {uri!r}")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        check(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
