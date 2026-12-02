"""Third round of the audit, Python side: a lock nobody can break ends at its deadline, protected places on disks that
ignore case, git settings that name programs, pictures that are links, and the small leftovers."""
import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxkit_mcp
import rbxpaths
import rbxproject
from rbxpaths import KitError


class Tmp(unittest.TestCase):
    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="audit three "))
        self.addCleanup(shutil.rmtree, self.tmp, True)


class Locks(Tmp):
    def test_a_stale_lock_that_cannot_be_broken_ends_at_the_deadline_without_spinning(self):
        path = os.path.join(self.tmp, "l.lock")
        with open(path, "w") as f:
            f.write(rbxpaths._lock_text(2 ** 22 + 12345, "tok") + "\n")     # its holder is gone
        open(path + ".breaking", "w").close()                               # and another waiter has the turn
        calls = []
        real = rbxpaths.lock_is_stale
        with mock.patch.object(rbxpaths, "lock_is_stale", side_effect=lambda *a: calls.append(1) or real(*a)):
            start = time.time()
            with self.assertRaises(KitError):
                rbxpaths.wait_lock(path, 0.4, 0.0, KitError("busy"))
        self.assertGreaterEqual(time.time() - start, 0.4)
        self.assertLess(len(calls), 60)         # one look every 20 ms, not a tight loop

    def test_the_install_lock_just_made_and_empty_is_left(self):
        from rbxpromo import engine
        with mock.patch.object(engine, "_lock_path", return_value=os.path.join(self.tmp, "i.lock")):
            open(engine._lock_path(), "w").close()
            engine._break_lock(engine._lock_path())
            self.assertTrue(os.path.exists(engine._lock_path()))
            old = time.time() - 60
            os.utime(engine._lock_path(), (old, old))
            engine._break_lock(engine._lock_path())
            self.assertFalse(os.path.exists(engine._lock_path()))

    def test_the_install_lock_of_another_thread_of_this_process_stays_by_its_token(self):
        from rbxpromo import engine
        with mock.patch.object(engine, "_lock_path", return_value=os.path.join(self.tmp, "i.lock")), \
                mock.patch.object(engine, "_LOCK_MINE", "mine"):
            with open(engine._lock_path(), "w") as f:
                json.dump({"pid": os.getpid(), "started": 1, "token": "mine"}, f)
            engine._break_lock(engine._lock_path())
            self.assertTrue(os.path.exists(engine._lock_path()))
            with self.assertRaises(engine.EngineError):
                engine._take_lock()
            with open(engine._lock_path(), "w") as f:      # same pid, another token: left by a process that had this pid
                json.dump({"pid": os.getpid(), "started": 1, "token": "other"}, f)
            engine._break_lock(engine._lock_path())
            self.assertFalse(os.path.exists(engine._lock_path()))

    def test_studio_lock_release_and_refresh_only_while_the_file_is_still_ours(self):
        def call(action, who):
            with mock.patch.dict(os.environ, {"RBXKIT_AGENT_ID": who, "RBXKIT_AGENT_NAME": who}):
                return rbxkit_mcp.t_lock({"action": action})["content"][0]["text"]
        with mock.patch.object(rbxpaths, "WORK", self.tmp):
            path = os.path.join(self.tmp, "studio.lock")
            self.assertIn("ACQUIRED", call("acquire", "a"))
            self.assertIn("ACQUIRED", call("acquire", "a"))         # a refresh
            with open(path) as f:
                self.assertEqual(json.load(f)["owner"], "a")
            self.assertFalse(os.path.exists(path + ".breaking"))
            self.assertIn("RELEASED", call("release", "a"))
            self.assertFalse(os.path.exists(path))
            # b takes it in the moment between a's look and a's release: a must not remove b's lock
            self.assertIn("ACQUIRED", call("acquire", "a"))
            real = rbxkit_mcp.t_lock

            def b_takes_over(*args):
                os.remove(path)
                with open(path, "w") as f:
                    json.dump({"owner": "b", "name": "b", "since": time.time()}, f)
            with mock.patch.object(rbxpaths, "break_lock_if", side_effect=lambda p, ok, rw=None: (b_takes_over(), ok(p))[1] and False):
                call("release", "a")
            with open(path) as f:
                self.assertEqual(json.load(f)["owner"], "b")


