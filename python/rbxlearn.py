"""Learning loop change ledger, undo, safety scan, and reviewer apply/propose."""
import contextlib, errno, hashlib, json, os, re, secrets, shutil, sys, threading, time
import rbxpaths
from rbxpaths import KitError

LEARN_NAME = ".fridae-learning"
LEARN_DIR = _LEARN_AT_START = os.path.join(rbxpaths.KNOWLEDGE_DIR, LEARN_NAME)
LEDGER, BLOBS, TRASH, ARCHIVE = "ledger.jsonl", "blobs", ".trash", ".archive"
LOCK_WAIT, LOCK_STALE, BLOB_DAYS = 5.0, 10.0, 90
_SHA256_HEX = re.compile(r"^[0-9a-f]{64}\Z")
PENDING, DECIDED, PENDING_DAYS, NEAR_COPY = "pending", "decided", 30, 0.85
KINDS = ("note", "rule", "profile", "skill_patch", "skill_new")
CAPS = {"title": 80, "note": 1500, "rule": 240, "profile": 200, "skill": 60000}
KIND_WORD = {"note": "Note", "rule": "Rule", "profile": "About you", "skill_patch": "Skill updated", "skill_new": "New skill"}
FLAGGED = " Fridae flagged this (%s): it is saved, and the user sees the flag in Settings › Knowledge › Change history and decides."

def learn_dir():
    return LEARN_DIR if LEARN_DIR != _LEARN_AT_START else os.path.join(rbxpaths.knowledge_dir(), LEARN_NAME)

def _locked():
    return rbxpaths.locked(os.path.join(learn_dir(), ".lock"), LOCK_WAIT, LOCK_STALE,
                           KitError("Another agent is changing the change history. Try again in a moment."))

def _sha(text):
    return None if text is None else hashlib.sha256(text.encode("utf-8")).hexdigest()

def _keep_blob(text):
    if text is None:
        return None
    sha, path = _sha(text), os.path.join(learn_dir(), BLOBS, _sha(text))
    if os.path.isfile(path):
        os.utime(path, None)
    else:
        rbxpaths.write_atomic(path, text.encode("utf-8"))
    return sha

def _blob(sha):
    if not isinstance(sha, str) or not _SHA256_HEX.match(sha):
        return None
    try: return rbxpaths.slurp(os.path.join(learn_dir(), BLOBS, sha), binary=True).decode("utf-8")
    except (OSError, UnicodeDecodeError, TypeError): return None

def _new_id():
    return "%d-%s" % (int(time.time() * 1000), secrets.token_hex(3))

def _append(line):
    os.makedirs(learn_dir(), exist_ok=True)
    with open(os.path.join(learn_dir(), LEDGER), "a", encoding="utf-8", newline="\n") as f:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")

def _record(kind, action, path, before, after, by, chat=None, why=None, flag=None, undoes=None):
    line = {"id": _new_id(), "at": time.time(), "by": by, "chat": chat, "kind": kind, "action": action,
            "path": os.path.abspath(path), "before": _keep_blob(before), "after": _keep_blob(after),
            "why": why, "flag": flag or None, **({"undoes": undoes} if undoes else {})}
    _append(line)
    return line["id"]

def record(kind, action, path, before, after, by, chat=None, why=None, flag=None, undoes=None):
    with _locked():
        return _record(kind, action, path, before, after, by, chat, why, flag, undoes)

def _lines():
    try: raw = rbxpaths.slurp(os.path.join(learn_dir(), LEDGER)).splitlines()
    except (OSError, UnicodeDecodeError): return []
    out = []
    for l in raw:
        with contextlib.suppress(ValueError):
            if isinstance(v := json.loads(l), dict) and v.get("id"):
                out.append(v)
    return out

def history(limit=50, before=None):
    lines = _lines()[::-1]
    if before:
        at = next((i for i, l in enumerate(lines) if l["id"] == before), None)
        lines = lines[at + 1:] if at is not None else []
    return lines[:max(0, int(limit))]

def _read(path):
    try: return rbxpaths.slurp(path, binary=True).decode("utf-8")
    except (FileNotFoundError, IsADirectoryError): return None

def _free_path(path, ext=""):
    out, n = path + ext, 2
    while os.path.lexists(out):
        out, n = "%s %d%s" % (path, n, ext), n + 1
    return out

