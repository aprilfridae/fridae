"""Measured narration, independent of the optional voice installation."""
import tempfile
import unittest
import wave
from pathlib import Path
from unittest import mock

import _paths  # noqa: F401
from rbxpromo import audio, engine, takes


def write_take(path, samples=24000, rate=24000, sample=b"\x00\x10"):
    with wave.open(str(path), "wb") as wav:
        wav.setparams((1, 2, rate, 0, "NONE", ""))
        wav.writeframes(sample * samples)


def read_take(result):
    with wave.open(result["audio"], "rb") as wav:
        return wav.readframes(wav.getnframes())


def word(text, start, end):
    return {"text": text, "start": start, "end": end}


class TakesTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cache = self.root / "cache"
        self.real_voice = audio.voice
        patch = mock.patch.object(audio, "voice", side_effect=self.speak)
        self.voice = patch.start()
        self.addCleanup(patch.stop)
        self.beat = {"id": "first", "say": "Spoke, spoke.",
                     "cue": {"phrase": "first", "word": "spoke", "occurrence": 2}}

    def speak(self, text, path, **kwargs):
        write_take(path)
        return {"duration": 99, "words": [word(t, .1 + .4*i, .4 + .4*i)
                                         for i, t in enumerate(text.split())]}

    def render(self, beats, **opts):
        opts.setdefault("voice", "af_heart")
        return takes.narrate(beats, self.root / "movie café", self.cache, **opts)

    def test_offsets_from_samples_and_pauses(self):
        progress = []
        result = self.render([dict(self.beat, pauseAfter=.25), {"id": "last", "say": "Now!"}],
                             on_progress=progress.append)
        self.assertTrue(Path(result["audio"]).is_absolute())
        self.assertEqual(result["beats"], [
            dict(id="first", startFrame=0, endFrame=38, cueFrame=15),
            dict(id="last", startFrame=38, endFrame=68, cueFrame=38)])
        self.assertEqual(result["words"], [word("Spoke,", .1, .4), word("spoke.", .5, .8),
                                           word("Now!", 1.35, 1.65)])
        data = read_take(result)
        self.assertEqual(len(data), 108000)
        self.assertEqual(data[48000:60000], bytes(12000))
        self.assertEqual(result["warnings"], [])
        self.assertEqual(progress, sorted(progress))
        self.assertEqual(progress[-1], 1)

    def test_no_cumulative_frame_rounding(self):
        def synth(text, path, **opts):
            write_take(path, 24360)
            return {"words": [word("Wait", 0, 1)]}
        self.voice.side_effect = synth
        result = self.render([dict(id=str(i), say="Wait") for i in range(12)])
        self.assertEqual(result["beats"][-1]["endFrame"], 366)
        self.assertAlmostEqual(result["words"][-1]["start"], 11*1.015)
        self.assertEqual(len(read_take(result)), 12*24360*2)

    def test_units_and_cue_in_display_form(self):
        def synth(text, path, **opts):
            write_take(path)
            return {"words": [word("Turn", 0, .1), word("forty", .2, .4),
                              word("five", .4, .6), word("degrees", .7, .9)]}
        self.voice.side_effect = synth
        result = self.render([dict(id="a", say="Turn forty-five degrees.", display="Turn 45°.",
                                   cue={"word": "45°"})])
        self.assertEqual(result["words"], [word("Turn", 0, .1), word("45°.", .2, .9)])
        self.assertEqual(result["beats"][0]["cueFrame"], 6)
        self.assertFalse(result["warnings"])

    def test_units_in_transcript_and_spoken_input(self):
        def synth(text, path, **opts):
            write_take(path)
            return {"words": [word("At", .1, .2), word("5Hz", .3, .8)]}
        self.voice.side_effect = synth
        result = self.render([dict(id="b", say="At 5 Hz.", display="At 5Hz.", cue={"word":"five"})])
        self.assertEqual(self.voice.call_args.args[0], "At five hertz.")
        self.assertEqual(result["beats"][0]["cueFrame"], 9)
        self.assertFalse(result["warnings"])

    def test_bad_transcript_warns_and_preserves_authored_text(self):
        for transcript in ([], [word("oops", 0, 1)], [word("Spoke spoke", .9, .2)]):
            def synth(text, path, **opts):
                write_take(path)
                return {"words": transcript}
            self.voice.side_effect = synth
            result = self.render([self.beat], seed=10+len(str(transcript)))
            self.assertIn("first", " ".join(result["warnings"]))
            self.assertEqual(result["beats"][0]["cueFrame"], 0)
            self.assertEqual(" ".join(w["text"] for w in result["words"]), self.beat["say"])
            self.assertEqual(result["words"][-1]["end"], 1)

    def test_preflight_before_any_synthesis(self):
        for bad in (dict(id="ok"), dict(say=" "), dict(pauseAfter=-1), dict(pauseAfter=True),
                    dict(pauseAfter=float("nan")), dict(sound="remote"), dict(display=2),
                    dict(cue={"word": "spoke"}), dict(cue={"word":"not-here"}),
                    dict(cue={"word":"spoke", "occurrence":3}),
                    dict(cue={"word":"spoke", "occurrence":True}),
                    dict(cue={"phrase":"ok", "word":"spoke", "occurrence":1})):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.render([dict(id="ok", say="Fine"), dict(self.beat, **bad)])
        self.voice.assert_not_called()

    def test_only_local_voice(self):
        with self.assertRaises(ValueError):
            self.render([self.beat], voice=" elevenlabs:paid")
        self.voice.assert_not_called()
        with mock.patch.object(audio, "default_voice", return_value="elevenlabs:paid"):
            self.render([self.beat], voice=None)
        self.assertEqual(self.voice.call_args.kwargs["voice"], "af_heart")

    def test_runtime_errors_and_silent_take(self):
        for problem in (engine.EngineError("missing"), OSError("broken")):
            self.voice.side_effect = problem
            with self.assertRaisesRegex(takes.VoiceUnavailable, "first"):
                self.render([self.beat])
        def silent(text, path, **opts):
            write_take(path, sample=bytes(2))
            return {"words": []}
        self.voice.side_effect = silent
        with self.assertRaisesRegex(takes.VoiceUnavailable, "silent"):
            self.render([self.beat])

    def test_cache_reuses_only_unchanged_takes(self):
        self.render([self.beat, dict(id="b", say="Next")])
        self.render([dict(self.beat, pauseAfter=.1, display="SPOKE, SPOKE."),
                     dict(id="b", say="Changed")])
        self.assertEqual(self.voice.call_count, 3)
        for opts in (dict(seed=2), dict(tone="serious"), dict(voice="am_adam")):
            self.render([self.beat], **opts)
        self.assertEqual(self.voice.call_count, 6)
        for wav in self.cache.rglob("*.wav"):
            wav.write_bytes(b"bad")
        self.render([self.beat])
        self.assertEqual(self.voice.call_count, 7)

    def test_shutter_is_local_to_cue_and_does_not_pollute_cache(self):
        plain = read_take(self.render([self.beat]))
        click = read_take(self.render([dict(self.beat, sound="shutter")]))
        self.assertEqual(len(click), len(plain))
        self.assertEqual(click[:24000], plain[:24000])
        self.assertNotEqual(click[24000:30000], plain[24000:30000])
        self.assertEqual(click[30000:], plain[30000:])
        self.assertEqual(read_take(self.render([self.beat])), plain)
        self.voice.assert_called_once()

    def test_overlong_is_author_error(self):
        def synth(text, path, **opts):
            write_take(path, 45*24000)
            return {"words": []}
        self.voice.side_effect = synth
        with self.assertRaisesRegex(ValueError, "45"):
            self.render([dict(self.beat, pauseAfter=.01)])

    def test_progress_can_cancel_between_takes(self):
        class Cancelled(Exception):
            pass
        def stop(progress):
            if progress > 0:
                raise Cancelled()
        with self.assertRaises(Cancelled):
            self.render([self.beat, dict(id="b", say="Next")], on_progress=stop)
        self.voice.assert_called_once()

    def test_spaced_units_and_zero_length_final_asr_word(self):
        def synth(text, path, **opts):
            write_take(path, 48000, 48000)
            return {"words": [word("At", 0, .2), word("5", .2, .4), word("Hz", .4, .4)]}
        self.voice.side_effect = synth
        result = self.render([dict(id="a", say="At five hertz.", display="At 5 Hz.",
                                   cue={"word": "Hz"})], voice="caramel-2-female")
        self.assertEqual(result["beats"][0]["cueFrame"], 12)
        self.assertEqual(result["words"][-1], word("Hz.", .4, 1))
        self.assertFalse(result["warnings"])

    def test_signed_speed(self):
        def synth(text, path, **opts):
            write_take(path)
            return {"words": [word("Now", 0, .1), word("−5°/s", .2, .9)]}
        self.voice.side_effect = synth
        result = self.render([dict(id="a", say="Now −5°/s.", cue={"word": "minus"})])
        self.assertEqual(self.voice.call_args.args[0], "Now minus five degrees per second.")
        self.assertEqual(result["beats"][0]["cueFrame"], 6)
        self.assertFalse(result["warnings"])

    def test_real_voice_coverage_check_for_numeric_asr(self):
        # Exercise the existing audio.voice, including its script-length guard,
        # with a precomputed local WAV and compact Whisper spelling.
        self.voice.side_effect = self.real_voice
        wav = self.root / ("voice-" + audio._key("voice", "forty five degrees", "af_heart") + ".wav")
        write_take(wav)
        with mock.patch.object(audio, "_cache_dir", return_value=str(self.root)), \
             mock.patch.object(engine, "require_ready"), \
             mock.patch.object(audio, "transcribe", return_value={"words": [word("45°", .1, .9)]}):
            result = self.render([dict(id="turn", say="45°", cue={"word":"45°"})])
        self.assertEqual(result["beats"][0]["cueFrame"], 3)
        self.assertEqual(result["words"], [word("45°", .1, .9)])
        self.assertFalse(result["warnings"])

    def test_bad_runtime_value_error_is_unavailable(self):
        self.voice.side_effect = ValueError("could not read audio")
        with self.assertRaisesRegex(takes.VoiceUnavailable, "first"):
            self.render([self.beat])

    def test_mixed_rate_and_truncated_takes_are_unavailable(self):
        def synth(text, path, **opts):
            write_take(path, rate=24000 if text == "Start" else 48000)
            if text == "Truncated":
                Path(path).write_bytes(Path(path).read_bytes()[:-2])
            return {"words":[]}
        self.voice.side_effect = synth
        for say in ("Different", "Truncated"):
            with self.assertRaises(takes.VoiceUnavailable):
                self.render([dict(id="a", say="Start"), dict(id="b", say=say)])

    def test_incorrect_display_preserves_spoken_cue(self):
        result = self.render([dict(self.beat, display="Repetition!")])
        self.assertEqual(result["beats"][0]["cueFrame"], 15)
        self.assertEqual(result["words"], [word("Repetition!", 0, 1)])
        self.assertTrue(result["warnings"])

    def test_real_voice_guard_rejects_missing_speech(self):
        self.voice.side_effect = self.real_voice
        text = "Turn forty five degrees"
        key = audio._key("caramel", text, "caramel-2-male", "normal", 697, 4, 16)
        write_take(self.root / ("caramel-" + key + ".wav"))
        with mock.patch.object(audio, "_cache_dir", return_value=str(self.root)), \
             mock.patch.object(engine, "status", return_value={"ready":True}), \
             mock.patch.object(engine, "ffmpeg", return_value="unused"), \
             mock.patch.object(audio, "transcribe", return_value={"words": [word("Turn", .1, .3)]}):
            with self.assertRaisesRegex(takes.VoiceUnavailable, "only part"):
                self.render([dict(id="turn", say="Turn 45°")], voice="caramel-2-male")
        self.assertFalse(list(self.cache.glob("*.wav")))

    def test_consistent_voice_settings_and_identical_phrases(self):
        result = self.render([dict(self.beat, id="a", cue={"word":"spoke", "occurrence":1}),
                              self.beat], voice="caramel-2-male", seed=85, tone="thinking")
        self.voice.assert_called_once_with("Spoke, spoke.", mock.ANY, voice="caramel-2-male",
                                           seed=85, tone="thinking")
        self.assertEqual([b["cueFrame"] for b in result["beats"]], [3, 45])

    def test_failure_preserves_previous_wav_and_cache(self):
        first = self.render([self.beat])
        before = read_take(first)
        self.voice.side_effect = RuntimeError("broken engine")
        with self.assertRaises(takes.VoiceUnavailable):
            self.render([dict(self.beat, sound="shutter"), dict(id="b", say="New")])
        self.assertEqual(read_take(first), before)
        self.assertEqual(read_take(self.render([self.beat])), before)
        self.assertFalse(any(p.is_dir() for p in self.cache.iterdir()))

    def test_fractional_boundary_rounds_cue_consistently(self):
        # 61 frames + half a frame, where a float round trip can lose the tie.
        def synth(text, path, **opts):
            write_take(path, 49200)
            return {"words": [word(text, 0, 1)]}
        self.voice.side_effect = synth
        result = self.render([dict(id="a", say="A"), dict(id="b", say="B")])
        self.assertEqual(result["beats"][1]["startFrame"], result["beats"][1]["cueFrame"])

    def test_units_do_not_change_other_text(self):
        self.render([dict(id="a", say="Try 3D.")])
        self.assertEqual(self.voice.call_args.args[0], "Try 3D.")


