"""Paths, atomic file I/O, write-confinement, and lock-file helpers for rbxkit."""
import contextlib, json, os, re, sys, time

VERSION = "3.0.40"
UPDATE_REPO = "aprilfridae/fridae"
FORMER_REPO = "aprilfridae/fridae-studios"
UPDATE_PUBKEY = ""

FROZEN = bool(getattr(sys, "frozen", False))
if FROZEN:
    KIT = SRC = getattr(sys, "_MEIPASS", os.path.dirname(sys.executable))
    HOME_DIR = os.path.join(os.path.expanduser("~"), "Documents", "Fridae Studios")
else:
    SRC = os.path.dirname(os.path.abspath(__file__))
    KIT = HOME_DIR = os.path.dirname(SRC)

WORK = os.environ.get("RBXKIT_WORK") or os.path.join(HOME_DIR, "work")
CONFIG = _CONFIG_AT_START = os.path.join(HOME_DIR, "config.json")
KNOWLEDGE_DIR = _KNOWLEDGE_AT_START = os.path.join(HOME_DIR, "Knowledge")
BIBLE, OLD_BIBLE = "PROJECT.md", "GAME.md"
STUDIO_HERE = sys.platform in ("win32", "darwin")
NO_STUDIO_HERE = ("Roblox Studio isn't available on Linux. Everything that doesn't need Studio "
                  "(projects, chats, Rojo files, Blender, textures, promos) still works.")

