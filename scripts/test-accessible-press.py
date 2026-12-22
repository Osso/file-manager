"""Press rows by role and name over AT-SPI, as an agent does, in a private headless session."""

import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

CONFIG = '"$XDG_CONFIG_HOME/file-manager/config.toml"'
ENABLE = (
    "gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus "
    "--method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'"
)
SETTINGS = "-M ctrl -k comma -m ctrl"
ESCAPE = "-k Escape"


def client(arguments: list[str]) -> None:
    """`list` prints every "role|name|selected"; `press role name` clicks the topmost match."""
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    def walk(node):
        yield node
        for i in range(node.get_child_count()):
            if child := node.get_child_at_index(i):
                yield from walk(child)

    Atspi.init()
    nodes = list(walk(Atspi.get_desktop(0)))
    if arguments == ["list"]:
        for node in nodes:
            selected = node.get_state_set().contains(Atspi.StateType.SELECTED)
            print(f"{node.get_role_name()}|{node.get_name()}|{selected}")
        return
    _, role, name = arguments
    found = [node for node in nodes if (node.get_role_name(), node.get_name()) == (role, name)]
    if not found:
        sys.exit(f"no {role} {name!r}")
    print("pressed", found[-1].do_action(0))


def step(name: str, *arguments: str) -> str:
    return f"{name}:@{shlex.join([sys.executable, __file__, 'client', *arguments])}"


def view_steps(view: str) -> list[str]:
    """In `view`: select a file, select and open a folder, go back by its path segment."""
    name = view.lower()
    return [
        step(f"{name}-view", "press", "button", view),
        step(f"{name}-file", "press", "list item", "note.txt"),
        step(f"read-{name}-file", "list"),
        step(f"{name}-select", "press", "list item", "outer"),
        step(f"read-{name}-selected", "list"),
        step(f"{name}-open", "press", "list item", "outer"),
        step(f"read-{name}-opened", "list"),
        step(f"{name}-crumb", "press", "link", "sample"),
        step(f"read-{name}-crumb", "list"),
    ]


def view_expected(name: str) -> dict:
    return {
        f"read-{name}-file": (["list item|note.txt|True"], []),
        f"read-{name}-selected": (["page tab|sample|True", "list item|outer|True"], []),
        f"read-{name}-opened": (["page tab|outer|True", "list item|deep|False"], []),
        f"read-{name}-crumb": (["page tab|sample|True"], []),
    }


STEPS = [
    f"enable:@{ENABLE}",
    *view_steps("Details"),
    *view_steps("Compact"),
    *view_steps("Grid"),
    step("columns-view", "press", "button", "Columns"),
    # Sidebar rows: a standard folder, a pinned folder, Trash, a bookmark, a section title.
    step("home", "press", "link", "Home"),
    step("read-home", "list"),
    step("pinned", "press", "link", "pinned"),
    step("read-pinned", "list"),
    step("trash", "press", "link", "Trash"),
    step("read-trash", "list"),
    step("bookmark", "press", "link", "marked"),
    step("read-bookmark", "list"),
    step("section", "press", "button", "PINNED"),
    step("read-section", "list"),
    step("section-again", "press", "button", "PINNED"),
    # A locked volume asks for its passphrase.
    step("luks", "press", "button", "Vault (sdz1)"),
    step("read-luks", "list"),
    f"close-luks:{ESCAPE}",
    # An Open With row starts the application.
    step("open-with-file", "press", "list item", "note.txt"),
    "open-with:-M alt -k Return -m alt",
    step("read-open-with", "list"),
    step("open-with-row", "press", "list item", "Press Probe"),
    "read-launched:@cat opened",
    # A tab.
    "new-tab:-M ctrl -k t -m ctrl",
    step("read-new-tab", "list"),
    step("tab", "press", "page tab", "sample"),
    step("read-tab", "list"),
    # A file row: the first press selects, the second opens.
    step("select", "press", "list item", "outer"),
    step("read-selected", "list"),
    step("open", "press", "list item", "outer"),
    step("read-opened", "list"),
    # Behind Settings nothing may move.
    f"settings:{SETTINGS}",
    step("press-place-behind", "press", "link", "pinned"),
    step("press-row-behind", "press", "list item", "deep"),
    step("press-row-behind-again", "press", "list item", "deep"),
    f"close-settings:{ESCAPE}",
    step("read-behind", "list"),
    # A context menu row.
    step("select-deep", "press", "list item", "deep"),
    "menu:-M shift -k F10 -m shift",
    step("read-menu", "list"),
    step("menu-row", "press", "menu item", "Copy Path"),
    "read-clipboard:@wl-paste -n",
    # A command palette row.
    "palette:-M ctrl -M shift -k p -m shift -m ctrl",
    "palette-query:toggle left",
    step("palette-row", "press", "list item", "Toggle Left Sidebar"),
    f"read-hidden:@cat {CONFIG}",
    # A search hit opens at the first press.
    "search:-M ctrl -k k -m ctrl",
    "search-query:buried",
    "search-wait:@sleep 2",
    step("read-search", "list"),
    step("search-row", "press", "list item", "buried"),
    step("read-found", "list"),
    # A Favorites row.
    "favorites:-M ctrl -k f -m ctrl",
    step("read-favorites", "list"),
    step("favorite", "press", "list item", "pinned"),
    step("read-favorite", "list"),
    # A disk analyzer row.
    "palette-again:-M ctrl -M shift -k p -m shift -m ctrl",
    "analyze-query:analyze",
    step("analyze", "press", "list item", "Analyze Active Folder Space"),
    "analyze-wait:@sleep 3",
    step("select-node", "press", "list item", "big"),
    step("read-node", "list"),
    step("open-node", "press", "list item", "big"),
    step("read-node-opened", "list"),
    # A Top Files row.
    step("top-files", "press", "radio button", "Top Files"),
    step("read-top-files", "list"),
    step("select-top-file", "press", "list item", "in-big.txt"),
    step("read-top-file", "list"),
    step("open-top-file", "press", "list item", "in-big.txt"),
    step("read-top-file-opened", "list"),
]