class PhraseGapTest(unittest.TestCase):
    def test_zero_width_word_after_gap_does_not_erase_previous_word_cue(self):
        words = [word("five",0,.2),word("snapshots",.2,.6),word("these",1.,1.),word("eight",1.,1.4)]
        result = takes._times(words, "fivesnapshotstheseeight", 1.5)
        self.assertTrue(result)
        self.assertEqual(result[4][0],.2)
        self.assertEqual(result[-5][0],1.)

    def test_hundred_article_matches_digit_transcript_only_for_same_value(self):
        self.assertTrue(takes._times([word("100", 0, .5),word("meters", .5, 1)], "ahundredmeters", 1.))
        self.assertFalse(takes._times([word("200", 0, .5),word("meters", .5, 1)], "ahundredmeters", 1.))

    def test_metric_symbols_are_compared_in_spoken_form(self):
        self.assertEqual(takes._tokens("215 km."),takes._tokens("two hundred fifteen kilometers"))
        self.assertEqual(takes._tokens("1 cm"),takes._tokens("one centimeter"))
        self.assertNotEqual(takes._tokens("10 km"),takes._tokens("10 mm"))

    def test_thousands_and_decades(self):
        self.assertEqual(takes._tokens("1,024 layers"), takes._tokens("1024 layers"))
        self.assertEqual(takes._tokens("16,777,216"), "sixteen million seven hundred seventy seven thousand two hundred sixteen".split())
        self.assertEqual(takes._tokens("1,000 meters"), ["one","thousand","meters"])
        self.assertEqual(takes._tokens("In the 1990s"), ["in","the","1990s"])
        self.assertEqual(takes._tokens("10s"), ["ten","seconds"])
