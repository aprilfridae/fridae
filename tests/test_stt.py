"""Voice messages' speech to text (python/rbxstt.py): reading recordings, the model's presence, and the archive's
safe unpacking. Transcribing itself needs the model and sherpa-onnx, so only its short-clip path runs here."""
import io
import json
import os
import shutil
import struct
import tarfile
import tempfile
import unittest
import wave
from unittest.mock import patch

import _paths  # noqa: F401  (python/ on the search path)
import rbxstt


def write_wav(path, seconds=1.0, rate=16000, channels=1, width=2):
    frames = int(seconds * rate)
    with wave.open(path, "wb") as w:
        w.setnchannels(channels)
        w.setsampwidth(width)
        w.setframerate(rate)
        if width == 2:
            w.writeframes(struct.pack("<%dh" % (frames * channels), *([1000, -1000] * (frames * channels // 2))))
        else:
            w.writeframes(bytes([200, 56] * (frames * channels // 2)))


class SttTests(unittest.TestCase):
    def setUp(self):
        self.here = tempfile.mkdtemp(prefix="stt ")
        self.addCleanup(shutil.rmtree, self.here, True)

    def test_the_model_counts_only_with_every_file_filled(self):
        self.assertFalse(rbxstt.model_present(self.here))
        d = rbxstt.model_dir(self.here)
        os.makedirs(d)
        for f in rbxstt.FILES[:-1]:
            with open(os.path.join(d, f), "wb") as h:
                h.write(b"x")
        with open(os.path.join(d, rbxstt.FILES[-1]), "wb"):
            pass
        self.assertFalse(rbxstt.model_present(self.here), "an empty file does not count")
        with open(os.path.join(d, rbxstt.FILES[-1]), "wb") as h:
            h.write(b"<blk>")
        self.assertTrue(rbxstt.model_present(self.here))
        self.assertEqual(rbxstt.check(self.here)["model"], True)

    def test_recordings_are_read_as_mono_floats(self):
        try:
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("numpy")
        p = os.path.join(self.here, "a.wav")
        write_wav(p, seconds=0.5, channels=2)
        samples, rate = rbxstt.read_wav(p)
        self.assertEqual(rate, 16000)
        self.assertEqual(len(samples), 8000, "stereo folded to mono")
        self.assertTrue(all(-1.0 <= s <= 1.0 for s in samples[:50]))
        write_wav(os.path.join(self.here, "b.wav"), seconds=0.5, width=1)
        samples, _ = rbxstt.read_wav(os.path.join(self.here, "b.wav"))
        self.assertEqual(len(samples), 8000)

    def test_a_clip_too_short_to_hold_a_word_needs_no_model(self):
        try:
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("numpy")
        p = os.path.join(self.here, "blip.wav")
        write_wav(p, seconds=0.05)
        self.assertEqual(rbxstt.transcribe(self.here, p)["text"], "")
        with self.assertRaises(rbxstt.SttError):
            rbxstt.transcribe(self.here, os.path.join(self.here, "missing.wav"))

    def test_stream_reuses_model_and_recovers_after_bad_wav(self):
        try:
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("numpy")
        clip = io.BytesIO()
        write_wav(clip, seconds=0.05)
        packets = [clip.getvalue(), b"invalid", clip.getvalue()]
        pipe = io.BytesIO(b"".join(struct.pack("<I", len(p)) + p for p in packets))
        replies = []
        with patch.object(rbxstt, "recognizer") as load:
            rbxstt.serve(self.here, pipe, replies.append)
            load.assert_called_once_with(self.here)
        self.assertEqual([json.loads(line)["ok"] for line in replies], [True, False, True])

    def test_startup_error_is_paired_with_a_request(self):
        # The app can start the model before a user has spoken. Do not write
        # an unsolicited reply and quit before the request pipe is drained.
        msg = struct.pack("<I", 4) + b"fake"
        pipe = io.BytesIO(msg)
        replies = []
        with patch.object(rbxstt, "recognizer", side_effect=rbxstt.SttError("No model")):
            rbxstt.serve(self.here, pipe, replies.append)
        self.assertEqual(pipe.tell(), len(msg))
        self.assertEqual(json.loads(replies[0]), {"ok": False, "error": "No model"})

    def test_stream_stops_on_truncated_or_oversized_frame(self):
        with patch.object(rbxstt, "recognizer"):
            for msg in (b"x", struct.pack("<I", 100) + b"short", struct.pack("<I", 2**32 - 1)):
                with self.subTest(msg=msg):
                    rbxstt.serve(self.here, io.BytesIO(msg), self.fail)

    def test_only_plain_files_inside_the_models_own_folder_are_unpacked(self):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:bz2") as tar:
            for name, data in ((rbxstt.MODEL + "/tokens.txt", b"<blk>"), (rbxstt.MODEL + "/../escape.txt", b"no"),
                               ("other/" + "x.onnx", b"no"), ("/abs.txt", b"no")):
                info = tarfile.TarInfo(name)
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
            link = tarfile.TarInfo(rbxstt.MODEL + "/link")
            link.type = tarfile.SYMTYPE
            link.linkname = "/etc/passwd"
            tar.addfile(link)
        buf.seek(0)
        with tarfile.open(fileobj=buf, mode="r:bz2") as tar:
            names = [m.name for m in rbxstt._safe_members(tar, rbxstt.MODEL)]
        self.assertEqual(names, [rbxstt.MODEL + "/tokens.txt"])

    def test_setup_fetches_then_unpacks_and_reports_progress(self):
        archive = os.path.join(self.here, "src.tar.bz2")
        with tarfile.open(archive, "w:bz2") as tar:
            for f in rbxstt.FILES:
                info = tarfile.TarInfo(rbxstt.MODEL + "/" + f)
                info.size = 3
                tar.addfile(info, io.BytesIO(b"abc"))
        seen = []

        def fetch(url, dest, on_fraction=None, timeout=60):
            self.assertEqual(url, rbxstt.MODEL_URL)
            shutil.copy(archive, dest)
            on_fraction(1.0)

        data = os.path.join(self.here, "data")
        self.assertTrue(rbxstt.setup(data, seen.append, fetch=fetch))
        self.assertTrue(rbxstt.model_present(data))
        self.assertEqual(seen[-1], 1.0)
        self.assertTrue(all(0.0 <= f <= 1.0 for f in seen))
        self.assertFalse(os.path.exists(os.path.join(data, "models", rbxstt.MODEL + ".tar.bz2")), "the archive is not kept")
        self.assertEqual(json.loads(json.dumps(rbxstt.check(data)))["model"], True)

    def test_clean_transcript_and_loopback_and_thread_cap(self):
        self.assertEqual(rbxstt.clean_transcript("[BLANK_AUDIO]"), "")
        self.assertEqual(rbxstt.clean_transcript("(coughing) open Safari ♪"), "open Safari")
        self.assertEqual(rbxstt.clean_transcript("...  (music)  !!!"), "")
        self.assertEqual(rbxstt.normalize_language("pt-BR"), "pt")
        self.assertEqual(rbxstt.normalize_language("auto"), "")
        self.assertEqual(rbxstt.normalize_language("invalid!!"), "")
        self.assertTrue(rbxstt.is_loopback_url("http://127.0.0.1:8178/inference"))
        self.assertTrue(rbxstt.is_loopback_url("http://localhost:8000/v1/audio/transcriptions"))
        self.assertTrue(rbxstt.is_loopback_url("http://[::1]:8000/v1"))
        self.assertFalse(rbxstt.is_loopback_url("https://api.openai.com/v1"))
        self.assertFalse(rbxstt.is_loopback_url("http://192.168.1.5:8000"))
        self.assertLessEqual(rbxstt._threads(), 4)
        try:
            import numpy as np
        except ImportError:
            return
        self.assertFalse(rbxstt.heard_speech(np.zeros(4800, dtype=np.float32), 16000))
        self.assertTrue(rbxstt.heard_speech(np.full(4800, 0.05, dtype=np.float32), 16000))


if __name__ == "__main__":
    unittest.main()
