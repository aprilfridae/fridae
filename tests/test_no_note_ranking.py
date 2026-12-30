"""Explicit skill discovery and guide reads must never enter the old note corpus."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import _paths  # noqa: F401
import rbxkit_mcp
import rbxpaths
import rbxvault


class NoNoteRanking(unittest.TestCase):
    def test_no_keyword_index_or_shelf_dispatch(self):
        for entry in ("load_index", "load_sections", "section_corpus", "keyword_ranking",
                      "combined_search", "search_sections", "search", "run", "main", "Docs", "SHELVES", "KNOWLEDGE"):
            with self.subTest(entry=entry):
                self.assertFalse(hasattr(rbxvault, entry))

    def test_manual_tools_ignore_legacy_indexes_and_personal_notes(self):
        with tempfile.TemporaryDirectory() as root, patch.object(rbxpaths, "WORK", root), \
                patch.object(rbxvault, "note_files", side_effect=AssertionError("scanned notes")):
            cache = Path(root, "cache")
            cache.mkdir()
            for filename in ("knowledge-sections-index.json", "lihfolk-vault-index.json"):
                (cache / filename).write_bytes(b"private old index")
            before = {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in cache.iterdir()}
            with patch.dict("os.environ", {"RBXKIT_AGENT_ROLE": "", "RBXKIT_PROJECT": ""}):
                for answer in (rbxkit_mcp.t_skill({"action": "search", "query": "ui design"}),
                               rbxkit_mcp.t_guide({"topic": "unslop", "outline": True})):
                    self.assertFalse(answer["isError"], answer)
                    self.assertNotIn("private old index", str(answer))
            self.assertEqual(before, {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in cache.iterdir()})
