"""VFX texture drawing: white-on-transparent particle textures, flipbooks, pixel checks, and Studio preview staging."""
import contextlib, hashlib, json, math, os, sys, types
import numpy as np
from PIL import Image, ImageDraw
import rbxpaths
from rbxpaths import WORK

_WORK_AT_START, Image.MAX_IMAGE_PIXELS, SHEET = WORK, 64_000_000, 1024
_written, _folder = [], "vfx"

def _work(): return WORK if WORK != _WORK_AT_START else rbxpaths.WORK
def _save_image_atomic(img, path, fmt="PNG", **kw): rbxpaths._atomic_to(path, lambda tmp: img.save(tmp, format=fmt, **kw))
def _read_meta(path): return rbxpaths.read_json(path[:-4] + ".json", {}) if os.path.exists(path[:-4] + ".json") else {}

def _confine_input(path):
    roots = list(dict.fromkeys([_work()] + rbxpaths.write_roots()))
    try: real = rbxpaths.confine(path, *roots)
    except rbxpaths.KitError:
        import rbximage
        real = rbximage.source_file(path)
    if not real.lower().endswith((".png", ".jpg", ".jpeg", ".webp")):
        raise rbxpaths.KitError("Only image files (.png, .jpg, .jpeg or .webp) can be checked.")
    if not os.path.isfile(real): raise rbxpaths.KitError("There is no such image file: %s" % str(path)[:200])
    return real

# ------------------------------------------------------------ building blocks
def tex_coords(size):
    lin = np.linspace(-1.0, 1.0, size)
    return np.meshgrid(lin, -lin)

def tex_polar(x, y): return np.hypot(x, y), np.arctan2(y, x)
def tex_ease(t, power=3.0): return 1.0 - (1.0 - np.clip(t, 0.0, 1.0)) ** power
def tex_edge(value, at=0.0, soft=0.008): return np.clip((np.asarray(value, dtype=float) - at) / max(soft, 1e-6) * 0.5 + 0.5, 0.0, 1.0)
def _smooth(f): return f * f * (3.0 - 2.0 * f)

def tex_noise(size, scale=4, octaves=4, seed=0):
    rng, out, amp, total, lin = np.random.default_rng(seed), np.zeros((size, size)), 1.0, 0.0, np.arange(size) / size
    for o in range(octaves):
        n = max(int(round(scale * 2 ** o)), 1)
        grid, u = rng.random((n, n)), lin * n
        i0 = np.floor(u).astype(int) % n
        i1, f = (i0 + 1) % n, _smooth(u - np.floor(u))
        r0 = grid[i0][:, i0] * (1 - f)[None, :] + grid[i0][:, i1] * f[None, :]
        r1 = grid[i1][:, i0] * (1 - f)[None, :] + grid[i1][:, i1] * f[None, :]
        out += amp * (r0 * (1 - f)[:, None] + r1 * f[:, None])
        total, amp = total + amp, amp * 0.5
    out /= total
    lo, hi = out.min(), out.max()
    return (out - lo) / max(hi - lo, 1e-9)

def tex_sample(image, u, v):
    h, w = image.shape[:2]
    fu, fv = (np.asarray(u) % 1.0) * w, (np.asarray(v) % 1.0) * h
    x0, y0 = np.floor(fu).astype(int) % w, np.floor(fv).astype(int) % h
    x1, y1, ax, ay = (x0 + 1) % w, (y0 + 1) % h, fu - np.floor(fu), fv - np.floor(fv)
    return (image[y0, x0] * (1 - ax) + image[y0, x1] * ax) * (1 - ay) + (image[y1, x0] * (1 - ax) + image[y1, x1] * ax) * ay

def tex_warp(x, y, amount=0.1, scale=3, seed=0, t=0.0):
    size = x.shape[0]
    n1, n2, u, v = tex_noise(size, scale, 3, seed), tex_noise(size, scale, 3, seed + 101), (x + 1) / 2 + t * 0.37, (1 - y) / 2 + t * 0.21
    return x + (tex_sample(n1, u, v) - 0.5) * 2 * amount, y + (tex_sample(n2, u, v) - 0.5) * 2 * amount

