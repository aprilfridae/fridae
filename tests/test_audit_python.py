"""Fixes from the security and reliability audit, on the Python side: what a tool call may name, where files may be
written, and the small crashes."""
import json
import os
import shutil
import sys
import tarfile
import tempfile
import threading
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxkit_mcp
import rbxpaths
import rbxproject
import rbxvault
from rbxpaths import KitError


class Tmp(unittest.TestCase):
    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="audit py é "))
        self.addCleanup(shutil.rmtree, self.tmp, True)


class ArgumentsAreWhitelisted(Tmp):
    def test_unlisted_arguments_are_dropped(self):
        got = rbxkit_mcp.clean_arguments("rbx_research", {"action": "snapshot", "out": "/tmp/x.json"})
        self.assertEqual(got, {"action": "snapshot"})
        got = rbxkit_mcp.clean_arguments("rbx_board", {"action": "list", "project": "/etc"})
        self.assertEqual(got, {"action": "list"})

    def test_a_non_object_is_refused(self):
        with self.assertRaises(ValueError):
            rbxkit_mcp.clean_arguments("rbx_board", ["x"])

    def test_research_writes_no_file(self):
        import rbxresearch
        out = os.path.join(self.tmp, "x.json")
        with mock.patch.object(rbxresearch, "snapshot", return_value={"charts": {}, "genres": [], "signals": [], "rising": []}), \
                mock.patch.object(rbxresearch, "digest", return_value="ok"):
            rbxresearch.run("snapshot", {"out": out})
        self.assertFalse(os.path.exists(out))

    def test_save_scripts_is_not_an_mcp_action(self):
        res = rbxkit_mcp.t_project({"action": "save_scripts", "source": "a.json", "out": self.tmp})
        self.assertTrue(res["isError"])

    def test_both_code_tools_say_they_run_code(self):
        for name in ("rbx_blender", "rbx_texture"):
            desc = next(t[1] for t in rbxkit_mcp.TOOLS if t[0] == name)
            self.assertIn("RUNS THE PYTHON CODE", desc)

    def test_bad_messages_do_not_crash_the_loop(self):
        with self.assertRaises(ValueError):
            rbxkit_mcp.handle({"method": "tools/list", "params": ["x"]})


