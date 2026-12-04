"""Focused unit tests for rbxresearch, rbxvideo, rbxboard, and rbxpromo fixes."""
import argparse
import io
import json
import os
import sys
import tempfile
import threading
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "python"))

import rbxboard
import rbxpaths
import rbxresearch
import rbxvideo
from rbxpromo import engine as promo_engine


def _sample_snap(median_likes=None):
    return {
        "date": "2026-12-03",
        "games_seen": 1,
        "details_for": 1,
        "players_in_top": 1200,
        "median_likes": median_likes,
        "genres": [],
        "signals": [],
        "rising": [],
        "charts": {
            "top-playing-now": {
                "name": "Top Playing Now",
                "games": [],
            }
        },
    }


class ResearchFixesTests(unittest.TestCase):
    def test_digest_guards_none_median_likes(self):
        out = rbxresearch.digest(_sample_snap(median_likes=None))
        self.assertIn("median like ratio ?%", out)
        self.assertNotIn("None%", out)

    def test_cmd_calls_snapshot_once_with_out(self):
        snap = _sample_snap(median_likes=88)
        with tempfile.TemporaryDirectory() as tmp:
            out_path = os.path.join(tmp, "snap.json")
            args = argparse.Namespace(action="snapshot", chart=None, out=out_path)
            with mock.patch.object(rbxresearch, "snapshot", return_value=snap) as m_snap, \
                 mock.patch("sys.stdout", new_callable=io.StringIO):
                rbxresearch._cmd(args)
            self.assertEqual(m_snap.call_count, 1)
            with open(out_path, encoding="utf-8") as f:
                self.assertEqual(json.load(f)["median_likes"], 88)


class VideoConfineTests(unittest.TestCase):
    def test_frames_confines_dotdot_stem_inside_work_video(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake_meta = {"file": "...mp4", "width": 100, "height": 100, "fps": 30, "frames": 10, "duration": 1.0}

            class FakeCap:
                def set(self, *a, **kw):
                    pass
                def read(self):
                    return False, None
                def release(self):
                    pass

            created = []
            real_makedirs = os.makedirs

            def spy_makedirs(p, exist_ok=False):
                created.append(p)
                return real_makedirs(p, exist_ok=exist_ok)

            with mock.patch.object(rbxvideo, "WORK", tmp), \
                 mock.patch.object(rbxvideo, "info", return_value=fake_meta), \
                 mock.patch.object(rbxvideo, "_open", return_value=(mock.MagicMock(), FakeCap())), \
                 mock.patch("os.makedirs", side_effect=spy_makedirs):
                with self.assertRaises(SystemExit):
                    rbxvideo.frames("...mp4", count=1)

            self.assertTrue(created)
            video_root = os.path.realpath(os.path.join(tmp, "video"))
            target = os.path.realpath(created[0])
            self.assertTrue(rbxpaths.is_inside(target, video_root))
            self.assertNotEqual(target, os.path.realpath(tmp))


class BoardValidationTests(unittest.TestCase):
    def test_malformed_inputs_rejected_or_coerced(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(rbxpaths.KitError):
                rbxboard.run("add", {"project": tmp, "title": ["bad", "type"]})
            with self.assertRaises(rbxpaths.KitError):
                rbxboard.run("add", {"project": tmp, "title": "Valid", "note": {"bad": 1}})
            # numeric title/note coerced cleanly
            res = rbxboard.run("add", {"project": tmp, "title": 123, "note": 456})
            self.assertIn("123", res)
            self.assertIn("456", res)

    def test_malformed_card_dicts_do_not_crash(self):
        with tempfile.TemporaryDirectory() as tmp:
            rbxboard.save(tmp, {"cards": [
                "not-a-dict",
                {"column": "doing"},  # missing id and title
                {"id": "abc123", "column": "todo", "title": "Real card"},
            ]})
            listing = rbxboard.run("list", {"project": tmp})
            self.assertIn("[?] (untitled)", listing)
            self.assertIn("[abc123] Real card", listing)
            # _find skips non-dicts and cards missing id without KeyError
            moved = rbxboard.run("move", {"project": tmp, "id": "abc123", "column": "done"})
            self.assertIn("Card [abc123] is now in Done", moved)


class PromoLockAndTempTests(unittest.TestCase):
    def test_lock_guard_prevents_concurrent_take(self):
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.object(promo_engine, "engine_dir", return_value=tmp):
                promo_engine._LOCK_MINE = None
                promo_engine._take_lock()
                try:
                    errors = []

                    def worker():
                        try:
                            promo_engine._take_lock()
                        except promo_engine.EngineError as e:
                            errors.append(e)

                    t = threading.Thread(target=worker)
                    t.start()
                    t.join(timeout=5)
                    self.assertEqual(len(errors), 1)
                    self.assertIn("already being installed", str(errors[0]))
                finally:
                    promo_engine._drop_lock()
                self.assertIsNone(promo_engine._LOCK_MINE)
                self.assertFalse(os.path.exists(os.path.join(tmp, ".install.lock")))

    def test_stale_lock_is_broken(self):
        with tempfile.TemporaryDirectory() as tmp:
            lock_path = os.path.join(tmp, ".install.lock")
            with open(lock_path, "w", encoding="utf-8") as f:
                json.dump({"pid": 99999999, "started": 0, "token": "dead"}, f)
            with mock.patch.object(promo_engine, "engine_dir", return_value=tmp), \
                 mock.patch.object(promo_engine, "_pid_alive", return_value=False):
                promo_engine._LOCK_MINE = None
                promo_engine._take_lock()
                try:
                    self.assertIsNotNone(promo_engine._LOCK_MINE)
                finally:
                    promo_engine._drop_lock()


if __name__ == "__main__":
    unittest.main()
