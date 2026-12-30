import json, os, tempfile, unittest
from unittest.mock import patch
import _paths  # noqa: F401
import rbxpaths, rbxvault, rbxkit_mcp
from rbxpromo import publish

class Plugins(unittest.TestCase):
    def test_local_guides_are_independent_of_installed_plugins(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(rbxpaths, "WORK", tmp), patch.object(rbxpaths, "KNOWLEDGE_DIR", tmp):
            def write(installs, paused=False):
                with open(os.path.join(tmp,"official-plugins.json"),"w") as f:
                    json.dump({"schema":1,"installs":installs,"paused":paused,"options":{}}, f)
            write({})
            self.assertFalse(rbxkit_mcp.shorts_on())
            self.assertFalse(rbxkit_mcp.roblox_on())
            with patch.object(rbxvault, "kb_dir", return_value=tmp):
                self.assertTrue(rbxvault.has_guides())
            write({"shorts":"on"},True)
            self.assertTrue(rbxpaths.plugin_enabled("shorts"))
            with patch.object(publish, "_load_schedules", side_effect=AssertionError("must not post")):
                self.assertEqual(publish.run_due_schedules()["ran"], [])
            with patch.object(publish, "validate_account", side_effect=AssertionError("must not touch accounts")), self.assertRaisesRegex(ValueError,"paused"):
                publish.schedule_short(platform="youtube")