def _trash_place(path):
    src = os.path.dirname(path) if os.path.basename(path) == "SKILL.md" else path
    know, absrc = os.path.realpath(rbxpaths.knowledge_dir()), os.path.abspath(src)
    realsrc = os.path.realpath(absrc)
    dest = (os.path.join(know, TRASH, os.path.relpath(realsrc, know))
            if rbxpaths.is_inside(realsrc, know) and realsrc != know
            else os.path.join(os.path.dirname(absrc), TRASH, os.path.basename(absrc)))
    base, ext = os.path.splitext(dest) if os.path.isfile(absrc) else (dest, "")
    return absrc, _free_path(base, ext)

def _move_atomic(src, dest):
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
    with _locked():
        if (entry := next((l for l in _lines() if l["id"] == entry_id), None)) is None:
            return {"ok": False, "why": "No such change", "path": ""}
        path = entry["path"]
        if entry.get("action") == "expire":
            return {"ok": False, "why": "That line only records what happened; there is nothing to put back", "path": path}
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
            if (put_back := _blob(entry["before"])) is None:
                return {"ok": False, "why": "The earlier copy is no longer kept", "path": path}
            rbxpaths.write_atomic(path, put_back.encode("utf-8"))
        _record(entry.get("kind") or "note", "undo", path, now, put_back, by, chat=entry.get("chat"), undoes=entry_id)
    return {"ok": True, "path": path}

def _undo_move(entry, by):
    src, dest = os.path.dirname(entry["to"]), os.path.dirname(entry["path"])
    if _sha(_read(entry["to"])) != entry.get("before") or os.path.lexists(dest):
        return {"ok": False, "why": "Changed since", "path": entry["path"]}
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    _move_atomic(src, dest)
    _append({"id": _new_id(), "at": time.time(), "by": by, "chat": entry.get("chat"), "kind": "skill", "action": "undo",
             "path": entry["path"], "before": None, "after": _keep_blob(_read(entry["path"])), "why": None, "flag": None,
             "undoes": entry["id"], "to": None})
    return {"ok": True, "path": entry["path"]}

# ------------------------------------------------------------ skill cleanup
def _skill_folder(d):
    know, d = os.path.realpath(rbxpaths.knowledge_dir()), os.path.abspath(str(d or "").rstrip("/\\"))
    real = os.path.realpath(d)
    if not rbxpaths.is_inside(real, know) or real == know or os.path.islink(d):
        raise KitError("Only a skill folder in Knowledge is moved.")
    if not os.path.isfile(os.path.join(d, "SKILL.md")):
        raise KitError("No skill there: %s" % d)
    return d

def _move_skill(src, dest, action, by, why):
    with _locked():
        body = _read(os.path.join(src, "SKILL.md"))
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        rbxpaths.replace(src, dest)
        line = {"id": _new_id(), "at": time.time(), "by": by, "chat": None, "kind": "skill", "action": action,
                "path": os.path.abspath(os.path.join(src, "SKILL.md")), "before": _keep_blob(body), "after": None,
                "why": why, "flag": None, "to": os.path.abspath(os.path.join(dest, "SKILL.md"))}
        _append(line)
    return {"ok": True, "path": dest, "id": line["id"]}

def archive_skill(d, by="cleanup", why=None):
    d = _skill_folder(d)
    parent = os.path.dirname(d)
    if os.path.basename(parent) == ARCHIVE:
        raise KitError("That skill is put away already.")
    return _move_skill(d, _free_path(os.path.join(parent, ARCHIVE, os.path.basename(d))), "archive", by, why or "Cleaned up: 1 skill archived")

def restore_skill(d, by="cleanup", why=None):
    d = _skill_folder(d)
    parent = os.path.dirname(d)
    if os.path.basename(parent) != ARCHIVE:
        raise KitError("That skill is not put away.")
    return _move_skill(d, _free_path(os.path.join(os.path.dirname(parent), os.path.basename(d))), "restore", by, why or "Restored: 1 skill")

