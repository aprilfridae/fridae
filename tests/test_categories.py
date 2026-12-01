"""Knowledge's category folders (rbxcategories.py): agents name a category for what they save, and every writer
checks it the same way (an existing one reused, a near-duplicate mapped onto it, a new one made, a vague one refused
and the chooser used instead); a Roblox game's notes get a folder of their own under Roblox/Games, linked to the
project's path. Built on temporary folders: the real home folder is never touched."""
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxcategories as cats
import rbxpaths


class CategoryCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="categories é ")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "home")
        self.know = os.path.join(self.home, "Knowledge")
        os.makedirs(self.know)
        for p in (mock.patch.object(rbxpaths, "HOME_DIR", self.home),
                  mock.patch.object(rbxpaths, "CONFIG", os.path.join(self.home, "config.json")),
                  mock.patch.object(rbxpaths, "WORK", os.path.join(self.tmp, "work")),
                  mock.patch.dict(os.environ, {"RBXKIT_PROJECT": "", "RBXKIT_ROBLOX": "", "RBXKIT_AGENT_ROLE": "",
                                               "RBXKIT_AGENT_NAME": "UI expert", "FRIDAE_RAG_FILE": ""})):
            p.start()
            self.addCleanup(p.stop)

    def config(self, projects):
        with open(rbxpaths.CONFIG, "w", encoding="utf-8") as f:
            json.dump({"projects": projects}, f)


class ResolveTests(CategoryCase):
    def test_an_existing_category_is_reused(self):
        self.assertEqual(cats.resolve("Roblox"), ("Roblox", False))
        self.assertEqual(cats.resolve("  roblox "), ("Roblox", False), "any case and spacing")
        os.makedirs(os.path.join(self.know, "Game Audio"))
        self.assertEqual(cats.resolve("game audio"), ("Game Audio", False), "a folder the user made is one too")

    def test_a_near_duplicate_maps_onto_the_existing_one(self):
        for given in ("UI & UX", "UX and UI", "ui and ux", "Document", "Coding workflows", "Codng workflow",
                      "cloud gpu", "Arts and asset"):
            got, made = cats.resolve(given)
            self.assertFalse(made, given)
            self.assertIn(got, ("UI and UX", "Documents", "Coding workflow", "Cloud GPUs", "Art and assets"), given)
        self.assertEqual(cats.resolve("Asset and art")[0], "Art and assets", "order and plurals")

    def test_a_new_category_is_made_tidy(self):
        filed = cats.file_into("game audio", name="footsteps", kind="note")
        self.assertEqual((filed["category"], filed["made"], filed["why"]), ("Game audio", True, ""))
        self.assertTrue(os.path.isdir(os.path.join(self.know, "Game audio")))
        # the next writer that names it (any case, plural) is filed in the same folder
        again = cats.file_into("Game Audios", name="music", kind="note")
        self.assertEqual((again["category"], again["made"]), ("Game audio", False))
        self.assertIn("Game audio", cats.existing())

    def test_vague_or_long_names_are_refused_and_the_chooser_files_it(self):
        for vague in ("Other", "Misc", "Notes", "Stuff", "General", "misc stuff", "Skills"):
            with self.assertRaises(cats.CategoryError, msg=vague):
                cats.resolve(vague)
        with self.assertRaises(cats.CategoryError):
            cats.resolve("a very long category name here")
        with self.assertRaises(cats.CategoryError):
            cats.resolve(" ../ ")
        filed = cats.file_into("Misc", name="docx", text="Make Word documents.", kind="skill")
        self.assertEqual(filed["category"], "Documents")
        self.assertIn("too vague", filed["why"])
        self.assertEqual(filed["folder"], os.path.join(self.know, "Documents", "Skills"))
        nothing = cats.file_into("", name="zz", text="qq")
        self.assertEqual(nothing["category"], cats.OTHER, "Other only as the last resort")
        self.assertFalse(os.path.isdir(os.path.join(self.know, "Misc")), "no vague folder is ever made")

    def test_the_chooser_reads_the_table_then_the_keywords(self):
        self.assertEqual(cats.choose("roblox-datastores"), "Roblox")
        self.assertEqual(cats.choose("runpod-pods"), "Cloud GPUs")
        self.assertEqual(cats.choose("plugin:frontend-design"), "UI and UX", "a plugin's skill by its own name")
        self.assertEqual(cats.choose("lava-obby", "Build an obby stage in Roblox Studio."), "Roblox")
        self.assertEqual(cats.choose("persona-maker", "Build user personas from interviews."), "Product and UX research")
        self.assertEqual(cats.choose("xyz", "nothing to go on"), cats.OTHER)

    def test_category_names_are_safe_on_windows(self):
        self.assertEqual(cats.safe_name('Ga:me "Audio"?'), "Ga me Audio")
        self.assertEqual(cats.safe_name("CON"), "Folder CON")
        self.assertEqual(cats.resolve("A/B")[0], "A B")


