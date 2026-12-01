"""Recorded frames -> a GIF with motion: the app as a rounded window with a soft shadow on a dark backdrop, and a camera
that glides in on what is happening along bezier curves and back out. No text is added.

usage: film.py DIR OUT(.webp/.gif/.png) SCENE [--width 1200] [--fps 25] [--start S] [--quality 72] [--still T]
SCENE names a function in scenes.py: f(marks, length) -> [(start_s, dur_s, zoom, x, y), ...] where x, y are in the
app's own pixels (CSS px of the recorded page) and zoom 1 shows the whole window with its backdrop."""
import argparse, importlib, json, math, os, shutil, subprocess, sys
from PIL import Image, ImageDraw, ImageFilter

FF = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "renderer", "node_modules", "@remotion", "compositor-darwin-arm64", "ffmpeg")

a = argparse.ArgumentParser()
a.add_argument("dir"); a.add_argument("out"); a.add_argument("scene")
a.add_argument("--width", type=int, default=1200); a.add_argument("--fps", type=int, default=25)
a.add_argument("--start", type=float, default=0); a.add_argument("--end", type=float, default=0)
a.add_argument("--hold", type=float, default=0.0)
a.add_argument("--colors", type=int, default=200)
a.add_argument("--quality", type=int, default=72)
a.add_argument("--still", type=float, default=-1, help="write one PNG at this time instead of a GIF")
o = a.parse_args()
o.dir = os.path.abspath(o.dir)

meta = json.load(open(os.path.join(o.dir, "times.json")))
t_first = meta["times"][0][1]
frames = [(f, t - t_first) for f, t in meta["times"] if f != "END"]
end_rec = meta["times"][-1][1] - t_first
length = (o.end or end_rec) - o.start
marks = {}
for name, t, x, y in meta.get("marks", []):
    marks[name] = (t - t_first - o.start, x, y)

first = Image.open(os.path.join(o.dir, frames[0][0]))
FW, FH = first.size
S = FW / meta["w"]                       # frame pixels per CSS px
PAD = round(FW * 0.075)                  # backdrop around the window
CW, CH = FW + 2 * PAD, FH + 2 * PAD
R = round(13 * S)                        # the window's corner radius

# the backdrop: near-black with a soft cool glow behind the window, and the window's shadow, drawn once
bg = Image.new("RGB", (CW, CH), (7, 7, 9))
glow = Image.new("L", (CW, CH), 0)
ImageDraw.Draw(glow).ellipse([CW * 0.12, CH * 0.05, CW * 0.88, CH * 1.05], fill=60)
glow = glow.filter(ImageFilter.GaussianBlur(CW * 0.12))
bg = Image.composite(Image.new("RGB", (CW, CH), (40, 44, 58)), bg, glow)
shadow = Image.new("L", (CW, CH), 0)
ImageDraw.Draw(shadow).rounded_rectangle([PAD, PAD + 18 * S, PAD + FW, PAD + FH + 18 * S], R, fill=150)
shadow = shadow.filter(ImageFilter.GaussianBlur(28 * S))
bg = Image.composite(Image.new("RGB", (CW, CH), (0, 0, 0)), bg, shadow)
mask = Image.new("L", (FW, FH), 0)
ImageDraw.Draw(mask).rounded_rectangle([0, 0, FW - 1, FH - 1], R, fill=255)
rim = Image.new("RGBA", (FW, FH), (0, 0, 0, 0))
ImageDraw.Draw(rim).rounded_rectangle([0, 0, FW - 1, FH - 1], R, outline=(255, 255, 255, 26), width=max(1, round(S)))


def bezier(p1x, p1y, p2x, p2y):
    """CSS cubic-bezier(p1x, p1y, p2x, p2y) as a function of t in [0, 1]."""
    def at(t, a1, a2):
        return 3 * (1 - t) ** 2 * t * a1 + 3 * (1 - t) * t * t * a2 + t ** 3
    def f(x):
        if x <= 0: return 0.0
        if x >= 1: return 1.0
        lo, hi = 0.0, 1.0
        for _ in range(40):
            mid = (lo + hi) / 2
            if at(mid, p1x, p2x) < x: lo = mid
            else: hi = mid
        return at((lo + hi) / 2, p1y, p2y)
    return f