# Step: lines it must print, and must not.
EXPECTED = {
    **view_expected("details"),
    **view_expected("compact"),
    **view_expected("grid"),
    "read-home": (["page tab|Home|True", "list item|sample|False"], []),
    "read-pinned": (["page tab|pinned|True"], []),
    "read-trash": (["page tab|Trash|True"], []),
    "read-bookmark": (["page tab|sample|True"], []),
    "read-section": (["link|Trash|False"], ["link|pinned|False"]),
    "read-luks": (["button|Unlock & Mount|False"], []),
    "read-launched": (["{home}/sample/note.txt"], []),
    "read-new-tab": (["page tab|sample|False"], []),
    "read-tab": (["page tab|sample|True"], []),
    "read-selected": (["page tab|sample|True", "list item|outer|True"], []),
    "read-opened": (["page tab|outer|True", "list item|deep|True"], []),
    "read-behind": (["page tab|outer|True"], []),
    "read-clipboard": (["{home}/sample/outer/deep"], []),
    "read-hidden": (["show_sidebar = false"], []),
    "read-found": (["page tab|buried|True"], []),
    "read-favorite": (["page tab|pinned|True"], []),
    "read-node": (["list item|big|True"], ["list item|in-big.txt|False"]),
    "read-node-opened": (["list item|in-big.txt|False"], []),
    "read-top-files": (["list item|in-big.txt|False"], ["list item|big|True"]),
    "read-top-file": (["page tab|Disk Space Analyzer|True", "list item|in-big.txt|True"], []),
    "read-top-file-opened": (["page tab|big|True", "list item|in-big.txt|True"], []),
}


def seed_files(home: Path, folder: Path, pinned: Path) -> None:
    """Settings, a bookmark, an application for text files and an `lsblk` with a locked volume."""
    lsblk = {"blockdevices": [
        {"name": "sdz1", "path": "/dev/sdz1", "fstype": "crypto_LUKS", "size": 4096, "label": "Vault"}
    ]}
    files = {
        "config/file-manager/config.toml": "[appearance]\nreduce_motion = true\n"
        f"[layout]\npinned_folders = [{json.dumps(str(pinned))}]\n",
        "config/gtk-3.0/bookmarks": f"{folder.as_uri()} marked\n",
        "data/applications/press-probe.desktop": "[Desktop Entry]\nType=Application\n"
        f"Name=Press Probe\nExec={home}/bin/press-probe %f\nMimeType=text/plain;\n",
        "bin/press-probe": f'#!/bin/sh\necho "$1" > {shlex.quote(str(folder))}/opened\n',
        "bin/lsblk": f"#!/bin/sh\necho {shlex.quote(json.dumps(lsblk))}\n",
    }
    for name, text in files.items():
        path = home / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        path.chmod(0o755 if name.startswith("bin/") else 0o644)


def main(binary: Path, home: Path) -> None:
    folder = home / "sample"
    (folder / "outer" / "deep" / "buried").mkdir(parents=True)
    (folder / "outer" / "deep" / "buried" / "found.txt").write_text("x")
    pinned = home / "pinned"
    pinned.mkdir()
    (pinned / "in-pinned.txt").write_text("x")
    (pinned / "big").mkdir()
    (pinned / "big" / "in-big.txt").write_text("x" * 5000)
    (folder / "note.txt").write_text("x")
    seed_files(home, folder, pinned)
    out = home / "screens"
    env = {
        **os.environ,
        "HOME": str(home),
        "SMOKE_SESSION": "",
        "PATH": f"{home}/bin:{os.environ['PATH']}",
        "SMOKE_SEED": 'mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME"; '
        f'cp -r {shlex.quote(str(home))}/config/. "$XDG_CONFIG_HOME"; '
        f'cp -r {shlex.quote(str(home))}/data/. "$XDG_DATA_HOME"',
        "SMOKE_STARTUP": "8",
        "SMOKE_STEP": "1",
        "XDG_RUNTIME_DIR": str(home),
    }
    smoke = Path(__file__).resolve().with_name("smoke.sh")
    subprocess.run(
        ["dbus-run-session", "--", smoke, binary, folder, out, *STEPS],
        cwd=folder, env=env, check=True, timeout=480,
    )
    names = [s.split(":", 1)[0] for s in STEPS]
    for name, (present, absent) in EXPECTED.items():
        lines = (out / f"{names.index(name) + 1:02}-{name}.txt").read_text().splitlines()
        missing = [line for line in present if line.format(home=home) not in lines]
        extra = [line for line in absent if line in lines]
        if missing or extra:
            raise RuntimeError(f"{name}: missing {missing}, unexpected {extra}")
        print(f"{name}: ok")


if __name__ == "__main__":
    if sys.argv[1:2] == ["client"]:
        client(sys.argv[2:])
        sys.exit()
    if len(sys.argv) not in (2, 3):
        sys.exit("Usage: python3 scripts/test-accessible-press.py <file-manager-binary> [proof-dir]")
    app = Path(sys.argv[1]).resolve(strict=True)
    if len(sys.argv) == 3:
        proof = Path(sys.argv[2]).resolve()
        proof.mkdir(parents=True)
        main(app, proof)
    else:
        with tempfile.TemporaryDirectory() as tmp:
            main(app, Path(tmp).resolve())