class SkillFilingTests(CategoryCase):
    def setUp(self):
        super().setUp()
        import rbxskills
        self.skills = rbxskills
        for p in (mock.patch.object(rbxskills, "maybe_import", lambda: None),):
            p.start()
            self.addCleanup(p.stop)

    def test_a_saved_skill_lands_in_its_categorys_skills_folder(self):
        out = self.skills.save_skill("GPU Batch Jobs", "Run batch jobs on rented GPUs.", "1. Pick a pod.", category="cloud gpu")
        self.assertEqual((out["name"], out["category"], out["made"]), ("gpu-batch-jobs", "Cloud GPUs", False))
        self.assertEqual(out["path"], os.path.join(self.know, "Cloud GPUs", "Skills", "gpu-batch-jobs", "SKILL.md"))
        new = self.skills.save_skill("chord-charts", "Write chord charts for songs.", "Use Nashville numbers.",
                                     category="Music theory")
        self.assertEqual((new["category"], new["made"]), ("Music theory", True))
        self.assertTrue(os.path.isfile(os.path.join(self.know, "Music theory", "Skills", "chord-charts", "SKILL.md")))
        lib = {s["id"]: s for s in self.skills.library()}
        self.assertEqual((lib["chord-charts"]["origin"], lib["chord-charts"]["category"]), ("user", "Music theory"))
        with self.assertRaises(ValueError):
            self.skills.save_skill("chord-charts", "Again.", "x", category="Music theory")
        vague = self.skills.save_skill("word-reports", "Make reports as docx files.", "Use docx.", category="Stuff")
        self.assertEqual(vague["category"], "Documents")
        self.assertIn("too vague", vague["why"])

    def test_the_instructions_list_the_categories_there_are(self):
        os.makedirs(os.path.join(self.know, "Music theory", "Skills"))
        line = self.skills.categories_line()
        self.assertIn("Roblox, UI and UX", line)
        self.assertIn("Music theory", line, "a category made since is listed")
        self.assertNotIn("Other", line)

    def test_the_tools_take_a_category(self):
        import rbxkit_mcp
        res = rbxkit_mcp.t_skill({"action": "save", "name": "menu-springs", "description": "Spring-based menu motion.",
                                  "text": "Use a spring with damping 0.8.", "category": "UX & UI"})
        self.assertFalse(res.get("isError"), res)
        self.assertTrue(os.path.isfile(os.path.join(self.know, "UI and UX", "Skills", "menu-springs", "SKILL.md")))
        res = rbxkit_mcp.t_vault({"action": "note", "text": "Footsteps are quieter on grass.", "title": "Footsteps",
                                  "category": "Game audio"})
        text = res["content"][0]["text"]
        self.assertIn("Game audio", text)
        self.assertIn("new category", text)
        self.assertTrue(os.path.isfile(os.path.join(self.know, "Game audio", "Footsteps.md")))
        self.assertIn("Game audio", rbxkit_mcp._category_hint(), "the next chat's tool text lists it")


