"""Texture generation with Google's Gemini image models (agy, API, or user hand-off)."""
import base64, contextlib, hashlib, json, os, re, secrets, shutil, signal, stat, subprocess, sys, threading, time, urllib.error, urllib.request
import rbxpaths
from rbxpaths import CONFIG, WORK, KitError

_WORK_AT_START, _CONFIG_AT_START = WORK, CONFIG
REQUESTS = _REQUESTS_AT_START = os.path.join(WORK, "texture-requests")
API = "https://generativelanguage.googleapis.com/v1beta"
DEFAULT_MODELS = ["gemini-nano-banana-2.1", "gemini-3.1-flash-image", "gemini-2.5-flash-image"]
NOT_TEXTURES = re.compile(
    r"\b(logo|logotype|wordmark|typograph\w*|font|lettering|letters?|text|caption|slogan|title screen|ui|hud|gui|"
    r"button|menu|icon|badge|banner|poster|thumbnail|layout|mockup|wireframe|interface)\b", re.I
)
KINDS = {
    "surface": ("Seamless tileable texture of {p}. Flat and evenly lit, seen straight on with no perspective, no cast shadows, "
                "no vignette, no border, no frame. The material fills the whole image edge to edge. "
                "No text, no letters, no numbers, no logos, no symbols, no objects."),
    "particle": ("{p}. A single white shape on a pure black background, for a game particle texture. Centred, with empty black "
                 "margin all round, greyscale only, no colour, no border, no frame, no text, no letters."),
    "decal": ("{p}. One isolated mark on a pure black background, for a game decal. Centred, with empty black margin all round, "
              "no border, no frame, no text, no letters, no logos."),
}
IMAGE_PATH = re.compile(r"[A-Za-z]:[\\/][^\r\n\"<>|?*]+?\.(?:png|jpe?g|webp)|/[^\r\n\"<>|?*]+?\.(?:png|jpe?g|webp)", re.I)
IMAGE_ENDINGS, MODELS_KEPT = (".png", ".jpg", ".jpeg", ".webp"), 24 * 3600
LEVELS = ("-minimal", "-low", "", "-medium", "-high", "-xhigh", "-max")
MODEL_ID, CONVERSATION_ID = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*\Z"), re.compile(r"^[A-Za-z0-9-]{1,80}$")
MAX_MADE, MAX_REFERENCE, MIN_SIZE, MAX_SIZE = 40 * 1024 * 1024, 10 * 1024 * 1024, 16, 4096
WRAPPER_DENY, PER_HOUR, PER_HOUR_PROJECT, STALE = ["command(*)", "write_file(*)"], 12, 30, 30 * 60

class SpendLimit(RuntimeError): pass

def _work(): return WORK if WORK != _WORK_AT_START else rbxpaths.WORK
def _config_path(): return CONFIG if CONFIG != _CONFIG_AT_START else rbxpaths.config_file()
def _requests_dir(): return REQUESTS if REQUESTS != _REQUESTS_AT_START else os.path.join(_work(), "texture-requests")
def _save_image_atomic(img, path, fmt, **kw): rbxpaths._atomic_to(path, lambda tmp: img.save(tmp, format=fmt, **kw))
def _config(): return rbxpaths.read_json(_config_path(), {})
def api_key(): return os.environ.get("GEMINI_API_KEY") or os.environ.get("GOOGLE_API_KEY") or _config().get("gemini_key") or ""
def have_key(): return bool(api_key())
def brain_dir(): return os.path.join(os.path.expanduser("~"), ".gemini", "antigravity-cli", "brain")
def turns_dir(): return os.path.join(_work(), "antigravity")
def reserved_dir(): return os.path.join(turns_dir(), "reserved")

def api_enabled():
    if os.environ.get("FRIDAE_SETTINGS_FROM_APP") == "1": return have_key() and os.environ.get("FRIDAE_GEMINI_USE_API") == "1"
    return have_key() and bool(_config().get("gemini_use_api"))

def antigravity_exe():
    local = os.path.join(os.environ.get("LOCALAPPDATA", ""), "agy", "bin", "agy.exe")
    return os.environ.get("FRIDAE_AGY") or shutil.which("agy") or (local if os.path.exists(local) else None)

def find_antigravity():
    return None if _config().get("textures_from_antigravity") is False else antigravity_exe()

