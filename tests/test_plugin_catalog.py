"""The shared SDK generator must reproduce both registries and the bundled feed."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import shutil

ROOT = Path(__file__).resolve().parents[1] / "official-plugins"


class PluginCatalog(unittest.TestCase):
    def cli(self, folder, *args, ok=True):
        run = subprocess.run([sys.executable, "plugin.py", *args], cwd=folder, capture_output=True, text=True)
        self.assertEqual(run.returncode == 0, ok, run.stderr)
        return run.stderr

    def test_registry_is_current(self):
        self.cli(ROOT, "check")

    def test_scaffold_and_reject_invalid_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / "source"
            shutil.copytree(ROOT, base)
            for name in ("../other", "roblox", "settings", "general", "constructor", "a/b"):
                self.cli(base, "new", name, ok=False)
            self.cli(base, "new", "field-notes")
            self.cli(base, "check", ok=False)
            self.cli(base, "build")
            self.cli(base, "check")
            self.assertIn("field-notes",json.loads((base/"catalog.json").read_text())["packages"])
            path = base / "plugins/field-notes/plugin.json"
            valid = json.loads(path.read_text())
            for key, value in [("hostApi",2), ("version",True), ("settings",["abc","abc"]), ("jobs",["publish"]), ("id","another"), ("exec","no")]:
                path.write_text(json.dumps({**valid,key:value}))
                self.assertIn(key, self.cli(base, "build", ok=False))