class Confine(Tmp):
    def setUp(self):
        super().setUp()
        self.work = os.path.join(self.tmp, "work")
        self.proj = os.path.join(self.tmp, "proj")
        os.makedirs(self.work)
        os.makedirs(self.proj)
        for patch in (mock.patch.object(rbxpaths, "WORK", self.work),
                      mock.patch.dict(os.environ, {"RBXKIT_PROJECT": self.proj}),
                      mock.patch.object(rbxpaths, "CASE_BLIND", True)):
            patch.start()
            self.addCleanup(patch.stop)

    def refused(self, *parts):
        with self.assertRaises(KitError):
            rbxpaths.confine(os.path.join(*parts), *rbxpaths.write_roots())

    def test_another_spelling_of_a_protected_place_is_refused_where_case_does_not_matter(self):
        self.refused(self.work, "NO-BROWSER", "evil")
        self.refused(self.work, "Promo-Cards", "x.json")
        self.refused(self.work, "ANTIGRAVITY", "x")
        self.refused(self.proj, ".GIT", "hooks", "pre-commit")

    def test_case_still_counts_where_the_disk_tells_names_apart(self):
        with mock.patch.object(rbxpaths, "CASE_BLIND", False):
            rbxpaths.confine(os.path.join(self.work, "NO-BROWSER", "fine"), *rbxpaths.write_roots())

    def test_the_projects_own_setup_files_and_any_git_folder_are_refused(self):
        for name in (".agents", ".claude", ".cursor", ".codex", ".opencode"):
            self.refused(self.proj, name, "x")
        self.refused(self.proj, ".mcp.json")
        self.refused(self.proj, "opencode.json")
        self.refused(self.proj, "sub", "deeper", ".git", "config")
        self.refused(self.work, "studio.lock")
        rbxpaths.confine(os.path.join(self.proj, "src", "a.luau"), *rbxpaths.write_roots())


class GitProgramSettings(Tmp):
    def setUp(self):
        super().setUp()
        if shutil.which("git") is None:
            self.skipTest("no git")
        subprocess.run(["git", "init", "-q"], cwd=self.tmp, check=True)

    def add(self, text):
        with open(os.path.join(self.tmp, ".git", "config"), "a") as f:
            f.write("\n" + text)

    def test_a_filter_with_an_equals_sign_in_its_name_stops_git(self):
        self.add('[filter "a=b"]\n\tclean = touch %s\n' % os.path.join(self.tmp, "ran"))
        with self.assertRaises(rbxproject.ProjectError):
            rbxproject.git(["add", "-A"], self.tmp)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "ran")))

    def test_signature_and_proxy_programs_are_switched_off(self):
        for pair in ("log.showSignature=false", "gpg.program=false", "core.gitProxy=false", "core.askPass=false",
                     "core.sshCommand=false", "core.pager=cat", "core.fsmonitor=false"):
            self.assertIn(pair, rbxproject.SAFE_GIT)
        self.add('[log]\n\tshowSignature = true\n[gpg]\n\tprogram = touch %s\n' % os.path.join(self.tmp, "ran"))
        subprocess.run(["git", "-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-q", "--allow-empty", "-m", "x"],
                       cwd=self.tmp, check=True, capture_output=True)
        rbxproject.git(["log", "-1"], self.tmp)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "ran")))

    def test_a_worktrees_own_config_is_read_too(self):
        self.add("[extensions]\n\tworktreeConfig = true\n")
        with open(os.path.join(self.tmp, ".git", "config.worktree"), "w") as f:
            f.write('[filter "x"]\n\tprocess = touch ran\n')
        with self.assertRaises(rbxproject.ProjectError):
            rbxproject.git(["status"], self.tmp)

    def test_worktree_settings_on_with_no_file_of_their_own_still_run_git(self):
        # what git sparse-checkout leaves: the setting on, and no config.worktree yet
        self.add("[extensions]\n\tworktreeConfig = true\n")
        self.assertEqual(rbxproject._program_settings(self.tmp), [])
        self.assertEqual(rbxproject.git(["status", "--porcelain"], self.tmp)[0], 0)
        # an empty one is nothing to run either
        open(os.path.join(self.tmp, ".git", "config.worktree"), "w").close()
        self.assertEqual(rbxproject._program_settings(self.tmp), [])

    def test_git_that_cannot_be_asked_is_not_run(self):
        with mock.patch.object(rbxproject.subprocess, "run", side_effect=subprocess.TimeoutExpired("git", 30)):
            with self.assertRaises(rbxproject.ProjectError):
                rbxproject._program_settings(self.tmp)

    def test_outside_a_repository_is_not_a_failure(self):
        outside = tempfile.mkdtemp(prefix="not a repo ")
        self.addCleanup(shutil.rmtree, outside, True)
        with mock.patch.dict(os.environ, {"GIT_CEILING_DIRECTORIES": os.path.dirname(outside)}):
            self.assertEqual(rbxproject._program_settings(outside), [])