class Confinement(Tmp):
    def need_numpy(self):
        try:
            import numpy  # noqa: F401
            import PIL  # noqa: F401
        except ImportError:
            self.skipTest("needs numpy and Pillow")

    def test_confine(self):
        root = os.path.join(self.tmp, "work")
        os.makedirs(root)
        self.assertEqual(rbxpaths.confine("a/b.png", root), os.path.join(root, "a", "b.png"))
        for bad in ("../x.png", os.path.join(self.tmp, "other", "x.png"), root + "-sibling/x.png", ""):
            with self.assertRaises(KitError):
                rbxpaths.confine(bad, root)

    def test_a_link_out_is_outside(self):
        root = os.path.join(self.tmp, "work")
        os.makedirs(root)
        os.makedirs(os.path.join(self.tmp, "away"))
        try:
            os.symlink(os.path.join(self.tmp, "away"), os.path.join(root, "link"))
        except (OSError, NotImplementedError):
            self.skipTest("no symlinks here")
        with self.assertRaises(KitError):
            rbxpaths.confine("link/x.png", root)

    def test_truthy(self):
        self.assertFalse(rbxpaths.truthy("false"))
        self.assertFalse(rbxpaths.truthy("0"))
        self.assertFalse(rbxpaths.truthy(None))
        self.assertTrue(rbxpaths.truthy("true"))
        self.assertTrue(rbxpaths.truthy(True))

    def test_icon_folder_and_name_stay_in_work(self):
        self.need_numpy()
        import rbximg
        shot = os.path.join(self.tmp, "s.png")
        args = mock.Mock(folder="../../escape", name="x", screenshot=shot, size=64)
        with mock.patch.object(rbximg, "WORK", os.path.join(self.tmp, "work")), \
                mock.patch.object(rbxpaths, "WORK", os.path.join(self.tmp, "work")):
            with self.assertRaises(SystemExit):
                rbximg._cmd(args)

    def test_promo_out_is_confined(self):
        from rbxpromo import tool
        with mock.patch.object(rbxpaths, "WORK", os.path.join(self.tmp, "work")):
            self.assertIn(os.path.join(self.tmp, "work"), tool._out({"out": "mine"}, None))
            with self.assertRaises(KitError):
                tool._out({"out": os.path.join(self.tmp, "elsewhere")}, None)

    def test_texture_folder_is_confined(self):
        self.need_numpy()
        import rbxtex
        with mock.patch.object(rbxtex, "WORK", os.path.join(self.tmp, "work")):
            with self.assertRaises(SystemExit):
                rbxtex._cmd_tex(mock.Mock(folder="../../x", script="-", nopreview=True))

    def test_texture_from_image_outside_is_refused(self):
        import rbxgen
        secret = os.path.join(self.tmp, "secret.png")
        with open(secret, "wb") as f:
            f.write(b"not really")
        with self.assertRaises(KitError):
            rbxgen._own_image(secret)

    def test_request_image_refuses_a_model_that_is_a_path(self):
        import rbxgen
        with self.assertRaises(ValueError):
            rbxgen.request_image("x", "key", model="../../v1/other:thing")

    def test_zip_slip(self):
        import zipfile
        from rbxpromo import engine
        z = os.path.join(self.tmp, "a.zip")
        with zipfile.ZipFile(z, "w") as f:
            f.writestr("../escaped.txt", "x")
        dest = os.path.join(self.tmp, "dest")
        os.makedirs(dest)
        with zipfile.ZipFile(z) as f, self.assertRaises(engine.EngineError):
            engine._extract_zip(f, dest)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "escaped.txt")))

    def test_tar_slip(self):
        from rbxpromo import engine
        src = os.path.join(self.tmp, "payload.txt")
        with open(src, "w") as f:
            f.write("x")
        t = os.path.join(self.tmp, "a.tar")
        with tarfile.open(t, "w") as f:
            f.add(src, arcname="../escaped.txt")
        dest = os.path.join(self.tmp, "dest")
        os.makedirs(dest)
        with tarfile.open(t) as f:
            try:
                engine._extract_tar(f, dest)
            except (engine.EngineError, tarfile.TarError):
                pass
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "escaped.txt")))

    def test_skill_copy_leaves_links_out(self):
        import rbxskills
        d = os.path.join(self.tmp, "skill")
        os.makedirs(d)
        secret = os.path.join(self.tmp, "secret.txt")
        with open(secret, "w") as f:
            f.write("secret")
        try:
            os.symlink(secret, os.path.join(d, "notes.txt"))
        except (OSError, NotImplementedError):
            self.skipTest("no symlinks here")
        self.assertEqual(rbxskills._ignore(d, ["notes.txt"]), ["notes.txt"])

    def test_vault_list_sibling_prefix(self):
        kb = os.path.join(self.tmp, "Roblox")
        os.makedirs(kb)
        os.makedirs(kb + "-secret")
        with mock.patch.object(rbxvault, "KB", kb):
            with self.assertRaises(KitError):
                rbxvault._list("../Roblox-secret")


class Projects(Tmp):
    def test_inside_rejects_sibling_prefix_and_links(self):
        src = os.path.join(self.tmp, "src")
        os.makedirs(src)
        os.makedirs(src + "x")
        self.assertIsNone(rbxproject._inside(src, "../srcx/a.luau"))
        self.assertTrue(rbxproject._inside(src, "a/b.luau"))

    def test_commit_cannot_be_an_option(self):
        for bad in ("--output=/tmp/x", "-p", "a b", ""):
            if not bad:
                continue
            with self.assertRaises(KitError):
                rbxproject._saved(self.tmp, bad)

    def test_string_false_is_not_confirm(self):
        with mock.patch.object(rbxproject, "restore_scripts", return_value={}) as r, \
                mock.patch.object(rbxproject, "project", return_value=self.tmp), \
                mock.patch.object(rbxproject.rbxstudio, "Studio"), \
                mock.patch.object(rbxproject, "_restore_text", return_value="x"):
            rbxproject.run("restore_scripts", {"confirm": "false"})
        self.assertIs(r.call_args[0][3], False)

    def test_git_filters_are_made_harmless(self):
        import subprocess
        if shutil.which("git") is None:
            self.skipTest("no git")
        subprocess.run(["git", "init", "-q"], cwd=self.tmp, check=True)
        subprocess.run(["git", "config", "filter.x.clean", "touch " + os.path.join(self.tmp, "ran")], cwd=self.tmp, check=True)
        with open(os.path.join(self.tmp, ".gitattributes"), "w") as f:
            f.write("* filter=x\n")
        with open(os.path.join(self.tmp, "a.txt"), "w") as f:
            f.write("a")
        rbxproject.git(["add", "-A", "--", "."], self.tmp)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "ran")))


