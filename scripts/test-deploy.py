"""What deploy.sh installs and restarts, with a small stand-in for File Manager."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import unittest


class DeployTest(unittest.TestCase):
    def test_redirected_build_preserves_installation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            prepare_project(root)
            installed = root / ".local/bin/file-manager"
            installed.parent.mkdir(parents=True)
            installed.write_bytes(b"installed")
            result = deploy(root, CARGO_TARGET_DIR=tmp + "/alternate")
            self.assertTrue((root / "alternate/release/file-manager").is_file(), result.stderr)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(installed.read_bytes(), b"installed")
            self.assertIn("nothing pruned", result.stderr)

    def test_running_instance_restarts_and_a_picker_stays(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            prepare_project(root)
            installed = root / ".local/bin/file-manager"
            first = deploy(root)
            self.assertEqual(first.returncode, 0, first.stderr)
            self.assertFalse((root / "started").exists(), "started without a running instance")

            old = subprocess.Popen([installed])
            # A process that nobody waits for would look alive to deploy.sh after it ends.
            reaper = threading.Thread(target=old.wait)
            reaper.start()
            picker = subprocess.Popen([installed, "--file-picker"])
            try:
                (root / "main.rs").write_text(STAND_IN + "// changed\n#[used] static V: u8 = 2;\n")
                second = deploy(root)
                self.assertEqual(second.returncode, 0, second.stderr)
                reaper.join(timeout=5)
                self.assertEqual(old.returncode, -15)
                self.assertIsNone(picker.poll())
                new = int((root / "started").read_text())
                self.assertIn(f"restarted file-manager as {new}", second.stdout)
                self.assertEqual(Path(f"/proc/{new}/exe").read_bytes(), installed.read_bytes())
            finally:
                for process in (old, picker):
                    process.kill()
                    process.wait()
                if (root / "started").exists():
                    os.kill(int((root / "started").read_text()), 9)


STAND_IN = "fn main() { std::thread::sleep(std::time::Duration::from_secs(120)); }\n"


def deploy(root: Path, **env: str) -> subprocess.CompletedProcess:
    env = dict(
        os.environ,
        HOME=str(root),
        CARGO_HOME=str(root / ".cargo"),
        XDG_STATE_HOME=str(root / "state"),
        PATH=f"{root / 'bin'}:{os.environ['PATH']}",
    ) | env
    subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=root, env=env, check=True)
    return subprocess.run(
        ["./deploy.sh"], cwd=root, env=env, capture_output=True, text=True, timeout=60
    )


def prepare_project(root: Path) -> None:
    repo = Path(__file__).resolve().parents[1]
    (root / "scripts").mkdir()
    for script in ("deploy.sh", "scripts/prune-stale-build-dirs.py"):
        shutil.copy2(repo / script, root / script)
    (root / "Cargo.toml").write_text(
        '[package]\nname = "file-manager-app"\nversion = "1.0.0"\nedition = "2021"\n'
        '[[bin]]\nname = "file-manager"\npath = "main.rs"\n'
    )
    (root / "main.rs").write_text(STAND_IN)
    # Gives the build a folder in target/release/build, as every real build has.
    (root / "build.rs").write_text("fn main() {}\n")
    for folder in ("packaging", "assets"):
        shutil.copytree(repo / folder, root / folder)
    # No user session here: systemd-run starts its last argument and notes the PID.
    (root / "bin").mkdir()
    for name, body in {
        "systemd-run": f'"${{@: -1}}" >/dev/null 2>&1 & echo $! >"{root}/started"',
        "update-desktop-database": "",
    }.items():
        (root / "bin" / name).write_text(f"#!/bin/bash\n{body}\n")
        (root / "bin" / name).chmod(0o755)
    stale = root / "target/release/file-manager"
    stale.parent.mkdir(parents=True)
    stale.write_bytes(b"stale")


if __name__ == "__main__":
    unittest.main()
