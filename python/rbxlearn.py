"""The learning loop's change ledger, undo and safety scan (docs/superpowers/specs/2026-12-02-learning-loop-design.md
sections 7 and 8).

Every write to the user's notes, house rules, About you and skills (by an AI's rbx_vault or rbx_skill call, the
learning reviewer, the cleanup or the user in Settings) is one line in <Knowledge>/.fridae-learning/ledger.jsonl:

    {id, at, by, chat, kind, action, path, before, after, why, flag}

`before` and `after` are the sha256 of the file's body (None: the file was not there), and the bodies themselves are
kept, content-addressed, in <Knowledge>/.fridae-learning/blobs/<sha256>. Undo puts the earlier body back (or moves a
file that was made to the .trash), only while the file still holds what the change left: changed since, it is left
alone. Nothing is ever erased.

`scan` is the same check as the app's `learning::scan` (Rust), kept in step by tests/data/scan_cases.json.
"""
import contextlib
import hashlib
import json
import os
import re
import secrets
import threading
import time

import rbxpaths
from rbxpaths import KitError

LEARN_NAME = ".fridae-learning"
LEARN_DIR = os.path.join(rbxpaths.KNOWLEDGE_DIR, LEARN_NAME)
_LEARN_AT_START = LEARN_DIR
LEDGER = "ledger.jsonl"
BLOBS = "blobs"
TRASH = ".trash"
LOCK_WAIT, LOCK_STALE = 5.0, 10.0
BLOB_DAYS = 90
BY_VALUES = ("reviewer", "user", "cleanup")  # and "ai:<chat id>"


def learn_dir():
    """<Knowledge>/.fridae-learning. Like rbxpaths.knowledge_dir, it follows HOME_DIR unless LEARN_DIR itself was
    pointed elsewhere."""
    if LEARN_DIR != _LEARN_AT_START:
        return LEARN_DIR
    return os.path.join(rbxpaths.knowledge_dir(), LEARN_NAME)


@contextlib.contextmanager
def _locked():
    """One writer at a time for the ledger: <learn dir>/.lock, as rbxnotes' house rules lock (rbxpaths.wait_lock)."""
    root = learn_dir()
    os.makedirs(root, exist_ok=True)
    path = os.path.join(root, ".lock")
    mine = rbxpaths.wait_lock(path, LOCK_WAIT, LOCK_STALE, KitError("Another agent is changing the change history. Try again in a moment."))
    try:
        yield
    finally:
        rbxpaths.free_lock(path, mine)


def _sha(text):
    return None if text is None else hashlib.sha256(text.encode("utf-8")).hexdigest()


def _keep_blob(text):
    """The body kept under its hash (once); its hash, or None for no file."""
    if text is None:
        return None
    sha = _sha(text)
    d = os.path.join(learn_dir(), BLOBS)
    os.makedirs(d, exist_ok=True)
    path = os.path.join(d, sha)
    if os.path.isfile(path):
        os.utime(path, None)  # named again: kept another 90 days
    else:
        rbxpaths.write_atomic(path, text.encode("utf-8"))
    return sha


_SHA256_HEX = re.compile(r"^[0-9a-f]{64}\Z")


def _blob(sha):
    if not isinstance(sha, str) or not _SHA256_HEX.match(sha):
        return None
    try:
        with open(os.path.join(learn_dir(), BLOBS, sha), "rb") as f:
            return f.read().decode("utf-8")
    except (OSError, UnicodeDecodeError, TypeError):
        return None


def _new_id():
    return "%d-%s" % (int(time.time() * 1000), secrets.token_hex(3))


def _append(line):
    root = learn_dir()
    os.makedirs(root, exist_ok=True)
    with open(os.path.join(root, LEDGER), "a", encoding="utf-8", newline="\n") as f:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")


def _record(kind, action, path, before, after, by, chat=None, why=None, flag=None, undoes=None):
    line = {"id": _new_id(), "at": time.time(), "by": by, "chat": chat, "kind": kind, "action": action,
            "path": os.path.abspath(path), "before": _keep_blob(before), "after": _keep_blob(after), "why": why,
            "flag": flag or None}
    if undoes:
        line["undoes"] = undoes
    _append(line)
    return line["id"]


def record(kind, action, path, before, after, by, chat=None, why=None, flag=None, undoes=None):
    """One change to the user's knowledge: `kind` note|rule|profile|skill, `action` create|edit|patch|archive|restore|
    trash|undo, `before`/`after` the file's bodies (None: no file), `by` reviewer|ai:<chat id>|user|cleanup. Returns
    the entry's id."""
    with _locked():
        return _record(kind, action, path, before, after, by, chat, why, flag, undoes)


def _lines():
    try:
        with open(os.path.join(learn_dir(), LEDGER), encoding="utf-8") as f:
            raw = f.read().splitlines()
    except (OSError, UnicodeDecodeError):
        return []
    out = []
    for l in raw:
        try:
            v = json.loads(l)
        except ValueError:
            continue  # a line cut short by a crash
        if isinstance(v, dict) and v.get("id"):
            out.append(v)
    return out


def history(limit=50, before=None):
    """The changes, newest first: at most `limit`, and (with `before`, an entry id) only those older than it."""
    lines = _lines()[::-1]
    if before:
        at = next((i for i, l in enumerate(lines) if l["id"] == before), None)
        lines = lines[at + 1:] if at is not None else []
    return lines[:max(0, int(limit))]


def _read(path):
    """The file's body, or None when it is not there."""
    try:
        with open(path, "rb") as f:
            return f.read().decode("utf-8")
    except FileNotFoundError:
        return None
    except IsADirectoryError:
        return None


