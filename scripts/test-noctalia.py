"""Check that Noctalia recolors the running app in a private headless session."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


FIRST = "#f02080"
SECOND = "#18d058"
MIN_PIXELS = 100


def replace_primary(config: Path, color: str) -> None:
    path = config / "noctalia" / "colors.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    pending = path.with_suffix(".tmp")
    pending.write_text(json.dumps({"mPrimary": color, "mOnPrimary": "#101010"}))
    pending.replace(path)


def seed(config: Path) -> None:
    settings = config / "file-manager" / "config.toml"
    settings.parent.mkdir(parents=True)
    settings.write_text(
        '[appearance]\ntheme = "pi_dark"\naccent = "files_blue"\nreduce_motion = true\n'
    )
    replace_primary(config, FIRST)


def screenshot_pixels() -> bytes:
    ppm = subprocess.check_output(["grim", "-t", "ppm", "-"])
    return ppm.split(b"\n", 3)[3]


def check_replacement(config: Path) -> None:
    # The New Folder prompt has a solid primary button and stays open across reload.
    before = screenshot_pixels()
    first = bytes.fromhex(FIRST[1:])
    offsets = [i for i in range(0, len(before), 3) if before[i:i + 3] == first]
    if len(offsets) < MIN_PIXELS:
        raise RuntimeError(f"Expected {FIRST} on the Create button, found {len(offsets)} pixels")

    replace_primary(config, SECOND)
    second = bytes.fromhex(SECOND[1:])
    deadline = time.monotonic() + 10
    while True:
        after = screenshot_pixels()
        changed = sum(after[i:i + 3] == second for i in offsets)
        if changed >= MIN_PIXELS:
            print(f"{changed} pixels changed from {FIRST} to {SECOND}")
            return
        if time.monotonic() >= deadline:
            raise RuntimeError(
                f"Only {changed} of {len(offsets)} {FIRST} pixels switched to {SECOND}"
            )
        time.sleep(0.25)


def check(binary: Path, home: Path) -> None:
    script = Path(__file__).resolve()
    folder = home / "sample"
    folder.mkdir()
    out = home / "screens"
    private_python = 'python3 "$NOCTALIA_TEST"'
    env = {
        **os.environ,
        "HOME": str(home),
        "NOCTALIA_TEST": str(script),
        "SMOKE_SESSION": "",
        "SMOKE_SEED": f'{private_python} --seed "$XDG_CONFIG_HOME"',
        "SMOKE_STEP": "1",
        "XDG_RUNTIME_DIR": str(home),
    }
    for key in ("CONFIG", "DATA", "CACHE", "STATE"):
        env[f"XDG_{key}_HOME"] = str(home / key.lower())
    steps = [
        "prompt:-M ctrl -M shift -k n -m shift -m ctrl",
        f'replace:@{private_python} --replace "$XDG_CONFIG_HOME"',
    ]
    subprocess.run(
        ["dbus-run-session", "--", script.with_name("smoke.sh"), binary, folder, out, *steps],
        cwd=folder, env=env, check=True, timeout=90,
    )
    # smoke.sh records failed @ steps in their output but does not fail the run.
    result = (out / "02-replace.txt").read_text().strip()
    if not result or result.splitlines()[-1].startswith("exit="):
        raise RuntimeError(f"Noctalia pixel check failed:\n{result}")
    print(result)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--seed":
        seed(Path(sys.argv[2]))
    elif len(sys.argv) == 3 and sys.argv[1] == "--replace":
        check_replacement(Path(sys.argv[2]))
    elif len(sys.argv) == 2:
        with tempfile.TemporaryDirectory() as tmp:
            check(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
    else:
        sys.exit("Usage: python3 scripts/test-noctalia.py <file-manager-binary>")
