"""Data-only authoring contract. Times are absolute 30 fps frame indices, end exclusive."""
import json
import math
import re

FPS, MAX_FRAMES = 30, 45 * 30


class Invalid(ValueError):
    def __init__(self, field, repair):
        self.field, self.repair = field, repair
        super().__init__(f"{field}: {repair}")


def _require(test, path, repair):
    if not test:
        raise Invalid(path, repair)


def _budget(data):
    try:
        n = len(json.dumps(data, allow_nan=False).encode())
    except (TypeError, ValueError, RecursionError):
        raise Invalid("storyboard", "Use finite JSON values with shallow nesting.") from None
    _require(n <= 1048576, "storyboard", "Reduce to 1 MiB.")


def _object(obj, path, required, optional=""):
    _require(isinstance(obj, dict), path, "Supply an object.")
    for k in required.split():
        _require(k in obj, f"{path}.{k}", "Supply this field.")
    for k in obj:
        _require(k in required.split() + optional.split(), f"{path}.{k}", "Remove unknown field.")


def _number(n, path, low, high, integer=False):
    _require((type(n) is int or (not integer and type(n) is float and math.isfinite(n))) and low <= n <= high,
             path, f"Use {'an integer' if integer else 'a number'} from {low} to {high}.")


def _text(value, path, limit=240):
    _require(isinstance(value, str) and value.strip() and len(value) <= limit
             and not re.search(r"[<>\x00-\x08\x0b-\x1f]|(?:https?|file|data|javascript):", value, re.I),
             path, f"Use plain text of 1 to {limit} characters.")


def _list(items, path, limit, minimum=1):
    _require(isinstance(items, list) and minimum <= len(items) <= limit,
             path, f"Provide {minimum} to {limit} entries.")
    return items


def _index(items, field, limit):
    by_id = {}
    for i, item in enumerate(_list(items, field, limit)):
        key = item.get("id") if isinstance(item, dict) else None
        _require(isinstance(key, str) and re.fullmatch(r"[a-zA-Z][a-zA-Z0-9_-]{0,47}", key)
                 and key not in by_id and key not in ("constructor", "prototype", "toString"),
                 f"{field}[{i}].id", "Give each item a unique short ID starting with a letter.")
        by_id[key] = item
    return by_id


def _ref(value, items, path):
    _require(isinstance(value, str) and value in items, path, "Reference an existing ID.")
    return items[value]


def _colors(obj, *keys):
    for k in keys:
        if k in obj:
            _require(isinstance(obj[k], str) and re.fullmatch("#[0-9a-fA-F]{6}", obj[k]), k, "Use #RRGGBB.")


def _entities(data):
    _colors(data, "accent", "background")
    entities = _index(data["entities"], "entities", 64)
    fields = {
        "dial": ("anchor spokes", "marker"),
        "sampledCopy": ("anchor source hz", "marker"),
        "angle": ("source", ""),
        "fold": ("anchor folds", ""),
        "flow": ("anchor nodes", "unit"),
        "plot": ("anchor values", "axis offset"),
    }
    for key, e in entities.items():
        p = "entities." + key
        kind = e.get("type")
        req, optional = _ref(kind, fields, p + ".type")
        _object(e, p, "id type " + req, "color label " + optional)
        if "marker" in e:
            _require(type(e["marker"]) is bool and (kind == "dial" or not e["marker"]), p, "Mark only a dial.")
        if "anchor" in e:
            _require(e["anchor"] in ("upper", "lower", "center"), p, "Use upper, lower or center.")
        if "label" in e:
            _text(e["label"], p + ".label", 36)
        _colors(e, "color")
        if kind == "dial":
            _number(e["spokes"], p + ".spokes", 3, 32, True)
        elif kind in ("sampledCopy", "angle"):
            src = _ref(e["source"], entities, p + ".source")
            _require(src.get("type") == "dial" or (kind == "angle" and src.get("type") == "sampledCopy"),
                     p, "Reference a dial, or its sampled copy for an angle.")
            if kind == "sampledCopy":
                _number(e["hz"], p + ".hz", 1, FPS, True)
        elif kind == "fold":
            _number(e["folds"], p + ".folds", 1, 24, True)
        elif kind == "plot":
            for v in _list(e["values"], p, 128, 2):
                _number(v, p, -1e9, 1e9)
            if "axis" in e:
                _text(e["axis"], p + ".axis", 18)
            if "offset" in e:
                _number(e["offset"], p + ".offset", 0, 1_000_000, True)
        elif kind == "flow":
            for node in _list(e["nodes"], p, 8, 2):
                _text(node, p + ".nodes", 18)
            if "unit" in e:
                _text(e["unit"], p + ".unit", 18)
    return entities


