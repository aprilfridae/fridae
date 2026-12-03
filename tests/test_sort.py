"""The one-time move into Knowledge (rbxsort.py): the old skill library, the old notes folder and each Roblox game's
notes go into Knowledge's category folders, backed up first in the app's own data folder, never over a file that is
there, all put back when a step fails; the app's shipped notes and skills are copied in once. Built on temporary
folders (a made-up home, kit and app data folder): the real home folder is never touched."""
import errno
import json
import os
import shutil
import tempfile
import time
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxcategories as cats
import rbxpaths
import rbxsort


def _links_work():
    """Whether this account may make links (Windows needs Developer Mode or admin for them)."""
    d = tempfile.mkdtemp()
    try:
        os.symlink(d, os.path.join(d, "l"), target_is_directory=True)
        return True
    except OSError:
        return False
    finally:
        shutil.rmtree(d, ignore_errors=True)


LINKS = _links_work()
NO_LINKS = "this account cannot make links (Windows without Developer Mode)"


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
        # the user chose Fridae's vault (a new install holds the shipped copy until then: test_vault_mode)
        write(os.path.join(self.home, "config.json"), json.dumps({"vault_mode": "fridae", "projects": [
            {"path": self.game, "name": "Obby Rush", "kind": "game"}, {"path": self.site, "name": "Shop site", "kind": "plain"}]}))
        # the old library and notes
        lib = os.path.join(self.home, "skills")
        skill(os.path.join(lib, "roblox-netcode"), "roblox-netcode", "Luau remotes and replication.")
        skill(os.path.join(lib, "runpod-pods"), "runpod-pods", "Rent GPU pods.")
        skill(os.path.join(lib, "vfx"), "vfx", "My own VFX skill.")  # supersedes the app's shipped vfx
        write(os.path.join(lib, ".lock"), "")  # left over by an import that stopped long ago
        os.utime(os.path.join(lib, ".lock"), (1, 1))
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
        shutil.copy(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(cats.__file__))), "vault", "Fridae", "Data", "categories.json"),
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
        before_home = {p for p in tree(self.home) if not p.endswith("/.lock")}  # a stale lock is taken over and freed
        before_game = tree(self.game)
        with mock.patch.object(rbxsort, "_copy_shipped", side_effect=OSError("disk full")):
            with self.assertRaises(rbxsort.SortError) as said:
                self.sort()
        self.assertIn("Nothing was moved", str(said.exception))
        self.assertEqual(tree(self.game), before_game)
        after = {p for p in tree(self.home) if not p.startswith("Knowledge/.fridae-vault/") and not p.endswith("/.lock")}
        self.assertEqual(after, before_home, "every file back where it was, Knowledge empty again")
        self.assertEqual(read(os.path.join(self.home, "skills", ".decisions.json")).count("runpod-pods"), 1)
        self.assertFalse(rbxsort.state(self.know), "not recorded as done: it runs again next start")
        self.assertEqual(len(os.listdir(os.path.join(self.appdata, "backups"))), 1, "the failed move's backup is kept")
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


