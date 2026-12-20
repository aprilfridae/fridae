"""Render a promo recipe into a finished folder (video, cover, caption, sheet, self-check) and chat card."""
import copy, datetime, hashlib, json, os, re, shutil, subprocess, tempfile

import rbxpaths
from rbxpromo import engine
from rbxpromo.check import check
from rbxpromo.recipe import RecipeError, _resolve, load_recipe, recipe_duration, scene_duration, validate

TRACK_STEP, MAX_PAN, MIN_MOTION = 0.25, 0.3, 0.002
_PREP, _RENDER = 0.1, 0.8

def _slug(text, fallback="promo"):
    return re.sub(r"[^a-z0-9]+", "-", str(text).lower()).strip("-")[:40].strip("-") or fallback

def promo_folder(project_or_chat, title):
    who = re.sub(r'[\\/:*?"<>|\x00-\x1f]+', "_", str(project_or_chat)).strip(" ._") or "general"
    base = os.path.join(rbxpaths.WORK, "promos", who,
                        datetime.datetime.now().strftime("%Y%m%d-%H%M%S") + "-" + _slug(title))
    path, n = base, 2
    while os.path.exists(path):
        path, n = "%s-%d" % (base, n), n + 1
    return path


# ---------------------------------------------------------------- auto-track
def _motion_centres(path, start, end, step=TRACK_STEP):
    import cv2, numpy as np, rbxvideo
    cap = rbxvideo.open_capture(path)
    fps, out, t = cap.get(cv2.CAP_PROP_FPS) or 30, [], 0.0
    try:
        while start + t < end:
            cap.set(cv2.CAP_PROP_POS_FRAMES, int(round((start + t) * fps)))
            ok1, a = cap.read()
            ok2, b = cap.read() if ok1 else (False, None)
            if ok2:
                ok2, b = cap.read()
            if ok1 and ok2:
                a = cv2.cvtColor(cv2.resize(a, (160, 90), interpolation=cv2.INTER_AREA), cv2.COLOR_BGR2GRAY)
                b = cv2.cvtColor(cv2.resize(b, (160, 90), interpolation=cv2.INTER_AREA), cv2.COLOR_BGR2GRAY)
                d = cv2.absdiff(a, b).astype(np.float32) / 255.0
                d[d < 0.08] = 0
                colsum = d.sum(axis=0)
                x = (float((colsum * (np.arange(len(colsum)) + 0.5)).sum() / colsum.sum() / len(colsum))
                     if d.mean() >= MIN_MOTION and colsum.sum() > 0 else None)
                out.append((t, x))
            t += step
    finally:
        cap.release()
    return out

def _smooth(points, x0, speed, step=TRACK_STEP):
    xs, last = [], x0
    for _, x in points:
        last = last if x is None else x
        xs.append(last)
    avg = [sum(xs[max(0, i - 1):i + 2]) / len(xs[max(0, i - 1):i + 2]) for i in range(len(xs))]
    dt, keys, cur = step / speed, [], None
    for i, x in enumerate(avg):
        cur = x if cur is None else cur + max(-MAX_PAN * dt, min(MAX_PAN * dt, x - cur))
        keys.append({"t": round(points[i][0] / speed, 3), "x": round(min(1.0, max(0.0, cur)), 4)})
    return keys

def auto_track(scene):
    speed = float(scene.get("speed", 1))
    pts = _motion_centres(scene["clip"], float(scene["in"]), float(scene["out"]), TRACK_STEP * speed)
    return _smooth(pts, float((scene.get("crop") or {}).get("x", 0.5)), speed, TRACK_STEP * speed) if pts else []


# ---------------------------------------------------------------- preparing the recipe
def _absolute(recipe, base_dir):
    r = copy.deepcopy(recipe)
    for s in r["scenes"]:
        if "clip" in s:
            s["clip"] = _resolve(s["clip"], base_dir)
    audio = r.get("audio") or {}
    for cue in audio.get("effects",[]):
        cue["path"] = _resolve(cue["path"],base_dir)
    for k in ("music", "voice"):
        if audio.get(k):
            audio[k] = _resolve(audio[k], base_dir)
    caps = r.get("captions")
    if caps and isinstance(caps.get("words"), str):
        caps["words"] = _resolve(caps["words"], base_dir)
    return r

def _caption_problems(recipe):
    caps, audio = recipe.get("captions") or {}, recipe.get("audio") or {}
    src = caps.get("source")
    if caps.get("words") or src in (None, "none", "words"):
        return []
    if src == "voice" and not (audio.get("voice") or audio.get("voice_text")):
        return ["Captions come from the voice, but the recipe has no 'voice' file or 'voice_text'."]
    if src == "music" and not audio.get("music"):
        return ["Captions come from the music (lyrics), but the recipe has no 'music' file."]
    return []

