"""Self-check of a rendered promo: platform safe zones, hook, BS.1770-4 loudness, and WCAG text contrast."""
import json, math, os, re, subprocess

import rbxpaths
from rbxpromo import engine
from rbxpromo.recipe import recipe_duration, scene_duration

SAFE_ZONES = {
    "tiktok": [(0, 0, 1, 0.09), (0.86, 0.35, 1, 0.86), (0, 0.80, 1, 1)],
    "reels": [(0, 0, 1, 0.08), (0.86, 0.45, 1, 0.88), (0, 0.82, 1, 1)],
    "shorts": [(0, 0, 1, 0.08), (0.86, 0.40, 1, 0.88), (0, 0.83, 1, 1)],
}
ZONE_NAMES = ("top bar", "right rail", "bottom caption area")
OVERLAP_LIMIT = 0.02
HOOK_SECONDS = 1.0
SHORTS_MAX = 60.0
LOUDNESS_RANGE = (-16.0, -12.0)
MIN_CONTRAST = 3.0
MAX_CONTRAST_BOXES = 24
FRAME = (1080, 1920)
MAX_AUDIO_SECONDS = 300
_PLATFORM_LABEL = {"tiktok": "TikTok", "reels": "Reels", "shorts": "Shorts"}
_KIND_LABEL = {"caption": "caption", "title": "title", "end": "end card text"}
_SHELF = ([1.53512485958697, -2.69169618940638, 1.19839281085285], [1.0, -1.69065929318241, 0.73248077421585])
_HIPASS = ([1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621])
_RATE, _IR_LEN, _IR = 48000, 1 << 14, None

def _t(x):
    return "%.1f s" % x


# ---------------------------------------------------------------- safe zones & hook
def _overlap_share(box, zone):
    x0, y0, x1, y1 = zone[0] * FRAME[0], zone[1] * FRAME[1], zone[2] * FRAME[0], zone[3] * FRAME[1]
    w = min(box["x"] + box["w"], x1) - max(box["x"], x0)
    h = min(box["y"] + box["h"], y1) - max(box["y"], y0)
    area = box["w"] * box["h"]
    return (w * h / area) if w > 0 and h > 0 and area > 0 else 0.0

def _safe_zone_problems(layout):
    hits = {}
    for box in sorted(layout, key=lambda b: b["from"]):
        for platform, zones in SAFE_ZONES.items():
            for name, zone in zip(ZONE_NAMES, zones):
                if _overlap_share(box, zone) > OVERLAP_LIMIT:
                    hits.setdefault((platform, name, box["kind"]), []).append(box["from"])
    return ["%s at %s%s sits in the %s %s, where the app's buttons cover it." % (
        _KIND_LABEL.get(kind, kind), _t(times[0]),
        " (and %d more times)" % (len(times) - 1) if len(times) > 1 else "",
        _PLATFORM_LABEL[platform], name)
        for (platform, name, kind), times in sorted(hits.items(), key=lambda kv: kv[1][0])]

def _hook_problems(layout, recipe):
    cuts, at = [], 0.0
    for s in recipe.get("scenes", []):
        at += scene_duration(s)
        cuts.append(at)
    starts = [b["from"] for b in layout if b["kind"] in ("title", "caption")]
    first = min(cuts[:-1] + starts) if cuts[:-1] + starts else None
    if first is not None and first <= HOOK_SECONDS + 1e-6:
        return []
    when = "the first one comes at %s" % _t(first) if first is not None else "there is none at all"
    return ["No hook: nothing cuts, shows a title or starts a caption within the first %.0f s (%s)." % (HOOK_SECONDS, when)]


# ---------------------------------------------------------------- loudness
def _impulse_response(n):
    import numpy as np
    x = np.zeros(n)
    x[0] = 1.0
    for b, a in (_SHELF, _HIPASS):
        y = np.zeros(n)
        for i in range(n):
            acc = b[0] * x[i] + (b[1] * x[i - 1] if i > 0 else 0) + (b[2] * x[i - 2] if i > 1 else 0)
            y[i] = acc - (a[1] * y[i - 1] if i > 0 else 0) - (a[2] * y[i - 2] if i > 1 else 0)
        x = y
    return x