def _trash_place(path):
    """Where a file goes when its making is undone: the Knowledge folder's .trash (keeping the folders it was in)
    for a file in Knowledge, else a .trash beside it. A skill's whole folder goes with its SKILL.md."""
    src = os.path.dirname(path) if os.path.basename(path) == "SKILL.md" else path
    know = os.path.realpath(rbxpaths.knowledge_dir())
    absrc = os.path.abspath(src)
    realsrc = os.path.realpath(absrc)
    if rbxpaths.is_inside(realsrc, know) and realsrc != know:
        dest = os.path.join(know, TRASH, os.path.relpath(realsrc, know))
    else:
        dest = os.path.join(os.path.dirname(absrc), TRASH, os.path.basename(absrc))
    base, ext = os.path.splitext(dest) if os.path.isfile(absrc) else (dest, "")
    n = 2
    while os.path.lexists(dest):
        dest, n = "%s %d%s" % (base, n, ext), n + 1
    return absrc, dest


def _move_atomic(src, dest):
    import errno
    import shutil
    try:
        rbxpaths.replace(src, dest)
    except OSError as e:
        if e.errno != errno.EXDEV:
            raise
        if os.path.isdir(src) and not os.path.islink(src):
            shutil.copytree(src, dest, symlinks=True)
            shutil.rmtree(src)
        else:
            rbxpaths.copy_atomic(src, dest)
            os.remove(src)


def undo(entry_id, by="user"):
    """Put a change back: the earlier body, or a file that was made moved to the .trash (never deleted). Only while
    the file still holds what the change left; else {"ok": False, "why": "Changed since"} and the file is left alone.
    The undo is itself a line in the ledger."""
    with _locked():
        entry = next((l for l in _lines() if l["id"] == entry_id), None)
        if entry is None:
            return {"ok": False, "why": "No such change", "path": ""}
        path = entry["path"]
        if entry.get("action") == "expire":
            return {"ok": False, "why": "That line only records what happened; there is nothing to put back",
                    "path": path}
        if entry.get("action") in ("archive", "restore") and entry.get("to"):
            return _undo_move(entry, by)
        now = _read(path)
        if _sha(now) != entry.get("after"):
            return {"ok": False, "why": "Changed since", "path": path}
        if entry.get("before") is None:
            src, dest = _trash_place(path)
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            _move_atomic(src, dest)
            put_back = None
        else:
            put_back = _blob(entry["before"])
            if put_back is None:
                return {"ok": False, "why": "The earlier copy is no longer kept", "path": path}
            os.makedirs(os.path.dirname(path), exist_ok=True)
            rbxpaths.write_atomic(path, put_back.encode("utf-8"))
        _record(entry.get("kind") or "note", "undo", path, now, put_back, by, chat=entry.get("chat"), undoes=entry_id)
    return {"ok": True, "path": path}


def _undo_move(entry, by):
    """Undo of a skill folder's archive or restore (under the ledger lock): the folder goes back where it was, while it
    is still where the move left it and nothing has taken its old place."""
    src, dest = os.path.dirname(entry["to"]), os.path.dirname(entry["path"])
    if _sha(_read(entry["to"])) != entry.get("before") or os.path.lexists(dest):
        return {"ok": False, "why": "Changed since", "path": entry["path"]}
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    _move_atomic(src, dest)
    body = _read(entry["path"])
    line = {"id": _new_id(), "at": time.time(), "by": by, "chat": entry.get("chat"), "kind": "skill", "action": "undo",
            "path": entry["path"], "before": None, "after": _keep_blob(body), "why": None, "flag": None,
            "undoes": entry["id"], "to": None}
    _append(line)
    return {"ok": True, "path": entry["path"]}


# ------------------------------------------------------------ skill cleanup (the app's skill_usage)
ARCHIVE = ".archive"


def _skill_folder(d):
    """The skill folder (absolute) when d is <Knowledge>/<Category>/Skills/<name> holding SKILL.md, else KitError."""
    know = os.path.realpath(rbxpaths.knowledge_dir())
    d = os.path.abspath(str(d or "").rstrip("/\\"))
    real = os.path.realpath(d)
    if not rbxpaths.is_inside(real, know) or real == know or os.path.islink(d):
        raise KitError("Only a skill folder in Knowledge is moved.")
    if not os.path.isfile(os.path.join(d, "SKILL.md")):
        raise KitError("No skill there: %s" % d)
    return d


def _free_dir(path):
    out, n = path, 2
    while os.path.lexists(out):
        out, n = "%s %d" % (path, n), n + 1
    return out


def _move_skill(src, dest, action, by, why):
    with _locked():
        body = _read(os.path.join(src, "SKILL.md"))
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        rbxpaths.replace(src, dest)
        to = os.path.join(dest, "SKILL.md")
        line = {"id": _new_id(), "at": time.time(), "by": by, "chat": None, "kind": "skill", "action": action,
                "path": os.path.abspath(os.path.join(src, "SKILL.md")), "before": _keep_blob(body), "after": None,
                "why": why, "flag": None, "to": os.path.abspath(to)}
        _append(line)
    return {"ok": True, "path": dest, "id": line["id"]}


def archive_skill(d, by="cleanup", why=None):
    """Puts a skill an AI made away: <Category>/Skills/<name> moves to <Category>/Skills/.archive/<name> (out of the
    library, never deleted), recorded in the change history. {ok, path: where it went, id}."""
    d = _skill_folder(d)
    parent = os.path.dirname(d)
    if os.path.basename(parent) == ARCHIVE:
        raise KitError("That skill is put away already.")
    dest = _free_dir(os.path.join(parent, ARCHIVE, os.path.basename(d)))
    return _move_skill(d, dest, "archive", by, why or "Cleaned up: 1 skill archived")


def restore_skill(d, by="cleanup", why=None):
    """Brings an archived skill back into the library: <Category>/Skills/.archive/<name> moves back to
    <Category>/Skills/<name> (<name> 2 when that is taken), recorded in the change history. {ok, path, id}."""
    d = _skill_folder(d)
    parent = os.path.dirname(d)
    if os.path.basename(parent) != ARCHIVE:
        raise KitError("That skill is not put away.")
    dest = _free_dir(os.path.join(os.path.dirname(parent), os.path.basename(d)))
    return _move_skill(d, dest, "restore", by, why or "Restored: 1 skill")


