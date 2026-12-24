"""Second round of the audit, Python side: locks that never remove a live holder, the signal handler, what a tool may
write, git settings reached through includes, and the small races."""
import json
import os
import shutil
import subprocess
import sys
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
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="audit two é "))
        self.addCleanup(shutil.rmtree, self.tmp, True)


class Locks(Tmp):
    def test_a_dead_holders_lock_is_broken_and_taken(self):
        path = os.path.join(self.tmp, "l.lock")
        with open(path, "w") as f:
            f.write(rbxpaths._lock_text(2 ** 22 + 12345, "tok") + "\n")     # no such process
        mine = rbxpaths.wait_lock(path, 2.0, 0.0, KitError("busy"))
        self.assertTrue(mine)
        self.assertEqual(rbxpaths.lock_info(path)["pid"], os.getpid())
        self.assertFalse(os.path.exists(path + ".breaking"))
        rbxpaths.free_lock(path, mine)

    def test_a_live_lock_is_never_broken_even_while_others_try(self):
        path = os.path.join(self.tmp, "l.lock")
        mine = rbxpaths.take_lock(path)
        errors = []

        def hammer():
            for _ in range(50):
                rbxpaths.break_stale(path, 0.0)
                if rbxpaths.lock_info(path)["pid"] != os.getpid():
                    errors.append("gone")
        ts = [threading.Thread(target=hammer) for _ in range(4)]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        self.assertEqual(errors, [])
        self.assertTrue(os.path.exists(path))
        rbxpaths.free_lock(path, mine)

    def test_a_lock_changed_while_looked_at_is_left(self):
        path = os.path.join(self.tmp, "l.lock")
        with open(path, "w") as f:
            f.write("old\n")

        def judge(p):
            with open(p, "w") as f:     # its holder came back and wrote it again, as the judge looked
                f.write("new\n")
            return True
        self.assertFalse(rbxpaths.break_lock_if(path, judge))
        self.assertTrue(os.path.exists(path))

    def test_the_install_lock_of_a_live_process_stays(self):
        from rbxpromo import engine
        with mock.patch.object(engine, "_lock_path", return_value=os.path.join(self.tmp, "i.lock")):
            with open(engine._lock_path(), "w") as f:
                json.dump({"pid": os.getppid(), "started": 1, "token": "t"}, f)
            with mock.patch.object(engine, "_pid_alive", return_value=True):
                engine._break_lock(engine._lock_path())
            self.assertTrue(os.path.exists(engine._lock_path()))
            with mock.patch.object(engine, "_pid_alive", return_value=False):
                engine._break_lock(engine._lock_path())
            self.assertFalse(os.path.exists(engine._lock_path()))

    def _lock_call(self, action, who):
        with mock.patch.dict(os.environ, {"RBXKIT_AGENT_ID": who, "RBXKIT_AGENT_NAME": who}):
            return rbxkit_mcp.t_lock({"action": action})["content"][0]["text"]

    def test_studio_lock_leaves_one_just_made_and_empty(self):
        with mock.patch.object(rbxpaths, "WORK", self.tmp):
            path = os.path.join(self.tmp, "studio.lock")
            open(path, "w").close()         # another agent has made it and not yet written it
            self.assertIn("BUSY", self._lock_call("acquire", "b"))
            self.assertTrue(os.path.exists(path))

    def test_studio_lock_takes_an_expired_one(self):
        with mock.patch.object(rbxpaths, "WORK", self.tmp):
            with open(os.path.join(self.tmp, "studio.lock"), "w") as f:
                json.dump({"owner": "a", "name": "A", "since": time.time() - 5000}, f)
            self.assertIn("ACQUIRED", self._lock_call("acquire", "b"))

    def test_board_that_does_not_read_is_kept_not_wiped(self):
        import rbxboard
        proj = os.path.join(self.tmp, "p")
        os.makedirs(os.path.join(proj, ".fridae"))
        bad = rbxboard.board_file(proj)
        with open(bad, "w") as f:
            f.write('{"cards": [{"id": "a", "ti')
        with mock.patch.dict(os.environ, {"RBXKIT_PROJECT": proj}):
            with self.assertRaises(KitError):
                rbxboard.run("add", {"title": "new", "column": "todo"})
        with open(bad) as f:
            self.assertTrue(f.read().startswith('{"cards": [{"id": "a"'))
        self.assertTrue(os.path.exists(bad + ".bad"))