def _k_weight(x):
    import numpy as np
    global _IR
    if _IR is None:
        _IR = _impulse_response(_IR_LEN)
    n_fft = 1 << 18
    step, h, out = n_fft - _IR_LEN, np.fft.rfft(_IR, n_fft), np.zeros(len(x) + _IR_LEN)
    for i in range(0, len(x), step):
        seg = x[i:i + step]
        out[i:i + len(seg) + _IR_LEN - 1] += np.fft.irfft(np.fft.rfft(seg, n_fft) * h, n_fft)[:len(seg) + _IR_LEN - 1]
    return out[:len(x)]

def integrated_loudness(samples, rate=_RATE):
    import numpy as np
    if rate != _RATE:
        raise ValueError("loudness is only implemented for %d Hz" % _RATE)
    block, hop = int(0.4 * rate), int(0.1 * rate)
    x = np.asarray(samples, dtype=np.float64)
    if x.ndim == 1:
        x = x[:, None]
    if len(x) < block:
        x = np.vstack([x, np.zeros((block - len(x), x.shape[1]))])
    power = sum(_k_weight(np.ascontiguousarray(x[:, c])) ** 2 for c in range(x.shape[1]))
    csum = np.concatenate([[0.0], np.cumsum(power)])
    starts = np.arange(0, len(power) - block + 1, hop)
    z = (csum[starts + block] - csum[starts]) / block
    with np.errstate(divide="ignore"):
        lk = -0.691 + 10 * np.log10(z)
    z = z[lk > -70.0]
    if not len(z):
        return float("-inf")
    rel = -0.691 + 10 * np.log10(z.mean()) - 10.0
    z = z[-0.691 + 10 * np.log10(z) > rel]
    return float(-0.691 + 10 * np.log10(z.mean())) if len(z) else float("-inf")

def _decode_audio(video, *, strict=False):
    import numpy as np
    flags = ["-xerror", "-threads", "1"] if strict else []
    limit = _DIAGRAM_MAX + 1 if strict else MAX_AUDIO_SECONDS
    r = subprocess.run([engine.ffmpeg(), "-nostdin", "-v", "error", *flags, "-i", video, "-vn", "-t", str(limit),
                        "-ar", str(_RATE), "-c:a", "pcm_s24le", "-f", "wav", "-"],
                       env=engine.tool_env(), stdin=subprocess.DEVNULL, capture_output=True, timeout=600,
                       creationflags=rbxpaths.no_window())
    err = r.stderr.decode("utf-8", "replace").strip()
    if r.returncode != 0 or (strict and err):
        if "does not contain any stream" in err or "Output file #0 does not contain" in err:
            return None
        raise RuntimeError("ffmpeg could not decode the audio of %s: %s" % (video, err[-300:]))
    data = r.stdout
    if data[:4] != b"RIFF":
        raise RuntimeError("ffmpeg did not return a WAV stream for " + video)
    channels, pos = None, 12
    while pos + 8 <= len(data):
        cid, size = data[pos:pos + 4], int.from_bytes(data[pos + 4:pos + 8], "little")
        if cid == b"fmt ":
            channels = int.from_bytes(data[pos + 10:pos + 12], "little")
        elif cid == b"data":
            if not channels:
                break
            n = (len(data) - pos - 8) // 3 // channels * channels
            b = np.frombuffer(data, dtype=np.uint8, count=n * 3, offset=pos + 8).reshape(-1, 3).astype(np.int32)
            x = b[:, 0] | (b[:, 1] << 8) | (b[:, 2] << 16)
            return (np.where(x >= 1 << 23, x - (1 << 24), x) / float(1 << 23)).reshape(-1, channels)
        pos += 8 + size + (size & 1)
    raise RuntimeError("could not find the audio data in the WAV ffmpeg returned for " + video)

def measure_loudness(video):
    samples = _decode_audio(video)
    return None if samples is None or not len(samples) else integrated_loudness(samples)

def _loudness_result(video):
    lufs = measure_loudness(video)
    if lufs is None:
        return [], ["The video has no audio track, so loudness was not checked."]
    lo, hi = LOUDNESS_RANGE
    if lufs == float("-inf"):
        return [], ["The audio is silent (below -70 LUFS), so loudness was not checked."]
    if lo <= lufs <= hi:
        return [], []
    return ["%s: %.1f LUFS, aim for %d to %d" % ("Too quiet" if lufs < lo else "Too loud", lufs, lo, hi)], []


