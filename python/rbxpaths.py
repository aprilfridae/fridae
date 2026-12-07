"""Where rbxkit keeps things, whether it runs from source or as a packaged .exe.

KIT   read-only program files (blender/, studio/, vault/, rigs/): the repo's top folder when run from source
SRC   the Python tools themselves: the repo's python/ folder from source, KIT in a packaged app
WORK  everything the tools produce; always user-writable
"""
import json, os, sys, time

VERSION = "2.9.2"
UPDATE_REPO = "aprilfridae/fridae"  # where published releases live
FORMER_REPO = "aprilfridae/fridae-studios"  # its name until 2026-12-01: still taken as ours (GitHub forwards it)

FROZEN = bool(getattr(sys, "frozen", False))

if FROZEN:
    KIT = getattr(sys, "_MEIPASS", os.path.dirname(sys.executable))
    SRC = KIT
    # the app is called Fridae; its data folder keeps the old name, Fridae Studios, so nothing moves
    HOME_DIR = os.path.join(os.path.expanduser("~"), "Documents", "Fridae Studios")
else:
    SRC = os.path.dirname(os.path.abspath(__file__))  # <repo>/python
    KIT = os.path.dirname(SRC)
    HOME_DIR = KIT

WORK = os.environ.get("RBXKIT_WORK") or os.path.join(HOME_DIR, "work")
CONFIG = os.path.join(HOME_DIR, "config.json")
_CONFIG_AT_START = CONFIG
KNOWLEDGE_DIR = os.path.join(HOME_DIR, "Knowledge")  # the one Knowledge folder: category folders, skills, notes
_KNOWLEDGE_AT_START = KNOWLEDGE_DIR


def knowledge_dir():
    """<home>/Knowledge. It follows HOME_DIR (tests point HOME_DIR at a temporary folder, and then never write the real
    one) unless KNOWLEDGE_DIR itself was pointed elsewhere; when the app runs the two never differ."""
    if KNOWLEDGE_DIR != _KNOWLEDGE_AT_START:
        return KNOWLEDGE_DIR
    return os.path.join(HOME_DIR, "Knowledge")

def config_file():
    """<home>/config.json, the app's settings. Like knowledge_dir, it follows HOME_DIR unless CONFIG itself was pointed
    elsewhere."""
    if CONFIG != _CONFIG_AT_START:
        return CONFIG
    return os.path.join(HOME_DIR, "config.json")


def setting(key, default=None):
    """One of the app's settings as the settings file holds it, or `default` when it is not set (or the file is
    missing or does not read). The app keeps the guarded ones right in the file (paths.rs `check_settings`)."""
    data = read_json(config_file())
    if not isinstance(data, dict) or key not in data:
        return default
    return data[key]


# A project's own notes file (the project bible). Projects from before the rename have GAME.md; the app renames it to
# PROJECT.md when it opens the project, and until then (or when both exist, PROJECT.md first) it is read as it is.
BIBLE = "PROJECT.md"
OLD_BIBLE = "GAME.md"


def bible_path(project):
    """The project's PROJECT.md, else its GAME.md from before the rename; None when it has neither (or no project)."""
    if not project:
        return None
    for name in (BIBLE, OLD_BIBLE):
        p = os.path.join(project, name)
        if os.path.isfile(p):
            return p
    return None


def _cli_exe():
    """The console program beside the window program in a packaged build."""
    folder = os.path.dirname(sys.executable)
    for name in ("fridae-cli.exe", "fridae-cli", "rbxkit-cli.exe"):
        if os.path.exists(os.path.join(folder, name)):
            return os.path.join(folder, name)
    return sys.executable


def cli(args):
    """Command line that runs the rbx tool with these arguments."""
    if FROZEN:
        return [_cli_exe(), "--rbx"] + list(args)
    return [sys.executable, os.path.join(SRC, "rbx.py")] + list(args)


def mcp_command():
    """Command line that starts the MCP server."""
    if FROZEN:
        return [_cli_exe(), "--mcp"]
    return [sys.executable, os.path.join(SRC, "rbxkit_mcp.py")]


# Roblox Studio runs on Windows and macOS only: Roblox makes no Linux version (Vinegar runs it under Wine, which Fridae
# does not set up). On Linux every Studio tool says so instead of looking for it.
STUDIO_HERE = sys.platform == "win32" or sys.platform == "darwin"
NO_STUDIO_HERE = ("Roblox Studio isn't available on Linux. Everything that doesn't need Studio (projects, chats, Rojo files, "
                  "Blender, textures, promos) still works.")


