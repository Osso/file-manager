"""Check the folder fade, the instant Grid -> Details switch and the Columns slide in a
private headless session."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def capture(name: str) -> None:
    """Press Return and sample the screen for 0.5 s; PPM keeps each grab fast."""
    subprocess.run(['grim', '-t', 'ppm', Path.home() / f'{name}-000.ppm'], check=True)
    subprocess.run(['wtype', '-k', 'Return'], check=True)
    start = time.monotonic()
    frame = 1
    while time.monotonic() - start < 0.5:
        subprocess.run(['grim', '-t', 'ppm', Path.home() / f'{name}-{frame:03}.ppm'], check=True)
        frame += 1


def red_area(path: Path) -> int:
    """Red in excess of green, in full-red pixels: it scales with both area and opacity."""
    data = path.read_bytes().split(b'\n', 3)[3]
    return (sum(data[::3]) - sum(data[1::3])) // 255


def check_frames(home: Path, name: str, animated: bool) -> None:
    areas = [red_area(p) for p in sorted(home.glob(f'{name}-*.ppm'))]
    print(name, 'animated' if animated else 'instant', areas)
    # The view switch starts under the command palette, so its first frame is dimmed, not the Grid.
    first, last = areas[0], areas[-1]
    if abs(first - last) < 5000:
        raise RuntimeError(f'{name}: endpoints do not differ: {areas}')
    near = max(abs(first), abs(last)) * 0.1
    transitional = any(abs(a - first) > near and abs(a - last) > near for a in areas)
    if transitional != animated:
        raise RuntimeError(f'{name}: unexpected transition frames: {areas}')


def check(binary: Path, home: Path, reduced: bool) -> None:
    root = home / 'root'
    folder = root / 'sub'
    folder.mkdir(parents=True)
    subprocess.run(['magick', '-size', '900x600', 'xc:red', folder / 'a.png'], check=True)
    for i in range(11):
        os.link(folder / 'a.png', folder / f'b{i}.png')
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
               SMOKE_STEP='1.5', SMOKE_STARTUP='8', MOTION_TEST=str(Path(__file__).resolve()))
    # Visit the folder once so its thumbnails are cached and the entry has no loading frames.
    steps = ['warm:-k Home -k Return', 'up:-M alt -k Up -m alt',
             'enter:@python3 "$MOTION_TEST" capture enter',
             'palette:-M ctrl -M shift -k p -m shift -m ctrl Details',
             'switch:@python3 "$MOTION_TEST" capture switch',
             'out:-M alt -k Up -m alt',
             'columns:-M ctrl -M shift -k p -m shift -m ctrl Columns -k Return',
             'slide:@python3 "$MOTION_TEST" capture slide']
    subprocess.run(['dbus-run-session', '--', smoke, binary, root, out, *steps],
                   check=True, timeout=90, env=env)
    check_frames(home, 'enter', animated=not reduced)
    check_frames(home, 'switch', animated=False)
    check_frames(home, 'slide', animated=not reduced)


if __name__ == '__main__':
    if sys.argv[1] == 'capture':
        capture(sys.argv[2])
    else:
        for reduced in (False, True):
            with tempfile.TemporaryDirectory(dir=sys.argv[2] if len(sys.argv) > 2 else None) as tmp:
                check(Path(sys.argv[1]).resolve(strict=True), Path(tmp), reduced)