# ---------------------------------------------------------------- contrast
def _hex(c):
    m = re.fullmatch(r"#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})", str(c or "").strip())
    if not m:
        return None
    h = m.group(1)
    h = "".join(ch * 2 for ch in h) if len(h) == 3 else h
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))

def _lin(v):
    v = v / 255.0
    return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4

def _luminance(rgb):
    return 0.2126 * _lin(rgb[0]) + 0.7152 * _lin(rgb[1]) + 0.0722 * _lin(rgb[2])

def contrast_ratio(a, b):
    la, lb = (a if isinstance(a, float) else _luminance(a)), (b if isinstance(b, float) else _luminance(b))
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)

def _src_dir():
    installed = os.path.join(engine.engine_dir(), "renderer", "src")
    return installed if os.path.isdir(installed) else os.path.join(rbxpaths.KIT, "promo", "src")

def _style_json(name):
    with open(os.path.join(_src_dir(), "styles", "%s.json" % name), encoding="utf-8") as f:
        return json.load(f)

def _caption_presets():
    with open(os.path.join(_src_dir(), "captions", "presets.ts"), encoding="utf-8") as f:
        src = f.read()
    out = {}
    for block in src.split("preset({")[1:]:
        block = block.split("}),")[0]
        name, colour = re.search(r"\bname:\s*'([\w-]+)'", block), re.search(r"\bcolor:\s*'(#[0-9A-Fa-f]{3,6})'", block)
        if name and colour:
            stroke, sc = re.search(r"\bstroke:\s*([\d.]+)", block), re.search(r"\bstrokeColor:\s*'(#[0-9A-Fa-f]{3,6})'", block)
            out[name.group(1)] = {"color": colour.group(1), "stroke": float(stroke.group(1)) if stroke else 0.0,
                                  "strokeColor": sc.group(1) if sc else None}
    if not out:
        raise ValueError("no caption presets found in presets.ts")
    return out

def _scene_style(recipe, t):
    at = 0.0
    for s in recipe.get("scenes", []):
        at += scene_duration(s)
        if t < at:
            return s.get("style") or recipe["style"]
    return recipe["style"]

def _text_looks(layout, recipe, notes):
    style_cache, presets = {}, None
    style = lambda name: style_cache[name] if name in style_cache else style_cache.setdefault(name, _style_json(name))
    end_boxes = sorted((b for b in layout if b["kind"] == "end"), key=lambda b: (b["from"], b["y"]))
    ec = recipe.get("end_card") or {}
    end_kinds, out = [k for k in ("title", "cta") if ec.get(k)], []
    for b in layout:
        mid = (b["from"] + b["to"]) / 2
        if b["kind"] == "caption":
            if presets is None:
                presets = _caption_presets()
            name = (recipe.get("captions") or {}).get("style") or style(recipe["style"])["captions"]
            p = presets.get(name)
            if p:
                out.append((b, _hex(p["color"]), _hex(p["strokeColor"]) if p["stroke"] > 0 else None))
            elif not any("preset '%s' not found" % name in n for n in notes):
                notes.append("Contrast not checked for captions (first at %s): style preset '%s' not found." % (_t(b["from"]), name))
        elif b["kind"] == "title":
            t = style(_scene_style(recipe, mid))["title"]
            out.append((b, _hex(t["color"]), _hex(t["strokeColor"]) if t.get("stroke", 0) > 0 else None))
        elif b["kind"] == "end":
            st = style(recipe["style"])
            i = end_boxes.index(b)
            if (end_kinds[i] if i < len(end_kinds) else "title") == "cta":
                out.append((b, _hex(st["end"]["ctaColor"]), None))
            else:
                t = st["title"]
                out.append((b, _hex(t["color"]), _hex(t["strokeColor"]) if t.get("stroke", 0) > 0 else None))
    return [o for o in out if o[1]]

def _box_luminance(cap, box, t):
    import cv2, numpy as np
    cap.set(cv2.CAP_PROP_POS_MSEC, t * 1000.0)
    ok, img = cap.read()
    if not ok:
        return None
    h, w = img.shape[:2]
    sx, sy = w / FRAME[0], h / FRAME[1]
    x0, x1 = int(max(0, box["x"] * sx)), int(min(w, (box["x"] + box["w"]) * sx))
    y0, y1 = int(max(0, box["y"] * sy)), int(min(h, (box["y"] + box["h"]) * sy))
    if x1 <= x0 or y1 <= y0:
        return None
    px = img[y0:y1, x0:x1].reshape(-1, 3)[:, ::-1].astype(np.float64) / 255.0
    lin = np.where(px <= 0.03928, px / 12.92, ((px + 0.055) / 1.055) ** 2.4)
    return float(np.median(lin @ np.array([0.2126, 0.7152, 0.0722])))

