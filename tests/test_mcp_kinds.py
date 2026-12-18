"""The tool server lists the Roblox tools only for a Roblox project (RBXKIT_ROBLOX, set by the app per chat)."""
import os
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxkit_mcp


def listed(env):
    with mock.patch.dict(os.environ, env):
        res = rbxkit_mcp.handle({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
        hello = rbxkit_mcp.handle({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {}})
    return [t["name"] for t in res["tools"]], hello["instructions"]


class KindsTests(unittest.TestCase):
    def test_every_roblox_tool_is_a_real_tool(self):
        names = {t[0] for t in rbxkit_mcp.TOOLS}
        self.assertLessEqual(rbxkit_mcp.ROBLOX_TOOLS, names)

    def test_a_roblox_project_gets_every_tool(self):
        names, text = listed({"RBXKIT_ROBLOX": "1"})
        self.assertLessEqual(rbxkit_mcp.ROBLOX_TOOLS, set(names))
        self.assertIn("Roblox Studio", text)

    def test_outside_the_app_it_is_as_before(self):
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("RBXKIT_ROBLOX", None)
            self.assertTrue(rbxkit_mcp.roblox_on())

    def test_any_other_project_gets_the_general_tools_and_words(self):
        names, text = listed({"RBXKIT_ROBLOX": "0", "RBXKIT_PROJECT": "/work/app"})
        self.assertFalse(set(names) & rbxkit_mcp.ROBLOX_TOOLS, names)
        for keep in ("rbx_vault", "rbx_skill", "rbx_board", "rbx_codemap", "rbx_image", "rbx_video", "rbx_promo"):
            self.assertIn(keep, names)
        for hidden in ("rbx_guide", "rbx_doctor"):
            self.assertNotIn(hidden, names)
        self.assertNotIn("Roblox", text)
        # without an open project, project tools are hidden too; Shorts is gated by RBXKIT_SHORTS
        no_proj_names, _ = listed({"RBXKIT_ROBLOX": "0", "RBXKIT_PROJECT": "", "RBXKIT_SHORTS": "1"})
        self.assertNotIn("rbx_codemap", no_proj_names)
        self.assertNotIn("rbx_board", no_proj_names)
        self.assertIn("rbx_promo", no_proj_names)
        no_shorts_names, no_shorts_text = listed({"RBXKIT_ROBLOX": "0", "RBXKIT_PROJECT": "/work/app", "RBXKIT_SHORTS": "0"})
        self.assertNotIn("rbx_promo", no_shorts_names)
        self.assertNotIn("rbx_promo", no_shorts_text)
        with mock.patch.dict(os.environ, {"RBXKIT_ROBLOX": "0", "RBXKIT_SHORTS": "0"}):
            out = rbxkit_mcp._reply({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                                     "params": {"name": "rbx_project", "arguments": {"action": "info"}}})
            out_shorts = rbxkit_mcp._reply({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
                                            "params": {"name": "rbx_promo", "arguments": {"action": "guides"}}})
        self.assertIn("for Roblox projects", out["error"]["message"])
        self.assertIn("Shorts panel", out_shorts["error"]["message"])


if __name__ == "__main__":
    unittest.main()