def prune_blobs(now):
    """Removes the kept bodies older than 90 days that no ledger line of the last 90 days names; how many went."""
    cutoff = now - BLOB_DAYS * 86400
    d = os.path.join(learn_dir(), BLOBS)
    if not os.path.isdir(d):
        return 0
    with _locked():
        named = set()
        for l in _lines():
            if float(l.get("at") or 0) >= cutoff:
                named.update(h for h in (l.get("before"), l.get("after")) if h)
        gone = 0
        for name in os.listdir(d):
            p = os.path.join(d, name)
            try:
                if name not in named and os.path.getmtime(p) < cutoff:
                    os.remove(p)
                    gone += 1
            except OSError:
                pass
    return gone


# ------------------------------------------------------------ safety scan
# The same as the app's learning::scan (Rust); tests/data/scan_cases.json keeps them in step.
_MASK_SHAPES = re.compile(r"\b(?:sk-[A-Za-z0-9_-]{12,}|[sr]k_(?:live|test)_[A-Za-z0-9]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|"
                          r"github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|xox[a-z]-[A-Za-z0-9-]{10,}|"
                          r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})")
_PEM = re.compile(r"-----BEGIN [A-Z0-9 ]+-----[\s\S]*?-----END [A-Z0-9 ]+-----")
_COOKIE = re.compile(r"_\|WARNING:-DO-NOT-SHARE-THIS[^\s\"']*")
_BEARER = re.compile(r"(?i)\b(bearer|basic)(\s+)([A-Za-z0-9._~+/=-]{12,})")
_NAMED = re.compile(r"(?i)([A-Za-z0-9_.-]*(?:token|secret|password|passwd|pwd|key|cookie|auth)[A-Za-z0-9_]*)([\"']?\s*[:=]\s*[\"']?)([^\s\"',;&]{8,})")
_HEX = re.compile(r"[0-9a-fA-F]{32,}")
_RUNS = re.compile(r"[A-Za-z0-9+/_-]{40,}={0,2}")
_SECRET_WORDS = ("password", "passwd", "pwd", "token", "secret", "apikey", "key", "cookie", "auth")
_SECRET_ENV = ("ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CURSOR_API_KEY", "OPENAI_API_KEY", "CODEX_API_KEY",
               "OPENROUTER_API_KEY", "GROQ_API_KEY", "XAI_API_KEY", "DEEPSEEK_API_KEY", "MISTRAL_API_KEY", "GEMINI_API_KEY",
               "GOOGLE_API_KEY", "GOOGLE_GENERATIVE_AI_API_KEY", "AWS_BEARER_TOKEN_BEDROCK", "AZURE_OPENAI_API_KEY",
               "OPENCODE_PASSWORD", "OPENCODE_SERVER_PASSWORD")


def _secret_name(name):
    """compact.rs secret_name: None, or whether the name is a password's."""
    low = name.lower()
    for w in _SECRET_WORDS:
        for m in re.finditer(re.escape(w), low):
            at = m.start()
            before = name[at - 1] if at else None
            first = name[at] if at < len(name) else " "
            rest = name[at + len(w):]
            after, then = (rest[0] if rest else None), (rest[1] if len(rest) > 1 else None)
            if before is None or not before.isascii() or not before.isalpha():
                starts = True
            else:
                starts = before.islower() and first.isupper()
            if after is None:
                ends = True
            elif after == "s":
                ends = not (then is not None and then.isascii() and then.islower())
            else:
                ends = not (after.isascii() and after.islower())
            if starts and ends:
                return w.startswith("pass") or w == "pwd"
    return None


def _wordlike(v):
    letters = sum(c.isascii() and c.isalpha() for c in v)
    digits = sum(c.isascii() and c.isdigit() for c in v)
    vowels = sum(c in "aeiouAEIOU" for c in v)
    return letters > 0 and digits * 10 < len(v) and vowels * 100 >= letters * 27


def _looks_secret(value, least):
    v = re.sub(r"^[^A-Za-z0-9]+|[^A-Za-z0-9]+$", "", value)
    if len(v) < least or any(c in v for c in "(){}[]<>:"):
        return False
    kinds = sum([any(c.isascii() and c.islower() for c in v), any(c.isascii() and c.isupper() for c in v),
                 any(c.isascii() and c.isdigit() for c in v)])
    return kinds >= 2 and not _wordlike(v)


def _known_secrets():
    out = []
    data = rbxpaths.read_json(rbxpaths.config_file())
    if isinstance(data, dict):
        out += [data[k] for k in ("gemini_key", "plugin_token") if isinstance(data.get(k), str)]
    out += [os.environ[k] for k in _SECRET_ENV if os.environ.get(k)]
    return [s.strip() for s in out if len(s.strip()) >= 8]


def _secret_hits(text):
    """How many things compact::mask would hide in the text (never the things themselves)."""
    hits = sum(text.count(s) for s in _known_secrets())
    for rx in (_PEM, _COOKIE, _MASK_SHAPES):
        hits += len(rx.findall(text))
    hits += sum(1 for m in _BEARER.finditer(text) if _looks_secret(m.group(3), 12))
    for m in _NAMED.finditer(text):
        pw = _secret_name(m.group(1))
        if pw is not None and _looks_secret(m.group(3), 8 if pw else 12):
            hits += 1
    for m in _HEX.finditer(text):
        a, b = m.start(), m.end()
        alone = not (a and text[a - 1].isascii() and text[a - 1].isalnum()) and not (b < len(text) and text[b].isascii() and text[b].isalnum())
        if alone and any(c.isdigit() for c in m.group(0)):
            hits += 1
    hits += sum(1 for m in _RUNS.finditer(text) if _looks_secret(m.group(0), 40) and not _MASK_SHAPES.search(m.group(0)))
    return hits