class GameFolderTests(CategoryCase):
    def test_a_game_gets_a_safe_folder_and_keeps_it_when_renamed(self):
        a, b = os.path.join(self.tmp, "obby-one"), os.path.join(self.tmp, "obby-two")
        self.config([{"path": a, "name": "Obby: Rush", "kind": "game"}, {"path": b, "name": "Obby: Rush", "kind": "game"}])
        self.assertEqual(cats.game_folder(a), "Obby Rush")
        self.assertEqual(cats.game_folder(b), "Obby Rush (obby-two)", "two games of one name")
        self.config([{"path": a, "name": "Castle Clash", "kind": "game"}])
        self.assertEqual(cats.game_folder(a), "Obby Rush", "renamed in the list: the folder stays")
        self.assertEqual(cats.game_dir(a), os.path.join(self.know, "Roblox", "Games", "Obby Rush"))

    def test_windows_paths_key_the_same_game(self):
        self.assertEqual(cats.path_key("C:\\Games\\Obby\\"), "c:\\games\\obby")
        self.assertEqual(cats.path_key("c:/games/obby"), cats.path_key("C:\\Games\\Obby"))
        self.assertEqual(cats.game_folder("C:\\Games\\Tower", "Tower: Defense"), "Tower Defense")
        self.assertEqual(cats.game_folder("c:/games/tower", "Something else"), "Tower Defense")
        with open(os.path.join(self.know, cats.STATE, cats.GAMES_FILE), encoding="utf-8") as f:
            self.assertEqual(json.load(f)["c:\\games\\tower"], "Tower Defense")
        # a vault path with backslashes is a game's or a skill's the same as with slashes
        self.assertTrue(cats.is_game_path("Roblox\\Games\\Tower Defense\\Lesson.md"))
        self.assertEqual(cats.skill_unit("UI and UX\\Skills\\unslop\\SKILL.md"), ("UI and UX/Skills/unslop", "unslop"))

    def test_roblox_projects_by_kind_then_by_their_folder(self):
        rojo, site, said = (os.path.join(self.tmp, n) for n in ("rojo", "site", "said"))
        for d in (rojo, site, said):
            os.makedirs(d)
        with open(os.path.join(rojo, "default.project.json"), "w") as f:
            f.write("{}")
        self.config([{"path": said, "kind": "roblox"}, {"path": site, "kind": "plain"}])
        self.assertTrue(cats.is_roblox(rojo), "a Rojo project not on the list")
        self.assertTrue(cats.is_roblox(said), "the kind the user set")
        self.assertFalse(cats.is_roblox(site))
        os.makedirs(os.path.join(site, "src", "a", "b"))
        open(os.path.join(site, "src", "a", "b", "x.luau"), "w").close()
        self.assertFalse(cats.is_roblox(site), "the user's kind wins over the folder")


