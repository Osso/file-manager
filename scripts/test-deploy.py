"""Ensure a redirected Cargo build cannot install a stale local binary."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class DeployTest(unittest.TestCase):
    def test_redirected_build_preserves_installation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            prepare_project(root)
            installed = root / ".local/bin/file-manager"
            installed.parent.mkdir(parents=True)
            installed.write_bytes(b"installed")
            env = dict(
                os.environ,
                HOME=tmp,
                CARGO_HOME=tmp + "/.cargo",
                CARGO_TARGET_DIR=tmp + "/alternate",
                XDG_STATE_HOME=tmp + "/state",
            )
            subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=root, env=env, check=True)
            result = subprocess.run(
                ["./deploy.sh"], cwd=root, env=env, capture_output=True, text=True, timeout=60
            )
            self.assertTrue((root / "alternate/release/file-manager").is_file(), result.stderr)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(installed.read_bytes(), b"installed")
            self.assertIn("nothing pruned", result.stderr)


def prepare_project(root: Path) -> None:
    repo = Path(__file__).resolve().parents[1]
    (root / "scripts").mkdir()
    for script in ("deploy.sh", "scripts/prune-stale-build-dirs.py"):
        shutil.copy2(repo / script, root / script)
    (root / "Cargo.toml").write_text(
        '[package]\nname = "file-manager-app"\nversion = "1.0.0"\nedition = "2021"\n'
        '[[bin]]\nname = "file-manager"\npath = "main.rs"\n'
    )
    (root / "main.rs").write_text("fn main() {}\n")
    stale = root / "target/release/file-manager"
    stale.parent.mkdir(parents=True)
    stale.write_bytes(b"stale")


if __name__ == "__main__":
    unittest.main()
