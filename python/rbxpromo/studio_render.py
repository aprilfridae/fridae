"""Isolated, cancellable local rendering of original scenes."""
import contextlib
import json
import os
import queue
import signal
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import rbxpaths
import rbxpromo
from rbxpromo import engine
from rbxpromo.recipe import validate, RecipeError


_active = set()
_gate = threading.Lock()
track = rbxpromo.track  # set by the stdio server before this is first loaded


@contextlib.contextmanager
def _registered(proc):
    notify = track
    with _gate:
        _active.add(proc)
    try:
        if notify:
            notify("+", proc.pid)
        yield
    finally:
        with _gate:
            _active.discard(proc)
        if notify:
            notify("-", proc.pid)


def shutdown():
    with _gate:
        children = list(_active)
    for child in children:
        with contextlib.suppress(OSError, subprocess.SubprocessError):
            if child.poll() is None:
                _stop(child)


def _stop(proc):
    if os.name == "nt":
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], stdin=subprocess.DEVNULL,
                       capture_output=True, timeout=10, creationflags=rbxpaths.no_window())
    else:
        # Remotion traps SIGTERM to close its detached Chrome group.
        try:
            os.killpg(proc.pid, signal.SIGTERM)
            proc.wait(timeout=.25)
        except (ProcessLookupError, subprocess.TimeoutExpired):
            pass
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    if proc.poll() is None:
        proc.kill()
    proc.wait()


def _tree_rss(pid):
    """Include browser processes even though Remotion gives them their own process group."""
    if not os.path.isdir("/proc/self/task"):
        return None
    todo, seen, kb = [pid], set(), 0
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        try:
            root = Path("/proc") / str(current)
            for line in (root / "status").read_text(errors="replace").splitlines():
                if line.startswith("VmRSS:"):
                    kb += int(line.split()[1])
            for thread in (root / "task").iterdir():
                try:
                    todo.extend(map(int, (thread / "children").read_text().split()))
                except OSError:
                    pass
        except OSError:
            pass  # a short-lived encoder exited between samples
    return kb / 1024


def run(cmd, *, timeout=600, cancelled=lambda: False, progress=None, memory_mb=3072):
    start = time.monotonic()
    messages = queue.Queue()
    peak, sample_at = 0, start
    final = None

    def drain(stream):
        try:
            for line in stream:
                if line.startswith("{"):
                    try:
                        msg = json.loads(line)
                        if isinstance(msg, dict):
                            messages.put(msg)
                    except ValueError:
                        pass
        finally:
            messages.put(None)

    with tempfile.TemporaryFile() as log:
        with subprocess.Popen(cmd, env=engine.node_env(), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=log, text=True, encoding="utf-8", errors="replace",
                              start_new_session=os.name == "posix", creationflags=rbxpaths.no_window()) as proc, _registered(proc):
            reader = threading.Thread(target=drain, args=(proc.stdout,), daemon=True)
            reader.start()
            eof = False
            try:
                while not eof or proc.poll() is None:
                    if cancelled():
                        raise RuntimeError("Render cancelled.")
                    if time.monotonic() >= sample_at:
                        peak = max(peak, _tree_rss(proc.pid) or 0)
                        if peak > memory_mb:
                            raise RuntimeError(f"Render memory budget exceeded ({memory_mb} MiB). Reduce scene complexity.")
                        sample_at = time.monotonic() + .5
                    if time.monotonic() - start > timeout:
                        raise RuntimeError("Render deadline exceeded.")
                    try:
                        msg = messages.get(timeout=.15)
                    except queue.Empty:
                        continue
                    if msg is None:
                        eof = True
                    elif "ok" in msg:
                        final = msg
                    elif progress and "progress" in msg:
                        progress(float(msg["progress"]))
            finally:
                if proc.poll() is None:
                    _stop(proc)
                reader.join(3)
        if proc.returncode or not final or not final.get("ok"):
            log.seek(max(0, log.tell()-1200))
            raise RuntimeError((final or {}).get("error") or log.read().decode("utf8", "replace")
                               or f"Renderer exited with status {proc.returncode}.")
        if peak:
            final["peakMemoryMB"] = round(peak, 1)
        final["renderSeconds"] = round(time.monotonic() - start, 2)
        return final


def render(recipe, folder, mode, cancelled, progress=None):
    folder = Path(folder).resolve()
    problems = validate(recipe, str(folder))
    if problems:
        raise RecipeError(problems)
    src = folder / "promo.json"
    rbxpaths.write_json(str(src), recipe, indent=2, ensure_ascii=False)
    # The original diagram renderer accepts narration only. Mix the approved
    # generated assets locally after rendering, before quality checks.
    audio=recipe.get("audio",{})
    effects,music=audio.get("effects"),audio.get("music")
    if effects or music:
        src=folder/"render.json"
        stripped={k:v for k,v in audio.items() if k not in ("music","effects")}
        rbxpaths.write_json(str(src),dict(recipe,audio=stripped),indent=2,ensure_ascii=False)
    script = os.path.join(engine.engine_dir(), "renderer", "scripts", "render.mjs")
    args = [str(src), "-" if mode == "storyboard" else str(folder / "promo.mp4"),
            "--layout", str(folder / "layout.json"), "--still", "0.5", str(folder / "cover.jpg")]
    if mode != "export":
        args.append("--preview")
    if mode == "storyboard":
        args.append("--storyboard")
    result = run(engine.node_cmd("--max-old-space-size=1024", script, *args), cancelled=cancelled, progress=progress)
    if (effects or music) and mode!="storyboard":
        from rbxpromo.soundtrack import mix_effects
        from rbxpromo.recipe import recipe_duration
        mix_effects(folder/"promo.mp4",effects or [],recipe_duration(recipe),music)
    return {k: result[k] for k in ("duration", "renderSeconds", "peakMemoryMB") if k in result}
