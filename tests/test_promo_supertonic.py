"""Supertonic is a local Node/ONNX voice even without a Caramel runtime."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import _paths  # noqa: F401

from rbxpromo import audio, director


class SupertonicTests(unittest.TestCase):
    def test_speaker_range(self):
        for voice in ("supertonic-0", "supertonic-9"):
            self.assertEqual(director._voice({"voice":voice})["voice"], voice)
        for voice in ("supertonic-10", "supertonic--1", "supertonic-0/bad", "supertonic-"):
            with self.assertRaisesRegex(ValueError, "local"):
                director._voice({"voice":voice})

    def test_worker_and_cache_are_separate_from_kokoro(self):
        def synth(script, text, out, voice):
            self.assertEqual(Path(text).read_text(), "Test.")
            Path(out).write_bytes(voice.encode())
        with tempfile.TemporaryDirectory() as folder, \
             patch.object(audio.engine, "require_ready"), \
             patch.object(audio, "_cache_dir", return_value=folder), \
             patch.object(audio, "_run_node", side_effect=synth) as worker, \
             patch.object(audio, "_to_pcm16", side_effect=lambda a,b: Path(b).write_bytes(Path(a).read_bytes())), \
             patch.object(audio, "transcribe", return_value={"duration":1, "words":[{"text":"Test","start":0,"end":1}]}):
            for speaker in ("supertonic-0", "supertonic-0", "af_heart"):
                out = str(Path(folder)/"spoken.wav")
                result = audio.voice("Test.", out, voice=speaker)
                self.assertEqual(result["engine"], "kokoro" if speaker=="af_heart" else "supertonic-3")
                self.assertEqual(Path(out).read_bytes(), speaker.encode())
            self.assertEqual([call.args[0] for call in worker.call_args_list], ["supertonic.mjs","voice.mjs"])

    def test_optional_pack_and_saved_preference(self):
        with patch.object(audio.rbxpaths,"read_json",return_value={"tts_voice":"supertonic-5"}):
            with patch.object(audio,"supertonic_ready",return_value=False):
                self.assertEqual(audio.default_voice(),"af_heart")
            with patch.object(audio,"supertonic_ready",return_value=True):
                self.assertEqual(audio.default_voice(),"supertonic-5")

    def test_speech_does_not_require_kokoro_weights(self):
        with patch.object(audio.engine,"status",return_value={"ready":False,"missing":["voice"]}):
            audio.engine.require_ready({"node","renderer","whisper"})