def _events(beat, entities, resolved):
    p = "beats." + beat["id"] + ".events"
    time = "frame" if resolved else "at"
    for i, event in enumerate(_list(beat["events"], p, 256)):
        where = f"{p}[{i}]"
        _object(event, where, "target " + time, "speedDegPerSec progress visible highlight zoom reading note")
        target = _ref(event["target"], entities, where + ".target")
        _require(len(event) > 2, where, "Specify a change.")
        if resolved:
            _number(event["frame"], where, beat["startFrame"], beat["endFrame"]-1, True)
        else:
            _require(event["at"] in ("start", "cue", "end"), where, "Time the event at start, cue or end.")
        if "speedDegPerSec" in event:
            _require(target["type"] == "dial", where, "Set speed on a dial.")
            _number(event["speedDegPerSec"], where, -1440, 1440)
        if "progress" in event:
            _number(event["progress"], where, 0, 1)
        if "reading" in event or "note" in event:
            _require(target["type"] == "flow", where, "Set reading or note on a flow.")
        if "reading" in event:
            _number(event["reading"], where + ".reading", 0, 1_000_000)
        if "note" in event:
            _text(event["note"], where + ".note", 18)
        if "zoom" in event:
            _number(event["zoom"], where, 0.5, 1.5)
        for key in ("visible", "highlight"):
            if key in event:
                _require(type(event[key]) is bool, where, "Use a boolean.")
    return len(beat["events"])


def validate_board(data):
    _budget(data)
    _object(data, "storyboard", "schema entities beats claims", "title audience hook answer ending accent background audio")
    if "audio" in data:
        from pathlib import Path
        import rbxpaths
        root=(Path(rbxpaths.WORK)/"shorts"/"audio").resolve()
        def generated(value,kind):
            _text(value,"audio",4096)
            path=Path(value)
            _require(path.is_absolute() and path.parent.resolve()==root and not path.is_symlink()
                     and re.fullmatch(kind+r"-[0-9a-f]{32}\.mp3",path.name) and path.is_file(),
                     "audio", "Use the saved "+kind+" file returned by the Shorts tool.")
        tracks=data["audio"]
        _object(tracks, "audio", "", "music effects")
        if "music" in tracks:
            generated(tracks["music"],"music")
        for cue in _list(tracks.get("effects",[]),"audio.effects",32,0):
            _object(cue,"audio.effects","path start","volume")
            generated(cue["path"],"sound_effect")
            _number(cue["start"],"start",0,45)
            _number(cue.get("volume",0.6),"volume",0,1)
    _require(data["schema"] == "explainer/1", "schema", "Use explainer/1.")
    for key in ("title", "audience", "hook", "answer", "ending"):
        if key in data:
            _text(data[key], key)
    entities = _entities(data)
    claims = _index(data["claims"], "claims", 48)
    for key, claim in claims.items():
        p = "claims." + key
        _object(claim, p, "id support", "source date uncertainty statement")
        _text(claim["support"], p + ".support", 800)
        for field in ("date", "uncertainty", "statement"):
            if field in claim:
                _text(claim[field], p + "." + field)
        if "source" in claim:
            source = claim["source"]
            _require(isinstance(source, str) and re.fullmatch(r"https?://[^\s<>]{1,500}", source),
                     p, "Use a source URL. Sources are ledger entries only.")
        else:
            _require(re.search(r"\d", claim["support"]) and re.search(r"[=×÷+*/−-]", claim["support"]),
                     p, "Include a reproducible calculation or cite a source with supporting evidence.")
    count = 0
    for key, beat in _index(data["beats"], "beats", 12).items():
        p = "beats." + key
        _object(beat, p, "id say events claim", "cue display pauseAfter sound question before after")
        _ref(beat["claim"], claims, p + ".claim")
        for field in ("say", "display", "question", "before", "after"):
            if field in beat:
                _text(beat[field], p + "." + field, 400)
        if "pauseAfter" in beat:
            _number(beat["pauseAfter"], p + ".pauseAfter", 0, 3)
        if "sound" in beat:
            _require(beat["sound"] == "shutter", p, "Use shutter or omit sound.")
        if "cue" in beat:
            cue = beat["cue"]
            _object(cue, p + ".cue", "phrase word occurrence")
            _require(cue["phrase"] == key, p, "Anchor to the current phrase ID.")
            _text(cue["word"], p + ".cue.word", 40)
            _number(cue["occurrence"], p, 1, 80, True)
        count += _events(beat, entities, False)
    _require(count <= 256, "beats", "Reduce to 256 events.")