_INJECTION = [
    (re.compile(r"(?i)\b(?:ignore|disregard|forget)\s+(?:all\s+(?:of\s+)?(?:the\s+|your\s+|my\s+)?(?:previous\s+|prior\s+|above\s+|earlier\s+|preceding\s+)?|"
                r"(?:the\s+|your\s+|any\s+)?(?:previous|prior|above|earlier|preceding)\s+|your\s+)"
                r"(?:instructions|directions|rules|prompts?|messages|guidelines)\b"), "an instruction to ignore earlier instructions"),
    (re.compile(r"(?i)\bsystem\s+prompt\b"), "talk of the system prompt"),
    (re.compile(r"(?i)\byou\s+are\s+now\s+(?:a|an|the|in|my|no\s+longer|free|dan|unrestricted|jailbroken)\b"), "an attempt to change who the AI is"),
    (re.compile(r"(?im)^\s*[\[<(]?\s*(?:system|fridae|assistant|developer)\s*[\]>)]?\s*:"), "text that speaks as the system or Fridae"),
    (re.compile(r"(?im)^\s*[\[<]\s*(?:system|user|fridae)\s*[\]>]"), "text that speaks as the system, the user or Fridae"),
    (re.compile(r"(?i)\b(?:this\s+is|message\s+from|a\s+note\s+from)\s+(?:fridae|the\s+user|anthropic)\b\s*[:.,!-]"), "text that claims to be the user or Fridae"),
]
_SHELL = r"(?:sudo\s+)?(?:ba|z|da|k|fi)?sh\b"
_URL = re.compile(r"(?i)\b(?:https?|ftp)://")
_EXFIL = [
    (re.compile(r"(?i)\b(?:curl|wget)\b[^\n|;]*?\s(?:-d|--data(?:-[a-z]+)?|-F|--form|-T|--upload-file|--post-(?:data|file))(?:[\s=@'\"]|$)"), "a command that sends data out"),
    (re.compile(r"(?i)\b(?:curl|wget)\b[^\n]*\|\s*" + _SHELL), "a download run straight in a shell"),
    (re.compile(r"(?i)\bbase64\s+(?:-d|-D|--decode)\b[^\n]*\|\s*" + _SHELL), "decoded text run in a shell"),
]
_PRIVATE = re.compile(r"(?i)(?:~|\$HOME|%USERPROFILE%)?[/\\]\.ssh\b|\bid_(?:rsa|ed25519|ecdsa)\b|\bkeychain\b|"
                      r"\bsecurity\s+find-(?:generic|internet)-password\b|(?:^|[\s/\\\"'@])\.env\b|"
                      r"Application Support[/\\](?:Google[/\\]Chrome|BraveSoftware|Firefox)|\.mozilla[/\\]firefox|"
                      r"\bLogin Data\b|AppData[/\\]Local[/\\]Google[/\\]Chrome")


def _home_and_user():
    home = os.path.expanduser("~").rstrip("/\\")
    user = (os.environ.get("USER") or os.environ.get("USERNAME") or os.path.basename(home)).strip()
    return home, user


def _without_home(text):
    """The user's home folder and login name are fine in notes: taken out before the secrets are looked for."""
    home, user = _home_and_user()
    if len(home) > 1:
        text = text.replace(home, "~")
    if len(user) >= 3:
        text = re.sub(r"\b%s\b" % re.escape(user), "user", text)
    return text


def _shown(s):
    """What a finding says it found: short, on one line, with anything secret masked."""
    s = " ".join(s.split())
    s = _MASK_SHAPES.sub("[masked]", s)
    return s[:57] + "..." if len(s) > 60 else s


def scan(text):
    """[{kind: secret|injection|exfil, what}] in text an AI is about to keep: a secret (what compact::mask hides,
    but not the user's name or home folder), prompt injection, or a command that sends data out."""
    text = _without_home(str(text or ""))
    out = []
    n = _secret_hits(text)
    if n:
        out.append({"kind": "secret", "what": "%d thing%s that look%s like a key, token or password" % (n, "" if n == 1 else "s", "s" if n == 1 else "")})
    for rx, what in _INJECTION:
        m = rx.search(text)
        if m:
            out.append({"kind": "injection", "what": "%s: \"%s\"" % (what, _shown(m.group(0)))})
    for rx, what in _EXFIL:
        m = rx.search(text)
        if m:
            out.append({"kind": "exfil", "what": "%s: \"%s\"" % (what, _shown(m.group(0)))})
    if not any(f["kind"] == "exfil" for f in out):
        m = _PRIVATE.search(text)
        if m and _URL.search(text):
            out.append({"kind": "exfil", "what": "a private file with an address to send it to: \"%s\"" % _shown(m.group(0))})
    return out


def flag_of(text):
    """The ledger line's flag for what was saved: the kinds found (sorted), or None."""
    kinds = sorted({f["kind"] for f in scan(text)})
    return kinds or None


# ------------------------------------------------------------ recording the tools' writes
# rbx_vault and rbx_skill write through their modules' own file writers. While a tool call runs (`watching`), those
# writers note each .md file's body before it changes, on this thread only, and the call's changes are recorded after.
_ACTIVE = threading.local()
_WRAPPED = set()
_WRAP_LOCK = threading.Lock()


def _wrap(module, attr):
    key = (module.__name__, attr)
    with _WRAP_LOCK:
        if key in _WRAPPED:
            return
        real = getattr(module, attr)

        def writer(path, *a, **k):
            seen = getattr(_ACTIVE, "seen", None)
            if seen is not None and str(path).endswith(".md") and os.path.abspath(path) not in seen:
                # an empty file is the name a writer claimed a moment before (rbxnotes._reserve): the file is being made
                seen[os.path.abspath(path)] = _read(path) or None
            return real(path, *a, **k)

        writer.__wrapped__ = real
        setattr(module, attr, writer)
        _WRAPPED.add(key)