def studio_content_dir(platform=None, env=None):
    r"""Studio's own content folder on this computer (what rbxasset:// ids point into), or None: on Windows the newest
    `%LOCALAPPDATA%\Roblox\Versions\<version>\content`, on a Mac the app's `Contents/Resources/content`; never on
    Linux. `platform` and `env` are for tests."""
    import glob
    platform = platform or sys.platform
    env = os.environ if env is None else env
    if platform == "darwin":
        content = "/Applications/RobloxStudio.app/Contents/Resources/content"
        return content if os.path.isdir(content) else None
    if platform != "win32" or not env.get("LOCALAPPDATA"):
        return None
    base = os.path.join(env["LOCALAPPDATA"], "Roblox", "Versions")
    hits = [d for d in glob.glob(os.path.join(base, "*")) if os.path.exists(os.path.join(d, "RobloxStudioBeta.exe"))]
    if not hits:
        return None
    return os.path.join(max(hits, key=os.path.getmtime), "content")


def no_window():
    """subprocess flags that stop console windows flashing up on Windows."""
    return 0x08000000 if os.name == "nt" else 0


class KitError(Exception):
    """A failure whose message is written for the person or agent to read as it is, with no traceback."""


def read_json(path):
    """The JSON in a file, or None when the file is missing or is not whole, valid JSON."""
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def replace(src, dst, wait=2.0):
    """os.replace, which on Windows fails with "Access is denied" while another thread or process has `dst` open or
    is replacing it too (Unix lets both happen): retried there for up to `wait` seconds before giving up."""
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


def write_atomic(path, data):
    """Write text (str) or bytes beside the file and rename it into place, so a reader never finds half a file and a
    link at `path` is replaced by the new file, never written through. The temporary file has a name of its own, so
    two writers at once never share (and spoil) one."""
    import secrets
    tmp = "%s.%d.%s.tmp" % (path, os.getpid(), secrets.token_hex(4))
    try:
        if isinstance(data, bytes):
            with open(tmp, "wb") as f:
                f.write(data)
        else:
            with open(tmp, "w", encoding="utf-8") as f:
                f.write(data)
        replace(tmp, path)
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


def copy_atomic(src, dst):
    """Copy a file to `dst` through a temporary file of its own and rename it into place (see write_atomic)."""
    import secrets, shutil
    tmp = "%s.%d.%s.tmp" % (dst, os.getpid(), secrets.token_hex(4))
    try:
        shutil.copyfile(src, tmp)
        replace(tmp, dst)
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


def write_json(path, data, **options):
    """Write JSON beside the file and rename it into place (see write_atomic)."""
    write_atomic(path, json.dumps(data, **options))


# ------------------------------------------------------------------ where a tool may write
CASE_BLIND = sys.platform in ("win32", "darwin")  # the usual disks there ignore case: NO-BROWSER is no-browser


def _folded(path):
    """Where `path` really is (links followed), written so that two spellings of one place on a disk that ignores case
    come out the same."""
    p = os.path.normcase(os.path.realpath(path))
    return p.casefold() if CASE_BLIND else p


def is_inside(path, root):
    """Whether `path` is `root` or lies inside it, judged by where both really are (links followed, case folded on
    Windows and macOS). A different Windows drive, or anything that cannot be compared, is not inside."""
    if not path or not root or "\0" in str(path):
        return False
    try:
        p = _folded(path)
        r = _folded(root)
        return os.path.commonpath([p, r]) == r
    except (ValueError, OSError):
        return False


# what inside the work folder is the app's own, as the app lists it (paths.rs app_protected): no tool writes there
APP_FILES = ("processes.json", "usage.jsonl", "limits.json", "team-models.json", "team-models.tmp")
APP_FOLDERS = ("swarm", "processes", "chats", "team-requests", "stage-requests", "texture-requests", "team-results",
               "team-nudge", "agent-tools", "before-undo", "tool-pictures", "tool-jobs", "antigravity", ".agents",
               "promo-cards", "no-browser")


PROJECT_PROTECTED = (".git", ".agents", ".claude", ".cursor", ".codex", ".opencode", ".mcp.json", "opencode.json")


def protected_places():
    """The places inside the folders a tool may write in that it still may not: the app's own files and folders in the
    work folder, and the .git folder of this chat's game project."""
    places = [os.path.join(WORK, n) for n in APP_FILES + APP_FOLDERS]
    places.append(os.path.join(WORK, "studio.lock"))
    for r in write_roots():
        # the git folder, the folders and files that set up the AIs working in the project, and the MCP settings
        places += [os.path.join(r, n) for n in PROJECT_PROTECTED]
    return places


