"""Promo recipe: load and validate promo.json before rendering."""
import json, math, ntpath, os

_FALLBACK_STYLES = ("hype", "cinematic", "meme", "countdown", "update-log", "lyric", "showcase", "pov")

def _style_names():
    try:
        import rbxpaths
        names = sorted(f[:-5] for f in os.listdir(os.path.join(rbxpaths.KIT, "promo", "src", "styles")) if f.endswith(".json"))
    except (ImportError, OSError):
        names = []
    if not names:
        return _FALLBACK_STYLES
    order = [s for s in _FALLBACK_STYLES if s in names]
    return tuple(order + [s for s in names if s not in order])

STYLES = _style_names()
CAPTION_SOURCES = ("voice", "music", "none", "words")
HIGHLIGHTS = ("auto", "numbers", "off")
VOICE_TONES = ("normal", "thinking", "happy", "excited", "serious", "shout")


class RecipeError(Exception):
    def __init__(self, problems):
        self.problems = list(problems)
        super().__init__("; ".join(self.problems))

def _num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)

def _resolve(path, base_dir):
    return path if os.path.isabs(path) or ntpath.isabs(path) else os.path.join(base_dir, path)

def scene_duration(scene):
    return float(scene.get("duration", 0)) if "title" in scene or "diagram" in scene else (float(scene["out"]) - float(scene["in"])) / float(scene.get("speed", 1))

def recipe_duration(recipe):
    return sum(scene_duration(s) for s in recipe.get("scenes", []))

def _tolerant_total(scenes):
    total = 0.0
    for s in scenes:
        try:
            d = scene_duration(s)
            if d > 0:
                total += d
        except (TypeError, ValueError, KeyError, ZeroDivisionError, AttributeError):
            pass
    return total

def _check_scene(i, s, base_dir, problems):
    if not isinstance(s, dict):
        return problems.append("scene %d: must be an object with 'clip' or 'title'." % i)
    if "clip" in s:
        clip = s["clip"]
        if not isinstance(clip, str) or not clip:
            problems.append("scene %d: 'clip' must be a file path." % i)
        elif not os.path.isfile(_resolve(clip, base_dir)):
            problems.append("scene %d: clip file not found: %s" % (i, clip))
        a, b = s.get("in"), s.get("out")
        if not (_num(a) and _num(b)):
            problems.append("scene %d: 'in' and 'out' must be numbers (seconds)." % i)
        elif a < 0 or a >= b:
            problems.append("scene %d: 'in' must be before 'out' (got in=%s, out=%s)." % (i, a, b))
        speed = s.get("speed", 1)
        if not _num(speed) or not 0.25 <= speed <= 4:
            problems.append("scene %d: 'speed' must be between 0.25 and 4." % i)
        crop = s.get("crop")
        if crop is not None:
            if not isinstance(crop, dict):
                problems.append("scene %d: 'crop' must be an object like {\"x\": 0.5, \"track\": \"auto\"}." % i)
            else:
                x = crop.get("x", 0.5)
                if not _num(x) or not 0 <= x <= 1:
                    problems.append("scene %d: crop 'x' must be between 0 and 1." % i)
                if crop.get("track", "none") not in ("auto", "none"):
                    problems.append("scene %d: crop 'track' must be \"auto\" or \"none\"." % i)
    elif "title" in s:
        if not isinstance(s["title"], str) or not s["title"]:
            problems.append("scene %d: 'title' must be text." % i)
        d = s.get("duration")
        if not _num(d) or d <= 0:
            problems.append("scene %d: title scenes need a positive 'duration' in seconds." % i)
        if "style" in s and s["style"] not in STYLES:
            problems.append("scene %d: unknown style '%s'. Allowed: %s." % (i, s["style"], ", ".join(STYLES)))
    else:
        problems.append("scene %d: needs either 'clip' or 'title'." % i)

def _audio_length(path, base_dir, durations):
    if durations is not None:
        return next((durations[k] for k in (path, _resolve(path, base_dir)) if k in durations), None)
    try:
        from rbxpromo.probe import probe_file
        return float(probe_file(_resolve(path, base_dir))["duration"])
    except Exception:
        return None

