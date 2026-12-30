"""rbx lookup: the swarm Librarian's search, every part of a question at once (rbxvault.lookup)."""
import io
import json
import os
import shutil
import tempfile
import threading
import unittest
from contextlib import redirect_stdout
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbx
import rbxpaths
import rbxvault
PARTS = ["past lessons on ProximityPrompts interfering with touch throw drags",
         "phone safe-zone rules around the HUD",
         "part and emitter budget rules for ambient VFX"]


def env():
    return mock.patch.dict(os.environ, {"RBXKIT_PROJECT": ""})


def setUpModule():
    global _WORK, _PATCHES
    _WORK = tempfile.mkdtemp(prefix="librarian lookup ")
    _PATCHES = [mock.patch.object(rbxpaths, "WORK", _WORK),
                mock.patch.object(rbxpaths, "HOME_DIR", os.path.join(_WORK, "home"))]
    for p in _PATCHES:
        p.start()


def tearDownModule():
    for p in _PATCHES:
        p.stop()
    shutil.rmtree(_WORK, True)


class LookupTests(unittest.TestCase):
    def test_each_part_is_searched_once_and_all_at_the_same_time(self):
        seen, lock = [], threading.Lock()
        together = threading.Barrier(len(PARTS), timeout=5)  # breaks unless every part's search runs at once

        def one(q, shelves, k, corpora):
            with lock:
                seen.append(q)
            together.wait()
            return {"query": q, "via": "keyword", "hits": [{"shelf": "vault", "title": q[:10], "heading": "", "text": "x"}]}

        with env(), mock.patch.object(rbxvault, "_lookup_one", side_effect=one):
            out = rbxvault.lookup(PARTS + ["  "], k=3)
        self.assertEqual(sorted(seen), sorted(PARTS))
        self.assertEqual([p["query"] for p in out], PARTS)  # in the order asked, blanks dropped
        self.assertEqual(rbxvault.lookup([], 3), [])

    def test_parts_are_capped_and_one_failing_part_keeps_the_others(self):
        def one(q, *a):
            if q == "q1":
                raise OSError("disk gone")
            return {"query": q, "via": "keyword", "hits": []}

        with env(), mock.patch.object(rbxvault, "_lookup_one", side_effect=one):
            out = rbxvault.lookup(["q%d" % i for i in range(9)])
        self.assertEqual(len(out), rbxvault.LOOKUP_MAX)
        self.assertEqual(out[1]["hits"], [])
        self.assertIn("disk gone", out[1]["error"])
        self.assertNotIn("error", out[0])

    def test_keyword_search_returns_bounded_passages(self):
        with env():
            out = rbxvault.lookup(["datastore session lock", "ProximityPrompt touch"], k=3)
        for part in out:
            self.assertEqual(part["via"], "keyword")
            self.assertTrue(part["hits"], part)
            self.assertLessEqual(len(part["hits"]), 3)
            for h in part["hits"]:
                self.assertTrue(h["title"] and h["text"], h)
                self.assertLessEqual(len(h["text"]), rbxvault.LOOKUP_CHARS)
                self.assertNotIn("tags:", h["text"])  # no front matter

    def test_keyword_guide_hits_name_a_topic_rbx_guide_loads(self):
        # the app's pointer is "Call rbx_guide with topic `<title>`": the title must be the topic
        import rbxkit_mcp
        queries = ["how to make code testable with unit tests in roblox", "particle emitter budgets for ambient vfx",
                   "build and check roblox ui layout"]
        with env():
            out = rbxvault.lookup(queries, k=3)
        guides = [h for part in out for h in part["hits"] if h["shelf"] == "guides"]
        self.assertTrue(guides, out)
        for h in guides:
            self.assertIsNotNone(rbxkit_mcp._guide_path(h["title"]), h["title"])

    def test_the_command_reads_and_writes_json(self):
        fake = [{"query": "a", "via": "keyword", "hits": [{"title": "Señal"}]}]
        raw = io.BytesIO()
        out = io.TextIOWrapper(raw, encoding="utf-8")
        stdin = io.TextIOWrapper(io.BytesIO(json.dumps({"queries": ["a"], "k": 2}).encode()), encoding="utf-8")
        with mock.patch.object(rbxvault, "lookup", return_value=fake) as lk, mock.patch("sys.stdin", stdin), \
                redirect_stdout(out):
            rbx.main(["lookup"])
            out.flush()
        lk.assert_called_once_with(["a"], 2)
        self.assertEqual(json.loads(raw.getvalue().decode("utf-8")), {"parts": fake})
        with mock.patch("sys.stdin", io.StringIO("nope")), self.assertRaises(SystemExit):
            rbx.main(["lookup"])


if __name__ == "__main__":
    unittest.main()
