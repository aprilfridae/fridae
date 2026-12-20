"""Diagram-only checks, with real H.264/AAC fixtures independent of Node and OpenCV."""
import json, os, shutil, subprocess, tempfile, unittest
from unittest import mock

import _paths  # noqa: F401
from rbxpromo import check, engine


def recipe(**diagram):
    return {"version": 2, "fps": 30, "size": [1080, 1920],
            "scenes": [{"duration": 1, "diagram": diagram}]}


def label(name="speed", **fields):
    return {"id": name, "kind": "label", "from": 0, "to": 1, "x": 200, "y": 300, "w": 300, "h": 100, **fields}


class DiagramLayoutTests(unittest.TestCase):
    def test_touching_edges_and_sequential_labels_are_safe(self):
        layout = [label(to=0.5), label("next", **{"from": 0.5}), label("side", x=500)]
        self.assertEqual(check.check_diagram_layout(layout, recipe()), [])

    def test_overlap_and_unsafe_bounds_identify_affected_labels(self):
        errors = check.check_diagram_layout([label(), label("angle", x=499), label("off", x=-400),
                                             label("rail", x=740, y=900)], recipe())
        self.assertEqual({e["code"] for e in errors}, {"overlap", "bounds", "unsafe"})
        text = " ".join(e["message"] for e in errors)
        for name in ("speed", "angle", "off", "rail"):
            self.assertIn(name, text)
        self.assertTrue(all(e["field"] and e["repair"] for e in errors))

    def test_malformed_inputs_fail_without_crashing(self):
        for invalid in (None, {}, [None], [label(w=-1)], [label(x=float("nan"))], [label(to=4)],
                        [label(h=True)], [label(to=0)], [label(y=10**500)]):
            with self.subTest(invalid=invalid):
                self.assertTrue(check.check_diagram_layout(invalid, recipe()))

    def test_cues_use_half_open_caption_intervals_or_matching_label(self):
        layout = [label("words", kind="caption", to=0.5), label("turn", y=600, cueId="turn")]
        cues = [{"id": "spokes", "at": 0.2}, {"id": "turn", "at": 0.7}]
        self.assertEqual(check.check_diagram_layout(layout, recipe(cues=cues)), [])
        cues[0]["at"] = 0.5
        errors = check.check_diagram_layout(layout, recipe(cues=cues))
        self.assertEqual([e["code"] for e in errors], ["cue_coverage"])
        self.assertIn("spokes", errors[0]["message"])

    def test_bad_timings_and_incomplete_motion_region(self):
        for d in ({"cues": [None]}, {"cues": [{"id": "oops", "at": 1}]},
                  {"motionWindows": [{"from": .5, "to": .5}]},
                  {"motionWindows": [{"from": 0, "to": 1, "x": 4}]},
                  {"motionWindows": [{"from": 0, "to": .02}]},
                  {"motionWindows": "invalid"}):
            with self.subTest(d=d):
                self.assertTrue(check.check_diagram_layout([label()], recipe(**d)))

    def test_no_movie_cannot_be_certified(self):
        result = check.check(None, [label()], recipe())
        self.assertFalse(result["passed"])
        self.assertIn("video", result["problems"][0].lower())
        self.assertEqual(result["review"], "unreviewed")

    def test_required_captions_missing_even_when_there_is_a_diagram_label(self):
        rec = dict(recipe(), captions={"source": "words"})
        errors = check.check_diagram_layout([label()], rec)
        self.assertEqual([e["code"] for e in errors], ["cue_coverage"])

    def test_external_cues_report_the_beat_without_mutating_the_recipe(self):
        rec = recipe()
        errors = check.check_diagram_layout([label()], rec, cues=[{"id": "second", "beatId": "turn", "at": .4}])
        self.assertEqual(errors[0]["beatId"], "turn")
        self.assertEqual(rec, recipe())

    def test_reject_duplicate_and_out_of_order_cues(self):
        for last in ({"id": "a", "at": .3}, {"id": "b", "at": .1}):
            cues = [{"id": "a", "at": .2}, last]
            errors = check.check_diagram_layout([label(kind="caption")], recipe(cues=cues))
            self.assertEqual([e["code"] for e in errors], ["cue"])

    def test_caption_identity_and_millisecond_layout_rounding(self):
        rec = recipe(cues=[{"id": "second", "at": 2/30}])
        box = label(kind="caption", cueId="second", **{"from": .067})
        self.assertEqual(check.check_diagram_layout([box], rec), [])
        box.update({"from": 0, "cueId": "first"})
        self.assertEqual(check.check_diagram_layout([box], rec)[0]["code"], "cue_coverage")

    def test_invalid_timeline_and_caption_source(self):
        for rec in (dict(recipe(), captions="words"), dict(recipe(), fps=60), dict(recipe(), scenes=[])):
            self.assertTrue(check.check_diagram_layout([], rec))


try:
    import numpy as np
    FFMPEG = engine.ffmpeg() if engine.status()["ready"] else shutil.which("ffmpeg")
    FFPROBE = engine.ffprobe() if engine.status()["ready"] else shutil.which("ffprobe")
except ImportError:
    FFMPEG = FFPROBE = None


