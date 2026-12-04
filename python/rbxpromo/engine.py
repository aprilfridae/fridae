"""The promo engine: a portable Node, the Remotion project, a headless browser, the Whisper speech model
(run with @huggingface/transformers) and the voice model, all kept in one folder and installed on first use.

The install is a list of steps. Each finished step is written to .state.json, so an install that
was interrupted (or whose npm step failed) picks up at the step it stopped at instead of starting over.
"""
import hashlib, json, os, platform, shutil, subprocess, sys, tarfile, threading, time, urllib.request, zipfile

import rbxpaths

NODE_MAJOR = "v22."
NODE_FALLBACK = "v22.12.0"  # only used when no version is given
NODE_DIST = "https://nodejs.org/dist"
ASR_MODEL = "onnx-community/whisper-base.en_timestamped"
VOICE_MODEL = "onnx-community/Kokoro-82M-v1.0-ONNX"
STEPS = ["node", "renderer", "browser", "whisper", "voice"]
# measured download sizes in MB per step (node archive; npm packages + Remotion browser; ASR model; voice model)
_SIZE_MB = {"node": 50, "renderer": 395, "browser": 115, "whisper": 76, "voice": 97}


class EngineError(rbxpaths.KitError):
    """The engine is missing a part, or a download or install step failed."""


def app_data_dir(plat=None, env=None, home=None):
    """The system's per-user app data folder for Fridae Studios: never Documents, which iCloud or OneDrive may sync."""
    plat = plat or sys.platform
    env = os.environ if env is None else env
    home = home or os.path.expanduser("~")
    if plat == "darwin":
        return os.path.join(home, "Library", "Application Support", "Fridae Studios")
    if plat == "win32":
        return os.path.join(env.get("LOCALAPPDATA") or os.path.join(home, "AppData", "Local"), "Fridae Studios")
    return os.path.join(env.get("XDG_DATA_HOME") or os.path.join(home, ".local", "share"), "Fridae Studios")


def _tree_size(root):
    """(files, bytes) under root, symlinks counted as entries and not followed."""
    files = size = 0
    for folder, dirs, names in os.walk(root):
        for n in names + [d for d in dirs if os.path.islink(os.path.join(folder, d))]:
            files += 1
            size += os.lstat(os.path.join(folder, n)).st_size
    return files, size


def migrate_engine(old, new):
    """Move an engine left in the old place (Documents/Fridae Studios/engine) to `new` instead of downloading it again.

    Does nothing when there is no old engine or `new` already exists. Across volumes the copy is checked (same
    number of files and bytes) before the old folder is removed; a failed copy leaves the old one as it was.
    Returns True when it moved one."""
    if not os.path.isdir(old) or os.path.lexists(new):
        return False
    os.makedirs(os.path.dirname(new), exist_ok=True)
    try:
        os.rename(old, new)
        return True
    except OSError:
        pass  # another volume: copy, check, then remove
    stage = new + ".moving"
    shutil.rmtree(stage, ignore_errors=True)
    try:
        shutil.copytree(old, stage, symlinks=True)
        if _tree_size(stage) != _tree_size(old):
            raise OSError("the copy does not match")
        os.rename(stage, new)
    except OSError:
        shutil.rmtree(stage, ignore_errors=True)
        return False
    shutil.rmtree(old, ignore_errors=True)
    return True


_migrated = False


def engine_dir():
    """<program folder>/engine from source; when packaged, `engine` in the system's app data folder (moved there
    from Documents/Fridae Studios/engine, where earlier builds put it, the first time it is asked for)."""
    global _migrated
    if not rbxpaths.FROZEN:
        return os.path.join(rbxpaths.KIT, "engine")
    new = os.path.join(app_data_dir(), "engine")
    if not _migrated:
        _migrated = True
        migrate_engine(os.path.join(rbxpaths.HOME_DIR, "engine"), new)
    return new


def _p(*parts):
    return os.path.join(engine_dir(), *parts)


