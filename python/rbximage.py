"""AI-generated or kept project images with exact sizing and optional flat-background cut-out."""
import contextlib, io, json, math, os, re, secrets, sys, threading, time, warnings
import rbxgen, rbxpaths
from rbxpaths import KitError, rm_quiet, write_json

WORK = rbxgen.WORK
RATIOS = ("1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3")
MIN_SIDE, MAX_SIDE = 16, 4096
MAX_SOURCE, MAX_PIXELS, ATTACHED_UP_TO = 60 * 1024 * 1024, 50_000_000, 1_400_000
FORMATS, DEFAULT_FOLDER, NAME_MAX, CUT_LONG, INSIDE_NOTED = ("PNG", "JPEG", "WEBP"), "art", 80, 2048, 0.02
CHAT_FOLDERS = (("gemini",), ("chatgpt",), ("opencode",), ("cursor", "chats"))
TOOL_FOLDERS = ("images", "attachments", "chat-images", "icons", "textures", "shots")
NOTE = "rbx_image uploads nothing. Look at the picture before you use or report it; uploads follow the guide's upload rules."
KEYS = (
    ("magenta", "#FF00FF", ("magenta", "pink", "purple", "violet", "fuchsia", "lilac", "rose")),
    ("green", "#00FF00", ("green", "lime", "emerald", "leaf", "leaves", "grass", "moss", "plant", "tree", "forest")),
    ("blue", "#0000FF", ("blue", "cyan", "water", "ocean", "sea", "sky", "ice", "sapphire")),
)
_PIXELS_LOCK, _TAKEN = threading.Lock(), {}

class ImageError(KitError): pass

def _plain(e): return (getattr(e, "strerror", None) or "it could not be written").rstrip(".")

# ------------------------------------------------------------------ sizes & fitting
def parse_size(size, default=None):
    if size in (None, ""):
        if default is None: raise ImageError("Give 'size' as WIDTHxHEIGHT in pixels, for example 512x512 or 1920x1080.")
        return default
    if not (m := re.fullmatch(r"\s*(\d{1,5})\s*(?:[xX*×]\s*(\d{1,5}))?\s*", str(size))):
        raise ImageError('The size "%s" is not WIDTHxHEIGHT in pixels. Give \'size\' like 512x512 or 1920x1080.' % str(size)[:40])
    w, h = int(m.group(1)), int(m.group(2) or m.group(1))
    if not (MIN_SIDE <= w <= MAX_SIDE and MIN_SIDE <= h <= MAX_SIDE):
        raise ImageError("The size %dx%d is out of range: each side must be %d to %d pixels." % (w, h, MIN_SIDE, MAX_SIDE))
    return w, h

def nearest_ratio(w, h):
    want = math.log(w / h)
    return min(RATIOS, key=lambda r: abs(math.log(int(r.split(":")[0]) / int(r.split(":")[1])) - want))

