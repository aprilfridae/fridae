"""The vault mode as the Python tools honour it (rbxsort, rbxvault, rbxskills, rbxcategories).

Unset (a new install that has not chosen): the shipped copy into Knowledge is held, and the guides are read from inside
the app. "fridae": the copy runs as it always has. "own": the copy never runs, the vault shelf reads nothing, every note
in Knowledge is the user's, and only Fridae's own skills come from the app. Built on temporary folders (a made-up home,
kit and app data folder): the real home folder is never touched.
"""
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxcategories as cats
import rbxpaths
import rbxsort


def write(path, text="x"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    return path


def skill(folder, name, desc, extra=""):
    return write(os.path.join(folder, "SKILL.md"), "---\nname: %s\ndescription: %s\n%s---\n\nDo it.\n" % (name, desc, extra))


class VaultModeCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="vault mode é ")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "Documents", "Fridae Studios")
        self.know = os.path.join(self.home, "Knowledge")
        self.appdata = os.path.join(self.tmp, "Application Support", "Fridae Studios")
        self.kit = os.path.join(self.tmp, "kit")
        self.config = os.path.join(self.home, "config.json")
        for p in (mock.patch.object(rbxpaths, "HOME_DIR", self.home),
                  mock.patch.object(rbxpaths, "CONFIG", self.config),
                  mock.patch.object(rbxpaths, "WORK", os.path.join(self.tmp, "work")),
                  mock.patch.object(rbxpaths, "KIT", self.kit),
                  mock.patch.dict(os.environ, {"RBXKIT_PROJECT": "", "RBXKIT_ROBLOX": ""})):
            p.start()
            self.addCleanup(p.stop)
        self.mode(None)
        v = os.path.join(self.kit, "vault")
        os.makedirs(os.path.join(v, "Fridae", "Data"))
        shutil.copy(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(cats.__file__))), "vault", "Fridae",
                                 "Data", "categories.json"), os.path.join(v, "Fridae", "Data", "categories.json"))
        write(os.path.join(v, "Roblox", "04 Data and Persistence", "DataStore Fundamentals.md"),
              "# DataStore Fundamentals\n\nSave player data with retries and session locking.\n")
        skill(os.path.join(v, "Roblox", "Skills", "game-bible"), "game-bible", "Keep a game bible.")
        skill(os.path.join(v, "UI and UX", "Skills", "unslop"), "unslop", "Make it not look generated.")
        skill(os.path.join(v, "Coding workflow", "Skills", "tidy-diffs"), "tidy-diffs", "Keep diffs small.")
        skill(os.path.join(v, "Fridae", "Skills", "critic"), "critic", "Review the work.", "owner: app\n")
        write(os.path.join(v, "Fridae", "Team", "designer.md"), "the designer")

    def mode(self, mode):
        write(self.config, json.dumps({"projects": []} if mode is None else {"projects": [], "vault_mode": mode}))

    def sort(self):
        return rbxsort.migrate(self.appdata, projects=[], kit=self.kit)

    def knowledge_files(self):
        out = set()
        for folder, dirs, files in os.walk(self.know):
            dirs[:] = [d for d in dirs if not d.startswith(".")]
            for f in files:
                out.add(os.path.relpath(os.path.join(folder, f), self.know).replace(os.sep, "/"))
        return out


