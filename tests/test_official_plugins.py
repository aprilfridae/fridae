import json, os, tempfile, unittest
from unittest.mock import patch
import rbxpaths, rbxvault, rbxkit_mcp, rbxskills
from rbxpromo import publish

class Plugins(unittest.TestCase):
    def test_disabled_plugins_hide_tools_and_managed_skills(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(rbxpaths, "WORK", tmp), patch.object(rbxpaths, "KNOWLEDGE_DIR", tmp):
            def write(installs, paused=False):
                with open(os.path.join(tmp,"official-plugins.json"),"w") as f:
                    json.dump({"schema":1,"installs":installs,"paused":paused,"options":{"guides":True,"skills":True}}, f)
            write({})
            self.assertFalse(rbxkit_mcp.shorts_on())
            self.assertFalse(rbxkit_mcp.roblox_on())
            self.assertFalse(rbxvault.has_guides())
            self.assertFalse(rbxpaths.plugin_enabled("vault","skills"))
            write({"shorts":"on","vault":"on"},True)
            self.assertTrue(rbxpaths.plugin_enabled("vault","skills"))
            self.assertTrue(rbxpaths.plugin_enabled("shorts"))
            with patch.object(publish, "_load_schedules", side_effect=AssertionError("must not post")):
                self.assertEqual(publish.run_due_schedules()["ran"], [])
            with patch.object(publish, "validate_account", side_effect=AssertionError("must not touch accounts")), self.assertRaisesRegex(ValueError,"paused"):
                publish.schedule_short(platform="youtube")