def tex_cells(size, cells=8, seed=0):
    pts, lin = np.random.default_rng(seed).random((cells, 2)), (np.arange(size) + 0.5) / size
    gx, gy = np.meshgrid(lin, lin)
    d1, d2 = np.full((size, size), 9.0), np.full((size, size), 9.0)
    for px, py in pts:
        dx, dy = np.abs(gx - px), np.abs(gy - py)
        d = np.hypot(np.minimum(dx, 1 - dx), np.minimum(dy, 1 - dy))
        closer = d < d1
        d2, d1 = np.where(closer, d1, np.minimum(d2, d)), np.where(closer, d, d1)
    norm = max(d1.max(), 1e-9)
    return d1 / norm, np.clip((d2 - d1) / norm, 0, 1)

def tex_curve(points, samples=64, closed=False):
    p = np.asarray(points, dtype=float)
    p = np.vstack([p[-1], p, p[0], p[1]]) if closed else np.vstack([p[0], p, p[-1]])
    segs, out = len(p) - 3, []
    for s in np.linspace(0, segs, samples, endpoint=not closed):
        i = min(int(s), segs - 1)
        u, (p0, p1, p2, p3) = s - i, p[i:i + 4]
        out.append(0.5 * ((2 * p1) + (-p0 + p2) * u + (2 * p0 - 5 * p1 + 4 * p2 - p3) * u * u + (-p0 + 3 * p1 - 3 * p2 + p3) * u ** 3))
    return np.array(out)

def _width_fn(width):
    if callable(width):
        def fn(u):
            with contextlib.suppress(Exception):
                if (out := np.asarray(width(u), dtype=float)).shape == np.shape(u): return out
            return np.vectorize(lambda v: float(width(float(v))))(u)
        return fn
    if isinstance(width, (list, tuple, np.ndarray)):
        vals = np.asarray(width, dtype=float)
        return lambda u: np.interp(u, np.linspace(0, 1, len(vals)), vals)
    return lambda u: width * (1.0 - 0.95 * u)

def tex_stroke(x, y, path, width=0.08, start=0.0, end=1.0):
    path, wfn, start, end = np.asarray(path, dtype=float), _width_fn(width), float(start), float(end)
    field, n = np.full(x.shape, -9.0), len(path) - 1
    if end <= start or n < 1: return field
    for i in range(n):
        s0, s1 = i / n, (i + 1) / n
        if s1 <= start or s0 >= end: continue
        a, ab = path[i], path[i + 1] - path[i]
        tt = np.clip(((x - a[0]) * ab[0] + (y - a[1]) * ab[1]) / (float(ab @ ab) or 1e-12),
                     max((start - s0) / (s1 - s0), 0.0), min((end - s0) / (s1 - s0), 1.0))
        field = np.maximum(field, wfn(s0 + (s1 - s0) * tt) - np.hypot(x - (a[0] + ab[0] * tt), y - (a[1] + ab[1] * tt)))
    return field

def tex_blob(x, y, radius=0.6, lumps=5, roughness=0.5, seed=0):
    rng = np.random.default_rng(seed)
    cx, cy = (rng.random(2) - 0.5) * 0.12 * roughness
    r, ang = tex_polar(x - cx, y - cy)
    edge = np.ones_like(r)
    for k in range(1, lumps + 1):
        edge += (roughness * 0.32 * rng.random() / (k ** 0.7)) * np.sin(ang * (k + 1) + rng.random() * math.tau)
    return radius * edge - r

def ring(x, y, radius=0.7, width=0.05): return width - np.abs(np.hypot(x, y) - radius)
def glow(x, y, radius=1.0, power=2.0): return np.clip(1.0 - np.hypot(x, y) / radius, 0, 1) ** power

def flare(x, y, arms=4, length=0.95, thickness=0.035, core=0.22):
    r, ang = tex_polar(x, y)
    a = np.abs(((ang / math.tau * arms + 0.5) % 1.0) - 0.5) * math.tau / arms
    across, along = r * np.sin(a), r * np.cos(a)
    arm = np.exp(-(across / (thickness * (1 - np.clip(along / length, 0, 1)) + 1e-4)) ** 2)
    return np.clip(arm * (np.clip(1 - along / length, 0, 1) ** 1.5) + glow(x, y, core, 1.5), 0, 1)

