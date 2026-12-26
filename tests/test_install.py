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

    @unittest.skipIf(os.geteuid() == 0, "Installer tests must run as a non-root desktop user")
    def test_failed_plugin_copy_restores_existing_plugin(self):
        with tempfile.TemporaryDirectory(prefix="proton installer ") as temporary:
            root = Path(temporary)
            repo = root / "repo"
            repo.mkdir()
            shutil.copyfile(SOURCE, repo / "install.sh")
            (repo / "Cargo.toml").write_text("[package]\n")
            (repo / "Cargo.lock").write_text("version = 4\n")
            plugin = repo / "omarchy-plugin"
            plugin.mkdir()
            (plugin / "manifest.json").write_text('{"id":"local.proton-run"}')

            mocks = root / "mock-bin"
            mocks.mkdir()

            cp = mocks / "cp"
            cp.write_text(
                '#!/bin/sh\n'
                'if [ "${FAIL_PLUGIN_COPY:-0}" = 1 ]; then exit 99; fi\n'
                'exec /bin/cp "$@"\n'
            )
            cp.chmod(0o755)

            omarchy = mocks / "omarchy"
            omarchy.write_text(
                '#!/bin/sh\n'
                'if [ "$1" = plugin ] && [ "$2" = list ]; then\n'
                '  printf \'[{"id":"local.proton-run"}]\\n\'\n'
                'fi\n'
                'exit 0\n'
            )
            omarchy.chmod(0o755)

            shell = mocks / "omarchy-shell"
            shell.write_text("#!/bin/sh\nexit 0\n")
            shell.chmod(0o755)

            cargo = mocks / "cargo"
            cargo.write_text(
                '#!/bin/sh\n'
                'target=""\n'
                'while [ "$#" -gt 0 ]; do\n'
                '  if [ "$1" = "--target-dir" ]; then target="$2"; shift 2; else shift; fi\n'
                'done\n'
                '/bin/mkdir -p "$target/release"\n'
                'printf \'#!/bin/sh\\nexit 0\\n\' > "$target/release/proton-run"\n'
                '/bin/chmod 755 "$target/release/proton-run"\n'
            )
            cargo.chmod(0o755)

            jq = mocks / "jq"
            jq.write_text('#!/bin/sh\nexec /usr/bin/jq "$@"\n')
            jq.chmod(0o755)

            home = root / "home"
            home.mkdir()
            config = home / "custom config"
            destination = config / "omarchy/plugins/local.proton-run"
            destination.mkdir(parents=True)
            (destination / "existing").write_text("keep me")
            env = dict(
                os.environ,
                HOME=str(home),
                XDG_CONFIG_HOME=str(config),
                XDG_DATA_HOME=str(home / "custom data"),
                FAIL_PLUGIN_COPY="1",
                PATH=str(mocks) + os.pathsep + os.defpath,
            )

            result = subprocess.run(
                ["bash", str(repo / "install.sh"), "--yes"],
                cwd=home,
                env=env,
                input="",
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn("previous plugin was restored", result.stderr)
            self.assertEqual((destination / "existing").read_text(), "keep me")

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