class RobustTests(SortCase):
    """The user's real folders go through the move: what goes wrong for one item, a second copy of the app, the app
    closing part way or another volume never loses or doubles anything, and the move does not run again for what it
    leaves on purpose."""

    def backups(self):
        return sorted(os.listdir(os.path.join(self.appdata, "backups")))

    def test_two_games_of_one_name_both_move_once(self):
        # the reviewer's p2: ~/a/Obby and ~/b/Obby made the backup fail on every start
        a, b = os.path.join(self.tmp, "a", "Obby"), os.path.join(self.tmp, "b", "Obby")
        # the user chose Fridae's vault (a new install holds the shipped copy until then: test_vault_mode)
        write(os.path.join(self.home, "config.json"), json.dumps({"vault_mode": "fridae", "projects": [
            {"path": a, "kind": "game"}, {"path": b, "kind": "game"}]}))
        write(os.path.join(a, ".fridae", "notes", "L1.md"), "one")
        write(os.path.join(b, ".fridae", "notes", "L2.md"), "two")
        out = self.sort()
        self.assertEqual(out["games"], 2, out)
        games = os.path.join(self.know, "Roblox", "Games")
        self.assertEqual(sorted(os.listdir(games)), ["Obby", "Obby (Obby)"])
        self.assertEqual({tuple(os.listdir(os.path.join(games, g))) for g in os.listdir(games)}, {("L1.md",), ("L2.md",)})
        self.assertEqual(sorted(os.listdir(os.path.join(out["backup"], "games"))), ["Obby", "Obby 2"])
        self.assertFalse(os.path.exists(os.path.join(self.home, "skills")), "the rest moved too")
        self.assertEqual(self.sort(), {"ran": False})
        self.assertEqual(len(self.backups()), 1)

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_what_is_left_on_purpose_never_runs_it_again(self):
        # the reviewer's p1: .obsidian/ and a linked skill made the move run (and back up) on every start, and the
        # linked skill was deleted with the "empty" old folder; p7/p8: the linked skill now moves, as a link
        notes, lib = os.path.join(self.home, "notes"), os.path.join(self.home, "skills")
        write(os.path.join(notes, ".obsidian", "workspace.json"), "{}")
        ext = os.path.join(self.tmp, "elsewhere", "myskill")
        skill(ext, "myskill", "d")
        os.symlink(ext, os.path.join(lib, "myskill"))
        write(os.path.join(lib, "drafts", "idea.txt"), "not a skill yet")
        write(os.path.join(self.tmp, "elsewhere", "Shared.md"), "linked")
        os.symlink(os.path.join(self.tmp, "elsewhere", "Shared.md"), os.path.join(self.game, ".fridae", "notes", "Shared.md"))
        out = self.sort()
        self.assertTrue(out["ran"])
        for _ in range(2):
            self.assertEqual(rbxsort.loose(), {"skills": [], "notes": [], "games": []})
            self.assertEqual(self.sort(), {"ran": False})
        self.assertEqual(len(self.backups()), 1, "one backup, not one per start")
        self.assertFalse(os.path.lexists(os.path.join(lib, "myskill")))
        moved = [d for d in (os.path.join(self.know, c, "Skills", "myskill") for c in os.listdir(self.know)) if os.path.lexists(d)]
        self.assertEqual(len(moved), 1)
        self.assertTrue(os.path.islink(moved[0]), "moved as a link, never followed")
        self.assertEqual(os.readlink(moved[0]), ext)
        self.assertTrue(os.path.isfile(os.path.join(ext, "SKILL.md")), "its target untouched")
        self.assertTrue(os.path.isfile(os.path.join(lib, "drafts", "idea.txt")))
        self.assertTrue(os.path.isfile(os.path.join(notes, ".obsidian", "workspace.json")))
        self.assertTrue(os.path.islink(os.path.join(self.game, ".fridae", "notes", "Shared.md")))

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_a_game_counts_only_when_a_file_moved(self):
        os.remove(os.path.join(self.game, ".fridae", "notes", "Lava stage.md"))
        os.remove(os.path.join(self.game, ".fridae", "notes", "House rules.md"))
        os.symlink(os.path.join(self.tmp, "kit"), os.path.join(self.game, ".fridae", "notes", "linked"))
        out = self.sort()
        self.assertEqual(out["games"], 0)
        self.assertNotIn("game", out["message"])
        self.assertFalse(os.path.exists(os.path.join(self.game, ".fridae", "notes", "README.txt")))

    def test_one_item_that_cannot_move_is_left_and_the_rest_goes_on(self):
        bad = os.path.join(self.home, "notes", "Grocery list.md")
        real = rbxsort._rename

        def rename(src, dst):
            if src == bad:
                raise PermissionError(13, "Permission denied", src)
            return real(src, dst)
        with mock.patch.object(rbxsort, "_rename", rename):
            out = self.sort()
        self.assertTrue(os.path.isfile(bad), "left where it was")
        self.assertEqual([x["path"] for x in out["left"]], [bad])
        self.assertIn("1 item could not be moved and stayed where it was.", out["message"])
        self.assertTrue(os.path.isfile(os.path.join(self.know, "UI and UX", "Figma layout tips.md")), "the rest moved")
        self.assertEqual(out["notes"], 2)
        self.assertFalse(os.path.exists(os.path.join(self.know, "Other", "Grocery list.md")))
        self.assertEqual(list(rbxsort.state(self.know)["left"]), [bad], "recorded for Settings to list")
        with mock.patch.object(rbxsort, "_rename", rename):
            again = self.sort()  # tried again at the next start; only it is backed up again
        self.assertEqual((again["ran"], again["notes"], [x["path"] for x in again["left"]]), (True, 0, [bad]))
        self.assertEqual(tree(again["backup"]) - {rbxsort.DONE_MARK}, {"notes/Grocery list.md"})
        out = self.sort()  # it can move now
        self.assertEqual((out["ran"], out["notes"], out["left"]), (True, 1, []))
        self.assertTrue(os.path.isfile(os.path.join(self.know, "Other", "Grocery list.md")))
        self.assertEqual(rbxsort.state(self.know)["left"], {})
        self.assertEqual(self.sort(), {"ran": False})

    def test_a_move_cut_short_is_put_back_at_the_next_start(self):
        # the app closed part way: a note moved, a shipped copy half made, a file rewritten; nothing marked done
        src = os.path.join(self.home, "notes", "Figma layout tips.md")
        dst = os.path.join(self.know, "UI and UX", "Figma layout tips.md")
        rules = os.path.join(self.home, "notes", "House rules.md")
        j = rbxsort._Journal.begin(self.appdata, "")
        j.move(src, dst)
        j.write(rules, "half")
        half = os.path.join(self.know, "Roblox", "Glossary.md")
        j.makedirs(os.path.dirname(half))
        j._log({"op": "copy", "dst": half})
        write(rbxsort._part(half), "half a cop")
        j._f.close()
        self.assertFalse(os.path.exists(src))
        out = self.sort()
        self.assertTrue(out["ran"])
        self.assertFalse(os.path.exists(os.path.join(self.appdata, rbxsort.JOURNAL)), "the journal is gone when done")
        self.assertTrue(os.path.isfile(dst))
        self.assertEqual(read(os.path.join(self.know, "House rules.md")), "# House rules\n\n- Be plain.\n- No gradients.\n",
                         "the old file put back first, then moved whole")
        hidden = [p for p in tree(self.know) if os.path.basename(p).startswith(rbxsort.OURS)]
        self.assertEqual(hidden, [], "no half-made copy is left")
        self.assertNotIn("Roblox/Glossary.md", cats.shipped(self.know)["files"])

    def test_moves_to_another_volume_are_copied_checked_then_deleted(self):
        def other_volume(src, dst):
            raise OSError(errno.EXDEV, "Cross-device link", src)
        with mock.patch.object(rbxsort, "_rename", other_volume):
            out = self.sort()
        self.assertEqual((out["skills"], out["notes"], out["games"], out["left"]), (3, 3, 1, []))
        self.assertTrue(os.path.isfile(os.path.join(self.know, "Roblox", "Skills", "roblox-netcode", "SKILL.md")))
        self.assertFalse(os.path.exists(os.path.join(self.home, "skills")))
        self.assertEqual(sorted(os.listdir(os.path.join(self.game, ".fridae", "notes"))), ["README.txt"])
        hidden = [p for p in tree(self.know) | tree(self.home) if rbxsort.OURS in p]
        self.assertEqual(hidden, [])

    def test_a_source_that_cannot_be_taken_away_keeps_it_and_drops_the_copy(self):
        src = os.path.join(self.game, ".fridae", "notes", "Lava stage.md")
        real = os.rename

        def rename(a, b):
            if a == src and os.path.basename(b).startswith(rbxsort.OURS + "gone-"):
                raise PermissionError(13, "Permission denied", a)
            return real(a, b)

        def other_volume(a, b):
            raise OSError(errno.EXDEV, "Cross-device link", a)
        with mock.patch.object(rbxsort, "_rename", other_volume), mock.patch.object(rbxsort.os, "rename", rename):
            out = self.sort()
        self.assertTrue(os.path.isfile(src))
        self.assertFalse(os.path.exists(os.path.join(self.know, "Roblox", "Games", "Obby Rush", "Lava stage.md")))
        self.assertEqual([x["path"] for x in out["left"]], [src])
        self.assertEqual(out["games"], 1, "its House rules moved")

    def test_what_cannot_be_put_back_is_said_and_kept_for_next_time(self):
        with mock.patch.object(rbxsort, "_rewrite_decisions", side_effect=OSError("disk full")), \
                mock.patch.object(rbxsort._Journal, "_undo_one", side_effect=OSError(5, "I/O error")):
            with self.assertRaises(rbxsort.SortError) as said:
                self.sort()
        text = str(said.exception)
        self.assertNotIn("Nothing was moved", text)
        self.assertIn("could not be put back", text)
        self.assertTrue(os.path.isfile(os.path.join(self.appdata, rbxsort.JOURNAL)), "kept: the next start tries again")
        out = self.sort()  # the next start puts it back, then moves
        self.assertTrue(out["ran"])
        self.assertTrue(os.path.isfile(os.path.join(self.know, "UI and UX", "Figma layout tips.md")))
        self.assertFalse(os.path.exists(os.path.join(self.appdata, rbxsort.JOURNAL)))

    def test_a_second_copy_of_the_app_leaves_the_move_alone(self):
        os.makedirs(self.appdata, exist_ok=True)
        with open(os.path.join(self.appdata, rbxsort.APP_LOCK), "a+") as f:
            try:
                import fcntl
                fcntl.flock(f.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            except ImportError:  # Windows: the lock the app takes there
                import msvcrt
                f.seek(0)
                msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
            self.assertEqual(self.sort(), {"ran": False, "busy": True})
        self.assertTrue(os.path.isfile(os.path.join(self.home, "notes", "Grocery list.md")), "nothing moved")
        self.assertTrue(self.sort()["ran"])

    def test_the_library_and_notes_locks_are_held_while_moving(self):
        seen = {}
        real = rbxsort._move_skills

        def look(*a, **k):
            seen["know"] = os.path.isfile(os.path.join(self.know, ".lock"))
            seen["skills"] = os.path.isfile(os.path.join(self.home, "skills", ".lock"))
            seen["notes"] = os.path.isfile(os.path.join(self.home, "notes", ".lock"))
            return real(*a, **k)
        with mock.patch.object(rbxsort, "_move_skills", look):
            self.sort()
        self.assertEqual(seen, {"know": True, "skills": True, "notes": True})
        self.assertFalse(os.path.exists(os.path.join(self.know, ".lock")), "freed after")

    def test_a_writers_fresh_lock_makes_the_move_wait_for_the_next_start(self):
        write(os.path.join(self.home, "notes", ".lock"), "")
        with mock.patch.object(rbxsort, "LOCK_WAIT", 0.1):
            out = self.sort()
        self.assertEqual((out["ran"], out["busy"]), (False, True))
        self.assertFalse(os.path.exists(os.path.join(self.appdata, "backups")), "no backup made")

    def test_a_kill_while_the_original_is_deleted_keeps_every_file(self):
        # the reviewer's p9: after a move to another volume, the app is killed while the original (renamed aside) is
        # half deleted; the next start must keep the whole, checked copy, never the half-deleted original
        import subprocess
        import sys
        repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        folder = os.path.join(self.game, ".fridae", "notes", "Old lessons")
        for i in range(5):
            write(os.path.join(folder, "L%d.md" % i), "lesson %d" % i)
        script = (
            "import errno, os, sys, rbxpaths, rbxsort\n"
            "home, kit, appdata, game = sys.argv[1:5]\n"
            "rbxpaths.HOME_DIR = home; rbxpaths.CONFIG = os.path.join(home, 'config.json'); rbxpaths.KIT = kit\n"
            "real_rename, real_rm = rbxsort._rename, rbxsort._rm\n"
            "def rename(s, d):\n"
            "    if s.startswith(game): raise OSError(errno.EXDEV, 'cross-device')\n"
            "    real_rename(s, d)\n"
            "def rm(p):\n"
            "    if rbxsort.OURS + 'gone-' in p and os.path.isdir(p):\n"
            "        fs = sorted(os.listdir(p)); os.remove(os.path.join(p, fs[0])); os.remove(os.path.join(p, fs[1]))\n"
            "        os._exit(9)\n"
            "    real_rm(p)\n"
            "rbxsort._rename, rbxsort._rm = rename, rm\n"
            "rbxsort.migrate(appdata, kit=kit)\n")
        env = dict(os.environ, PYTHONPATH=os.path.join(repo, "python"), RBXKIT_PROJECT="", RBXKIT_ROBLOX="")
        done = subprocess.run([sys.executable, "-c", script, self.home, self.kit, self.appdata, self.game],
                              cwd=repo, env=env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 9, done.stderr)
        self.assertTrue(os.path.isfile(os.path.join(self.appdata, rbxsort.JOURNAL)), "killed part way")
        out = self.sort()  # the next start
        self.assertTrue(out["ran"])
        lessons = os.path.join(self.know, "Roblox", "Games", "Obby Rush", "Old lessons")
        self.assertEqual(sorted(os.listdir(lessons)), ["L%d.md" % i for i in range(5)], "every file kept")
        self.assertEqual(read(os.path.join(lessons, "L0.md")), "lesson 0")
        self.assertFalse([p for p in tree(self.game) | tree(self.know) if rbxsort.OURS in p], "nothing half-made left")
        self.assertEqual(len(self.backups()), 2, "the cut-short move's backup is kept too")

    def test_what_a_writer_made_at_the_old_place_meanwhile_is_never_deleted(self):
        # killed after the notes moved; before the move is made writers still use the old folders, so one writes a
        # new Grocery list.md (and the same Figma tips again) where the moved ones were. The next start's put-back
        # must keep both copies of what differs, and drop only the moved copy that is the same.
        import subprocess
        import sys
        repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        script = (
            "import os, sys, rbxpaths, rbxsort\n"
            "home, kit, appdata = sys.argv[1:4]\n"
            "rbxpaths.HOME_DIR = home; rbxpaths.CONFIG = os.path.join(home, 'config.json'); rbxpaths.KIT = kit\n"
            "def stop(*a, **k): os._exit(9)\n"
            "rbxsort._move_game = stop\n"
            "rbxsort.migrate(appdata, kit=kit)\n")
        env = dict(os.environ, PYTHONPATH=os.path.join(repo, "python"), RBXKIT_PROJECT="", RBXKIT_ROBLOX="")
        done = subprocess.run([sys.executable, "-c", script, self.home, self.kit, self.appdata],
                              cwd=repo, env=env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 9, done.stderr)
        notes = os.path.join(self.home, "notes")
        self.assertFalse(os.path.lexists(os.path.join(notes, "Grocery list.md")), "it had moved")
        write(os.path.join(notes, "Grocery list.md"), "milk")  # a writer, meanwhile
        write(os.path.join(notes, "Figma layout tips.md"), "Typography and layout in Figma.")  # the same text
        out = self.sort()  # the next start
        self.assertTrue(out["ran"])
        texts = {}
        for rel in tree(self.know):
            if rel.endswith(".md") and "/." not in "/" + rel:
                texts.setdefault(read(os.path.join(self.know, rel)), []).append(rel)
        self.assertIn("eggs", texts, "the moved copy is kept")
        self.assertIn("milk", texts, "and what the writer made")
        self.assertEqual(len(texts["Typography and layout in Figma."]), 1, "the same note is not kept twice")
        kept = [c for c in out["clashes"] if c["kind"] == "put back"]
        self.assertEqual([(c["name"], c["kept_as"]) for c in kept], [("Grocery list.md", "Grocery list 2.md")])
        self.assertFalse(os.path.isfile(os.path.join(self.appdata, rbxsort.JOURNAL)))

    def test_a_put_back_skill_beside_a_new_one_keeps_both(self):
        src = os.path.join(self.tmp, "old", "myskill")
        dst = os.path.join(self.tmp, "new", "myskill")
        skill(dst, "myskill", "The moved one.")
        skill(src, "myskill", "Imported again since.")
        kept = rbxsort._undo_move(src, dst)
        self.assertEqual(kept, os.path.join(self.tmp, "old", "myskill-2"))
        self.assertIn("The moved one.", read(os.path.join(kept, "SKILL.md")))
        self.assertIn("Imported again since.", read(os.path.join(src, "SKILL.md")))
        self.assertFalse(os.path.lexists(dst))
        skill(dst, "myskill", "Imported again since.")  # the same as src: the copy goes
        self.assertIsNone(rbxsort._undo_move(src, dst))
        self.assertFalse(os.path.lexists(dst))

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_a_linked_skill_is_put_back_as_a_link(self):
        ext = os.path.join(self.tmp, "elsewhere", "myskill")
        skill(ext, "myskill", "Roblox remotes.")
        link = os.path.join(self.home, "skills", "myskill")
        os.symlink(os.path.join("..", "..", "..", "elsewhere", "myskill"), link)  # a relative link
        with mock.patch.object(rbxsort, "_rewrite_decisions", side_effect=OSError("disk full")):
            with self.assertRaises(rbxsort.SortError):
                self.sort()
        self.assertTrue(os.path.islink(link))
        self.assertEqual(os.readlink(link), os.path.join("..", "..", "..", "elsewhere", "myskill"), "as it was")
        self.sort()
        moved = os.path.join(self.know, "Roblox", "Skills", "myskill")
        self.assertTrue(os.path.islink(moved))
        self.assertTrue(os.path.isfile(os.path.join(moved, "SKILL.md")), "still leads to the skill")

    def test_finished_moves_old_backups_are_pruned_never_others(self):
        folder = os.path.join(self.appdata, "backups")
        now = time.time()
        for k in range(6):
            p = write(os.path.join(folder, "knowledge-move-2026-01-0%d-000000" % (k + 1), rbxsort.DONE_MARK), "{}")
            os.utime(p, (now - (60 - k) * 86400, now - (60 - k) * 86400))  # all older than 30 days
        write(os.path.join(folder, "knowledge-move-2026-01-01-999999", "notes", "a.md"))  # a failed move's: no mark
        os.utime(os.path.join(folder, "knowledge-move-2026-01-06-000000", rbxsort.DONE_MARK), (now, now))  # recent
        rbxsort.prune_backups(self.appdata, now)
        self.assertEqual(sorted(os.listdir(folder)), ["knowledge-move-2026-01-01-999999", "knowledge-move-2026-01-04-000000",
                                                      "knowledge-move-2026-01-05-000000", "knowledge-move-2026-01-06-000000"])

    def test_a_lock_whose_process_stopped_is_taken_at_once(self):
        import subprocess
        import sys
        p = subprocess.Popen([sys.executable, "-c", "pass"])
        p.wait()
        write(os.path.join(self.home, "notes", ".lock"), "%d deadbeef\n" % p.pid)  # fresh, but its process is gone
        with mock.patch.object(rbxsort, "LOCK_WAIT", 0.1):
            self.assertTrue(self.sort()["ran"])

    def test_a_running_writers_lock_is_never_taken_however_old(self):
        text = rbxpaths._lock_text(os.getppid(), "sometoken") + "\n"  # with its boot and its start time
        lock = write(os.path.join(self.home, "notes", ".lock"), text)
        os.utime(lock, (1, 1))  # the computer slept: old, but its own process still runs
        with mock.patch.object(rbxsort, "LOCK_WAIT", 0.1):
            out = self.sort()
        self.assertEqual((out["ran"], out["busy"]), (False, True))
        self.assertEqual(read(lock), text, "theirs, untouched")

    def test_a_lock_whose_pid_was_reused_is_taken(self):
        # the reviewer's p10: the computer stopped while a lock was held; its pid now belongs to an unrelated process
        import subprocess
        live = subprocess.Popen(["sleep", "30"])
        self.addCleanup(live.wait)
        self.addCleanup(live.kill)
        path = os.path.join(self.tmp, "p10.lock")
        write(path, "%d deadbeef\n" % live.pid)  # an older lock: no boot or start time in it
        os.utime(path, (0, 0))  # never touched since
        self.assertTrue(rbxpaths.lock_is_stale(path, 10), "not refreshed for 5 minutes")
        mine = rbxpaths.wait_lock(path, 1, 10, RuntimeError("busy"))
        self.assertEqual(read(path).strip(), mine)
        write(path, "%d deadbeef\n" % live.pid)  # the same, freshly touched: its holder may still be there
        self.assertFalse(rbxpaths.lock_is_stale(path, 10))

    def test_a_lock_from_before_a_restart_or_another_process_is_taken_at_once(self):
        import subprocess
        live = subprocess.Popen(["sleep", "30"])
        self.addCleanup(live.wait)
        self.addCleanup(live.kill)
        path = os.path.join(self.tmp, "reused.lock")
        boot = rbxpaths.boot_time()
        start = rbxpaths.proc_start(live.pid)
        self.assertIsNotNone(boot)
        self.assertIsNotNone(start)
        write(path, "%d tok boot=%d start=%s\n" % (live.pid, boot - 86400, start))  # fresh, but from the last boot
        self.assertTrue(rbxpaths.lock_is_stale(path, 10))
        write(path, "%d tok boot=%d start=1.000001\n" % (live.pid, boot))  # this boot, another process's start
        self.assertTrue(rbxpaths.lock_is_stale(path, 10))
        write(path, "%d tok boot=%d start=%s\n" % (live.pid, boot, start))  # its very own process
        os.utime(path, (1, 1))
        self.assertFalse(rbxpaths.lock_is_stale(path, 10), "however old")
        info = rbxpaths.lock_info(path)
        self.assertEqual((info["pid"], info["boot"], info["start"]), (live.pid, boot, start))

    def test_the_moves_locks_name_it_and_are_freed_only_while_ours(self):
        seen = {}
        real = rbxsort._move_notes

        def look(*a, **k):
            path = os.path.join(self.know, ".lock")
            seen["text"] = read(path)
            write(path, "999999 someone-else\n")  # taken over meanwhile (it should never be)
            return real(*a, **k)
        with mock.patch.object(rbxsort, "_move_notes", look):
            self.sort()
        pid, token = seen["text"].split()[:2]
        self.assertEqual(int(pid), os.getpid())
        self.assertTrue(token)
        self.assertEqual(rbxpaths.lock_info(os.path.join(self.know, ".lock"))["pid"], 999999)
        self.assertIn("start=%s" % rbxpaths.proc_start(os.getpid()), seen["text"])
        self.assertEqual(read(os.path.join(self.know, ".lock")), "999999 someone-else\n", "not ours: left alone")

    def test_a_games_notes_stay_in_the_project_until_the_move(self):
        import rbxnotes
        self.assertEqual(rbxnotes.game_notes(self.game), os.path.join(self.game, ".fridae", "notes"))
        self.sort()
        self.assertEqual(rbxnotes.game_notes(self.game), os.path.join(self.know, "Roblox", "Games", "Obby Rush"))
        self.assertEqual(rbxnotes.game_notes(self.site), os.path.join(self.site, ".fridae", "notes"))

    def test_house_rules_keep_all_their_text(self):
        write(os.path.join(self.know, "House rules.md"), "# House rules\n\n- Be plain.\n")
        write(os.path.join(self.home, "notes", "House rules.md"),
              "# House rules\n\nWe build for kids.\n\n## Colour\n\n- Be plain.\n- No gradients.\n  Keep it calm.\n")
        self.sort()
        self.assertEqual(read(os.path.join(self.know, "House rules.md")),
                         "# House rules\n\n- Be plain.\n\n## From the old notes folder\n\nWe build for kids.\n\n"
                         "## Colour\n\n- No gradients.\n  Keep it calm.\n")

    def test_the_old_folders_are_read_until_the_move(self):
        import rbxnotes
        import rbxskills
        self.assertEqual(rbxskills.user_dir(), os.path.join(self.home, "skills"))
        self.assertEqual(rbxnotes.home_notes(), os.path.join(self.home, "notes"))
        self.assertIn("roblox-netcode", {os.path.basename(d) for d in rbxskills.user_skill_dirs()})
        self.sort()
        self.assertEqual(rbxskills.user_dir(), self.know)
        self.assertEqual(rbxnotes.home_notes(), self.know)
        self.assertIn("roblox-netcode", {os.path.basename(d) for d in rbxskills.user_skill_dirs()})


if __name__ == "__main__":
    unittest.main()
