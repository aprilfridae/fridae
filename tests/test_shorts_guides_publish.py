"""Explicit-save Style Guides, multi-account YouTube/Instagram/TikTok Connections, Scheduling & Stats tests."""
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

    def test_explicit_save_style_guide_receipt_delete_and_restore(self):
        with mock.patch("rbxpaths.WORK", self.work), mock.patch.dict(os.environ, {"RBXKIT_AGENT_ID": "c-tide"}):
            g = guides.create_from_references(
                name="Quiet travel",
                prompt="Slow moody synth cuts with breathing room",
                references=[
                    "https://www.tiktok.com/@analog.frames/video/741928371",
                    "https://www.instagram.com/reel/C8xDemo123/",
                ],
                probe_network=False,
                saved_from="Where the tide turns",
                emit_receipt=True,
            )
            self.assertEqual(g["name"], "Quiet travel")
            self.assertFalse(g["auto_learn"])
            self.assertEqual(g["saved_from"], "Where the tide turns")
            self.assertGreater(g["saved_at"], 0)
            self.assertEqual(len(g["references"]), 2)
            self.assertEqual(g["references"][0]["kind"], "tiktok")
            self.assertIn("@analog.frames", g["references"][0]["label"])
            self.assertIn("thinking", g["rules"]["voice"])

            # Receipt written for Rust watcher to emit chat receipt card
            receipt_path = os.path.join(guides.guides_dir(), ".receipts", f"{g['id']}.json")
            self.assertTrue(os.path.isfile(receipt_path))
            with open(receipt_path, encoding="utf-8") as fh:
                rc = json.load(fh)
            self.assertEqual(rc["agent"], "c-tide")
            self.assertEqual(rc["id"], g["id"])

            # Non-explicit auto-learn is skipped when auto_learn is false
            untouched = guides.learn_from_short(g["id"], lesson="Should not auto-apply", explicit=False)
            self.assertEqual(untouched["learned_from_count"], g["learned_from_count"])

            # Explicit update refines guide
            updated = guides.learn_from_short(
                g["id"],
                lesson="Hold album artwork 0.8s before waveform drop",
                rules_patch={"hook": "0.8s silent cover hold before drop"},
                source_title="Launch teaser",
                explicit=True,
            )
            self.assertEqual(updated["learned_from_count"], 3)
            self.assertEqual(updated["rules"]["hook"], "0.8s silent cover hold before drop")
            self.assertTrue(any("0.8s" in l for l in updated["recent_lessons"]))

            # Readable INDEX.md generated alongside JSON
            idx_path = os.path.join(guides.guides_dir(), "INDEX.md")
            self.assertTrue(os.path.isfile(idx_path))
            with open(idx_path, encoding="utf-8") as fh:
                self.assertIn("Quiet travel", fh.read())

            # MCP tool roundtrip
            listed = rbxkit_mcp.handle({
                "method": "tools/call",
                "params": {"name": "rbx_promo", "arguments": {"action": "guide_list"}},
            })
            self.assertFalse(listed["isError"])
            self.assertEqual(json.loads(listed["content"][0]["text"])["guides"][0]["id"], g["id"])

            # Soft-delete and restore cleanly
            self.assertTrue(guides.delete_guide(g["id"]))
            self.assertEqual(guides.list_guides(), [])
            restored = guides.restore_guide(g["id"])
            self.assertIsNotNone(restored)
            self.assertEqual(restored["name"], "Quiet travel")
            self.assertEqual(len(guides.list_guides()), 1)


class SocialConnectionsAndScheduleTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.mkdtemp(prefix="pub ")
        self.addCleanup(shutil.rmtree, self.work, True)
        self.conns_file = os.path.join(self.work, "shorts-connections.json")
        self.video = os.path.join(self.work, "teaser.mp4")
        with open(self.video, "wb") as f:
            f.write(b"\x00\x00\x00\x18ftypmp42")

    def _write_accounts(self, accounts):
        with open(self.conns_file, "w", encoding="utf-8") as f:
            json.dump({"accounts": accounts}, f)

    def _write_legacy_conns(self, platforms):
        with open(self.conns_file, "w", encoding="utf-8") as f:
            json.dump({"platforms": platforms}, f)

    def test_connections_mask_tokens_and_support_multi_account_and_legacy(self):
        self._write_legacy_conns({
            "youtube": {"connected": True, "handle": "@fridaestudios", "access_token": "ya29.secret"},
            "instagram": {"connected": True, "handle": "@motif.audio", "ig_user_id": "1784", "access_token": "IG.secret"},
        })
        with mock.patch("rbxpaths.WORK", self.work), mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            conns = publish.list_connections()
        serialized = json.dumps(conns)
        self.assertNotIn("ya29.secret", serialized)
        self.assertNotIn("IG.secret", serialized)
        self.assertEqual(len(conns), 2)
        by_p = {c["platform"]: c for c in conns}
        self.assertEqual(by_p["youtube"]["schedule_mode"], "native_api")
        self.assertTrue(by_p["youtube"]["connected"])
        self.assertEqual(by_p["instagram"]["schedule_mode"], "fridae_scheduler")

        # Multi-account format: two YouTube channels
        self._write_accounts([
            {"id": "yt-1", "platform": "youtube", "connected": True, "handle": "@fieldnotes", "access_token": "tok1"},
            {"id": "yt-2", "platform": "youtube", "connected": True, "handle": "@slowatlas", "access_token": "tok2"},
        ])
        with mock.patch("rbxpaths.WORK", self.work), mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            multi = publish.list_connections()
        self.assertEqual([c["id"] for c in multi], ["yt-1", "yt-2"])
        self.assertNotIn("tok1", json.dumps(multi))
        self.assertNotIn("tok2", json.dumps(multi))

    def test_schedule_multi_account_run_due_and_refresh_stats(self):
        self._write_accounts([
            {"id": "yt-field", "platform": "youtube", "connected": True, "handle": "@fieldnotes", "access_token": "ya29.tok"},
            {"id": "ig-field", "platform": "instagram", "connected": True, "handle": "@field.notes", "ig_user_id": "1784", "access_token": "ig.tok"},
            {"id": "tt-field", "platform": "tiktok", "connected": True, "handle": "@fieldnotes", "access_token": "tt.tok"},
            {"id": "tt-exp", "platform": "tiktok", "connected": True, "handle": "@afterhours", "access_token": "expired.tok"},
        ])
        with mock.patch("rbxpaths.WORK", self.work), \
                mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            # YouTube calls native upload immediately with publishAt
            with mock.patch.object(publish, "upload_youtube", return_value={"remote_id": "yt123", "mode": "native_api"}) as yt_up:
                yt = publish.schedule_short(
                    account="yt-field",
                    publish_at="2026-12-20T17:00:00-08:00",
                    short_id="short-1",
                    video_path=self.video,
                    title="Meet Motif",
                    caption="New teaser #shorts",
                )
            yt_up.assert_called_once()
            self.assertEqual(yt["status"], "scheduled")
            self.assertEqual(yt["account"], "yt-field")
            self.assertEqual(yt["remote_id"], "yt123")
            self.assertEqual(yt["publish_at"], "2026-12-21T01:00:00Z")

            # Instagram & TikTok schedule with canonical "scheduled" status
            ig = publish.schedule_short(
                account="ig-field",
                publish_at="2026-12-18T10:00:00Z",
                short_id="short-1",
                video_path=self.video,
                video_url="https://cdn.example.com/teaser.mp4",
                caption="Meet Motif Reel",
            )
            tt = publish.schedule_short(
                account="tt-field",
                publish_at="2026-12-18T10:05:00Z",
                short_id="short-1",
                video_path=self.video,
                title="Meet Motif TikTok",
                tiktok_mode="direct",
            )
            tt_bad = publish.schedule_short(
                account="tt-exp",
                publish_at="2026-12-18T10:06:00Z",
                short_id="short-1",
                video_path=self.video,
                title="Meet Motif TikTok",
                tiktok_mode="direct",
            )
            self.assertEqual(ig["status"], "scheduled")
            self.assertEqual(tt["status"], "scheduled")

            # Before due time: nothing runs
            early = publish.run_due_schedules(datetime(2026, 12, 18, 9, 0, tzinfo=timezone.utc))
            self.assertEqual(early["ran"], [])

            # At due time: IG & TikTok post, expired TikTok marks account expired
            def fake_tt(vpath, title, tok, mode="inbox"):
                if tok == "expired.tok":
                    raise publish._AuthExpiredError("HTTP 401: invalid token")
                return {"remote_id": "tt77", "mode": f"tiktok_{mode}"}

            with mock.patch.object(publish, "upload_instagram", return_value={"remote_id": "ig99", "mode": "fridae_scheduler"}) as ig_up, \
                    mock.patch.object(publish, "upload_tiktok", side_effect=fake_tt):
                due = publish.run_due_schedules(datetime(2026, 12, 18, 11, 0, tzinfo=timezone.utc))
            ig_up.assert_called_once()
            self.assertEqual(len(due["ran"]), 3)
            by_acct = {r["account"]: r for r in due["ran"]}
            self.assertEqual(by_acct["ig-field"]["status"], "posted")
            self.assertEqual(by_acct["tt-field"]["status"], "posted")
            self.assertEqual(by_acct["tt-exp"]["status"], "failed")
            self.assertEqual(due["expired_accounts"], ["tt-exp"])

            # Expired flag persisted on account
            conns_after = {c["id"]: c for c in publish.list_connections()}
            self.assertTrue(conns_after["tt-exp"]["expired"])

            # Refresh stats pulls live counts and updates schedules + stats.json
            with mock.patch.object(publish, "fetch_instagram_stats", return_value={"ig99": {"views": 1200, "likes": 88, "comments": 9, "shares": 14}}), \
                    mock.patch.object(publish, "fetch_tiktok_stats", return_value={"tt77": {"views": 3400, "likes": 240, "comments": 19, "shares": 31}}):
                ref = publish.refresh_stats()
            self.assertTrue(ref["ok"])
            self.assertEqual(ref["updated"], 2)
            sched_after = {x["account"]: x for x in publish.list_scheduled()}
            self.assertEqual(sched_after["ig-field"]["stats"]["views"], 1200)
            self.assertEqual(sched_after["tt-field"]["stats"]["likes"], 240)
            checked, stat_rows = publish._load_stats_unlocked()
            self.assertGreater(checked, 0)
            ig_views = sum(r["views"] for r in stat_rows if r["account"] == "ig-field")
            tt_views = sum(r["views"] for r in stat_rows if r["account"] == "tt-field")
            self.assertEqual(ig_views, 1200)
            self.assertEqual(tt_views, 3400)

            # Cancel YouTube item
            self.assertTrue(publish.cancel_scheduled(yt["id"]))
            self.assertEqual(tt_bad["account"], "tt-exp")

    def test_removed_account_id_never_falls_back_to_another_same_platform_account(self):
        self._write_accounts([
            {"id": "yt-other", "platform": "youtube", "connected": True, "handle": "@other", "access_token": "tok-other"},
        ])
        with mock.patch("rbxpaths.WORK", self.work), \
                mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            with self.assertRaises(ValueError) as ctx:
                publish.schedule_short(
                    account="yt-removed",
                    platform="youtube",
                    publish_at="2026-12-20T18:00:00Z",
                    short_id="short-x",
                    video_path=self.video,
                    title="Should fail",
                )
            self.assertIn("not connected", str(ctx.exception).lower())

    def test_private_json_writes_0600_and_run_due_merges_concurrent_writes(self):
        self._write_accounts([
            {"id": "tt-1", "platform": "tiktok", "connected": True, "handle": "@one", "access_token": "tok1"},
            {"id": "tt-2", "platform": "tiktok", "connected": True, "handle": "@two", "access_token": "tok2"},
        ])
        with mock.patch("rbxpaths.WORK", self.work), \
                mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            # Saving connections via _write_private_json must enforce 0600 on POSIX
            accounts, deleted = publish._load_conn_store_unlocked()
            publish._write_private_json(self.conns_file, {"accounts": accounts, "deleted": deleted})
            if os.name == "posix":
                self.assertEqual(os.stat(self.conns_file).st_mode & 0o777, 0o600)

            due_item = publish.schedule_short(
                account="tt-1",
                publish_at="2026-12-18T10:00:00Z",
                short_id="s-due",
                video_path=self.video,
                title="Due short",
                tiktok_mode="direct",
            )

            # Simulate another process/request appending a new scheduled item while upload_tiktok is in flight
            def upload_with_concurrent_append(vpath, title, tok, mode="inbox"):
                publish.schedule_short(
                    account="tt-2",
                    publish_at="2026-12-25T10:00:00Z",
                    short_id="s-concurrent",
                    video_path=self.video,
                    title="Concurrent short",
                    tiktok_mode="direct",
                )
                return {"remote_id": "tt-ok-1", "mode": "tiktok_direct"}

            with mock.patch.object(publish, "upload_tiktok", side_effect=upload_with_concurrent_append):
                res = publish.run_due_schedules(datetime(2026, 12, 18, 11, 0, tzinfo=timezone.utc))
            self.assertEqual(len(res["ran"]), 1)
            self.assertEqual(res["ran"][0]["status"], "posted")
            after = {x["short_id"]: x for x in publish.list_scheduled()}
            self.assertIn("s-concurrent", after, "concurrently added schedule row must survive run_due merge")
            self.assertEqual(after["s-due"]["id"], due_item["id"])
            self.assertEqual(after["s-due"]["status"], "posted")

    def test_instagram_resumable_local_upload_uses_bearer_auth_without_token_in_url(self):
        seen_reqs = []

        class FakeResp:
            status = 200
            headers: dict = {}

            def __init__(self, body):
                self._b = json.dumps(body).encode("utf-8")

            def read(self):
                return self._b

            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

        def fake_urlopen(req, timeout=None):
            url = req.full_url
            headers = {k.lower(): v for k, v in req.header_items()}
            seen_reqs.append((url, headers))
            self.assertNotIn("ig.secret.token", url, "access token must never appear in query URL")
            expected_auth = "OAuth ig.secret.token" if "rupload.facebook.com" in url else "Bearer ig.secret.token"
            self.assertEqual(headers.get("authorization"), expected_auth)
            if url.endswith("/media"):
                return FakeResp({"id": "cont-1", "uri": "https://rupload.facebook.com/ig-api-upload/v21.0/cont-1"})
            if "rupload.facebook.com" in url:
                return FakeResp({"success": True})
            if "fields=status_code" in url:
                return FakeResp({"status_code": "FINISHED"})
            if url.endswith("/media_publish"):
                return FakeResp({"id": "ig-live-42"})
            raise AssertionError(f"Unexpected URL: {url}")

        with mock.patch.object(publish.urllib.request, "urlopen", side_effect=fake_urlopen):
            out = publish.upload_instagram(
                video_url="",
                caption="Hello Reels",
                ig_user_id="178414000",
                access_token="ig.secret.token",
                video_path=self.video,
            )
        self.assertEqual(out["remote_id"], "ig-live-42")
        self.assertTrue(any("rupload.facebook.com" in u for u, _ in seen_reqs))

    def test_run_due_uploads_future_youtube_native_schedule_and_stats_batches(self):
        self._write_accounts([
            {"id": "yt-1", "platform": "youtube", "connected": True, "handle": "@chan1", "access_token": "yt.tok"},
        ])
        with mock.patch("rbxpaths.WORK", self.work), \
                mock.patch.dict(os.environ, {"FRIDAE_SHORTS_CONNECTIONS_FILE": self.conns_file}):
            # Seed a future YouTube row written by Rust (no remote_id yet)
            publish._save_schedules_unlocked([{
                "id": "sch-yt-future",
                "short_id": "s-yt",
                "short_title": "Future YT",
                "title": "Future YT",
                "video_path": self.video,
                "platform": "youtube",
                "account": "yt-1",
                "handle": "@chan1",
                "publish_at": "2026-12-25T15:00:00Z",
                "mode": "native_api",
                "status": "scheduled",
                "remote_id": "",
            }])
            with mock.patch.object(publish, "upload_youtube", return_value={"remote_id": "yt-native-9", "mode": "native_api"}) as yt_up:
                out = publish.run_due_schedules(datetime(2026, 12, 18, 12, 0, tzinfo=timezone.utc))
            yt_up.assert_called_once()
            self.assertEqual(len(out["ran"]), 1)
            self.assertEqual(out["ran"][0]["status"], "scheduled")
            stored = publish.list_scheduled()
            self.assertEqual(stored[0]["remote_id"], "yt-native-9")

            # Verify stats batching: 65 YouTube IDs -> 2 requests; 45 TikTok IDs -> 3 requests
            yt_calls = []
            tt_calls = []

            class FakeResp:
                status = 200
                headers: dict = {}

                def __init__(self, body):
                    self._b = json.dumps(body).encode("utf-8")

                def read(self):
                    return self._b

                def __enter__(self):
                    return self

                def __exit__(self, *a):
                    return False

            def fake_urlopen(req, timeout=None):
                url = req.full_url
                if "googleapis.com/youtube" in url:
                    yt_calls.append(url)
                    return FakeResp({"items": []})
                if "open.tiktokapis.com" in url:
                    tt_calls.append(json.loads(req.data.decode("utf-8")))
                    return FakeResp({"data": {"videos": []}})
                raise AssertionError(url)

            with mock.patch.object(publish.urllib.request, "urlopen", side_effect=fake_urlopen):
                publish.fetch_youtube_stats([f"v{i}" for i in range(65)], "yt.tok")
                publish.fetch_tiktok_stats([f"t{i}" for i in range(45)], "tt.tok")
            self.assertEqual(len(yt_calls), 2)
            self.assertEqual(len(tt_calls), 3)
            self.assertEqual(len(tt_calls[0]["filters"]["video_ids"]), 20)
            self.assertEqual(len(tt_calls[2]["filters"]["video_ids"]), 5)

    def test_render_module_never_auto_learns_style_guides(self):
        render_py = os.path.join(os.path.dirname(guides.__file__), "render.py")
        with open(render_py, encoding="utf-8") as fh:
            src = fh.read()
        self.assertNotIn("learn_from_short", src)


if __name__ == "__main__":
    unittest.main()