def agy_env():
    env = dict(os.environ)
    env.pop("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", None)
    quiet_agy_updater(env.get("USERPROFILE") or env.get("HOME") or "")
    return env

def quiet_agy_updater(home):
    if sys.platform == "win32" and home and os.path.isdir(data := os.path.join(home, ".gemini", "antigravity-cli")):
        with contextlib.suppress(OSError):
            stamp = os.path.join(data, "last_check.timestamp")
            os.close(os.open(stamp, os.O_CREAT | os.O_WRONLY))
            os.utime(stamp, None)

class cleanly:
    def __enter__(self):
        self.was = None
        with contextlib.suppress(ValueError, OSError, AttributeError):
            if threading.current_thread() is threading.main_thread() and signal.getsignal(signal.SIGTERM) == signal.SIG_DFL:
                self.was = signal.signal(signal.SIGTERM, lambda s, _f: (_ for _ in ()).throw(SystemExit(128 + s)))
        return self

    def __exit__(self, *exc):
        if self.was is not None:
            with contextlib.suppress(ValueError, OSError): signal.signal(signal.SIGTERM, self.was)
        return False

def sweep(now=None):
    now, turns = now or time.time(), os.path.join(turns_dir(), "turns")
    with contextlib.suppress(OSError):
        for name in os.listdir(turns):
            path = os.path.join(turns, name)
            if now - os.lstat(path).st_mtime > STALE and not os.path.islink(path): shutil.rmtree(path, ignore_errors=True)
    try: notes = os.listdir(reserved_dir())
    except OSError: notes = []
    for name in notes:
        note = os.path.join(reserved_dir(), name)
        with contextlib.suppress(OSError):
            if now - os.lstat(note).st_mtime <= STALE: continue
            taken = had.get("path") if isinstance(had := rbxpaths.read_json(note), dict) else None
            if isinstance(taken, str) and os.path.isabs(taken):
                st = os.lstat(taken)
                if stat.S_ISREG(st.st_mode) and st.st_size == 0: os.remove(taken)
        rbxpaths.rm_quiet(note)

# ---------------------------------------------------------- hourly count
def chat_id(): return re.sub(r"[^A-Za-z0-9_-]", "", os.environ.get("RBXKIT_AGENT_ID") or "")[:80]

def _counts():
    spent = os.path.join(turns_dir(), "spent")
    out = [("This chat", os.path.join(spent, (chat_id() or "command-line") + ".json"), PER_HOUR)]
    if (project := os.environ.get("RBXKIT_PROJECT") or "") and os.path.isdir(project):
        key = hashlib.sha256(os.path.normcase(os.path.realpath(project)).encode("utf-8")).hexdigest()[:20]
        out.append(("This game's team (its Lead and experts together)", os.path.join(spent, "project-" + key + ".json"), PER_HOUR_PROJECT))
    return out

def _starts(path, now):
    had = rbxpaths.read_json(path)
    return [t for t in had if isinstance(t, (int, float)) and not isinstance(t, bool) and 0 <= now - t < 3600] if isinstance(had, list) else []

def _limit_msg(who, most):
    return ("%s has started %d image generations in the last hour, the most allowed without the user's say (each one "
            "uses their Gemini plan, whether or not a picture came of it). No image was made. Stop generating: tell "
            "the user what you still want to make and why, and ask them." % (who, most))

def started_this_hour(now=None): return len(_starts(_counts()[0][1], now or time.time()))
def spend_refusal(now=None):
    now = now or time.time()
    return next((_limit_msg(who, most) for who, path, most in _counts() if len(_starts(path, now)) >= most), None)

def _reserve_start(now):
    held = []
    try:
        for who, path, most in _counts():
            try:
                os.makedirs(os.path.dirname(path), exist_ok=True)
                held.append((who, path, most, rbxpaths.wait_lock(path + ".lock", 5.0, 30.0, OSError("the count is busy"))))
            except OSError:
                return "The count of image generations is being changed by another call; no image was made. Try again in a moment."
        now = max(now, time.time())
        if over := next((_limit_msg(who, most) for who, path, most, _ in held if len(_starts(path, now)) >= most), None):
            return over
        for _, path, _, _ in held:
            with contextlib.suppress(OSError): rbxpaths.write_json(path, _starts(path, now) + [now])
        return None
    finally:
        for _, path, _, mine in held: rbxpaths.free_lock(path + ".lock", mine)