# ------------------------------------------------------------------- writing
def _safe_name(name):
    s = str(name or "").strip()
    if not s or "/" in s or "\\" in s or ".." in s or "\0" in s: raise rbxpaths.KitError("invalid texture name: %r" % (name,))
    return s

def _out_dir(folder):
    f, w = folder or _folder, _work()
    path = rbxpaths.confine(f if os.path.isabs(f) else os.path.join(w, f), w)
    os.makedirs(path, exist_ok=True)
    return path

def _to_rgba(result, size, mode):
    if callable(result): result = result(size)
    result, value = result if isinstance(result, tuple) else (result, 1.0)
    arr = np.asarray(result, dtype=float)
    if arr.ndim == 3:
        rgb, alpha = arr[..., :3], (arr[..., 3] if arr.shape[2] == 4 else np.ones(arr.shape[:2]))
    else:
        alpha = np.clip(arr, 0, 1)
        v = np.broadcast_to(np.clip(np.asarray(value, dtype=float), 0, 1), alpha.shape)
        rgb = np.stack([v, v, v], axis=-1)
    if mode == "additive": rgb, alpha = rgb * alpha[..., None], np.ones_like(alpha)
    return (np.dstack([np.clip(rgb, 0, 1), np.clip(alpha, 0, 1)]) * 255 + 0.5).astype(np.uint8)

def draw_texture(name, image, size=512, mode="alpha", folder=None):
    out = _out_dir(folder)
    path = rbxpaths.confine(os.path.join(out, _safe_name(name) + ".png"), out)
    _save_image_atomic(Image.fromarray(_to_rgba(image, size, mode), "RGBA"), path, "PNG")
    _written.append(path)
    return path

def draw_flipbook(name, frame, grid=4, loop=False, fps=None, mode="alpha", padding=4, folder=None):
    safe, out = _safe_name(name), _out_dir(folder)
    path, meta_file = rbxpaths.confine(os.path.join(out, safe + ".flipbook.png"), out), rbxpaths.confine(os.path.join(out, safe + ".flipbook.json"), out)
    if grid not in (2, 4, 8): raise ValueError("grid must be 2, 4 or 8")
    cell, inner, n = SHEET // grid, SHEET // grid - padding * 2, grid * grid
    sheet = np.zeros((SHEET, SHEET, 4), dtype=np.uint8)
    for i in range(n):
        px = _to_rgba(frame(i / n if loop else (i / (n - 1) if n > 1 else 0.0), inner), inner, mode)
        if px.shape[0] != inner: px = np.asarray(Image.fromarray(px, "RGBA").resize((inner, inner), Image.LANCZOS))
        r, c = divmod(i, grid)
        sheet[r * cell + padding:r * cell + padding + inner, c * cell + padding:c * cell + padding + inner] = px
    _save_image_atomic(Image.fromarray(sheet, "RGBA"), path, "PNG")
    rbxpaths.write_json(meta_file, {"grid": grid, "loop": loop, "fps": fps, "padding": padding, "mode": mode})
    _written.append(path)
    return path

# ------------------------------------------------------------------ checking
def _is_additive(px): return (px[..., 3] > 250).mean() > 0.85
def _ink(px):
    a = px[..., 3].astype(float) / 255
    return (px[..., :3].max(axis=-1).astype(float) / 255 * a) if _is_additive(px) else a