class SortTests(VaultModeCase):
    def test_unset_mode_holds_the_copy(self):
        self.sort()
        self.assertEqual(self.knowledge_files(), set(), "nothing copied into Knowledge before the user chooses")
        self.assertIsNot(rbxsort.state(self.know).get("shipped"), True)
        self.assertIsNone(rbxpaths.vault_mode(), "the choice stays unset")
        self.sort()  # a second start holds it too
        self.assertEqual(self.knowledge_files(), set())

    def test_own_mode_marks_and_never_copies(self):
        self.mode("own")
        rbxsort.own_mode_mark(self.know)
        st = rbxsort.state(self.know)
        self.assertIs(st.get("shipped"), True)
        self.assertEqual(st.get("mode"), "own")
        self.assertEqual(cats.shipped(self.know)["files"], {})
        self.assertEqual(cats.shipped(self.know)["skills"], {})
        self.sort()
        self.sort()
        self.assertEqual(self.knowledge_files(), set(), "own mode never copies Fridae's notes or skills")

    def test_fridae_mode_copies_as_today(self):
        self.mode("fridae")
        out = self.sort()
        self.assertTrue(out["ran"])
        files = self.knowledge_files()
        self.assertIn("Roblox/04 Data and Persistence/DataStore Fundamentals.md", files)
        self.assertIn("UI and UX/Skills/unslop/SKILL.md", files)
        self.assertNotIn("Fridae/Skills/critic/SKILL.md", files, "Fridae's own skills stay in the app")
        self.assertIs(rbxsort.state(self.know).get("shipped"), True)
        self.assertIn("Roblox/04 Data and Persistence/DataStore Fundamentals.md", cats.shipped(self.know)["files"])

    def test_copy_shipped_now_after_own_never_overwrites(self):
        self.mode("own")
        rbxsort.own_mode_mark(self.know)
        mine = write(os.path.join(self.know, "Roblox", "04 Data and Persistence", "DataStore Fundamentals.md"), "mine")
        self.mode("fridae")
        out = rbxsort.copy_shipped_now(self.appdata)
        self.assertGreaterEqual(out["skills"], 1)
        with open(mine, encoding="utf-8") as f:
            self.assertEqual(f.read(), "mine", "a file that is there is never written over")
        self.assertIn("UI and UX/Skills/unslop/SKILL.md", self.knowledge_files())
        st = rbxsort.state(self.know)
        self.assertIs(st.get("shipped"), True)
        self.assertNotEqual(st.get("mode"), "own")
        self.assertNotIn("Roblox/04 Data and Persistence/DataStore Fundamentals.md", cats.shipped(self.know)["files"],
                         "the user's file stays the user's")


class ShelfTests(VaultModeCase):
    def test_own_mode_vault_shelf_is_empty_and_notes_are_yours(self):
        import rbxnotes
        import rbxvault
        self.mode("own")
        rbxsort.own_mode_mark(self.know)
        note = write(os.path.join(self.know, "Roblox", "x.md"), "# Lantern flicker\n\nLanterns flicker with a zebra fade.\n")
        kb = os.path.join(self.know, "Roblox")
        with mock.patch.object(rbxvault, "KB", kb), mock.patch.object(rbxvault, "rag_search", lambda *a, **k: None):
            self.assertEqual(rbxvault.note_files(), [])
            self.assertTrue(cats.is_yours(note, self.know))
            self.assertIn(("x", note), rbxnotes.note_files(self.know))
            vault = rbxvault.run("search", {"query": "lantern zebra fade", "shelf": "vault"})
            self.assertNotIn("x.md", vault)
            self.assertIn(rbxvault.OWN_EMPTY, vault)
            self.assertNotIn(rbxvault.NOT_DOWNLOADED, vault)
            yours = rbxvault.run("search", {"query": "lantern zebra fade", "shelf": "yours"})
            self.assertIn("x", yours)
            self.assertIn("zebra", yours)

    def test_unset_mode_reads_the_guides_from_the_app(self):
        import rbxvault
        rbxsort.migrate(self.appdata, projects=[], kit=self.kit)  # the held sort still writes its record
        self.assertEqual(rbxvault.guides_dir(), os.path.join(self.kit, "vault", "Roblox"))
        self.mode("fridae")
        self.sort()
        self.assertEqual(rbxvault.guides_dir(), os.path.join(self.know, "Roblox"))


class SkillTests(VaultModeCase):
    def test_own_mode_lists_only_fridae_skills(self):
        import rbxskills
        with mock.patch.object(rbxskills, "KIT", self.kit):
            names = {e["name"] for e in rbxskills.library()}
            self.assertIn("unslop", names, "unset: the app's shipped skills as today")
            self.mode("own")
            rbxsort.own_mode_mark(self.know)
            self.assertEqual(rbxskills.kit_roots(), [("vault/Fridae/Skills", "shipped")])
            lib = rbxskills.library()
            shipped = [e for e in lib if e["origin"] == "shipped"]
            self.assertFalse([e for e in shipped if e["name"] in ("unslop", "tidy-diffs", "game-bible")], shipped)
            self.assertIn("critic", {e["name"] for e in lib}, "the app's own skills stay")


if __name__ == "__main__":
    unittest.main()
