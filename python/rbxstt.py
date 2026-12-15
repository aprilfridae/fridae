"""`rbx stt ...`: speech to text for voice messages, on this computer, with NVIDIA's Parakeet TDT 0.6B v3 run by
sherpa-onnx (int8 ONNX, CPU; 25 European languages, punctuation and capitals). The model (about 490 MB) is fetched
once into the app's own folder; nothing leaves the computer."""
import argparse, io, ipaddress, json, math, os, re, shutil, sys, tarfile, time, unicodedata, urllib.parse, wave
import rbxpaths

MODEL = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8"
MODEL_URL = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/%s.tar.bz2" % MODEL
MODEL_BYTES = 487_211_443
MODEL_LABEL = "Parakeet TDT 0.6B v3"
FILES = ("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt")
USER_AGENT = "fridae-studios"
_RECOGNIZER = None


class SttError(RuntimeError):
    pass


def model_dir(data):
    return os.path.join(data, "models", MODEL)


def model_present(data):
    d = model_dir(data)
    return all(os.path.isfile(os.path.join(d, f)) and os.path.getsize(os.path.join(d, f)) > 0 for f in FILES)


def engine_present():
    try:
        import sherpa_onnx  # noqa: F401
        return True
    except ImportError:
        return False


def check(data):
    return {"engine": engine_present(), "model": model_present(data), "model_name": MODEL_LABEL, "model_bytes": MODEL_BYTES}


# ------------------------------------------------------------------ setup (the model download)
def download(url, dest, on_fraction=None, timeout=60):
    import http.client, urllib.error, urllib.request
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    part = dest + ".part"
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r, open(part, "wb") as f:
            total, got = int(r.headers.get("Content-Length") or 0), 0
            for chunk in iter(lambda: r.read(1 << 20), b""):
                f.write(chunk)
                got += len(chunk)
                if on_fraction and total:
                    on_fraction(min(1.0, got / total))
        if total and got != total:
            raise SttError("The download stopped early (%d of %d bytes). Try again." % (got, total))
        rbxpaths.replace(part, dest)
    except SttError:
        rbxpaths.rm_quiet(part)
        raise
    except (urllib.error.URLError, http.client.HTTPException, OSError, ValueError) as e:
        rbxpaths.rm_quiet(part)
        raise SttError("Could not download the speech model: %s. Check the internet connection and try again." % e)
    except BaseException:
        rbxpaths.rm_quiet(part)
        raise


def _safe_members(tar, root):
    """Only plain files under the archive's own top folder, never links or paths that climb out."""
    for m in tar.getmembers():
        name = m.name.replace("\\", "/")
        if not m.isfile() or name.startswith("/") or ".." in name.split("/"):
            continue
        if not name.startswith(root + "/"):
            continue
        yield m


def setup(data, progress=lambda fraction: None, fetch=download):
    """Fetch and unpack the model into `data/models`. Returns True when it is in place."""
    if model_present(data):
        progress(1.0)
        return True
    models = os.path.join(data, "models")
    os.makedirs(models, exist_ok=True)
    archive = os.path.join(models, MODEL + ".tar.bz2")
    # unpack beside the final folder and move it into place in one step, so a half-written model is never seen as ready
    part = os.path.join(models, "." + MODEL + ".part")
    shutil.rmtree(part, ignore_errors=True)
    fetch(MODEL_URL, archive, lambda f: progress(f * 0.92))
    try:
        with tarfile.open(archive, "r:bz2") as tar:
            members = list(_safe_members(tar, MODEL))
            if not members:
                raise SttError("The speech model's archive had nothing usable in it.")
            for i, m in enumerate(members):
                tar.extract(m, path=part, set_attrs=False, filter="data")
                progress(0.92 + 0.08 * (i + 1) / len(members))
        shutil.rmtree(model_dir(data), ignore_errors=True)
        os.replace(os.path.join(part, MODEL), model_dir(data))
    except (tarfile.TarError, OSError, EOFError) as e:
        raise SttError("Could not unpack the speech model: %s" % e)
    finally:
        rbxpaths.rm_quiet(archive)
        shutil.rmtree(part, ignore_errors=True)
    if not model_present(data):
        raise SttError("The speech model did not unpack fully. Try again.")
    progress(1.0)
    return True


