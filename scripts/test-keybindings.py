"""Change, use and reset a shortcut in Settings by keyboard, in a private headless session."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

CONFIG = '"$XDG_CONFIG_HOME/file-manager/config.toml"'
SEED = (
    'mkdir -p "$XDG_CONFIG_HOME/file-manager"; '
    f"printf '[appearance]\\ntheme = \"pi_dark\"\\nreduce_motion = true\\n' > {CONFIG}"
)
CTRL_B = "-M ctrl -k b -m ctrl"
SETTINGS = "-M ctrl -k comma -m ctrl"
# Past the four pages and Done.
TO_SEARCH = " ".join(["-k Tab"] * 6)

# Each `read` step prints config.toml. Toggle Sidebar is saved there, so it shows which
# key ran the action.
STEPS = [
    f"open:{SETTINGS}",
    "category:-k Up",
    f"search:{TO_SEARCH} sidebar",
    "refused:-k Tab -k Return -k a",
    "record:-k Return -k F7",
    f"read-recorded:@cat {CONFIG}",
    "close:-k Escape",
    "new-key:-k F7",
    f"read-new-key:@cat {CONFIG}",
    f"old-key:{CTRL_B}",
    f"read-old-key:@cat {CONFIG}",
    f"reopen:{SETTINGS}",
    f"ask-reset:{TO_SEARCH} -k Tab -k Return",
    "keep:-k Escape",
    f"read-kept:@cat {CONFIG}",
    # Settings closed on a question reopen without it, so one Escape closes them.
    "ask-again:-k Tab -k Return",
    f"close-asked:{SETTINGS}",
    f"open-clean:{SETTINGS}",
    "close-clean:-k Escape",
    "clean-key:-k F7",
    f"read-clean-key:@cat {CONFIG}",
    "clean-key-back:-k F7",
    f"reset:{SETTINGS} {TO_SEARCH} -k Tab -k Return -k Tab -k Tab -k Return",
    f"read-reset:@cat {CONFIG}",
    "close-again:-k Escape",
    f"default-key:{CTRL_B}",
    f"read-default-key:@cat {CONFIG}",
    f"edit:@printf '\\ntoggle_sidebar = [\"f8\"]\\n' >> {CONFIG}",
    "edited-key:-k F8",
    f"read-edited-key:@cat {CONFIG}",
]

# Step: the saved keys of Toggle Sidebar (None: its defaults), and whether the sidebar shows.
EXPECTED = {
    "read-recorded": (["f7"], True),
    "read-new-key": (["f7"], False),
    "read-old-key": (["f7"], False),
    "read-kept": (["f7"], False),
    "read-clean-key": (["f7"], True),
    "read-reset": (None, False),
    "read-default-key": (None, True),
    "read-edited-key": (["f8"], False),
}


def check(binary: Path, home: Path) -> None:
    folder = home / "sample"
    folder.mkdir()
    out = home / "screens"
    env = {
        **os.environ,
        "HOME": str(home),
        "SMOKE_SESSION": "",
        "SMOKE_SEED": SEED,
        "SMOKE_STARTUP": "8",
        "SMOKE_STEP": "1",
        "XDG_RUNTIME_DIR": str(home),
    }
    smoke = Path(__file__).resolve().with_name("smoke.sh")
    subprocess.run(
        ["dbus-run-session", "--", smoke, binary, folder, out, *STEPS],
        cwd=folder, env=env, check=True, timeout=120,
    )
    names = [step.split(":", 1)[0] for step in STEPS]
    for name, expected in EXPECTED.items():
        saved = tomllib.loads((out / f"{names.index(name) + 1:02}-{name}.txt").read_text())
        keys = saved.get("keybindings", {}).get("toggle_sidebar")
        shown = saved.get("layout", {}).get("show_sidebar", True)
        if (keys, shown) != expected:
            raise RuntimeError(f"{name}: expected {expected}, got {(keys, shown)}")
        print(f"{name}: {keys}, sidebar shown: {shown}")


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit("Usage: python3 scripts/test-keybindings.py <file-manager-binary> [proof-dir]")
    app = Path(sys.argv[1]).resolve(strict=True)
    if len(sys.argv) == 3:
        proof = Path(sys.argv[2]).resolve()
        proof.mkdir(parents=True)
        check(app, proof)
    else:
        with tempfile.TemporaryDirectory() as tmp:
            check(app, Path(tmp).resolve())