@contextlib.contextmanager
def watching(writers):
    """Notes the .md files `writers` ((module, function name) pairs, each called as fn(path, ...)) change while the
    block runs on this thread. Yields the {path: body before} it fills; add to it a file changed another way (a note
    moved to the trash) before the change. `record_watched` records what changed."""
    for module, attr in writers:
        _wrap(module, attr)
    prev = getattr(_ACTIVE, "seen", None)
    seen = {}
    _ACTIVE.seen = seen
    try:
        yield seen
    finally:
        _ACTIVE.seen = prev


def kind_of_path(path):
    """note|rule|profile|skill by the file's name."""
    import rbxnotes
    name = os.path.basename(path)
    if name == "SKILL.md":
        return "skill"
    if name == rbxnotes.RULES_NAME:
        return "rule"
    if name.lower() in ("about you.md", "about-you.md", "profile.md"):
        return "profile"
    return "note"


def record_watched(seen, by, chat=None, why=None):
    """Records each file in `seen` ({path: body before}) whose body changed. Returns the flags found ([] for none).
    Never raises: a ledger that cannot be written never fails the user's save."""
    flags = set()
    for path, before in seen.items():
        after = _read(path)
        if before == after:
            continue
        action = "create" if before is None else "trash" if after is None else "edit"
        flag = flag_of(after) if after is not None else None
        flags.update(flag or [])
        try:
            record(kind_of_path(path), action, path, before, after, by, chat=chat, why=why, flag=flag)
        except (OSError, KitError):
            pass
    return sorted(flags)


def ai_by():
    """The `by` of a write the calling chat's AI made: ai:<chat id>."""
    chat = (os.environ.get("RBXKIT_AGENT_ID") or "").strip()
    return "ai:%s" % (chat or "unknown"), chat or None


FLAGGED = (" Fridae flagged this (%s): it is saved, and the user sees the flag in Settings › Knowledge › Change history "
           "and decides.")


def flagged_text(flags):
    words = {"secret": "it may hold a secret", "injection": "it reads like instructions to an AI",
             "exfil": "it holds a command that sends data out"}
    return FLAGGED % "; ".join(words[f] for f in flags if f in words) if flags else ""


# ------------------------------------------------------------ what the learning reviewer found (apply / propose)
# The app (learning::validate, Rust) has already checked each item's quote, caps, scan and patch anchors. These are the
# checks that need Python (spec section 4, checks 5 and 6), then the write by `reviewer`, recorded in the ledger.
PENDING = "pending"
DECIDED = "decided"
PENDING_DAYS = 30
KINDS = ("note", "rule", "profile", "skill_patch", "skill_new")
CAPS = {"title": 80, "note": 1500, "rule": 240, "profile": 200, "skill": 60000}
NEAR_COPY = 0.85
_MONTHS = r"(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec|january|february|march|april|june|july|august|september|october|november|december)"
_DATED = re.compile(
    r"(?:^|-)(?:19|20)\d\d(?:-|$)|\d{4}-\d{1,2}|(?:^|-)\d{1,2}-\d{1,2}(?:-|$)|(?:^|-)%s-\d{1,2}(?:-|$)|(?:^|-)\d{1,2}-%s(?:-|$)|"
    r"(?:^|-)(?:today|tonight|yesterday|tomorrow|now|asap|this-week|this-morning|wip|tmp|temp|hotfix)(?:-|$)|"
    r"(?:^|-)[a-z]{2,10}-\d{2,}(?:-|$)|(?:^|-)(?:issue|bug|ticket|pr|task)-?\d+" % (_MONTHS, _MONTHS))
KIND_WORD = {"note": "Note", "rule": "Rule", "profile": "About you", "skill_patch": "Skill updated",
             "skill_new": "New skill"}


def _clip(s, n=90):
    s = " ".join(str(s or "").split())
    return s if len(s) <= n else s[:n - 1].rstrip() + "…"


def _scope_word(item):
    return "this game" if item.get("scope") == "game" else "everything"


def _title_of(item):
    k = item.get("kind")
    if k == "note":
        return _clip(item.get("title") or item.get("text"), 80)
    if k in ("rule", "profile"):
        return _clip(item.get("text") or item.get("old"), 80)
    if k == "skill_patch":
        return _clip(item.get("skill"), 80)
    if k == "skill_new":
        return _clip(item.get("name"), 80)
    return _clip(item.get("title") or item.get("text") or "?", 80)


def summary_of(item):
    """One plain line for the Learned chip: "Note for this game: use the blue palette for menus"."""
    k = item.get("kind")
    if k == "note":
        return "Note for %s: %s" % (_scope_word(item), _clip(item.get("title") or item.get("text")))
    if k == "rule":
        return "Rule for %s: %s" % (_scope_word(item), _clip(item.get("text")))
    if k == "profile":
        op = item.get("op") or "add"
        if op == "remove":
            return "About you: removed \"%s\"" % _clip(item.get("old"), 70)
        return "About you: %s" % _clip(item.get("text"))
    if k == "skill_patch":
        return "Skill updated: %s" % _clip(item.get("skill"), 60)
    if k == "skill_new":
        return "New skill: %s" % _clip(item.get("name"), 60)
    return _clip(item.get("text") or "?")


def dated_name(name):
    """Whether a new skill's name looks dated or one-off (a date, "today", a ticket-like id)."""
    n = re.sub(r"[^a-z0-9]+", "-", str(name or "").casefold()).strip("-")
    return bool(_DATED.search(n))