def _contrast_problems(video, layout, recipe):
    notes = []
    try:
        looks = _text_looks(layout, recipe, notes)
    except (OSError, ValueError, KeyError) as e:
        return [], ["Text contrast was not checked: could not read the style files (%s)." % e]
    if not looks:
        return [], notes
    if len(looks) > MAX_CONTRAST_BOXES:
        looks = [looks[int(i * len(looks) / MAX_CONTRAST_BOXES)] for i in range(MAX_CONTRAST_BOXES)]
    import rbxvideo
    try:
        cap = rbxvideo.open_capture(video)
    except ValueError as e:
        raise RuntimeError("could not check contrast: %s" % e)
    problems, unread = [], []
    try:
        for box, colour, outline in looks:
            t = (box["from"] + box["to"]) / 2
            lum = _box_luminance(cap, box, t)
            if lum is None:
                unread.append(t)
                continue
            ratio = contrast_ratio(colour, lum)
            if outline:
                ratio = max(ratio, contrast_ratio(colour, outline))
            if ratio < MIN_CONTRAST:
                problems.append("The %s at %s is hard to read: contrast %.1f:1 against the picture behind it (needs %.0f:1)."
                                % (_KIND_LABEL.get(box["kind"], box["kind"]), _t(t), ratio, MIN_CONTRAST))
    finally:
        cap.release()
    if unread:
        notes.append("Contrast not checked for %d text box%s (first at %s): no readable picture there."
                     % (len(unread), "" if len(unread) == 1 else "es", _t(unread[0])))
    return problems, notes


# ---------------------------------------------------------------- the check
def check(video, layout, recipe):
    if any(isinstance(s, dict) and "diagram" in s for s in recipe.get("scenes", [])):
        return check_diagram(video, layout, recipe)
    problems = _safe_zone_problems(layout) + _hook_problems(layout, recipe)
    notes = []
    if recipe_duration(recipe) > SHORTS_MAX:
        notes.append("The video is %.0f s; YouTube Shorts only takes up to %.0f s." % (recipe_duration(recipe), SHORTS_MAX))
    if video is not None:
        if not os.path.isfile(video):
            raise FileNotFoundError("the video to check does not exist: " + str(video))
        for p, n in (_loudness_result(video), _contrast_problems(video, layout, recipe)):
            problems += p
            notes += n
    return {"passed": not problems, "problems": problems, "notes": notes}


# ---------------------------------------------------------------- original diagrams
_DIAGRAM_MAX = 45
_SAMPLE_W, _SAMPLE_H = 108, 192
_RECT = ("x", "y", "w", "h")


def _error(code, field, message, repair, source=None):
    error = {"code": code, "field": field, "message": message, "repair": repair}
    if isinstance(source, dict) and isinstance(source.get("beatId"), str):
        error["beatId"] = source["beatId"]
    return error


def _number(x):
    return type(x) is int or (type(x) is float and math.isfinite(x))


def _rect_ok(b):
    return (all(_number(b.get(k)) for k in _RECT) and b["w"] > 0 and b["h"] > 0
            and 0 <= b["x"] <= FRAME[0] - b["w"] and 0 <= b["y"] <= FRAME[1] - b["h"])


def _interval_ok(b, duration):
    # The renderer rounds layout.json timestamps to milliseconds.
    return (isinstance(b, dict) and _number(b.get("from")) and _number(b.get("to"))
            and 0 <= b["from"] < b["to"] <= duration + .0005)


def _diagram_timing(recipe):
    if not isinstance(recipe, dict):
        return None
    scenes = recipe.get("scenes")
    if recipe.get("version") != 2 or not isinstance(scenes, list) or len(scenes) != 1:
        return None
    scene = scenes[0]
    if not isinstance(scene, dict) or not isinstance(scene.get("diagram"), dict):
        return None
    d, fps = scene.get("duration"), recipe.get("fps")
    if fps != 30 or not _number(d) or not 0 < d <= _DIAGRAM_MAX:
        return None
    frames = math.floor(d * fps + .5)
    return (scene["diagram"], frames, fps) if frames else None


