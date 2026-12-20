"""Bridge the directing agent's decisions and durable local Shorts production."""
import datetime
import json
import os
from pathlib import Path
import re
import shutil
import tempfile

import rbxpaths
from rbxpromo import audio, check, engine, explainer, guides, production, studio_render, takes
from rbxpromo.production import ProductionStore, cache_key


def _store():
    for name in ("RBXKIT_SHORTS", "RBXKIT_SHORTS_ORIGINALS"):
        if os.environ.get(name, "1").strip() == "0":
            raise ValueError("Original Shorts are disabled for this chat.")
    chat = os.environ.get("RBXKIT_AGENT_ID", "")
    project = os.environ.get("RBXKIT_OWNER_PROJECT", os.environ.get("RBXKIT_PROJECT", ""))
    if not chat and os.environ.get("FRIDAE_SETTINGS_FROM_APP"):
        raise ValueError("Missing chat identity.")
    return ProductionStore(Path(rbxpaths.WORK) / "shorts" / "originals", cache_key([project, chat or "local"]))


def _get(store, args):
    try:
        return store.get(args["production_id"], args.get("revision"))
    except KeyError:
        raise ValueError("No matching production and revision in this chat.") from None


def _validate(board):
    explainer.validate_board(board)
    try:
        takes._prepare(board["beats"])
    except ValueError as err:
        raise explainer.Invalid("beats", str(err)) from err


def _voice(args, previous=None):
    settings = dict(previous or {})
    for key in ("voice", "tone", "seed"):
        if args.get(key) is not None:
            settings[key] = args[key]
    if "voice" not in settings:
        chosen = audio.default_voice()
        settings["voice"] = "af_heart" if audio.is_elevenlabs_voice(chosen) else chosen
    v = settings["voice"]
    if not audio.is_local_voice(v):
        raise ValueError("Choose a local Supertonic 3, Caramel-2 or Kokoro voice.")
    if settings.get("tone", "normal") not in takes.recipe.VOICE_TONES or type(settings.get("seed", 697)) is not int:
        raise ValueError("Use a supported local tone and integer seed.")
    return settings


def prepare(args):
    """Reserve a durable identity before handing work off to a render thread."""
    store = _store()
    pid, rev, req = (args.get(k) for k in ("production_id", "revision", "requestId"))
    stage = args.get("stage") or "storyboard"
    if stage not in ("storyboard", "preview", "export"):
        raise ValueError("Choose storyboard, preview or export.")
    board, patch, restore = (args.get(k) for k in ("storyboard", "patch", "restore"))
    if sum(x is not None for x in (board, patch, restore)) > 1:
        raise ValueError("Use one storyboard, patch or restore operation.")
    if not pid and board is None:
        raise ValueError("Start with an explainer/1 storyboard.")
    if stage == "export" and any(x is not None for x in (board, patch, restore)):
        raise ValueError("Export the inspected preview by production_id and revision without editing it.")
    if args.get("review") is not None:
        review = args["review"]
        explainer._object(review, "review", "", "visual audio factual")
        for key, note in review.items():
            explainer._text(note, key, 600)
    previous = _get(store, args) if pid else None
    if previous and (type(rev) is not int or rev < 1):
        raise ValueError("Supply the expected revision.")
    if board is not None:
        fingerprint = cache_key([board, args.get("guide_id"), args.get("voice"), args.get("tone"), args.get("seed")])
        job = store.lookup(req, pid, rev, fingerprint)
    if board is not None and job is None:
        _validate(board)
        voice = _voice(args, previous and previous["voice"])
        guide_id = args.get("guide_id")
        style = guides.get_guide(guide_id) if guide_id else None
        if guide_id and not style:
            raise ValueError("Unknown style guide.")
        options = dict(style=style, voice=voice, renderer=engine.promo_hash(), fingerprint=fingerprint)
        job = (store.revise(pid, rev, req, board, **options) if pid
               else store.create(req, board, **options))
        if job["plan"] != board or job["voice"] != voice or (guide_id and job["style"] != style):
            raise ValueError("Request ID already used for different inputs.")
    elif patch is not None:
        explainer._object(patch, "patch", "", "entities beats claims")
        job = store.patch(pid, rev, req, validate=_validate, **patch)
    elif restore is not None:
        job = store.restore(pid, rev, req, restore)
    elif board is None:
        job = previous
    if stage == "export" and not job["stages"].get("preview", {}).get("metadata", {}).get("check", {}).get("passed"):
        raise ValueError("Make and inspect a passing narrated preview of this revision before export.")
    result = dict(production_id=job["production_id"], revision=job["revision"], stage=stage)
    if args.get("resume") is True:
        result["resume"] = True
    if args.get("review") is not None:
        result["review"] = review
    return result