def _source_dir():
    return os.path.join(rbxpaths.KIT, "promo")


# ---------------------------------------------------------------- platform / downloads

def _platform_key(plat=None, machine=None):
    plat = plat or sys.platform
    machine = (machine or platform.machine()).lower()
    arch = {"amd64": "x64", "x86_64": "x64", "x64": "x64", "arm64": "arm64", "aarch64": "arm64"}.get(machine)
    if plat == "win32" and arch == "x64":
        return "win-x64", "zip"
    if plat == "darwin" and arch in ("arm64", "x64"):
        return "darwin-" + arch, "tar.gz"
    # Linux: Node's linux tarballs; Remotion's compositor-linux-*-gnu package (in package-lock.json) brings ffmpeg, and
    # its headless browser has a linux64 build
    if plat.startswith("linux") and arch in ("arm64", "x64"):
        return "linux-" + arch, "tar.gz"
    raise EngineError(f"The promo maker supports Windows 10/11 (64-bit), macOS 12+ and 64-bit Linux, not {plat} on {machine}.")


def node_url(plat=None, machine=None, version=None):
    """Download URL of the Node archive for this platform. install resolves the newest 22.x LTS and passes it."""
    key, ext = _platform_key(plat, machine)
    version = version or NODE_FALLBACK
    return f"{NODE_DIST}/{version}/node-{version}-{key}.{ext}"


def _fetch(url, timeout=60):
    req = urllib.request.Request(url, headers={"User-Agent": "fridae-studios"})
    try:
        return urllib.request.urlopen(req, timeout=timeout)
    except Exception as e:
        raise EngineError(f"Could not download {url}: {e}. Check the internet connection and run install again.")


def _node_release():
    """The newest Node 22 LTS version string, e.g. v22.22.0."""
    with _fetch(f"{NODE_DIST}/index.json") as r:
        index = json.load(r)
    for entry in index:  # newest first
        if entry.get("lts") and str(entry.get("version", "")).startswith(NODE_MAJOR):
            return entry["version"]
    raise EngineError("nodejs.org lists no Node 22 LTS release.")


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_sha256(path, expected):
    """Raise EngineError (and delete the file) unless the file's SHA-256 is the expected one."""
    actual = sha256_of(path)
    if actual.lower() != str(expected).strip().lower():
        try:
            os.remove(path)
        except OSError:
            pass
        raise EngineError(f"Checksum mismatch for {os.path.basename(path)}: the download is corrupt or was altered, "
                          "so it was deleted. Run install again.")


def _download(url, dest, on_fraction=None):
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    part = dest + ".part"
    with _fetch(url) as r, open(part, "wb") as f:
        total = int(r.headers.get("Content-Length") or 0)
        got = 0
        while True:
            chunk = r.read(1 << 20)
            if not chunk:
                break
            f.write(chunk)
            got += len(chunk)
            if on_fraction and total:
                on_fraction(got / total)
    rbxpaths.replace(part, dest)


# ---------------------------------------------------------------- state

def promo_hash(kind="all"):
    """SHA-256 of the promo/ sources (node_modules excluded); kind "lock" hashes only package-lock.json."""
    root = _source_dir()
    h = hashlib.sha256()
    names = []
    for folder, dirs, files in os.walk(root):
        dirs[:] = sorted(d for d in dirs if d != "node_modules")
        names += [os.path.join(folder, f) for f in sorted(files)]
    for path in names:
        rel = os.path.relpath(path, root).replace(os.sep, "/")
        if kind == "lock" and rel != "package-lock.json":
            continue
        h.update(rel.encode() + b"\0")
        with open(path, "rb") as f:
            h.update(f.read())
        h.update(b"\0")
    return h.hexdigest()


def _state():
    data = rbxpaths.read_json(_p(".state.json"))
    return data if isinstance(data, dict) else {}