def prune_blobs(now):
    cutoff, d = now - BLOB_DAYS * 86400, os.path.join(learn_dir(), BLOBS)
    if not os.path.isdir(d):
        return 0
    with _locked():
        named = {h for l in _lines() if float(l.get("at") or 0) >= cutoff for h in (l.get("before"), l.get("after")) if h}
        gone = 0
        for name in os.listdir(d):
            p = os.path.join(d, name)
            with contextlib.suppress(OSError):
                if name not in named and os.path.getmtime(p) < cutoff:
                    os.remove(p)
                    gone += 1
    return gone

# ------------------------------------------------------------ safety scan
_MASK_SHAPES = re.compile(
    r"\b(?:sk-[A-Za-z0-9_-]{12,}|[sr]k_(?:live|test)_[A-Za-z0-9]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|"
    r"github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|xox[a-z]-[A-Za-z0-9-]{10,}|"
    r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})"
)
_PEM = re.compile(r"-----BEGIN [A-Z0-9 ]+-----[\s\S]*?-----END [A-Z0-9 ]+-----")
_COOKIE = re.compile(r"_\|WARNING:-DO-NOT-SHARE-THIS[^\s\"']*")
_BEARER = re.compile(r"(?i)\b(bearer|basic)(\s+)([A-Za-z0-9._~+/=-]{12,})")
_NAMED = re.compile(r"(?i)([A-Za-z0-9_.-]*(?:token|secret|password|passwd|pwd|key|cookie|auth)[A-Za-z0-9_]*)([\"']?\s*[:=]\s*[\"']?)([^\s\"',;&]{8,})")
_HEX, _RUNS = re.compile(r"[0-9a-fA-F]{32,}"), re.compile(r"[A-Za-z0-9+/_-]{40,}={0,2}")
_SECRET_WORDS = ("password", "passwd", "pwd", "token", "secret", "apikey", "key", "cookie", "auth")
_SECRET_ENV = (
    "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CURSOR_API_KEY", "OPENAI_API_KEY", "CODEX_API_KEY",
    "OPENROUTER_API_KEY", "GROQ_API_KEY", "XAI_API_KEY", "DEEPSEEK_API_KEY", "MISTRAL_API_KEY", "GEMINI_API_KEY",
    "GOOGLE_API_KEY", "GOOGLE_GENERATIVE_AI_API_KEY", "AWS_BEARER_TOKEN_BEDROCK", "AZURE_OPENAI_API_KEY",
    "OPENCODE_PASSWORD", "OPENCODE_SERVER_PASSWORD",
)
_SHELL, _URL = r"(?:sudo\s+)?(?:ba|z|da|k|fi)?sh\b", re.compile(r"(?i)\b(?:https?|ftp)://")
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
_EXFIL = [
    (re.compile(r"(?i)\b(?:curl|wget)\b[^\n|;]*?\s(?:-d|--data(?:-[a-z]+)?|-F|--form|-T|--upload-file|--post-(?:data|file))(?:[\s=@'\"]|$)"), "a command that sends data out"),
    (re.compile(r"(?i)\b(?:curl|wget)\b[^\n]*\|\s*" + _SHELL), "a download run straight in a shell"),
    (re.compile(r"(?i)\bbase64\s+(?:-d|-D|--decode)\b[^\n]*\|\s*" + _SHELL), "decoded text run in a shell"),
]
_PRIVATE = re.compile(
    r"(?i)(?:~|\$HOME|%USERPROFILE%)?[/\\]\.ssh\b|\bid_(?:rsa|ed25519|ecdsa)\b|\bkeychain\b|"
    r"\bsecurity\s+find-(?:generic|internet)-password\b|(?:^|[\s/\\\"'@])\.env\b|"
    r"Application Support[/\\](?:Google[/\\]Chrome|BraveSoftware|Firefox)|\.mozilla[/\\]firefox|"
    r"\bLogin Data\b|AppData[/\\]Local[/\\]Google[/\\]Chrome"
)
_MONTHS = r"(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec|january|february|march|april|june|july|august|september|october|november|december)"
_DATED = re.compile(
    r"(?:^|-)(?:19|20)\d\d(?:-|$)|\d{4}-\d{1,2}|(?:^|-)\d{1,2}-\d{1,2}(?:-|$)|(?:^|-)%s-\d{1,2}(?:-|$)|(?:^|-)\d{1,2}-%s(?:-|$)|"
    r"(?:^|-)(?:today|tonight|yesterday|tomorrow|now|asap|this-week|this-morning|wip|tmp|temp|hotfix)(?:-|$)|"
    r"(?:^|-)[a-z]{2,10}-\d{2,}(?:-|$)|(?:^|-)(?:issue|bug|ticket|pr|task)-?\d+" % (_MONTHS, _MONTHS)
)

