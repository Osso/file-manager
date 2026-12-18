#!/usr/bin/env python3
"""Delete stale cargo build-hash folders: target/<profile>/build/<crate>/<hash>.

Every rebuild of a changed crate adds a new hash folder (about 1 GiB for the app) and cargo
never removes the old one. Usage: prune-stale-build-dirs.py <target> <cargo-json>

- release: a hash folder is stale when the release build whose `--message-format json`
  output is in <cargo-json> did not use it. One build uses several hash folders of the same
  crate, and cargo does not touch a fresh unit, so folder times cannot tell. Every release
  build of this checkout must be the deploy.sh command, or its folders are pruned here.
- other profiles (clippy, tests): a hash folder is stale when cargo has not read its
  fingerprint for MAX_IDLE_DAYS. Every build reads the fingerprint of every unit it uses, and
  with relatime (this disk) a read moves the access time when it is a day old, so a unit used
  in the last MAX_IDLE_DAYS - 1 days is kept. Write times cannot tell: one crate has several
  live units (build script, its run, check and test libraries), each in its own hash folder,
  and cargo does not write a fresh unit. On a noatime mount every unit would look idle.
"""

from contextlib import ExitStack
import fcntl
import json
import shutil
import sys
import time
from pathlib import Path

MAX_IDLE_DAYS = 4


def release_messages(cargo_json: Path, binary: Path):
    """Require a single successful release build before considering any deletions."""
    saw_binary = False
    finished = False
    with cargo_json.open() as messages:
        for line in messages:
            msg = json.loads(line)
            if finished:
                sys.exit("file-manager: output after build-finished; nothing pruned")
            if msg["reason"] == "build-finished":
                if msg.get("success") is not True:
                    sys.exit("file-manager: unsuccessful build; nothing pruned")
                finished = True
            elif msg["reason"] == "compiler-artifact" and msg.get("executable") == str(binary):
                saw_binary = True
            yield msg
    if not finished or not saw_binary:
        sys.exit(f"file-manager: incomplete release build for {binary}; nothing pruned")


def used_build_dirs(cargo_json: Path, build: Path) -> set[Path]:
    """The build/<crate>/<hash> folders the build in the cargo JSON messages used.

    An artifact cargo copies out of its folder (the binary: target/release/file-manager) names
    no build folder; for its package the newest hash folder is the one in use.
    """
    used = set()
    uplifted = set()
    for msg in release_messages(cargo_json, build.parent / "file-manager"):
        paths = [*msg.get("filenames", []), msg.get("out_dir"), msg.get("executable")]
        inside = [build_dir(Path(p), build) for p in filter(None, paths)]
        used.update(filter(None, inside))
        if msg["reason"] == "compiler-artifact" and not any(inside):
            uplifted.add(package_name(msg["package_id"]))
    if not used or not all(folder.is_dir() for folder in used):
        sys.exit("file-manager: missing release build directories; nothing pruned")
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


def idle_units(build: Path) -> list[Path]:
    """Hash folders whose fingerprint cargo has not read for MAX_IDLE_DAYS."""
    oldest_read = time.time() - MAX_IDLE_DAYS * 86400
    return [h for h in build.glob("*/*") if h.is_dir() and last_read(h) < oldest_read]


def last_read(hash_dir: Path) -> float:
    """Newest access time of the unit's fingerprint files (0 when it has none)."""
    fingerprint = hash_dir / "fingerprint"
    files = list(fingerprint.iterdir()) if fingerprint.is_dir() else []
    return max((f.stat().st_atime for f in files), default=0.0)


def main() -> None:
    target, cargo_json = Path(sys.argv[1]), Path(sys.argv[2])
    release = (target / "release" / "build").resolve()
    used = used_build_dirs(cargo_json, release)
    stale = [h for h in release.glob("*/*") if h.is_dir() and h not in used]
    with ExitStack() as locks:
        for build in target.glob("*/build"):
            if build.resolve() != release and lock_profile(build, locks):
                stale += idle_units(build)
        remove_units(stale)


def lock_profile(build: Path, locks: ExitStack) -> bool:
    """Hold Cargo's profile lock while deleting; a running build has unwritten fingerprints."""
    lock = locks.enter_context((build.parent / ".cargo-build-lock").open("a"))
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return False
    return True


def remove_units(stale: list[Path]) -> None:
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