def _layout_errors(layout, duration):
    if not isinstance(layout, list):
        return [_error("layout", "layout", "Missing or invalid diagram layout.", "Export a list of measured boxes.")], []
    errors, boxes = [], []
    for i, b in enumerate(layout):
        field = f"layout[{i}]"
        if not _interval_ok(b, duration) or not isinstance(b.get("kind"), str) or not b["kind"].strip():
            errors.append(_error("layout", field, f"Invalid timing or kind at {field}.", "Check kind and from/to seconds."))
            continue
        name = b.get("id") or field
        if not _rect_ok(b):
            errors.append(_error("bounds", field, f"{name} has invalid or off-screen bounds at {_t(b['from'])}.",
                                 "Keep the complete measured box inside 1080 × 1920.", b))
            continue
        unsafe = [f"{_PLATFORM_LABEL[p]} {area}" for p, zones in SAFE_ZONES.items()
                  for area, zone in zip(ZONE_NAMES, zones) if _overlap_share(b, zone) > OVERLAP_LIMIT]
        if unsafe:
            errors.append(_error("unsafe", field, f"{name} at {_t(b['from'])} enters {', '.join(unsafe)}.",
                                 "Move the box clear of platform overlays.", b))
        boxes.append((field, b))

    # Compare text with simultaneously visible text only. Artwork may contain labels.
    active = []
    for field, b in sorted(boxes, key=lambda row: row[1]["from"]):
        if b["kind"] not in ("label", "caption", "title", "end"):
            continue
        active = [(f, a) for f, a in active if a["to"] > b["from"]]
        for f, a in active:
            if (a["x"] < b["x"] + b["w"] and b["x"] < a["x"] + a["w"]
                    and a["y"] < b["y"] + b["h"] and b["y"] < a["y"] + a["h"]):
                errors.append(_error("overlap", field,
                                     f"{a.get('id', f)} and {b.get('id', field)} overlap at {_t(b['from'])}.",
                                     "Separate the labels in space or time.", b))
                break
        active.append((field, b))
    return errors, boxes


def check_diagram_layout(layout, recipe, *, cues=None, motion_windows=None):
    """Preflight for a single v2 diagram. Times are half-open intervals in movie seconds.

    layout.json is a list of {kind, id?, from, to, x, y, w, h, cueId?}. Use unclipped,
    transformed 1080x1920 bounds even for drafts. Use kind 'label' for diagram text.
    diagram.cues is a list of {id, at} requiring a caption or a matching cueId at 'at'.
    diagram.motionWindows is a list of {from, to, id?, x?, y?, w?, h?}. Each window
    promises visible change somewhere in the given rectangle (default entire frame).
    Omit intentional holds. Split windows at holds and into independently testable moves.
    Keyword arguments override diagram fields for compilers with a separate timing
    manifest. Include beatId on boxes, cues or windows to identify a beat in errors.
    """
    return _preflight(layout, recipe, cues, motion_windows)[0]


def _covers(box, cue):
    target = box.get("cueId")
    if cue.get("artwork"):
        return target == cue["id"] and box["from"] <= cue["at"] < box["to"]
    if target != cue["id"] and not (target is None and box["kind"] == "caption"):
        return False
    # Compare in the renderer's millisecond precision when it rounded the box.
    at = cue["at"]
    if box["from"] == round(box["from"], 3) and box["to"] == round(box["to"], 3):
        at = math.floor(at * 1000 + .5) / 1000
    return box["from"] <= at < box["to"]


def _frame_at_or_after(seconds, fps):
    # Restore exact frame boundaries after the renderer's millisecond rounding.
    nearest = round(seconds * fps)
    if round(nearest / fps, 3) == seconds:
        return nearest
    return math.ceil(seconds * fps - 1e-8)


