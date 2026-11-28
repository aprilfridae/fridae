"""Where rbxkit keeps things, whether it runs from source or as a packaged .exe.

KIT   read-only program files (blender/, studio/, vault/, rigs/)
WORK  everything the tools produce; always user-writable
"""
import json, os, sys

VERSION = "2.8.0"
UPDATE_REPO = "aprilfridae/fridae-studios"  # where published releases live

FROZEN = bool(getattr(sys, "frozen", False))

if FROZEN:
    KIT = getattr(sys, "_MEIPASS", os.path.dirname(sys.executable))
    # the app is called Fridae; its data folder keeps the old name, Fridae Studios, so nothing moves
    HOME_DIR = os.path.join(os.path.expanduser("~"), "Documents", "Fridae Studios")
else:
    KIT = os.path.dirname(os.path.abspath(__file__))
    HOME_DIR = KIT

WORK = os.environ.get("RBXKIT_WORK") or os.path.join(HOME_DIR, "work")
CONFIG = os.path.join(HOME_DIR, "config.json")
KNOWLEDGE_DIR = os.path.join(HOME_DIR, "Knowledge")  # the one Knowledge folder: category folders, skills, notes
_KNOWLEDGE_AT_START = KNOWLEDGE_DIR


def knowledge_dir():
    """<home>/Knowledge. It follows HOME_DIR (tests point HOME_DIR at a temporary folder, and then never write the real
    one) unless KNOWLEDGE_DIR itself was pointed elsewhere; when the app runs the two never differ."""
    if KNOWLEDGE_DIR != _KNOWLEDGE_AT_START:
        return KNOWLEDGE_DIR
    return os.path.join(HOME_DIR, "Knowledge")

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
    return [sys.executable, os.path.join(KIT, "rbx.py")] + list(args)


def mcp_command():
    """Command line that starts the MCP server."""
    if FROZEN:
        return [_cli_exe(), "--mcp"]
    return [sys.executable, os.path.join(KIT, "rbxkit_mcp.py")]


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
    import time
    deadline = time.monotonic() + wait
    while True:
        try:
            return os.replace(src, dst)
        except PermissionError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.01)


def write_json(path, data, **options):
    """Write JSON beside the file and rename it into place, so a reader never finds half a file."""
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        json.dump(data, f, **options)
    replace(path + ".tmp", path)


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


def lock_owner(path):
    """The pid written in a lock file ("<pid> <token>"), or None (an empty lock from an older Fridae, or unreadable)."""
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            first = f.read(200).split()
        return int(first[0]) if first else None
    except (OSError, ValueError):
        return None


def take_lock(path):
    """Create the lock file `path` exclusively with "<pid> <random token>" in it; returns that text (the proof it is
    ours, for free_lock), None when it is there already."""
    import secrets
    mine = "%d %s" % (os.getpid(), secrets.token_hex(8))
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
    """Whether a lock file someone else holds may be taken over: its writer's process has stopped (at once), or it
    names no process and is older than `stale` seconds. A lock whose process still runs is never taken over, however
    old (the computer slept; a long move keeps touching it)."""
    import time
    pid = lock_owner(path)
    if pid is not None:
        return not pid_alive(pid)
    try:
        return time.time() - os.stat(path).st_mtime > stale
    except OSError:
        return False


def free_lock(path, mine):
    """Remove the lock file only while it is still ours (`mine`: what take_lock wrote)."""
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            if f.read(200).strip() != mine:
                return
        os.remove(path)
    except OSError:
        pass


def wait_lock(path, wait, stale, busy):
    """take_lock, retried for `wait` seconds, taking over a stale lock (lock_is_stale); raises `busy` (an exception)
    when the time is up. Returns what take_lock wrote."""
    import time
    deadline = time.time() + wait
    while True:
        mine = take_lock(path)
        if mine:
            return mine
        if lock_is_stale(path, stale):
            try:
                os.remove(path)
            except OSError:
                pass
            continue
        if time.time() > deadline:
            raise busy
        time.sleep(0.02)
