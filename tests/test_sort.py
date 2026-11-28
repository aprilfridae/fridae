"""The one-time move into Knowledge (rbxsort.py): the old skill library, the old notes folder and each Roblox game's
notes go into Knowledge's category folders, backed up first in the app's own data folder, never over a file that is
there, all put back when a step fails; the app's shipped notes and skills are copied in once. Built on temporary
folders (a made-up home, kit and app data folder): the real home folder is never touched."""
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import rbxcategories as cats
import rbxpaths
import rbxsort


def write(path, text="x"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    return path


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def skill(folder, name, desc, extra=""):
    return write(os.path.join(folder, "SKILL.md"), "---\nname: %s\ndescription: %s\n%s---\n\nDo it.\n" % (name, desc, extra))


def tree(root):
    out = set()
    for folder, dirs, files in os.walk(root):
        for f in files:
            out.add(os.path.relpath(os.path.join(folder, f), root).replace(os.sep, "/"))
    return out


class SortCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="sort é ")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "Documents", "Fridae Studios")
        self.know = os.path.join(self.home, "Knowledge")
        self.appdata = os.path.join(self.tmp, "Application Support", "Fridae Studios")
        self.kit = os.path.join(self.tmp, "kit")
        self.game = os.path.join(self.tmp, "games", "Obby Rush")
        self.site = os.path.join(self.tmp, "games", "Shop site")
        for p in (mock.patch.object(rbxpaths, "HOME_DIR", self.home),
                  mock.patch.object(rbxpaths, "CONFIG", os.path.join(self.home, "config.json")),
                  mock.patch.object(rbxpaths, "WORK", os.path.join(self.tmp, "work")),
                  mock.patch.object(rbxpaths, "KIT", self.kit),
                  mock.patch.dict(os.environ, {"RBXKIT_PROJECT": "", "RBXKIT_ROBLOX": ""})):
            p.start()
            self.addCleanup(p.stop)
        write(os.path.join(self.home, "config.json"), json.dumps({"projects": [
            {"path": self.game, "name": "Obby Rush", "kind": "game"}, {"path": self.site, "name": "Shop site", "kind": "plain"}]}))
        # the old library and notes
        lib = os.path.join(self.home, "skills")
        skill(os.path.join(lib, "roblox-netcode"), "roblox-netcode", "Luau remotes and replication.")
        skill(os.path.join(lib, "runpod-pods"), "runpod-pods", "Rent GPU pods.")
        skill(os.path.join(lib, "vfx"), "vfx", "My own VFX skill.")  # supersedes the app's shipped vfx
        write(os.path.join(lib, ".lock"), "")
        write(os.path.join(lib, ".decisions.json"), json.dumps([{"id": "d1", "a_dir": os.path.join(lib, "runpod-pods"),
                                                                 "b_dir": os.path.join(lib, ".incoming", "pods"), "state": "open"}]))
        skill(os.path.join(lib, ".incoming", "pods"), "pods", "Pods.")
        notes = os.path.join(self.home, "notes")
        write(os.path.join(notes, "Figma layout tips.md"), "Typography and layout in Figma.")
        write(os.path.join(notes, "Retry data saves.md"), "Roblox DataStore retries with backoff.")
        write(os.path.join(notes, "Grocery list.md"), "eggs")
        write(os.path.join(notes, "House rules.md"), "# House rules\n\n- Be plain.\n- No gradients.\n")
        write(os.path.join(notes, ".trash", "Old.md"), "old")
        write(os.path.join(self.game, ".fridae", "notes", "Lava stage.md"), "Lava rises.")
        write(os.path.join(self.game, ".fridae", "notes", "House rules.md"), "- Checkpoints glow green.\n")
        write(os.path.join(self.site, ".fridae", "notes", "Checkout.md"), "teal")
        # the app's vault, with the chooser's table
        v = os.path.join(self.kit, "vault")
        os.makedirs(os.path.join(v, "Fridae", "Data"))
        shutil.copy(os.path.join(os.path.dirname(os.path.abspath(cats.__file__)), "vault", "Fridae", "Data", "categories.json"),
                    os.path.join(v, "Fridae", "Data", "categories.json"))
        write(os.path.join(v, "Roblox", "04 Data and Persistence", "DataStore Fundamentals.md"), "Save with care.")
        write(os.path.join(v, "Roblox", "LICENSE.md"), "CC BY 4.0, LihFolk")
        write(os.path.join(v, "Roblox", "_tools", "build.md"), "the vault's tool")
        skill(os.path.join(v, "Roblox", "Skills", "vfx"), "vfx", "The app's VFX.")
        skill(os.path.join(v, "Roblox", "Skills", "game-bible"), "game-bible", "Keep a game bible.")
        write(os.path.join(v, "Roblox", "Skills", "LICENSE-roblox-skills.txt"), "MIT")
        skill(os.path.join(v, "UI and UX", "Skills", "unslop"), "unslop", "Make it not look generated.")
        skill(os.path.join(v, "Fridae", "Skills", "critic"), "critic", "Review.", "owner: app\n")
        write(os.path.join(v, "Fridae", "Team", "designer.md"), "the designer")

    def sort(self):
        with mock.patch.object(rbxsort.rbxpaths, "KIT", self.kit):
            return rbxsort.migrate(self.appdata, kit=self.kit)


