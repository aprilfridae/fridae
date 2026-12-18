"""Open-ended Style Guides, auto-learning, and YouTube/Instagram/TikTok Connections & Scheduling tests."""
import json
import os
import shutil
import tempfile
import unittest
from datetime import datetime, timezone
from unittest import mock

import _paths  # noqa: F401
import rbxkit_mcp
from rbxpromo import guides, publish


class StyleGuidesTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.mkdtemp(prefix="sg ")
        self.addCleanup(shutil.rmtree, self.work, True)

    def test_create_from_tiktok_references_and_auto_learn(self):
        with mock.patch("rbxpaths.WORK", self.work):
            g = guides.create_from_references(
                name="Motif Moody Teasers",
                prompt="Slow moody synth cuts with breathing room",
                references=[
                    "https://www.tiktok.com/@analog.frames/video/741928371",
                    "https://www.instagram.com/reel/C8xDemo123/",
                ],
                probe_network=False,
            )
            self.assertEqual(g["name"], "Motif Moody Teasers")
            self.assertEqual(len(g["references"]), 2)
            self.assertEqual(g["references"][0]["kind"], "tiktok")
            self.assertIn("@analog.frames", g["references"][0]["label"])
            self.assertIn("thinking", g["rules"]["voice"])

            # Auto-learn refines guide and increments count
            updated = guides.learn_from_short(
                g["id"],
                lesson="Hold album artwork 0.8s before waveform drop",
                rules_patch={"hook": "0.8s silent cover hold before drop"},
                source_title="Launch teaser",
            )
            self.assertEqual(updated["learned_from_count"], 3)
            self.assertEqual(updated["rules"]["hook"], "0.8s silent cover hold before drop")
            self.assertTrue(any("0.8s" in l for l in updated["recent_lessons"]))

            # Readable INDEX.md generated alongside JSON
            idx_path = os.path.join(guides.guides_dir(), "INDEX.md")
            self.assertTrue(os.path.isfile(idx_path))
            with open(idx_path, encoding="utf-8") as fh:
                self.assertIn("Motif Moody Teasers", fh.read())

            # MCP tool roundtrip
            listed = rbxkit_mcp.handle({
                "method": "tools/call",
                "params": {"name": "rbx_promo", "arguments": {"action": "guide_list"}},
            })
            self.assertFalse(listed["isError"])
            self.assertEqual(json.loads(listed["content"][0]["text"])["guides"][0]["id"], g["id"])

            # Delete cleanly
            self.assertTrue(guides.delete_guide(g["id"]))
            self.assertEqual(guides.list_guides(), [])


class SocialConnectionsAndScheduleTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.mkdtemp(prefix="pub ")
        self.addCleanup(shutil.rmtree, self.work, True)
        self.conns_file = os.path.join(self.work, "shorts-connections.json")
        self.video = os.path.join(self.work, "teaser.mp4")
        with open(self.video, "wb") as f:
            f.write(b"\x00\x00\x00\x18ftypmp42")

    def _write_conns(self, platforms):
        with open(self.conns_file, "w", encoding="utf-8") as f:
            json.dump({"platforms": platforms}, f)

    def test_connections_mask_tokens_and_report_honest_scheduling_modes(self):
        self._write_conns({
            "youtube": {"connected": True, "handle": "@fridaestudios", "access_token": "ya29.secret"},
            "instagram": {"connected": True, "handle": "@motif.audio", "ig_user_id": "1784", "access_token": "IG.secret"},
        })
        with mock.patch("rbxpaths.WORK", self.work), mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            conns = publish.list_connections()
        serialized = json.dumps(conns)
        self.assertNotIn("ya29.secret", serialized)
        self.assertNotIn("IG.secret", serialized)
        by_p = {c["platform"]: c for c in conns}
        self.assertEqual(by_p["youtube"]["schedule_mode"], "native_api")
        self.assertTrue(by_p["youtube"]["connected"])
        self.assertEqual(by_p["instagram"]["schedule_mode"], "fridae_scheduler")
        self.assertFalse(by_p["tiktok"]["connected"])

    def test_schedule_youtube_native_and_run_due_instagram_and_tiktok(self):
        self._write_conns({
            "youtube": {"connected": True, "handle": "@fridaestudios", "access_token": "ya29.tok"},
            "instagram": {"connected": True, "handle": "@motif.audio", "ig_user_id": "1784", "access_token": "ig.tok"},
            "tiktok": {"connected": True, "handle": "@fridae.tt", "access_token": "tt.tok"},
        })
        with mock.patch("rbxpaths.WORK", self.work), \
                mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            # YouTube calls native upload immediately with publishAt
            with mock.patch.object(publish, "upload_youtube", return_value={"remote_id": "yt123", "mode": "native_api"}) as yt_up:
                yt = publish.schedule_short(
                    platform="youtube",
                    publish_at="2026-12-20T17:00:00-08:00",
                    video_path=self.video,
                    title="Meet Motif",
                    caption="New teaser #shorts",
                )
            yt_up.assert_called_once()
            self.assertEqual(yt["status"], "scheduled")
            self.assertEqual(yt["remote_id"], "yt123")
            self.assertEqual(yt["publish_at"], "2026-12-21T01:00:00Z")

            # Instagram & TikTok queue for Fridae background scheduler
            ig = publish.schedule_short(
                platform="instagram",
                publish_at="2026-12-18T10:00:00Z",
                video_path=self.video,
                video_url="https://cdn.example.com/teaser.mp4",
                caption="Meet Motif Reel",
            )
            tt = publish.schedule_short(
                platform="tiktok",
                publish_at="2026-12-18T10:05:00Z",
                video_path=self.video,
                title="Meet Motif TikTok",
                tiktok_mode="inbox",
            )
            self.assertEqual(ig["status"], "queued")
            self.assertEqual(tt["status"], "queued")

            # Before due time: nothing runs
            early = publish.run_due_schedules(datetime(2026, 12, 18, 9, 0, tzinfo=timezone.utc))
            self.assertEqual(early["ran"], [])

            # At due time: Instagram & TikTok publish
            with mock.patch.object(publish, "upload_instagram", return_value={"remote_id": "ig99", "mode": "fridae_scheduler"}) as ig_up, \
                    mock.patch.object(publish, "upload_tiktok", return_value={"remote_id": "tt77", "mode": "tiktok_inbox"}) as tt_up:
                due = publish.run_due_schedules(datetime(2026, 12, 18, 11, 0, tzinfo=timezone.utc))
            ig_up.assert_called_once()
            tt_up.assert_called_once()
            self.assertEqual(len(due["ran"]), 2)
            self.assertTrue(all(r["status"] == "published" for r in due["ran"]))

            # Cancel YouTube item
            self.assertTrue(publish.cancel_scheduled(yt["id"]))


if __name__ == "__main__":
    unittest.main()
