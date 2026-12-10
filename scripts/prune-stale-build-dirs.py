#!/usr/bin/env python3
"""Delete stale cargo build-hash folders: target/<profile>/build/<crate>/<hash>.

Every rebuild of a changed crate adds a new hash folder (about 1 GiB for the app) and cargo
never removes the old one. Usage: prune-stale-build-dirs.py <target> <cargo-json>

- release: a hash folder is stale when the release build whose `--message-format json`
  output is in <cargo-json> did not use it. One build uses several hash folders of the same
  crate, and cargo does not touch a fresh unit, so folder times cannot tell. Every release
  build of this checkout must be the deploy.sh command, or its folders are pruned here.
- other profiles (clippy, tests): a hash folder untouched for more than an hour is removed
  when the same crate has a newer one; at worst cargo rebuilds that unit.
"""

import json
import shutil
import sys
import time
from pathlib import Path

MAX_AGE_SECS = 3600


def used_build_dirs(cargo_json: Path, build: Path) -> set[Path]:
    """The build/<crate>/<hash> folders the build in the cargo JSON messages used.

    An artifact cargo copies out of its folder (the binary: target/release/file-manager) names
    no build folder; for its package the newest hash folder is the one in use.
    """
    used = set()
    uplifted = set()
    for line in cargo_json.read_text().splitlines():
        msg = json.loads(line)
        paths = [*msg.get("filenames", []), msg.get("out_dir"), msg.get("executable")]
        inside = [build_dir(Path(p), build) for p in filter(None, paths)]
        used.update(filter(None, inside))
        if msg["reason"] == "compiler-artifact" and not any(inside):
            uplifted.add(package_name(msg["package_id"]))
    for name in uplifted:
        crate = build / name
        if not crate.is_dir():
            sys.exit(f"file-manager: no build folder {crate} for {name}; nothing pruned")
        used.add(max((h for h in crate.iterdir() if h.is_dir()), key=last_used))
    return used


def build_dir(path: Path, build: Path) -> Path | None:
    """build/<crate>/<hash> holding `path`, or None when `path` is outside `build`."""
    rel = path.relative_to(build, walk_up=True).parts
    if len(rel) < 2 or rel[0] == "..":
        return None
    return build / rel[0] / rel[1]


def package_name(package_id: str) -> str:
    """`registry+...#serde@1.0.1` -> serde; `path+file:///x/file-manager-app#0.1.0` -> the folder."""
    source, _, spec = package_id.partition("#")
    return spec.split("@")[0] if "@" in spec else source.rstrip("/").rsplit("/", 1)[-1]


def last_used(hash_dir: Path) -> float:
    """Newest mtime of the folder and its direct subfolders (cargo writes into these)."""
    dirs = [hash_dir, *(p for p in hash_dir.iterdir() if p.is_dir())]
    return max(d.stat().st_mtime for d in dirs)


def older_siblings(build: Path) -> list[Path]:
    """Hash folders untouched for an hour that have a newer sibling."""
    now = time.time()
    stale = []
    for crate in build.iterdir():
        hashes = sorted(
            ((last_used(h), h) for h in crate.iterdir() if h.is_dir()), reverse=True
        )
        stale += [h for used, h in hashes[1:] if now - used > MAX_AGE_SECS]
    return stale


def main() -> None:
    target, cargo_json = Path(sys.argv[1]), Path(sys.argv[2])
    release = (target / "release" / "build").resolve()
    used = used_build_dirs(cargo_json, release)
    stale = [h for h in release.glob("*/*") if h.is_dir() and h not in used]
    for build in target.glob("*/build"):
        if build.resolve() != release:
            stale += older_siblings(build)
    freed = 0
    for hash_dir in stale:
        freed += sum(f.stat().st_size for f in hash_dir.rglob("*") if f.is_file())
        shutil.rmtree(hash_dir)
        if not any(hash_dir.parent.iterdir()):
            hash_dir.parent.rmdir()
    if freed:
        print(f"pruned {freed / 2**30:.1f} GiB of stale build folders")


if __name__ == "__main__":
    main()
