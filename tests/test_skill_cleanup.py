"""Skill cleanup's moves (docs/superpowers/specs/2026-12-02-learning-loop-design.md section 10): `rbx learn archive`
puts a skill an AI made away in its category's Skills/.archive folder and `rbx learn restore` brings it back, each a
line in the change history by "cleanup" (or the user, from Settings), and undo puts the folder back. Nothing is ever
deleted.

Every test points HOME_DIR and the Knowledge folder at a temporary folder: the real home folder is never touched.
"""
import argparse
import contextlib
import io
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxpaths


class SkillCleanupTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="skill cleanup é ")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "home é")
        self.knowledge = os.path.join(self.home, "Knowledge")
        for p in (mock.patch.object(rbxpaths, "HOME_DIR", self.home),
                  mock.patch.object(rbxpaths, "KNOWLEDGE_DIR", self.knowledge)):
            p.start()
            self.addCleanup(p.stop)
        import rbxlearn
        self.learn = rbxlearn
        self.skill = os.path.join(self.knowledge, "UI and UX", "Skills", "menu-fades")
        os.makedirs(os.path.join(self.skill, "references"))
        with open(os.path.join(self.skill, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: menu-fades\ndescription: Fades.\n---\n\nFade over 0.2 s.\n")
        with open(os.path.join(self.skill, "references", "more.md"), "w", encoding="utf-8") as f:
            f.write("More.\n")

    def cli(self, *args):
        p = argparse.ArgumentParser()
        self.learn.register(p.add_subparsers(dest="cmd"))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            a = p.parse_args(["learn"] + list(args) + ["--json"])
            a.fn(a)
        return json.loads(out.getvalue())

    def test_archive_then_restore_moves_the_whole_folder_and_records_both(self):
        away = os.path.join(self.knowledge, "UI and UX", "Skills", ".archive", "menu-fades")
        out = self.cli("archive", self.skill, "--why", "Cleaned up: 1 skill archived")
        self.assertTrue(out["ok"], out)
        self.assertEqual(out["path"], away)
        self.assertFalse(os.path.exists(self.skill))
        self.assertTrue(os.path.isfile(os.path.join(away, "references", "more.md")))
        top = self.learn.history()[0]
        self.assertEqual((top["kind"], top["action"], top["by"], top["why"]),
                         ("skill", "archive", "cleanup", "Cleaned up: 1 skill archived"))
        out = self.cli("restore", away, "--by", "user")
        self.assertTrue(out["ok"], out)
        self.assertEqual(out["path"], self.skill)
        self.assertTrue(os.path.isfile(os.path.join(self.skill, "references", "more.md")))
        top = self.learn.history()[0]
        self.assertEqual((top["action"], top["by"]), ("restore", "user"))

    def test_undo_of_an_archive_puts_the_folder_back(self):
        out = self.learn.archive_skill(self.skill)
        res = self.learn.undo(out["id"])
        self.assertTrue(res["ok"], res)
        self.assertTrue(os.path.isfile(os.path.join(self.skill, "references", "more.md")))
        self.assertFalse(os.path.exists(out["path"]))
        self.assertEqual(self.learn.history()[0]["action"], "undo")

    def test_only_skill_folders_in_knowledge_move(self):
        out = self.cli("archive", self.tmp)
        self.assertFalse(out["ok"])
        out = self.cli("restore", self.skill)
        self.assertFalse(out["ok"], "not archived")
        self.assertTrue(os.path.isdir(self.skill))


if __name__ == "__main__":
    unittest.main()