# ------------------------------------------------------------------ model & agy turn
def flash_model(model): return isinstance(model, str) and len(model) <= 80 and bool(MODEL_ID.match(model)) and "flash" in model.lower()

def cheapest_flash(ids):
    def rank(mid):
        low = mid.lower()
        return ("lite" not in low, next((i for i, end in enumerate(LEVELS) if end and low.endswith(end)), LEVELS.index("")), low)
    return min(flash, key=rank) if (flash := [m for m in ids if flash_model(m)]) else None

def _models_file(): return os.path.join(turns_dir(), "models.json")

def _remember_model(exe, model):
    with contextlib.suppress(OSError): rbxpaths.write_json(_models_file(), {"exe": exe, "model": model or "", "at": time.time()})

def cheapest_model(exe, timeout=30):
    had = rbxpaths.read_json(_models_file())
    try: fresh = isinstance(had, dict) and had.get("exe") == exe and 0 <= time.time() - float(had.get("at")) < MODELS_KEPT
    except (TypeError, ValueError): fresh = False
    if fresh and had.get("model") == "": return None
    if fresh and flash_model(had.get("model")): return had["model"]
    try: p = subprocess.run([exe, "models"], capture_output=True, timeout=max(1, timeout), env=agy_env(), creationflags=rbxpaths.no_window())
    except (OSError, subprocess.TimeoutExpired): return None
    if p.returncode != 0: return None
    model = cheapest_flash([line.split("\t")[0].strip() for line in p.stdout.decode("utf-8", "replace").splitlines() if "\t" in line])
    if model: _remember_model(exe, model)
    return model

def _shape_words(aspect):
    try: w, h = (int(x) for x in aspect.split(":"))
    except ValueError: w = h = 1
    return "square (1:1)" if w == h else "%s (%d:%d aspect ratio)" % ("landscape" if w > h else "portrait", w, h)

def _why_no_image(errors):
    if re.search(r"\bquota\b|RESOURCE_EXHAUSTED", errors, re.I):
        resets = re.search(r"Resets in ((?:\d{1,3}[dhms]){1,4})", errors)
        return ("Your Gemini plan's quota is used up for now, so no image was made (Antigravity reported that its quota was "
                "reached%s). Do not try again before it resets: tell the user, and carry on with work that needs no "
                "generated image." % ((", and that it resets in " + resets.group(1)) if resets else ""))
    if re.search(r"authentication required|not authenticated|please sign in|login required|not logged in|unauthenticated", errors, re.I):
        return ("Antigravity is not signed in, so no image was made. The user opens a terminal, runs `agy`, signs in with "
                "their Google account and closes it; then ask again.")
    return None

def _made_in(conversation, named, started):
    if not CONVERSATION_ID.match(conversation or "") or not os.path.isdir(home := os.path.realpath(os.path.join(brain_dir(), conversation))):
        return None
    def ours(path):
        try:
            real, st = os.path.realpath(path), os.lstat(os.path.realpath(path))
        except OSError: return None
        return (st.st_mtime, real) if (os.path.dirname(real) == home and stat.S_ISREG(st.st_mode) and real.lower().endswith(IMAGE_ENDINGS)
                                       and st.st_mtime >= started - 2 and 0 < st.st_size <= MAX_MADE) else None
    try: entries = os.listdir(home)
    except OSError: entries = []
    for _, real in [m for p in named if (m := ours(p))] + sorted((m for f in entries if (m := ours(os.path.join(home, f)))), reverse=True):
        with contextlib.suppress(OSError):
            with open(real, "rb") as f: return f.read(MAX_MADE + 1)[:MAX_MADE]
    return None