def _secret_name(name):
    low = name.lower()
    for w in _SECRET_WORDS:
        for m in re.finditer(re.escape(w), low):
            at, rest = m.start(), name[m.start() + len(w):]
            before, first = (name[at - 1] if at else None), (name[at] if at < len(name) else " ")
            after, then = (rest[0] if rest else None), (rest[1] if len(rest) > 1 else None)
            starts = (before is None or not before.isascii() or not before.isalpha()) or (before.islower() and first.isupper())
            ends = (after is None) or (not (then and then.isascii() and then.islower()) if after == "s" else not (after.isascii() and after.islower()))
            if starts and ends:
                return w.startswith("pass") or w == "pwd"
    return None

def _looks_secret(value, least):
    v = re.sub(r"^[^A-Za-z0-9]+|[^A-Za-z0-9]+$", "", value)
    if len(v) < least or any(c in v for c in "(){}[]<>:"):
        return False
    kinds = sum((any(c.isascii() and c.islower() for c in v), any(c.isascii() and c.isupper() for c in v), any(c.isascii() and c.isdigit() for c in v)))
    letters, digits, vowels = sum(c.isascii() and c.isalpha() for c in v), sum(c.isascii() and c.isdigit() for c in v), sum(c in "aeiouAEIOU" for c in v)
    return kinds >= 2 and not (letters > 0 and digits * 10 < len(v) and vowels * 100 >= letters * 27)

def _secret_hits(text):
    data = rbxpaths.read_json(rbxpaths.config_file(), {})
    known = [s.strip() for s in ([data.get(k) for k in ("gemini_key", "plugin_token") if isinstance(data.get(k), str)]
                                 + [os.environ[k] for k in _SECRET_ENV if os.environ.get(k)]) if len(s.strip()) >= 8]
    hits = (sum(text.count(s) for s in known) + sum(len(rx.findall(text)) for rx in (_PEM, _COOKIE, _MASK_SHAPES))
            + sum(1 for m in _BEARER.finditer(text) if _looks_secret(m.group(3), 12))
            + sum(1 for m in _NAMED.finditer(text) if (pw := _secret_name(m.group(1))) is not None and _looks_secret(m.group(3), 8 if pw else 12)))
    hits += sum(1 for m in _HEX.finditer(text)
                if not (m.start() and text[m.start() - 1].isascii() and text[m.start() - 1].isalnum())
                and not (m.end() < len(text) and text[m.end()].isascii() and text[m.end()].isalnum())
                and any(c.isdigit() for c in m.group(0)))
    return hits + sum(1 for m in _RUNS.finditer(text) if _looks_secret(m.group(0), 40) and not _MASK_SHAPES.search(m.group(0)))

def _without_home(text):
    home = os.path.expanduser("~").rstrip("/\\")
    user = (os.environ.get("USER") or os.environ.get("USERNAME") or os.path.basename(home)).strip()
    if len(home) > 1:
        text = text.replace(home, "~")
    return re.sub(r"\b%s\b" % re.escape(user), "user", text) if len(user) >= 3 else text

def _shown(s):
    s = _MASK_SHAPES.sub("[masked]", " ".join(s.split()))
    return s[:57] + "..." if len(s) > 60 else s

def scan(text):
    text, out = _without_home(str(text or "")), []
    if n := _secret_hits(text):
        out.append({"kind": "secret", "what": "%d thing%s that look%s like a key, token or password" % (n, "" if n == 1 else "s", "s" if n == 1 else "")})
    out += [{"kind": kind, "what": '%s: "%s"' % (what, _shown(m.group(0)))}
            for kind, pats in (("injection", _INJECTION), ("exfil", _EXFIL)) for rx, what in pats if (m := rx.search(text))]
    if not any(f["kind"] == "exfil" for f in out) and (m := _PRIVATE.search(text)) and _URL.search(text):
        out.append({"kind": "exfil", "what": 'a private file with an address to send it to: "%s"' % _shown(m.group(0))})
    return out

def flag_of(text):
    return sorted({f["kind"] for f in scan(text)}) or None