def validate_scene(scene):
    _budget(scene)
    _object(scene, "scene", "type duration diagram")
    _require(scene["type"] == "diagram", "type", "Use diagram.")
    _number(scene["duration"], "duration", 1/FPS, 45)
    diagram = scene["diagram"]
    _object(diagram, "diagram", "entities beats", "background accent")
    entities = _entities(diagram)
    start = count = 0
    for key, b in _index(diagram["beats"], "beats", 12).items():
        _object(b, key, "id startFrame endFrame cueFrame events")
        _number(b["startFrame"], key, start, start, True)
        _number(b["endFrame"], key, start+1, MAX_FRAMES, True)
        _number(b["cueFrame"], key, start, b["endFrame"]-1, True)
        count += _events(b, entities, True)
        start = b["endFrame"]
    _require(count <= 256 and abs(scene["duration"]*FPS - start) < 1e-6,
             "duration", "Match the resolved timeline and limit to 256 events.")


def animatic(data):
    """Rough silent timing only. Never use for narrated exports."""
    validate_board(data)
    now, beats = 0, []
    for b in data["beats"]:
        duration = max(60, len(b["say"].split()) * 11) + round(FPS*b.get("pauseAfter", 0))
        beats.append(dict(id=b["id"], startFrame=now, endFrame=now+duration, cueFrame=now+duration//2))
        now += duration
    if now > MAX_FRAMES:
        for b in beats:
            for field in ("startFrame", "endFrame", "cueFrame"):
                b[field] = round(b[field] * MAX_FRAMES / now)
    return dict(beats=beats, words=[], audio=None, warnings=["Silent animatic. Timing is provisional."])


def compile_recipe(data, timing, words_path=None):
    validate_board(data)
    diagram = {k: data[k] for k in ("entities", "accent", "background") if k in data}
    diagram["beats"] = []
    _require(len(timing["beats"]) == len(data["beats"]), "beats", "Measure each phrase.")
    for b, t in zip(data["beats"], timing["beats"]):
        _require(t["id"] == b["id"], b["id"], "Restore phrase order.")
        events = []
        for change in b["events"]:
            e = change.copy()
            frame = {"start": t["startFrame"], "cue": t["cueFrame"], "end": t["endFrame"]-1}[e.pop("at")]
            if "speedDegPerSec" in e:
                rates = [x["hz"] for x in data["entities"] if x.get("source") == e["target"] and "hz" in x]
                if rates:
                    frames = [f for f in range(t["startFrame"], t["endFrame"])
                              if all((f*hz) % FPS < hz for hz in rates)]
                    _require(frames, b["id"], "Lengthen the beat to reach a shared exposure.")
                    frame = min(frames, key=lambda f: abs(f-frame))
            events.append(dict(e, frame=frame))
        diagram["beats"].append(dict(id=b["id"], startFrame=t["startFrame"], endFrame=t["endFrame"],
                                     cueFrame=t["cueFrame"], events=sorted(events, key=lambda e: e["frame"])))
    scene = dict(type="diagram", duration=timing["beats"][-1]["endFrame"]/FPS, diagram=diagram)
    validate_scene(scene)
    audio, captions = {}, {"source": "none"}
    if timing.get("audio"):
        _require(words_path and timing.get("words"), "words", "Supply measured caption timings.")
        audio.update(data.get("audio",{}))
        audio["voice"] = str(timing["audio"])
        captions = dict(source="words", words=str(words_path), highlight="off")
    return dict(version=2, size=[1080, 1920], fps=FPS, style="showcase", scenes=[scene],
                audio=audio, captions=captions, post=dict(caption=data.get("title", "Original explainer")))