def inspect(args, on_progress=None):
    store = _store()
    if not args.get("production_id"):
        return {"pending": store.pending(), "productions":store.recent()}
    job = _get(store, args)
    result = {k: job[k] for k in ("production_id", "revision", "parent_revision", "status", "stage", "error", "voice")}
    result["versions"] = store.recent(job["production_id"])
    result["style"] = job["style"]
    result["storyboard"] = job["plan"]
    if job["status"] == "completed":
        key = "original-" + job["production_id"]
        folder = Path(rbxpaths.WORK).resolve() / "promos" / f"{key}-v{job['revision']}"
        if folder.is_dir() and folder.resolve() == folder:
            result.update(video=str(folder / "promo.mp4"), cover=str(folder / "cover.jpg"),
                          caption=str(folder / "caption.txt"))
            if store.get(job["production_id"])["revision"] == job["revision"]:
                result["card_id"] = key
    if args.get("beat_id"):
        result["beat"] = _beat(store, job, args["beat_id"])
    result["artifacts"] = {}
    for name, stage in job["stages"].items():
        files = {f: str(Path(stage["directory"]) / f) for f in stage["files"]}
        result["artifacts"][name] = dict(files=files, **stage["metadata"])
    return result


def cancel(args, on_progress=None):
    store = _store()
    job = _get(store, args)
    store.cancel(job["production_id"], job["revision"])
    return inspect(args)