EASE = bezier(0.65, 0, 0.25, 1)          # slow out, long soft landing


def camera_at(keys, t):
    """keys: [(start, dur, zoom, x, y)] in time order, x/y in canvas px. Zoom eases in log space, so a zoom in and a
    zoom out feel the same speed."""
    z, x, y = keys[0][2], keys[0][3], keys[0][4]
    for start, dur, kz, kx, ky in keys[1:]:
        if t <= start:
            break
        e = EASE(min(1.0, (t - start) / dur)) if dur > 0 else 1.0
        z = math.exp(math.log(z) + (math.log(kz) - math.log(z)) * e)
        x, y = x + (kx - x) * e, y + (ky - y) * e
    return z, x, y


sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
scene = getattr(importlib.import_module("scenes"), o.scene)
keys = [(s, d, z, PAD + x * S, PAD + y * S) for s, d, z, x, y in scene(marks, length, meta["w"], meta["h"])]

OW = o.width
OH = round(OW * CH / CW / 2) * 2


def frame_at(t):
    src = frames[0][0]
    for f, ft in frames:
        if ft - o.start <= t: src = f
        else: break
    return src


def render(t, src_cache={}):
    src = frame_at(t)
    if src not in src_cache:
        src_cache.clear()
        im = Image.open(os.path.join(o.dir, src)).convert("RGB")
        c = bg.copy(); c.paste(im, (PAD, PAD), mask); c.paste(rim, (PAD, PAD), rim)
        src_cache[src] = c
    c = src_cache[src]
    z, x, y = camera_at(keys, t)
    vw, vh = CW / z, CH / z
    x = min(max(x, vw / 2), CW - vw / 2); y = min(max(y, vh / 2), CH - vh / 2)
    box = (x - vw / 2, y - vh / 2, x + vw / 2, y + vh / 2)
    return c.resize((OW, OH), Image.LANCZOS, box=box)


if o.still >= 0:
    render(o.still).save(o.out); print(o.out); sys.exit()

n = int((length + o.hold) * o.fps)
if o.out.endswith(".webp"):
    # animated WebP: full colour, and motion costs far less than in a GIF
    ims = [render(min(i / o.fps, length - 0.001)) for i in range(n)]
    # every frame whole (kmax=1: each one a key frame), with no see-through patches laid over the frame before: a
    # frame that is only the changed patch, transparent elsewhere, is drawn with black squares by some players
    # (Safari's, macOS's)
    ims[0].save(o.out, save_all=True, append_images=ims[1:], duration=round(1000 / o.fps), loop=0, quality=o.quality,
                method=5, kmin=0, kmax=1, allow_mixed=False)
    print(o.out, "%.1f MB" % (os.path.getsize(o.out) / 1e6), "%.1f s" % (n / o.fps), "%dx%d" % (OW, OH))
    sys.exit()
tmp = os.path.join(o.dir, "film"); shutil.rmtree(tmp, ignore_errors=True); os.makedirs(tmp)
for i in range(n):
    render(min(i / o.fps, length - 0.001)).save(os.path.join(tmp, "%05d.png" % i), compress_level=1)
env = dict(os.environ, DYLD_LIBRARY_PATH=os.path.dirname(FF))
vf = ("split[a][b];[a]palettegen=max_colors=%d:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" % o.colors)
subprocess.run([FF, "-hide_banner", "-loglevel", "error", "-y", "-framerate", str(o.fps), "-i", os.path.join(tmp, "%05d.png"),
                "-filter_complex", vf, "-loop", "0", o.out], check=True, env=env)
print(o.out, "%.1f MB" % (os.path.getsize(o.out) / 1e6), "%.1f s" % (n / o.fps), "%dx%d" % (OW, OH))