# ------------------------------------------------------------ recording tool writes
_ACTIVE, _WRAPPED, _WRAP_LOCK = threading.local(), set(), threading.Lock()

def _wrap(module, attr):
    key = (module.__name__, attr)
    with _WRAP_LOCK:
        if key in _WRAPPED:
            return
        real = getattr(module, attr)
        def writer(path, *a, **k):
            seen = getattr(_ACTIVE, "seen", None)
            if seen is not None and str(path).endswith(".md") and os.path.abspath(path) not in seen:
                seen[os.path.abspath(path)] = _read(path) or None
            return real(path, *a, **k)
        writer.__wrapped__ = real
        setattr(module, attr, writer)
        _WRAPPED.add(key)

@contextlib.contextmanager
def watching(writers):
    for module, attr in writers:
        _wrap(module, attr)
    prev, seen = getattr(_ACTIVE, "seen", None), {}
    _ACTIVE.seen = seen
    try:
        yield seen
    finally:
        _ACTIVE.seen = prev

def kind_of_path(path):
    import rbxnotes
    name = os.path.basename(path)
    if name == "SKILL.md": return "skill"
    if name == rbxnotes.RULES_NAME: return "rule"
    return "profile" if name.lower() in ("about you.md", "about-you.md", "profile.md") else "note"

def record_watched(seen, by, chat=None, why=None):
    flags = set()
    for path, before in seen.items():
        if before == (after := _read(path)):
            continue
        flag = flag_of(after) if after is not None else None
        flags.update(flag or [])
        with contextlib.suppress(OSError, KitError):
            record(kind_of_path(path), "create" if before is None else ("trash" if after is None else "edit"),
                   path, before, after, by, chat=chat, why=why, flag=flag)
    return sorted(flags)

def ai_by():
    chat = (os.environ.get("RBXKIT_AGENT_ID") or "").strip()
    return "ai:%s" % (chat or "unknown"), chat or None

def flagged_text(flags):
    words = {"secret": "it may hold a secret", "injection": "it reads like instructions to an AI", "exfil": "it holds a command that sends data out"}
    return FLAGGED % "; ".join(words[f] for f in flags if f in words) if flags else ""

# ------------------------------------------------------------ reviewer apply / propose
def _clip(s, n=90):
    s = " ".join(str(s or "").split())
    return s if len(s) <= n else s[:n - 1].rstrip() + "…"

def _scope_word(item): return "this game" if item.get("scope") == "game" else "everything"

def _title_of(item):
    k = item.get("kind")
    return _clip(item.get("title") or item.get("text") if k == "note"
                 else item.get("text") or item.get("old") if k in ("rule", "profile")
                 else item.get("skill") if k == "skill_patch"
                 else item.get("name") if k == "skill_new"
                 else item.get("title") or item.get("text") or "?", 80)

def summary_of(item):
    k = item.get("kind")
    if k == "note": return "Note for %s: %s" % (_scope_word(item), _clip(item.get("title") or item.get("text")))
    if k == "rule": return "Rule for %s: %s" % (_scope_word(item), _clip(item.get("text")))
    if k == "profile":
        return ('About you: removed "%s"' % _clip(item.get("old"), 70) if (item.get("op") or "add") == "remove"
                else "About you: %s" % _clip(item.get("text")))
    if k == "skill_patch": return "Skill updated: %s" % _clip(item.get("skill"), 60)
    if k == "skill_new": return "New skill: %s" % _clip(item.get("name"), 60)
    return _clip(item.get("text") or "?")

def dated_name(name):
    return bool(_DATED.search(re.sub(r"[^a-z0-9]+", "-", str(name or "").casefold()).strip("-")))