class MoveTests(SortCase):
    def test_everything_moves_into_its_category(self):
        out = self.sort()
        k = self.know
        self.assertTrue(out["ran"])
        self.assertTrue(os.path.isfile(os.path.join(k, "Roblox", "Skills", "roblox-netcode", "SKILL.md")))
        self.assertTrue(os.path.isfile(os.path.join(k, "Cloud GPUs", "Skills", "runpod-pods", "SKILL.md")))
        self.assertIn("My own", read(os.path.join(k, "Roblox", "Skills", "vfx", "SKILL.md")), "the user's vfx, not the app's")
        self.assertTrue(os.path.isfile(os.path.join(k, "UI and UX", "Figma layout tips.md")))
        self.assertTrue(os.path.isfile(os.path.join(k, "Roblox", "04 Data and Persistence", "Retry data saves.md")), "its section")
        self.assertTrue(os.path.isfile(os.path.join(k, "Other", "Grocery list.md")))
        self.assertEqual(read(os.path.join(k, "House rules.md")), "# House rules\n\n- Be plain.\n- No gradients.\n")
        self.assertTrue(os.path.isfile(os.path.join(k, ".trash", "Old.md")))
        # the game's notes, and a README where they were; a plain project's notes stay
        game = os.path.join(k, "Roblox", "Games", "Obby Rush")
        self.assertEqual(sorted(os.listdir(game)), ["House rules.md", "Lava stage.md"])
        self.assertEqual(os.listdir(os.path.join(self.game, ".fridae", "notes")), ["README.txt"])
        self.assertIn(game, read(os.path.join(self.game, ".fridae", "notes", "README.txt")))
        self.assertTrue(os.path.isfile(os.path.join(self.site, ".fridae", "notes", "Checkout.md")))
        # the old folders are gone (only the import's .lock was left)
        self.assertFalse(os.path.exists(os.path.join(self.home, "skills")))
        self.assertFalse(os.path.exists(os.path.join(self.home, "notes")))
        # the library's own state moved, its decisions naming the new folders
        decs = json.loads(read(os.path.join(k, ".decisions.json")))
        self.assertEqual(decs[0]["a_dir"], os.path.join(k, "Cloud GPUs", "Skills", "runpod-pods"))
        self.assertEqual(decs[0]["b_dir"], os.path.join(k, ".incoming", "pods"))
        self.assertTrue(os.path.isfile(os.path.join(k, ".incoming", "pods", "SKILL.md")))
        self.assertEqual((out["skills"], out["notes"], out["games"]), (3, 3, 1))
        self.assertEqual(out["message"].split(".")[0], "Sorted 3 skills and 3 notes into 4 categories")
        self.assertIn("Moved the notes of 1 game into Roblox › Games.", out["message"])

    def test_a_backup_is_made_first_in_the_apps_data_folder(self):
        out = self.sort()
        self.assertTrue(out["backup"].startswith(os.path.join(self.appdata, "backups") + os.sep), out["backup"])
        self.assertNotIn(os.path.join(self.tmp, "Documents"), out["backup"], "never in Documents")
        b = tree(out["backup"])
        for rel in ("skills/roblox-netcode/SKILL.md", "skills/.decisions.json", "notes/Figma layout tips.md",
                    "notes/House rules.md", "games/Obby Rush/notes/Lava stage.md", "games/Obby Rush/project.txt"):
            self.assertIn(rel, b)

    def test_the_apps_notes_and_skills_are_copied_once(self):
        out = self.sort()
        k = self.know
        self.assertEqual(read(os.path.join(k, "Roblox", "04 Data and Persistence", "DataStore Fundamentals.md")), "Save with care.")
        self.assertEqual(read(os.path.join(k, "Roblox", "CREDITS.md")), "CC BY 4.0, LihFolk", "the notes' licence, as credits")
        self.assertTrue(os.path.isfile(os.path.join(k, "Roblox", "Skills", "game-bible", "SKILL.md")))
        self.assertTrue(os.path.isfile(os.path.join(k, "Roblox", "Skills", "LICENSE-roblox-skills.txt")))
        self.assertTrue(os.path.isfile(os.path.join(k, "UI and UX", "Skills", "unslop", "SKILL.md")))
        self.assertFalse(os.path.exists(os.path.join(k, "Roblox", "_tools")), "the vault's tools stay in the app")
        self.assertFalse(os.path.exists(os.path.join(k, "Fridae")), "Fridae's own stay in the app")
        man = cats.shipped(k)
        self.assertEqual(man["version"], rbxpaths.VERSION)
        self.assertIn("Roblox/04 Data and Persistence/DataStore Fundamentals.md", man["files"])
        self.assertIn("Roblox/Skills/game-bible", man["skills"])
        self.assertNotIn("Roblox/Skills/vfx", man["skills"], "the user's own vfx supersedes the app's")
        self.assertEqual(out["shipped"], {"notes": 2, "skills": 2})
        # the copies are the app's, not the user's own notes
        self.assertFalse(cats.is_yours(os.path.join(k, "Roblox", "04 Data and Persistence", "DataStore Fundamentals.md"), k))
        self.assertTrue(cats.is_yours(os.path.join(k, "Roblox", "04 Data and Persistence", "Retry data saves.md"), k))

    def test_it_runs_once_and_again_only_for_new_loose_items(self):
        self.sort()
        edited = os.path.join(self.know, "Roblox", "04 Data and Persistence", "DataStore Fundamentals.md")
        write(edited, "My edit.")
        self.assertEqual(self.sort(), {"ran": False})
        self.assertEqual(read(edited), "My edit.", "a copy is never written over")
        skill(os.path.join(self.home, "skills", "pdf"), "pdf", "Read PDFs.")
        out = self.sort()
        self.assertEqual((out["ran"], out["skills"], out["notes"], out["shipped"]), (True, 1, 0, {"notes": 0, "skills": 0}))
        self.assertTrue(os.path.isfile(os.path.join(self.know, "Documents", "Skills", "pdf", "SKILL.md")))
        self.assertEqual(read(edited), "My edit.")
        runs = rbxsort.state(self.know)["runs"]
        self.assertEqual(len(runs), 2)

    def test_nothing_is_written_over_a_clash_keeps_both(self):
        write(os.path.join(self.know, "UI and UX", "Figma layout tips.md"), "Knowledge's own.")
        skill(os.path.join(self.know, "Writing", "Skills", "runpod-pods"), "runpod-pods", "Already there.")
        out = self.sort()
        self.assertEqual(read(os.path.join(self.know, "UI and UX", "Figma layout tips.md")), "Knowledge's own.")
        self.assertTrue(os.path.isfile(os.path.join(self.know, "UI and UX", "Figma layout tips 2.md")))
        self.assertTrue(os.path.isfile(os.path.join(self.know, "Cloud GPUs", "Skills", "runpod-pods-2", "SKILL.md")))
        self.assertEqual(sorted(c["name"] for c in out["clashes"]), ["Figma layout tips", "runpod-pods"])
        self.assertIn("2 names clashed: both copies were kept.", out["message"])

    def test_a_failure_part_way_puts_everything_back(self):
        before_home, before_game = tree(self.home), tree(self.game)
        with mock.patch.object(rbxsort, "_copy_shipped", side_effect=OSError("disk full")):
            with self.assertRaises(OSError):
                self.sort()
        self.assertEqual(tree(self.game), before_game)
        after = {p for p in tree(self.home) if not p.startswith("Knowledge/.fridae-vault/")}
        self.assertEqual(after, before_home, "every file back where it was, Knowledge empty again")
        self.assertEqual(read(os.path.join(self.home, "skills", ".decisions.json")).count("runpod-pods"), 1)
        self.assertFalse(rbxsort.state(self.know), "not recorded as done: it runs again next start")
        out = self.sort()
        self.assertTrue(out["ran"])

    def test_the_cli_answers_in_json(self):
        import argparse
        import rbxskills
        ap = argparse.ArgumentParser()
        rbxskills.register(ap.add_subparsers())
        with mock.patch.object(rbxsort, "migrate", lambda backup: {"ran": False, "at": backup}), \
                mock.patch("builtins.print") as said:
            a = ap.parse_args(["skills", "sort", "--backup", self.appdata])
            out = a.fn(a)
        text = out if isinstance(out, str) else said.call_args[0][0]
        self.assertEqual(json.loads(text), {"ran": False, "at": self.appdata})
        with mock.patch.object(rbxsort, "migrate", side_effect=OSError("disk full")), mock.patch("builtins.print") as said:
            a = ap.parse_args(["skills", "sort", "--backup", self.appdata])
            out = a.fn(a)
        text = out if isinstance(out, str) else said.call_args[0][0]
        self.assertEqual(json.loads(text), {"ran": False, "error": "Nothing was moved: disk full"})


if __name__ == "__main__":
    unittest.main()
