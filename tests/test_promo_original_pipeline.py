"""Production integration through the public tool. Never downloads an engine."""
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import _paths  # noqa
import rbxpaths
import rbxkit_mcp as mcp
from rbxpromo import director, engine, takes, explainer


def example():
    base = Path(rbxpaths.KIT) / "vault/Fridae/Skills/promo/references"
    return json.loads((base / "wheel.json").read_text(encoding="utf-8"))


class AgentTests(unittest.TestCase):
    def test_shipped_example_matches_public_schema(self):
        data = example()
        director._validate(data)
        timing = explainer.animatic(data)
        result = explainer.compile_recipe(data, timing)
        stage = result["scenes"][0]["diagram"]
        self.assertEqual(len(stage["beats"]),6)
        for beat in stage["beats"]:
            for event in beat["events"]:
                if "speedDegPerSec" in event:
                    self.assertEqual(event["frame"] % 6,0)

    def test_missing_engine_is_recorded_and_recoverable(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(rbxpaths,"WORK",folder), \
             patch.object(engine,"status",return_value={"missing":["browser"]}):
            req = director.prepare(dict(storyboard=example(),requestId="one",voice="af_heart"))
            with self.assertRaisesRegex(ValueError,"browser"):
                director.execute(req)
            self.assertEqual(director.inspect(req)["status"],"failed")
            self.assertIn("Setup", director.inspect(req)["error"])

    @unittest.skipUnless(engine.status()["ready"] and _paths.media_libs(), "requires local Shorts engine")
    def test_storyboard_and_silent_animatic_through_real_browser(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(rbxpaths,"WORK",folder), \
             patch.object(takes,"narrate",side_effect=takes.VoiceUnavailable("No local voice")):
            def call(**args):
                reply = mcp.handle(dict(method="tools/call",params=dict(name="rbx_promo",arguments=args)))
                self.assertFalse(reply["isError"],reply["content"][0]["text"])
                return json.loads(reply["content"][0]["text"]), reply["content"][1:]
            data = example()
            data["beats"] = data["beats"][:2]
            data["beats"][0]["say"] = "See this."
            data["beats"][1]["say"] = "Five snapshots."
            result,_ = call(action="explainer",stage="preview",storyboard=data,requestId="one",voice="af_heart")
            while "job" in result:
                result,images = call(action="job",id=result["job"])
            self.assertEqual(result["status"],"silent_animatic")
            self.assertTrue(images)
            self.assertEqual(images[0]["mimeType"],"image/jpeg")
            from rbxpromo.probe import probe_file
            meta = probe_file(result["artifacts"]["silent"]["files"]["promo.mp4"])
            self.assertEqual((meta["width"],meta["height"]),(360,640))
            self.assertFalse(list(Path(folder).glob("promo-cards/*.json")))
            request = dict(production_id=result["production_id"],revision=1)
            with self.assertRaisesRegex(ValueError,"preview"):
                director.prepare(dict(request,stage="export"))
            beat,_ = call(action="production",beat_id="spacing",**request)
            self.assertTrue(beat["beat"]["bounds"])
