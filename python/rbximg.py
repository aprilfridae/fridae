"""Image helpers: cut an icon out of an icon-booth screenshot.

  rbx.py icon <screenshot.jpg> --name Sword [--size 512] [--folder icons/Weapons]
"""
import json, os, secrets, sys

import rbxpaths
from rbxpaths import KIT, WORK

_WORK_AT_START = WORK
MIN_SIZE, MAX_SIZE = 16, 4096   # pixels a side an icon may be made at
IMAGE_EXT = (".png", ".jpg", ".jpeg", ".webp")


def _work():
    return WORK if WORK != _WORK_AT_START else rbxpaths.WORK


def _confine_input(src):
    roots = list(dict.fromkeys([_work()] + rbxpaths.write_roots()))
    try:
        real = rbxpaths.confine(src, *roots)
    except rbxpaths.KitError:
        import rbximage
        real = rbximage.source_file(src)
    if not real.lower().endswith(IMAGE_EXT):
        raise rbxpaths.KitError("Only an image file can be cut as an icon (.png, .jpg, .jpeg or .webp).")
    if not os.path.isfile(real):
        raise rbxpaths.KitError("There is no such image file: %s" % str(src)[:200])
    return real


def _save_image_atomic(img, path, fmt, **kw):
    tmp = "%s.%d.%s.tmp" % (path, os.getpid(), secrets.token_hex(4))
    try:
        img.save(tmp, format=fmt, **kw)
        rbxpaths.replace(tmp, path)
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


def cut_icon(src, out, size=512, pad=0.04):
    import numpy as np
    from PIL import Image
    size = int(size)
    if not MIN_SIZE <= size <= MAX_SIZE:
        sys.exit("size must be between %d and %d pixels" % (MIN_SIZE, MAX_SIZE))
    real_src = _confine_input(src)
    with Image.open(real_src) as im:
        img = np.asarray(im.convert("RGB")).astype(float)
    r, g, b = img[..., 0], img[..., 1], img[..., 2]
    # magenta key: red and blue high, green low
    keyness = np.clip((np.minimum(r, b) - g) / 255.0, 0, 1)
    key = keyness > 0.55
    if key.mean() < 0.02:
        sys.exit("no key colour found: is the icon booth showing in this screenshot?")
    ys, xs = np.where(key)
    # the booth is the bounding box of the key colour
    y0, y1, x0, x1 = ys.min(), ys.max() + 1, xs.min(), xs.max() + 1
    crop = img[y0:y1, x0:x1]
    k = keyness[y0:y1, x0:x1]
    alpha = np.clip(1.0 - (k - 0.12) / 0.38, 0, 1)
    # remove the magenta spill on edge pixels
    rgb = crop.copy()
    spill = np.clip(np.minimum(rgb[..., 0], rgb[..., 2]) - rgb[..., 1], 0, None) * (alpha < 1)
    rgb[..., 0] -= spill
    rgb[..., 2] -= spill
    ay, ax = np.where(alpha > 0.05)
    if len(ay) == 0:
        sys.exit("the booth is empty: nothing but the key colour")
    rgba = np.dstack([np.clip(rgb, 0, 255), alpha * 255]).astype(np.uint8)
    rgba = rgba[ay.min():ay.max() + 1, ax.min():ax.max() + 1]
    obj = Image.fromarray(rgba, "RGBA")
    inner = int(size * (1 - pad * 2))
    scale = inner / max(obj.size)
    obj = obj.resize((max(1, int(obj.size[0] * scale)), max(1, int(obj.size[1] * scale))), Image.LANCZOS)
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    canvas.paste(obj, ((size - obj.size[0]) // 2, (size - obj.size[1]) // 2), obj)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    _save_image_atomic(canvas, out, "PNG")
    # a preview on a checker so transparency can be judged
    prev = Image.new("RGB", (size, size), (60, 64, 76))
    prev.paste(canvas, (0, 0), canvas)
    prev_path = out[:-4] + "_preview.jpg"
    _save_image_atomic(prev, prev_path, "JPEG", quality=85)
    return {"icon": out, "look_at": prev_path, "source_booth": [int(x1 - x0), int(y1 - y0)]}


def _cmd(a):
    try:
        # inside the app's work folder, whatever folder or name was given
        w = _work()
        out = rbxpaths.confine(os.path.join(w, a.folder, rbxpaths.plain_name(a.name, "icon", 80) + ".png"), w)
        res = cut_icon(a.screenshot, out, a.size)
    except rbxpaths.KitError as e:
        sys.exit(str(e))
    print(json.dumps(res, indent=1))


def register(sub):
    p = sub.add_parser("icon", help="cut a transparent icon out of an icon-booth screenshot")
    p.add_argument("screenshot")
    p.add_argument("--name", required=True)
    p.add_argument("--size", type=int, default=512)
    p.add_argument("--folder", default="icons")
    p.set_defaults(fn=_cmd)