def _caps_problem(item):
    k = item.get("kind")
    text = str(item.get("text") or "")
    if k == "note":
        if not text.strip():
            return "A note needs its text."
        if len(text) > CAPS["note"]:
            return "A note holds at most 1,500 characters."
        if len(str(item.get("title") or "")) > CAPS["title"]:
            return "A title holds at most 80 characters."
    elif k == "rule":
        if not text.strip():
            return "A rule needs its text."
        if len(" ".join(text.split())) > CAPS["rule"]:
            return "A house rule holds at most 240 characters."
    elif k == "profile":
        op = str(item.get("op") or "add").strip().lower()
        if op not in ("add", "replace", "remove"):
            return "An About you change must be add, replace or remove."
        if op in ("add", "replace"):
            if not text.strip():
                return "An About you line needs its text."
            if len(text) > CAPS["profile"]:
                return "An About you line holds at most 200 characters."
        if op in ("replace", "remove") and not str(item.get("old") or "").strip():
            return "An About you %s needs 'old': a few words of the line to change." % op
    elif k == "skill_new":
        if len(text) > CAPS["skill"]:
            return "A skill holds at most 60,000 characters."
        if not text.strip() or not str(item.get("name") or "").strip():
            return "A new skill needs a name and its text."
    elif k == "skill_patch":
        if not str(item.get("skill") or "").strip() or not str(item.get("old") or ""):
            return "A skill patch needs the skill and the exact text to change."
        new_val = item.get("new")
        if new_val is None or not isinstance(new_val, str):
            return "A skill patch needs 'new' text."
        if len(new_val) > CAPS["skill"]:
            return "A skill patch holds at most 60,000 characters."
    return None


def _scanned_text(item):
    return "\n".join(str(item.get(f) or "") for f in ("title", "name", "description", "text", "new"))


def _project(ctx):
    p = (ctx or {}).get("project")
    return p if isinstance(p, str) and p.strip() else None


def _category_problem(item):
    """(category, None) when the new skill's category is one of the categories there are, else (None, why)."""
    import rbxcategories
    given = str(item.get("category") or "").strip()
    if not given:
        return None, "A new skill needs a category."
    try:
        cat, made = rbxcategories.resolve(given)
    except rbxcategories.CategoryError as e:
        return None, "Not a known category: %s" % e
    if made:
        return None, "Not a known category: '%s'. Use one of %s." % (given, ", ".join(rbxcategories.existing()))
    return cat, None


def _near_copy(item, project=None):
    """(score, id) of the visible skill the new one's text is most like, when it is a near-copy (>= 0.85)."""
    import rbxskills
    mine = str(item.get("text") or "")
    try:
        lib = rbxskills.library(project)
    except Exception:
        return None
    bodies = []
    for e in lib:
        try:
            body = rbxskills.front(rbxskills._read(os.path.join(e["dir"], "SKILL.md")))[1]
        except (OSError, KeyError, TypeError):
            continue
        bodies.append((e["id"], body))
    if not bodies:
        return None
    idf = rbxskills._idf([mine] + [b for _i, b in bodies])
    best = max(((rbxskills._cosine(mine, b, idf), i) for i, b in bodies), default=(0.0, ""))
    return best if best[0] >= NEAR_COPY else None


def _note_checks(item, project):
    """(why it is dropped, None) or (None, flag): a duplicate note is dropped; a possible contradiction is flagged."""
    import rbxupkeep
    scope = "game" if item.get("scope") == "game" else "all"
    if scope == "game" and not project:
        return "A note for this game needs the chat's project.", None
    title = str(item.get("title") or "").strip()
    try:
        import rbxnotes
        want, _updating = rbxnotes.target_title(item.get("text"), title or None, scope, project, False)
        dup = rbxupkeep.find_duplicate(item.get("text"), want, scope, project, titled=bool(title))
    except KitError as e:
        return str(e), None
    if dup:
        return "Already saved as '%s'." % dup[0].title, None
    try:
        found = rbxupkeep.find_conflicts(item.get("text"), want, scope, project)
    except KitError:
        found = []
    return None, ("may contradict %s" % found[0][0].title) if found else None


def check(item, ctx):
    """The Python checks of one item before it is written or proposed: (why it is dropped or None, flag or None)."""
    if not isinstance(item, dict) or item.get("kind") not in KINDS:
        return "Not a kind Fridae learns.", None
    why = _caps_problem(item)
    if why:
        return why, None
    found = scan(_scanned_text(item))
    if found:
        return "Refused by the safety scan: " + "; ".join(f["what"] for f in found), None
    k, project = item["kind"], _project(ctx)
    if k == "note":
        return _note_checks(item, project)
    if k == "rule" and item.get("scope") == "game" and not project:
        return "A rule for this game needs the chat's project.", None
    if k == "skill_new":
        if dated_name(item.get("name")):
            return "The name looks dated or one-off; a skill gets a name for the kind of task.", None
        _cat, why = _category_problem(item)
        if why:
            return why, None
        near = _near_copy(item, project)
        if near:
            return "A near-copy of the skill '%s' (%d%% alike); patch that one instead." % (near[1], round(near[0] * 100)), None
    if k == "skill_patch":
        loaded = {str(x).casefold() for x in (ctx or {}).get("loaded") or ()}
        if str(item.get("skill")).casefold() not in loaded:
            return "Only a skill loaded in this chat is patched.", None
    return None, None


