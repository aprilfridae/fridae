"""Offline budgets for the MCP catalog sent before an agent starts working.

Counts UTF-8 JSON bytes, not tokens or subscription quota. No tools execute.
Run with python3 -m unittest discover -s tests -p test_tool_overhead.py.
"""
import json
import os
import unittest
from unittest.mock import patch

import _paths  # noqa: F401
import rbxkit_mcp


def catalog(roblox, project=True, shorts=False, **extra):
    env = {"RBXKIT_ROBLOX": str(int(roblox)),
           "RBXKIT_SHORTS": str(int(shorts)),
           "RBXKIT_PROJECT": "/example" if project else "",
           "RBXKIT_TEST_TOOLS": "", **extra}
    with patch.dict(os.environ, env), patch.object(rbxkit_mcp, "_budget", return_value=None):
        result = rbxkit_mcp.handle({"id": 1, "method": "tools/list"})
        return json.dumps(result, ensure_ascii=False, separators=(",", ":")).encode()


class ToolOverhead(unittest.TestCase):
    def test_general_project_catalog_budget(self):
        data = catalog(False)
        self.assertLessEqual(len(data), 12000)
        names = {t["name"] for t in json.loads(data)["tools"]}
        self.assertTrue({"rbx_vault", "rbx_skill", "rbx_board", "rbx_codemap"} <= names)
        self.assertFalse(names & rbxkit_mcp.ROBLOX_TOOLS)
        self.assertFalse(names & rbxkit_mcp.SHORTS_TOOLS)

    def test_shorts_project_catalog_budget(self):
        data = catalog(False, shorts=True)
        self.assertLessEqual(len(data), 15000)
        names = {t["name"] for t in json.loads(data)["tools"]}
        self.assertIn("rbx_promo", names)

    def test_roblox_catalog_budget(self):
        data = catalog(True, shorts=True)
        self.assertLessEqual(len(data), 28000)
        names = {t["name"] for t in json.loads(data)["tools"]}
        self.assertIn("rbx_project", names)

    def test_chat_identity_does_not_change_schemas(self):
        a = catalog(False, RBXKIT_AGENT_ID="first", RBXKIT_AGENT_NAME="Before")
        b = catalog(False, RBXKIT_AGENT_ID="second", RBXKIT_AGENT_NAME="Renamed")
        self.assertEqual(a, b)

    def test_scratch_chat_omits_project_tools(self):
        data = catalog(False, project=False)
        names = {t["name"] for t in json.loads(data)["tools"]}
        self.assertFalse(names & rbxkit_mcp.PROJECT_TOOLS)
        self.assertLess(len(data), len(catalog(False)))


if __name__ == "__main__":
    unittest.main()