# ------------------------------------------------------------------ transcribing
_NOISE_TAGS = re.compile(r"\[[^\]]*\]|\([^)]*\)|\*[^*]*\*|[♪♫]+")
_LANG_CODE = re.compile(r"^[a-z]{2,3}(?:-[a-z0-9]{2,4})?$")
SILENCE_DBFS = -55.0


def clean_transcript(text):
    """Strip non-speech noise tags ('[BLANK_AUDIO]', '(coughing)', '♪') and drop punctuation-only noise."""
    words = _NOISE_TAGS.sub(" ", text or "")
    if not any(unicodedata.category(ch)[0] in ("L", "N") for ch in words):
        return ""
    return " ".join(words.split())


def normalize_language(code):
    raw = (code or "").strip().lower().replace("_", "-")
    if raw in ("", "auto", "detect"):
        return ""
    return raw.split("-", 1)[0] if _LANG_CODE.match(raw) else ""


def is_loopback_url(url):
    """True only for http:// URLs pointing strictly to loopback (127.0.0.1, ::1, localhost)."""
    try:
        parsed = urllib.parse.urlparse((url or "").strip())
    except ValueError:
        return False
    if parsed.scheme not in ("http", "https") or not parsed.hostname:
        return False
    host = parsed.hostname.strip().lower()
    if host == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


def heard_speech(samples, rate):
    """False for digital/near silence so empty clips skip the speech model completely."""
    n = len(samples)
    if n == 0 or rate <= 0:
        return False
    step = max(1, int(rate * 0.03))
    thresh = 10.0 ** (SILENCE_DBFS / 20.0)
    thresh_sq = thresh * thresh
    for i in range(0, n, step):
        seg = samples[i : i + step]
        if len(seg) == 0:
            continue
        mean_sq = float((seg * seg).mean())
        if mean_sq > thresh_sq:
            return True
    return False


def _threads():
    # Parakeet TDT 0.6B v3 int8 benchmarks faster capped at 4 intra-op CPU threads.
    n = os.cpu_count() or 4
    return max(2, min(4, n - 1))


def recognizer(data):
    global _RECOGNIZER
    if _RECOGNIZER is None:
        if not engine_present():
            raise SttError("The speech engine (sherpa-onnx) is not part of this build.")
        if not model_present(data):
            raise SttError("The speech model is not downloaded yet.")
        import sherpa_onnx
        d = model_dir(data)
        _RECOGNIZER = sherpa_onnx.OfflineRecognizer.from_transducer(
            encoder=os.path.join(d, "encoder.int8.onnx"), decoder=os.path.join(d, "decoder.int8.onnx"),
            joiner=os.path.join(d, "joiner.int8.onnx"), tokens=os.path.join(d, "tokens.txt"), num_threads=_threads(),
            model_type="nemo_transducer", decoding_method="greedy_search", debug=False)
    return _RECOGNIZER


def read_wav(path):
    """A WAV file's samples as float32 mono in -1..1, with its sample rate (8/16/24/32-bit PCM or float)."""
    import numpy as np
    with wave.open(path, "rb") as w:
        rate, channels, width, frames = w.getframerate(), w.getnchannels(), w.getsampwidth(), w.getnframes()
        raw = w.readframes(frames)
    if width == 2:
        a = np.frombuffer(raw, dtype="<i2").astype(np.float32) / 32768.0
    elif width == 1:
        a = (np.frombuffer(raw, dtype=np.uint8).astype(np.float32) - 128.0) / 128.0
    elif width == 4:
        a = np.frombuffer(raw, dtype="<i4").astype(np.float32) / 2147483648.0
    elif width == 3:
        b = np.frombuffer(raw, dtype=np.uint8).reshape(-1, 3).astype(np.int32)
        a = ((b[:, 0] | (b[:, 1] << 8) | (b[:, 2] << 16)) - ((b[:, 2] & 0x80) << 17)).astype(np.float32) / 8388608.0
    else:
        raise SttError("Unsupported WAV sample width: %d bytes" % width)
    if channels > 1:
        a = a.reshape(-1, channels).mean(axis=1)
    return a, rate


def transcribe(data, path):
    """The words in a WAV file: {"text", "seconds", "took"}."""
    if not os.path.isfile(path):
        raise SttError("No such audio file: %s" % path)
    return _decode(data, path)