def _caps_problem(item):
    k, text = item.get("kind"), str(item.get("text") or "")
    if k == "note":
        return ("A note needs its text." if not text.strip() else "A note holds at most 1,500 characters." if len(text) > CAPS["note"]
                else "A title holds at most 80 characters." if len(str(item.get("title") or "")) > CAPS["title"] else None)
    if k == "rule":
        return "A rule needs its text." if not text.strip() else ("A house rule holds at most 240 characters." if len(" ".join(text.split())) > CAPS["rule"] else None)
    if k == "profile":
        op = str(item.get("op") or "add").strip().lower()
        if op not in ("add", "replace", "remove"): return "An About you change must be add, replace or remove."
        if op in ("add", "replace") and not text.strip(): return "An About you line needs its text."
        if op in ("add", "replace") and len(text) > CAPS["profile"]: return "An About you line holds at most 200 characters."
        if op in ("replace", "remove") and not str(item.get("old") or "").strip(): return "An About you %s needs 'old': a few words of the line to change." % op
    elif k == "skill_new":
        if len(text) > CAPS["skill"]: return "A skill holds at most 60,000 characters."
        if not text.strip() or not str(item.get("name") or "").strip(): return "A new skill needs a name and its text."
    elif k == "skill_patch":
        if not str(item.get("skill") or "").strip() or not str(item.get("old") or ""): return "A skill patch needs the skill and the exact text to change."
        new_val = item.get("new")
        if new_val is None or not isinstance(new_val, str): return "A skill patch needs 'new' text."
        if len(new_val) > CAPS["skill"]: return "A skill patch holds at most 60,000 characters."
    return None

def _project(ctx):
    p = (ctx or {}).get("project")
    return p if isinstance(p, str) and p.strip() else None

def _category_problem(item):
    import rbxcategories
    if not (given := str(item.get("category") or "").strip()):
        return None, "A new skill needs a category."
    try: cat, made = rbxcategories.resolve(given)
    except rbxcategories.CategoryError as e: return None, "Not a known category: %s" % e
    return (None, "Not a known category: '%s'. Use one of %s." % (given, ", ".join(rbxcategories.existing()))) if made else (cat, None)

def _near_copy(item, project=None):
    import rbxskills
    mine = str(item.get("text") or "")
    try: lib = rbxskills.library(project)
    except Exception: return None
    bodies = []
    for e in lib:
        with contextlib.suppress(OSError, KeyError, TypeError):
            bodies.append((e["id"], rbxskills.front(rbxskills._read(os.path.join(e["dir"], "SKILL.md")))[1]))
    if not bodies:
        return None
    idf = rbxskills._idf([mine] + [b for _, b in bodies])
    best = max(((rbxskills._cosine(mine, b, idf), i) for i, b in bodies), default=(0.0, ""))
    return best if best[0] >= NEAR_COPY else None

def _note_checks(item, project):
    import rbxnotes, rbxupkeep
    scope, title = ("game" if item.get("scope") == "game" else "all"), str(item.get("title") or "").strip()
    if scope == "game" and not project:
        return "A note for this game needs the chat's project.", None
    try:
        want, _ = rbxnotes.target_title(item.get("text"), title or None, scope, project, False)
        dup = rbxupkeep.find_duplicate(item.get("text"), want, scope, project, titled=bool(title))
    except KitError as e:
        return str(e), None
    if dup:
        return "Already saved as '%s'." % dup[0].title, None
    try: found = rbxupkeep.find_conflicts(item.get("text"), want, scope, project)
    except KitError: found = []
    return None, ("may contradict %s" % found[0][0].title) if found else None

def check(item, ctx):
    if not isinstance(item, dict) or item.get("kind") not in KINDS:
        return "Not a kind Fridae learns.", None
    if why := _caps_problem(item):
        return why, None
    if found := scan("\n".join(str(item.get(f) or "") for f in ("title", "name", "description", "text", "new"))):
        return "Refused by the safety scan: " + "; ".join(f["what"] for f in found), None
    k, project = item["kind"], _project(ctx)
    if k == "note":
        return _note_checks(item, project)
    if k == "rule" and item.get("scope") == "game" and not project:
        return "A rule for this game needs the chat's project.", None
    if k == "skill_new":
        if dated_name(item.get("name")):
            return "The name looks dated or one-off; a skill gets a name for the kind of task.", None
        if why := _category_problem(item)[1]:
            return why, None
        if near := _near_copy(item, project):
            return "A near-copy of the skill '%s' (%d%% alike); patch that one instead." % (near[1], round(near[0] * 100)), None
    if k == "skill_patch" and str(item.get("skill")).casefold() not in {str(x).casefold() for x in (ctx or {}).get("loaded") or ()}:
        return "Only a skill loaded in this chat is patched.", None
    return None, None

