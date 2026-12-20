"""Local voiceover (Supertonic 3 / Caramel-2 / Kokoro) and word timing (Whisper) for Shorts & promos, cached in engine_dir()/cache/."""
import hashlib, json, os, re, subprocess, tempfile

import rbxpaths
from rbxpromo import engine

_CACHE_VERSION, _TIMEOUT = "2", 900
CARAMEL_VOICES = ("caramel-2-female", "caramel-2-male")


SUPERTONIC_VOICES = tuple(f"supertonic-{i}" for i in range(10))

def is_local_voice(name):
    return isinstance(name, str) and (name in CARAMEL_VOICES or name in SUPERTONIC_VOICES
                                      or bool(re.fullmatch(r"[a-z][fm]_[a-z0-9_]+", name)))

def is_caramel_voice(name):
    return isinstance(name, str) and name.strip().lower().startswith("caramel-2")


def is_elevenlabs_voice(name):
    return isinstance(name, str) and name.strip().startswith("elevenlabs:") and len(name.strip()) > len("elevenlabs:")


def supertonic_ready():
    renderer = os.path.join(engine.engine_dir(), "renderer")
    try:
        manifest = rbxpaths.read_json(os.path.join(renderer, "scripts", "supertonic-pack.json"), {})
        root = os.path.join(engine.engine_dir(), "voices", manifest["pack"])
        return (os.path.isfile(os.path.join(renderer, "node_modules", "sherpa-onnx-node", "package.json"))
                and bool(manifest["sizes"]) and all(os.path.getsize(os.path.join(root, name)) == size
                                                   for name, size in manifest["sizes"].items()))
    except (OSError, KeyError, ValueError, TypeError, AttributeError):
        return False


def default_voice():
    """Prefer a configured, available voice. Default to local Supertonic, then Kokoro."""
    try:
        cfg = rbxpaths.read_json(rbxpaths.CONFIG) or {}
        want = str(cfg.get("tts_voice") or "").strip()
        if want.startswith("supertonic-"):
            return want if want in SUPERTONIC_VOICES and supertonic_ready() else "af_heart"
        if is_caramel_voice(want):
            import rbxtts
            if rbxtts.check(rbxtts.default_data_dir())["model"]:
                return want
        elif is_elevenlabs_voice(want):
            import rbxtts
            if rbxtts.elevenlabs_config()["connected"]:
                return want
        elif want and want != "browser":
            return want
    except Exception:
        pass
    return "supertonic-0" if supertonic_ready() else "af_heart"


def _cache_dir():
    d = os.path.join(engine.engine_dir(), "cache")
    os.makedirs(d, exist_ok=True)
    return d

def _key(*parts):
    h = hashlib.sha256(_CACHE_VERSION.encode() + b"\0")
    for p in parts:
        h.update((p if isinstance(p, bytes) else str(p).encode("utf-8")) + b"\0")
    return h.hexdigest()

def _run_node(script, *args):
    engine.require_ready({"node", "renderer"})
    cmd = engine.node_cmd(os.path.join("scripts", script), *args)
    try:
        r = subprocess.run(cmd, cwd=os.path.join(engine.engine_dir(), "renderer"), env=engine.node_env(),
                           stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                           encoding="utf-8", errors="replace", timeout=_TIMEOUT, creationflags=rbxpaths.no_window())
    except (OSError, subprocess.TimeoutExpired) as e:
        raise engine.EngineError(f"{script} could not run: {e}")
    for line in reversed((r.stdout or "").splitlines()):
        if line.startswith("{"):
            try:
                data = json.loads(line)
                if data.get("ok"):
                    return data
            except ValueError:
                pass
    tail = "\n".join(((r.stderr or "") + (r.stdout or "")).strip().splitlines()[-10:])
    raise engine.EngineError(f"{script} failed (exit {r.returncode}). If the engine is half-installed run "
                             f"`python3 -m rbxpromo.engine install`.\n{tail}")

def _decode_16k(path, out_wav):
    r = subprocess.run([engine.ffmpeg(), "-nostdin", "-y", "-v", "error", "-i", path, "-vn", "-ac", "1", "-ar", "16000",
                        "-c:a", "pcm_s16le", "-f", "wav", out_wav],
                       env=engine.tool_env(), stdin=subprocess.DEVNULL, capture_output=True, timeout=600,
                       creationflags=rbxpaths.no_window())
    if r.returncode != 0:
        raise ValueError(f"Could not read audio from {path}: " + r.stderr.decode("utf-8", "replace").strip()[-300:])

