"""Exercise the migration with throwaway data, including an open SQLite WAL."""
import json
import os
from pathlib import Path
import sqlite3
import tempfile
import unittest

import _paths  # noqa: F401
import rbxmemory_export as export


class ExportTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.home = self.base / "Home"
        self.private = self.base / "Private"
        self.work = self.home / "work"
        self.project = self.base / "work α"
        self.project.mkdir()
        self.memory = self.private / "memory"
        self.memory.mkdir(mode=0o700, parents=True)
        self.put(self.home / "config.json", json.dumps({"projects": [{"path": str(self.project)}],
                                                         "unrelated": "not-in-export"}))
        self.db = sqlite3.connect(self.memory / "memory.db")
        self.addCleanup(self.db.close)
        self.db.execute("PRAGMA journal_mode = WAL")
        self.db.execute("PRAGMA wal_autocheckpoint = 0")
        self.db.execute("CREATE TABLE memory_entries(id TEXT PRIMARY KEY, title, content, kind, project, deleted)")
        self.db.executemany("INSERT INTO memory_entries VALUES (?,?,?,?,?,?)", [
            ("../escape", "Title", "🚲" * 33000, "note", str(self.project), 0),
            ("old", "Deleted", "old text", "rule", None, 1)])
        self.db.commit()

    def put(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode())

    def snapshot(self, **options):
        return export.snapshot(self.home, self.private, self.work, **options)

    def test_recover_wal_tombstones_original_documents_and_job_notes(self):
        self.put(self.memory / "entries.json", '{"entries":[{"id":"legacy","content":"json only"}]}')
        self.put(self.home / "Knowledge/.fridae-learning/pending/proposal", "unapproved")
        self.put(self.project / "PROJECT.md", "original\r\n")
        self.put(self.project / "GAME.md", "legacy")
        self.put(self.project / ".fridae/notes/House rules.md", "local")
        self.put(self.work / "trees/repo/feature/PROJECT.md", "branch only")
        self.put(self.private / "server-agents.json", json.dumps({"agents": [
            {"id": "a", "reflections": ["fact"], "notepad": {"k": "saved"}, "token": "not-in-export"}]}))
        self.put(self.work / "routines/routines.json", '{"routines":[{"id":"r","notepad":{"k":"progress"}}]}')
        self.put(self.memory / "token", "not-in-export")
        before = (self.memory / "memory.db-wal").read_bytes()
        dry = self.snapshot(dry_run=True)
        self.assertFalse((self.memory / "exports").exists())
        self.assertEqual(dry["projects"], 2)
        folder = self.snapshot()
        report = export.verify(folder)
        self.assertEqual((report["live"], report["deleted"]), (1, 1))
        self.assertEqual(len(report["projects"]), 2)
        for folder_text, root in report["projects"].items():
            self.assertEqual((folder / folder_text / "PROJECT.md").read_bytes(), (Path(root) / "PROJECT.md").read_bytes())
        self.assertEqual((folder / "Knowledge/.fridae-learning/pending/proposal").read_text(), "unapproved")
        self.assertEqual((folder / "memory/entries.json").read_bytes(), (self.memory / "entries.json").read_bytes())
        self.assertIn("progress", (folder / "routines.json").read_text())
        self.assertIn("fact", (folder / "agents.json").read_text())
        with sqlite3.connect((folder / "memory/memory.db").as_uri() + "?mode=ro&immutable=1", uri=True) as copy:
            self.assertEqual(self.db.execute("SELECT * FROM memory_entries ORDER BY id").fetchall(),
                             copy.execute("SELECT * FROM memory_entries ORDER BY id").fetchall())
        copy.close()
        docs = list((folder / "entries").glob("*.md"))
        self.assertEqual(len(docs), 1)
        self.assertIn("🚲" * 33000, docs[0].read_text(encoding="utf-8"))
        self.assertEqual(before, (self.memory / "memory.db-wal").read_bytes())
        self.assertEqual((self.project / "PROJECT.md").read_bytes(), b"original\r\n")
        for file in folder.rglob("*"):
            if os.name == "posix":
                self.assertEqual(file.stat().st_mode & 0o077, 0)
            if file.is_file():
                self.assertNotIn(b"not-in-export", file.read_bytes())

    def test_repeat_tamper_and_new_revision(self):
        first = self.snapshot()
        self.assertEqual(first, self.snapshot())
        self.put(self.project / "PROJECT.md", "edited")
        second = self.snapshot()
        self.assertNotEqual(first, second)
        next((second / "entries").glob("*.md")).write_bytes(b"changed")
        with self.assertRaises(ValueError):
            export.verify(second)
        export.verify(first)

    def test_offline_and_links_are_reported_without_following(self):
        self.project.rmdir()
        self.assertTrue(export.verify(self.snapshot())["pending"])
        self.project.mkdir()
        try:
            (self.project / ".fridae").symlink_to(self.private, target_is_directory=True)
            (self.project / "PROJECT.md").symlink_to(self.home / "config.json")
        except OSError:
            self.skipTest("links unavailable")
        folder = self.snapshot()
        self.assertTrue(export.verify(folder)["pending"])
        self.assertFalse(any(folder.rglob("PROJECT.md")))

    def test_corruption_cannot_publish_a_success(self):
        self.put(self.private / "server-agents.json", "{")
        with self.assertRaises(ValueError):
            self.snapshot()
        self.assertFalse(list((self.memory / "exports").glob("*/manifest.json")))

    def test_legacy_only_with_nested_checkout(self):
        self.db.close()
        (self.memory / "memory.db").unlink()
        self.put(self.memory / "entries.json", json.dumps({"entries": [
            {"content": "only here", "id": "a"}, {"deleted": True, "id": "b"}]}))
        tree = self.work / "trees/repo/branch"
        self.put(tree / "child/PROJECT.md", "nested")
        chats = self.work / "chats"
        chats.mkdir()
        with sqlite3.connect(chats / "chats.db") as db:
            db.execute("CREATE TABLE chats(tree_json)")
            db.execute("INSERT INTO chats VALUES (?)", (json.dumps({"path": str(tree), "sub": "child"}),))
        db.close()
        folder = self.snapshot()
        report = export.verify(folder)
        self.assertEqual((1, 1), (report["live"], report["deleted"]))
        self.assertIn(str(tree / "child"), report["projects"].values())
        self.assertEqual(next((folder / "entries").glob("*.md")).read_bytes(), b"only here")

    def test_refuse_linked_destination(self):
        try:
            (self.memory / "exports").symlink_to(self.project, target_is_directory=True)
        except OSError:
            self.skipTest("links unavailable")
        with self.assertRaises(ValueError):
            self.snapshot()
        self.assertFalse(list(self.project.iterdir()))