def validate(recipe, base_dir, durations=None):
    if not isinstance(recipe, dict):
        return ["The recipe must be a JSON object."]
    problems = []
    version = recipe.get("version")
    if type(version) is not int or version not in (1, 2):
        problems.append("'version' must be 1 (clips) or 2 (original diagram).")
    if recipe.get("size") != [1080, 1920]:
        problems.append("'size' must be [1080, 1920] (vertical).")
    if recipe.get("fps") not in (30, 60):
        problems.append("'fps' must be 30 or 60.")
    if recipe.get("style") not in STYLES:
        problems.append("Unknown style '%s'. Allowed styles: %s." % (recipe.get("style"), ", ".join(STYLES)))
    scenes = recipe.get("scenes")
    if not isinstance(scenes, list) or not scenes:
        problems.append("'scenes' must be a non-empty list.")
        scenes = []
    if version == 2:
        from rbxpromo.explainer import validate_scene, Invalid
        if len(scenes) != 1 or recipe.get("fps") != 30 or recipe.get("end_card"):
            problems.append("Version 2 needs one continuous diagram at 30 fps without an end card.")
        elif scenes:
            try:
                validate_scene(scenes[0])
            except Invalid as error:
                problems.append(str(error))
    else:
        for i, s in enumerate(scenes):
            if isinstance(s, dict) and ("diagram" in s or s.get("type") == "diagram"):
                problems.append("Use version 2 for original diagrams.")
            else:
                _check_scene(i, s, base_dir, problems)
    audio = recipe.get("audio") or {}
    if not isinstance(audio, dict):
        problems.append("'audio' must be an object.")
        audio = {}
    vol = audio.get("music_volume", 0.8)
    if not _num(vol) or not 0 <= vol <= 1:
        problems.append("audio 'music_volume' must be between 0 and 1.")
    for key, what in (("clip_volume", "0 mutes the game sound"), ("voice_volume", "1 is the voice as recorded")):
        v = audio.get(key, 1)
        if not _num(v) or not 0 <= v <= 2:
            problems.append("audio '%s' must be a number between 0 and 2 (%s)." % (key, what))
    vt = audio.get("voice_text")
    if vt is not None and (not isinstance(vt, str) or not vt.strip()):
        problems.append("audio 'voice_text' must be non-empty text to speak.")
    if vt is not None and audio.get("voice") is not None:
        problems.append("Set either audio 'voice' (a file) or 'voice_text' (text to speak), not both.")
    vm = audio.get("voice_model") if audio.get("voice_model") is not None else audio.get("voice_name")
    if vm is not None and (not isinstance(vm, str) or not vm.strip()):
        problems.append("audio 'voice_model' must be a non-empty voice name (e.g. caramel-2-female, caramel-2-male, elevenlabs:<voice_id>, af_heart).")
    vtone = audio.get("voice_tone")
    if vtone is not None and vtone not in VOICE_TONES:
        problems.append("audio 'voice_tone' must be one of: %s." % ", ".join(VOICE_TONES))
    vbo = audio.get("voice_best_of")
    if vbo is not None and (isinstance(vbo, bool) or not isinstance(vbo, int) or not 1 <= vbo <= 4):
        problems.append("audio 'voice_best_of' must be an integer between 1 and 4.")
    vseed = audio.get("voice_seed")
    if vseed is not None and (isinstance(vseed, bool) or not isinstance(vseed, int)):
        problems.append("audio 'voice_seed' must be an integer.")
    if recipe.get("project") is not None and not isinstance(recipe["project"], str):
        problems.append("'project' must be text (the folder name for the outputs).")
    if recipe.get("guide_id") is not None and not isinstance(recipe["guide_id"], str):
        problems.append("'guide_id' must be text (a learned style guide id).")
    if recipe.get("learned_lesson") is not None and not isinstance(recipe["learned_lesson"], str):
        problems.append("'learned_lesson' must be text.")
    total = _tolerant_total(scenes)
    effects = audio.get("effects", [])
    if not isinstance(effects, list) or len(effects)>32:
        problems.append("audio.effects must be an array of at most 32 cues.")
    else:
        for cue in effects:
            if not isinstance(cue,dict) or not isinstance(cue.get("path"),str) or not os.path.isfile(_resolve(cue["path"],base_dir)):
                problems.append("Each audio effect needs a local path.")
                continue
            if not _num(cue.get("start")) or not 0 <= cue["start"] < total:
                problems.append("Each effect needs a start time in seconds inside the video.")
            if not _num(cue.get("volume",0.6)) or not 0 <= cue.get("volume",0.6) <= 1:
                problems.append("Effect volume must be between 0 and 1.")
    for key in ("music", "voice"):
        p = audio.get(key)
        if p is None:
            continue
        if not isinstance(p, str) or not os.path.isfile(_resolve(p, base_dir)):
            problems.append("audio %s file not found: %s" % (key, p))
            continue
        length = _audio_length(p, base_dir, durations)
        if key == "voice" and length is not None and total > 0 and length > total + 0.05:
            problems.append("The voice is %.1f s but the video is %.1f s; the voice would be cut off. "
                            "Lengthen the scenes or shorten the voice." % (length, total))
    caps = recipe.get("captions")
    if caps is not None:
        if not isinstance(caps, dict):
            problems.append("'captions' must be an object.")
        else:
            if caps.get("source") not in CAPTION_SOURCES:
                problems.append("captions 'source' must be one of: %s." % ", ".join(CAPTION_SOURCES))
            if caps.get("highlight", "auto") not in HIGHLIGHTS:
                problems.append("captions 'highlight' must be one of: %s." % ", ".join(HIGHLIGHTS))
            if caps.get("source") == "words":
                w = caps.get("words")
                if not isinstance(w, str) or not os.path.isfile(_resolve(w, base_dir)):
                    problems.append("captions words file not found: %s" % w)
    for key, fields in (("end_card", ("title", "cta")), ("post", ("caption",))):
        v = recipe.get(key)
        if v is not None and (not isinstance(v, dict) or not all(isinstance(v.get(f), str) for f in fields)):
            problems.append("'%s' must be an object with text fields: %s." % (key, ", ".join(fields)))
    return problems

def load_recipe(path):
    try:
        with open(path, encoding="utf-8") as f:
            recipe = json.load(f)
    except OSError as e:
        raise RecipeError(["Could not read recipe %s: %s" % (path, e)])
    except ValueError as e:
        raise RecipeError(["Recipe %s is not valid JSON: %s" % (path, e)])
    problems = validate(recipe, os.path.dirname(os.path.abspath(path)))
    if problems:
        raise RecipeError(problems)
    return recipe
