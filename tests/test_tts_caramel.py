"""Caramel-2 local TTS engine (rbxcaramel.py, rbxtts.py) and universal Shorts voiceover integration."""
import io
import json
import os
import shutil
import struct
import tempfile
import types
import unittest
import wave
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock

import _paths  # noqa: F401
import rbxcaramel
import rbxkit_mcp
import rbxtts
from rbxpromo import audio as promo_audio
from rbxpromo import engine as promo_engine
from rbxpromo import recipe as promo_recipe


class _Capture(io.TextIOWrapper):
    def __init__(self):
        super().__init__(io.BytesIO(), encoding="utf-8", write_through=True)

    def getvalue(self):
        return self.buffer.getvalue().decode("utf-8")


def _write_test_wav(path, seconds=0.5, rate=48000):
    frames = int(seconds * rate)
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(struct.pack("<%dh" % frames, *([1200, -1200] * (frames // 2))))


class CaramelCoreTests(unittest.TestCase):
    def test_strip_pause_tokens_removes_only_known_markers(self):
        self.assertEqual(
            rbxcaramel.strip_pause_tokens("Wait <p:200> look at this <p:500> right now <p:900> done."),
            "Wait look at this right now done.",
        )
        self.assertEqual(rbxcaramel.strip_pause_tokens("  hello   world  "), "hello world")

    def test_chunk_script_keeps_short_text_intact(self):
        text = "Welcome back! <p:200> Here is the new synth patch."
        self.assertEqual(rbxcaramel.chunk_script(text, max_words=28), [text])
        self.assertEqual(rbxcaramel.chunk_script("   "), [])

    def test_chunk_script_splits_long_script_without_breaking_pause_tags(self):
        text = (
            "First sentence has a clean hook <p:200> to grab viewers right away. "
            "Second sentence walks through the chord progression <p:500> and explains the filter sweep cleanly. "
            "Third sentence introduces the drop with crisp percussion, heavy bass, and tight stereo width. "
            "Fourth sentence closes with a quick call to action <p:900> so people remember the track."
        )
        chunks = rbxcaramel.chunk_script(text, max_words=20)
        self.assertGreaterEqual(len(chunks), 3)
        for ch in chunks:
            self.assertLessEqual(len(ch.split()), 20)
            self.assertNotIn("<p:", ch.replace("<p:200>", "").replace("<p:500>", "").replace("<p:900>", ""))
        self.assertEqual(" ".join(chunks), " ".join(text.split()))

    def test_guidance_schedule_shapes_and_bounds(self):
        if rbxcaramel.np is None:
            self.skipTest("numpy not installed")
        for name in rbxcaramel.SCHEDULES:
            t, w, zero = rbxcaramel._guidance_schedule(16, name)
            self.assertEqual(len(t), 17)
            self.assertEqual(len(w), 16)
            self.assertGreaterEqual(zero, 1)
            self.assertAlmostEqual(float(t[0]), 1.0, places=5)
            self.assertAlmostEqual(float(t[-1]), 0.0, places=5)
            self.assertTrue(all(float(v) == 0.0 for v in w[:zero]))

    def test_write_wav_roundtrip(self):
        if rbxcaramel.np is None:
            self.skipTest("numpy not installed")
        np = rbxcaramel.np
        with tempfile.TemporaryDirectory() as tmp:
            out = os.path.join(tmp, "out.wav")
            samples = np.sin(np.linspace(0, 20.0, 4800, dtype=np.float32)) * 0.4
            rbxcaramel.write_wav(out, samples, rbxcaramel.SAMPLE_RATE)
            self.assertTrue(os.path.isfile(out))
            dur = rbxtts._wav_duration(out)
            self.assertAlmostEqual(dur, 0.1, places=2)


class RbxTtsManagerTests(unittest.TestCase):
    def setUp(self):
        self.here = tempfile.mkdtemp(prefix="tts ")
        self.addCleanup(shutil.rmtree, self.here, True)

    def test_hardware_detection_matrix(self):
        self.assertEqual(rbxtts.detect_hardware("darwin", "arm64", False)["preferred_backend"], "mlx")
        self.assertEqual(rbxtts.detect_hardware("linux", "x86_64", True)["preferred_backend"], "mlx-cuda")
        self.assertEqual(rbxtts.detect_hardware("win32", "AMD64", True)["preferred_backend"], "torch-cuda")
        self.assertEqual(rbxtts.detect_hardware("linux", "x86_64", False)["preferred_backend"], "torch-cpu")

    def test_weights_present_requires_all_nonempty_files(self):
        self.assertFalse(rbxtts.weights_present(self.here))
        wdir = rbxtts.weights_dir(self.here)
        os.makedirs(wdir, exist_ok=True)
        for f in rbxtts.WEIGHT_FILES[:-1]:
            with open(os.path.join(wdir, f), "wb") as h:
                h.write(b"data")
        with open(os.path.join(wdir, rbxtts.WEIGHT_FILES[-1]), "wb"):
            pass
        self.assertFalse(rbxtts.weights_present(self.here))
        with open(os.path.join(wdir, rbxtts.WEIGHT_FILES[-1]), "wb") as h:
            h.write(b"ok")
        self.assertTrue(rbxtts.weights_present(self.here))

    def test_setup_weights_downloads_all_files_and_reports_progress(self):
        seen_urls = []
        progress = []

        def fake_fetch(url, dest, on_fraction=None):
            seen_urls.append(url)
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            with open(dest, "wb") as f:
                f.write(b"weights")
            if on_fraction:
                on_fraction(0.5)
                on_fraction(1.0)

        wdir = rbxtts.setup_weights(self.here, progress.append, fetch=fake_fetch)
        self.assertTrue(rbxtts.weights_present(self.here))
        self.assertEqual(wdir, rbxtts.weights_dir(self.here))
        self.assertEqual(len(seen_urls), len(rbxtts.WEIGHT_FILES))
        self.assertTrue(all(u.startswith(rbxtts.HF_BASE + "/") for u in seen_urls))
        self.assertEqual(progress[-1], 1.0)
        self.assertTrue(all(0.0 <= p <= 1.0 for p in progress))

    def test_synthesize_uses_cache_on_second_call_and_validates_inputs(self):
        with self.assertRaises(ValueError):
            rbxtts.synthesize(self.here, "   ", os.path.join(self.here, "a.wav"))
        with self.assertRaises(ValueError):
            rbxtts.synthesize(self.here, "hello", os.path.join(self.here, "a.wav"), voice="unknown")
        with self.assertRaises(ValueError):
            rbxtts.synthesize(self.here, "hello", os.path.join(self.here, "a.wav"), tone="angry")

        # Populate fake weights
        wdir = rbxtts.weights_dir(self.here)
        os.makedirs(wdir, exist_ok=True)
        for f in rbxtts.WEIGHT_FILES:
            with open(os.path.join(wdir, f), "wb") as h:
                h.write(b"x")

        calls = []

        def fake_run(cmd, **kw):
            calls.append(cmd)
            out_idx = cmd.index("--output") + 1
            _write_test_wav(cmd[out_idx], seconds=0.4, rate=48000)
            return mock.Mock(returncode=0, stdout=json.dumps({"ok": True, "duration": 0.4, "took": 0.12, "backend": "torch:cpu"}) + "\n", stderr="")

        out1 = os.path.join(self.here, "first.wav")
        out2 = os.path.join(self.here, "second.wav")
        with mock.patch.object(rbxtts, "runtime_info", return_value=("/fake/python", "torch:cpu")), \
                mock.patch("rbxtts.subprocess.run", side_effect=fake_run):
            r1 = rbxtts.synthesize(self.here, "Hello Fridae!", out1, voice="caramel-2-female", tone="happy", best_of=2)
            r2 = rbxtts.synthesize(self.here, "Hello Fridae!", out2, voice="caramel-2-female", tone="happy", best_of=2)

        self.assertEqual(len(calls), 1, "second synthesis with same args should hit cache")
        self.assertFalse(r1["cached"])
        self.assertTrue(r2["cached"])
        self.assertTrue(os.path.isfile(out1))
        self.assertTrue(os.path.isfile(out2))

    def test_cli_check_and_voices(self):
        import rbx
        for argv, check_fn in (
            (["tts", "check", "--data", self.here, "--json"], lambda d: d["model_id"] == "caramel-2" and d["ok"] is True),
            (["tts", "voices"], lambda d: any(v["id"] == "caramel-2-female" for v in d["voices"]) and "excited" in d["tones"]),
        ):
            buf = _Capture()
            err = _Capture()
            with redirect_stdout(buf), redirect_stderr(err):
                rbx.main(argv)
            data = json.loads(buf.getvalue())
            self.assertTrue(check_fn(data), data)

    def test_worker_env_strips_pyinstaller_internal_and_restores_library_paths(self):
        fake_meipass = os.path.join(self.here, "_internal")
        os.makedirs(fake_meipass, exist_ok=True)
        fake_env = {
            "PATH": os.environ.get("PATH", ""),
            "PYTHONPATH": fake_meipass + os.pathsep + "/keep/me",
            "PYTHONHOME": fake_meipass,
            "LD_LIBRARY_PATH": fake_meipass + os.pathsep + "/usr/lib",
            "LD_LIBRARY_PATH_ORIG": "/orig/lib",
            "DYLD_LIBRARY_PATH": fake_meipass,
            "DYLD_LIBRARY_PATH_ORIG": "",
        }
        with mock.patch.dict(os.environ, fake_env, clear=True), \
                mock.patch.object(rbxtts.sys, "frozen", True, create=True), \
                mock.patch.object(rbxtts.sys, "_MEIPASS", fake_meipass, create=True):
            env = rbxtts._worker_env()
        self.assertNotIn(fake_meipass, env.get("PYTHONPATH", ""))
        self.assertEqual(env.get("PYTHONPATH"), "/keep/me")
        self.assertNotIn("PYTHONHOME", env)
        self.assertEqual(env.get("LD_LIBRARY_PATH"), "/orig/lib")
        self.assertNotIn("LD_LIBRARY_PATH_ORIG", env)
        self.assertNotIn("DYLD_LIBRARY_PATH", env)
        self.assertNotIn("DYLD_LIBRARY_PATH_ORIG", env)

    def test_probe_python_requires_real_mlx_accelerator_and_matches_detect_backend(self):
        # Simulate a non-macOS venv where mlx.core imports cleanly but neither Metal nor CUDA is available
        # and torch is not installed: _probe_python MUST return None, matching detect_backend().
        fake_site = os.path.join(self.here, "fake-site")
        os.makedirs(os.path.join(fake_site, "mlx"), exist_ok=True)
        for mod in ("tokenizers", "numpy", "scipy", "soundfile", "pyloudnorm"):
            with open(os.path.join(fake_site, f"{mod}.py"), "w", encoding="utf-8") as f:
                f.write("# stub\n")
        with open(os.path.join(fake_site, "mlx", "__init__.py"), "w", encoding="utf-8") as f:
            f.write("")
        with open(os.path.join(fake_site, "mlx", "nn.py"), "w", encoding="utf-8") as f:
            f.write("")
        with open(os.path.join(fake_site, "mlx", "core.py"), "w", encoding="utf-8") as f:
            f.write(
                "class metal:\n"
                "    @staticmethod\n"
                "    def is_available(): return False\n"
                "class cuda:\n"
                "    @staticmethod\n"
                "    def is_available(): return False\n"
            )
        # Ensure torch cannot be imported in the stubbed child even if host has torch
        with open(os.path.join(fake_site, "torch.py"), "w", encoding="utf-8") as f:
            f.write("raise ImportError('no torch')\n")
        with mock.patch.dict(os.environ, {"PYTHONPATH": fake_site}, clear=False):
            import sys as _sys
            self.assertIsNone(rbxtts._probe_python(_sys.executable))

    def test_detect_backend_detail_preserves_error_reasons_and_isolates_metal_from_cuda_error(self):
        class _FakeMetal:
            @staticmethod
            def is_available():
                return True

        class _BrokenCuda:
            @staticmethod
            def is_available():
                raise RuntimeError("cuda probe exploded")

        fake_mx = types.SimpleNamespace(metal=_FakeMetal, cuda=_BrokenCuda)
        fake_mlx = types.SimpleNamespace(core=fake_mx, nn=types.SimpleNamespace())
        with mock.patch.dict("sys.modules", {"mlx": fake_mlx, "mlx.core": fake_mx, "mlx.nn": fake_mlx.nn}):
            backend, detail = rbxcaramel.detect_backend_detail()
        self.assertEqual(backend, "mlx")
        self.assertIn("metal", detail)

        # When neither MLX nor Torch works, detect_backend_detail returns an actionable reason
        fake_mx_off = types.SimpleNamespace(
            metal=types.SimpleNamespace(is_available=lambda: False),
            cuda=types.SimpleNamespace(is_available=lambda: False),
        )
        fake_mlx_off = types.SimpleNamespace(core=fake_mx_off, nn=types.SimpleNamespace())
        with mock.patch.dict("sys.modules", {"mlx": fake_mlx_off, "mlx.core": fake_mx_off, "mlx.nn": fake_mlx_off.nn, "torch": None}), \
                mock.patch.object(rbxcaramel.sys, "platform", "linux"):
            backend, detail = rbxcaramel.detect_backend_detail()
        self.assertIsNone(backend)
        self.assertIn("mlx:", detail)
        self.assertIn("torch:", detail)

    def test_setup_runtime_mlx_cuda_falls_back_to_torch_when_mlx_probe_fails(self):
        vp = rbxtts.venv_python(self.here)
        os.makedirs(os.path.dirname(vp), exist_ok=True)
        with open(vp, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n")
        installed = []
        probe_results = iter([None, "torch:cuda"])

        def fake_pip(uv, py, pkgs, what, extra_args=None):
            installed.append(list(pkgs))

        with mock.patch.object(rbxtts, "runtime_info", return_value=(None, None)), \
                mock.patch.object(rbxtts, "detect_hardware", return_value={"kind": "nvidia-linux", "label": "NVIDIA", "preferred_backend": "mlx-cuda"}), \
                mock.patch.object(rbxtts, "_nvidia_cuda_major", return_value=12), \
                mock.patch.object(rbxtts, "_pip_install", side_effect=fake_pip), \
                mock.patch.object(rbxtts, "_probe_python", side_effect=lambda _: next(probe_results)):
            got = rbxtts.setup_runtime(self.here)
        self.assertEqual(got, vp)
        self.assertTrue(any(any(p.startswith("mlx[cuda") for p in call) for call in installed), installed)
        self.assertTrue(any("nvidia-cuda-runtime-cu12" in call for call in installed), installed)
        self.assertTrue(any("torch" in call for call in installed), installed)

    def test_setup_runtime_mlx_cuda13_selects_cuda13_extra(self):
        vp = rbxtts.venv_python(self.here)
        os.makedirs(os.path.dirname(vp), exist_ok=True)
        with open(vp, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n")
        installed = []

        def fake_pip(uv, py, pkgs, what, extra_args=None):
            installed.append(list(pkgs))

        with mock.patch.object(rbxtts, "runtime_info", return_value=(None, None)), \
                mock.patch.object(rbxtts, "detect_hardware", return_value={"kind": "nvidia-linux", "label": "NVIDIA", "preferred_backend": "mlx-cuda"}), \
                mock.patch.object(rbxtts, "_nvidia_cuda_major", return_value=13), \
                mock.patch.object(rbxtts, "_pip_install", side_effect=fake_pip), \
                mock.patch.object(rbxtts, "_probe_python", return_value="mlx:cuda"):
            got = rbxtts.setup_runtime(self.here)
        self.assertEqual(got, vp)
        self.assertEqual(len(installed), 1)
        self.assertIn("mlx[cuda13]==0.32.5", installed[0])


class UniversalShortsAudioAndRecipeTests(unittest.TestCase):
    def test_caramel_voice_helper_and_pause_stripping(self):
        self.assertTrue(promo_audio.is_caramel_voice("caramel-2-female"))
        self.assertTrue(promo_audio.is_caramel_voice("caramel-2-male"))
        self.assertFalse(promo_audio.is_caramel_voice("af_heart"))
        self.assertEqual(promo_audio._strip_pause_tags("Wait <p:200> look <p:900> now"), "Wait look now")
        aligned = promo_audio.align_to_script(
            "Wait <p:200> look now",
            [{"text": "Wait", "start": 0.0, "end": 0.3}, {"text": "look", "start": 0.5, "end": 0.8}, {"text": "now", "start": 0.85, "end": 1.1}],
        )
        self.assertEqual([w["text"] for w in aligned], ["Wait", "look", "now"])

    def test_caramel_voice_runs_without_remotion_and_strips_pauses_when_whisper_ready(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_wav = os.path.join(tmp, "vo.wav")

            def fake_synth(data_dir, text, raw_wav, **kw):
                _write_test_wav(raw_wav, seconds=1.2, rate=48000)
                return {"ok": True, "duration": 1.2, "backend": "mlx"}

            # Case 1: promo engine NOT installed -> standalone Caramel-2 still works via rbx_promo action="voice"
            with mock.patch("rbxpaths.WORK", tmp), \
                    mock.patch.object(promo_engine, "status", return_value={"ready": False, "missing": ["renderer"], "download_mb": 200}), \
                    mock.patch.object(promo_engine, "engine_dir", return_value=tmp), \
                    mock.patch.object(rbxtts, "synthesize", side_effect=fake_synth):
                res = rbxkit_mcp.handle({
                    "method": "tools/call",
                    "params": {
                        "name": "rbx_promo",
                        "arguments": {
                            "action": "voice",
                            "text": "Check this out <p:200> right now.",
                            "voice": "caramel-2-male",
                            "tone": "excited",
                            "out": out_wav,
                        },
                    },
                })
            self.assertFalse(res["isError"], res)
            payload = json.loads(res["content"][0]["text"])
            self.assertEqual(payload["engine"], "caramel-2")
            self.assertEqual(payload["voice"], "caramel-2-male")
            self.assertEqual(payload["tone"], "excited")
            self.assertTrue(os.path.isfile(out_wav))

            # Case 2: promo engine installed -> Whisper checks coverage against pause-stripped text
            out_wav2 = os.path.join(tmp, "vo2.wav")
            fake_words = {
                "duration": 1.2,
                "words": [
                    {"text": "Check", "start": 0.0, "end": 0.2},
                    {"text": "this", "start": 0.2, "end": 0.4},
                    {"text": "out", "start": 0.4, "end": 0.6},
                    {"text": "right", "start": 0.8, "end": 1.0},
                    {"text": "now", "start": 1.0, "end": 1.2},
                ],
            }
            with mock.patch.object(promo_engine, "status", return_value={"ready": True, "missing": [], "download_mb": 0}), \
                    mock.patch.object(promo_engine, "engine_dir", return_value=tmp), \
                    mock.patch.object(promo_engine, "ffmpeg", return_value="/usr/bin/ffmpeg"), \
                    mock.patch.object(promo_audio, "_to_pcm16", side_effect=lambda src, dst: shutil.copyfile(src, dst)), \
                    mock.patch.object(promo_audio, "transcribe", return_value=fake_words), \
                    mock.patch.object(rbxtts, "synthesize", side_effect=fake_synth):
                res2 = promo_audio.voice(
                    "Check this out <p:500> right now.", out_wav2,
                    voice="caramel-2-female", tone="happy", best_of=2,
                )
            self.assertEqual(res2["engine"], "caramel-2")
            self.assertEqual([w["text"] for w in res2["words"]], ["Check", "this", "out", "right", "now."])

    def test_recipe_validates_caramel_audio_options(self):
        with tempfile.TemporaryDirectory() as tmp:
            clip = os.path.join(tmp, "clip.mp4")
            with open(clip, "wb") as f:
                f.write(b"x")
            base = {
                "version": 1,
                "size": [1080, 1920],
                "fps": 30,
                "style": "hype",
                "scenes": [{"clip": clip, "in": 0, "out": 3}],
                "audio": {
                    "voice_text": "Hello <p:200> world!",
                    "voice_model": "caramel-2-female",
                    "voice_tone": "excited",
                    "voice_best_of": 4,
                    "voice_seed": 697,
                },
            }
            with mock.patch("rbxpromo.probe.probe", return_value={"duration": 10.0}):
                self.assertEqual(promo_recipe.validate(base, tmp), [])
                bad = json.loads(json.dumps(base))
                bad["audio"]["voice_tone"] = "whispery"
                bad["audio"]["voice_best_of"] = 9
                problems = promo_recipe.validate(bad, tmp)
            self.assertTrue(any("voice_tone" in p for p in problems), problems)
            self.assertTrue(any("voice_best_of" in p for p in problems), problems)

    def test_elevenlabs_config_voices_and_synthesis(self):
        self.assertTrue(rbxtts.is_elevenlabs_voice("elevenlabs:21m00Tcm4TlvDq8ikWAM"))
        self.assertFalse(rbxtts.is_elevenlabs_voice("elevenlabs:../evil"))
        self.assertEqual(
            rbxtts.elevenlabs_pause_text("One <p:200> two <p:500> three <p:900>."),
            'One <break time="0.2s" /> two <break time="0.5s" /> three <break time="0.9s" />.',
        )
        with tempfile.TemporaryDirectory() as tmp:
            el_file = os.path.join(tmp, "elevenlabs.json")
            with open(el_file, "w", encoding="utf-8") as f:
                json.dump({
                    "api_key": "sk_test_1234567890",
                    "model_id": "eleven_flash_v2_5",
                    "voices": [
                        {"id": "elevenlabs:21m00Tcm4TlvDq8ikWAM", "label": "ElevenLabs · Rachel", "engine": "elevenlabs", "sample_rate": 44100}
                    ],
                }, f)

            class _FakeResp:
                def __enter__(self): return self
                def __exit__(self, *a): return False
                def read(self): return b"ID3" + b"\x00" * 512

            out_audio = os.path.join(tmp, "el_out.mp3")
            with mock.patch.dict(os.environ, {"FRIDAE_ELEVENLABS_FILE": el_file}, clear=False):
                ids = [v["id"] for v in rbxtts.all_voices()]
                self.assertIn("elevenlabs:21m00Tcm4TlvDq8ikWAM", ids)
                with mock.patch("urllib.request.urlopen", return_value=_FakeResp()) as m_open, \
                        mock.patch("shutil.which", return_value=None):
                    r1 = rbxtts.synthesize(tmp, "Hello <p:200> world", out_audio, voice="elevenlabs:21m00Tcm4TlvDq8ikWAM")
                    self.assertTrue(r1["ok"])
                    self.assertEqual(r1["backend"], "elevenlabs")
                    self.assertEqual(r1["model_id"], "eleven_flash_v2_5")
                    self.assertTrue(os.path.isfile(out_audio))
                    self.assertEqual(m_open.call_count, 1)
                    # Second call hits cached MP3 with zero extra HTTP call
                    r2 = rbxtts.synthesize(tmp, "Hello <p:200> world", out_audio, voice="elevenlabs:21m00Tcm4TlvDq8ikWAM")
                    self.assertEqual(m_open.call_count, 1)
                    self.assertEqual(r2["backend"], "elevenlabs")


if __name__ == "__main__":
    unittest.main()