def _load_state():
    """Finished steps. The renderer counts only while promo/ is unchanged since it was installed."""
    state = _state()
    done = state.get("done")
    done = [s for s in STEPS if isinstance(done, list) and s in done]
    if "renderer" in done:
        try:
            current = promo_hash()
        except OSError:
            current = None
        if state.get("promo_hash") != current:
            done.remove("renderer")
    for step, model in (("whisper", ASR_MODEL), ("voice", VOICE_MODEL)):
        if step in done and not os.path.isdir(_p("hf-cache", *model.split("/"))):
            done.remove(step)  # the model files are gone even though the step was once finished
    if "browser" in done and not os.path.isdir(_p("renderer", "node_modules", ".remotion")):
        done.remove("browser")  # the headless browser lives in node_modules and is gone with it
    return done


def _unmark(step):
    state = _state()
    state["done"] = [x for x in state.get("done", []) if x != step]
    rbxpaths.write_json(_p(".state.json"), state)


def _mark_done(step):
    os.makedirs(engine_dir(), exist_ok=True)
    state = _state()
    done = state.get("done") if isinstance(state.get("done"), list) else []
    if step not in done:
        done.append(step)
    state["done"] = done
    if step == "renderer":
        state["promo_hash"] = promo_hash()
        state["lock_hash"] = promo_hash("lock")
    rbxpaths.write_json(_p(".state.json"), state)


def _node_path():
    exe = _p("node", "node.exe") if os.name == "nt" else _p("node", "bin", "node")
    return exe if os.path.isfile(exe) else None


def _compositor_dir():
    base = _p("renderer", "node_modules", "@remotion")
    if not os.path.isdir(base):
        return None
    for name in sorted(os.listdir(base)):
        if name.startswith("compositor-") and os.path.isdir(os.path.join(base, name)):
            return os.path.join(base, name)
    return None


def status():
    """What is installed: node path, one bool per part, ready, the missing parts in install order, and the download size left."""
    done = _load_state()
    node = _node_path()
    has = {
        "node": node is not None,
        "renderer": "renderer" in done and os.path.isdir(_p("renderer", "node_modules", "remotion")),
        "browser": "browser" in done,
        "whisper": "whisper" in done,
        "voice": "voice" in done,
    }
    missing = [s for s in STEPS if not has[s]]
    return {"node": node, "renderer": has["renderer"], "browser": has["browser"], "whisper": has["whisper"],
            "voice": has["voice"], "ready": not missing, "missing": missing,
            "download_mb": sum(_SIZE_MB[s] for s in missing)}


def require_ready():
    """Raise EngineError naming what is missing unless the whole engine is installed."""
    st = status()
    if not st["ready"]:
        raise EngineError("The promo engine is not fully installed (missing: " + ", ".join(st["missing"]) +
                          f"). Run `python3 -m rbxpromo.engine install` (about {st['download_mb']} MB left to download); "
                          "it continues where it stopped.")


_require_ready = require_ready      # old name


# ---------------------------------------------------------------- running things

def node_env():
    """Environment for every node script run in the engine (PATH, npm cache, Hugging Face cache inside the engine)."""
    env = dict(os.environ)
    node_bin = os.path.dirname(_node_path() or "")
    env["PATH"] = node_bin + os.pathsep + env.get("PATH", "")
    env["HF_HOME"] = _p("hf-cache")  # model downloads stay inside the engine folder
    env["npm_config_cache"] = _p("npm-cache")
    env["npm_config_update_notifier"] = "false"
    env["npm_config_fund"] = "false"
    env["npm_config_audit"] = "false"
    return env


def _run(cmd, cwd, what, ok_marker=None, timeout=1800):
    try:
        r = subprocess.run(cmd, cwd=cwd, env=node_env(), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           text=True, encoding="utf-8", errors="replace", timeout=timeout, creationflags=rbxpaths.no_window())
    except subprocess.TimeoutExpired:
        raise EngineError(f"{what} timed out after {timeout}s. Run install again to retry.")
    except OSError as e:
        raise EngineError(f"{what} could not start: {e}")
    if r.returncode != 0 and not (ok_marker and ok_marker in (r.stdout or "")):
        tail = "\n".join((r.stdout or "").strip().splitlines()[-15:])
        raise EngineError(f"{what} failed (exit {r.returncode}). Run install again to retry.\n{tail}")
    return r.stdout


