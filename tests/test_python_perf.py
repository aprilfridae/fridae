"""The Python performance work: SQLite connection pragmas, vault regex caches, and rbxskills' SKILL.md mtime cache."""
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ on the search path)
import rbxskills
import rbxvault

try:
    import numpy  # noqa: F401
    HAS_NUMPY = True
except ImportError:
    HAS_NUMPY = False


class VaultRegexCacheTests(unittest.TestCase):
    def test_head_end_patterns_are_compiled_once_per_level(self):
        rbxvault._head_end_re.cache_clear()
        first, second = rbxvault._head_end_re(3), rbxvault._head_end_re(3)
        self.assertIs(first, second)
        self.assertEqual(first.pattern, r"^#{2,3} ")
        self.assertEqual(rbxvault._head_end_re.cache_info().misses, 1)
        self.assertEqual(rbxvault._head_end_re.cache_info().hits, 1)

    def test_frontmatter_key_patterns_are_compiled_once_each(self):
        rbxvault._front_key_re.cache_clear()
        first, second = rbxvault._front_key_re("supersedes"), rbxvault._front_key_re("supersedes")
        self.assertIs(first, second)
        self.assertEqual(first.pattern, r"^supersedes[ \t]*:[ \t]*(.*)$")
        self.assertEqual(rbxvault._front_key_re.cache_info().misses, 1)
        self.assertEqual(rbxvault._front_key_re.cache_info().hits, 1)

    def test_front_titles_and_supersession_keep_their_results(self):
        text = "---\nsupersedes: [Old One, 'Old Two']\nsuperseded_by: New One\n---\n\nBody.\n"
        self.assertEqual(rbxvault.front_titles(text, "supersedes"), ["Old One", "Old Two"])
        self.assertEqual(rbxvault.front_titles(text, "superseded_by"), ["New One"])
        self.assertEqual(rbxvault.supersession(text), (["Old One", "Old Two"], "New One"))
        self.assertEqual(rbxvault.supersession("no front matter\nsupersedes: X\n"), ([], ""))


@unittest.skipUnless(HAS_NUMPY, "numpy is required for SqliteStore")
class SqlitePragmaTests(unittest.TestCase):
    def test_new_connections_set_the_performance_pragmas(self):
        from rbxrag.stores import SqliteStore

        folder = tempfile.mkdtemp(prefix="sqlite pragmas ")
        self.addCleanup(shutil.rmtree, folder, True)
        store = SqliteStore(folder)
        self.addCleanup(store.close)
        conn = store._connect()
        self.assertEqual(conn.execute("PRAGMA cache_size").fetchone()[0], -16000)
        self.assertEqual(conn.execute("PRAGMA mmap_size").fetchone()[0], 67108864)
        self.assertEqual(conn.execute("PRAGMA temp_store").fetchone()[0], 2)  # MEMORY
        self.assertEqual(str(conn.execute("PRAGMA journal_mode").fetchone()[0]).lower(), "wal")


class SkillFrontmatterCacheTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="skills fm cache ")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.folder = os.path.join(self.tmp, "demo")
        os.makedirs(self.folder)
        self.path = os.path.join(self.folder, "SKILL.md")

    def write(self, description):
        with open(self.path, "w", encoding="utf-8") as f:
            f.write("---\nname: demo\ndescription: %s\n---\n\nBody.\n" % description)

    def test_unchanged_files_are_parsed_once(self):
        self.write("First description.")
        with mock.patch.object(rbxskills, "_SKILL_FM_CACHE", {}), \
                mock.patch.object(rbxskills, "_read", wraps=rbxskills._read) as read:
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "First description.")
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "First description.")
            self.assertEqual(read.call_count, 1)
            self.assertEqual(len(rbxskills._SKILL_FM_CACHE), 1)

    def test_an_edit_changes_the_cache_key(self):
        self.write("First description.")
        with mock.patch.object(rbxskills, "_SKILL_FM_CACHE", {}):
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "First description.")
            self.write("A longer second description.")
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "A longer second description.")

    def test_a_write_helper_drops_the_entry_even_at_the_same_mtime_and_size(self):
        self.write("First description.")
        before = os.stat(self.path)
        with mock.patch.object(rbxskills, "_SKILL_FM_CACHE", {}):
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "First description.")
            old_key = (os.path.abspath(self.path), before.st_mtime_ns, before.st_size)
            self.assertIn(old_key, rbxskills._SKILL_FM_CACHE)
            replacement = "---\nname: demo\ndescription: Other description.\n---\n\nBody.\n"
            self.assertEqual(len(replacement.encode("utf-8")), before.st_size)
            rbxskills._write_text(self.path, replacement)
            os.utime(self.path, ns=(before.st_atime_ns, before.st_mtime_ns))  # the very same key as before
            self.assertEqual(os.stat(self.path).st_size, before.st_size)
            self.assertNotIn(old_key, rbxskills._SKILL_FM_CACHE)
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "Other description.")

    def test_a_deleted_file_is_never_served_stale(self):
        self.write("Gone soon.")
        self.assertEqual(rbxskills._cached_front(self.folder)["description"], "Gone soon.")
        os.remove(self.path)
        self.assertEqual(rbxskills._cached_front(self.folder), {})

    def test_the_cache_is_bounded(self):
        self.write("Bounded.")
        full = {(str(i), i, i): {} for i in range(rbxskills._SKILL_FM_MAX)}
        with mock.patch.object(rbxskills, "_SKILL_FM_CACHE", full):
            self.assertEqual(rbxskills._cached_front(self.folder)["description"], "Bounded.")
            self.assertEqual(len(rbxskills._SKILL_FM_CACHE), 1)