class Vault(Tmp):
    def _endpoint(self, url):
        f = os.path.join(self.tmp, "e.json")
        with open(f, "w") as fh:
            json.dump({"url": url, "token": "t"}, fh)
        with mock.patch.dict(os.environ, {"FRIDAE_RAG_FILE": f}):
            return rbxvault.rag_endpoint()

    def test_endpoint_host_is_read_like_a_browser(self):
        self.assertIsNone(self._endpoint("http://127.0.0.1:80@evil.com"))
        self.assertIsNone(self._endpoint("http://evil.com"))
        self.assertIsNotNone(self._endpoint("http://127.0.0.1:5000"))
        self.assertIsNotNone(self._endpoint("http://[::1]"))
        self.assertIsNotNone(self._endpoint("http://localhost:1/x"))

    def test_a_query_that_looks_like_an_option_is_a_query(self):
        seen = []
        with mock.patch.object(rbxvault, "search", side_effect=lambda q, k, idx: seen.append((q, k)) or ([], [])), \
                mock.patch.object(sys, "argv", ["vault", "-k", "2", "--", "--json"]):
            rbxvault.main({"docs": []})
        self.assertEqual(seen, [("--json", 2)])


class SmallCrashes(Tmp):
    def test_unclosed_front_matter(self):
        p = os.path.join(self.tmp, "g.md")
        with open(p, "w") as f:
            f.write("---\nname: x\nno end")
        with mock.patch.object(rbxkit_mcp, "_topic_file", return_value=p), mock.patch.object(rbxkit_mcp, "_is_kit", return_value=False):
            self.assertIn("no end", rbxkit_mcp._one_guide("x"))

    def test_luau_tokenizer_with_non_ascii(self):
        import rbxcodemap
        for name in dir(rbxcodemap):
            if name.startswith(("tokens", "_tokens", "tokenize", "_tokenize")):
                getattr(rbxcodemap, name)("local ٣ = 1 local é = 2\n")
                return
        self.skipTest("no tokenizer found")

    def test_recipe_numbers(self):
        from rbxpromo import recipe
        self.assertFalse(recipe._num(float("nan")))
        self.assertFalse(recipe._num(float("inf")))
        self.assertTrue(recipe._num(2))

    def test_write_json_temp_names_do_not_collide(self):
        path = os.path.join(self.tmp, "a.json")
        errors = []

        def go(n):
            try:
                for i in range(40):
                    rbxpaths.write_json(path, {"n": n, "i": i})
            except Exception as e:  # noqa: BLE001
                errors.append(e)
        ts = [threading.Thread(target=go, args=(n,)) for n in range(4)]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        self.assertEqual(errors, [])
        self.assertEqual(sorted(os.listdir(self.tmp)), ["a.json"])

    def test_studio_lock_is_taken_once(self):
        with mock.patch.object(rbxpaths, "WORK", self.tmp):
            with mock.patch.dict(os.environ, {"RBXKIT_AGENT_ID": "a", "RBXKIT_AGENT_NAME": "A"}):
                self.assertIn("ACQUIRED", rbxkit_mcp.t_lock({"action": "acquire"})["content"][0]["text"])
            with mock.patch.dict(os.environ, {"RBXKIT_AGENT_ID": "b", "RBXKIT_AGENT_NAME": "B"}):
                self.assertIn("BUSY", rbxkit_mcp.t_lock({"action": "acquire"})["content"][0]["text"])
                self.assertIn("did not hold", rbxkit_mcp.t_lock({"action": "release"})["content"][0]["text"])

    def test_stale_lock_break_keeps_a_live_one(self):
        path = os.path.join(self.tmp, "l.lock")
        mine = rbxpaths.take_lock(path)
        rbxpaths.break_stale(path, 0.0)     # ours is alive: it stays
        self.assertTrue(os.path.exists(path))
        rbxpaths.free_lock(path, mine)
        self.assertFalse(os.path.exists(path))

    def test_board_changes_keep_both(self):
        import rbxboard
        proj = os.path.join(self.tmp, "p")
        os.makedirs(proj)
        with mock.patch.dict(os.environ, {"RBXKIT_PROJECT": proj}):
            ts = [threading.Thread(target=rbxboard.run, args=("add", {"title": "t%d" % i, "column": "todo"})) for i in range(6)]
            for t in ts:
                t.start()
            for t in ts:
                t.join()
        self.assertEqual(len(rbxboard.load(proj)["cards"]), 6)


if __name__ == "__main__":
    unittest.main()
