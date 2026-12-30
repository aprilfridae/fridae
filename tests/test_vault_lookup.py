"""Manual lookup and text parsing without an embedding engine."""
import json
import os
import re
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxpaths
import rbxvault
from tests import guides

try:
    import numpy  # noqa: F401
    HAS_NUMPY = True
except ImportError:
    HAS_NUMPY = False


def setUpModule():
    global _WORK, _PATCHES
    guides.use_guides()
    _WORK = tempfile.mkdtemp(prefix="manual vault é ")
    _PATCHES = [mock.patch.object(rbxpaths, "WORK", _WORK),
                mock.patch.object(rbxpaths, "HOME_DIR", os.path.join(_WORK, "home"))]
    for p in _PATCHES:
        p.start()

def tearDownModule():
    for p in _PATCHES:
        p.stop()
    shutil.rmtree(_WORK, True)

class PassageTests(unittest.TestCase):
    def test_passage_cap(self):
        lines = rbxvault.passage("T › H\n" + "word " * 1000, 200)
        self.assertLessEqual(sum(len(x) for x in lines), 200)
        self.assertTrue(lines[-1].endswith("…"))
        self.assertEqual(rbxvault.passage("T › H\n```lua\nlocal x = 1\n```\n\nPlain words.", 500),
                         ["local x = 1", "Plain words."])


class KeywordRankingTests(unittest.TestCase):

    def test_same_order_as_the_search_shows(self):
        with mock.patch.dict(os.environ, {"RBXKIT_PROJECT": ""}):
            for q in ("save player coins between sessions", "the zombie keeps walking into the wall"):
                out = rbxvault.run("search", {"query": q, "shelf": "all", "k": 5})
                lines = out.splitlines()
                heads = [l for l in lines if re.match(r"^\d+\. \[", l)]
                reads = [json.loads(l.split("read: ", 1)[1])["title"] for l in lines if l.strip().startswith("read: ")]
                self.assertEqual(len(heads), len(reads))
                # the direct results keep the keyword order; notes found through a link (at most two) come after the
                # first three and take the last places
                shown = [t for h, t in zip(heads, reads) if "(linked from " not in h]
                linked = [i for i, h in enumerate(heads) if "(linked from " in h]
                self.assertLessEqual(len(linked), rbxvault.LINKED_MAX)
                self.assertTrue(all(i >= rbxvault.DIRECT_KEPT for i in linked))
                ranked = rbxvault.keyword_ranking(q, [s for s in rbxvault.SHELVES if s != "game"], 5)
                self.assertEqual([t for _, t, _ in ranked][:len(shown)], shown)
                self.assertTrue(all((i is None) == (shelf == "vault") for shelf, _, i in ranked))
                vault = rbxvault.keyword_ranking(q, ["vault"], 4)
                self.assertEqual([t for _, t, _ in vault], [d["title"] for _, d in rbxvault.search(q, 4)[0]])

    @unittest.skipUnless(HAS_NUMPY, "the kept statistics need numpy")
    def test_kept_statistics_rank_exactly_as_the_plain_search(self):
        idx = rbxvault.load_index()
        kept = dict(idx, docs=rbxvault.Docs(idx["docs"]))
        docs = rbxvault.section_corpus("")
        kept_docs = rbxvault.Docs(docs)
        shelves = [s for s in rbxvault.SHELVES if s != "game"]
        for q in ("save player coins between sessions", "the zombie keeps walking into the wall", "GetPropertyChangedSignal",
                  "make it feel softer", "price the first three upgrades", "remote event exploit"):
            self.assertEqual(rbxvault.search(q, 10, kept), rbxvault.search(q, 10, idx), q)
            for sh in (shelves, ["guides", "team"], ["vault", "guides"]):
                self.assertEqual(rbxvault.keyword_ranking(q, sh, 20, kept, kept_docs),
                                 rbxvault.keyword_ranking(q, sh, 20, idx, docs), (q, sh))
                self.assertEqual(rbxvault.search_sections(q, sh, 20, kept_docs), rbxvault.search_sections(q, sh, 20, docs))

class SymptomIndexTests(unittest.TestCase):
    """A SYMPTOMS.md row whose words are all filtered out must not divide by zero."""

    def test_rows_with_no_searchable_words_do_not_crash_the_index(self):
        symptoms = [{"line": "a | b | c | [[Note]]", "area": "", "links": ["Note"], "toks": []}]
        entry = rbxvault._sym_index(symptoms)  # used to raise ZeroDivisionError
        self.assertEqual(entry[1], 1)
        self.assertEqual(rbxvault._symptom_hits({"anything": 1.0}, symptoms), [])

    def test_a_real_symptom_row_still_matches(self):
        symptoms = [{"line": "crash on load | nil model | set it first | [[Note]]", "area": "", "links": ["Note"], "toks": rbxvault.tokens("crash on load nil model set it first")}]
        hits = rbxvault._symptom_hits({"crash": 1.0}, symptoms)
        self.assertEqual([s["line"] for _, s in hits], [symptoms[0]["line"]])


if __name__ == "__main__":
    unittest.main()