def is_manager():
    """Whether this chat is a project's manager's: the user talks to it, and it hands the work out."""
    return (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip() == "manager"

def plugin_enabled(name, option=None):
    """Read the host's atomic snapshot on each call, including in kept MCP workers."""
    try:
        with open(os.path.join(WORK, "official-plugins.json"), encoding="utf-8") as f:
            data = json.load(f)
        if data.get("schema") != 1 or data["installs"].get(name) != "on":
            return False
        if option == "publishing":
            return data.get("paused") is False
        return option is None or data["options"].get(option) is True
    except FileNotFoundError:
        return True  # CLI with a pre-plugin host
    except (ValueError, OSError, KeyError, AttributeError, TypeError):
        return False

def knowledge_dir():
    return KNOWLEDGE_DIR if KNOWLEDGE_DIR != _KNOWLEDGE_AT_START else os.path.join(HOME_DIR, "Knowledge")

def config_file():
    return CONFIG if CONFIG != _CONFIG_AT_START else os.path.join(HOME_DIR, "config.json")

def setting(key, default=None):
    data = read_json(config_file())
    return data[key] if isinstance(data, dict) and key in data else default

def bible_path(project):
    if not project:
        return None
    return next((p for n in (BIBLE, OLD_BIBLE) if os.path.isfile(p := os.path.join(project, n))), None)

def _cli_exe():
    folder = os.path.dirname(sys.executable)
    return next((p for n in ("fridae-cli.exe", "fridae-cli", "rbxkit-cli.exe")
                 if os.path.exists(p := os.path.join(folder, n))), sys.executable)

def cli(args):
    return ([_cli_exe(), "--rbx"] if FROZEN else [sys.executable, os.path.join(SRC, "rbx.py")]) + list(args)

def mcp_command():
    return [_cli_exe(), "--mcp"] if FROZEN else [sys.executable, os.path.join(SRC, "rbxkit_mcp.py")]

# The system's own bundle of trusted certificates, the first that exists winning: macOS, Arch, Alpine and Fedora;
# Debian, Ubuntu and Gentoo; Fedora and RHEL; RHEL and CentOS; openSUSE.
CA_BUNDLES = ("/etc/ssl/cert.pem", "/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt",
              "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem", "/etc/ssl/ca-bundle.pem")
_HASHED_CERT = re.compile(r"[0-9a-f]{8}\.\d+")

def _certifi_bundle():
    try:
        import certifi
        return certifi.where()
    except Exception:  # not in this build, or its file is gone
        return None

def _has_certificates(paths):
    """Whether OpenSSL's own places hold a certificate: a file with something in it, or a folder of hashed names
    (9d04f354.0) the way OpenSSL looks them up."""
    try:
        if paths.cafile and os.path.getsize(paths.cafile) > 0:
            return True
        return bool(paths.capath) and any(_HASHED_CERT.fullmatch(n) for n in os.listdir(paths.capath))
    except OSError:
        return False

def trust_certificates(bundles=CA_BUNDLES):
    """Give this program's HTTPS a list of trusted certificates when its own OpenSSL has none; returns the file chosen
    (None when nothing was needed or nothing was found).

    The app's Python carries the OpenSSL it was built with, and that looks for certificates only where the build
    machine kept them: the build Python's own folder on a Mac (python.org's is filled only by "Install Certificates"),
    Debian's /usr/lib/ssl in the Linux build. On any other Mac, and on Arch or CachyOS, every download failed with
    CERTIFICATE_VERIFY_FAILED (2026-12-12: the speech model, on a Mac). The system's own bundle comes first, kept
    current by its updates; certifi, inside the app, after it. SSL_CERT_FILE goes in the environment because OpenSSL
    reads it each time an HTTPS check starts, in this process and in the programs it starts. A SSL_CERT_FILE or
    SSL_CERT_DIR already set is the user's choice, and Windows is left alone: Python reads its certificate store."""
    if sys.platform == "win32" or os.environ.get("SSL_CERT_FILE") or os.environ.get("SSL_CERT_DIR"):
        return None
    try:
        import ssl  # every tool starts here: a Python without it must still start
    except ImportError:
        return None
    if _has_certificates(ssl.get_default_verify_paths()):
        return None
    for f in (*bundles, _certifi_bundle()):
        try:
            if f and os.path.isfile(f) and os.path.getsize(f) > 0:
                os.environ["SSL_CERT_FILE"] = f
                return f
        except OSError:
            continue
    return None

def sha256_of(path):
    import hashlib
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()

def download(url, dest, error, what, stopped, agent, on_fraction=None, timeout=60):
    """Fetches `url` to `dest`, which appears only when all of it is there. A failure raises `error` in words: `what`
    could not be downloaded, or `stopped` (the start of that sentence) stopped early."""
    import http.client, urllib.error, urllib.request
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    part = dest + ".part"
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": agent}), timeout=timeout) as r, open(part, "wb") as f:
            total, got = int(r.headers.get("Content-Length") or 0), 0
            for chunk in iter(lambda: r.read(1 << 20), b""):
                f.write(chunk)
                got += len(chunk)
                if on_fraction and total:
                    on_fraction(min(1.0, got / total))
        if total and got != total:
            raise error("%s stopped early (%d of %d bytes). Try again." % (stopped, got, total))
        replace(part, dest)
    except BaseException as e:
        rm_quiet(part)
        if isinstance(e, (urllib.error.URLError, http.client.HTTPException, OSError, ValueError)) and not isinstance(e, error):
            raise error("Could not download %s: %s. Check the internet connection and try again." % (what, e))
        raise

def studio_content_dir(platform=None, env=None):
    import glob
    platform, env = platform or sys.platform, os.environ if env is None else env
    if platform == "darwin":
        content = "/Applications/RobloxStudio.app/Contents/Resources/content"
        return content if os.path.isdir(content) else None
    if platform != "win32" or not env.get("LOCALAPPDATA"):
        return None
    base = os.path.join(env["LOCALAPPDATA"], "Roblox", "Versions")
    hits = [d for d in glob.glob(os.path.join(base, "*")) if os.path.exists(os.path.join(d, "RobloxStudioBeta.exe"))]
    return os.path.join(max(hits, key=os.path.getmtime), "content") if hits else None

def no_window():
    return 0x08000000 if os.name == "nt" else 0

class KitError(Exception):
    """User- or agent-facing error printed without a traceback."""

def rm_quiet(path):
    with contextlib.suppress(OSError):
        os.remove(path)

def read_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError, UnicodeDecodeError):
        return default
    return default if default is not None and not isinstance(data, type(default)) else data