def _npm_cli(name):
    folder = _p("node", "node_modules") if os.name == "nt" else _p("node", "lib", "node_modules")
    return os.path.join(folder, "npm", "bin", name)


def node_cmd(script, *args):
    """Command line that runs a script with the engine's own Node."""
    node = _node_path()
    if not node:
        raise EngineError("The promo engine has no Node yet. Run `python3 -m rbxpromo.engine install`.")
    return [node, script] + list(args)


def _binary(name):
    require_ready()
    folder = _compositor_dir()
    exe = os.path.join(folder, name + (".exe" if os.name == "nt" else "")) if folder else None
    if not exe or not os.path.isfile(exe):
        raise EngineError(f"{name} was not found in the engine's Remotion compositor package. "
                          "Delete the engine folder's renderer/ and run install again.")
    return exe


def tool_env():
    """Environment for running ffmpeg/ffprobe: on macOS and Linux they find their libav* libraries (beside them in the
    compositor package) only via the loader's path: DYLD_LIBRARY_PATH on a Mac, LD_LIBRARY_PATH on Linux."""
    env = dict(os.environ)
    folder = _compositor_dir()
    if folder and os.name != "nt":  # Windows finds the DLLs beside the program
        var = "DYLD_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"
        env[var] = folder + (os.pathsep + env[var] if env.get(var) else "")
    return env


def ffmpeg():
    return _binary("ffmpeg")


def ffprobe():
    return _binary("ffprobe")


# ---------------------------------------------------------------- install steps

def _step_node(progress):
    version = _node_release()
    key, ext = _platform_key()
    name = f"node-{version}-{key}"
    base = f"{NODE_DIST}/{version}"
    with _fetch(base + "/SHASUMS256.txt") as r:
        sums = r.read().decode("utf-8", "replace")
    expected = next((ln.split()[0] for ln in sums.splitlines() if ln.strip().endswith(f"{name}.{ext}")), None)
    if not expected:
        raise EngineError(f"SHASUMS256.txt for Node {version} has no entry for {name}.{ext}.")
    archive = _p("downloads", f"{name}.{ext}")
    _download(f"{base}/{name}.{ext}", archive, lambda f: progress("node", 0.8 * f))
    verify_sha256(archive, expected)
    progress("node", 0.85)
    stage = _p("node.%d.tmp" % os.getpid())
    shutil.rmtree(stage, ignore_errors=True)
    if ext == "zip":
        with zipfile.ZipFile(archive) as z:
            _extract_zip(z, stage)
    else:
        with tarfile.open(archive) as t:
            _extract_tar(t, stage)
    shutil.rmtree(_p("node"), ignore_errors=True)
    rbxpaths.replace(os.path.join(stage, name), _p("node"))
    shutil.rmtree(stage, ignore_errors=True)
    os.remove(archive)


def _copy_sources():
    src, dst = _source_dir(), _p("renderer")
    if not os.path.isdir(src):
        raise EngineError(f"The promo project is missing from the program files ({src}).")
    os.makedirs(dst, exist_ok=True)
    for entry in os.listdir(src):
        if entry == "node_modules":
            continue
        s, d = os.path.join(src, entry), os.path.join(dst, entry)
        if os.path.isdir(s):
            shutil.rmtree(d, ignore_errors=True)
            shutil.copytree(s, d)
        else:
            shutil.copy2(s, d)


def _step_renderer(progress):
    lock_changed = _state().get("lock_hash") != promo_hash("lock")
    _copy_sources()
    progress("renderer", 0.1)
    if lock_changed or not os.path.isdir(_p("renderer", "node_modules", "remotion")):
        _run(node_cmd(_npm_cli("npm-cli.js"), "ci", "--omit=dev"), _p("renderer"),
             "npm install of the Remotion project")
        _unmark("browser")  # npm ci wipes node_modules, and the headless browser lives in there


