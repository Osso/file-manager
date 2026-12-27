"""Check that Noctalia recolors the running app in a private headless session."""

import argparse
import colorsys
import json
import os
from pathlib import Path
import subprocess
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
        '[appearance]\ntheme = "pi_dark"\nreduce_motion = true\n'
    )
    replace_primary(config, FIRST)


def screenshot_pixels() -> bytes:
    ppm = subprocess.check_output(["grim", "-t", "ppm", "-"])
    return ppm.split(b"\n", 3)[3]


def offsets_in_hue(pixels: bytes, color: str) -> set[int]:
    """Where strongly coloured pixels have the hue of `color`; buttons shade their accent."""
    def hue(pixel: bytes) -> float:
        return colorsys.rgb_to_hsv(*pixel)[0]

    wanted = hue(bytes.fromhex(color[1:]))
    in_hue = {
        pixel for pixel in {pixels[i:i + 3] for i in range(0, len(pixels), 3)}
        if max(pixel) - min(pixel) > 100 and abs(hue(pixel) - wanted) < 0.03
    }
    return {i for i in range(0, len(pixels), 3) if pixels[i:i + 3] in in_hue}


def check_replacement(config: Path) -> None:
    # The New Folder prompt has a primary button and stays open across reload.
    offsets = offsets_in_hue(screenshot_pixels(), FIRST)
    if len(offsets) < MIN_PIXELS:
        raise RuntimeError(f"Expected {FIRST} on the Create button, found {len(offsets)} pixels")

    replace_primary(config, SECOND)
    deadline = time.monotonic() + 10
    while True:
        changed = len(offsets & offsets_in_hue(screenshot_pixels(), SECOND))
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", type=Path, help="the file-manager binary to test")
    step = parser.add_mutually_exclusive_group()
    step.add_argument("--seed", type=Path, metavar="CONFIG", help="internal: write the test settings")
    step.add_argument("--replace", type=Path, metavar="CONFIG", help="internal: change the accent")
    args = parser.parse_args()
    if args.seed:
        seed(args.seed)
    elif args.replace:
        check_replacement(args.replace)
    elif args.binary:
        with tempfile.TemporaryDirectory() as tmp:
            check(args.binary.resolve(strict=True), Path(tmp).resolve())
    else:
        parser.error("name the file-manager binary to test")
