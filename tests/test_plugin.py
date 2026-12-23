"""Source-level plugin safety contracts; runtime rendering is checked by Omarchy."""
import json
from pathlib import Path
import re
import unittest

PLUGIN = Path(__file__).resolve().parents[1] / "omarchy-plugin"


class PluginTests(unittest.TestCase):
    def test_manifest_and_translations(self):
        manifest = json.loads((PLUGIN / "manifest.json").read_text())
        self.assertEqual(manifest["id"], "local.proton-run")
        self.assertTrue((PLUGIN / manifest["entryPoints"]["barWidget"]).is_file())
        en = json.loads((PLUGIN / "i18n/en.json").read_text())
        uk = json.loads((PLUGIN / "i18n/uk.json").read_text())
        self.assertEqual(en.keys(), uk.keys())

    def test_diagnostics_never_enter_rich_text_or_shared_tooltips(self):
        qml = (PLUGIN / "BarWidget.qml").read_text()
        blocks = re.findall(r"\bText\s*\{([^{}]*)\}", qml)
        self.assertGreater(len(blocks), 0)
        for block in blocks:
            self.assertIn("textFormat: Text.PlainText", block)
        output = [block for block in blocks if "text: root.outputText" in block]
        self.assertEqual(len(output), 1)
        # Even output resembling remote image markup stays in the PlainText sink.
        for malicious in ('<img src="https://example.invalid/tracker">', '<b>error</b>'):
            self.assertNotIn(malicious, qml)
            self.assertIn("textFormat: Text.PlainText", output[0])
        self.assertEqual(re.findall(r"tooltipText:\s*(.*)", qml), ['strings.t("tooltip")'])
        self.assertIn(".slice(0, 4096)", qml)

    def test_commands_are_allowlisted_without_shell(self):
        qml = (PLUGIN / "BarWidget.qml").read_text()
        self.assertIn('action !== "doctor" && action !== "sync-shortcuts"', qml)
        self.assertIn("task.command = [root.runner, action]", qml)
        self.assertNotIn("root.bar.run", qml)
        self.assertNotIn("sh -c", qml)
        self.assertNotIn("Timer {", qml)


if __name__ == "__main__":
    unittest.main()