def _master(path, target=-14.3):
    """Level a joined speech track without time stretching or moving a cue."""
    import wave
    import numpy as np
    rate, pcm = takes._pcm(path)
    dry = np.frombuffer(pcm, dtype="<i2") / 32768.
    # The checker measures at 48 kHz. Limit gain changes using adjacent
    # 10 ms peak blocks, interpolated across their centres without delay.
    block = max(1, rate // 100)
    samples = np.arange(len(dry))
    centres = np.arange(block/2, len(dry)+block/2, block)
    peaks = np.maximum.reduceat(abs(dry), np.arange(0, len(dry), block))
    peaks = np.maximum.reduce([peaks, np.r_[0, peaks[:-1]], np.r_[peaks[1:], 0]])
    ceiling = np.interp(samples, centres, .81 / np.maximum(peaks, 1e-6))
    gain, mix = 1., dry
    for _ in range(4):
        measured = mix if rate == 48000 else np.interp(np.arange(0, len(dry), rate/48000), samples, mix)
        level = check.integrated_loudness(measured)
        if not np.isfinite(level):
            raise takes.VoiceUnavailable("No measurable speech. Repair the local voice.")
        if abs(target - level) < .15 and np.max(abs(mix)) < .82:
            break
        gain *= 10 ** ((target - level) / 20)
        mix = dry * np.minimum(gain, ceiling)
    with wave.open(str(path), "wb") as out:
        out.setparams((1,2,rate,0,"NONE",""))
        out.writeframes(np.rint(mix * 32767).astype("<i2").tobytes())


def _speech(job, folder, cancelled, progress, cache):
    def report(fraction):
        if cancelled():
            raise production.Cancelled("Speech cancelled.")
        if progress:
            progress(.1 + fraction * .3)

    timing = takes.narrate(job["plan"]["beats"], folder, cache, on_progress=report, **job["voice"])
    # Remotion duplicates mono to stereo at unity, adding 3 LU to the mix.
    _master(timing.pop("audio"), target=-17.3)
    words = timing.pop("words")
    rbxpaths.write_json(folder / "words.json", words)
    return timing


def _sheet(folder, count):
    from PIL import Image
    columns = min(count, 4)
    sheet = Image.new("RGB", (columns * 274, ((count+columns-1)//columns)*484), "#17181b")
    for i in range(count):
        with Image.open(folder / f"beat-{i}.jpg") as image:
            image.thumbnail((270, 480))
            sheet.paste(image, (i % columns * 274+2, i // columns * 484 + 2))
    sheet.save(folder / "sheet.jpg", quality=92)


def _expectations(recipe, layout):
    """Require artwork at each cue and movement only during active intervals."""
    d = recipe["scenes"][0]["diagram"]
    cues, windows = [], []
    events = [change for beat in d["beats"] for change in beat["events"]]
    for beat in d["beats"]:
        key = beat["id"]
        cue = beat["cueFrame"]/30
        targets = {e["target"] for e in beat["events"] if e["frame"] <= beat["cueFrame"] and e.get("visible", True)}
        cues.append(dict(id=key, at=cue, beatId=key, artwork=True))
        visible = [row for row in layout if row.get("beatId") == key and row.get("kind") == "diagram"
                   and row["from"] <= cue < row["to"]]
        for row in [r for r in visible if r["id"] in targets] or visible:
            row["cueId"] = key
    for e in d["entities"]:
        kind = e["type"]
        if kind not in ("dial","plot","flow","fold"):
            continue
        bounds = [r for r in layout if r.get("kind") == "diagram" and r.get("id") == e["id"]]
        own = [v for v in events if v["target"] == e["id"]]
        keys = [(v["frame"],v["progress"]) for v in own if "progress" in v]
        if not keys:
            keys = [(d["beats"][-1]["endFrame"]-1,1)]
        if keys[0][0] > 0:
            keys.insert(0,(0,0))
        for beat in d["beats"]:
            start, end = beat["startFrame"], beat["endFrame"]
            cuts = sorted({start,end} | {v["frame"] for v in own if start < v["frame"] < end})
            for a,b in zip(cuts,cuts[1:]):
                if b-a < 10:
                    continue
                state = {k:v for change in own if change["frame"] <= a for k,v in change.items()}
                if not state.get("visible", True):
                    continue
                if kind == "dial":
                    if abs(state.get("speedDegPerSec",0))*(b-a)/30 < 4:
                        continue
                else:
                    moving = any(f <= a < g and abs(u-v)*(b-a)/(g-f) >= .04
                                 for (f,u),(g,v) in zip(keys,keys[1:]))
                    if not moving:
                        continue
                # DOM boxes include camera scale and the compact three-row layout.
                rows = [r for r in bounds if r["from"] < b/30 and r["to"] > a/30]
                box = {}
                if rows:
                    x, y = min(r["x"] for r in rows), min(r["y"] for r in rows)
                    box = dict(x=x, y=y, w=max(r["x"]+r["w"] for r in rows)-x,
                               h=max(r["y"]+r["h"] for r in rows)-y)
                windows.append({"id":e["id"], "beatId":beat["id"], "from":a/30, "to":b/30, **box})
    return cues, windows


def _movie(plan, timing, words_path, mode, folder, cancelled, progress):
    recipe = explainer.compile_recipe(plan, timing, words_path)
    meta = studio_render.render(recipe, folder, mode, cancelled, progress)
    layout = rbxpaths.read_json(folder / "layout.json")
    if mode == "storyboard":
        _sheet(folder, len(plan["beats"]))
        errors = check.check_diagram_layout(layout, recipe)
        meta["check"] = {"passed": not errors, "errors": errors[:10], "review":"unreviewed"}
    else:
        cues, windows = _expectations(recipe, layout)
        result = check.check_diagram(str(folder / "promo.mp4"), layout, recipe, cues=cues, motion_windows=windows,
                                     expected_size=(360,640) if mode == "preview" else (1080,1920),
                                     words=timing["words"])
        for k in ("problems", "errors"):
            result[k] = result[k][:10]
        meta["check"] = result
        (folder / "caption.txt").write_text(recipe["post"]["caption"], encoding="utf-8")
        if mode == "export" and not result["passed"]:
            raise ValueError("Export checks failed: " + json.dumps(result["errors"][:3]))
    return meta


def _card(store, job):
    pid, rev = job["production_id"], job["revision"]
    stage = job["stages"]["export"]
    meta = stage["metadata"]
    card_id = "original-" + pid
    # The app intentionally rejects work/shorts as a media root. Keep plans,
    # takes and immutable revisions there and expose just these three files.
    base = production._directory(Path(rbxpaths.WORK).resolve(), "promos")
    target = base / f"{card_id}-v{rev}"
    if target.resolve() != target:
        raise ValueError("Unexpected redirect in exported media.")
    if not target.exists():
        with tempfile.TemporaryDirectory(dir=base) as tmp:
            staged = Path(tmp) / "media"
            staged.mkdir()
            for name in ("promo.mp4", "cover.jpg", "caption.txt"):
                src = store.artifact(pid, rev, "export", name)
                shutil.copyfile(src, staged / name)
                if production._digest(staged / name) != stage["files"][name]:
                    raise ValueError("Incomplete copy of " + name)
            try:
                os.rename(staged, target)
            except OSError:
                if not target.is_dir():
                    raise
    video, cover = target / "promo.mp4", target / "cover.jpg"
    for path in (video, cover):
        if production._digest(path) != stage["files"][path.name]:
            raise ValueError("Finalized media was changed. Create a new revision.")
    caption = target / "caption.txt"
    if caption.resolve() != caption:
        raise ValueError("Unexpected redirect in caption.")
    guide = job.get("style") or {}
    plan = job.get("plan") or {}
    beats_out = []
    try:
        recipe_path = store.artifact(pid, rev, "export", "promo.json")
        recipe_doc = rbxpaths.read_json(recipe_path) or {}
        d_beats = (recipe_doc.get("scenes") or [{}])[0].get("diagram", {}).get("beats") or []
        plan_by_id = {b.get("id"): b for b in (plan.get("beats") or []) if isinstance(b, dict)}
        for b in d_beats:
            bid = str(b.get("id") or "")
            raw_label = bid.replace("-", " ").replace("_", " ").strip()
            p_beat = plan_by_id.get(bid) or {}
            label = (p_beat.get("display") or raw_label or "Beat").strip()
            if label and label == raw_label:
                label = label[0].upper() + label[1:]
            beats_out.append({"id": bid, "time": round(float(b.get("startFrame", 0)) / 30.0, 2), "label": label[:80]})
    except Exception:
        beats_out = []
    first_say = ((plan.get("beats") or [{}])[0].get("say") or "").strip() if plan.get("beats") else ""
    auto_title = (plan.get("title") or " ".join(first_say.split()[:6]) or "").strip().rstrip(".,;:")
    review_obj = meta.get("review", {}) or {}
    summary = next((str(review_obj.get(k)).strip() for k in ("visual", "audio", "factual") if str(review_obj.get(k) or "").strip()), "")
    versions = [
        {"revision": v["revision"], "created": datetime.datetime.fromtimestamp(v["updated"]).astimezone().isoformat(timespec="seconds")}
        for v in store.recent(pid)
    ]
    card = dict(id=card_id, agent=os.environ.get("RBXKIT_AGENT_ID",""), revision=rev,
                production_id=pid, folder=str(video.parent), video=str(video), cover=str(cover),
                title=auto_title, source="original", beats=beats_out, versions=versions, summary=summary,
                caption_text=caption.read_text(encoding="utf-8"), style="showcase",
                duration=meta["duration"], check=meta["check"], review=review_obj,
                voice_model=job["voice"]["voice"], voice_tone=job["voice"].get("tone", "normal"),
                guide_id=guide.get("id",""), guide_name=guide.get("name",""),
                project=os.environ.get("RBXKIT_OWNER_PROJECT", os.environ.get("RBXKIT_PROJECT","")),
                created=datetime.datetime.fromtimestamp(job["updated"]).astimezone().isoformat(timespec="seconds"))
    folder = Path(rbxpaths.WORK) / "promo-cards"
    folder.mkdir(exist_ok=True, parents=True)
    with store._db(write=True) as db:
        store._head(db, pid, rev)
        dest = folder / (card_id+".json")
        if rbxpaths.read_json(dest) != card:
            rbxpaths.write_json(dest, card, ensure_ascii=False)


def execute(args, on_progress=None):
    store = _store()
    job = _get(store, args)
    pid, rev, plan = job["production_id"], job["revision"], job["plan"]
    stage = args["stage"]
    if job["status"] == "completed":
        _card(store, job)
        return inspect(args)
    if stage == "storyboard" and "preview" in job["stages"]:
        return inspect(args)
    version = engine.promo_hash()
    ready = engine.status()
    missing = set(ready["missing"]) & {"node","browser","renderer"}
    with store.run(pid, rev, resume=args.get("resume", False)) as run:
        if missing:
            raise ValueError("Repair the Shorts engine in Setup. Missing " + ", ".join(sorted(missing)))
        run.outcome = "storyboard"
        draft = run.stage("storyboard", cache_key(["board", plan], engine=version),
                          lambda folder, stop: _movie(plan, explainer.animatic(plan), None, "storyboard", folder, stop, None))
        if stage != "storyboard" and draft["metadata"]["check"]["passed"]:
            speech = [{k:v for k,v in b.items() if k in ("id", "say", "display", "cue", "sound", "pauseAfter")}
                      for b in plan["beats"]]
            cache = store.root / pid / "takes"
            try:
                take = run.stage("speech", cache_key(["master-1", speech, job["voice"], engine.ASR_MODEL, engine.VOICE_MODEL], engine=version),
                                 lambda folder, stop: _speech(job, folder, stop, on_progress, cache))
            except takes.VoiceUnavailable as err:
                run.outcome = "silent_animatic"
                warning = str(err)
                def silent(folder, stop):
                    recipe = explainer.compile_recipe(plan, explainer.animatic(plan))
                    result = studio_render.render(recipe, folder, "preview", stop)
                    return dict(result, warning=warning, review="unreviewed", silent=True,
                                next="Silent animatic only. Repair the local voice in Setup and retry preview.")
                run.stage("silent", cache_key([warning,plan], engine=version), silent)
            else:
                folder = Path(take["directory"])
                timing = dict(take["metadata"], audio=str(folder / "narration.wav"),
                              words=rbxpaths.read_json(folder / "words.json"))
                words_path = folder / "words.json"
                def build(mode):
                    def render(dest, stop):
                        def report(fraction):
                            if on_progress:
                                on_progress(.4 + .58 * fraction)
                        meta = _movie(plan, timing, words_path, mode, dest, stop, report)
                        if mode == "export":
                            meta["review"] = args.get("review", {})
                        return meta
                    deps = take["files"]
                    if plan.get("audio"):
                        tracks=plan["audio"]
                        assets=[cue["path"] for cue in tracks.get("effects",[])]
                        if tracks.get("music"):
                            assets.append(tracks["music"])
                        deps=[deps,[production._digest(Path(asset)) for asset in assets]]
                    key = cache_key([mode, plan, take["metadata"]], dependencies=deps, engine=version)
                    # Never replace the inspected preview while exporting, even on retry.
                    if mode == "preview" and stage == "export" and key != job["stages"]["preview"]["key"]:
                        raise ValueError("The preview changed. Render and inspect a new preview before export.")
                    if mode == "export":
                        key = cache_key([key, args.get("review")])
                    return run.stage(mode, key, render)
                preview = build("preview")
                run.outcome = "preview" if preview["metadata"]["check"]["passed"] else "needs_repair"
                if stage == "export" and run.outcome == "preview":
                    if not 20 <= preview["metadata"]["duration"] <= 45:
                        raise ValueError("Revise narration and pauses for a 20–45 second film.")
                    build("export")
                    run.outcome = "completed"
        elif not draft["metadata"]["check"]["passed"]:
            run.outcome = "needs_repair"
    if run.outcome == "completed":
        _card(store, store.get(pid, rev))
    if on_progress:
        on_progress(1.)
    return inspect(args)


def _beat(store, job, name):
    pid, rev = job["production_id"], job["revision"]
    plan = job["plan"]
    ix = next((i for i,b in enumerate(plan["beats"]) if b["id"] == name), None)
    if ix is None:
        raise ValueError("Unknown beat ID.")
    b = plan["beats"][ix]
    result = dict(id=name, claim=next(c for c in plan["claims"] if c["id"] == b["claim"]))
    stages = job["stages"]
    if "storyboard" in stages:
        result["thumbnail"] = str(store.artifact(pid,rev,"storyboard",f"beat-{ix}.jpg"))
    for mode in ("export", "preview", "storyboard"):
        if mode not in stages:
            continue
        recipe = rbxpaths.read_json(store.artifact(pid,rev,mode,"promo.json"))
        beat = recipe["scenes"][0]["diagram"]["beats"][ix]
        result["timing"] = beat
        boxes = rbxpaths.read_json(store.artifact(pid,rev,mode,"layout.json"))
        at = beat["cueFrame"] / 30
        result["bounds"] = [box for box in boxes if box["from"] <= at < box["to"]]
        if mode != "storyboard":
            result["replay"] = dict(video=str(store.artifact(pid,rev,mode,"promo.mp4")),
                                    start=beat["startFrame"]/30, end=beat["endFrame"]/30)
        break
    return result