class GameNotesTests(CategoryCase):
    """A Roblox game's lessons go to Knowledge/Roblox/Games/<Game>/, seen only by that game's chats."""

    def setUp(self):
        super().setUp()
        import rbxnotes
        import rbxvault
        self.notes, self.vault = rbxnotes, rbxvault
        # The one-time move has been made (before it, a game's notes stay in its project).
        os.makedirs(os.path.join(self.know, ".fridae-vault"))
        with open(os.path.join(self.know, ".fridae-vault", "sorted.json"), "w", encoding="utf-8") as f:
            f.write("{}")
        self.obby, self.castle, self.site = (os.path.join(self.tmp, n) for n in ("Obby Rush", "Castle", "Shop site"))
        for d in (self.obby, self.castle, self.site):
            os.makedirs(os.path.join(d, ".fridae"))
        self.config([{"path": self.obby, "name": "Obby Rush", "kind": "game"},
                     {"path": self.castle, "name": "Castle", "kind": "game"},
                     {"path": self.site, "name": "Shop site", "kind": "plain"}])

    def run_in(self, project, action, **a):
        with mock.patch.dict(os.environ, {"RBXKIT_PROJECT": project}):
            return self.vault.run(action, dict(a, action=action))

    def test_a_game_lesson_lands_in_its_folder_and_only_its_chats_see_it(self):
        self.run_in(self.obby, "note", text="Lava rises every 45 seconds in the boss arena.", title="Boss lava")
        folder = os.path.join(self.know, "Roblox", "Games", "Obby Rush")
        self.assertTrue(os.path.isfile(os.path.join(folder, "Boss lava.md")))
        self.assertFalse(os.path.exists(os.path.join(self.obby, ".fridae", "notes")), "not in the game's folder")
        self.assertIn("[game] Boss lava", self.run_in(self.obby, "search", query="boss arena lava rises", shelf="game"))
        other = self.run_in(self.castle, "search", query="boss arena lava rises", k=8)
        self.assertNotIn("Boss lava", other, "another game's chat never sees it")
        with mock.patch.dict(os.environ, {"RBXKIT_PROJECT": ""}):
            self.assertNotIn("Boss lava", self.vault.run("search", {"action": "search", "query": "boss arena lava rises",
                                                                    "shelf": "yours"}))

    def test_house_rules_are_the_games_own(self):
        self.run_in(self.obby, "note", text="Checkpoints glow green.", rule=True, scope="game")
        rules = os.path.join(self.know, "Roblox", "Games", "Obby Rush", "House rules.md")
        self.assertIn("Checkpoints glow green.", open(rules, encoding="utf-8").read())
        self.assertIn("Checkpoints", self.run_in(self.obby, "search", query="checkpoints glow", shelf="game"))
        self.assertNotIn("Checkpoints glow", self.run_in(self.castle, "search", query="checkpoints glow", k=8))
        self.assertFalse(os.path.exists(os.path.join(self.know, "House rules.md")), "not every game's")

    def test_other_projects_keep_their_own_notes_folder(self):
        self.run_in(self.site, "note", text="The checkout button is teal.", title="Checkout colour", scope="game")
        self.assertTrue(os.path.isfile(os.path.join(self.site, ".fridae", "notes", "Checkout colour.md")))
        self.assertFalse(os.path.isdir(os.path.join(self.know, "Roblox", "Games")))

    def test_a_renamed_game_keeps_its_folder(self):
        self.run_in(self.obby, "note", text="Stage 3 is too hard on phones.", title="Stage 3")
        self.config([{"path": self.obby, "name": "Obby Rush 2", "kind": "game"}])
        self.run_in(self.obby, "note", text="Stage 4 needs a checkpoint.", title="Stage 4")
        games = os.path.join(self.know, "Roblox", "Games")
        self.assertEqual(os.listdir(games), ["Obby Rush"])
        self.assertEqual(sorted(os.listdir(os.path.join(games, "Obby Rush"))), ["Stage 3.md", "Stage 4.md"])

    def test_a_note_for_everything_is_filed_in_its_category_and_section(self):
        os.makedirs(os.path.join(self.know, "Roblox", "04 Data and Persistence"))
        out = self.run_in("", "note", text="Retry DataStore saves with backoff.", title="Player data retries",
                          category="roblox")
        path = os.path.join(self.know, "Roblox", "04 Data and Persistence", "Player data retries.md")
        self.assertTrue(os.path.isfile(path), out)
        self.assertIn("Roblox › 04 Data and Persistence", out)


class SafeNameParityTests(unittest.TestCase):
    """The same cases as categories.rs safe_names_match_the_python_side: both sides name a game's folder alike, and a
    name starting with _ (hidden everywhere: the walkers skip _tools/ and _data/) is never made."""

    def test_both_sides_agree(self):
        for given, want in [("_tools", "tools"), ("__._Hidden", "Hidden"), ("._ x _", "x _"),
                            ("\U0001F468‍\U0001F469‍\U0001F467 Obby", "\U0001F468‍\U0001F469‍\U0001F467 Obby"),
                            ("Ob​by", "Ob by"), ("‮Evil", "Evil"), ("Tab\there", "Tab here"),
                            ("Obby. . ", "Obby"), ("　_Wide", "Wide")]:
            self.assertEqual(cats.safe_name(given), want, repr(given))

    def test_an_underscore_category_is_never_hidden(self):
        root = tempfile.mkdtemp(prefix="cats _ ")
        self.addCleanup(shutil.rmtree, root, True)
        self.assertEqual(cats.resolve("_tools", root=root), ("Tools", True))
        with self.assertRaises(cats.CategoryError):
            cats.resolve("__", root=root)

    def test_a_game_with_a_joined_emoji_keeps_its_folder(self):
        root = tempfile.mkdtemp(prefix="cats emoji ")
        self.addCleanup(shutil.rmtree, root, True)
        name = "\U0001F468‍\U0001F469‍\U0001F467 Obby"
        self.assertEqual(cats.game_folder("/p/family", name, root=root), name)
        self.assertEqual(cats.game_folder("/p/family", "renamed", root=root), name, "the linked folder is kept")


if __name__ == "__main__":
    unittest.main()
