import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import _paths  # noqa: F401
import rbxkit_mcp
import rbxpaths
from test_promo_explainer import board
from rbxpromo import director


class DirectorTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for p in [patch.object(rbxpaths, "WORK", tmp.name),
                  patch.dict(os.environ, RBXKIT_AGENT_ID="chat", RBXKIT_OWNER_PROJECT="project",
                             RBXKIT_SHORTS="1", RBXKIT_SHORTS_ORIGINALS="1")]:
            p.start()
            self.addCleanup(p.stop)
        self.args = dict(storyboard=board(), requestId="req", stage="storyboard")

    def test_start_and_idempotency(self):
        a = director.prepare(self.args)
        self.assertEqual(a, director.prepare(self.args))
        self.assertEqual(a["revision"], 1)
        self.assertEqual(director.inspect(a)["status"], "queued")
        with self.assertRaises(ValueError):
            director.prepare(dict(self.args, storyboard=dict(board(), title="other")))
        with patch.dict(os.environ, RBXKIT_AGENT_ID="other"), self.assertRaises(ValueError):
            director.inspect(dict(a, chat_id="chat"))
        with patch.dict(os.environ, RBXKIT_OWNER_PROJECT="else"), self.assertRaises(ValueError):
            director.inspect(a)
        with self.assertRaisesRegex(ValueError, "preview"):
            director.prepare(dict(a, stage="export"))

    def test_edit_restore_and_cancel(self):
        a = director.prepare(self.args)
        edit = dict(a, requestId="edit", patch={"entities":{"wheel":{"spokes":12}}})
        b = director.prepare(edit)
        self.assertEqual(b["revision"], 2)
        self.assertEqual(director.prepare(edit), b)
        self.assertEqual(director.inspect(b)["storyboard"]["entities"][0]["spokes"],12)
        with self.assertRaises(ValueError):
            director.prepare(dict(edit, requestId="race"))
        c = director.prepare(dict(b, requestId="restore", restore=1))
        self.assertEqual(director.inspect(c)["storyboard"], board())
        director.cancel(c)
        self.assertEqual(director.inspect(c)["status"], "cancelled")

    def test_mcp_opt_in_and_bad_beat(self):
        def call(args):
            return rbxkit_mcp.handle(dict(method="tools/call", params=dict(name="rbx_promo", arguments=args)))
        data = dict(self.args, action="explainer")
        with patch.dict(os.environ, RBXKIT_SHORTS_ORIGINALS="0"):
            self.assertTrue(call(data)["isError"])
        data["storyboard"]["beats"][1]["cue"]["word"]="unspoken"
        result = call(data)
        self.assertTrue(result["isError"])
        self.assertIn("stop", result["content"][0]["text"])
        self.assertIn("field", result["content"][0]["text"])
        self.assertFalse(list(self.root.glob("promo-cards/*")))

    def test_block_paid_voice(self):
        with self.assertRaises(ValueError):
            director.prepare(dict(self.args,voice="elevenlabs:paid"))

    def test_mix_loudness_preserves_timing(self):
        import wave
        import numpy as np
        from rbxpromo.check import integrated_loudness
        rate = 48000
        x = .05*np.sin(np.arange(rate*2) * 880*np.pi / rate)
        x[rate] = .99
        file = self.root / "quiet.wav"
        with wave.open(str(file), "wb") as f:
            f.setparams((1,2,rate,0,"NONE",""))
            f.writeframes((x * 32767).astype("<i2").tobytes())
        director._master(file)
        with wave.open(str(file)) as f:
            self.assertEqual(f.getnframes(), len(x))
            y = np.frombuffer(f.readframes(len(x)),dtype="<i2") / 32768.
        self.assertTrue(-16 <= integrated_loudness(y) <= -12)
        self.assertLess(np.max(abs(y)),.9)

    def test_beats_can_be_inspected_without_reauthoring(self):
        a = director.prepare(self.args)
        with self.assertRaisesRegex(ValueError, "beat"):
            director.inspect(dict(a, beat_id="unknown"))
        data = director.inspect(dict(a, beat_id="slow"))
        self.assertEqual(data["beat"]["claim"]["id"],"c")
        self.assertEqual(data["beat"]["id"],"slow")
        self.assertEqual(director.inspect({})["productions"][0]["production_id"],a["production_id"])

    def test_stale_retries_do_not_rewind_stage(self):
        a = director.prepare(self.args)
        with director._store().run(a["production_id"],1) as run:
            run.outcome = "preview"
            run.stage("preview","key",lambda f,c: {"check":{"passed":True}})
        self.assertEqual(director.execute(a)["status"], "preview")

    def test_invalid_operation_does_not_supersede_production(self):
        a = director.prepare(self.args)
        for opt in [dict(stage="export"),dict(review={"bad":"invalid"})]:
            args = dict(a,requestId="bad",patch={"entities":{"wheel":{"label":"valid"}}})
            with self.assertRaises(ValueError):
                director.prepare({**args,**opt})
            self.assertEqual(director.inspect(dict(production_id=a["production_id"]))["revision"],1)

    def test_card_uses_final_media_only_and_preserves_caption_edits(self):
        a = director.prepare(self.args)
        store = director._store()
        def build(folder,stop):
            for f in ("promo.mp4","cover.jpg","caption.txt","layout.json"):
                (folder / f).write_bytes(f.encode())
            return {"duration":27, "check":{"passed":True}}
        with store.run(a["production_id"],1) as run:
            run.stage("export","key",build)
        job = store.get(a["production_id"])
        director._card(store,job)
        card_path, = (self.root / "promo-cards").glob("*.json")
        card=json.loads(card_path.read_text())
        folder=Path(card["folder"])
        self.assertTrue(folder.is_relative_to(self.root.resolve() / "promos"))
        self.assertEqual({f.name for f in folder.iterdir()},{"promo.mp4","cover.jpg","caption.txt"})
        (folder / "caption.txt").write_text("My edit")
        director._card(store,job)
        self.assertEqual((folder / "caption.txt").read_text(),"My edit")
        self.assertEqual(store.artifact(a["production_id"],1,"export","caption.txt").read_text(),"caption.txt")

    def test_retry_uses_original_inputs_and_active_job(self):
        import threading
        block = threading.Event()
        req = dict(self.args, action="explainer", guide_id="guide")
        with patch.object(director.guides, "get_guide", return_value={"id":"guide","name":"Snapshot"}), \
             patch.object(director,"execute",side_effect=lambda *args: block.wait(3)):
            try:
                def send():
                    return json.loads(rbxkit_mcp.t_promo(req)["content"][0]["text"])
                first = send()
                with patch.object(director.guides, "get_guide", return_value=None):
                    second = send()
                self.assertEqual(second["job"],first["job"])
                self.assertEqual(director.inspect(first)["style"]["name"],"Snapshot")
            finally:
                block.set()

    def test_footage_only_tool_listing(self):
        with patch.dict(os.environ, RBXKIT_SHORTS_ORIGINALS="0"):
            spec = next(t[2] for t in rbxkit_mcp.listed_tools() if t[0]=="rbx_promo")
            self.assertNotIn("explainer",spec["properties"]["action"]["enum"])
            self.assertIn("render",spec["properties"]["action"]["enum"])

    def test_motion_expectations_distinguish_real_holds(self):
        d = {"entities":[dict(id="path",type="flow",anchor="center",nodes=["a","b"])],
             "beats":[dict(id="a",startFrame=0,endFrame=60,cueFrame=30,
                           events=[dict(target="path",frame=0,progress=0),
                                   dict(target="path",frame=30,progress=.5),
                                   dict(target="path",frame=59,progress=.5)])]}
        r = dict(scenes=[dict(diagram=d)])
        _, windows = director._expectations(r,[])
        self.assertEqual(len(windows),1)
        self.assertEqual(windows[0]["from"],0)
        self.assertLessEqual(windows[0]["to"],1.04)
        self.assertEqual(windows[0]["id"],"path")

    def test_cancel_latest_without_revision(self):
        a = director.prepare(self.args)
        self.assertEqual(director.cancel({"production_id":a["production_id"]})["status"], "cancelled")

    def test_retry_export_cannot_replace_inspected_preview(self):
        def speech(job, folder, *args):
            (folder / "words.json").write_text("[]")
            (folder / "narration.wav").write_bytes(b"take")
            return {"beats": []}
        def movie(plan, timing, words, mode, folder, *args):
            (folder / "promo.mp4").write_bytes(b"draft")
            return {"check":{"passed":True}, "duration":25}
        with patch.object(director.engine,"status",return_value={"missing":[]}), \
             patch.object(director,"_movie",side_effect=movie), \
             patch.object(director,"_speech",side_effect=speech):
            req = director.prepare(dict(self.args,stage="preview"))
            director.execute(req)
            store = director._store()
            key = store.get(req["production_id"])["stages"]["preview"]["key"]
            with patch.object(director.engine,"promo_hash",return_value="different"):
                for attempt in range(2):
                    with self.assertRaisesRegex(ValueError,"preview changed"):
                        director.execute(dict(req,stage="export",resume=bool(attempt)))
                    stages = store.get(req["production_id"])["stages"]
                    self.assertEqual(stages["preview"]["key"],key)
                    self.assertNotIn("export",stages)

    def test_fold_geometry_and_late_reveal_use_measured_visible_art(self):
        d = dict(entities=[dict(id="paper",type="fold",anchor="center",folds=3)],
                 beats=[dict(id="demo",startFrame=0,endFrame=60,cueFrame=20,
                             events=[dict(frame=59,target="paper",progress=1,visible=True)])])
        row = {"kind":"diagram","id":"shown","beatId":"demo","from":0,"to":1,
               "x":120,"y":130,"w":270,"h":310}
        fold = {**row,"id":"paper","from":1,"to":2,"x":312,"y":542}
        _,windows = director._expectations({"scenes":[{"diagram":d}]},[row,fold])
        self.assertEqual(row["cueId"],"demo")
        self.assertNotIn("cueId",fold)
        self.assertEqual((windows[0]["x"],windows[0]["y"]),(312,542))
