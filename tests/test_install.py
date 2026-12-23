"""Installer safety tests; never run a real installation or package command."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SOURCE = Path(__file__).resolve().parents[1] / "install.sh"


class InstallerTests(unittest.TestCase):
    def test_syntax(self):
        subprocess.run(["bash", "-n", str(SOURCE)], check=True)

    def test_help(self):
        result = subprocess.run(["bash", str(SOURCE), "--help"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--dry-run", result.stdout)

    def test_rejects_unknown_option(self):
        result = subprocess.run(["bash", str(SOURCE), "--unknown"], capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Unknown option", result.stderr)

    @unittest.skipIf(os.geteuid() == 0, "Dry-run must run as a non-root desktop user")
    def test_dry_run_is_nonmutating(self):
        with tempfile.TemporaryDirectory(prefix="proton installer ") as temporary:
            root = Path(temporary)
            repo = root / "repo with spaces"
            repo.mkdir()
            shutil.copyfile(SOURCE, repo / "install.sh")
            (repo / "Cargo.toml").write_text("[package]\n")
            (repo / "Cargo.lock").write_text("version = 4\n")
            mocks = root / "mock-bin"
            mocks.mkdir()
            # Any execution of these commands is a failure, even validation.
            for command in ("omarchy", "omarchy-shell", "jq", "pacman", "cargo", "cp", "mv", "mkdir"):
                mock = mocks / command
                mock.write_text('#!/bin/sh\nprintf called >> "$CALL_LOG"\nexit 99\n')
                mock.chmod(0o755)
            home = root / "home"
            home.mkdir()
            config = home / "custom config"
            destination = config / "omarchy/plugins/local.proton-run"
            destination.mkdir(parents=True)
            (destination / "existing").write_text("keep me")
            env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(config),
                       XDG_DATA_HOME=str(home / "custom data"),
                       CARGO_TARGET_DIR=str(root / "wrong-target"),
                       PATH=str(mocks) + os.pathsep + os.defpath,
                       CALL_LOG=str(root / "calls"))

            def snapshot():
                return {str(p.relative_to(root)): p.read_bytes() if p.is_file() else None
                        for p in root.rglob("*")}

            for present in (False, True):
                with self.subTest(plugin_present=present):
                    if present:
                        (repo / "omarchy-plugin").mkdir()
                        (repo / "omarchy-plugin/manifest.json").write_text('{"id":"local.proton-run"}')
                    before = snapshot()
                    result = subprocess.run(
                        ["bash", str(repo / "install.sh"), "--dry-run", "--yes"],
                        cwd=home, env=env, input="", capture_output=True, text=True,
                    )
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(snapshot(), before)
                    self.assertIn("plugin validate", result.stdout)
                    self.assertIn("cargo build --locked --release --target-dir", result.stdout)
                    self.assertIn("omarchy-shell shell rescanPlugins", result.stdout)
                    self.assertIn("plugin enable local.proton-run --section right", result.stdout)
                    self.assertLess(result.stdout.index("shell rescanPlugins"),
                                    result.stdout.index("plugin enable local.proton-run"))
                    self.assertIn("backup-", result.stdout)
                    self.assertNotIn("wrong-target", result.stdout)
                    self.assertEqual("is missing" in result.stderr, not present)


if __name__ == "__main__":
    unittest.main()