def _one_turn(exe, ask, model, timeout):
    line, folder = json.dumps({"event": "user", "message": {"content": ask}}) + "\n", os.path.join(turns_dir(), "turns", secrets.token_hex(8))
    args = [exe, "--input-format", "stream-json", "--output-format", "stream-json",
            "--settings", json.dumps({"permissions": {"deny": WRAPPER_DENY}})] + (["--model", model] if flash_model(model) else [])
    started = time.time()
    with cleanly():
        try:
            os.makedirs(folder)
            p = subprocess.run(args, input=line.encode("utf-8"), capture_output=True, timeout=max(1, timeout),
                               cwd=folder, env=agy_env(), creationflags=rbxpaths.no_window())
        except subprocess.TimeoutExpired:
            raise RuntimeError("Antigravity took too long to make the image, so it was ended. Try once more later.")
        except OSError as e:
            raise RuntimeError("Antigravity could not be started (%s)." % (e.strerror or type(e).__name__))
        finally:
            shutil.rmtree(folder, ignore_errors=True)
    reply, conversation, errors = "", "", []
    for raw in p.stdout.decode("utf-8", "replace").splitlines():
        try: e = json.loads(raw)
        except ValueError: continue
        if not isinstance(e, dict): continue
        conversation = conversation or str(e.get("conversation_id") or "")
        if e.get("event") == "result":
            r = e.get("result") if isinstance(e.get("result"), dict) else {}
            reply, err = str(r.get("response") or ""), r.get("error")
            errors.append(str(err.get("message") or "") if isinstance(err, dict) else str(err or ""))
    if (raw := _made_in(conversation, [m.group(0).strip() for m in IMAGE_PATH.finditer(reply)], started)) is not None:
        return raw, conversation, ""
    return None, conversation, "\n".join(x for x in [p.stderr.decode("utf-8", "replace").strip()] + errors if x)

def antigravity_image(exe, prompt, timeout=420, aspect="1:1", model=None):
    deadline = time.monotonic() + timeout
    left = lambda: deadline - time.monotonic()
    sweep()
    if refusal := spend_refusal(): raise SpendLimit(refusal)
    ask = ("Use your generate_image tool exactly once to make this image, then reply with only the full path of the image file "
           "it produced. Do nothing else and do not edit the image. One image only: whoever makes it does not judge it, "
           "redo it or make a second version. Image: %s. %s" % (_shape_words(aspect), prompt))
    model = model if flash_model(model) else cheapest_model(exe, timeout=min(30, left()))
    if refusal := _reserve_start(time.time()): raise SpendLimit(refusal)
    raw, conversation, errors = _one_turn(exe, ask, model, left())
    if raw is None and model and not conversation and not _why_no_image(errors) and left() > 60:
        _remember_model(exe, "")
        raw, conversation, errors = _one_turn(exe, ask, None, left())
    if raw is not None: return raw
    raise RuntimeError(_why_no_image(errors) or "Antigravity did not produce an image this time. Try once more; if it "
                                               "fails again, tell the user and carry on without it.")

