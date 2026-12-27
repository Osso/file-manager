"""Check that an open window follows the desktop's light/dark mode, in a private session.

A stand-in for the settings portal reports the mode, so the real event path is used and the
desktop's own mode is not touched.
"""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time

PORTAL = "org.freedesktop.portal.Desktop"
OBJECT = "/org/freedesktop/portal/desktop"
SETTINGS = "org.freedesktop.portal.Settings"
APPEARANCE = ("org.freedesktop.appearance", "color-scheme")
# The portal's color-scheme value, and the window background of pi Dark and pi Light.
MODES = {"dark": (1, "262626"), "light": (2, "fafafa")}
INTERFACE = f"""
<node><interface name="{SETTINGS}">
  <method name="Read">
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/>
  </method>
  <method name="SwitchForTest"><arg type="u" direction="in"/></method>
  <signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
  <property name="version" type="u" access="read"/>
</interface></node>"""


def serve_portal() -> None:
    from gi.repository import Gio, GLib

    mode = MODES["dark"][0]

    def call(bus, _sender, path, interface, method, arguments, invocation):
        nonlocal mode
        if method == "SwitchForTest":
            (mode,) = arguments.unpack()
            changed = GLib.Variant("(ssv)", (*APPEARANCE, GLib.Variant("u", mode)))
            bus.emit_signal(None, path, interface, "SettingChanged", changed)
            invocation.return_value(None)
        elif arguments.unpack() == APPEARANCE:
            value = GLib.Variant("v", GLib.Variant("u", mode))
            invocation.return_value(GLib.Variant("(v)", (value,)))
        else:
            invocation.return_dbus_error(
                "org.freedesktop.portal.Error.NotFound", "Requested setting not found"
            )

    def export(bus, _name):
        interface = Gio.DBusNodeInfo.new_for_xml(INTERFACE).interfaces[0]
        bus.register_object(OBJECT, interface, call, lambda *_: GLib.Variant("u", 2), None)

    Gio.bus_own_name(Gio.BusType.SESSION, PORTAL, Gio.BusNameOwnerFlags.NONE, export, None, None)
    GLib.MainLoop().run()


def background_share(color: str) -> float:
    ppm = subprocess.check_output(["grim", "-t", "ppm", "-"])
    pixels = ppm.split(b"\n", 3)[3]
    wanted = bytes.fromhex(color)
    matches = sum(pixels[i:i + 3] == wanted for i in range(0, len(pixels), 3))
    return matches * 3 / len(pixels)


def expect_mode(mode: str) -> None:
    color = MODES[mode][1]
    deadline = time.monotonic() + 8
    while (share := background_share(color)) < 0.3:
        if time.monotonic() >= deadline:
            raise RuntimeError(f"Only {share:.0%} of the window is #{color} ({mode})")
        time.sleep(0.25)
    print(f"{mode}: {share:.0%} of the window is #{color}")


def switch_mode(mode: str) -> None:
    value = str(MODES[mode][0])
    subprocess.run(
        ["busctl", "--user", "call", PORTAL, OBJECT, SETTINGS, "SwitchForTest", "u", value],
        check=True,
    )
    expect_mode(mode)


def check(binary: Path, home: Path, out: Path) -> None:
    script = Path(__file__).resolve()
    folder = home / "sample"
    folder.mkdir()
    (folder / "notes.txt").write_text("notes\n")
    settings = home / "config.toml"
    settings.write_text('[appearance]\ntheme = "pi_system"\nreduce_motion = true\n')
    # Ayu's light accent: too pale for text on a light surface.
    accent = home / "colors.json"
    accent.write_text('{"mPrimary": "#ff8f40", "mOnPrimary": "#f8f9fa"}')
    this = 'python3 "$SYSTEM_MODE_TEST"'
    env = {
        **os.environ,
        "HOME": str(home),
        "SYSTEM_MODE_TEST": str(script),
        "SMOKE_SESSION": "",
        "SMOKE_SEED": (
            f'install -D "{settings}" "$XDG_CONFIG_HOME/file-manager/config.toml"; '
            f'install -D "{accent}" "$XDG_CONFIG_HOME/noctalia/colors.json"; '
            f"{this} --portal & gdbus wait --session --timeout 10 {PORTAL}"
        ),
        "SMOKE_STEP": "1",
        "XDG_RUNTIME_DIR": str(home),
    }
    env.pop("GTK_THEME", None)
    steps = [
        f"start:@{this} --expect dark",
        f"light:@{this} --switch light",
        "prompt:-M ctrl -M shift -k n -m shift -m ctrl",
        "close:-k Escape",
        f"dark:@{this} --switch dark",
        "settings:-M ctrl -k comma -m ctrl",
        f"settings-light:@{this} --switch light",
    ]
    subprocess.run(
        ["dbus-run-session", "--", script.with_name("smoke.sh"), binary, folder, out, *steps],
        cwd=folder, env=env, check=True, timeout=120,
    )
    # smoke.sh records failed @ steps in their output but does not fail the run.
    for result in sorted(out.glob("[0-9]*.txt")):
        text = result.read_text().strip()
        if not text or "exit=" in text:
            raise RuntimeError(f"{result.stem} failed:\n{text}")
        print(text)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", type=Path, help="the file-manager binary to test")
    parser.add_argument("proof_dir", nargs="?", type=Path, help="keep the screenshots here")
    step = parser.add_mutually_exclusive_group()
    step.add_argument("--portal", action="store_true", help="internal: serve the stand-in portal")
    step.add_argument("--expect", choices=MODES, help="internal: wait for a mode on screen")
    step.add_argument("--switch", choices=MODES, help="internal: switch the stand-in's mode")
    args = parser.parse_args()
    if args.portal:
        serve_portal()
    elif args.expect:
        expect_mode(args.expect)
    elif args.switch:
        switch_mode(args.switch)
    elif args.binary:
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            out = args.proof_dir.resolve() if args.proof_dir else home / "screens"
            check(args.binary.resolve(strict=True), home, out)
    else:
        parser.error("the file-manager binary is required")


if __name__ == "__main__":
    main()