def _guess_grid(ink):
    return next((g for g in (8, 4, 2) if max(ink[k * (ink.shape[0] // g) - 1:k * (ink.shape[0] // g) + 1, :].mean()
                                             + ink[:, k * (ink.shape[0] // g) - 1:k * (ink.shape[0] // g) + 1].mean()
                                             for k in range(1, g)) < 0.004), None)

def _pos_int(v): return v if isinstance(v, int) and not isinstance(v, bool) and v > 0 else None

def check(path, grid=None):
    with Image.open(path) as im:
        img = im.convert("RGBA")
        size, px = img.size, np.asarray(img)
    ink, additive, meta = _ink(px), _is_additive(px), _read_meta(path)
    rep = {"file": path, "size": "%dx%d" % size, "problems": [], "notes": [], "mode": "additive (on black)" if additive else "alpha"}
    if path.endswith(".flipbook.png") or grid is not None:
        if size != (SHEET, SHEET): rep["problems"].append("flipbook sheet must be 1024x1024, this is %dx%d" % size)
        if grid is not None:
            if (g := _pos_int(grid)) is None:
                rep["problems"].append("grid must be a positive integer")
                return rep
        else:
            g = _pos_int(meta.get("grid")) or _guess_grid(ink)
        if not g or g > min(ink.shape[0], ink.shape[1]):
            rep["problems"].append("could not find a 2x2, 4x4 or 8x8 grid from the gutters")
            return rep
        cell, cover, prev = ink.shape[0] // g, [], None
        for i in range(g * g):
            r, c = divmod(i, g)
            block = ink[r * cell:(r + 1) * cell, c * cell:(c + 1) * cell]
            cover.append(round(float((block > 0.05).mean()), 3))
            if max(block[0].max(), block[-1].max(), block[:, 0].max(), block[:, -1].max()) > 0.08:
                rep["problems"].append("frame %d is cut off at its cell edge (bleeds into a neighbour)" % (i + 1))
            if prev is not None and block.max() > 0.05 and np.abs(block - prev).mean() < 0.03 * max(float(block.mean()), 1e-4):
                rep["notes"].append("frame %d holds (same as frame %d)" % (i + 1, i))
            prev = block
        empties = [i + 1 for i, v in enumerate(cover) if v == 0]
        if lead := [i for i in empties if i <= 2]:
            rep["problems"].append("frame %s is empty: the first frame should read on its own" % lead)
        if mid := [i for i in empties if i not in lead and any(cover[j] > 0 for j in range(i, len(cover)))]:
            rep["problems"].append("empty frames in the middle: %s" % mid)
        loop, fps = meta.get("loop"), meta.get("fps")
        use = {"FlipbookLayout": "Grid%dx%d" % (g, g), "FlipbookMode": "Loop" if loop else "OneShot",
               "LightEmission": 1 if additive else "0 for solid matter, 1 for light"}
        if isinstance(fps, (int, float)) and not isinstance(fps, bool) and fps > 0:
            use["FlipbookFramerate" if loop else "Lifetime"] = min(fps, 30) if loop else round(g * g / fps, 3)
        rep.update(grid="%dx%d" % (g, g), coverage=cover, use=use)
    else:
        cov = float((ink > 0.05).mean())
        rep["coverage"] = round(cov, 3)
        if cov == 0: rep["problems"].append("the image is empty")
        if cov > 0.97: rep["problems"].append("the image is a filled square: it will show as a box")
        if max(ink[0].max(), ink[-1].max(), ink[:, 0].max(), ink[:, -1].max()) > 0.12 and cov <= 0.97:
            rep["notes"].append("the drawing touches the image edge: it may show a cut line")
        if max(size) > 512: rep["notes"].append("larger than 512 px: use 512 or 256 unless it is a flipbook sheet")
        if size[0] != size[1]: rep["notes"].append("not square")
    return rep

def contact_sheet(paths, out, tile=384):
    cols = min(len(paths), 3)
    rows = (len(paths) + cols - 1) // cols
    canvas = Image.new("RGB", (cols * tile, rows * (tile + 22)), (22, 24, 30))
    draw = ImageDraw.Draw(canvas)
    for i, p in enumerate(paths):
        with Image.open(p) as im: img = im.convert("RGBA").resize((tile, tile), Image.LANCZOS)
        x, y = (i % cols) * tile, (i // cols) * (tile + 22)
        ground = Image.new("RGB", (tile, tile), (38, 42, 54) if i % 2 == 0 else (30, 34, 44))
        ground.paste(img, (0, 0), img)
        canvas.paste(ground, (x, y))
        if rep_grid := _pos_int(_read_meta(p).get("grid")):
            step = tile / rep_grid
            for k in range(1, rep_grid):
                draw.line([(x + k * step, y), (x + k * step, y + tile)], fill=(90, 60, 60))
                draw.line([(x, y + k * step), (x + tile, y + k * step)], fill=(90, 60, 60))
        draw.text((x + 4, y + tile + 4), os.path.basename(p)[:52], fill=(200, 200, 210))
    _save_image_atomic(canvas, out, "PNG")
    return out

# ------------------------------------------------------------------- preview
def studio_content_dir():
    content = rbxpaths.studio_content_dir()
    return os.path.join(content, "textures") if content else None

def stage_preview(path):
    if not (content := studio_content_dir()): return None
    digest = hashlib.sha1(rbxpaths.slurp(path, binary=True)).hexdigest()[:10]
    stem = "".join(ch if ch.isalnum() else "_" for ch in os.path.basename(path).replace(".flipbook.png", "").replace(".png", ""))
    try: rbxpaths.copy_atomic(path, os.path.join(content, "rbxkit", "%s_%s.png" % (stem, digest)))
    except OSError: return None
    return "rbxasset://textures/rbxkit/%s_%s.png" % (stem, digest)

def review(paths, preview=True):
    reports, sheet = [dict(check(p), **({"preview_id": stage_preview(p)} if preview else {})) for p in paths], None
    if paths:
        beside = os.path.dirname(paths[0])
        try:
            sheet_path = rbxpaths.confine(os.path.join(beside, "_check.png"), *rbxpaths.write_roots())
            if os.path.islink(os.path.join(beside, "_check.png")): raise rbxpaths.KitError("a link")
        except rbxpaths.KitError:
            beside = os.path.join(_work(), "checks")
            if os.path.islink(beside): os.remove(beside)
            os.makedirs(beside, exist_ok=True)
            sheet_path = os.path.join(beside, "_check.png")
            if os.path.islink(sheet_path): os.remove(sheet_path)
        sheet = contact_sheet(paths, sheet_path)
    return {"textures": reports, "look_at": sheet}

# ----------------------------------------------------------------------- CLI
def _cmd_tex(a):
    global _folder
    _folder, w = "vfx", _work()
    if a.folder:
        try: rbxpaths.confine(os.path.join(w, "vfx", a.folder), os.path.join(w, "vfx"))
        except rbxpaths.KitError as e: sys.exit(str(e))
        _folder = os.path.join("vfx", a.folder)
    src, me = (sys.stdin.read() if a.script == "-" else rbxpaths.slurp(a.script)), sys.modules[__name__]
    skip = ("os", "secrets", "shutil", "sys", "glob", "hashlib", "json", "math", "np", "Image", "ImageDraw", "rbxpaths", "types", "main", "contextlib")
    public_rbx = types.SimpleNamespace(**{k: getattr(me, k) for k in dir(me) if not k.startswith("_") and k not in skip})
    exec(compile(src, a.script, "exec"), {"rbx": public_rbx, "np": np, "numpy": np, "math": math})
    print(json.dumps(review(_written, preview=not a.nopreview), indent=1) if _written
          else "the script wrote no textures (call rbx.draw_texture or rbx.draw_flipbook)")

def _cmd_sheet(a):
    try: paths = [_confine_input(p) for p in a.images]
    except rbxpaths.KitError as e: sys.exit(str(e))
    print(json.dumps(review(paths, preview=not a.nopreview), indent=1))

def register(sub):
    t = sub.add_parser("tex", help="draw VFX textures with numpy (script uses the rbx helpers)")
    t.add_argument("--script", required=True, help="Python file, or - for stdin")
    t.add_argument("--folder", help="subfolder of work/vfx to write into, e.g. Fireball")
    t.add_argument("--nopreview", action="store_true", help="do not stage previews into Studio")
    t.set_defaults(fn=_cmd_tex)
    s = sub.add_parser("sheet", help="check PNGs from their pixels and tile them for review")
    s.add_argument("images", nargs="+")
    s.add_argument("--nopreview", action="store_true")
    s.set_defaults(fn=_cmd_sheet)