def _to_pcm16(src, dst):
    r = subprocess.run([engine.ffmpeg(), "-nostdin", "-y", "-v", "error", "-i", src, "-c:a", "pcm_s16le", "-f", "wav", dst],
                       env=engine.tool_env(), stdin=subprocess.DEVNULL, capture_output=True, timeout=300,
                       creationflags=rbxpaths.no_window())
    if r.returncode != 0:
        raise engine.EngineError("Could not convert the voice to wav: " + r.stderr.decode("utf-8", "replace").strip()[-300:])

def transcribe(path, lang="en"):
    if not os.path.isfile(path):
        raise ValueError(f"Audio file not found: {path}")
    engine.require_ready({"node", "renderer", "whisper"})
    cached = os.path.join(_cache_dir(), "words-" + _key("transcribe", engine.sha256_of(path)) + ".json")
    data = rbxpaths.read_json(cached)
    if isinstance(data, dict) and "words" in data and "duration" in data:
        return data
    with tempfile.TemporaryDirectory() as tmp:
        wav = os.path.join(tmp, "in16k.wav")
        _decode_16k(path, wav)
        out = _run_node("transcribe.mjs", wav)
    data = {"words": out["words"], "duration": out["duration"]}
    rbxpaths.write_json(cached, data)
    return data

def _norm(s):
    return re.sub(r"[^a-z0-9]", "", s.lower())

def _strip_pause_tags(text):
    return re.sub(r"\s+", " ", re.sub(r"<p:(?:200|500|900)>", " ", str(text or ""))).strip()

def align_to_script(text, words):
    clean = _strip_pause_tags(text)
    tokens = [t for t in clean.split() if _norm(t)]
    if not words or "".join(_norm(t) for t in tokens) != "".join(_norm(w["text"]) for w in words):
        return words
    times = [(w["start"] + (w["end"] - w["start"]) * i / n, w["start"] + (w["end"] - w["start"]) * (i + 1) / n)
             for w in words for n in (len(_norm(w["text"])),) for i in range(n)]
    out, pos = [], 0
    for t in tokens:
        m = len(_norm(t))
        out.append({"text": t, "start": round(times[pos][0], 3), "end": round(times[pos + m - 1][1], 3)})
        pos += m
    return out

def voice(text, out_wav, voice=None, tone="normal", seed=697, best_of=4, steps=16):
    if not str(text).strip():
        raise ValueError("There is no text to speak.")
    chosen = (str(voice).strip() if voice else "") or default_voice()
    if is_caramel_voice(chosen):
        return _voice_caramel(str(text), out_wav, chosen, tone=tone or "normal", seed=seed, best_of=best_of, steps=steps)
    if is_elevenlabs_voice(chosen):
        return _voice_elevenlabs(str(text), out_wav, chosen)
    supertonic = chosen in SUPERTONIC_VOICES
    if chosen.startswith("supertonic-") and not supertonic:
        raise ValueError("Unknown Supertonic speaker.")
    engine.require_ready({"node", "renderer", "whisper"} if supertonic else None)
    cached_wav = os.path.join(_cache_dir(), "voice-" + _key("voice", text, chosen) + ".wav")
    if not os.path.isfile(cached_wav):
        with tempfile.TemporaryDirectory() as tmp:
            txt, raw, wav = (os.path.join(tmp, n) for n in ("text.txt", "raw.wav", "voice.wav"))
            with open(txt, "w", encoding="utf-8") as f:
                f.write(str(text))
            _run_node("supertonic.mjs" if supertonic else "voice.mjs", txt, raw, chosen)
            if not os.path.isfile(raw):
                raise engine.EngineError("The voice model finished without writing a sound file.")
            _to_pcm16(raw, wav)
            rbxpaths.copy_atomic(wav, cached_wav)
    words = transcribe(cached_wav)
    heard = sum(len(_norm(w["text"])) for w in words["words"])
    wanted = sum(len(_norm(t)) for t in _strip_pause_tags(text).split())
    if wanted and heard < 0.8 * wanted:
        raise engine.EngineError(f"The voice covered only part of the script ({heard} of {wanted} letters were "
                                 "recognised). Shorten the text or try again.")
    rbxpaths.copy_atomic(cached_wav, out_wav)
    return {"file": out_wav, "duration": words["duration"], "words": align_to_script(text, words["words"]),
            "voice": chosen, "engine": "supertonic-3" if supertonic else "kokoro"}


