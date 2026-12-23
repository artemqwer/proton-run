"""Isolated integration checks; no Proton, network, or real MIME changes.

Run after cargo build --release: python3 tests/smoke.py
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

BINARY = Path(__file__).resolve().parents[1] / "target/release/proton-run"

with tempfile.TemporaryDirectory(prefix="proton-run-test-") as temporary:
    root = Path(temporary)
    tools = root / "tools"
    tools.mkdir()
    backend = tools / "umu-run"
    backend.write_text(
        "#!/usr/bin/env python3\n"
        "import json, os, sys, time\n"
        "from pathlib import Path\n"
        "Path(os.environ['CAPTURE']).write_text(json.dumps({"
        "'args': sys.argv[1:], 'cwd': os.getcwd(), "
        "'prefix': os.environ['WINEPREFIX'], 'proton': os.environ['PROTONPATH'], "
        "'zenity': os.environ.get('UMU_ZENITY'), 'fixes_disabled': os.environ.get('PROTONFIXES_DISABLE')}))\n"
        "time.sleep(float(os.environ.get('FAKE_DELAY', '0')))\n"
        "sys.exit(int(os.environ.get('FAKE_EXIT', '0')))\n"
    )
    backend.chmod(0o755)
    for name in ("xdg-mime", "update-desktop-database", "notify-send"):
        tool = tools / name
        tool.write_text("#!/bin/sh\nexit 0\n")
        tool.chmod(0o755)
    environment = {
        **os.environ,
        "HOME": str(root),
        "PATH": str(tools) + os.pathsep + os.environ.get("PATH", ""),
        "XDG_DATA_HOME": str(root / "data"),
        "XDG_STATE_HOME": str(root / "state"),
        "XDG_CONFIG_HOME": str(root / "config"),
        "PROTON_RUN_UMU": str(backend),
        "PROTON_RUN_PREFIX": str(root / "prefix"),
        "PROTONPATH": "GE-Proton",
        "UMU_ZENITY": "1",
        "PROTON_RUN_GAME_FIXES": "0",
        "CAPTURE": str(root / "capture.json"),
    }

    def run(*args, expected=0, env=None):
        result = subprocess.run(
            [str(BINARY), *map(str, args)], env=env or environment,
            capture_output=True, text=True, timeout=15,
        )
        assert result.returncode == expected, (result.returncode, result.stdout, result.stderr)
        return result

    exe = root / "app with spaces.EXE"
    msi = root / "setup with spaces.msi"
    exe.touch()
    msi.touch()
    capture = root / "capture.json"
    run("doctor")
    first_sync = run("sync-shortcuts")
    assert "No Windows prefix" in first_sync.stdout
    assert not (root / "prefix").exists()
    assert not (root / "data/applications").exists()
    live_link = root / "prefix/drive_c/ProgramData/Microsoft/Windows/Start Menu/Live app.lnk"
    with subprocess.Popen([str(BINARY), "wait", str(exe)], env={**environment, "FAKE_DELAY": "6"},
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as process:
        try:
            time.sleep(0.5)
            live_link.parent.mkdir(parents=True, exist_ok=True)
            live_link.touch()
            for _ in range(40):
                if list((root / "data/applications").glob("proton-run-app-*.desktop")):
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("No shortcut imported while backend was still running")
            assert process.poll() is None
            assert process.wait(timeout=10) == 0
        finally:
            if process.poll() is None:
                process.terminate()
    live_link.unlink()
    run("sync-shortcuts")
    run("wait", exe, "literal;argument")
    payload = json.loads(capture.read_text())
    assert payload["args"] == ["wine", "start", "/unix", "/wait", str(exe), "literal;argument"]
    assert payload["cwd"] == str(root)
    assert payload["prefix"] == str(root / "prefix")
    assert payload["proton"] == "GE-Proton"
    assert payload["zenity"] is None
    assert payload["fixes_disabled"] == "1"
    run("wait", exe, env={**environment, "PROTON_RUN_GAME_FIXES": "1"})
    assert json.loads(capture.read_text())["fixes_disabled"] == "0"
    run("wait", msi, "/passive")
    assert json.loads(capture.read_text())["args"] == [
        "msiexec", "/i", "Z:" + str(msi).replace("/", "\\"), "/passive",
    ]
    run("wait", exe, expected=7, env={**environment, "FAKE_EXIT": "7"})
    capture.unlink()
    run("run", exe)
    for _ in range(100):
        try:
            payload = json.loads(capture.read_text())
            break
        except (FileNotFoundError, json.JSONDecodeError):
            time.sleep(0.05)
    else:
        raise AssertionError("Background worker did not invoke backend")
    assert payload["args"] == ["wine", "start", "/unix", "/wait", str(exe)]
    assert list((root / "state/proton-run/logs").glob("*.log"))
    run("install-desktop")
    installed = root / "data/proton-run/bin/proton-run"
    assert os.access(installed, os.X_OK)
    desktop = (root / "data/applications/proton-run.desktop").read_text()
    assert "Terminal=false" in desktop
    assert f'Exec="{installed}" run %f' in desktop
    run("install-desktop")  # Updating an existing install is supported.
    link = root / "prefix/drive_c/ProgramData/Microsoft/Windows/Start Menu/Programs/Моя програма.lnk"
    link.parent.mkdir(parents=True)
    link.touch()
    run("wait", exe)  # Completion automatically imports shortcuts.
    apps = root / "data/applications"
    entries = list(apps.glob("proton-run-app-*.desktop"))
    assert len(entries) == 1
    entry = entries[0]
    text = entry.read_text()
    assert "Name=Моя\\sпрограма\n" in text
    assert f'Exec="{installed}" shortcut "{root / "prefix"}" "{link}"' in text
    run("sync-shortcuts")
    assert list(apps.glob("proton-run-app-*.desktop")) == entries
    capture.unlink()
    run("shortcut", root / "prefix", link, env={**environment, "PROTON_RUN_PREFIX": str(root / "wrong-prefix")})
    for _ in range(100):
        try:
            payload = json.loads(capture.read_text())
            break
        except (FileNotFoundError, json.JSONDecodeError):
            time.sleep(0.05)
    else:
        raise AssertionError("Shortcut worker did not invoke backend")
    assert payload["args"] == ["wine", "start", "/wait", "/unix", str(link)]
    assert payload["prefix"] == str(root / "prefix")
    # Wait for the worker's post-launch sync before removing the source.
    run("wait", link)
    time.sleep(0.1)
    link.unlink()
    run("sync-shortcuts")
    assert not entry.exists()
    run("wait", exe, expected=1, env={**environment, "PROTON_RUN_UMU": str(root / "missing")})
    print("Smoke checks passed: EXE, MSI, exit codes, background worker, logs, desktop install/update, missing backend.")