@unittest.skipUnless(FFMPEG and FFPROBE, "needs numpy, ffmpeg and ffprobe")
class DiagramDecodeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="diagram chéck ")
        self.addCleanup(tmp.cleanup)
        self.path = os.path.join(tmp.name, "movie.mp4")
        for name, tool in (("ffmpeg", FFMPEG), ("ffprobe", FFPROBE)):
            patch = mock.patch.object(engine, name, return_value=tool)
            patch.start()
            self.addCleanup(patch.stop)

    def movie(self, volume=7, blank=None, fps=30, frames=30, audio_duration=1):
        # The upper bar moves for half a second and holds. Lower bar never moves.
        pixels = np.zeros((frames, 192, 108), dtype=np.uint8)
        for i, p in enumerate(pixels):
            if i != blank:
                x = 12 + min(i, 14) * 3
                p[25:65, x:x+14] = 220
                p[110:150, 26:40] = 220
        cmd = [FFMPEG, "-v", "error", "-f", "image2pipe", "-framerate", str(fps), "-c:v", "rawvideo",
               "-pixel_format", "gray", "-video_size", "108x192", "-frame_size", str(pixels[0].nbytes), "-i", "-"]
        if volume is not None:
            cmd += ["-f", "lavfi", "-i", f"sine=frequency=1000:duration={audio_duration},volume={volume}dB",
                    "-c:a", "aac", "-b:a", "128k"]
        cmd += ["-c:v", "libx264", "-threads", "1", "-pix_fmt", "yuv420p", "-preset", "ultrafast", self.path]
        subprocess.run(cmd, input=pixels.tobytes(), env=engine.tool_env(), check=True, timeout=20)
        return self.path

    def codes(self, path, **diagram):
        result = check.check(path, [label()], recipe(**diagram))
        self.assertFalse(result["passed"], result)
        self.assertEqual(result["problems"], [e["message"] for e in result["errors"]])
        return {e["code"] for e in result["errors"]}

    def test_real_movie_with_intentional_hold(self):
        result = check.check(self.movie(), [label()], recipe(motionWindows=[{"from": 0, "to": .5}]))
        self.assertTrue(result["passed"], result)
        self.assertEqual(result["review"], "unreviewed")
        self.assertEqual(result["errors"], [])

    def test_freeze_ignores_motion_elsewhere_and_outside_window(self):
        path = self.movie()
        for window in ({"from": .5, "to": 1}, {"from": 0, "to": .5, "x": 0, "y": 960, "w": 1080, "h": 960}):
            self.assertIn("freeze", self.codes(path, motionWindows=[window]))

    def test_external_motion_window_detects_frozen_second_half(self):
        path = self.movie()
        result = check.check_diagram(path, [label()], recipe(), motion_windows=[{"from": .5, "to": 1}])
        self.assertEqual([e["code"] for e in result["errors"]], ["freeze"])

    def test_rounded_two_frame_window(self):
        # Frame 2 (0.06667 s) through frame 3, excluding frame 4 (0.13333 s).
        result = check.check(self.movie(), [label()], recipe(motionWindows=[{"from": .067, "to": .133}]))
        self.assertTrue(result["passed"], result)

    def test_one_blank_frame_even_during_hold(self):
        self.assertIn("blank", self.codes(self.movie(blank=21)))

    def test_missing_audio(self):
        self.assertIn("missing_audio", self.codes(self.movie(volume=None)))

    def test_silence(self):
        self.assertIn("silent", self.codes(self.movie(volume=-100)))

    def test_clipping(self):
        self.assertIn("clipping", self.codes(self.movie(volume=24)))

    def test_short_video_long_audio(self):
        self.assertIn("duration", self.codes(self.movie(frames=18)))

    def test_short_audio(self):
        self.assertIn("audio_duration", self.codes(self.movie(audio_duration=.4)))

    def test_wrong_rate_even_with_right_duration(self):
        self.assertIn("fps", self.codes(self.movie(fps=15, frames=15)))

    def test_corrupt_media_and_timeout_are_reported(self):
        with open(self.path, "wb") as f:
            f.write(b"bad header")
        self.assertIn("decode", self.codes(self.path))
        with mock.patch.object(subprocess, "run", side_effect=subprocess.TimeoutExpired("ffmpeg", 1)):
            self.assertIn("decode", self.codes(self.path))

    def test_damaged_packets_fail_despite_intact_metadata(self):
        from rbxpromo.probe import probe_file
        for kind, field in (("v", "video"), ("a", "audio")):
            with self.subTest(kind=kind):
                self.path += ".mp4"
                path = self.movie()
                raw = subprocess.check_output([FFPROBE, "-v", "error", "-select_streams", kind, "-show_entries",
                                               "packet=pos,size", "-of", "json", path], env=engine.tool_env(), timeout=10)
                packet = json.loads(raw)["packets"][8]
                with open(path, "r+b") as f:
                    f.seek(int(packet["pos"]))
                    f.write(bytes(int(packet["size"])))
                meta = probe_file(path)
                self.assertTrue(meta["has_audio"])
                self.assertEqual(meta["fps"], 30)
                result = check.check(path, [label()], recipe())
                self.assertFalse(result["passed"])
                self.assertIn(("decode", field), [(e["code"], e["field"]) for e in result["errors"]])