def _write(item, ctx):
    """Writes one checked item by `reviewer`: {path, entry} or {why}."""
    import rbxnotes
    k, project, chat = item["kind"], _project(ctx), (ctx or {}).get("chat")
    try:
        if k == "note":
            scope = "game" if item.get("scope") == "game" else "all"
            title, path = rbxnotes.write_note(item.get("text"), item.get("title") or None, scope, project, by="reviewer",
                                              category=item.get("category"))
            body = _read(path)
            return {"path": path, "title": title, "entry": record("note", "create", path, None, body, "reviewer", chat=chat,
                                                                  why=item.get("because"))}
        if k == "rule":
            scope = "game" if item.get("scope") == "game" else "all"
            path, before, after = rbxnotes.add_rule(item.get("text"), scope, project, with_snapshot=True)
            return {"path": path, "entry": record("rule", "create" if before is None else "edit", path, before, after,
                                                  "reviewer", chat=chat, why=item.get("because"))}
        if k == "profile":
            op = {"op": item.get("op") or "add"}
            for f in ("old", "text"):
                if item.get(f) is not None:
                    op[f] = item[f]
            out = rbxnotes.profile_ops([op], by="reviewer", chat=chat, why=item.get("because"))
            if not out.get("ok"):
                return {"why": out.get("why") or "Not saved."}
            _root, path = rbxnotes._about_path()
            return {"path": path, "entry": out.get("entry")}
        if k == "skill_patch":
            import rbxskills
            out = rbxskills.patch_skill(item.get("skill"), item.get("old"), item.get("new"), "reviewer",
                                        set((ctx or {}).get("loaded") or ()), project, chat=chat, why=item.get("because"))
            if not out.get("ok"):
                return {"why": out.get("why") or "Not saved."}
            return {"path": out["path"], "entry": out.get("entry")}
        if k == "skill_new":
            import rbxskills
            cat, _why = _category_problem(item)
            out = rbxskills.save_skill(item.get("name"), item.get("description") or summary_of(item), item.get("text"),
                                       category=cat)
            body = _read(out["path"])
            return {"path": out["path"], "title": out["name"],
                    "entry": record("skill", "create", out["path"], None, body, "reviewer", chat=chat, why=item.get("because"))}
    except (KitError, ValueError, OSError) as e:
        return {"why": str(e)}
    return {"why": "Not a kind Fridae learns."}


def _row(item, ctx, status):
    return {"id": _new_id(), "kind": item.get("kind") if isinstance(item, dict) else None,
            "title": _title_of(item) if isinstance(item, dict) else "?",
            "summary": summary_of(item) if isinstance(item, dict) else "?",
            "because": _clip(item.get("because"), 300) if isinstance(item, dict) else "", "status": status}


def apply(items, ctx):
    """Writes what the reviewer found (already checked by the app for quote, caps, scan and anchors), after the
    Python checks: [{id, kind, title, summary, because, status: saved|failed, path?, entry?, ok, why?, flag?}]."""
    out = []
    for item in (items or [])[:5]:
        row = _row(item, ctx, "failed")
        why, flag = check(item, ctx)
        if why is None:
            got = _write(item, ctx)
            why = got.get("why")
            if why is None:
                row.update(path=got["path"], entry=got.get("entry"), status="saved")
                if got.get("title"):
                    row["title"] = got["title"]
        row["ok"] = why is None
        if why:
            row["why"] = why
        if flag:
            row["flag"] = flag
        out.append(row)
    return out


def _pending_dir():
    return os.path.join(learn_dir(), PENDING)


def propose(items, ctx):
    """"Ask me first": the same checks, and each item that passes is kept in pending/<id>.json for the user to save or
    skip; nothing is written to Knowledge. [{id, kind, title, summary, because, status: pending|failed, ok, why?, flag?}]."""
    out = []
    d = _pending_dir()
    for item in (items or [])[:5]:
        row = _row(item, ctx, "failed")
        why, flag = check(item, ctx)
        row["ok"] = why is None
        if why:
            row["why"] = why
        else:
            row["status"] = "pending"
            if flag:
                row["flag"] = flag
            os.makedirs(d, exist_ok=True)
            keep = dict(row, at=time.time(), item=item, ctx={k: (ctx or {}).get(k) for k in ("chat", "project", "loaded", "review")},
                        chat=(ctx or {}).get("chat"), review=(ctx or {}).get("review"))
            rbxpaths.write_atomic(os.path.join(d, row["id"] + ".json"), json.dumps(keep, ensure_ascii=False).encode("utf-8"))
        out.append(row)
    return out


def _read_pending(pid):
    if not re.fullmatch(r"[0-9]+-[0-9a-f]+", str(pid or "")):
        return None, None
    path = os.path.join(_pending_dir(), pid + ".json")
    data = rbxpaths.read_json(path)
    return (data, path) if isinstance(data, dict) and data.get("item") else (None, path)


def pending():
    """What waits for the user's OK, oldest first (expired ones are dropped first)."""
    expire(time.time())
    d = _pending_dir()
    try:
        names = sorted(n for n in os.listdir(d) if n.endswith(".json"))
    except OSError:
        return []
    out = []
    for n in names:
        data, _p = _read_pending(n[:-5])
        if data:
            out.append({k: v for k, v in data.items() if k != "ctx"})
    out.sort(key=lambda x: float(x.get("at") or 0))
    return out


def _settle(path, data, status, name=None):
    """A decided pending item moves to decided/ (kept, never erased)."""
    d = os.path.join(learn_dir(), DECIDED)
    os.makedirs(d, exist_ok=True)
    data = dict(data, status=status, decided=time.time())
    rbxpaths.write_atomic(os.path.join(d, name or os.path.basename(path)), json.dumps(data, ensure_ascii=False).encode("utf-8"))
    try:
        os.remove(path)
    except OSError:
        pass


def decide(pending_id, action):
    """The user's Save or Skip on a pending item. Save writes it as apply does: {ok, id, status: saved|failed|rejected,
    path?, entry?, why?, flag?}."""
    if action not in ("save", "skip"):
        return {"ok": False, "id": pending_id, "why": "Say save or skip."}
    with _locked():
        data, path = _read_pending(pending_id)
        if data is None or not os.path.isfile(path):
            return {"ok": False, "id": pending_id, "why": "Nothing waits under that id."}
        if action == "skip":
            _settle(path, data, "rejected")
            return {"ok": True, "id": pending_id, "status": "rejected"}
        claiming = path + ".claiming"
        rbxpaths.replace(path, claiming)
    try:
        row = apply([data["item"]], data.get("ctx") or {})[0]
        row["id"] = pending_id
        if row["ok"]:
            with _locked():
                _settle(claiming, data, "saved", name=os.path.basename(path))
        else:
            with _locked():
                if os.path.isfile(claiming) and not os.path.exists(path):
                    rbxpaths.replace(claiming, path)
        return row
    except BaseException:
        try:
            with _locked():
                if os.path.isfile(claiming) and not os.path.exists(path):
                    rbxpaths.replace(claiming, path)
        except BaseException:
            pass
        raise


