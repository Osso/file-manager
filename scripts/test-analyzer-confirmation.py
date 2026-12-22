"""Check that Enter cannot delete a file through an inactive analyzer tab."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def check_tabs(snapshot: Path, folder: Path, active: int, *, closed: bool) -> None:
    window, = json.loads(snapshot.read_text())["windows"]
    locations = [tab["location"] for tab in window["tabs"]]
    expected = [{"Local": str(folder)}] if closed else [{"Local": str(folder)}, "DiskAnalyzer"]
    if locations != expected or window["active_tab_index"] != active:
        raise RuntimeError(f"Unexpected tabs in {snapshot.name}: {window!r}")


def check(binary: Path, home: Path, leave: str) -> None:
    folder = home / "sample"
    folder.mkdir()
    (folder / "folder").mkdir()
    target = folder / "target.bin"
    target.write_bytes(b"sample data")
    snapshot = '@cat "$XDG_CONFIG_HOME/file-manager/session.json"'
    steps = [
        "palette:-M ctrl -M shift -k p -m shift -m ctrl",
        "active:-d 40 active",
        "scan:-k Return",
        "files:-M ctrl -k Page_Down -m ctrl",
        "select:-k Home",
        "confirm:-M shift -k Delete -m shift",
        f"before:{snapshot}",
        f"leave:-M ctrl -k {leave} -m ctrl",
        f"after:{snapshot}",
        "folder:-k Return",
        "check:@test -f target.bin",
    ]
    if leave == "1":
        steps.extend(["return:-M ctrl -k 2 -m ctrl", "accept:-k Return"])
    out = home / "screens"
    smoke = Path(__file__).resolve().with_name("smoke.sh")
    subprocess.run(
        ["dbus-run-session", "--", smoke, binary, folder, out, *steps],
        cwd=folder,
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
    check_tabs(out / "07-before.txt", folder, 1, closed=False)
    check_tabs(out / "09-after.txt", folder, 0, closed=leave == "w")
    if (out / "11-check.txt").read_text():
        raise RuntimeError(f"Enter deleted a file in a hidden tab after Ctrl+{leave}")
    if leave == "1" and target.exists():
        raise RuntimeError("Enter did not confirm deletion in the visible analyzer")
    if leave == "w" and target.read_bytes() != b"sample data":
        raise RuntimeError("Closing the analyzer changed the file")


if __name__ == "__main__":
    for key in ("1", "w"):
        with tempfile.TemporaryDirectory() as tmp:
            check(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve(), key)
