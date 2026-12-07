"""Video inspection: metadata and frame contact sheets via OpenCV."""
import json, os, sys

import rbxpaths
from rbxpaths import WORK

def imwrite(path, img, params=None):
    import cv2
    ok, buf = cv2.imencode(os.path.splitext(path)[1] or ".png", img, params or [])
    if not ok:
        raise OSError("could not encode the image for " + path)
    try:
        buf.tofile(path)
    except (OSError, ValueError) as e:
        raise OSError("could not write the image %s: %s" % (path, e))
    return path

def imread(path, flags=None):
    import cv2, numpy as np
    try:
        data = np.fromfile(path, np.uint8)
    except (OSError, ValueError) as e:
        raise OSError("could not read the image %s: %s" % (path, e))
    img = cv2.imdecode(data, cv2.IMREAD_COLOR if flags is None else flags) if data.size else None
    if img is None:
        raise OSError("could not decode the image " + path)
    return img

def open_capture(path):
    import cv2
    cap = cv2.VideoCapture(path)
    if not cap.isOpened():
        if os.path.isfile(path):
            raise ValueError("could not open the video %s: the file exists but OpenCV cannot read it (an unsupported "
                             "format, or on Windows letters in the path outside the system code page)" % path)
        raise ValueError("could not open the video %s: the file does not exist" % path)
    return cap

def _open(path):
    import cv2
    try:
        return cv2, open_capture(path)
    except ValueError as e:
        sys.exit(str(e))

def info(path):
    cv2, cap = _open(path)
    try:
        fps, n, fourcc = cap.get(cv2.CAP_PROP_FPS) or 0, int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0), int(cap.get(cv2.CAP_PROP_FOURCC))
        return {"file": path, "width": int(cap.get(cv2.CAP_PROP_FRAME_WIDTH)), "height": int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT)),
                "fps": round(fps, 3), "frames": n, "duration": round(n / fps, 3) if fps else None,
                "codec": "".join(chr((fourcc >> 8 * i) & 0xFF) for i in range(4)).strip(),
                "size_mb": round(os.path.getsize(path) / 1e6, 2)}
    finally:
        cap.release()

def frames(path, start=None, end=None, count=12, cols=4, width=480, out_dir=None, sheet=True):
    meta = info(path)
    cv2, cap = _open(path)
    try:
        fps, dur = meta["fps"] or 30, meta["duration"] or 0
        start, end, count = (0.0 if start is None else max(0.0, start)), (dur if end is None else min(end, dur)), max(1, min(count, 48))
        times = [start + (end - start) * (i + 0.5) / count for i in range(count)] if count > 1 else [start]
        if not out_dir:
            video_root = os.path.join(WORK, "video")
            out_dir = rbxpaths.confine(os.path.join(video_root, rbxpaths.plain_name(os.path.splitext(os.path.basename(path))[0], fallback="video")), video_root)
        os.makedirs(out_dir, exist_ok=True)
        tiles, saved = [], []
        for t in times:
            cap.set(cv2.CAP_PROP_POS_FRAMES, int(round(t * fps)))
            ok, img = cap.read()
            if not ok:
                continue
            img = cv2.resize(img, (width, int(img.shape[0] * width / img.shape[1])), interpolation=cv2.INTER_AREA)
            cv2.rectangle(img, (0, 0), (118, 26), (0, 0, 0), -1)
            cv2.putText(img, "%.2fs" % t, (6, 20), cv2.FONT_HERSHEY_SIMPLEX, 0.6, (255, 255, 255), 2)
            tiles.append(img)
            if not sheet:
                saved.append(imwrite(os.path.join(out_dir, "frame_%07.3f.png" % t), img))
    finally:
        cap.release()
    if not tiles:
        sys.exit("no frames could be read")
    if sheet:
        import numpy as np
        rows = [np.hstack(tiles[i:i + cols] + [np.zeros_like(tiles[0])] * (cols - len(tiles[i:i + cols])))
                for i in range(0, len(tiles), cols)]
        saved.append(imwrite(os.path.join(out_dir, "sheet_%.2f-%.2f.png" % (start, end)), np.vstack(rows)))
    return {"look_at": saved, "times": [round(t, 3) for t in times], "video": meta}

def _cmd(a):
    res = info(a.path) if a.action == "info" else frames(a.path, a.start, a.end, a.count, a.cols, a.width, sheet=not a.separate)
    print(json.dumps(res, indent=1))

def register(sub):
    v = sub.add_parser("video", help="video metadata and frame contact sheets")
    v.add_argument("action", choices=["info", "frames"])
    v.add_argument("path")
    v.add_argument("--start", type=float)
    v.add_argument("--end", type=float)
    v.add_argument("--count", type=int, default=12)
    v.add_argument("--cols", type=int, default=4)
    v.add_argument("--width", type=int, default=480, help="width of each frame in the sheet")
    v.add_argument("--separate", action="store_true", help="write one PNG per frame instead of a sheet")
    v.set_defaults(fn=_cmd)