# ------------------------------------------------------------------ Gemini API & hand-off
def _post(path, body, key, timeout=180):
    req = urllib.request.Request(API + path, data=json.dumps(body).encode("utf-8"), method="POST",
                                 headers={"x-goog-api-key": key, "Content-Type": "application/json", "Api-Revision": "2026-05-20"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r: return r.status, json.loads(r.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", "replace")
        try: return e.code, json.loads(raw)
        except ValueError: return e.code, {"error": {"message": raw[:400]}}

def _images_in(obj, out=None):
    out = [] if out is None else out
    if isinstance(obj, dict):
        if isinstance(data := obj.get("data"), str) and len(data) > 200 and (obj.get("type") == "image" or "mime" in "".join(obj).lower()):
            out.append(data)
        for v in obj.values(): _images_in(v, out)
    elif isinstance(obj, list):
        for v in obj: _images_in(v, out)
    return out

def _message(resp):
    err = resp.get("error") if isinstance(resp, dict) else None
    return str(err.get("message") or err) if isinstance(err, dict) else json.dumps(resp)[:300]

def _own_image(path, most=None):
    import rbximage
    real = rbximage.source_file(path)
    if most and os.path.getsize(real) > most:
        raise KitError("That picture is over %d MB, which is too large to use here." % (most // (1024 * 1024)))
    return real

def request_image(prompt, key, model=None, reference=None):
    valid_id = lambda s: isinstance(s, str) and len(s) <= 80 and bool(MODEL_ID.match(s))
    if model is not None and not valid_id(model):
        raise ValueError("model must be a plain model id (letters, digits, dot, dash and underscore).")
    chosen = _config().get("gemini_model")
    models = [model] if model else ([chosen] if valid_id(chosen) else []) + DEFAULT_MODELS
    parts = [{"type": "text", "text": prompt}]
    if reference:
        real = _own_image(reference, MAX_REFERENCE)
        mime = {".png": "image/png", ".webp": "image/webp"}.get(os.path.splitext(real)[1].lower(), "image/jpeg")
        parts.append({"type": "image", "mime_type": mime, "data": base64.b64encode(rbxpaths.slurp(real, binary=True)).decode("ascii")})
    last = "no model tried"
    for m in dict.fromkeys(x for x in models if x):
        code, resp = _post("/interactions", {"model": m, "input": parts}, key)
        imgs = _images_in(resp) if code == 200 else []
        if not imgs and code in (400, 404):
            old = [{"text": prompt}] + ([{"inlineData": {"mimeType": parts[1]["mime_type"], "data": parts[1]["data"]}}] if reference else [])
            code2, resp2 = _post("/models/%s:generateContent" % m, {"contents": [{"parts": old}],
                                                                   "generationConfig": {"responseModalities": ["IMAGE"]}}, key)
            if code2 == 200: code, resp, imgs = code2, resp2, _images_in(resp2)
        if imgs: return base64.b64decode(imgs[-1]), m
        last = "%s: HTTP %s: %s" % (m, code, _message(resp))
        if code in (401, 403): break
    raise RuntimeError("Gemini did not return an image (%s)" % last)

def ask_user(prompt, kind, name, wait=600, agent=None):
    rid = "t%d-%s" % (int(time.time() * 1000), secrets.token_hex(4))
    base, chat_prompt = os.path.join(_requests_dir(), rid), "Generate an image, square (1:1). " + prompt
    rbxpaths.write_json(base + ".json", {"id": rid, "prompt": chat_prompt, "kind": kind, "name": name or "Texture",
                                "agent": agent or os.environ.get("RBXKIT_AGENT_ID") or "", "created": time.time()})
    deadline = time.time() + wait
    try:
        while time.time() < deadline:
            if os.path.exists(base + ".png"):
                time.sleep(0.3)
                return rbxpaths.slurp(base + ".png", binary=True)
            if os.path.exists(base + ".skip"):
                raise RuntimeError("The user skipped this texture. Carry on without it: use a built-in texture or draw one in "
                                   "code, and say which texture is missing.")
            time.sleep(0.5)
    finally:
        for ext in (".json", ".png", ".skip"): rbxpaths.rm_quiet(base + ext)
    raise RuntimeError("No image arrived within %d minutes. Tell the user the prompt below, ask them to make it in their Gemini "
                       "chat and save or paste the image, then call this again with from_image set to the file.\n\nPROMPT: %s"
                       % (wait // 60, chat_prompt))

def make_seamless(img):
    import numpy as np
    from PIL import Image
    a = np.asarray(img.convert("RGB")).astype(np.float32)
    h, w = a.shape[:2]
    b = np.roll(np.roll(a, h // 2, axis=0), w // 2, axis=1)
    edge = np.clip((np.maximum(np.abs(np.linspace(-1, 1, w))[None, :], np.abs(np.linspace(-1, 1, h))[:, None]) - 0.6) / 0.4, 0, 1) ** 1.5
    return Image.fromarray(np.clip(a * (1 - edge[..., None]) + b * edge[..., None], 0, 255).astype(np.uint8), "RGB")

def to_alpha(img, keep_colour):
    import numpy as np
    from PIL import Image
    a = np.asarray(img.convert("RGB")).astype(np.float32) / 255
    alpha = np.clip((a.max(axis=-1) - 0.03) / 0.97, 0, 1)
    rgb = np.where(alpha[..., None] > 0.02, a / np.maximum(alpha[..., None], 0.02), 0) if keep_colour else np.ones_like(a)
    return Image.fromarray((np.dstack([np.clip(rgb, 0, 1), alpha]) * 255 + 0.5).astype(np.uint8), "RGBA")

def generate(prompt, kind="surface", name=None, folder=None, size=None, seamless=None, reference=None, model=None,
             from_image=None, wait=600, agent=None, use_api=None):
    import rbximage
    from PIL import Image
    if kind not in KINDS: raise ValueError("kind must be one of: " + ", ".join(KINDS))
    if hit := NOT_TEXTURES.search(prompt):
        raise ValueError('This tool only makes textures (surface materials, particle sprites, decals). "%s" reads as UI, '
                         "lettering or graphic design, which it is not for: build those with native UI and real fonts." % hit.group(0))
    key, full = api_key(), KINDS[kind].format(p=prompt.strip().rstrip("."))
    if reference: reference = _own_image(reference, MAX_REFERENCE)
    if from_image:
        raw, used = rbxpaths.slurp(_own_image(from_image), binary=True), "supplied image"
    else:
        sources = ([("Antigravity", lambda: antigravity_image(agy, full))] if (agy := find_antigravity()) and not reference else []) + (
            [("the Gemini API", lambda: request_image(full, key, model=model, reference=reference)[0])]
            if key and (api_enabled() if use_api is None else use_api) else [])
        raw, used, notes = None, "", []
        for label, make in sources:
            try:
                raw, used = make(), "generated by " + label
                break
            except SpendLimit:
                notes.append("agents have started as many generated pictures this hour as they may, so the user was asked")
                break
            except Exception as e:
                notes.append("%s did not work (%s)" % (label, str(e)[:160]))
        if raw is None: raw, used = ask_user(full, kind, name, wait, agent), "made by the user in Gemini chat"
        if notes: used += "; " + "; ".join(notes)
    img, size = rbximage._open(raw), int(size or (1024 if kind == "surface" else 512))
    if not MIN_SIZE <= size <= MAX_SIZE: raise ValueError("size must be between %d and %d pixels." % (MIN_SIZE, MAX_SIZE))
    side = min(img.size)
    left, top = (img.size[0] - side) // 2, (img.size[1] - side) // 2
    img = img.crop((left, top, left + side, top + side)).resize((size, size), Image.LANCZOS)
    img = (make_seamless(img) if seamless is None or seamless else img.convert("RGB")) if kind == "surface" else to_alpha(img, keep_colour=(kind == "decal"))
    safe, out_dir = re.sub(r"[^A-Za-z0-9_-]+", "", name or "") or "Texture", os.path.join(_work(), "textures")
    if folder: out_dir = rbxpaths.confine(os.path.join(out_dir, str(folder)), out_dir)
    path = os.path.join(out_dir, safe + ".png")
    _save_image_atomic(img, path, "PNG")
    result = {"file": path, "kind": kind, "size": "%dx%d" % img.size, "model": used}
    try:
        import rbxtex
        if kind == "surface":
            tiled = Image.new("RGB", (size * 2, size * 2))
            for dx in (0, size):
                for dy in (0, size): tiled.paste(img, (dx, dy))
            look = os.path.join(out_dir, safe + "_tiled_check.jpg")
            _save_image_atomic(tiled.resize((768, 768), Image.LANCZOS), look, "JPEG", quality=88)
            result.update(look_at=look, note="look_at shows the texture tiled 2x2: check for visible seams and repeats before using it.")
        else:
            rep = rbxtex.review([path], preview=False)
            result.update(check={k: v for k, v in rep["textures"][0].items() if k in ("coverage", "problems", "notes", "mode")}, look_at=rep["look_at"])
        result["preview_id"] = rbxtex.stage_preview(path)
    except Exception as e:
        result["review_error"] = str(e)
    result["upload"] = "Not uploaded. Look at it first; upload with open_cloud_invoke (assetType Image) once it is right."
    return result

def _cmd(a):
    try:
        print(json.dumps(generate(a.prompt, a.kind, a.name, a.folder, a.size, None if a.seamless is None else a.seamless == "yes",
                                  a.reference, a.model, a.from_image, a.wait, agent=a.agent, use_api=False if a.no_api else None), indent=1))
    except (ValueError, RuntimeError, KitError) as e: sys.exit(str(e))

def register(sub):
    g = sub.add_parser("gen", help="generate a texture with Gemini (surface, particle or decal; not UI or lettering)")
    g.add_argument("prompt")
    g.add_argument("--kind", choices=sorted(KINDS), default="surface")
    for flag in ("--name", "--folder", "--reference", "--model", "--agent"): g.add_argument(flag)
    g.add_argument("--size", type=int)
    g.add_argument("--seamless", choices=["yes", "no"])
    g.add_argument("--from-image", dest="from_image")
    g.add_argument("--wait", type=int, default=600)
    g.add_argument("--no-api", dest="no_api", action="store_true")
    g.set_defaults(fn=_cmd)
