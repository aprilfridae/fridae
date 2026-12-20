"""Production storage contract. No renderer, voice model or network required."""
import concurrent.futures
import copy
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import _paths
from rbxpromo.production import (Busy, Cancelled, ProductionStore, StaleRevision,
                                 cache_key, export_lock, speech_key)


PLAN = {"schema": "explainer/1", "entities": [{"id": "wheel", "spokes": 8}],
        "beats": [{"id": "freeze", "say": "Still."}],
        "claims": [{"id": "c", "support": "360 / 8 = 45°"}]}


def build(folder, cancelled):
    (folder / "take.wav").write_bytes(b"audio")
    return {"timing": [0, 12]}


class ProductionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        # Isolate the host export lock from real renders and other test workers.
        for patch in (mock.patch.object(tempfile, "tempdir", tmp.name),
                      mock.patch.dict(os.environ, TMPDIR=tmp.name, TEMP=tmp.name, TMP=tmp.name)):
            patch.start()
            self.addCleanup(patch.stop)
        self.store = ProductionStore(self.root, "project/chat")
        self.record = self.store.create("req", PLAN, style={"ink": "#abc"},
                                        voice={"seed": 2}, renderer="v1")
        self.pid = self.record["production_id"]

    def reopen(self):
        return ProductionStore(self.root, "project/chat")

    def test_snapshot_request_scope_and_ownership(self):
        self.record["plan"].clear()
        saved = self.reopen().get(self.pid)
        self.assertEqual(saved["plan"], PLAN)
        self.assertEqual(saved["claims"], PLAN["claims"])
        self.assertEqual(saved["status"], "queued")
        self.assertEqual(self.store.create("req", PLAN)["production_id"], self.pid)
        other = ProductionStore(self.root, "other")
        self.assertNotEqual(other.create("req", PLAN)["production_id"], self.pid)
        with self.assertRaises(KeyError):
            other.get(self.pid)
        with self.assertRaises(KeyError):
            other.cancel(self.pid, 1)
        with self.assertRaises(KeyError):
            other.patch(self.pid, 1, "edit", entities={"wheel": {"spokes": 9}})
        with self.assertRaises(KeyError):
            with other.run(self.pid, 1):
                self.fail()
        with self.assertRaises(KeyError):
            self.store.get("../../outside")
        with self.assertRaises(ValueError):
            ProductionStore(self.root, "")

    def test_concurrent_duplicate_and_competing_edits(self):
        def create(_):
            return self.reopen().create("new", PLAN)["production_id"]

        def patch(n):
            try:
                return self.reopen().patch(self.pid, 1, str(n), entities={"wheel": {"spokes": n}})
            except StaleRevision:
                return None

        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            self.assertEqual(len(set(pool.map(create, range(8)))), 1)
            self.assertEqual(sum(bool(r) for r in pool.map(patch, range(4, 8))), 1)
        self.assertEqual(self.store.get(self.pid)["revision"], 2)

    def test_failed_edits_and_invalid_snapshots_leave_head_unchanged(self):
        for plan in ({"label": "x" * (1024 * 1024)}, {"speed": float("inf")}):
            with self.assertRaises(ValueError):
                self.store.revise(self.pid, 1, "bad", plan)
        with self.assertRaises(ValueError):
            self.store.patch(self.pid, 1, "bad", entities={})
        self.assertEqual(self.store.get(self.pid), self.record)

    def test_revision_preserves_previous_output_after_workspace_move(self):
        with self.store.run(self.pid, 1) as run:
            run.stage("speech", "a", build)
        self.store.patch(self.pid, 1, "edit", entities={"wheel": {"spokes": 7}})
        moved = self.root / "relocated"
        moved.mkdir()
        for path in self.root.iterdir():
            if path != moved:
                path.rename(moved / path.name)
        store = ProductionStore(moved, "project/chat")
        store.cleanup(self.pid)
        path = store.artifact(self.pid, 1, "speech", "take.wav")
        self.assertEqual(path.read_bytes(), b"audio")
        with store.run(self.pid, 2) as run:
            self.assertEqual(Path(run.stage("speech", "a", None)["directory"]), path.parent)

    def test_recovery_discovers_only_owners_queued_or_running_heads(self):
        ProductionStore(self.root, "other").create("unrelated", PLAN)
        self.store.patch(self.pid, 1, "edit", entities={"wheel": {"spokes": 7}})
        self.assertEqual(self.reopen().pending(), [(self.pid, 2)])
        self.store.cancel(self.pid, 2)
        self.assertEqual(self.store.pending(), [])
        with self.store.run(self.pid, 2, resume=True) as run:
            self.assertEqual(self.reopen().pending(), [(self.pid, 2)])
            run.stage("draft", "d", build)
        self.assertEqual(self.store.pending(), [])

    def test_patch_idempotent_restore_and_validate(self):
        def validate(plan):
            if plan["entities"][0]["spokes"] < 1:
                raise ValueError("invalid spokes")

        for changes in ({"missing": {}}, {"wheel": {"id": "new"}}, {"wheel": {"spokes": 0}}):
            with self.assertRaises(ValueError):
                self.store.patch(self.pid, 1, "p", entities=changes, validate=validate)
        edit = self.store.patch(self.pid, 1, "p", entities={"wheel": {"spokes": 7}},
                                beats={"freeze": {"say": "Stopped."}}, validate=validate)
        self.assertEqual(edit["parent_revision"], 1)
        self.assertEqual(edit["plan"]["entities"][0]["spokes"], 7)
        self.assertEqual(edit["plan"]["beats"][0]["say"], "Stopped.")
        self.assertEqual(self.store.get(self.pid, 1)["plan"], PLAN)
        self.assertEqual(self.store.patch(self.pid, 1, "p", entities={"wheel": {"spokes": 7}},
                                          beats={"freeze": {"say": "Stopped."}}), edit)
        with self.assertRaises(ValueError):
            self.store.patch(self.pid, 1, "p", entities={"wheel": {"spokes": 7}})
        with self.assertRaises(StaleRevision):
            self.store.cancel(self.pid, 1)
        restored = self.store.restore(self.pid, 2, "r", 1)
        self.assertEqual(restored["revision"], 3)
        for field in ("plan", "style", "voice", "renderer"):
            self.assertEqual(restored[field], self.record[field])

    def test_canonical_inputs_and_speech_dependencies(self):
        self.assertEqual(cache_key({"a": 1, "b": 2}), cache_key({"b": 2, "a": 1}))
        for field in ("fonts", "engine", "dependencies"):
            self.assertNotEqual(cache_key(PLAN), cache_key(PLAN, **{field: "v2"}))
        with self.assertRaises(ValueError):
            cache_key(float("nan"))
        visual = copy.deepcopy(PLAN)
        visual["entities"][0]["spokes"] = 10
        def key(plan, seed=2):
            return speech_key(plan["beats"][0]["say"], {"seed": seed}, "v1")
        self.assertEqual(key(visual), key(PLAN))
        self.assertNotEqual(key(PLAN, 3), key(PLAN))
        visual["beats"][0]["say"] = "Stopped."
        self.assertNotEqual(cache_key("align", dependencies=[key(visual)]),
                            cache_key("align", dependencies=[key(PLAN)]))

    def test_restart_and_visual_edit_reuse_checked_audio(self):
        with self.assertRaisesRegex(RuntimeError, "bad render"):
            with self.store.run(self.pid, 1) as run:
                audio = run.stage("speech", "a", build)
                self.assertEqual(audio["metadata"]["timing"], [0, 12])
                self.assertEqual(len(audio["files"]["take.wav"]), 64)
                self.assertTrue((Path(audio["directory"]) / "take.wav").is_file())
                def fail(folder, cancelled):
                    self.assertEqual(self.reopen().get(self.pid)["stage"], "draft")
                    raise RuntimeError("bad render")
                run.stage("draft", "d", fail)
        failed = self.reopen().get(self.pid)
        self.assertEqual(failed["status"], "failed")
        self.assertIn("bad render", failed["error"])
        with self.reopen().run(self.pid, 1) as run:
            self.assertEqual(run.stage("speech", "a", None), audio)
            run.stage("draft", "d", build)
        saved = self.store.get(self.pid)
        self.assertEqual(saved["status"], "completed")
        failure, = [event for event in saved["events"] if event["status"] == "failed"]
        self.assertEqual(failure["attempt"], failed["attempt"])
        self.assertEqual(failure["error"], "bad render")
        self.assertEqual(failure["stage"], "draft")
        self.assertNotEqual(failure["attempt"], saved["attempt"])
        self.assertIn("reused", [event["status"] for event in saved["events"]])
        self.store.patch(self.pid, 1, "p", entities={"wheel": {"spokes": 7}})
        with self.store.run(self.pid, 2) as run:
            self.assertEqual(run.stage("speech", "a", None), audio)
            draft = run.stage("draft", "d2", build)
        self.assertNotEqual(draft["directory"], self.store.get(self.pid, 1)["stages"]["draft"]["directory"])
        (Path(audio["directory"]) / "take.wav").write_bytes(b"corrupt")
        self.store.restore(self.pid, 2, "r", 1)
        with self.store.run(self.pid, 3) as run:
            self.assertNotEqual(run.stage("speech", "a", build)["directory"], audio["directory"])

    def test_cancel_and_stale_results_never_promote(self):
        def cancel(folder, cancelled):
            build(folder, cancelled)
            self.reopen().cancel(self.pid, 1)
            self.assertTrue(cancelled())
        with self.assertRaises(Cancelled):
            with self.store.run(self.pid, 1) as run:
                run.stage("export", "a", cancel)
        self.assertEqual(self.store.get(self.pid)["status"], "cancelled")
        self.assertFalse(self.store.get(self.pid)["stages"])
        with self.assertRaises(Cancelled):
            with self.store.run(self.pid, 1):
                self.fail()

        def edit(folder, cancelled):
            self.reopen().patch(self.pid, 1, "edit", beats={"freeze": {"say": "Stop."}})
            self.assertTrue(cancelled())
            return build(folder, cancelled)
        with self.assertRaises(Cancelled):
            with self.store.run(self.pid, 1, resume=True) as run:
                run.stage("draft", "b", edit)
        self.assertFalse(self.store.get(self.pid, 1)["stages"])
        self.assertEqual(self.store.get(self.pid)["status"], "queued")

    def test_validation_and_cleanup(self):
        def invalid(folder, metadata):
            self.assertTrue((folder / "take.wav").is_file())
            raise ValueError("decode failed")
        with self.assertRaisesRegex(ValueError, "decode failed"):
            with self.store.run(self.pid, 1) as run:
                run.stage("draft", "a", build, validate=invalid)
        self.assertFalse(self.store.get(self.pid)["stages"])
        self.assertFalse(list(self.root.rglob("take.wav")))
        with self.store.run(self.pid, 1) as run:
            partial = run.directory / "partial"
            partial.touch()
            self.reopen().cleanup(self.pid)
            self.assertTrue(partial.exists())
            saved = run.stage("draft", "a", build)
        self.assertFalse(partial.exists())
        self.store.patch(self.pid, 1, "edit", beats={"freeze": {"say": "Stop."}})
        self.store.cleanup(self.pid)
        self.assertTrue((Path(saved["directory"]) / "take.wav").is_file())

    def test_promotion_failure_and_orphan_cache_cleanup(self):
        with self.assertRaisesRegex(OSError, "rename"):
            with self.store.run(self.pid, 1) as run:
                with mock.patch("rbxpromo.production.os.replace", side_effect=OSError("rename")):
                    run.stage("draft", "a", build)
        self.assertFalse(self.store.get(self.pid)["stages"])
        with self.store.run(self.pid, 1) as run:
            stage = run.stage("draft", "a", build)
        saved = Path(stage["directory"])
        orphan = saved.with_name("0" * 32)
        orphan.mkdir()
        (orphan / "partial").touch()
        self.store.cleanup(self.pid)
        self.assertFalse(orphan.exists())
        self.assertTrue(saved.is_dir())

    def test_bad_validator_results_or_empty_exports_fail_closed(self):
        for result in (False, {"passed": False, "problems": ["decode"]}):
            with self.assertRaises(ValueError):
                with self.store.run(self.pid, 1) as run:
                    run.stage("export", "a", build, validate=lambda *_: result)
        def empty(folder, cancelled):
            (folder / "promo.mp4").touch()
            return {"title": "test"}
        for builder in (empty, lambda *_: {"title": "test"}):
            with self.assertRaises(ValueError):
                with self.store.run(self.pid, 1) as run:
                    run.stage("export", "e", builder)
        self.assertFalse(self.store.get(self.pid)["stages"])

    def test_only_verified_artifacts_can_be_resolved(self):
        with self.store.run(self.pid, 1) as run:
            stage = run.stage("speech", "a", build)
        path = Path(stage["directory"]) / "take.wav"
        self.assertEqual(self.store.artifact(self.pid, 1, "speech", "take.wav"), path)
        for name in ("../take.wav", str(path), "unlisted"):
            with self.assertRaises(KeyError):
                self.store.artifact(self.pid, 1, "speech", name)
        with self.assertRaises(KeyError):
            ProductionStore(self.root, "other").artifact(self.pid, 1, "speech", "take.wav")
        path.write_bytes(b"changed")
        with self.assertRaises(ValueError):
            self.store.artifact(self.pid, 1, "speech", "take.wav")

    def test_link_not_promoted(self):
        source = self.root / "private"
        source.write_bytes(b"private")
        def link(folder, cancelled):
            try:
                (folder / "output").symlink_to(source)
            except OSError:
                self.skipTest("No permission to create symbolic links")
        with self.assertRaises(ValueError):
            with self.store.run(self.pid, 1) as run:
                run.stage("draft", "a", link)
        self.assertFalse(self.store.get(self.pid)["stages"])
        self.assertEqual(source.read_bytes(), b"private")

    def test_active_export_is_exclusive_across_processes_and_roots(self):
        code = """
from rbxpromo.production import ProductionStore, Busy
import sys
store = ProductionStore(sys.argv[1], "another")
pid = store.create("e", {})["production_id"]
try:
    with store.run(pid, 1) as run:
        run.stage("export", "e", lambda *_: sys.exit(10))
except Busy:
    sys.exit(0)
sys.exit(11)
"""
        with export_lock():
            result = subprocess.run([sys.executable, "-B", "-c", code, str(self.root / "other")],
                                    cwd=Path(_paths.REPO) / "python", timeout=15)
        self.assertEqual(result.returncode, 0)

    def test_process_death_releases_locks_and_keeps_checkpoints(self):
        code = """
from rbxpromo.production import ProductionStore
import os, sys
store = ProductionStore(sys.argv[1], 'project/chat')
with store.run(sys.argv[2], 1) as run:
    def checkpoint(folder, cancelled):
        (folder / 'preview').write_bytes(b'ok')
    run.stage('draft', 'd', checkpoint)
    def die(folder, cancelled):
        (folder / 'partial').write_bytes(b'partial')
        os._exit(42)
    run.stage('export', 'e', die)
"""
        result = subprocess.run([sys.executable, "-B", "-c", code, str(self.root), self.pid],
                                cwd=Path(_paths.REPO) / "python", timeout=15)
        self.assertEqual(result.returncode, 42)
        self.assertTrue(list(self.root.rglob("partial")))
        self.assertEqual(self.reopen().pending(), [(self.pid, 1)])
        self.store.cleanup(self.pid)
        self.assertFalse(list(self.root.rglob("partial")))
        with self.reopen().run(self.pid, 1) as run:
            run.stage("draft", "d", None)
            run.stage("export", "e", build)
        recovered = self.store.get(self.pid)
        self.assertEqual(recovered["status"], "completed")
        self.assertIn("interrupted", [event["status"] for event in recovered["events"]])

    def test_production_and_host_locks(self):
        with self.store.run(self.pid, 1) as run:
            with self.assertRaises(Busy):
                with self.reopen().run(self.pid, 1):
                    self.fail()
            def rendering(folder, cancelled):
                with self.assertRaises(Busy):
                    with export_lock():
                        self.fail()
                return build(folder, cancelled)
            run.stage("export", "e", rendering)
        with export_lock():
            pass
