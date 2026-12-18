"""Check Grid Quick Look in a private headless session, including rapid key changes."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def capture() -> None:
    # PPM avoids PNG compression while sampling a 240 ms transition.
    for direction in ('open', 'close'):
        subprocess.run(['grim', '-t', 'ppm', Path.home() / f'{direction}-000.ppm'], check=True)
        subprocess.run(['wtype', '-k', 'space'], check=True)
        start = time.monotonic()
        frame = 1
        while time.monotonic() - start < 0.4:
            path = Path.home() / f'{direction}-{frame:03}.ppm'
            subprocess.run(['grim', '-t', 'ppm', path], check=True)
            frame += 1
        time.sleep(0.3)


def red_area(path: Path) -> int:
    data = path.read_bytes().split(b'\n', 3)[3]
    # Read the red channel only. Byte substrings can span adjacent blue pixels.
    return data[::3].count(255)


def check_frames(home: Path, reduced: bool) -> None:
    for direction in ('open', 'close'):
        areas = [red_area(p) for p in sorted(home.glob(f'{direction}-*.ppm'))]
        if direction == 'close':
            areas.reverse()
        print(direction, 'reduced' if reduced else 'animated', areas)
        if not areas or areas[0] >= 10000 or areas[-1] < 100000:
            raise RuntimeError('Missing full-size red preview')
        # Allow for the headless compositor sampling only a few frames.
        intermediate = any(10000 < count < areas[-1] * 0.85 for count in areas)
        if intermediate == reduced:
            raise RuntimeError(f'Unexpected transition frames: {areas}')


def check(binary: Path, home: Path, reduced: bool) -> None:
    folder = home / 'images'
    folder.mkdir()
    for name, color in [('a', 'red'), ('b', 'blue')]:
        subprocess.run(['magick', '-size', '900x600', f'xc:{color}', folder / f'{name}.png'], check=True)
    for i in range(120):
        os.link(folder / 'b.png', folder / f'c{i}.png')
    config = home / 'config' / 'file-manager'
    config.mkdir(parents=True)
    (config / 'config.toml').write_text(
        f'[appearance]\nreduce_motion = {str(reduced).lower()}\n[layout]\ndefault_view_mode = "grid"\n'
    )
    out = home / 'out'
    smoke = Path(__file__).resolve().with_name('smoke.sh')
    env = dict(os.environ, HOME=str(home), TMPDIR=str(home), SMOKE_SESSION='',
               XDG_CONFIG_HOME=str(home / 'config'), XDG_DATA_HOME=str(home / 'data'),
               XDG_RUNTIME_DIR=str(home),
               SMOKE_SEED='mkdir -p "$XDG_CONFIG_HOME" && cp -r "$HOME/config/file-manager" "$XDG_CONFIG_HOME/"',
               SMOKE_STEP='0.7', SMOKE_STARTUP='8', MOTION_TEST=str(Path(__file__).resolve()))
    steps = ['scroll:-k End -k Home -k End -k Home', 'frames:@python3 "$MOTION_TEST" capture',
             'interrupt:-k space -s 70 -k space -k Right', 'copy:-M ctrl -k c -m ctrl',
             'uri:@wl-paste -n -t text/uri-list']
    subprocess.run(['dbus-run-session', '--', smoke, binary, folder, out, *steps],
                   check=True, timeout=70, env=env)
    if (out / '05-uri.txt').read_text().strip() != (folder / 'b.png').as_uri():
        raise RuntimeError('Right did not select the next file immediately after reversal')
    check_frames(home, reduced)


if __name__ == '__main__':
    if sys.argv[1] == 'capture':
        capture()
    else:
        for reduced in (False, True):
            with tempfile.TemporaryDirectory() as tmp:
                check(Path(sys.argv[1]).resolve(strict=True), Path(tmp), reduced)
