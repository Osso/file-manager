"""Check that Enter cannot delete a file through an inactive analyzer tab."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile


def check(binary: Path, home: Path, leave: str) -> None:
    folder = home / "sample"
    folder.mkdir()
    (folder / "folder").mkdir()
    target = folder / "target.bin"
    target.write_bytes(b"sample data")
    steps = [
        "palette:-M ctrl -M shift -k p -m shift -m ctrl",
        "active:-d 40 active",
        "scan:-k Return",
        "files:-M ctrl -k Page_Down -m ctrl",
        "select:-k Home",
        "confirm:-M shift -k Delete -m shift",
        f"leave:-M ctrl -k {leave} -m ctrl",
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
        env={**os.environ, "HOME": str(home), "SMOKE_SEED": "", "SMOKE_SESSION": ""},
        check=True,
        timeout=120,
    )
    if (out / "09-check.txt").read_text():
        raise RuntimeError(f"Enter deleted a file in a hidden tab after Ctrl+{leave}")
    if leave == "1" and target.exists():
        raise RuntimeError("Enter did not confirm deletion in the visible analyzer")
    if leave == "w" and target.read_bytes() != b"sample data":
        raise RuntimeError("Closing the analyzer changed the file")


if __name__ == "__main__":
    for key in ("1", "w"):
        with tempfile.TemporaryDirectory() as tmp:
            check(Path(sys.argv[1]).resolve(strict=True), Path(tmp), key)