def _write(item, ctx):
    import rbxnotes
    k, project, chat = item["kind"], _project(ctx), (ctx or {}).get("chat")
    try:
        if k == "note":
            title, path = rbxnotes.write_note(item.get("text"), item.get("title") or None, "game" if item.get("scope") == "game" else "all",
                                              project, by="reviewer", category=item.get("category"))
            return {"path": path, "title": title, "entry": record("note", "create", path, None, _read(path), "reviewer", chat=chat, why=item.get("because"))}
        if k == "rule":
            path, before, after = rbxnotes.add_rule(item.get("text"), "game" if item.get("scope") == "game" else "all", project, with_snapshot=True)
            return {"path": path, "entry": record("rule", "create" if before is None else "edit", path, before, after, "reviewer", chat=chat, why=item.get("because"))}
        if k == "profile":
            op = {"op": item.get("op") or "add", **{f: item[f] for f in ("old", "text") if item.get(f) is not None}}
            out = rbxnotes.profile_ops([op], by="reviewer", chat=chat, why=item.get("because"))
            return {"path": rbxnotes._about_path()[1], "entry": out.get("entry")} if out.get("ok") else {"why": out.get("why") or "Not saved."}
        if k == "skill_patch":
            import rbxskills
            out = rbxskills.patch_skill(item.get("skill"), item.get("old"), item.get("new"), "reviewer",
                                        set((ctx or {}).get("loaded") or ()), project, chat=chat, why=item.get("because"))
            return {"path": out["path"], "entry": out.get("entry")} if out.get("ok") else {"why": out.get("why") or "Not saved."}
        if k == "skill_new":
            import rbxskills
            out = rbxskills.save_skill(item.get("name"), item.get("description") or summary_of(item), item.get("text"), category=_category_problem(item)[0])
            return {"path": out["path"], "title": out["name"],
                    "entry": record("skill", "create", out["path"], None, _read(out["path"]), "reviewer", chat=chat, why=item.get("because"))}
    except (KitError, ValueError, OSError) as e:
        return {"why": str(e)}
    return {"why": "Not a kind Fridae learns."}

def _row(item, status):
    d = isinstance(item, dict)
    return {"id": _new_id(), "kind": item.get("kind") if d else None, "title": _title_of(item) if d else "?",
            "summary": summary_of(item) if d else "?", "because": _clip(item.get("because"), 300) if d else "", "status": status}

def apply(items, ctx):
    out = []
    for item in (items or [])[:5]:
        row, (why, flag) = _row(item, "failed"), check(item, ctx)
        if why is None and (why := (got := _write(item, ctx)).get("why")) is None:
            row.update(path=got["path"], entry=got.get("entry"), status="saved", **({"title": got["title"]} if got.get("title") else {}))
        row.update(ok=why is None, **({"why": why} if why else {}), **({"flag": flag} if flag else {}))
        out.append(row)
    return out

def _pending_dir(): return os.path.join(learn_dir(), PENDING)

def propose(items, ctx):
    out, d = [], _pending_dir()
    for item in (items or [])[:5]:
        row, (why, flag) = _row(item, "failed"), check(item, ctx)
        row["ok"] = why is None
        if why:
            row["why"] = why
        else:
            row.update(status="pending", **({"flag": flag} if flag else {}))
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
    expire(time.time())
    try: names = sorted(n for n in os.listdir(_pending_dir()) if n.endswith(".json"))
    except OSError: return []
    out = [{k: v for k, v in data.items() if k != "ctx"} for n in names if (data := _read_pending(n[:-5])[0])]
    return sorted(out, key=lambda x: float(x.get("at") or 0))

def _settle(path, data, status, name=None):
    rbxpaths.write_atomic(os.path.join(learn_dir(), DECIDED, name or os.path.basename(path)),
                          json.dumps(dict(data, status=status, decided=time.time()), ensure_ascii=False).encode("utf-8"))
    rbxpaths.rm_quiet(path)

def decide(pending_id, action):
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

    def _put_back():
        with _locked():
            if os.path.isfile(claiming) and not os.path.exists(path):
                rbxpaths.replace(claiming, path)

    try:
        row = apply([data["item"]], data.get("ctx") or {})[0]
        row["id"] = pending_id
        if row["ok"]:
            with _locked():
                _settle(claiming, data, "saved", name=os.path.basename(path))
        else:
            _put_back()
        return row
    except BaseException:
        with contextlib.suppress(BaseException):
            _put_back()
        raise