def replace(src, dst, wait=2.0):
    if os.name != "nt":
        return os.replace(src, dst)
    deadline = time.monotonic() + wait
    while True:
        try:
            return os.replace(src, dst)
        except PermissionError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.01)

def _atomic_to(path, write_fn):
    parent = os.path.dirname(os.path.abspath(path))
    if parent:
        os.makedirs(parent, exist_ok=True)
    tmp = "%s.%d.%s.tmp" % (path, os.getpid(), os.urandom(4).hex())
    try:
        write_fn(tmp)
        replace(tmp, path)
    except BaseException:
        rm_quiet(tmp)
        raise

def save_image(img, path, fmt="PNG", **kw):
    """Save a picture whole or not at all."""
    _atomic_to(path, lambda tmp: img.save(tmp, format=fmt, **kw))

def say(line=""):
    print(line, flush=True)

def fill(text):
    """A guide's text with the kit's own folder in it."""
    return text.replace("{{RBXKIT}}", SRC.replace("\\", "/")).replace("{{RBXKIT_WIN}}", SRC)


def write_atomic(path, data, newline=None):
    def _write(tmp):
        mode = "wb" if isinstance(data, bytes) else "w"
        kw = {} if isinstance(data, bytes) else {"encoding": "utf-8", "newline": newline}
        with open(tmp, mode, **kw) as f:
            f.write(data)
    _atomic_to(path, _write)

def copy_atomic(src, dst):
    import shutil
    _atomic_to(dst, lambda tmp: shutil.copyfile(src, tmp))

def write_json(path, data, **options):
    write_atomic(path, json.dumps(data, **options))

# ------------------------------------------------------------------ write confinement
CASE_BLIND = sys.platform in ("win32", "darwin")
APP_FILES = ("processes.json", "usage.jsonl", "limits.json", "official-plugins.json")
APP_FOLDERS = (
    "steer", "processes", "chats", "texture-requests",
    "agent-tools", "before-undo", "tool-pictures", "tool-jobs", "antigravity", ".agents",
    "promo-cards", "no-browser",
)
PROJECT_PROTECTED = (".git", ".agents", ".claude", ".cursor", ".codex", ".opencode", ".mcp.json", "opencode.json")

def _folded(path):
    p = os.path.normcase(os.path.realpath(path))
    return p.casefold() if CASE_BLIND else p

def is_inside(path, root):
    if not path or not root or "\0" in str(path):
        return False
    try:
        p, r = _folded(path), _folded(root)
        return os.path.commonpath([p, r]) == r
    except (ValueError, OSError):
        return False

def project_dir():
    p = (os.environ.get("RBXKIT_PROJECT") or "").strip()
    return p if p and os.path.isdir(p) else None

def write_roots():
    proj = project_dir()
    return [WORK, proj] if proj else [WORK]

def protected_places():
    places = [os.path.join(WORK, n) for n in APP_FILES + APP_FOLDERS + ("studio.lock",)]
    return places + [os.path.join(r, n) for r in write_roots() for n in PROJECT_PROTECTED]

def confine(path, *roots):
    roots = [r for r in roots if r]
    if not roots:
        raise KitError("There is no folder this may be written in.")
    raw = str(path or "")
    if not raw.strip() or "\0" in raw:
        raise KitError("That is not a place a file can be written.")
    full = raw if os.path.isabs(raw) else os.path.join(roots[0], raw)
    if not any(is_inside(full, r) for r in roots):
        raise KitError('"%s" is outside the folders this tool may write in (%s). Give a place inside one of them.'
                       % (raw[:200], ", ".join(os.path.realpath(r) for r in roots)))
    f = _folded(full)
    for r in roots:
        if is_inside(full, r) and ".git" in os.path.relpath(f, _folded(r)).split(os.sep):
            raise KitError('"%s" is inside a .git folder, which git keeps for itself, so nothing is written there. Give another place.' % raw[:200])
    for place in protected_places():
        if is_inside(full, place):
            raise KitError('"%s" is a place the app keeps for itself (%s), so nothing is written there. Give another place.'
                           % (raw[:200], os.path.basename(place)))
    return os.path.realpath(full)