def _prepare(recipe, folder, report):
    from rbxpromo import audio as audio_mod
    if recipe.get("audio") is None:
        recipe["audio"] = {}
    audio, caps, words = recipe["audio"], recipe.get("captions"), None
    text = audio.get("voice_text")
    if text and not audio.get("voice"):
        report(0.02)
        wav = os.path.join(folder, "voice.wav")
        v_kw = {}
        vm = audio.get("voice_model") or audio.get("voice_name")
        if vm:
            v_kw["voice"] = vm
        if audio.get("voice_tone"):
            v_kw["tone"] = audio["voice_tone"]
        if audio.get("voice_seed") is not None:
            v_kw["seed"] = int(audio["voice_seed"])
        if audio.get("voice_best_of") is not None:
            v_kw["best_of"] = int(audio["voice_best_of"])
        v = audio_mod.voice(text, wav, **v_kw)
        audio["voice"], words = wav, v["words"]
        if v.get("voice"):
            audio["voice_model"] = v["voice"]
        if v.get("tone"):
            audio["voice_tone"] = v["tone"]
        checked = copy.deepcopy(recipe)
        checked["audio"].pop("voice_text")
        problems = validate(checked, folder, durations={wav: v["duration"]})
        if problems:
            raise RecipeError(problems)
    if caps and caps.get("source") != "none" and not caps.get("words"):
        if caps.get("source") == "voice":
            if words is None:
                words = audio_mod.transcribe(audio["voice"])["words"]
                if text:
                    words = audio_mod.align_to_script(text, words)
            caps["words"] = words
        elif caps.get("source") == "music":
            off = float(audio.get("music_start", 0))
            caps["words"] = [{"text": w["text"], "start": round(w["start"] - off, 3), "end": round(w["end"] - off, 3)}
                             for w in audio_mod.transcribe(audio["music"])["words"] if w["end"] - off > 0]
    report(0.05)
    tracked = [s for s in recipe["scenes"] if "clip" in s and (s.get("crop") or {}).get("track") == "auto" and not s.get("focus")]
    for i, s in enumerate(tracked):
        s["focus"] = auto_track(s)
        report(0.05 + 0.05 * (i + 1) / len(tracked))


# ---------------------------------------------------------------- renderer
def _cover_time(recipe, duration):
    t, at = 0.5, 0.0
    for s in recipe["scenes"]:
        if "title" in s:
            t = at + min(0.5, scene_duration(s) / 2)
            break
        at += scene_duration(s)
    return round(max(0.0, min(t, duration - 0.1)), 3)

def _run_renderer(recipe_path, video, layout, cover, cover_t, report):
    script = os.path.join(engine.engine_dir(), "renderer", "scripts", "render.mjs")
    cmd = engine.node_cmd(script, recipe_path, video, *(["--layout", layout] if layout else []), "--still", str(cover_t), cover)
    with tempfile.TemporaryFile() as err:
        with subprocess.Popen(cmd, env=engine.node_env(), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=err,
                              text=True, encoding="utf-8", errors="replace", creationflags=rbxpaths.no_window()) as proc:
            final = None
            for line in proc.stdout:
                if line.startswith("{"):
                    try:
                        msg = json.loads(line)
                    except ValueError:
                        continue
                    if "progress" in msg:
                        report(_PREP + _RENDER * min(1.0, max(0.0, float(msg["progress"]))))
                    elif "ok" in msg:
                        final = msg
            code = proc.wait()
        err.seek(0)
        tail = err.read().decode("utf-8", "replace")[-800:].strip()
    if not final or not final.get("ok"):
        raise engine.EngineError("The render failed: " + ((final or {}).get("error") or tail or "no result from the renderer (exit code %s)" % code))
    return final

def render_still(recipe_path, out_jpg, seconds):
    engine.require_ready()
    _run_renderer(recipe_path, "-", None, out_jpg, seconds, lambda _x: None)
    return out_jpg

def _sheet(video, out_jpg):
    import cv2, rbxvideo
    with tempfile.TemporaryDirectory() as tmp:
        try:
            res = rbxvideo.frames(video, count=12, out_dir=tmp)
        except SystemExit as e:
            raise RuntimeError("Could not make the contact sheet: %s" % e)
        try:
            rbxvideo.imwrite(out_jpg, rbxvideo.imread(res["look_at"][0]), [cv2.IMWRITE_JPEG_QUALITY, 88])
        except OSError as e:
            raise RuntimeError("Could not write the contact sheet: %s" % e)

def _write_caption(path, text):
    rbxpaths.write_atomic(path, text)

def card_id(folder):
    folder = os.path.abspath(folder)
    name = re.sub(r"[^A-Za-z0-9_-]+", "-", os.path.basename(folder)).strip("-") or "promo"
    return "%s-%s" % (name, hashlib.sha1(folder.encode("utf-8")).hexdigest()[:8])