def _decode(data, source):
    try:
        samples, rate = read_wav(source)
    except (wave.Error, EOFError, ValueError) as e:
        raise SttError("Fridae could only read a WAV recording here (%s)." % e)
    seconds = len(samples) / float(rate or 1)
    if seconds < 0.15 or not heard_speech(samples, rate):
        return {"text": "", "seconds": round(seconds, 2), "took": 0.0}
    t0 = time.monotonic()
    rec = recognizer(data)
    stream = rec.create_stream()
    stream.accept_waveform(rate, samples)
    rec.decode_stream(stream)
    raw_text = " ".join(stream.result.text.split())
    text = raw_text if os.environ.get("FRIDAE_STT_KEEP_TAGS") == "1" else clean_transcript(raw_text)
    return {"text": text, "seconds": round(seconds, 2), "took": round(time.monotonic() - t0, 2)}


# ------------------------------------------------------------------ the command line
def _say(line):
    print(line, flush=True)


def serve(data, pipe, emit):
    """One local decoder for successive dictation windows. The app sends a
    little-endian u32 byte count followed by WAV bytes, and closes stdin on exit."""
    load_error = None
    try:
        recognizer(data)  # start loading while the microphone is opening
    except Exception as exc:
        load_error = str(exc) or "Could not load the speech model."
    while True:
        header = pipe.read(4)
        if len(header) != 4:
            break
        size = int.from_bytes(header, "little")
        if not 0 < size <= 64 * 1024 * 1024:
            break
        wav = pipe.read(size)
        if len(wav) != size:
            break
        if load_error:
            emit(json.dumps({"ok": False, "error": load_error}))
            return
        try:
            reply = dict(_decode(data, io.BytesIO(wav)), ok=True)
        except Exception as exc:
            reply = {"ok": False, "error": str(exc) or "Could not transcribe speech."}
        del wav
        emit(json.dumps(reply))
        del reply


def _cmd_serve(a):
    serve(a.data, sys.stdin.buffer, _say)


def _cmd_transcribe(a):
    try:
        out = transcribe(a.data, a.file)
        _say(json.dumps(dict(out, ok=True)))
    except SttError as e:
        _say(json.dumps({"ok": False, "error": str(e)}))
        sys.exit(1)


def _cmd_setup(a):
    last = {"tenth": -1}

    def progress(fraction):
        if a.json_progress:
            _say(json.dumps({"step": "model", "fraction": round(fraction, 3)}))
        else:
            tenth = int(fraction * 10)
            if tenth != last["tenth"]:
                last["tenth"] = tenth
                _say("model: %d%%" % int(fraction * 100))

    try:
        setup(a.data, progress)
        _say(json.dumps({"ready": True}) if a.json_progress else "ready: true")
    except SttError as e:
        _say(json.dumps({"ready": False, "error": str(e)}) if a.json_progress else "ready: false")
        if not a.json_progress:
            print(e, file=sys.stderr, flush=True)
        sys.exit(1)


def _cmd_check(a):
    st = check(a.data)
    if a.json:
        _say(json.dumps(st))
    else:
        for k, v in st.items():
            _say("%s: %s" % (k, v))


def register(sub):
    p = sub.add_parser("stt", help="speech to text for voice messages (Parakeet TDT 0.6B v3 via sherpa-onnx, on this computer)")
    s = p.add_subparsers(dest="stt_cmd", required=True)

    def common(x):
        x.add_argument("--data", required=True, help="the speech folder (the app's own stt folder beside its knowledge index)")

    x = s.add_parser("serve", help="decode successive length-prefixed WAVs from stdin")
    common(x)
    x.set_defaults(fn=_cmd_serve)
    x = s.add_parser("transcribe", help="print the words in a WAV file as JSON")
    common(x)
    x.add_argument("--file", required=True, help="a WAV recording (any rate; mono or stereo)")
    x.set_defaults(fn=_cmd_transcribe)
    x = s.add_parser("setup", help="fetch the speech model (about 490 MB, once)")
    common(x)
    x.add_argument("--json-progress", action="store_true", help="one JSON line per progress step, for the app")
    x.set_defaults(fn=_cmd_setup)
    x = s.add_parser("check", help="what is in place (no network)")
    common(x)
    x.add_argument("--json", action="store_true")
    x.set_defaults(fn=_cmd_check)