def confine(path, *roots):
    """The real path of `path` (a relative one is taken from the first root), only when it is inside one of `roots`.
    Raises KitError otherwise: every file a tool writes at a place an agent named goes through this."""
    roots = [r for r in roots if r]
    if not roots:
        raise KitError("There is no folder this may be written in.")
    raw = str(path or "")
    if not raw.strip() or "\0" in raw:
        raise KitError("That is not a place a file can be written.")
    full = raw if os.path.isabs(raw) else os.path.join(roots[0], raw)
    if not any(is_inside(full, r) for r in roots):
        raise KitError("\"%s\" is outside the folders this tool may write in (%s). Give a place inside one of them."
                       % (raw[:200], ", ".join(os.path.realpath(r) for r in roots)))
    # a .git folder (or file) anywhere below a root is git's own, however deep
    f = _folded(full)
    for r in roots:
        if is_inside(full, r) and ".git" in os.path.relpath(f, _folded(r)).split(os.sep):
            raise KitError("\"%s\" is inside a .git folder, which git keeps for itself, so nothing is written there. "
                           "Give another place." % raw[:200])
    for place in protected_places():
        if is_inside(full, place):
            raise KitError("\"%s\" is a place the app keeps for itself (%s), so nothing is written there. Give another place."
                           % (raw[:200], os.path.basename(place)))
    return os.path.realpath(full)


def write_roots():
    """The folders an agent may have a tool write in: the app's work folder and this chat's game project."""
    project = (os.environ.get("RBXKIT_PROJECT") or "").strip()
    return [WORK] + ([project] if project and os.path.isdir(project) else [])


def slurp(path, binary=False, encoding="utf-8"):
    """A whole file's text (or bytes), with the file closed again."""
    if binary:
        with open(path, "rb") as f:
            return f.read()
    with open(path, encoding=encoding) as f:
        return f.read()


def truthy(value):
    """Whether a yes/no argument means yes. A tool call may carry the word "false" (or "0", "no") as text, and that is
    a no: only true, 1 and the plain words for yes are yes."""
    if isinstance(value, str):
        return value.strip().lower() in ("true", "1", "yes", "y", "on")
    return value is True or (isinstance(value, (int, float)) and not isinstance(value, bool) and value == 1)


def plain_name(name, fallback="file", keep=80):
    """A file name with no folder in it and nothing but letters, digits, dot, dash, underscore and space."""
    import re
    base = os.path.basename(str(name or "").replace("\\", "/"))
    base = re.sub(r"[^\w .-]+", "", base).strip(" .")[:keep].strip(" .")
    return base or fallback


# ------------------------------------------------------------------ lock files
def pid_alive(pid):
    """Whether process `pid` is running on this computer (a pid of 0 or less never is)."""
    if not isinstance(pid, int) or pid <= 0:
        return False
    if os.name == "nt":  # os.kill(pid, 0) would send Ctrl+C there
        import ctypes
        k = ctypes.windll.kernel32
        h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            return False
        try:
            code = ctypes.c_ulong()
            return bool(k.GetExitCodeProcess(h, ctypes.byref(code))) and code.value == 259  # STILL_ACTIVE
        finally:
            k.CloseHandle(h)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except OSError:
        return True  # there, but someone else's
    return True


LOCK_UNREFRESHED = 300.0  # a held lock is touched every few seconds; one untouched this long has no live holder


def boot_time():
    """When this computer last started, in whole seconds (None when it cannot be told). A lock written before it is
    from a process that is gone, whatever runs under its pid now."""
    global _BOOT
    if _BOOT is not False:
        return _BOOT
    _BOOT = None
    try:
        if sys.platform == "darwin":
            import ctypes
            import ctypes.util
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


_BOOT = False
_START = {}


def proc_start(pid):
    """When process `pid` started, as a text that is the same only for the same process (None when it cannot be
    told, or there is no such process): told apart from a later process given the same pid."""
    try:
        if sys.platform == "darwin":
            import ctypes
            import ctypes.util
            libc = ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)
            buf = ctypes.create_string_buffer(1024)  # struct kinfo_proc (648 bytes); kp_proc.p_starttime first
            size = ctypes.c_size_t(ctypes.sizeof(buf))
            mib = (ctypes.c_int * 4)(1, 14, 1, pid)  # CTL_KERN, KERN_PROC, KERN_PROC_PID
            if libc.sysctl(mib, 4, buf, ctypes.byref(size), None, 0) != 0 or size.value < 16:
                return None
            sec, usec = int.from_bytes(buf.raw[0:8], sys.byteorder), int.from_bytes(buf.raw[8:12], sys.byteorder)
            return "%d.%06d" % (sec, usec) if sec else None
        if os.name == "nt":
            import ctypes
            k = ctypes.windll.kernel32
            h = k.OpenProcess(0x1000, False, pid)
            if not h:
                return None
            try:
                times = (ctypes.c_uint64 * 4)()
                if not k.GetProcessTimes(h, ctypes.byref(times, 0), ctypes.byref(times, 8),
                                         ctypes.byref(times, 16), ctypes.byref(times, 24)):
                    return None
                return str(times[0])
            finally:
                k.CloseHandle(h)
        with open("/proc/%d/stat" % pid, encoding="ascii", errors="replace") as f:
            return f.read().rsplit(")", 1)[1].split()[19]  # field 22, starttime (since boot)
    except (OSError, ValueError, IndexError, AttributeError):
        return None


