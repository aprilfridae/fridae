"""A resumed client must not be able to call a retired tool by name."""
import os
from pathlib import Path
import unittest
from unittest.mock import patch

import _paths  # noqa: F401
import rbxkit_mcp


class RetiredVaultTests(unittest.TestCase):
    def test_no_vault_in_instructions_schemas_or_dispatch(self):
        for role in ("", "worker", "manager"):
            for roblox in ("0", "1"):
                with self.subTest(role=role, roblox=roblox), patch.dict(os.environ, {
                    "RBXKIT_AGENT_ROLE": role, "RBXKIT_ROBLOX": roblox, "RBXKIT_PROJECT": "/example"
                }):
                    for method in ("initialize", "tools/list"):
                        result = rbxkit_mcp.handle({"method": method, "id": 1, "params": {}})
                        self.assertNotIn("rbx_vault", str(result), method)
                        if method == "tools/list":
                            self.assertIn("rbx_skill", {tool["name"] for tool in result["tools"]})
                    for action in ("search", "note", "profile", "upkeep"):
                        reply = rbxkit_mcp._reply({"id": 2, "method": "tools/call", "jsonrpc": "2.0",
                                                  "params": {"name": "rbx_vault", "arguments": {"action": action}}})
                        self.assertIn("rbx_vault", reply["error"]["message"])

    def test_shipped_instructions_only_point_to_live_tools(self):
        root = Path(__file__).resolve().parents[1]
        files = [root / "python/routing.txt", *sorted((root / "vault/Fridae/Team").glob("*.*")),
                 *sorted((root / "vault").glob("*/Skills/*/SKILL.md"))]
        for path in files:
            self.assertNotIn("rbx_vault", path.read_text(encoding="utf-8"), str(path))