def _preflight(layout, recipe, cues, windows):
    timing = _diagram_timing(recipe)
    if not timing:
        return [_error("recipe", "scenes", "Invalid diagram timeline.",
                       "Use one v2 diagram at 30 fps with a positive duration up to 45 seconds.")], None
    diagram, frames, fps = timing
    duration = frames / fps
    errors, boxes = _layout_errors(layout, duration)
    captions = recipe.get("captions") or {}
    if not isinstance(captions, dict):
        errors.append(_error("recipe", "captions", "Invalid captions.", "Supply a captions object."))
    elif (captions.get("source") in ("words", "voice", "music")
          and not any(b["kind"] == "caption" for _, b in boxes)):
        errors.append(_error("cue_coverage", "captions", "Expected captions are missing.",
                             "Export measured caption boxes for the timed words."))
    if cues is None:
        cues = diagram.get("cues", [])
    if not isinstance(cues, list):
        errors.append(_error("cue", "diagram.cues", "Invalid cues.", "Supply a list of {id, at} cues."))
    else:
        seen, previous = set(), 0
        for i, cue in enumerate(cues):
            field = f"diagram.cues[{i}]"
            if (not isinstance(cue, dict) or not isinstance(cue.get("id"), str) or not cue["id"].strip()
                    or cue["id"] in seen or not _number(cue.get("at")) or not previous <= cue["at"] < duration):
                errors.append(_error("cue", field, f"Invalid cue at {field}.",
                                     "Supply unique IDs in time order inside the film.", cue))
                continue
            seen.add(cue["id"])
            previous = cue["at"]
            if not any(_covers(b, cue) for _, b in boxes):
                errors.append(_error("cue_coverage", field, f"Cue {cue['id']} at {_t(cue['at'])} is uncovered.",
                                     "Align a caption or a box with this cueId to the cue.", cue))
    if windows is None:
        windows = diagram.get("motionWindows", [])
    valid_windows = []
    if not isinstance(windows, list):
        errors.append(_error("motion", "diagram.motionWindows", "Invalid motion windows.", "Supply a list of windows."))
    else:
        for i, w in enumerate(windows):
            field = f"diagram.motionWindows[{i}]"
            if _interval_ok(w, duration) and (not any(k in w for k in _RECT) or _rect_ok(w)):
                start, stop = (_frame_at_or_after(w[k], fps) for k in ("from", "to"))
                if min(stop, frames) - start >= 2:
                    valid_windows.append((field, w, start, min(stop, frames)))
                    continue
            errors.append(_error("motion", field, f"Invalid motion window at {field}.",
                                 "Include at least two frames and either all four rectangle fields or none.", w))
    return errors, (frames, fps, cues, valid_windows)


def _diagram_frames(video, frames):
    import numpy as np
    # Remotion's FFmpeg has the rawvideo encoder but only an image2pipe muxer.
    # Preserve frame count (no duplication) and bound output even for a bogus file.
    cmd = [engine.ffmpeg(), "-nostdin", "-v", "error", "-xerror", "-threads", "1", "-i", video,
           "-map", "0:v:0", "-an", "-vf", f"scale={_SAMPLE_W}:{_SAMPLE_H}:flags=area",
           "-fps_mode", "passthrough", "-frames:v", str(frames + 1), "-pix_fmt", "gray",
           "-threads", "1", "-c:v", "rawvideo", "-f", "image2pipe", "-"]
    r = subprocess.run(cmd, env=engine.tool_env(), stdin=subprocess.DEVNULL, capture_output=True,
                       timeout=120, creationflags=rbxpaths.no_window())
    if r.returncode or r.stderr or not r.stdout or len(r.stdout) % (_SAMPLE_W * _SAMPLE_H):
        raise ValueError(r.stderr.decode("utf-8", "replace").strip()[-300:] or "incomplete video frames")
    return np.frombuffer(r.stdout, dtype=np.uint8).reshape(-1, _SAMPLE_H, _SAMPLE_W)


def _picture_errors(pictures, frames, fps, windows):
    import numpy as np
    errors = []
    if len(pictures) != frames:
        errors.append(_error("duration", "video", f"Expected {frames} frames, decoded {len(pictures)}"
                             + (" or more." if len(pictures) > frames else "."), "Render the entire timeline."))
    blank = np.flatnonzero(np.ptp(pictures, axis=(1, 2)) <= 4)
    if len(blank):
        errors.append(_error("blank", "video", f"Blank frame {blank[0]} at {_t(blank[0] / fps)} ({len(blank)} total).",
                             "Check visibility and transitions at this frame."))
    for field, w, start, stop in windows:
        if stop > len(pictures):
            continue
        region = pictures[start:stop]
        if "x" in w:
            region = region[:, int(w["y"] / 10):math.ceil((w["y"] + w["h"]) / 10),
                            int(w["x"] / 10):math.ceil((w["x"] + w["w"]) / 10)]
        # A return to the starting pose still counts. Ignore minor codec noise.
        if np.count_nonzero(np.ptp(region, axis=0) >= 12) < min(4, region[0].size):
            errors.append(_error("freeze", field, f"Unexpected freeze in {w.get('id', field)} at {_t(w['from'])}.",
                                 "Check animation timing or exclude the intentional hold from this window.", w))
    return errors


