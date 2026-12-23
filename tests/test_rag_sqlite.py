"""Tests for the single-file SQLite knowledge index (rbxrag.stores.SqliteStore)."""
import json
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
from rbxrag.engine import PLANS, Engine
from rbxrag.stores import SqliteStore


def words_found(store, words):
    return store._connect().execute("SELECT title, text FROM points_fts WHERE points_fts MATCH ?", (words,)).fetchall()


@unittest.skipUnless(HAS_NUMPY, "numpy is required for vector scoring in SqliteStore")
class SqliteEngineTests(EngineCases, unittest.TestCase):
    """Runs the complete RAG engine test suite against SqliteStore."""

    def setup_store(self):
        self.folder = os.path.join(self.tmp, "sqlite-store")

    def new_store(self):
        return SqliteStore(self.folder)

    def test_saved_index_reloads_and_mismatch_rebuilds(self):
        eng = self.engine()
        first = eng.sync()
        again = self.engine()
        self.assertEqual(again.sync()["embedded"], 0)
        self.assertEqual(again.query("haunted forest lantern", ["vault"], 1, None)[0]["title"], "Bravo")
        with open(self.manifest, encoding="utf-8") as f:
            man = json.load(f)
        man["generation"] = "not-the-saved-one"
        with open(self.manifest, "w", encoding="utf-8") as f:
            json.dump(man, f)
        self.assertEqual(self.engine().sync()["embedded"], first["chunks"])

    def test_one_changed_note_is_embedded_alone_and_reloads(self):
        self.fillers(20)
        eng = self.engine(plan=PLANS["light"])
        eng.sync()
        write(self.b, "# Bravo\n\n## Lanterns\n\nA sunken temple where a lantern shows the way.\n", bump=10 ** 9)
        stats = eng.sync()
        self.assertEqual(stats["embedded"], 1)  # the changed note's one chunk, nothing else
        again = self.engine(plan=PLANS["light"])  # after a restart
        self.assertEqual(again.sync()["embedded"], 0)
        hit = again.query("sunken temple", ["vault"], 1, None)[0]
        self.assertEqual(hit["title"], "Bravo")
        self.assertIn("sunken temple", hit["text"])
        self.assertEqual(sum(self.count_path(again, p) for _, _, p in self.files), stats["chunks"])

    def test_light_plan_stores_no_sparse_vectors(self):
        class Counting(FakeEmbedders):
            sparse_calls = 0

            def sparse(self, texts):
                Counting.sparse_calls += len(texts)
                return super().sparse(texts)
        self.engine(Counting(), plan=PLANS["light"]).sync()
        self.assertEqual(Counting.sparse_calls, 0)
        self.engine(Counting()).sync(full=True)  # the default plan ranks with them
        self.assertGreater(Counting.sparse_calls, 0)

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
        fts_hits = words_found(store, "sidechain OR limiter")
        self.assertEqual(len(fts_hits), 1)
        self.assertEqual(fts_hits[0][0], "Audio")
        self.assertIn("sub bass", fts_hits[0][1])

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
        self.assertEqual(len(words_found(reopened, "kick OR drum")), 1)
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
        self.assertEqual(words_found(store, "scrollable"), [])
        store.close()


if __name__ == "__main__":
    unittest.main()
