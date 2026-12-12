"""Tests for the single-file SQLite knowledge index (rbxrag.stores.SqliteStore)."""
import os
import shutil
import tempfile
import unittest

import _paths  # noqa: F401
from test_rag_engine import (
    HAS_NUMPY,
    EngineCases,
    FakeEmbedders,
    setUpModule,  # noqa: F401
    tearDownModule,  # noqa: F401
    write,
)
from rbxrag.engine import Engine
from rbxrag.stores import SqliteStore


@unittest.skipUnless(HAS_NUMPY, "numpy is required for vector scoring in SqliteStore")
class SqliteEngineTests(EngineCases, unittest.TestCase):
    """Runs the complete RAG engine test suite against SqliteStore."""

    def setup_store(self):
        self.folder = os.path.join(self.tmp, "sqlite-store")

    def new_store(self):
        return SqliteStore(self.folder)

    def test_single_file_persistence_and_fts5(self):
        folder = os.path.join(self.tmp, "fts-store")
        manifest = os.path.join(folder, "manifest.json")
        note = write(
            os.path.join(self.tmp, "vault", "Audio.md"),
            "# Audio Routing\n\n## Sidechain\nRoute the kick drum into the sub bass limiter bus.\n",
        )
        store = SqliteStore(folder)
        eng = Engine(
            store,
            FakeEmbedders(),
            manifest,
            corpus=lambda _p: [("vault", "Audio", note)],
            keyword=lambda *_a: [],
        )
        stats = eng.sync()
        self.assertGreater(stats["chunks"], 0)
        self.assertTrue(os.path.isfile(os.path.join(folder, "knowledge.db")))
        self.assertEqual(store.count_path(note), stats["chunks"])

        # Native SQLite FTS5 query finds the indexed chunk directly.
        fts_hits = store.fts_search("sidechain limiter", {"shelves": ["vault"]})
        self.assertEqual(len(fts_hits), 1)
        self.assertEqual(fts_hits[0]["title"], "Audio")
        self.assertIn("sub bass", fts_hits[0]["text"])

        # Reopen from disk without re-embedding.
        store.close()
        reopened = SqliteStore(folder)
        emb2 = FakeEmbedders()
        eng2 = Engine(
            reopened,
            emb2,
            manifest,
            corpus=lambda _p: [("vault", "Audio", note)],
            keyword=lambda *_a: [],
        )
        stats2 = eng2.sync()
        self.assertEqual(stats2["embedded"], 0)
        self.assertEqual(emb2.dense_calls, 0)
        self.assertEqual(len(reopened.fts_search("kick drum", {"shelves": ["vault"]})), 1)
        reopened.close()

    def test_repath_and_delete_keep_fts_clean(self):
        folder = os.path.join(self.tmp, "repath-store")
        store = SqliteStore(folder)
        store.reset(4)
        store.upsert([
            ("p1", [1.0, 0.0, 0.0, 0.0], ([], []), {
                "id": "p1", "shelf": "vault", "title": "Tiling", "heading": "Niri",
                "path": "/old/niri.md", "rel": "niri.md", "project": "", "game": "",
                "kind": "note", "source": "user", "date": "2026-12-12", "i": 0, "part": 0,
                "text": "Scrollable tiling window manager config",
            }),
        ])
        store.commit()
        self.assertEqual(store.count_path("/old/niri.md"), 1)
        self.assertEqual(store.repath({"/old/niri.md": "/new/niri.md"}), 1)
        self.assertEqual(store.count_path("/old/niri.md"), 0)
        self.assertEqual(store.count_path("/new/niri.md"), 1)

        store.delete(["p1"])
        store.commit()
        self.assertEqual(store.count_path("/new/niri.md"), 0)
        self.assertEqual(store.fts_search("scrollable", {"shelves": ["vault"]}), [])
        store.close()


if __name__ == "__main__":
    unittest.main()