def fit(img, w, h):
    from PIL import Image
    sw, sh = img.size
    if sw * h > sh * w:
        cw = max(1, round(sh * w / h))
        img = img.crop(((sw - cw) // 2, 0, (sw - cw) // 2 + cw, sh))
    elif sw * h < sh * w:
        ch = max(1, round(sw * h / w))
        img = img.crop((0, (sh - ch) // 2, sw, (sh - ch) // 2 + ch))
    return img if img.size == (w, h) else img.resize((w, h), Image.LANCZOS)

def within(size):
    scale = min(1.0, MAX_SIDE / max(size))
    return max(MIN_SIDE, round(size[0] * scale)), max(MIN_SIDE, round(size[1] * scale))

# -------------------------------------------------------- transparent cut-out
def key_for(prompt):
    low = (prompt or "").lower()
    return next(((name, code) for name, code, words in KEYS if not any(re.search(r"\b%s" % w, low) for w in words)), KEYS[0][:2])

def _grow(mask, steps):
    import numpy as np
    out = mask.copy()
    for _ in range(steps):
        ph = np.pad(out, ((0, 0), (1, 1)), mode="edge")
        h3 = ph[:, :-2] | ph[:, 1:-1] | ph[:, 2:]
        pv = np.pad(h3, ((1, 1), (0, 0)), mode="edge")
        out = pv[:-2, :] | pv[1:-1, :] | pv[2:, :]
    return out

def _box_sum3(arr):
    import numpy as np
    if arr.ndim == 3:
        p = np.pad(arr, ((1, 1), (1, 1), (0, 0)))
    else:
        p = np.pad(arr, 1)
    sh = p[:, :-2] + p[:, 1:-1] + p[:, 2:]
    return sh[:-2] + sh[1:-1] + sh[2:]

def cut_out(img):
    import numpy as np
    from PIL import Image
    a = np.asarray(img.convert("RGB"), dtype=np.float32) * (1.0 / 255.0)
    h, w = a.shape[:2]
    if min(h, w) < 24: return None, "the picture is too small to tell its background from its subject"
    ring = max(2, round(min(h, w) * 0.015))
    border = np.concatenate([a[:ring].reshape(-1, 3), a[-ring:].reshape(-1, 3), a[ring:-ring, :ring].reshape(-1, 3), a[ring:-ring, -ring:].reshape(-1, 3)])
    bg = np.median(border, axis=0)
    diff_b = border - bg
    spread = np.sqrt((diff_b * diff_b).sum(1) * (1.0 / 3.0))
    if float((spread < 0.06).mean()) < 0.97:
        return None, "its border is not one flat colour (a gradient, a scene, or the subject touches the edge)"
    lo = min(max(0.035, float(np.percentile(spread, 95)) * 2.5), 0.09)
    diff = a - bg
    d = np.sqrt((diff * diff).sum(2) * (1.0 / 3.0))
    is_bg = d <= lo
    if float(bg.max() - bg.min()) >= 0.5:
        norm = np.sqrt((a * a).sum(2)) * float(np.sqrt((bg * bg).sum()))
        same_hue = (a * bg).sum(2) / np.maximum(norm, 1e-6) >= 0.992
        shade = a.max(2) / max(float(bg.max()), 1e-6)
        is_bg |= same_hue & (shade >= 0.5) & (shade <= 1.05)
    covered = float(is_bg.mean())
    if covered > 0.995: return None, "nothing but background was found in it"
    if covered < 0.02: return None, "no flat background was found round the subject"
    k = max(2, round(min(h, w) / 400))
    near = _grow(is_bg, k)
    band, known = near & ~is_bg, ~near
    # Invariant: est is 0.0 everywhere ~known, so box_sum3(est) equals sum(est * known) with zero masked copies.
    est = np.where(known[..., None], a, 0.0).astype(np.float32)
    known_f = known.astype(np.float32)
    for _ in range(k + 2):
        total = _box_sum3(est)
        count = _box_sum3(known_f)
        new = ~known & (count > 0)
        if not new.any():
            break
        est[new] = total[new] / count[new][:, None]
        known |= new
        known_f[new] = 1.0
    # Compute color-unmixing & alpha ONLY on the thin boundary band (<2% of pixels) instead of the whole image.
    alpha = np.ones((h, w), dtype=np.float32)
    alpha[is_bg] = 0.0
    rgb = a.copy()
    rgb[is_bg] = 0.0
    by, bx = np.nonzero(band)
    if by.size:
        a_b, est_b, d_b, known_b = a[by, bx], est[by, bx], d[by, bx], known[by, bx]
        v, p = est_b - bg, a_b - bg
        vv, pv = (v * v).sum(1), (p * v).sum(1)
        vv_safe = np.maximum(vv, 1e-6)
        along = np.clip(pv / vv_safe, 0.0, 1.0)
        aside = np.sqrt(np.maximum((p * p).sum(1) - pv * pv / vv_safe, 0.0) * (1.0 / 3.0))
        blend = known_b & (vv > (3 * lo) ** 2 * 3) & (aside <= 0.10)
        hi = max(lo * 3, 0.22)
        al_b = np.where(blend, along, np.clip((d_b - lo) / (hi - lo), 0.0, 1.0))
        al_b[al_b < 0.06] = 0.0
        alpha[by, bx] = al_b
        al_col = al_b[:, None]
        rgb_b = np.clip((a_b - (1.0 - al_col) * bg) / np.maximum(al_col, 1e-3), 0.0, 1.0)
        faint = blend & (al_b < 0.35)
        rgb_b[faint] = est_b[faint]
        rgb[by, bx] = rgb_b
    rgba = np.empty((h, w, 4), dtype=np.uint8)
    rgba[..., :3] = (rgb * 255.0 + 0.5).astype(np.uint8)
    rgba[..., 3] = (alpha * 255.0 + 0.5).astype(np.uint8)
    out = Image.fromarray(rgba, "RGBA")
    out.info["cleared_inside"] = _enclosed_share(is_bg)
    return out, None

def _enclosed_share(is_bg):
    import numpy as np
    h, w = is_bg.shape
    f = max(1, -(-max(h, w) // 256))
    hh, ww = h // f, w // f
    if hh < 4 or ww < 4: return 0.0
    c = is_bg[:hh * f, :ww * f].reshape(hh, f, ww, f).mean(axis=(1, 3)) >= 0.5
    reach = np.zeros_like(c)
    reach[0, :], reach[-1, :], reach[:, 0], reach[:, -1] = c[0, :], c[-1, :], c[:, 0], c[:, -1]
    for _ in range(4 * (hh + ww) + 2000):
        p = np.pad(reach, 1)
        grown = (reach | p[:-2, 1:-1] | p[2:, 1:-1] | p[1:-1, :-2] | p[1:-1, 2:]) & c
        if (grown == reach).all(): break
        reach = grown
    enclosed = c & ~reach
    inside = int((~c).sum() + enclosed.sum())
    return float(enclosed.sum()) / inside if inside else 0.0

def has_alpha(img):
    from PIL import ImageStat
    if img.mode not in ("RGBA", "LA", "PA") and not (img.mode == "P" and "transparency" in img.info): return False
    w, h = img.size
    ring = max(2, round(min(w, h) * 0.015))
    if w <= 2 * ring or h <= 2 * ring: return False
    clear = img.convert("RGBA").getchannel("A").point(lambda v: 255 if v < 16 else 0)
    whole, middle = ImageStat.Stat(clear).sum[0] / 255, ImageStat.Stat(clear.crop((ring, ring, w - ring, h - ring))).sum[0] / 255
    return (whole - middle) / (w * h - (w - 2 * ring) * (h - 2 * ring)) >= 0.6

def contain(img, w, h, margin=0.04):
    from PIL import Image
    img = img.convert("RGBA")
    if box := img.getchannel("A").point(lambda v: 255 if v > 8 else 0).getbbox(): img = img.crop(box)
    scale = min(max(1, round(w * (1 - 2 * margin))) / img.size[0], max(1, round(h * (1 - 2 * margin))) / img.size[1])
    size = (max(1, round(img.size[0] * scale)), max(1, round(img.size[1] * scale)))
    out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    out.paste(img.convert("RGBa").resize(size, Image.LANCZOS).convert("RGBA"), ((w - size[0]) // 2, (h - size[1]) // 2))
    return out

def check_sheet(img, path):
    from PIL import Image
    img = img.convert("RGBA")
    img.thumbnail((640, 640), Image.LANCZOS)
    w, h = img.size
    sheet = Image.new("RGB", (w * 2, h), (27, 27, 31))
    sheet.paste((238, 238, 240), (w, 0, w * 2, h))
    sheet.paste(img, (0, 0), img)
    sheet.paste(img, (w, 0), img)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    sheet.save(path, quality=90)
    return path

# ------------------------------------------------------------ paths & storage
def _project():
    p = rbxpaths.project_dir()
    return os.path.realpath(p) if p else None

def _inside(path, folder):
    path, folder = os.path.normcase(path), os.path.normcase(folder)
    return path == folder or path.startswith(folder.rstrip(os.sep) + os.sep)

def _hidden(parts):
    return any(p == ".." or p.startswith((".", "~")) or not re.fullmatch(r"[\w .()+,&'-]+", p) for p in parts)

def out_dir(folder):
    project = _project()
    root = project or os.path.join(os.path.realpath(WORK), "images")
    where = "the game's project folder" if project else "the app's work folder (this chat has no game project)"
    refuse = ImageError('The folder "%s" is not a place images are saved: give a plain folder inside %s, for example '
                        '"art" or "store/thumbnails" (%s).' % (str(folder)[:120], where, root))
    raw = str(folder or DEFAULT_FOLDER).strip().replace("\\", "/")
    if "\0" in raw: raise refuse
    if os.path.isabs(raw) or re.match(r"^[A-Za-z]:", raw):
        full = os.path.realpath(raw)
        if not _inside(full, root): raise refuse
        raw = os.path.relpath(full, root).replace("\\", "/")
        raw = "" if raw == "." else raw
    parts = [p for p in raw.split("/") if p not in ("", ".")]
    if _hidden(parts): raise refuse
    full = os.path.join(root, *parts)
    real = os.path.realpath(full)
    if not _inside(real, root) or _hidden([p for p in os.path.relpath(real, root).replace("\\", "/").split("/") if p not in ("", ".")]):
        raise refuse
    return full

def _name(name, fallback, ending=None):
    base = os.path.basename(str(name or fallback).replace("\\", "/").strip())
    stem, ext = os.path.splitext(base)
    ext = ext.lower()
    if ext not in (".png", ".jpg", ".jpeg"):
        stem, ext = (stem if ext == ".webp" else base), ".png"
    stem = re.sub(r"\s+", " ", re.sub(r"[^\w -]+", "", stem)).strip(" .")[:NAME_MAX].strip() or fallback
    return stem, ending or ext

def _unmake(made):
    for d in made:
        try: os.rmdir(d)
        except OSError: break

def _note_taken(path):
    with contextlib.suppress(OSError):
        note = os.path.join(rbxgen.reserved_dir(), secrets.token_hex(8) + ".json")
        write_json(note, {"path": path, "at": time.time()})
        _TAKEN[path] = note

def _forget_taken(path):
    if note := _TAKEN.pop(path, None): rm_quiet(note)

def reserve(folder, name, fallback="Image", ending=None):
    directory, (stem, ext) = out_dir(folder), _name(name, fallback, ending)
    made, d = [], directory
    while d and not os.path.isdir(d) and d != os.path.dirname(d):
        made.append(d)
        d = os.path.dirname(d)
    try:
        os.makedirs(directory, exist_ok=True)
        for n in range(1, 1000):
            path = os.path.join(directory, stem + ("" if n == 1 else "-%d" % n) + ext)
            try:
                with open(path, "xb"):
                    _note_taken(path)
                    return path, made
            except FileExistsError:
                continue
        raise ImageError("There are too many images named %s in that folder already. Give another name." % stem)
    except OSError as e:
        _unmake(made)
        raise ImageError('An image cannot be saved in the folder "%s" (%s). Give another folder.' % (str(folder or DEFAULT_FOLDER)[:120], _plain(e)))

def release(path, made):
    with contextlib.suppress(OSError):
        if os.path.getsize(path) == 0 and not os.path.islink(path): os.remove(path)
    _forget_taken(path)
    _unmake(made)

def _write(img, path):
    if path.lower().endswith((".jpg", ".jpeg")):
        rbxpaths._atomic_to(path, lambda tmp: img.convert("RGB").save(tmp, format="JPEG", quality=92))
    else:
        rbxpaths._atomic_to(path, lambda tmp: img.save(tmp, format="PNG"))

def store(img, path, made):
    try:
        _write(img, path)
        _forget_taken(path)
        return path, None
    except OSError as e:
        release(path, made)
        spare, (base, ext) = os.path.join(os.path.realpath(WORK), "images", "unsaved"), os.path.splitext(os.path.basename(path))
        with contextlib.suppress(OSError):
            for n in range(1, 1000):
                other = os.path.join(spare, base + ("" if n == 1 else "-%d" % n) + ext)
                if not os.path.lexists(other):
                    _write(img, other)
                    return other, ("The picture could not be saved in %s (%s), so it was saved in the app's work folder instead. "
                                   "Tell the user where it is." % (os.path.dirname(path), _plain(e)))
        raise ImageError("The picture was made but could not be saved, neither in %s (%s) nor in the app's work folder. "
                         "Tell the user: the disk may be full or read-only." % (os.path.dirname(path), _plain(e)))

def _result(img, path, extra, sheet=False):
    out = {"file": path, "size": "%dx%d" % img.size, **extra}
    looks, base = os.path.join(WORK, "images", "previews"), os.path.splitext(os.path.basename(path))[0]
    with contextlib.suppress(OSError):
        if sheet:
            out["look_at"] = check_sheet(img, os.path.join(looks, base + "_cutout_check.jpg"))
        elif os.path.getsize(path) > ATTACHED_UP_TO:
            from PIL import Image
            os.makedirs(looks, exist_ok=True)
            small = img.convert("RGB")
            small.thumbnail((1280, 1280), Image.LANCZOS)
            preview = os.path.join(looks, base + "_preview.jpg")
            small.save(preview, quality=85)
            out["look_at"] = preview
    out["note"] = NOTE
    return out

def _open(source):
    from PIL import Image
    with _PIXELS_LOCK:
        was, Image.MAX_IMAGE_PIXELS = Image.MAX_IMAGE_PIXELS, MAX_PIXELS
        try:
            with warnings.catch_warnings():
                warnings.simplefilter("error", Image.DecompressionBombWarning)
                img = Image.open(io.BytesIO(source) if isinstance(source, bytes) else source, formats=FORMATS)
                if img.size[0] * img.size[1] > MAX_PIXELS: raise Image.DecompressionBombError("too large")
                img.load()
                return img
        except (Image.DecompressionBombError, Image.DecompressionBombWarning):
            raise ImageError("That picture is too large to open (over %d megapixels). Use a smaller one." % (MAX_PIXELS // 1_000_000))
        finally:
            Image.MAX_IMAGE_PIXELS = was

def _colours(img):
    if img.mode in ("I", "F") or img.mode.startswith("I;16"):
        top = img.getextrema()[1]
        scale = 255.0 / 65535 if top > 255 else (255.0 if img.mode == "F" and top <= 1 else 1.0)
        img = img.convert("F").point(lambda v: v * scale).convert("L")
    return img.convert("RGBA") if img.mode in ("P", "LA", "PA", "RGBA") else img.convert("RGB")

def _for_cutting(img, w, h):
    from PIL import Image
    most = max(max(w, h), min(2 * max(w, h), CUT_LONG))
    if max(img.size) > most:
        img = img.copy()
        img.thumbnail((most, most), Image.LANCZOS)
    return img

def _require_numpy(transparent):
    if transparent:
        try: import numpy  # noqa: F401
        except ImportError:
            raise ImageError("A transparent background needs the numpy library, which is missing here. Run rbx_doctor to see what to install.")

def _finish(img, w, h, transparent, path, made, extra, generated=False):
    problem, inside, img = None, 0.0, _colours(img)
    if transparent:
        cut, why = (img, None) if has_alpha(img) else cut_out(_for_cutting(img.convert("RGB"), w, h))
        if cut is None:
            problem = ("The background could not be removed: %s. Nothing was guessed: this file still has its background. "
                       "For a cut-out, the subject must sit whole on one flat colour with no shadow or gradient." % why)
        else:
            inside, img, extra = float(cut.info.get("cleared_inside") or 0.0), contain(cut, w, h), dict(extra, transparent=True)
    if not transparent or problem: img = fit(img, w, h)
    path, note = store(img, path, made)
    out = _result(img, path, extra, sheet=bool(transparent and not problem))
    if inside >= INSIDE_NOTED:
        out["cleared_inside"] = (
            "About %d%% of the area inside the subject's outline had the background's colour and was made clear too. Look at "
            "the picture: a real hole is right, but a part of the subject (a highlight, an eye, a patch of that colour) is "
            "now missing. %s" % (max(1, round(inside * 100)),
                                 "If so, generate it once more only if it matters, and name those colours in the prompt so another background colour is asked for."
                                 if generated else "If so, use a source whose background is a colour the subject does not have."))
    if problem: out["transparent"], out["problem"] = False, problem
    if note: out["saved_elsewhere"] = note
    return out

def _reserved_finish(folder, name, fallback, transparent, fn):
    with rbxgen.cleanly():
        path, made = reserve(folder, name, fallback=fallback, ending=".png" if transparent else None)
        saved = False
        try:
            out = fn(path, made)
            saved = True
            return out
        finally:
            if not saved: release(path, made)

def images_allowed():
    if os.environ.get("FRIDAE_SETTINGS_FROM_APP") == "1": return os.environ.get("FRIDAE_GEMINI_IMAGES", "1") != "0"
    return rbxgen._config().get("gemini_images") is not False

def generate(prompt, size=None, name=None, folder=None, transparent=False):
    if not (prompt or "").strip():
        raise ImageError("Give 'prompt': what the image shows, in plain words (subject, setting, style, mood).")
    prompt, (w, h) = str(prompt).strip(), parse_size(size, default=(1024, 1024))
    if not images_allowed():
        raise ImageError('The user has switched off image generation for agents (Setup, Images: "Agents may generate images '
                         'with Gemini"), so no image was made. Ask the user first: they can switch it on there, or make the '
                         "picture themselves, and you bring it in with action keep.")
    if not (exe := rbxgen.antigravity_exe()):
        raise ImageError("Images are made by Google's Antigravity tool (agy) on the user's own Gemini plan, and it is not "
                         "installed on this computer, so no image was made. The user installs it from "
                         "https://antigravity.google, runs `agy` once in a terminal and signs in; then ask again.")
    if not rbxgen.find_antigravity():
        raise ImageError('Antigravity is switched off as a source of images in this app\'s settings ("textures_from_antigravity": false in config.json), so no image was made. Tell the user.')
    if refusal := rbxgen.spend_refusal(): raise ImageError(refusal)
    _require_numpy(transparent)
    ratio, ask = nearest_ratio(w, h), prompt
    if transparent:
        colour, code = key_for(prompt)
        ask = ("%s. The subject alone, whole and centred, with empty margin all round, on one perfectly flat solid pure %s "
               "background (%s) that fills the rest of the picture edge to edge: no shadow, no reflection, no floor, no "
               "gradient, no vignette, no border, no text. Do not use %s anywhere in the subject." % (prompt.rstrip("."), colour, code, colour))

    def _do(path, made):
        try: img = _open(rbxgen.antigravity_image(exe, ask, aspect=ratio))
        except RuntimeError as e: raise ImageError(str(e))
        except ImageError: raise
        except Exception: raise ImageError("Antigravity returned a file that does not open as an image. Try once more.")
        extra = {"made_at": "%dx%d" % img.size, "asked_for": ratio, "from": "generated by Antigravity on the user's Gemini plan",
                 "started_this_hour": "%d of %d this chat may start" % (rbxgen.started_this_hour(), rbxgen.PER_HOUR)}
        return _finish(img, w, h, transparent, path, made, extra, generated=True)

    return _reserved_finish(folder, name, "Image", transparent, _do)

def _own_folders():
    work = os.path.realpath(WORK)
    roots = [os.path.join(work, d) for d in TOOL_FOLDERS]
    if cid := rbxgen.chat_id(): roots += [os.path.join(work, *parts, cid) for parts in CHAT_FOLDERS]
    return ([proj] if (proj := _project()) else []) + roots

def _generated_by_agy(real):
    brain, conversation = os.path.realpath(rbxgen.brain_dir()), os.path.dirname(real)
    return (os.path.dirname(conversation) == brain and bool(rbxgen.CONVERSATION_ID.match(os.path.basename(conversation)))
            and not os.path.basename(real).startswith("."))

def checked_file(path, work, refusal):
    """The image file at `path`, from the app's own folders or one the user may keep; `refusal` for any other kind."""
    try:
        real = rbxpaths.confine(path, *dict.fromkeys([work] + rbxpaths.write_roots()))
    except KitError:
        real = source_file(path)
    if not real.lower().endswith((".png", ".jpg", ".jpeg", ".webp")):
        raise KitError(refusal)
    if not os.path.isfile(real):
        raise KitError("There is no such image file: %s" % str(path)[:200])
    return real

def source_file(source):
    raw = str(source or "").strip().strip('"')
    if not raw: raise ImageError("Give 'source': the full path of the image file to keep (for example the file your generate_image tool made).")
    if raw.lower().startswith("file://"):
        from urllib.parse import unquote, urlparse
        raw = unquote(urlparse(raw).path)
        if re.match(r"^/[A-Za-z]:", raw): raw = raw[1:]
    elif re.match(r"^[a-z][a-z0-9+.-]*://", raw, re.I):
        raise ImageError("The source must be an image file on this computer, not a web address.")
    if "\0" in raw: raise ImageError("The source is not a file path.")
    raw = os.path.expanduser(raw)
    if not os.path.isabs(raw): raw = os.path.join(_project() or os.getcwd(), raw)
    real = os.path.realpath(raw)
    if not real.lower().endswith(rbxgen.IMAGE_ENDINGS):
        raise ImageError('Only an image file can be kept (.png, .jpg, .jpeg or .webp); "%s" is not one.' % os.path.basename(raw)[:80])
    if not (any(_inside(real, root) for root in _own_folders()) or _generated_by_agy(real)):
        raise ImageError("The source must be an image inside the game's project folder, this chat's own folder, the app's "
                         "images, icons, textures, shots, attachments or chat pictures, or the file your own generate_image "
                         "tool made; this file is somewhere else, so it was not read.")
    if not os.path.isfile(real): raise ImageError("There is no such file: %s" % raw[:300])
    if os.path.getsize(real) > MAX_SOURCE: raise ImageError("That file is over %d MB, which is too large to keep as an image." % (MAX_SOURCE // (1024 * 1024)))
    try:
        with open(real, "rb") as f: head = f.read(12)
    except OSError: raise ImageError("That file could not be read: %s" % raw[:300])
    if not (head.startswith(b"\x89PNG\r\n\x1a\n") or head.startswith(b"\xff\xd8\xff") or (head[:4] == b"RIFF" and head[8:12] == b"WEBP")):
        raise ImageError('"%s" is not an image: it does not open as a PNG, JPEG or WebP, so it was not read.' % os.path.basename(real)[:80])
    return real

def keep(source, size=None, name=None, folder=None, transparent=False):
    real = source_file(source)
    try: img = _open(real)
    except ImageError: raise
    except Exception: raise ImageError('"%s" does not open as a PNG, JPEG or WebP image, so it was not kept.' % os.path.basename(real)[:80])
    w, h = parse_size(size, default=within(img.size))
    _require_numpy(transparent)
    extra = {"made_at": "%dx%d" % img.size, "from": "kept from " + real,
             **({"made_smaller": "The source is larger than %d pixels a side, so it was made smaller." % MAX_SIDE}
                if size in (None, "") and (w, h) != img.size else {})}
    return _reserved_finish(folder, name, os.path.splitext(os.path.basename(real))[0] or "Image", transparent,
                            lambda path, made: _finish(img, w, h, transparent, path, made, extra))

def run(action, a):
    action = str(action or "").strip().lower()
    try: from PIL import Image  # noqa: F401
    except ImportError: raise ImageError("This tool needs the Pillow library, which is missing here. Run rbx_doctor to see what to install.")
    see_through = a.get("transparent") is True or str(a.get("transparent")).lower() == "true"
    try:
        rbxgen.sweep()
        if action == "generate": return generate(a.get("prompt"), a.get("size"), a.get("name"), a.get("folder"), see_through)
        if action == "keep": return keep(a.get("source"), a.get("size"), a.get("name"), a.get("folder"), see_through)
    except KitError: raise
    except Exception as e:
        raise ImageError("The image tool ran into a problem of its own (%s), so nothing was made. Try once more; if it "
                         "happens again, tell the user." % (_plain(e) if isinstance(e, OSError) else "an unexpected error"))
    raise ImageError('Give \'action\': "generate" (make a new image from a prompt) or "keep" (bring an existing image file into the project).')

def _cmd(a):
    print(json.dumps(run(a.action, {"prompt": a.what, "source": a.what, "size": a.size, "name": a.name, "folder": a.folder, "transparent": a.transparent}), indent=1, ensure_ascii=False))

def register(sub):
    p = sub.add_parser("image", help="make an AI-generated image (icon, thumbnail art, UI art) or keep an existing one, at an exact size")
    p.add_argument("action", choices=["generate", "keep"])
    p.add_argument("what")
    for flag in ("--size", "--name", "--folder"): p.add_argument(flag)
    p.add_argument("--transparent", action="store_true")
    p.set_defaults(fn=_cmd)

if __name__ == "__main__":
    sys.exit('Run this through rbx.py: rbx.py image generate "<prompt>" --size 512x512')