class Pictures(Tmp):
    def test_a_link_named_png_to_another_file_is_not_read(self):
        import rbximage
        proj = os.path.join(self.tmp, "proj")
        os.makedirs(proj)
        secret = os.path.join(proj, ".env")
        with open(secret, "w") as f:
            f.write("KEY=1")
        os.symlink(secret, os.path.join(proj, "fake.png"))
        with open(os.path.join(proj, "lie.png"), "wb") as f:
            f.write(b"not a picture at all")
        with mock.patch.dict(os.environ, {"RBXKIT_PROJECT": proj}):
            for name in ("fake.png", "lie.png"):
                with self.subTest(name=name), self.assertRaises(rbximage.ImageError):
                    rbximage.source_file(os.path.join(proj, name))

    def test_a_model_id_with_a_trailing_newline_is_refused(self):
        import rbxgen
        self.assertTrue(rbxgen.MODEL_ID.match("gemini-2.5-flash"))
        self.assertFalse(rbxgen.MODEL_ID.match("gemini-flash\n--flag"))
        self.assertFalse(rbxgen.MODEL_ID.match("gemini-flash\n"))

    def test_a_model_name_in_the_settings_that_is_not_a_plain_id_is_ignored(self):
        import rbxgen
        seen = []

        def fake_open(req, *a, **k):
            seen.append(getattr(req, "full_url", str(req)))
            raise OSError("stop")
        with mock.patch.object(rbxgen, "_config", return_value={"gemini_model": "x\n--bad"}), \
                mock.patch.object(rbxgen, "_post", create=True, side_effect=fake_open):
            try:
                rbxgen.request_image("p", "key")
            except Exception:
                pass
        self.assertFalse([u for u in seen if "--bad" in u])


class Small(Tmp):
    def test_a_price_list_with_nan_or_infinity_is_refused_and_nothing_nan_is_written(self):
        import rbxeconomy
        for bad in (float("nan"), float("inf")):
            cfg = json.loads(json.dumps(rbxeconomy.EXAMPLES["progression"]))
            cfg["upgrades"][0].pop("base", None)
            cfg["upgrades"][0]["costs"] = [10, bad]
            with self.subTest(bad=bad), self.assertRaises(rbxeconomy.EconomyError):
                rbxeconomy.run(cfg)

    def test_the_promo_caption_replaces_a_link_and_never_writes_through_it(self):
        from rbxpromo import render
        victim = os.path.join(self.tmp, "victim.txt")
        with open(victim, "w") as f:
            f.write("keep")
        cap = os.path.join(self.tmp, "caption.txt")
        os.symlink(victim, cap)
        render._write_caption(cap, "new text")
        with open(victim) as f:
            self.assertEqual(f.read(), "keep")
        self.assertFalse(os.path.islink(cap))
        with open(cap) as f:
            self.assertEqual(f.read(), "new text")

    def test_the_lessons_move_across_disks_by_copy_and_remove(self):
        import errno
        import rbxnotes
        work, notes = os.path.join(self.tmp, "w"), os.path.join(self.tmp, "n")
        os.makedirs(work)
        old = os.path.join(work, rbxnotes.LESSONS_NAME)
        with open(old, "w") as f:
            f.write("lesson")

        def other_disk(src, dst, *a):
            raise OSError(errno.EXDEV, "cross-device")
        with mock.patch.object(rbxpaths, "WORK", work), mock.patch.object(rbxnotes, "home_notes", return_value=notes), \
                mock.patch.object(rbxpaths, "replace", side_effect=other_disk) as rep:
            # copy_atomic also renames; let that one through
            calls = []

            def pick(src, dst, *a):
                calls.append(src)
                if src == old:
                    raise OSError(errno.EXDEV, "cross-device")
                return os.replace(src, dst)
            rep.side_effect = pick
            rbxnotes.migrate_lessons()
        self.assertFalse(os.path.exists(old))
        with open(os.path.join(notes, rbxnotes.LESSONS_NAME)) as f:
            self.assertEqual(f.read(), "lesson")

    def test_the_atomic_helpers_leave_nothing_behind_and_use_names_of_their_own(self):
        a = os.path.join(self.tmp, "a.txt")
        rbxpaths.write_atomic(a, "x")
        rbxpaths.write_atomic(a, b"y")
        b = os.path.join(self.tmp, "b.txt")
        rbxpaths.copy_atomic(a, b)
        self.assertEqual(sorted(os.listdir(self.tmp)), ["a.txt", "b.txt"])


if __name__ == "__main__":
    unittest.main()