def slurp(path, binary=False, encoding="utf-8"):
    with open(path, "rb" if binary else "r", encoding=None if binary else encoding) as f:
        return f.read()

def truthy(value):
    if isinstance(value, str):
        return value.strip().lower() in ("true", "1", "yes", "y", "on")
    return value is True or (isinstance(value, (int, float)) and not isinstance(value, bool) and value == 1)

def plain_name(name, fallback="file", keep=80):
    base = os.path.basename(str(name or "").replace("\\", "/"))
    return re.sub(r"[^\w .-]+", "", base).strip(" .")[:keep].strip(" .") or fallback

# ------------------------------------------------------------------ lock files
LOCK_UNREFRESHED, _BOOT, _START, _NICED = 300.0, False, {}, False

def _win_proc_handle(pid):
    import ctypes
    k = ctypes.windll.kernel32
    return ctypes, k, k.OpenProcess(0x1000, False, pid)

def pid_alive(pid):
    if not isinstance(pid, int) or pid <= 0:
        return False
    if os.name == "nt":
        ctypes, k, h = _win_proc_handle(pid)
        if not h:
            return k.GetLastError() == 5
        try:
            code = ctypes.c_ulong()
            return bool(k.GetExitCodeProcess(h, ctypes.byref(code))) and code.value == 259
        finally:
            k.CloseHandle(h)
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except OSError:
        return True

def boot_time():
    global _BOOT
    if _BOOT is not False:
        return _BOOT
    _BOOT = None
    try:
        if sys.platform == "darwin":
            import ctypes, ctypes.util
            libc = ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)
            tv = (ctypes.c_int64 * 2)()
            size = ctypes.c_size_t(ctypes.sizeof(tv))
            if libc.sysctlbyname(b"kern.boottime", ctypes.byref(tv), ctypes.byref(size), None, 0) == 0:
                _BOOT = int(tv[0])
        elif os.name == "nt":
            import ctypes
            ctypes.windll.kernel32.GetTickCount64.restype = ctypes.c_uint64
            _BOOT = int(time.time() - ctypes.windll.kernel32.GetTickCount64() / 1000.0)
        else:
            with open("/proc/stat", encoding="ascii") as f:
                for line in f:
                    if line.startswith("btime "):
                        _BOOT = int(line.split()[1])
    except (OSError, ValueError, AttributeError):
        _BOOT = None
    return _BOOT

def proc_start(pid):
    try:
        if sys.platform == "darwin":
            import ctypes, ctypes.util
            libc = ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)
            buf, size = ctypes.create_string_buffer(1024), ctypes.c_size_t(1024)
            mib = (ctypes.c_int * 4)(1, 14, 1, pid)
            if libc.sysctl(mib, 4, buf, ctypes.byref(size), None, 0) != 0 or size.value < 16:
                return None
            sec, usec = int.from_bytes(buf.raw[0:8], sys.byteorder), int.from_bytes(buf.raw[8:12], sys.byteorder)
            return "%d.%06d" % (sec, usec) if sec else None
        if os.name == "nt":
            ctypes, k, h = _win_proc_handle(pid)
            if not h:
                return None
            try:
                times = (ctypes.c_uint64 * 4)()
                ok = k.GetProcessTimes(h, *(ctypes.byref(times, i) for i in (0, 8, 16, 24)))
                return str(times[0]) if ok else None
            finally:
                k.CloseHandle(h)
        with open("/proc/%d/stat" % pid, encoding="ascii", errors="replace") as f:
            return f.read().rsplit(")", 1)[1].split()[19]
    except (OSError, ValueError, IndexError, AttributeError):
        return None

def _lock_text(pid, token):
    if pid not in _START:
        _START[pid] = proc_start(pid)
    parts = ["%d" % pid, token]
    if boot_time() is not None:
        parts.append("boot=%d" % boot_time())
    if _START[pid]:
        parts.append("start=%s" % _START[pid])
    return " ".join(parts)