def _diagram_audio_errors(video, duration):
    import numpy as np
    samples = _decode_audio(video, strict=True)
    if samples is None or not len(samples):
        return [_error("missing_audio", "audio", "No audio samples decoded.", "Mux the narration into the movie.")]
    errors = []
    if abs(len(samples) / _RATE - duration) > .1:  # allow AAC priming and padding
        errors.append(_error("audio_duration", "audio", f"Audio duration differs from the {duration:.2f} s timeline.",
                             "Align the start and end of the audio track to the movie."))
    if np.any(np.abs(samples) >= 1 - 2**-23):
        errors.append(_error("clipping", "audio", "Decoded audio clips at full scale.", "Reduce gain before encoding."))
    lufs = integrated_loudness(samples)
    if not math.isfinite(lufs):
        errors.append(_error("silent", "audio", "Decoded audio is silent.", "Check the narration and mix levels."))
    elif not LOUDNESS_RANGE[0] <= lufs <= LOUDNESS_RANGE[1]:
        errors.append(_error("loudness", "audio", f"Audio measures {lufs:.1f} LUFS.",
                             "Adjust the final mix to -16 to -12 LUFS."))
    return errors


def check_diagram(video, layout, recipe, *, cues=None, motion_windows=None, expected_size=None, words=None):
    """Check the actual movie and measured layout. Mechanical success leaves review open."""
    from rbxpromo.probe import probe_file
    errors, timing = _preflight(layout, recipe, cues, motion_windows)
    notes = ["Unreviewed. Check visual clarity, narration and factual accuracy independently."]
    if not video or not os.path.isfile(video):
        errors.append(_error("missing_video", "video", "No rendered video to check.", "Render the movie first."))
    elif timing:
        frames, fps, cues, windows = timing
        duration = frames / fps
        if not windows:
            notes.append("Freeze detection skipped. No valid motion windows were supplied.")
        if not cues:
            notes.append("Cue coverage skipped. No cues were specified.")
        field = "video"
        try:
            path = os.path.abspath(video)
            meta = probe_file(path)
            if expected_size and (meta["width"],meta["height"]) != expected_size:
                errors.append(_error("size", field, f"Expected encoded size {expected_size}.",
                                     "Use canonical dimensions and the correct preview scale."))
            if words and isinstance(layout,list):
                pages = [b for b in layout if isinstance(b,dict) and b.get("kind") == "caption" and _interval_ok(b,duration)]
                for i,word in enumerate(words):
                    midpoint = (word["start"] + word["end"])/2
                    if not any(b["from"]-.001 <= midpoint < b["to"]+.001 for b in pages):
                        errors.append(_error("caption_gap", f"words[{i}]", f"Caption missing at {_t(midpoint)}.",
                                             "Keep each spoken word on screen."))
                        break
            if abs(meta["fps"] - fps) > .01 or meta["vfr"]:
                errors.append(_error("fps", field, f"Expected constant {fps} fps, found {meta['fps']} fps.",
                                     "Export at a constant frame rate."))
            if abs(meta["duration"] - duration) > .05:
                errors.append(_error("duration", field, f"Movie is {meta['duration']:.3f} s, expected {duration:.3f} s.",
                                     "Align the export with the resolved timeline."))
            pictures = _diagram_frames(path, frames)
            errors.extend(_picture_errors(pictures, frames, fps, windows))
            del pictures
            field = "audio"
            if meta["has_audio"]:
                errors.extend(_diagram_audio_errors(path, duration))
            else:
                errors.append(_error("missing_audio", field, "No audio track.", "Mux the narration into the movie."))
        except (OSError, RuntimeError, ImportError, ValueError, engine.EngineError, subprocess.SubprocessError) as exc:
            errors.append(_error("decode", field, f"Could not decode {field}: {str(exc)[-300:]}",
                                 "Check the media tools and re-render a playable file."))
    return {"passed": not errors, "errors": errors, "problems": [e["message"] for e in errors],
            "notes": notes, "review": "unreviewed"}