def _step_browser(progress):
    cli = os.path.join(_p("renderer"), "node_modules", "@remotion", "cli", "remotion-cli.js")
    _run(node_cmd(cli, "browser", "ensure"), _p("renderer"), "Remotion's headless browser download")


def _step_whisper(progress):
    _run(node_cmd(os.path.join("scripts", "setup-whisper.mjs"), "--warm"), _p("renderer"),
         "speech recognition model download", ok_marker="whisper model ready")  # onnxruntime may abort at exit


def _step_voice(progress):
    _run(node_cmd(os.path.join("scripts", "voice.mjs"), "--warm"), _p("renderer"), "voice model download",
         ok_marker="voice model ready")  # onnxruntime may abort at exit after the model is cached


_STEP_FUNCS = {"node": _step_node, "renderer": _step_renderer, "browser": _step_browser,
               "whisper": _step_whisper, "voice": _step_voice}


def _pid_alive(pid):
    if not isinstance(pid, int) or pid <= 0:
        return False
    if os.name == "nt":
        import ctypes
        k32 = ctypes.windll.kernel32
        handle = k32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle:
            return k32.GetLastError() == 5  # access denied: it exists
        code = ctypes.c_ulong()
        k32.GetExitCodeProcess(handle, ctypes.byref(code))
        k32.CloseHandle(handle)
        return code.value == 259  # STILL_ACTIVE
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def _lock_path():
    return _p(".install.lock")


_LOCK_MINE = None
_LOCK_GUARD = threading.RLock()


def _take_lock():
    """Claim the engine folder for this install: {"pid", "started", "token"} in .install.lock. A lock whose process
    has ended is taken over (moved aside first, so only one install can take it over, and a live one is put back);
    a live one means another install is running."""
    global _LOCK_MINE
    import secrets
    path = _lock_path()
    with _LOCK_GUARD:
        for _ in range(5):
            try:
                fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
            except (FileExistsError, PermissionError):
                held = rbxpaths.read_json(path)
                if not isinstance(held, dict):
                    try:
                        if time.time() - os.path.getmtime(path) < 5:  # just created, not written yet
                            time.sleep(0.5)
                            continue
                    except OSError:
                        time.sleep(0.05)
                        continue
                    held = {}
                if _lock_is_live(held):
                    started = time.strftime("%H:%M", time.localtime(held.get("started") or 0))
                    raise EngineError(f"The promo engine is already being installed (process {held['pid']}, started {started}). "
                                      "Wait for that install to finish, then check again.")
                _break_lock(path)  # left by an install that was stopped
                continue
            token = secrets.token_hex(8)
            with os.fdopen(fd, "w") as f:
                json.dump({"pid": os.getpid(), "started": time.time(), "token": token}, f)
            _LOCK_MINE = token
            return
        raise EngineError(f"Could not claim {path} for the install. Try again.")


def _lock_is_live(held):
    """Whether the lock's contents name an install that is still running: this very install (the token says so, so
    another thread of this process is told apart from it) or another process that is alive."""
    if not isinstance(held, dict):
        return False
    if held.get("pid") == os.getpid():
        with _LOCK_GUARD:
            return bool(_LOCK_MINE) and held.get("token") == _LOCK_MINE
    return _pid_alive(held.get("pid"))


def _break_lock(path):
    """Remove a lock whose process is gone, never a live one another install made in the meantime, and never one so
    new that its owner has not written it yet (the check and the removal are done together, see
    rbxpaths.break_lock_if)."""
    def gone(p):
        held = rbxpaths.read_json(p)
        if not isinstance(held, dict):
            try:
                return time.time() - os.stat(p).st_mtime > 5
            except OSError:
                return False
        return not _lock_is_live(held)
    for _ in range(3):
        try:
            rbxpaths.break_lock_if(path, gone)
            return
        except PermissionError:
            time.sleep(0.05)


