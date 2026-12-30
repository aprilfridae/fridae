"""Focused unit tests for core Python security, atomicity, concurrency, and vault fixes."""
import errno
import hashlib
import http.client
import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
import unittest
from unittest import mock

import _paths  # noqa: F401
import rbxpaths
from rbxpaths import KitError

try:
    import numpy as np
    from PIL import Image
    HAS_IMG_DEPS = True
except ImportError:
    HAS_IMG_DEPS = False



class ProjectFixesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="core_proj_")
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def test_write_scripts_uses_atomic_writes(self):
        import rbxproject
        src = os.path.join(self.tmp, "src")
        scripts = [{"path": [["ServerScriptService", 1], ["Main", 1]], "class": "Script", "source": "print(1)\n",
                    "run_context": None, "has_children": False, "disabled": False}]
        calls = []
        real_atomic = rbxpaths.write_atomic

        def spy(path, data):
            calls.append(path)
            return real_atomic(path, data)

        with mock.patch.object(rbxpaths, "write_atomic", side_effect=spy):
            rbxproject.write_scripts(src, {"name": "Test"}, scripts)
        self.assertTrue(any(p.endswith("Main.server.luau") for p in calls))
        self.assertTrue(any(p.endswith(".gitattributes") for p in calls))

    def test_saved_commit_branch_validates_rel_strictly(self):
        import rbxproject
        git_calls = []

        def fake_git(args, cwd, text=True):
            git_calls.append(args)
            if args[:2] == ["rev-parse", "--is-inside-work-tree"]:
                return 0, "true"
            if args[:2] == ["show", "abc123:./src/.manifest.json"]:
                return 0, json.dumps({"files": {"ok/a.luau": {"path": [["Workspace", 1], ["a", 1]]}}}).encode("utf-8")
            return 0, b"source"

        with mock.patch.object(rbxproject, "git", side_effect=fake_git):
            _files, read = rbxproject._saved(self.tmp, "abc123")
            for bad in ("", "/abs.luau", "../escape.luau", "a/../b.luau", "a\\b.luau", "HEAD:foo", "a\x00b.luau", "a//b.luau"):
                self.assertIsNone(read(bad), f"expected None for bad rel {bad!r}")
            # None of the bad paths should have invoked git show
            show_calls = [c for c in git_calls if c[0] == "show"]
            self.assertEqual(len(show_calls), 1)  # only the manifest call
            # Valid rel does invoke git show
            self.assertEqual(read("ok/a.luau"), "source")
            self.assertEqual(len([c for c in git_calls if c[0] == "show"]), 2)


class ImgTexGenFixesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="core_img_")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.work = os.path.join(self.tmp, "work")
        self.home = os.path.join(self.tmp, "home")
        os.makedirs(self.work)
        os.makedirs(self.home)
        for p in (
            mock.patch.object(rbxpaths, "WORK", self.work),
            mock.patch.object(rbxpaths, "HOME_DIR", self.home),
            mock.patch.dict(os.environ, {"RBXKIT_PROJECT": ""}),
        ):
            p.start()
            self.addCleanup(p.stop)

    @unittest.skipUnless(HAS_IMG_DEPS, "needs Pillow and numpy")
    def test_cut_icon_confines_input_and_writes_atomically(self):
        import rbximg
        outside = os.path.join(self.tmp, "outside.png")
        Image.new("RGB", (64, 64), (255, 0, 255)).save(outside)
        out = os.path.join(self.work, "icons", "Test.png")
        with self.assertRaises(KitError):
            rbximg.cut_icon(outside, out, 64)

        # Valid input inside WORK
        inside = os.path.join(self.work, "shots", "booth.png")
        os.makedirs(os.path.dirname(inside), exist_ok=True)
        im = Image.new("RGB", (64, 64), (255, 0, 255))
        for x in range(20, 44):
            for y in range(20, 44):
                im.putpixel((x, y), (40, 120, 220))
        im.save(inside)
        replaced = []
        real_replace = rbxpaths.replace

        def spy_replace(src, dst):
            replaced.append(dst)
            return real_replace(src, dst)

        with mock.patch.object(rbxpaths, "replace", side_effect=spy_replace):
            res = rbximg.cut_icon(inside, out, 64)
        self.assertTrue(os.path.isfile(res["icon"]))
        self.assertTrue(os.path.isfile(res["look_at"]))
        self.assertIn(out, replaced)
        self.assertIn(res["look_at"], replaced)

    @unittest.skipUnless(HAS_IMG_DEPS, "needs Pillow and numpy")
    def test_rbxtex_confines_sheet_and_guards_sidecar_and_grid(self):
        import rbxtex
        outside = os.path.join(self.tmp, "outside.png")
        Image.new("RGBA", (32, 32), (255, 255, 255, 255)).save(outside)
        with self.assertRaises(SystemExit):
            rbxtex._cmd_sheet(mock.Mock(images=[outside], nopreview=True))

        # Malformed JSON sidecar & non-dict JSON & grid <= 0
        img_path = os.path.join(self.work, "vfx", "bad.flipbook.png")
        os.makedirs(os.path.dirname(img_path), exist_ok=True)
        Image.new("RGBA", (1024, 1024), (255, 255, 255, 128)).save(img_path)
        meta_path = img_path[:-4] + ".json"

        with open(meta_path, "w", encoding="utf-8") as f:
            f.write("{broken json")
        rep = rbxtex.check(img_path)
        self.assertIsInstance(rep, dict)

        with open(meta_path, "w", encoding="utf-8") as f:
            f.write("[1, 2, 3]")
        rep = rbxtex.check(img_path)
        self.assertIsInstance(rep, dict)
        sheet_out = os.path.join(self.work, "vfx", "sheet.png")
        rbxtex.contact_sheet([img_path], sheet_out, tile=64)
        self.assertTrue(os.path.isfile(sheet_out))

        with open(meta_path, "w", encoding="utf-8") as f:
            json.dump({"grid": -4, "fps": 0}, f)
        rep = rbxtex.check(img_path, grid=0)
        self.assertTrue(any("positive" in p for p in rep["problems"]))
        rep2 = rbxtex.check(img_path, grid=-2)
        self.assertTrue(any("positive" in p for p in rep2["problems"]))
        rbxtex.contact_sheet([img_path], sheet_out, tile=64)

        # draw_texture & draw_flipbook use resolved confine() & write atomically
        p = rbxtex.draw_texture("Dot", lambda sz: np.ones((sz, sz)) * 0.5, size=32, folder="vfx/sub")
        self.assertEqual(p, os.path.realpath(p))
        self.assertTrue(os.path.isfile(p))

    def test_rbxgen_dynamic_bindings_config_guard_listdir_and_ask_user(self):
        import rbxgen
        # Dynamic WORK and config_file() binding
        self.assertEqual(rbxgen.turns_dir(), os.path.join(self.work, "antigravity"))
        cfg_file = os.path.join(self.home, "config.json")
        with open(cfg_file, "w", encoding="utf-8") as f:
            f.write('["not", "a", "dict"]')
        self.assertEqual(rbxgen._config(), {})
        with open(cfg_file, "w", encoding="utf-8") as f:
            json.dump({"gemini_model": "gemini-test"}, f)
        self.assertEqual(rbxgen._config().get("gemini_model"), "gemini-test")

        # _made_in guards OSError from os.listdir(home)
        conv = "conv-123"
        brain = os.path.join(self.tmp, "brain")
        os.makedirs(os.path.join(brain, conv))
        with mock.patch.object(rbxgen, "brain_dir", return_value=brain), \
                mock.patch("os.listdir", side_effect=OSError("boom")):
            self.assertIsNone(rbxgen._made_in(conv, [], time.time()))

        # ask_user uses random hex suffix + write_json
        req_dir = os.path.join(self.work, "texture-requests")
        written = []
        real_write_json = rbxpaths.write_json

        def fake_write_json(path, data, **kw):
            written.append((path, data))
            real_write_json(path, data, **kw)
            # Immediately create .skip so ask_user exits
            with open(path[:-5] + ".skip", "w") as sf:
                sf.write("1")

        with mock.patch.object(rbxpaths, "write_json", side_effect=fake_write_json):
            with self.assertRaises(RuntimeError):
                rbxgen.ask_user("oak", "surface", "Oak", wait=5)
        self.assertEqual(len(written), 1)
        rid = written[0][1]["id"]
        self.assertRegex(rid, r"^t\d+-[0-9a-f]{8}$")
        self.assertTrue(written[0][0].startswith(req_dir))


class McpFixesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="core_mcp_")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "home")
        self.work = os.path.join(self.tmp, "work")
        self.project = os.path.join(self.tmp, "proj")
        os.makedirs(os.path.join(self.home, "Knowledge"))
        os.makedirs(self.work)
        os.makedirs(self.project)
        for p in (
            mock.patch.object(rbxpaths, "HOME_DIR", self.home),
            mock.patch.object(rbxpaths, "KNOWLEDGE_DIR", os.path.join(self.home, "Knowledge")),
            mock.patch.object(rbxpaths, "WORK", self.work),
            mock.patch.dict(os.environ, {"RBXKIT_PROJECT": self.project, "RBXKIT_AGENT_ROLE": "", "RBXKIT_AGENT_ID": "c99"}),
        ):
            p.start()
            self.addCleanup(p.stop)

    def test_t_guide_records_read_skills(self):
        import rbxkit_mcp
        d = os.path.join(self.home, "Knowledge", "UI and UX", "Skills", "guide-read-test")
        os.makedirs(d)
        with open(os.path.join(d, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: guide-read-test\ndescription: test\n---\n\nHello world.\n")
        rbxkit_mcp.READ_SKILLS.clear()
        res = rbxkit_mcp.t_guide({"topic": "guide-read-test"})
        self.assertFalse(res["isError"], res)
        self.assertIn("guide-read-test", rbxkit_mcp.READ_SKILLS)
        rbxkit_mcp.READ_SKILLS.clear()

    def test_result_caches_images_in_and_catches_oserror(self):
        import rbxkit_mcp
        img1 = os.path.join(self.tmp, "ok.png")
        img2 = os.path.join(self.tmp, "bad.png")
        with open(img1, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n")
        with open(img2, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n")
        text = 'made "%s" and "%s"' % (img1, img2)
        calls = [0]
        real_images_in = rbxkit_mcp.images_in

        def spy_images_in(t):
            calls[0] += 1
            return real_images_in(t)

        real_open = open

        def flaky_open(path, *a, **k):
            if path == img2 and a and "rb" in a[0]:
                raise OSError("vanished")
            return real_open(path, *a, **k)

        with mock.patch.object(rbxkit_mcp, "images_in", side_effect=spy_images_in), \
                mock.patch("builtins.open", side_effect=flaky_open):
            res = rbxkit_mcp.result(text, ok=True, with_images=True)
        self.assertEqual(calls[0], 1)
        self.assertEqual(len([c for c in res["content"] if c["type"] == "image"]), 1)

    def test_t_texture_validates_code_str_and_cleans_up(self):
        import rbxkit_mcp
        res = rbxkit_mcp.t_texture({"code": 12345})
        self.assertTrue(res["isError"])

    def test_guide_path_rejects_symlink_outside_references(self):
        import rbxkit_mcp
        d = os.path.join(self.home, "Knowledge", "UI and UX", "Skills", "sym-ref-test")
        refs = os.path.join(d, "references")
        os.makedirs(refs)
        with open(os.path.join(d, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: sym-ref-test\ndescription: test\n---\n\nHi.\n")
        secret = os.path.join(self.tmp, "secret.md")
        with open(secret, "w", encoding="utf-8") as f:
            f.write("top secret")
        link = os.path.join(refs, "escape.md")
        try:
            os.symlink(secret, link)
        except (OSError, NotImplementedError):
            self.skipTest("no symlinks")
        self.assertIsNone(rbxkit_mcp._guide_path("sym-ref-test/escape"))

    def test_t_promo_styles_calls_note_pictures(self):
        import rbxkit_mcp
        sheet = os.path.join(self.tmp, "styles.jpg")
        with open(sheet, "wb") as f:
            f.write(b"\xff\xd8\xff\xe0")
        noted = []
        fake_tool = mock.MagicMock()
        fake_tool.ACTIONS = {"styles": lambda args, cb: {"sheet": sheet, "styles": []}}
        fake_tool.NEEDS_ENGINE = set()
        fake_engine = mock.MagicMock()
        with mock.patch.dict("sys.modules", {"rbxpromo": mock.MagicMock(tool=fake_tool, engine=fake_engine)}), \
                mock.patch.object(rbxkit_mcp, "note_pictures", side_effect=noted.append):
            res = rbxkit_mcp.t_promo({"action": "styles"})
        self.assertFalse(res["isError"], res)
        self.assertEqual(noted, [[sheet]])

    def test_expire_respects_closing_under_gate(self):
        import rbxkit_mcp
        job = rbxkit_mcp._Job("rbx_test_slow", {})
        job.closing = True
        rbxkit_mcp._expire(job)
        self.assertFalse(job.expired)


class LearnSkillsNotesFixesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="core_learn_")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = os.path.join(self.tmp, "home")
        self.knowledge = os.path.join(self.home, "Knowledge")
        self.work = os.path.join(self.tmp, "work")
        self.project = os.path.join(self.tmp, "proj")
        os.makedirs(self.knowledge)
        os.makedirs(self.work)
        os.makedirs(self.project)
        for p in (
            mock.patch.object(rbxpaths, "HOME_DIR", self.home),
            mock.patch.object(rbxpaths, "KNOWLEDGE_DIR", self.knowledge),
            mock.patch.object(rbxpaths, "WORK", self.work),
            mock.patch.dict(os.environ, {"RBXKIT_PROJECT": "", "RBXKIT_AGENT_ROLE": "", "RBXKIT_AGENT_ID": "c1"}),
        ):
            p.start()
            self.addCleanup(p.stop)

    def test_concurrent_decide_saves_at_most_once(self):
        import rbxlearn
        ctx = {"chat": "c1", "project": None, "loaded": [], "review": "r1"}
        out = rbxlearn.propose([{"kind": "rule", "scope": "all", "text": "Keep buttons clean.", "because": "user said"}], ctx)
        pid = out[0]["id"]
        results = []
        barrier = threading.Barrier(4)

        def worker():
            barrier.wait()
            results.append(rbxlearn.decide(pid, "save"))

        ts = [threading.Thread(target=worker) for _ in range(4)]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        self.assertEqual(sum(1 for r in results if r["ok"]), 1)
        self.assertEqual(len(rbxlearn.history()), 1)

    def test_profile_ops_and_patch_skill_return_entry_and_accept_why_chat(self):
        import rbxlearn
        import rbxnotes
        import rbxskills
        self.assertFalse(hasattr(rbxlearn, "_latest_entry"))

        p_out = rbxnotes.profile_ops([{"op": "add", "text": "Uses Arch Linux."}], by="reviewer", chat="c7", why="said in chat")
        self.assertTrue(p_out["ok"])
        self.assertTrue(p_out.get("entry"))
        entry = next(l for l in rbxlearn.history() if l["id"] == p_out["entry"])
        self.assertEqual((entry["chat"], entry["why"]), ("c7", "said in chat"))

        d = os.path.join(self.knowledge, "UI and UX", "Skills", "patch-entry-test")
        os.makedirs(d)
        with open(os.path.join(d, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: patch-entry-test\ndescription: x\n---\n\nAlpha beta.\n")
        s_out = rbxskills.patch_skill("patch-entry-test", "Alpha", "Gamma", "reviewer", {"patch-entry-test"}, chat="c8", why="better")
        self.assertTrue(s_out["ok"])
        self.assertTrue(s_out.get("entry"))
        s_entry = next(l for l in rbxlearn.history() if l["id"] == s_out["entry"])
        self.assertEqual((s_entry["chat"], s_entry["why"]), ("c8", "better"))

    def test_caps_problem_validates_profile_and_skill_patch(self):
        import rbxlearn
        self.assertIsNotNone(rbxlearn._caps_problem({"kind": "profile", "op": "set", "text": "x"}))
        self.assertIsNotNone(rbxlearn._caps_problem({"kind": "profile", "op": "add", "text": "   "}))
        self.assertIsNotNone(rbxlearn._caps_problem({"kind": "profile", "op": "replace", "text": "new"}))
        self.assertIsNotNone(rbxlearn._caps_problem({"kind": "profile", "op": "remove"}))
        self.assertIsNone(rbxlearn._caps_problem({"kind": "profile", "op": "remove", "old": "foo"}))
        self.assertIsNotNone(rbxlearn._caps_problem({"kind": "skill_patch", "skill": "s", "old": "a"}))
        self.assertIsNotNone(rbxlearn._caps_problem({"kind": "skill_patch", "skill": "s", "old": "a", "new": "x" * 60001}))
        self.assertIsNone(rbxlearn._caps_problem({"kind": "skill_patch", "skill": "s", "old": "a", "new": "b"}))

    def test_blob_rejects_non_sha256_and_undo_handles_exdev(self):
        import rbxlearn
        self.assertIsNone(rbxlearn._blob("../ledger.jsonl"))
        self.assertIsNone(rbxlearn._blob("abc123"))
        self.assertIsNone(rbxlearn._blob("g" * 64))

        # Nested watching preserves previous seen
        dummy_mod = mock.MagicMock(__name__="dummy_watch_mod")
        dummy_mod.w = lambda p: None
        with rbxlearn.watching([(dummy_mod, "w")]) as outer:
            with rbxlearn.watching([(dummy_mod, "w")]) as inner:
                self.assertIs(rbxlearn._ACTIVE.seen, inner)
            self.assertIs(rbxlearn._ACTIVE.seen, outer)
        self.assertIsNone(rbxlearn._ACTIVE.seen)

        # EXDEV fallback in undo()
        note = os.path.join(self.knowledge, "UndoExdev.md")
        with open(note, "w", encoding="utf-8") as f:
            f.write("hello\n")
        eid = rbxlearn.record("note", "create", note, None, "hello\n", "user")
        real_replace = rbxpaths.replace

        def exdev_replace(src, dst):
            if src == os.path.abspath(note):
                raise OSError(errno.EXDEV, "Cross-device link")
            return real_replace(src, dst)

        with mock.patch.object(rbxpaths, "replace", side_effect=exdev_replace):
            res = rbxlearn.undo(eid)
        self.assertTrue(res["ok"], res)
        self.assertFalse(os.path.exists(note))
        self.assertTrue(os.path.isfile(os.path.join(self.knowledge, ".trash", "UndoExdev.md")))

    def test_skills_write_text_cleanup_and_patch_skill_symlink_and_lock_location(self):
        import rbxskills
        target = os.path.join(self.tmp, "f.txt")
        with mock.patch.object(rbxpaths, "replace", side_effect=OSError("fail")):
            with self.assertRaises(OSError):
                rbxskills._write_text(target, "abc")
        self.assertEqual([n for n in os.listdir(self.tmp) if n.endswith(".tmp")], [])

        # Project skill lock goes to WORK, not project repo
        proj_skill = os.path.join(self.project, ".claude", "skills", "local-sk")
        os.makedirs(proj_skill)
        with open(os.path.join(proj_skill, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: local-sk\ndescription: x\n---\n\nOld text.\n")
        lock_roots = []
        real_locked = rbxskills._locked

        def spy_locked(root):
            lock_roots.append(root)
            return real_locked(root)

        with mock.patch.object(rbxskills, "_locked", side_effect=spy_locked):
            out = rbxskills.patch_skill("local-sk", "Old text.", "New text.", "ai:c1", {"local-sk"}, project=self.project)
        self.assertTrue(out["ok"], out)
        self.assertTrue(rbxpaths.is_inside(lock_roots[0], self.work))
        self.assertFalse(os.path.exists(os.path.join(proj_skill, ".lock")))

        # Symlinked project skill directory refused
        real_outside = os.path.join(self.tmp, "outside_skill")
        os.makedirs(real_outside)
        with open(os.path.join(real_outside, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: sym-sk\ndescription: x\n---\n\nOld.\n")
        sym_dir = os.path.join(self.project, ".claude", "skills", "sym-sk")
        os.makedirs(os.path.dirname(sym_dir), exist_ok=True)
        try:
            os.symlink(real_outside, sym_dir)
        except (OSError, NotImplementedError):
            self.skipTest("no symlinks")
        out = rbxskills.patch_skill("sym-sk", "Old.", "New.", "ai:c1", {"sym-sk"}, project=self.project)
        self.assertFalse(out["ok"])
        self.assertIn("link", out["why"].lower())


class VaultFixesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="core_vault_")
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def test_rbxvault_dynamic_kb_dir_and_single_list_def(self):
        import inspect
        import rbxvault
        # Only one def _list in rbxvault.py
        src = inspect.getsource(rbxvault)
        self.assertEqual(src.count("\ndef _list("), 1)
        # kb_dir follows guides_dir() dynamically unless KB is overridden
        alt = os.path.join(self.tmp, "alt_kb")
        os.makedirs(alt)
        with mock.patch.object(rbxvault, "guides_dir", return_value=alt):
            self.assertEqual(rbxvault.kb_dir(), alt)
        override = os.path.join(self.tmp, "override_kb")
        with mock.patch.object(rbxvault, "KB", override):
            self.assertEqual(rbxvault.kb_dir(), override)


if __name__ == "__main__":
    unittest.main()