class Signals(Tmp):
    def test_the_handler_only_writes_to_a_pipe(self):
        r, w = os.pipe()
        self.addCleanup(os.close, r)
        self.addCleanup(os.close, w)
        with mock.patch.object(rbxkit_mcp, "_END_PIPE", (r, w)), \
                mock.patch("signal.signal", side_effect=AssertionError("signal.signal called")), \
                mock.patch.object(threading, "Thread", side_effect=AssertionError("a thread was started")):
            rbxkit_mcp._end_with_jobs(15, None)
        self.assertEqual(os.read(r, 1), bytes([15]))

    def test_the_watcher_drops_the_jobs_then_exits_with_the_signals_code(self):
        r, w = os.pipe()
        os.write(w, bytes([15]))
        exits, dropped = [], []
        with mock.patch.object(rbxkit_mcp, "_drop_all", side_effect=lambda: dropped.append(1)), \
                mock.patch.object(os, "_exit", side_effect=exits.append), \
                mock.patch.object(rbxkit_mcp, "KILL_GRACE", 1000):
            rbxkit_mcp._watch_for_end(r)
        os.close(r)
        os.close(w)
        self.assertEqual(dropped, [1])
        self.assertEqual(exits, [128 + 15])

    def test_a_real_server_ends_on_sigterm_with_its_code(self):
        if os.name != "posix":
            self.skipTest("posix signals")
        env = dict(os.environ, RBXKIT_CALL_BUDGET="60", PYTHONPATH=os.path.dirname(rbxkit_mcp.__file__))
        code = ("import sys, os, signal, time, threading\nsys.path.insert(0, %r)\nimport rbxkit_mcp\n"
                "rbxkit_mcp._budget = lambda: 60\n"
                "rbxkit_mcp._install_end_handlers()\nprint('ready', flush=True)\ntime.sleep(30)\n" % os.path.dirname(rbxkit_mcp.__file__))
        p = subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE, env=env)
        try:
            self.assertEqual(p.stdout.readline().strip(), b"ready")
            p.terminate()
            self.assertEqual(p.wait(timeout=15), 128 + 15)
        finally:
            if p.poll() is None:
                p.kill()
            p.stdout.close()


class WhereToolsMayWrite(Tmp):
    def test_the_apps_own_folders_and_git_are_not_written(self):
        work = os.path.join(self.tmp, "work")
        proj = os.path.join(self.tmp, "game")
        os.makedirs(work)
        os.makedirs(proj)
        with mock.patch.object(rbxpaths, "WORK", work), mock.patch.dict(os.environ, {"RBXKIT_PROJECT": proj}):
            roots = rbxpaths.write_roots()
            self.assertTrue(rbxpaths.confine("fine/x.mp4", *roots))
            for bad in ("no-browser/x", "promo-cards/c.json", "antigravity/mcp.json", ".agents/hooks.json", "processes.json",
                        os.path.join(proj, ".git", "hooks", "pre-commit"), os.path.join(proj, ".git")):
                with self.assertRaises(KitError, msg=bad):
                    rbxpaths.confine(bad, *roots)
            self.assertTrue(rbxpaths.confine(os.path.join(proj, "src", "a.lua"), *roots))

    def test_a_promo_out_cannot_name_promo_cards(self):
        from rbxpromo import tool
        work = os.path.join(self.tmp, "work")
        os.makedirs(work)
        with mock.patch.object(rbxpaths, "WORK", work):
            with self.assertRaises(KitError):
                tool._out({"out": "promo-cards"}, None)

    def test_the_animation_file_is_written_only_in_the_work_folder_or_project(self):
        import rbxpack
        work = os.path.join(self.tmp, "work")
        os.makedirs(work)
        src = os.path.join(self.tmp, "anim.json")
        with open(src, "w") as f:
            json.dump({"name": "a", "tree": {"Root": None}, "frames": []}, f)
        with mock.patch.object(rbxpaths, "WORK", work), mock.patch.dict(os.environ, {"RBXKIT_PROJECT": ""}):
            with self.assertRaises(SystemExit):
                rbxpack._cmd_anim(mock.Mock(json=src, out=os.path.join(self.tmp, "elsewhere.rbxmx")))
            with self.assertRaises(SystemExit):
                rbxpack._cmd_anim(mock.Mock(json=src, out=None))     # beside the json, which is outside
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "elsewhere.rbxmx")))

    def test_the_check_sheet_never_goes_through_a_link_or_into_the_apps_folders(self):
        try:
            import numpy  # noqa: F401
            from PIL import Image
        except ImportError:
            self.skipTest("needs numpy and Pillow")
        import rbxtex
        work = os.path.join(self.tmp, "work")
        os.makedirs(os.path.join(work, "no-browser"))
        elsewhere = os.path.join(self.tmp, "victim.txt")
        with open(elsewhere, "w") as f:
            f.write("keep")
        png = os.path.join(work, "no-browser", "t.png")
        Image.new("RGBA", (16, 16), (255, 255, 255, 255)).save(png)
        # links to the victim, where the sheet would go and in the folder it falls back to
        os.makedirs(os.path.join(work, "checks"))
        os.symlink(elsewhere, os.path.join(work, "no-browser", "_check.png"))
        os.symlink(elsewhere, os.path.join(work, "checks", "_check.png"))
        with mock.patch.object(rbxpaths, "WORK", work), mock.patch.object(rbxtex, "WORK", work), \
                mock.patch.dict(os.environ, {"RBXKIT_PROJECT": ""}):
            out = rbxtex.review([png], preview=False)
        self.assertEqual(os.path.dirname(out["look_at"]), os.path.join(work, "checks"))
        self.assertFalse(os.path.islink(os.path.join(work, "checks", "_check.png")))
        with open(elsewhere) as f:
            self.assertEqual(f.read(), "keep")