def _voice_caramel(text, out_wav, voice_name, tone="normal", seed=697, best_of=4, steps=16):
    import rbxtts
    data_dir = rbxtts.default_data_dir()
    engine_ready = engine.status().get("ready", False)
    ff = engine.ffmpeg() if engine_ready else None
    cached_wav = os.path.join(_cache_dir(), "caramel-" + _key("caramel", text, voice_name, tone, seed, best_of, steps) + ".wav")
    duration = None
    if not os.path.isfile(cached_wav):
        with tempfile.TemporaryDirectory() as tmp:
            raw = os.path.join(tmp, "raw.wav")
            wav = os.path.join(tmp, "voice.wav")
            try:
                res = rbxtts.synthesize(
                    data_dir, text, raw, voice=voice_name, tone=tone,
                    seed=int(seed), steps=int(steps), best_of=int(best_of), ffmpeg_path=ff,
                )
            except rbxtts.TtsError as exc:
                raise engine.EngineError(str(exc))
            duration = res.get("duration")
            if not os.path.isfile(raw):
                raise engine.EngineError("Caramel-2 finished without writing a sound file.")
            if engine_ready:
                _to_pcm16(raw, wav)
                rbxpaths.copy_atomic(wav, cached_wav)
            else:
                rbxpaths.copy_atomic(raw, cached_wav)
    if engine_ready:
        words = transcribe(cached_wav)
        clean_script = _strip_pause_tags(text)
        heard = sum(len(_norm(w["text"])) for w in words["words"])
        wanted = sum(len(_norm(t)) for t in clean_script.split())
        if wanted and heard < 0.8 * wanted:
            raise engine.EngineError(f"The voice covered only part of the script ({heard} of {wanted} letters were "
                                     "recognised). Shorten the text or try again.")
        rbxpaths.copy_atomic(cached_wav, out_wav)
        return {"file": out_wav, "duration": words["duration"], "words": align_to_script(clean_script, words["words"]),
                "voice": voice_name, "tone": tone, "engine": "caramel-2"}
    rbxpaths.copy_atomic(cached_wav, out_wav)
    if duration is None:
        duration = rbxtts._wav_duration(out_wav)
    return {"file": out_wav, "duration": round(float(duration or 0.0), 3), "words": [],
            "voice": voice_name, "tone": tone, "engine": "caramel-2"}


def _voice_elevenlabs(text, out_wav, voice_name):
    import rbxtts
    data_dir = rbxtts.default_data_dir()
    engine_ready = engine.status().get("ready", False)
    ff = engine.ffmpeg() if engine_ready else None
    cached_wav = os.path.join(_cache_dir(), "elevenlabs-" + _key("elevenlabs", text, voice_name) + ".wav")
    duration = None
    if not os.path.isfile(cached_wav):
        with tempfile.TemporaryDirectory() as tmp:
            raw = os.path.join(tmp, "raw.wav")
            wav = os.path.join(tmp, "voice.wav")
            try:
                res = rbxtts.synthesize_elevenlabs(data_dir, text, raw, voice=voice_name, ffmpeg_path=ff)
            except rbxtts.TtsError as exc:
                raise engine.EngineError(str(exc))
            duration = res.get("duration")
            if not os.path.isfile(raw):
                raise engine.EngineError("ElevenLabs finished without writing an audio file.")
            if engine_ready:
                _to_pcm16(raw, wav)
                rbxpaths.copy_atomic(wav, cached_wav)
            else:
                rbxpaths.copy_atomic(raw, cached_wav)
    if engine_ready:
        words = transcribe(cached_wav)
        clean_script = _strip_pause_tags(text)
        rbxpaths.copy_atomic(cached_wav, out_wav)
        return {"file": out_wav, "duration": words["duration"], "words": align_to_script(clean_script, words["words"]),
                "voice": voice_name, "engine": "elevenlabs"}
    rbxpaths.copy_atomic(cached_wav, out_wav)
    if duration is None:
        duration = rbxtts._wav_duration(out_wav)
    return {"file": out_wav, "duration": round(float(duration or 0.0), 3), "words": [],
            "voice": voice_name, "engine": "elevenlabs"}