def render(recipe_path, out_dir=None, on_progress=None):
    last = [0.0]

    def report(x):
        x = min(1.0, x)
        if on_progress and x > last[0]:
            last[0] = x
            on_progress(round(x, 4))

    base, recipe = os.path.dirname(os.path.abspath(recipe_path)), load_recipe(recipe_path)
    if recipe.get("version") == 2:
        raise RecipeError(["Use action explainer for original work. It measures narration and checks the preview before export."])
    problems = _caption_problems(recipe)
    if problems:
        raise RecipeError(problems)
    engine.require_ready()
    first_title = next((s["title"] for s in recipe["scenes"] if "title" in s), recipe.get("style", "promo"))
    agent = os.environ.get("RBXKIT_AGENT_ID", "")
    folder = os.path.abspath(out_dir) if out_dir else promo_folder(recipe.get("project") or agent or "general", first_title)
    existed = os.path.isdir(folder)
    os.makedirs(folder, exist_ok=True)
    try:
        recipe = _absolute(recipe, base)
        p = {n: os.path.join(folder, n) for n in ("promo.json", "render.json", "promo.mp4", "cover.jpg", "caption.txt",
                                                  "sheet.jpg", "layout.json")}
        rbxpaths.write_json(p["promo.json"], recipe, indent=2, ensure_ascii=False)
        recipe = copy.deepcopy(recipe)
        _prepare(recipe, folder, report)
        duration = recipe_duration(recipe)
        effects=(recipe.get("audio") or {}).pop("effects",[])
        rbxpaths.write_json(p["render.json"], recipe, indent=2, ensure_ascii=False)
        done = _run_renderer(p["render.json"], p["promo.mp4"], p["layout.json"], p["cover.jpg"],
                             _cover_time(recipe, duration), report)
        if effects:
            from rbxpromo.soundtrack import mix_effects
            mix_effects(p["promo.mp4"],effects,duration)
    except Exception:
        if not existed:
            shutil.rmtree(folder, ignore_errors=True)
        raise
    report(0.92)
    notes, problems, sheet = [], [], p["sheet.jpg"]
    try:
        _sheet(p["promo.mp4"], sheet)
    except Exception as e:
        rbxpaths.rm_quiet(sheet)
        sheet = None
        notes.append("No contact sheet: %s" % e)
    post = recipe.get("post") or {}
    tags = " ".join("#" + str(t).lstrip("#") for t in post.get("hashtags") or [] if str(t).strip("#"))
    text, caption = str(post.get("caption", "")) + "\n" + tags, p["caption.txt"]
    try:
        _write_caption(caption, text)
    except Exception as e:
        caption = None
        problems.append("The caption file could not be written: %s" % e)
    report(0.95)
    try:
        with open(p["layout.json"], encoding="utf-8") as f:
            result = check(p["promo.mp4"], json.load(f), recipe)
    except Exception as e:
        result = {"passed": False, "problems": ["The check could not run: %s" % e], "notes": []}
    if notes or problems:
        result = dict(result, problems=list(result.get("problems", [])) + problems,
                      notes=list(result.get("notes", [])) + notes, passed=bool(result.get("passed")) and not problems)
    duration, pid = float(done.get("duration", duration)), card_id(folder)
    cards = os.path.join(rbxpaths.WORK, "promo-cards")
    os.makedirs(cards, exist_ok=True)
    audio_info = recipe.get("audio") or {}
    guide_id = str(recipe.get("guide_id") or "").strip()
    guide_name = ""
    if guide_id:
        try:
            from rbxpromo import guides as guides_mod
            # Style guides are explicit-save-only: read the guide's name without auto-mutating it.
            existing_guide = guides_mod.get_guide(guide_id)
            if existing_guide:
                guide_name = existing_guide.get("name") or ""
        except Exception:
            pass
    card = {"id": pid, "agent": agent, "folder": folder, "video": p["promo.mp4"], "cover": p["cover.jpg"],
            "caption_text": text, "style": recipe["style"], "duration": duration, "check": result,
            "voice_model": audio_info.get("voice_model") or audio_info.get("voice_name") or "",
            "voice_tone": audio_info.get("voice_tone") or "",
            "guide_id": guide_id, "guide_name": guide_name,
            "project": recipe.get("project") or "",
            "created": datetime.datetime.now().astimezone().isoformat(timespec="seconds")}
    rbxpaths.write_json(os.path.join(cards, pid + ".json"), card, indent=2, ensure_ascii=False)
    report(1.0)
    return {"folder": folder, "video": p["promo.mp4"], "cover": p["cover.jpg"], "caption": caption,
            "sheet": sheet, "duration": duration, "check": result}