def _lock_text(pid, token):
    """What a lock file holds: "<pid> <token> boot=<seconds> start=<process start>" (unknown parts left out)."""
    if pid not in _START:
        _START[pid] = proc_start(pid)
    parts = ["%d" % pid, token]
    if boot_time() is not None:
        parts.append("boot=%d" % boot_time())
    if _START[pid]:
        parts.append("start=%s" % _START[pid])
    return " ".join(parts)


def lock_info(path):
    """{pid, boot, start} from a lock file (each None when it is not there: an empty lock from an older Fridae, or
    unreadable)."""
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
            try:
                out["boot"] = int(value)
            except ValueError:
                pass
        elif key == "start" and value:
            out["start"] = value
    return out


def lock_owner(path):
    """The pid written in a lock file, or None."""
    return lock_info(path)["pid"]


def take_lock(path):
    """Create the lock file `path` exclusively with this process's pid, a random token, the computer's boot time and
    this process's start time in it; returns that text (the proof it is ours, for free_lock), None when it is there
    already."""
    import secrets
    mine = _lock_text(os.getpid(), secrets.token_hex(8))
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
    """Whether a lock file someone else holds may be taken over:
    - it names no process and is older than `stale` seconds;
    - its process has stopped, or the computer has restarted since it was written (at once);
    - its pid now belongs to another process (a different start time: at once);
    - its process cannot be told apart from a new one with that pid and it has not been touched for
      LOCK_UNREFRESHED seconds (a holder touches it every few seconds).
    A lock whose own process still runs (same pid, same start) is never taken over, however old it looks (the
    computer slept)."""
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
    if info["start"]:
        now_start = proc_start(pid)
        if now_start is not None:
            return now_start != info["start"]
    return age > LOCK_UNREFRESHED


def free_lock(path, mine):
    """Remove the lock file only while it is still ours (`mine`: what take_lock wrote). On Windows a file another
    writer is reading at that moment (lock_is_stale) cannot be removed: retried for up to 2 seconds there, or the lock
    would outlive us and, our process still running, never be taken over."""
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
    """Remove the lock file `path` when `is_stale(path)` says it may go, never a live one (or, when `rewrite` is given,
    replace its text with `rewrite` instead: a holder refreshing its own lock goes through the same turns). Waiters take turns on a
    side file (`path`.breaking), so only one looks and removes at a time; the file is looked at, judged, and read
    again, and is only removed if it is still the very same one. Nothing is moved aside, so a lock a holder takes
    meanwhile is never out of its place."""
    side = path + ".breaking"
    try:
        fd = os.open(side, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError:
        try:
            if time.time() - os.stat(side).st_mtime > 10:     # a waiter that stopped halfway
                os.remove(side)
        except OSError:
            pass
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
            if rewrite is None:
                os.remove(path)
            else:
                write_atomic(path, rewrite)
        except OSError:
            return False
        return True
    finally:
        try:
            os.remove(side)
        except OSError:
            pass


def break_stale(path, stale):
    """Clear away a stale lock without ever deleting a live one (see break_lock_if)."""
    return break_lock_if(path, lambda p: lock_is_stale(p, stale))


def wait_lock(path, wait, stale, busy):
    """take_lock, retried for `wait` seconds, taking over a stale lock (lock_is_stale); raises `busy` (an exception)
    when the time is up. Returns what take_lock wrote."""
    deadline = time.time() + wait
    while True:
        mine = take_lock(path)
        if mine:
            return mine
        if lock_is_stale(path, stale) and break_stale(path, stale):
            continue
        if time.time() > deadline:
            raise busy
        time.sleep(0.02)


_NICED = False


def lower_priority(qos=True):
    """Lower this process/thread scheduling priority so background indexing spares user responsiveness and fans."""
    global _NICED
    if os.name == "posix":
        if not _NICED:
            _NICED = True
            try:
                os.nice(10)
            except OSError:
                pass
        if qos and sys.platform == "darwin":
            try:
                import ctypes
                # QOS_CLASS_UTILITY (0x11): energy-efficient background QoS without starving completely.
                ctypes.CDLL(None).pthread_set_qos_class_self_np(ctypes.c_uint(0x11), ctypes.c_int(0))
            except Exception:
                pass
    elif os.name == "nt" and not _NICED:
        _NICED = True
        try:
            import ctypes
            # BELOW_NORMAL_PRIORITY_CLASS (0x00004000)
            ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x00004000)
        except Exception:
            pass
