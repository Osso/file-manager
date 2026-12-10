#!/usr/bin/env python3
"""Delete stale cargo build-hash folders: target/<profile>/build/<crate>/<hash>.

Every rebuild of a changed crate adds a new hash folder (about 1 GiB for the app) and cargo
never removes the old one. A hash folder untouched for more than an hour is removed when the
same crate has a newer one; at worst cargo rebuilds that unit. Run after builds (deploy.sh).
"""

import shutil
import sys
import time
from pathlib import Path

MAX_AGE_SECS = 3600


def last_used(hash_dir: Path) -> float:
    """Newest mtime of the folder and its direct subfolders (cargo writes into these)."""
    dirs = [hash_dir, *(p for p in hash_dir.iterdir() if p.is_dir())]
    return max(d.stat().st_mtime for d in dirs)


def main() -> None:
    target = Path(sys.argv[1] if len(sys.argv) > 1 else "target")
    now = time.time()
    freed = 0
    for crate in target.glob("*/build/*"):
        hashes = sorted(
            ((last_used(h), h) for h in crate.iterdir() if h.is_dir()), reverse=True
        )
        for used, hash_dir in hashes[1:]:
            if now - used > MAX_AGE_SECS:
                freed += sum(f.stat().st_size for f in hash_dir.rglob("*") if f.is_file())
                shutil.rmtree(hash_dir)
    if freed:
        print(f"pruned {freed / 2**30:.1f} GiB of stale build folders")


if __name__ == "__main__":
    main()
