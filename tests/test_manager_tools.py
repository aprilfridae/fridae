"""A project's manager hands work out: its tool server has only what that takes (RBXKIT_AGENT_ROLE=manager, set by the app)."""
import os
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxkit_mcp
import rbxnotes
import rbxpaths

ITS = {"rbx_vault", "rbx_board", "rbx_skill", "rbx_codemap"}


def ask(role, method, **params):
    env = {"RBXKIT_AGENT_ROLE": role, "RBXKIT_ROBLOX": "1", "RBXKIT_SHORTS": "1", "RBXKIT_PROJECT": "/work/app"}
    with mock.patch.dict(os.environ, env):
        return rbxkit_mcp._reply({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})


class ManagerTests(unittest.TestCase):
    def test_it_is_shown_four_tools_also_in_a_roblox_project(self):
        self.assertEqual({t["name"] for t in ask("manager", "tools/list")["result"]["tools"]}, ITS)
        self.assertLess(ITS, {t["name"] for t in ask("", "tools/list")["result"]["tools"]})

    def test_every_other_tool_is_refused_by_name(self):
        others = {t[0] for t in rbxkit_mcp.TOOLS} - ITS
        self.assertIn("rbx_blender", others)
        for name in sorted(others):
            said = ask("manager", "tools/call", name=name, arguments={})
            self.assertIn("hands work out", said["error"]["message"], name)

    def test_it_is_told_only_of_what_it_has(self):
        words = ask("manager", "initialize")["result"]["instructions"]
        self.assertTrue(all(t in words for t in ITS), words)
        self.assertNotIn("rbx_image", words)
        self.assertNotIn("Studio", words)

    def test_the_user_talks_to_it_so_it_is_no_helper(self):
        for role, helper in (("manager", False), ("worker", True), ("", False)):
            with mock.patch.dict(os.environ, {"RBXKIT_AGENT_ROLE": role}):
                self.assertEqual(rbxnotes.is_helper(), helper, role)
                self.assertEqual(bool(rbxkit_mcp._role()), helper, role)
                self.assertEqual(rbxpaths.is_manager(), role == "manager")


if __name__ == "__main__":
    unittest.main()
