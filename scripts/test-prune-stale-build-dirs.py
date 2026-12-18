"""Exercise pruning only inside disposable Cargo target trees."""

import fcntl
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class PruningTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.target = Path(tmp.name).resolve()
        build = self.target / "release/build"
        self.live = build / "dep/live"
        self.stale = build / "dep/stale"
        self.app = build / "file-manager-app/current"
        self.idle = self.target / "debug/build/dep/idle"
        for folder in (self.live, self.stale, self.app, self.idle):
            folder.mkdir(parents=True)
        self.dep = {"reason": "compiler-artifact", "filenames": [str(self.live / "libdep.rlib")]}
        self.binary = {
            "reason": "compiler-artifact",
            "package_id": "path+file:///src/file-manager-app#1.0.0",
            "executable": str(self.target / "release/file-manager"),
        }
        self.done = {"reason": "build-finished", "success": True}

    def prune(self, messages):
        log = self.target / "cargo.json"
        log.write_text("".join(json.dumps(msg) + "\n" for msg in messages))
        script = Path(__file__).with_name("prune-stale-build-dirs.py")
        return subprocess.run(
            [sys.executable, script, self.target, log], capture_output=True, text=True
        )

    def test_rejects_incomplete_or_unrelated_builds_before_deleting(self):
        for messages in (
            [],
            [self.dep, self.binary],
            [self.dep, self.binary, dict(self.done, success=False)],
            [self.done],
            [self.dep, self.done],
            [self.binary, self.done],
            [dict(self.dep, filenames=[str(self.live.parent / "missing/lib.rlib")]),
             self.binary, self.done],
            [self.dep, dict(self.binary, executable="/other/release/file-manager"), self.done],
            [self.dep, self.binary, self.done, self.dep],
        ):
            with self.subTest(messages=messages):
                result = self.prune(messages)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("nothing pruned", result.stderr)
                for folder in (self.live, self.stale, self.app, self.idle):
                    self.assertTrue(folder.is_dir(), folder)

    def test_busy_debug_profile_keeps_unwritten_fingerprints(self):
        # Cargo creates the hash directory before the compiler writes its fingerprint.
        pending = self.idle / "fingerprint"
        pending.mkdir()
        with (self.target / "debug/.cargo-build-lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            result = self.prune([self.dep, self.binary, self.done])
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(pending.is_dir())
            self.assertFalse(self.stale.exists())
        self.assertEqual(self.prune([self.dep, self.binary, self.done]).returncode, 0)
        self.assertFalse(self.idle.exists())

    def test_complete_build_keeps_used_units(self):
        result = self.prune([self.dep, self.binary, self.done])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(self.live.is_dir())
        self.assertTrue(self.app.is_dir())
        self.assertFalse(self.stale.exists())
        self.assertFalse(self.idle.exists())


if __name__ == "__main__":
    unittest.main()