def lock_info(path):
    out = {"pid": None, "boot": None, "start": None}
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            words = f.read(400).split()
    except OSError:
        return out
    if words:
        try:
            out["pid"] = int(words[0])
        except ValueError:
            return out
    for w in words[2:]:
        key, _, value = w.partition("=")
        if key == "boot":
            with contextlib.suppress(ValueError):
                out["boot"] = int(value)
        elif key == "start" and value:
            out["start"] = value
    return out

def take_lock(path):
    mine = _lock_text(os.getpid(), os.urandom(8).hex())
    try:
        fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except (FileExistsError, PermissionError):
        return None
    try:
        os.write(fd, (mine + "\n").encode("utf-8"))
    finally:
        os.close(fd)
    return mine

def lock_is_stale(path, stale):
    info = lock_info(path)
    try:
        age = time.time() - os.stat(path).st_mtime
    except OSError:
        return False
    pid = info["pid"]
    if pid is None:
        return age > stale
    if not pid_alive(pid):
        return True
    now_boot = boot_time()
    if info["boot"] is not None and now_boot is not None and abs(info["boot"] - now_boot) > 5:
        return True
    if info["start"] and (now_start := proc_start(pid)) is not None:
        return now_start != info["start"]
    return age > LOCK_UNREFRESHED

def free_lock(path, mine):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            if f.read(200).strip() != mine:
                return
    except OSError:
        return
    deadline = time.monotonic() + 2.0
    while True:
        try:
            os.remove(path)
            return
        except PermissionError:
            if os.name != "nt" or time.monotonic() > deadline:
                return
            time.sleep(0.005)
        except OSError:
            return

def break_lock_if(path, is_stale, rewrite=None):
    side = path + ".breaking"
    try:
        fd = os.open(side, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError:
        with contextlib.suppress(OSError):
            if time.time() - os.stat(side).st_mtime > 10:
                os.remove(side)
        return False
    except OSError:
        return False
    os.close(fd)
    try:
        def text():
            try:
                with open(path, encoding="utf-8", errors="replace") as f:
                    return f.read(200)
            except OSError:
                return None
        before = text()
        if before is None or not is_stale(path) or text() != before:
            return False
        try:
            os.remove(path) if rewrite is None else write_atomic(path, rewrite)
        except OSError:
            return False
        return True
    finally:
        rm_quiet(side)

def break_stale(path, stale):
    return break_lock_if(path, lambda p: lock_is_stale(p, stale))

def wait_lock(path, wait, stale, busy):
    deadline = time.time() + wait
    while True:
        if mine := take_lock(path):
            return mine
        if lock_is_stale(path, stale) and break_stale(path, stale):
            continue
        if time.time() > deadline:
            raise busy
        time.sleep(0.02)

@contextlib.contextmanager
def locked(path, wait, stale, busy):
    if parent := os.path.dirname(path):
        os.makedirs(parent, exist_ok=True)
    mine = wait_lock(path, wait, stale, busy)
    try:
        yield
    finally:
        free_lock(path, mine)

def path_sig(path, with_size=False):
    try:
        st = os.stat(path)
        return (st.st_ino, st.st_mtime_ns, st.st_ctime_ns, st.st_size) if with_size else (st.st_ino, st.st_mtime_ns, st.st_ctime_ns)
    except OSError:
        return None

def scandir_sorted(folder):
    try:
        with os.scandir(folder) as it:
            return sorted(((e.name, e) for e in it), key=lambda x: x[0])
    except OSError:
        return []

def lower_priority(qos=True):
    global _NICED
    if os.name == "posix":
        if not _NICED:
            _NICED = True
            with contextlib.suppress(OSError):
                os.nice(10)
        if qos and sys.platform == "darwin":
            with contextlib.suppress(Exception):
                import ctypes
                ctypes.CDLL(None).pthread_set_qos_class_self_np(ctypes.c_uint(0x11), ctypes.c_int(0))
    elif os.name == "nt" and not _NICED:
        _NICED = True
        with contextlib.suppress(Exception):
            import ctypes
            ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x00004000)