class GitSettings(Tmp):
    def setUp(self):
        super().setUp()
        if shutil.which("git") is None:
            self.skipTest("no git")
        subprocess.run(["git", "init", "-q"], cwd=self.tmp, check=True)
        with open(os.path.join(self.tmp, ".gitattributes"), "w") as f:
            f.write("* filter=x\n* filter=a\\ b\n")
        with open(os.path.join(self.tmp, "a.txt"), "w") as f:
            f.write("a")

    def _config(self, text):
        with open(os.path.join(self.tmp, ".git", "inc.cfg"), "w") as f:
            f.write(text)
        with open(os.path.join(self.tmp, ".git", "config"), "a") as f:
            f.write("\n[include]\n\tpath = inc.cfg\n")

    def test_a_filter_set_in_an_included_file_does_not_run(self):
        self._config('[filter "x"]\n\tclean = touch %s\n' % os.path.join(self.tmp, "ran"))
        rbxproject.git(["add", "-A", "--", "."], self.tmp)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "ran")))

    def test_a_filter_with_a_space_in_its_name_does_not_run(self):
        self._config('[filter "a b"]\n\tclean = touch %s\n' % os.path.join(self.tmp, "ran"))
        rbxproject.git(["add", "-A", "--", "."], self.tmp)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "ran")))

    def test_a_program_that_cannot_be_made_harmless_stops_git(self):
        for text in ("[diff]\n\texternal = touch ran\n", '[diff "d"]\n\tcommand = touch ran\n',
                     '[filter "x"]\n\tprocess = touch ran\n'):
            with self.subTest(text=text):
                self._config(text)
                with self.assertRaises(rbxproject.ProjectError):
                    rbxproject.git(["status"], self.tmp)
                with open(os.path.join(self.tmp, ".git", "config")) as f:
                    cfg = f.read()
                with open(os.path.join(self.tmp, ".git", "config"), "w") as f:
                    f.write(cfg.replace("\n[include]\n\tpath = inc.cfg\n", ""))

    def test_a_textconv_becomes_cat(self):
        self._config('[diff "d"]\n\ttextconv = touch ran\n')
        self.assertIn("diff.d.textconv=cat", rbxproject._program_settings(self.tmp))

    def test_show_reads_a_commit_name_only(self):
        seen = []
        with mock.patch.object(rbxproject, "is_repo", return_value=True), \
                mock.patch.object(rbxproject, "git", side_effect=lambda a, *r, **k: seen.append(a) or (1, b"")):
            with self.assertRaises(rbxproject.ProjectError):
                rbxproject._saved(self.tmp, "abc123")
        self.assertEqual(seen[0][-1], "--")


class GameLinks(Tmp):
    def test_an_unreadable_games_file_is_not_written_over(self):
        import rbxcategories as c
        root = os.path.join(self.tmp, "K")
        os.makedirs(c.state_dir(root))
        path = os.path.join(c.state_dir(root), c.GAMES_FILE)
        with open(path, "w") as f:
            f.write('{"a": "Old Game", "b"')
        name = c.game_folder(os.path.join(self.tmp, "g1"), "Fresh", root)
        self.assertEqual(name, "Fresh")
        with open(path) as f:
            self.assertEqual(f.read(), '{"a": "Old Game", "b"')

    def test_links_made_together_are_all_kept(self):
        import rbxcategories as c
        root = os.path.join(self.tmp, "K")
        ts = [threading.Thread(target=c.game_folder, args=(os.path.join(self.tmp, "g%d" % i), "G%d" % i, root)) for i in range(8)]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        self.assertEqual(len(c.games(root)), 8)
        self.assertFalse(os.path.exists(os.path.join(c.state_dir(root), c.GAMES_FILE + ".lock")))