class QdrantHttpStoreTests(unittest.TestCase):
    def test_rest_endpoints_auth_filters_and_cosine_ranking(self):
        import http.server, json, threading
        from rbxrag.stores import QdrantHttpStore

        calls = []

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"
            def log_message(self, *_args): pass
            def _handle(self):
                length = int(self.headers.get("Content-Length") or 0)
                body = json.loads(self.rfile.read(length)) if length else None
                calls.append((self.command, self.path, self.headers.get("api-key"), body))
                if self.path == "/collections":
                    res = {"result": {"collections": []}}
                elif self.path.endswith("/exists"):
                    res = {"result": {"exists": True}}
                elif self.path.endswith("/points/query"):
                    res = {"result": {"points": [{"id": 1, "payload": {"id": "p1", "title": "Net", "shelf": "vault", "i": 0}}]}}
                elif self.path.endswith("/points/scroll"):
                    res = {"result": {"points": [
                        {"id": 1, "payload": {"id": "p1", "title": "Net", "shelf": "vault", "i": 0}, "vector": {"dense": [1.0, 0.0]}},
                        {"id": 2, "payload": {"id": "p2", "title": "Net", "shelf": "vault", "i": 1}, "vector": {"dense": [0.2, 0.98]}},
                    ]}}
                elif self.path.endswith("/points/count"):
                    res = {"result": {"count": 7}}
                else:
                    res = {"result": True}
                raw = json.dumps(res).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)
            do_GET = do_PUT = do_POST = do_DELETE = _handle

        srv = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        t = threading.Thread(target=srv.serve_forever, daemon=True)
        t.start()
        st = QdrantHttpStore("http://127.0.0.1:%d" % srv.server_address[1], api_key="secret-key", collection="testcol")
        try:
            st.ping()
            self.assertTrue(st.open(None))
            st.reset(384)
            st.upsert([(1, [1.0, 0.0], ([4, 9], [0.5, 0.2]), {"id": "p1", "path": "a.md", "title": "Net", "date": "2026-12-15"})])
            st.delete([1, 2])
            self.assertEqual(st.repath({"a.md": "b.md", "same.md": "same.md"}), 1)
            hits = st.search([1.0, 0.0], ([4], [0.5]), {"shelves": ["vault"], "project": "/proj", "game": "all", "hide_team": ["Old"], "since": 20260101})
            self.assertEqual([h["id"] for h in hits], ["p1"])
            dense_top, sparse_top, kw = st.rankings([1.0, 0.0], ([4], [0.5]), {"shelves": ["vault"]}, keys=[("vault", "Net", None)])
            self.assertEqual(len(dense_top), 1)
            self.assertEqual(len(sparse_top), 1)
            self.assertEqual(kw[0]["id"], "p1")
            best = st.best_parts([0.0, 1.0], {"shelves": ["vault"]}, [("vault", "Net", None), ("vault", "Net", 1)])
            self.assertEqual(best[("vault", "Net", None)][1]["id"], "p2")
            self.assertEqual(st.count_path("b.md"), 7)
            self.assertTrue(all(k == "secret-key" for _, _, k, _ in calls))
            methods_paths = [(m, p) for m, p, _, _ in calls]
            self.assertIn(("PUT", "/collections/testcol"), methods_paths)
            self.assertIn(("PUT", "/collections/testcol/points?wait=true"), methods_paths)
            self.assertIn(("POST", "/collections/testcol/points/delete?wait=true"), methods_paths)
            self.assertIn(("POST", "/collections/testcol/points/payload?wait=true"), methods_paths)
            self.assertIn(("POST", "/collections/testcol/points/count"), methods_paths)
        finally:
            st.close()
            srv.shutdown()
            srv.server_close()


if __name__ == "__main__":
    unittest.main()