def _drop_lock():
    global _LOCK_MINE
    with _LOCK_GUARD:
        held = rbxpaths.read_json(_lock_path())
        if _LOCK_MINE and isinstance(held, dict) and held.get("token") == _LOCK_MINE:   # only while it is still ours
            try:
                os.remove(_lock_path())
            except OSError:
                pass
        _LOCK_MINE = None


def _extract_zip(z, dest):
    """Unpack a zip, refusing any member that would land outside `dest`."""
    for name in z.namelist():
        if os.path.isabs(name) or not rbxpaths.is_inside(os.path.join(dest, name), dest):
            raise EngineError(f"The download holds a file that would be written outside its folder ({name[:80]}), so it was not unpacked.")
    z.extractall(dest)


def _extract_tar(t, dest):
    """Unpack a tar with Python's own safe filter (nothing outside `dest`, no special files, no links that leave it);
    where Python lacks the filter, each member and each link's target is checked here."""
    if hasattr(tarfile, "data_filter"):
        t.extractall(dest, filter="data")
        return
    for m in t.getmembers():
        target = os.path.join(dest, m.name)
        if os.path.isabs(m.name) or not rbxpaths.is_inside(target, dest) or not (m.isfile() or m.isdir() or m.issym() or m.islnk()):
            raise EngineError(f"The download holds a file that would be written outside its folder ({m.name[:80]}), so it was not unpacked.")
        if m.issym() and not rbxpaths.is_inside(os.path.join(os.path.dirname(target), m.linkname), dest):
            raise EngineError(f"The download holds a link that leaves its folder ({m.name[:80]}), so it was not unpacked.")
        if m.islnk() and not rbxpaths.is_inside(os.path.join(dest, m.linkname), dest):
            raise EngineError(f"The download holds a link that leaves its folder ({m.name[:80]}), so it was not unpacked.")
    t.extractall(dest)


def install(progress=None, dry_run=False):
    """Run the install steps that are not done yet. Returns status(), or just the planned step names for dry_run.
    Only one install runs on an engine folder at a time (EngineError if another one holds it)."""
    plan = [s for s in STEPS if s not in _load_state()]
    if dry_run:
        return plan
    os.makedirs(engine_dir(), exist_ok=True)
    _take_lock()
    try:
        return _install(progress)
    finally:
        _drop_lock()


def _install(progress):
    report = progress or (lambda step, fraction: None)
    ran = set()
    ran_any = False
    while True:
        # recomputed after every step: a step can invalidate an earlier one (npm ci removes the browser)
        todo = [s for s in STEPS if s not in _load_state()]
        if not todo:
            break
        step = todo[0]
        if step in ran:
            raise EngineError(f"The {step} step finished but is still not ready. Run install again or delete the engine folder.")
        ran.add(step)
        ran_any = True
        report(step, 0.0)
        _STEP_FUNCS[step](report)
        _mark_done(step)
        report(step, 1.0)
    if ran_any:
        shutil.rmtree(_p("npm-cache"), ignore_errors=True)  # only needed while installing
    return status()


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    cmd = argv[0] if argv else "status"
    try:
        if cmd == "status":
            st = status()
            for k in ("node", "renderer", "browser", "whisper", "voice", "missing", "download_mb"):
                print(f"{k}: {st[k]}")
            print(f"ready: {str(st['ready']).lower()}")
        elif cmd == "install":
            st = status()
            if not st["ready"]:
                print(f"Downloading about {st['download_mb']} MB into {engine_dir()}", flush=True)
            install(lambda step, f: print(f"{step}: {int(f * 100)}%", flush=True) if f in (0.0, 1.0) else None)
            print(f"ready: {str(status()['ready']).lower()}")
        else:
            print("usage: python3 -m rbxpromo.engine status|install")
            return 2
    except EngineError as e:
        print(e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