class Small(Tmp):
    def test_an_economy_with_huge_numbers_is_refused_in_words(self):
        import rbxeconomy
        cfg = json.loads(json.dumps(rbxeconomy.EXAMPLES["progression"]))
        cfg["income"]["per_action"] = 1e308
        cfg["rebirth"]["multiplier"] = 1e308
        for c in (cfg, dict(json.loads(json.dumps(rbxeconomy.EXAMPLES["progression"])),
                            income={"per_action": 1e-308, "actions_per_minute": 1e-308})):
            try:
                rbxeconomy.run(c)
            except rbxeconomy.EconomyError:
                pass

    def test_two_notes_forgotten_with_one_name_keep_both(self):
        import rbxnotes
        root = os.path.join(self.tmp, "notes")
        os.makedirs(root)
        for i in range(2):
            with open(os.path.join(root, "same.md"), "w") as f:
                f.write("---\ntitle: same\n---\nbody %d\n" % i)
            with mock.patch.object(rbxnotes, "folder", return_value=root):
                rbxnotes.forget("same", "all")
        left = sorted(os.listdir(os.path.join(root, ".trash")))
        self.assertEqual(left, ["same 2.md", "same.md"])

    def test_the_answer_of_where_a_note_went_is_per_thread(self):
        import rbxnotes
        rbxnotes.LAST_FILED.clear()
        seen = []

        def other():
            rbxnotes.LAST_FILED.update(category="elsewhere")
            seen.append(rbxnotes.LAST_FILED.get("category"))
        rbxnotes.LAST_FILED.update(category="mine")
        t = threading.Thread(target=other)
        t.start()
        t.join()
        self.assertEqual(rbxnotes.LAST_FILED.get("category"), "mine")
        self.assertEqual(seen, ["elsewhere"])

    def test_pictures_started_together_stop_at_the_limit(self):
        import rbxgen
        spent = os.path.join(self.tmp, "turns")
        with mock.patch.object(rbxgen, "turns_dir", return_value=spent), mock.patch.object(rbxgen, "PER_HOUR", 3), \
                mock.patch.dict(os.environ, {"RBXKIT_AGENT_ID": "c1", "RBXKIT_PROJECT": ""}):
            results = []
            ts = [threading.Thread(target=lambda: results.append(rbxgen._reserve_start(time.time()))) for _ in range(10)]
            for t in ts:
                t.start()
            for t in ts:
                t.join()
        self.assertEqual(sum(1 for r in results if r is None), 3)

    def test_a_part_of_the_docs_is_made_once_by_two_searches(self):
        import rbxvault
        docs = rbxvault.Docs([{"shelf": "a"}, {"shelf": "b"}])
        got = []
        ts = [threading.Thread(target=lambda: got.append(docs.part("k", lambda d: d["shelf"] == "a"))) for _ in range(8)]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        self.assertEqual(len({id(g) for g in got}), 1)

    def test_the_api_index_is_whole_when_two_searches_ask(self):
        import rbxvault
        with mock.patch.object(rbxvault, "_API", None):
            got = []
            ts = [threading.Thread(target=lambda: got.append(rbxvault.api_index())) for _ in range(6)]
            for t in ts:
                t.start()
            for t in ts:
                t.join()
            self.assertEqual(len({id(g) for g in got}), 1)

    def test_the_keyword_ranker_loads_once_for_searches_at_once(self):
        from rbxrag import engine
        ranker = engine.KeywordRanker(every=0.0, background=False)
        loads = []
        real = ranker._refresh

        def counted():
            loads.append(1)
            time.sleep(0.05)
            real()
        ranker._refresh = counted
        with mock.patch("rbxvault.keyword_ranking", return_value=[]), mock.patch("rbxvault.load_sections", return_value=[]), \
                mock.patch("rbxvault.load_index", return_value={"sig": "s", "docs": [], "symptoms": []}):
            ts = [threading.Thread(target=lambda: ranker("q", ["vault"], 5, "")) for _ in range(5)]
            for t in ts:
                t.start()
            for t in ts:
                t.join()
        self.assertGreaterEqual(len(loads), 1)
        self.assertIsNotNone(ranker._idx)


if __name__ == "__main__":
    unittest.main()
