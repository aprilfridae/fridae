"""Local voiceover (Kokoro) and word timing (Whisper) for the promo maker, cached in engine_dir()/cache/."""
import hashlib, json, os, re, subprocess, tempfile

import rbxpaths
from rbxpromo import engine

_CACHE_VERSION, _TIMEOUT = "1", 900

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
    engine.require_ready()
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
    engine.require_ready()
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

def align_to_script(text, words):
    tokens = [t for t in str(text).split() if _norm(t)]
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

def voice(text, out_wav, voice="af_heart"):
    if not str(text).strip():
        raise ValueError("There is no text to speak.")
    engine.require_ready()
    cached_wav = os.path.join(_cache_dir(), "voice-" + _key("voice", text, voice) + ".wav")
    if not os.path.isfile(cached_wav):
        with tempfile.TemporaryDirectory() as tmp:
            txt, raw, wav = (os.path.join(tmp, n) for n in ("text.txt", "raw.wav", "voice.wav"))
            with open(txt, "w", encoding="utf-8") as f:
                f.write(str(text))
            _run_node("voice.mjs", txt, raw, voice)
            if not os.path.isfile(raw):
                raise engine.EngineError("The voice model finished without writing a sound file.")
            _to_pcm16(raw, wav)
            rbxpaths.copy_atomic(wav, cached_wav)
    words = transcribe(cached_wav)
    heard = sum(len(_norm(w["text"])) for w in words["words"])
    wanted = sum(len(_norm(t)) for t in str(text).split())
    if wanted and heard < 0.8 * wanted:
        raise engine.EngineError(f"The voice covered only part of the script ({heard} of {wanted} letters were "
                                 "recognised). Shorten the text or try again.")
    rbxpaths.copy_atomic(cached_wav, out_wav)
    return {"file": out_wav, "duration": words["duration"], "words": align_to_script(text, words["words"])}