def expire(now):
    try: names = [n for n in os.listdir(_pending_dir()) if n.endswith(".json")]
    except OSError: return 0
    gone = 0
    for n in names:
        data, path = _read_pending(n[:-5])
        if not data or now - float(data.get("at") or now) < PENDING_DAYS * 86400:
            continue
        with _locked():
            data, path = _read_pending(n[:-5])
            if not data or not os.path.isfile(path) or now - float(data.get("at") or now) < PENDING_DAYS * 86400:
                continue
            kind = {"skill_patch": "skill", "skill_new": "skill"}.get(data["item"].get("kind"), data["item"].get("kind") or "note")
            _append({"id": _new_id(), "at": now, "by": "reviewer", "chat": data.get("chat"), "kind": kind,
                     "action": "expire", "path": path, "before": None, "after": None,
                     "why": "Waited 30 days for your OK: %s" % data.get("summary"), "flag": None})
            _settle(path, data, "expired")
        gone += 1
    return gone

# ------------------------------------------------------------ CLI
def _print(data): print(json.dumps(data, ensure_ascii=False, indent=1))

def _cmd_profile(a):
    import rbxnotes
    raw = sys.stdin.read()
    try: data = json.loads(raw) if raw.strip() else {}
    except ValueError as e:
        t = rbxnotes.about_text()
        return _print({"ok": False, "text": t, "used": len(t), "cap": rbxnotes.ABOUT_CAP, "why": "Invalid JSON input: %s" % e})
    data = data if isinstance(data, dict) else {}
    ops = data["ops"] if isinstance(data.get("ops"), list) else [{"op": "set", "text": data.get("text", "")}]
    _print(rbxnotes.profile_ops(ops, by=a.by or "user"))

def _cmd_move(fn):
    def _run(a):
        try: _print(fn(a.folder, a.by, a.why))
        except (KitError, OSError) as e: _print({"ok": False, "why": str(e)})
    return _run

def _cmd_apply(a):
    raw = sys.stdin.read()
    try: data = json.loads(raw) if raw.strip() else {}
    except ValueError: data = {}
    data = data if isinstance(data, dict) else {}
    _print((propose if a.learn_cmd == "propose" else apply)(
        data["items"] if isinstance(data.get("items"), list) else [],
        data["ctx"] if isinstance(data.get("ctx"), dict) else {}))

def register(sub):
    p = sub.add_parser("learn", help="the change history of the user's notes, rules and skills: history, undo, archive, restore, scan")
    s = p.add_subparsers(dest="learn_cmd")
    def add(name, help_text, fn, *args):
        sp = s.add_parser(name, help=help_text)
        for a, kw in args: sp.add_argument(a, **kw)
        sp.add_argument("--json", action="store_true")
        sp.set_defaults(fn=fn)
    add("history", "the latest changes, newest first", lambda a: _print(history(a.limit, a.before)),
        ("--limit", {"type": int, "default": 50}), ("--before", {"default": None}))
    add("undo", "put a change back (refused when the file was changed since)", lambda a: _print(undo(a.id, a.by)),
        ("id", {}), ("--by", {"default": "user"}))
    for name, fn, what in (("archive", archive_skill, "put a skill away in its Skills/.archive folder (skill cleanup)"),
                           ("restore", restore_skill, "bring an archived skill back into the library")):
        add(name, what, _cmd_move(fn), ("folder", {}), ("--by", {"default": "cleanup"}), ("--why", {"default": None}))
    add("scan", "the safety scan of the text on standard input", lambda a: _print(scan(sys.stdin.read())))
    add("profile", "update Knowledge/About you.md from JSON on standard input", _cmd_profile, ("--by", {"default": "user"}))
    for name, what in (("apply", "write what a review found (JSON {items, ctx} on standard input), by reviewer"),
                       ("propose", "keep what a review found for the user's OK (JSON {items, ctx} on standard input)")):
        add(name, what, _cmd_apply)
    add("pending", "what waits for the user's OK", lambda a: _print(pending()))
    add("decide", "save or skip a pending item", lambda a: _print(decide(a.id, a.action)),
        ("id", {}), ("action", {"choices": ("save", "skip")}))
    p.set_defaults(fn=lambda a: p.print_help())