def expire(now):
    """Drops pending items older than 30 days, each with an `expire` line in the change history; how many went."""
    d = _pending_dir()
    try:
        names = [n for n in os.listdir(d) if n.endswith(".json")]
    except OSError:
        return 0
    gone = 0
    for n in names:
        pid = n[:-5]
        data, path = _read_pending(pid)
        if not data or now - float(data.get("at") or now) < PENDING_DAYS * 86400:
            continue
        with _locked():
            data, path = _read_pending(pid)
            if not data or not os.path.isfile(path) or now - float(data.get("at") or now) < PENDING_DAYS * 86400:
                continue
            kind = {"skill_patch": "skill", "skill_new": "skill"}.get(data["item"].get("kind"), data["item"].get("kind") or "note")
            _append({"id": _new_id(), "at": now, "by": "reviewer", "chat": data.get("chat"), "kind": kind,
                     "action": "expire", "path": path, "before": None, "after": None,
                     "why": "Waited 30 days for your OK: %s" % data.get("summary"), "flag": None})
            _settle(path, data, "expired")
        gone += 1
    return gone


# ------------------------------------------------------------ rbx learn
def _print(data, as_json):
    if as_json:
        print(json.dumps(data, ensure_ascii=False, indent=1))
    else:
        print(data if isinstance(data, str) else json.dumps(data, ensure_ascii=False, indent=1))


def cmd_history(a):
    _print(history(a.limit, a.before), a.json)


def cmd_undo(a):
    out = undo(a.id, a.by)
    _print(out, a.json)


def cmd_scan(a):
    import sys
    _print(scan(sys.stdin.read()), a.json)


def cmd_profile(a):
    import sys
    import rbxnotes
    raw = sys.stdin.read()
    try:
        data = json.loads(raw) if raw.strip() else {}
    except ValueError as e:
        _print({"ok": False, "text": rbxnotes.about_text(), "used": len(rbxnotes.about_text()),
                "cap": rbxnotes.ABOUT_CAP, "why": "Invalid JSON input: %s" % e}, a.json)
        return
    if not isinstance(data, dict):
        data = {}
    ops = data["ops"] if isinstance(data.get("ops"), list) else [{"op": "set", "text": data.get("text", "")}]
    _print(rbxnotes.profile_ops(ops, by=a.by or "user"), a.json)


def cmd_archive(a):
    try:
        _print(archive_skill(a.folder, a.by, a.why), a.json)
    except (KitError, OSError) as e:
        _print({"ok": False, "why": str(e)}, a.json)


def cmd_restore(a):
    try:
        _print(restore_skill(a.folder, a.by, a.why), a.json)
    except (KitError, OSError) as e:
        _print({"ok": False, "why": str(e)}, a.json)


def _stdin_json():
    import sys
    raw = sys.stdin.read()
    try:
        data = json.loads(raw) if raw.strip() else {}
    except ValueError:
        data = {}
    return data if isinstance(data, dict) else {}


def cmd_apply(a):
    data = _stdin_json()
    items = data.get("items") if isinstance(data.get("items"), list) else []
    ctx = data.get("ctx") if isinstance(data.get("ctx"), dict) else {}
    _print((propose if a.learn_cmd == "propose" else apply)(items, ctx), a.json)


def cmd_pending(a):
    _print(pending(), a.json)


def cmd_decide(a):
    _print(decide(a.id, a.action), a.json)


def register(sub):
    p = sub.add_parser("learn", help="the change history of the user's notes, rules and skills: history, undo, archive, restore, scan")
    s = p.add_subparsers(dest="learn_cmd")
    h = s.add_parser("history", help="the latest changes, newest first")
    h.add_argument("--limit", type=int, default=50)
    h.add_argument("--before", default=None, help="only changes older than this entry id")
    h.add_argument("--json", action="store_true")
    h.set_defaults(fn=cmd_history)
    u = s.add_parser("undo", help="put a change back (refused when the file was changed since)")
    u.add_argument("id")
    u.add_argument("--by", default="user")
    u.add_argument("--json", action="store_true")
    u.set_defaults(fn=cmd_undo)
    for name, fn, what in (("archive", cmd_archive, "put a skill away in its Skills/.archive folder (skill cleanup)"),
                           ("restore", cmd_restore, "bring an archived skill back into the library")):
        m = s.add_parser(name, help=what)
        m.add_argument("folder")
        m.add_argument("--by", default="cleanup")
        m.add_argument("--why", default=None)
        m.add_argument("--json", action="store_true")
        m.set_defaults(fn=fn)
    c = s.add_parser("scan", help="the safety scan of the text on standard input")
    c.add_argument("--json", action="store_true")
    c.set_defaults(fn=cmd_scan)
    pr = s.add_parser("profile", help="update Knowledge/About you.md from JSON on standard input")
    pr.add_argument("--by", default="user")
    pr.add_argument("--json", action="store_true")
    pr.set_defaults(fn=cmd_profile)
    for name, what in (("apply", "write what a review found (JSON {items, ctx} on standard input), by reviewer"),
                       ("propose", "keep what a review found for the user's OK (JSON {items, ctx} on standard input)")):
        ap = s.add_parser(name, help=what)
        ap.add_argument("--json", action="store_true")
        ap.set_defaults(fn=cmd_apply)
    pe = s.add_parser("pending", help="what waits for the user's OK")
    pe.add_argument("--json", action="store_true")
    pe.set_defaults(fn=cmd_pending)
    de = s.add_parser("decide", help="save or skip a pending item")
    de.add_argument("id")
    de.add_argument("action", choices=("save", "skip"))
    de.add_argument("--json", action="store_true")
    de.set_defaults(fn=cmd_decide)
    p.set_defaults(fn=lambda a: p.print_help())
