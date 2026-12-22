"""Unified skill library for every AI in Fridae (Claude, Gemini, Cursor, OpenCode, Codex)."""
import collections, contextlib, hashlib, json, math, os, re, shutil, sys, threading, time, uuid

import rbxpaths

KIT, HOME = rbxpaths.KIT, os.path.expanduser("~")
DESC_MAX, READ_MAX, FILES_MAX, WHY_MAX, SKILL_TEXT_MAX = 170, 100_000, 80, 60, 60_000
OWNERS, APPLIES = ("app", "shipped", "community", "user"), ("game", "plain", "both")
APP_ONLY = {"built-in-browser", "chrome-browser", "computer-use", "docs", "google-workspace", "morning", "import-memory"}
ORIGIN_LABEL = {
    "app": "built into Fridae", "shipped": "shipped with Fridae", "user": "your library",
    "project": "this project", "claude": "Claude Code", "claude-plugin": "a Claude Code plugin",
    "vault": "the Fridae vault", "synced": "synced from Claude",
    "synced-plugin": "a plugin synced from Claude", "other": "another AI tool",
}
CLAUDE_NATIVE = {"project", "claude", "claude-plugin"}
_FM_RE = re.compile(r"^(\ufeff?---[ \t]*\r?\n)(.*?)(\r?\n---[ \t]*(?:\r?\n|$))", re.S)
_BAD_NAME = re.compile(r"""^[\[\]{}"'&*!|>%@`#,]""")
SEARCH_FIELDS = {"title": 2.0, "desc": 1.5, "examples": 3.0}
CORE = (
    "brainstorming", "systematic-debugging", "test-driven-development", "verification-before-completion",
    "writing-plans", "ui-ux-pro-max", "workflow", "playtest", "ui-design", "game-bible", "game-design", "critic",
)
OTHER_SKILLS = ("Other skills: search with rbx_skill (action search) when a task needs know-how you do not have; the "
                "app also suggests matching skills on your messages.")
CLAUDE_PREFERS = "When a Fridae skill (rbx_skill) and a Claude Code skill cover the same thing, use the Fridae one."
LOAD_TAIL = ("\n\n---\nPaths in this skill are relative to its base directory. Read its files with rbx_skill action "
             "'read' (name, path) or your own file tools, and run its scripts from a shell by their full path.")
OVERLAP, IMPORT_EVERY, LOCK_WAIT, LOCK_STALE = 0.60, 60, 5.0, 120.0
SOURCE_FILE, DECISIONS, INCOMING, REPLACED, STAMP = ".fridae-source.json", ".decisions.json", ".incoming", ".replaced", ".imported"
UPDATE_SUFFIX, CHOICES, ADVICE = " (update)", ("keep", "replace", "merge", "keep_both"), ("keep", "replace", "merge")
APP_SKILL = "That is one of Fridae's own skills."
SKIP_DIRS, TEXT_EXT = ("__pycache__", "node_modules"), (".md", ".lua", ".txt")
_DEVICE_NAMES = {"con", "prn", "aux", "nul"} | {"com%d" % i for i in range(1, 10)} | {"lpt%d" % i for i in range(1, 10)}
INSTALLED_FILE, OLD_COPY_MIN, NOTE_OPEN_MAX = ".fridae-installed.json", 0.9, 20
_WINDOWS_RUNNABLE = (".exe", ".com", ".bat", ".cmd", ".ps1", ".vbs", ".msi", ".scr", ".sh")
VAULT_SKILL = "This skill comes with Fridae's vault; save a note instead, or save your own copy with rbx_skill save."
READ_FIRST = "Load or read the skill first, so the patch matches its text."
OTHER_TOOL = "This skill belongs to another tool's folder, which Fridae never rewrites; save your own copy with rbx_skill save."
STALE = "One of them changed since the suggestion; check them again."
NOT_MINE = "One of them is not in your skills library; check them again."
MERGE_KEEPS = ("applies", "examples", "core", "source", "licence", "owner")
KEEP_APP_WHY = "Fridae's own skill is kept, as it always is; the other copy is set aside in skills/.replaced, where it can be found again."
INDEX_FIELDS = ("id", "name", "description", "examples", "applies", "core", "owner", "source", "licence",
                "supersedes", "updated", "credit", "dir", "origin", "category")
_SKILL_FM_CACHE, _BASE_CACHE, _RECORD_CACHE, _REALPATH_CACHE = {}, {}, {}, {}
_SKILLS_LOCK = threading.Lock()
_SKILL_FM_MAX = 512
_FM_KEY_RE = re.compile(r"^([A-Za-z_][\w.-]*):[ \t]*(.*)$")
_FM_ITEM_RE = re.compile(r"^[ \t]*-[ \t]+(.*)$")
_FM_KEY_ONLY_RE = re.compile(r"^([A-Za-z_][\w.-]*):")
_FM_DASH_RE = re.compile(r"^-[ \t]")
_SAFE_RE = re.compile(r'[\\/:*?"<>|\x00-\x1f]')
_NAME_KEY_RE = re.compile(r"[-_\s]+")
_SAVE_NAME_RE = re.compile(r"[^a-z0-9-]+")
_UNFILL_KIT_RE = re.compile(r"\{\{RBXKIT(?:_WIN)?\}\}([^\s`'\"()<>\[\]]+)")
_MERGED_FM_RE = re.compile(r"^---\r?\n.*?\r?\n---\r?\n?", re.S)
_MERGED_H_RE = re.compile(r"#[ \t]")

def _invalidate_skills_cache(path=None):
    """Forget derived caches after a write. With a path, drop that file's (or folder's) cached frontmatter only."""
    with _SKILLS_LOCK:
        _BASE_CACHE.clear()
        _RECORD_CACHE.clear()
        _REALPATH_CACHE.clear()
        if path is None:
            _SKILL_FM_CACHE.clear()
            return
        target = os.path.abspath(path)
        for key in [k for k in _SKILL_FM_CACHE if k[0] == target or k[0].startswith(target + os.sep)]:
            del _SKILL_FM_CACHE[key]

def kit_roots(kit=None):
    vault = os.path.join(kit or KIT, "vault")
    try:
        with os.scandir(vault) as it:
            names = sorted((e.name for e in it if not e.name.startswith((".", "_")) and e.is_dir()),
                           key=lambda n: (n != "Fridae", n.casefold()))
    except OSError:
        return []
    return [("vault/%s/Skills" % n, "shipped") for n in names
            if os.path.isdir(os.path.join(vault, n, "Skills"))]

def claude_dir():
    d = os.environ.get("FRIDAE_USER_CLAUDE") or os.environ.get("CLAUDE_CONFIG_DIR")
    return d if d and os.path.isdir(d) else os.path.join(HOME, ".claude")

def _read(path, limit=None):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read(limit) if limit else f.read()

def _unquote(val):
    if len(val) > 1 and val[0] == val[-1] == '"':
        # front_with writes JSON strings, so escapes such as \n and \" round-trip exactly.
        try:
            out = json.loads(val)
            return out if isinstance(out, str) else val[1:-1]
        except ValueError:
            return val[1:-1].replace('\\"', '"').replace("\\\\", "\\")
    return val[1:-1].replace("''", "'") if len(val) > 1 and val[0] == val[-1] == "'" else val

def _front_scalar(v):
    s = str(v)
    if _BAD_NAME.match(s) or ": " in s or s != s.strip() or "\n" in s or "\r" in s or "#" in s:
        return json.dumps(s, ensure_ascii=False)
    return s

def _front_flow_item(v):
    s = str(v)
    if not s or _BAD_NAME.match(s) or s != s.strip() or ": " in s or any(c in s for c in ",\n\r[]{}#"):
        return json.dumps(s, ensure_ascii=False)
    return s

def _split_flow_items(s):
    """Items of a YAML flow sequence, respecting quoted strings (so an item may itself contain a comma or `]`)."""
    items, buf, quote, esc = [], [], None, False
    for ch in s:
        if esc:
            buf.append(ch)
            esc = False
            continue
        if quote:
            buf.append(ch)
            if ch == "\\" and quote == '"':
                esc = True
            elif ch == quote:
                quote = None
            continue
        if ch in ("'", '"'):
            quote = ch
            buf.append(ch)
        elif ch == ",":
            items.append("".join(buf).strip())
            buf = []
        else:
            buf.append(ch)
    items.append("".join(buf).strip())
    return [x for x in items if x]

def front(text):
    m = _FM_RE.match(text)
    if not m:
        return {}, text
    fm, key, block = {}, None, False
    for line in m.group(2).splitlines():
        mm, item = _FM_KEY_RE.match(line), _FM_ITEM_RE.match(line)
        if mm:
            key, val = mm.group(1), mm.group(2).strip()
            block = val in (">", "|", ">-", "|-", ">+", "|+")
            fm[key] = ("" if block else
                       [_unquote(x) for x in _split_flow_items(val[1:-1])]
                       if len(val) > 1 and val[0] == "[" and val[-1] == "]" else _unquote(val))
        elif key and not block and item and (fm[key] == "" or isinstance(fm[key], list)):
            fm[key] = (fm[key] or []) + [_unquote(item.group(1).strip())]
        elif key and line[:1] in (" ", "\t") and isinstance(fm[key], str):
            fm[key] = (fm[key] + " " + line.strip()).strip()
    return fm, text[m.end():]

def _json(path):
    return rbxpaths.read_json(path, {})

def _read_json(path, default):
    return rbxpaths.read_json(path, default)

def _skill_dirs(root):
    return [e.path for n, e in rbxpaths.scandir_sorted(root)
            if not n.startswith(".") and os.path.isfile(os.path.join(e.path, "SKILL.md"))]

def _plugin_name(plugin_dir, fallback):
    return (_json(os.path.join(plugin_dir, ".claude-plugin", "plugin.json")).get("name") or fallback).strip()

def _subdirs(path):
    return [e.path for n, e in rbxpaths.scandir_sorted(path) if not n.startswith(".") and e.is_dir()]

def _mtime(path):
    try:
        return os.path.getmtime(path)
    except OSError:
        return 0.0

def _roots(project=None, claude_only=False, acct=None):
    out = [("project", "", os.path.join(project, sub, "skills"), "", "") for sub in (".claude", ".agents")] if project else []
    cd = claude_dir()
    out.append(("claude", "", os.path.join(cd, "skills"), "", ""))
    enabled = _json(os.path.join(cd, "settings.json")).get("enabledPlugins") or {}
    for key, installs in sorted((_json(os.path.join(cd, "plugins", "installed_plugins.json")).get("plugins") or {}).items()):
        if enabled.get(key):
            for inst in installs if isinstance(installs, list) else []:
                if root := (inst or {}).get("installPath") or "":
                    out.append(("claude-plugin", _plugin_name(root, key.split("@")[0]), os.path.join(root, "skills"), root, ""))
    if not claude_only or acct:
        suffix = ("_" + acct) if (claude_only and acct) else None
        synced = [(_mtime(p), ("synced-plugin", _plugin_name(p, os.path.basename(p)), os.path.join(p, "skills"), p, os.path.basename(a)))
                  for a in _subdirs(os.path.join(cd, "plugins", "synced"))
                  if not suffix or os.path.basename(a).endswith(suffix)
                  for p in _subdirs(a)]
        synced += [(_mtime(a), ("synced", "", a, "", os.path.basename(a)))
                   for a in _subdirs(os.path.join(cd, "skills", "synced"))
                   if not suffix or os.path.basename(a).endswith(suffix)]
        out += [r for _, r in sorted(synced, key=lambda x: -x[0])]
    if not claude_only:
        out += [("other", "", os.path.join(HOME, *rel.split("/")), "", "")
                for rel in (".agents/skills", ".codex/skills", ".cursor/skills", ".config/opencode/skills", ".config/opencode/skill", ".gemini/skills")]
    return out

def _copies(project=None, claude_only=False, acct=None):
    for origin, plugin, root, plugin_root, bucket in _roots(project, claude_only=claude_only, acct=acct):
        for d in _skill_dirs(root):
            fm = _cached_front(d)
            name = _fm_name(fm, d)
            if origin == "synced" and name in APP_ONLY:
                continue
            yield {"id": "%s:%s" % (plugin, name) if plugin else name, "name": name,
                   "description": " ".join((fm.get("description") or "").split()), "dir": d,
                   "origin": origin, "plugin": plugin, "plugin_root": plugin_root, "bucket": bucket}

def old_user_dir():
    return os.path.join(rbxpaths.HOME_DIR, "skills")

def user_dir():
    import rbxcategories
    old = old_user_dir()
    return old if not rbxcategories.made() and os.path.isdir(old) else rbxpaths.knowledge_dir()

def vault_dir():
    return os.path.join(rbxpaths.knowledge_dir(), "Skills")

def _read_base(root=None):
    path = os.path.join(root or rbxpaths.knowledge_dir(), ".fridae-vault", "base.json")
    sig = rbxpaths.path_sig(path, with_size=True)
    with _SKILLS_LOCK:
        hit = _BASE_CACHE.get(path)
    if hit is not None and hit[0] == sig:
        return hit[1]
    data = _read_json(path, {}) if sig is not None else {}
    res = {k: data[k] if isinstance(data.get(k), dict) else {} for k in ("files", "renamed", "patch")}
    with _SKILLS_LOCK:
        if len(_BASE_CACHE) > 32:
            _BASE_CACHE.clear()
        _BASE_CACHE[path] = (sig, res)
    return res

def vault_skill_dirs(root=None, _base=None):
    know = root or rbxpaths.knowledge_dir()
    base, out, flat = (_read_base(know) if _base is None else _base), set(), os.path.join(know, "Skills")
    try:
        with os.scandir(flat) as it:
            for e in it:
                n = e.name
                if not n.startswith(".") and not n.endswith(UPDATE_SUFFIX) and e.is_dir():
                    out.add(e.path)
    except OSError:
        pass
    for rel in base["files"]:
        parts = rel.replace("\\", "/").split("/")
        if len(parts) >= 4 and parts[1] == "Skills":
            unit = "/".join(parts[:3])
            p = os.path.join(know, *base["renamed"].get(unit, unit).split("/"))
            if os.path.isdir(p) and not os.path.basename(p).endswith(UPDATE_SUFFIX):
                out.add(p)
    return sorted(out)

def user_skill_dirs(_vault_dirs=None, _udir=None):
    import rbxcategories
    vdirs = vault_skill_dirs() if _vault_dirs is None else _vault_dirs
    vault = {os.path.normcase(os.path.realpath(d)) for d in vdirs}
    return [d for d in rbxcategories.skill_dirs(user_dir() if _udir is None else _udir)
            if not d.endswith(UPDATE_SUFFIX) and os.path.normcase(os.path.realpath(d)) not in vault]

def _norm_real(p):
    with _SKILLS_LOCK:
        hit = _REALPATH_CACHE.get(p)
    if hit is not None:
        return hit
    val = os.path.normcase(os.path.realpath(p))
    with _SKILLS_LOCK:
        if len(_REALPATH_CACHE) > 256:
            _REALPATH_CACHE.clear()
        _REALPATH_CACHE[p] = val
    return val

def category_of_skill(d):
    parent = os.path.dirname(d.rstrip("/\\"))
    if os.path.basename(parent) != "Skills":
        return ""
    cat = os.path.dirname(parent)
    know = rbxpaths.knowledge_dir()
    if cat == know:
        return ""
    return "" if _norm_real(cat) == _norm_real(know) else os.path.basename(cat)

def skill_home(root, name, description="", near=None, category=None):
    import rbxcategories
    filed = rbxcategories.file_into(category or (category_of_skill(near) if near else ""), name, description, kind="skill", root=root)
    return rbxcategories.free_skill_dir(root, filed["category"], _safe(name)), filed

def _list(val):
    if isinstance(val, list):
        return [str(x).strip() for x in val if str(x).strip()]
    return [val.strip()] if isinstance(val, str) and val.strip() else []

def _fm_name(fm, folder):
    name = fm.get("name")
    return name.strip() if isinstance(name, str) and name.strip() and not _BAD_NAME.match(name.strip()) else os.path.basename(folder.rstrip("/\\"))

def meta(fm, folder, default_owner):
    desc, owner, applies = fm.get("description"), fm.get("owner"), fm.get("applies")
    text = lambda k: fm[k].strip() if isinstance(fm.get(k), str) else ""
    return {
        "name": _fm_name(fm, folder), "description": " ".join(desc.split()) if isinstance(desc, str) else "",
        "examples": _list(fm.get("examples")), "applies": applies if applies in APPLIES else "both",
        "core": str(fm.get("core")).strip().lower() in ("true", "yes", "1"),
        "owner": owner if owner in OWNERS else default_owner,
        "source": text("source"), "licence": text("licence"),
        "supersedes": _list(fm.get("supersedes")), "updated": text("updated"), "credit": text("credit"),
    }

def _cached_front(d):
    """Parsed SKILL.md frontmatter, cached by (absolute path, mtime_ns, size) so unchanged files are never re-read.

    The key changes on any edit and os.stat fails for a deleted file, so a stale entry is never served; the write
    helpers also drop the path (see `_invalidate_skills_cache`), covering a rewrite inside the same nanosecond."""
    path = os.path.join(d, "SKILL.md")
    try:
        st = os.stat(path)
    except OSError:
        return {}
    key = (os.path.abspath(path), st.st_mtime_ns, st.st_size)
    with _SKILLS_LOCK:
        hit = _SKILL_FM_CACHE.get(key)
    if hit is not None:
        return hit
    try:
        fm, _ = front(_read(path, 8000))
    except (OSError, ValueError):
        fm = {}
    with _SKILLS_LOCK:
        if len(_SKILL_FM_CACHE) >= _SKILL_FM_MAX:
            _SKILL_FM_CACHE.clear()
        _SKILL_FM_CACHE[key] = fm
    return fm

def _entry(d, origin, default_owner, kit=False, patch=None):
    m = meta(_cached_front(d), d, default_owner)
    if m["owner"] == "app" and not kit:
        m["owner"] = default_owner
    m.update(id=m["name"], dir=d, origin=origin, plugin="", plugin_root="", bucket="",
             category=category_of_skill(d) if origin in ("app", "shipped", "user", "vault") else "")
    if not m["category"] and origin in ("user", "vault"):
        import rbxcategories
        m["category"] = rbxcategories.choose(m["name"], m["description"])
    if origin == "user" and (rec := _record(d)) is not None:
        rp = rec.get("patch") if isinstance(rec.get("patch"), dict) else {}
        m.update(plugin_root=str(rec.get("plugin_root") or ""), core=str(rp.get("core")).strip().lower() in ("true", "yes", "1"),
                 supersedes=_list(rp.get("supersedes")))
        if m["owner"] in ("app", "shipped"):
            m["owner"] = "user"
    if origin == "vault":
        m["id"] = m["name"] = os.path.basename(d.rstrip("/\\"))
        p = patch.get(m["id"]) if isinstance(patch, dict) else None
        p = p if isinstance(p, dict) else {}
        m.update(core=False, supersedes=_list(p.get("supersedes")))
        if m["owner"] not in ("community", "shipped"):
            m["owner"] = "community"
    return m

def kit_skills():
    kit = []
    for rel, owner in kit_roots():
        for d in _skill_dirs(os.path.join(KIT, *rel.split("/"))):
            e = _entry(d, "shipped", owner, kit=True)
            if e["owner"] == "app":
                e["origin"] = "app"
            kit.append(e)
    return kit

def library(project=None):
    know, udir = rbxpaths.knowledge_dir(), user_dir()
    base = _read_base(know)
    patch = base["patch"]
    kit_list = kit_skills()

    vdirs = vault_skill_dirs(know, _base=base)
    udirs = user_skill_dirs(_vault_dirs=vdirs, _udir=udir)
    roots = [(os.path.join(project, sub, "skills"), "project") for sub in (".claude", ".agents")] if project else []

    v_entries = [_entry(d, "vault", "community", patch=patch)
                 for d in vdirs if not d.endswith(UPDATE_SUFFIX) and not os.path.basename(d).startswith(".")]
    u_entries = [_entry(d, "user", "user") for d in udirs]
    p_entries = [_entry(d, o, "user") for r, o in roots[::-1] for d in _skill_dirs(r)]

    if not rbxpaths.plugin_enabled("vault", "skills"):
        v_entries = []
        kit_list = [e for e in kit_list if e["origin"] == "app" or os.path.normpath(e["dir"]).startswith(os.path.normpath(os.path.join(KIT, "vault", "Fridae")) + os.sep)]
        u_entries = [e for e in u_entries if not os.path.isfile(os.path.join(e["dir"], ".fridae-vault-managed.json"))]
    found = sorted(kit_list, key=lambda e: e["origin"] != "app") + v_entries + u_entries + p_entries
    out = {}
    for e in found:
        key = e["id"].casefold()
        if not (e["origin"] in ("user", "project", "vault") and key in APP_ONLY) and (key not in out or out[key]["owner"] != "app"):
            out[key] = e
    gone = {n.casefold() for e in out.values() if e["origin"] in ("user", "vault") for n in e["supersedes"]}
    return [e for e in out.values() if not (e["origin"] == "shipped" and e["id"].casefold() in gone)]

def summary(s):
    return "\n".join([s["name"], s["description"]] + (["For: " + "; ".join(s["examples"])] if s.get("examples") else []))

def _fits(s, kind):
    return kind not in ("game", "plain") or s["applies"] in ("both", kind)

def _cut(text, n=WHY_MAX):
    text = " ".join(text.split())
    return text if len(text) <= n else text[:n - 3].rstrip() + "..."

def _why(s, terms):
    import rbxvault
    best, hit = 0, ""
    for text in list(s["examples"]) + [s["description"]]:
        if (n := sum(1 for t in set(rbxvault.ptokens(text)) if t in terms)) > best:
            best, hit = n, text
    return _cut(hit or s["description"])

def keyword_search(q, kind="", k=5, project=None):
    import rbxvault
    terms, pool = rbxvault.pquery_terms(q), [s for s in library(project) if _fits(s, kind)]
    if not terms or not pool:
        return []
    docs = []
    for s in pool:
        tf = {"title": collections.Counter(rbxvault.ptokens(s["id"].replace("-", " ").replace(":", " ") + " " + s["name"])),
              "desc": collections.Counter(rbxvault.ptokens(s["description"])),
              "examples": collections.Counter(rbxvault.ptokens(" ".join(s["examples"])))}
        docs.append({"tf": tf, "len": {key: sum(c.values()) for key, c in tf.items()}})
    total, out = sum(terms.values()) or 1, []
    for score, s, d in zip(rbxvault.bm25f(terms, docs, SEARCH_FIELDS), pool, docs):
        if score > 0:
            cover = sum(w for t, w in terms.items() if any(d["tf"][f].get(t) for f in SEARCH_FIELDS)) / total
            out.append((score, {"id": s["id"], "description": s["description"], "why": _why(s, terms), "score": round(min(cover, 1.0), 3)}))
    out.sort(key=lambda x: -x[0])
    return [h for _, h in out[:k]]

def search(q, kind="", k=5, project=None):
    import rbxvault
    q, kind = (q or "").strip(), kind if kind in ("game", "plain") else ""
    if not q:
        return []
    if end := rbxvault.rag_endpoint():
        try:
            hits, lib = rbxvault._rag_hits(end, q, ["skills"], max(k * 3, 10)), {s["id"].casefold(): s for s in library(project)}
            terms, out, seen = rbxvault.pquery_terms(q), [], set()
            for h in hits or []:
                s = lib.get(str(h.get("title") or "").casefold()) if isinstance(h, dict) and h.get("shelf") == "skills" else None
                if s is not None and s["id"] not in seen and _fits(s, kind):
                    seen.add(s["id"])
                    out.append({"id": s["id"], "description": s["description"], "why": _why(s, terms),
                                "score": round(float(h.get("score") or 0), 4)})
            if out:
                return out[:k]
        except Exception as e:
            rbxvault._close_quietly(e)
    return keyword_search(q, kind, k, project)

def pointer(h):
    return "- %s: %s (load with rbx_skill load %s)" % (h["id"], short(h["description"]), h["id"])

def skills(project=None):
    return library(project)

def claude_account(config=None):
    acct = (_json(os.path.join(config or os.environ.get("CLAUDE_CONFIG_DIR") or HOME, ".claude.json")).get("oauthAccount") or {}).get("accountUuid")
    return acct if isinstance(acct, str) and acct else None

def claude_native(project=None, config=None):
    acct = claude_account(config)
    return {s["id"].casefold() for s in _copies(project) if s["origin"] in CLAUDE_NATIVE or (acct and s["bucket"].endswith("_" + acct))}

def short(desc, limit=DESC_MAX):
    return desc if len(desc) <= limit else desc[:limit].rsplit(" ", 1)[0].rstrip(",;:.-(") + "..."

def pinned(s):
    return bool(s.get("core")) or s["id"].casefold() in CORE

def catalog(ai="", project=None, config=None, kind="", do_import=True):
    if do_import:
        maybe_import()
    claude, every = ai == "claude", skills(project)
    if not every:
        return ""
    native = native_ids(project, config, _lib=every) if claude else set()
    items = [s for s in every if pinned(s) and _fits(s, kind) and s["id"].casefold() not in native]
    intro = (
        "Besides the skills your Skill tool lists, these skills are installed. They are not in your Skill "
        "tool: load one with the `rbx_skill` tool (action `load`, name) and follow it as you would a skill."
        if claude else
        "Skills are packaged instructions for particular kinds of work, the same for every AI in Fridae. "
        "Before you start a task, look down this list. When a skill fits the task, even partly, load it "
        "with the `rbx_skill` tool (action `load`, name) and follow it. `rbx_skill` is a tool of Fridae's "
        "tool server; its name may carry the server's prefix, such as `rbxkit_rbx_skill`. A built-in "
        "skill tool of your own, if you have one, cannot load these: use `rbx_skill`. The skills were "
        "written for Claude Code: where one says to invoke a skill or use the Skill tool, call `rbx_skill`; "
        "where it names a tool you do not have (TodoWrite, Task, AskUserQuestion and the like), use your "
        "nearest equivalent or skip that step."
    )
    lines = ["", "", "## Skills", "", intro, ""]
    if items:
        lines += ["- %s: %s" % (s["id"], short(s["description"]) or "(no description)") for s in items] + [""]
    with contextlib.suppress(Exception):
        lines.append(categories_line())
    lines.append(OTHER_SKILLS)
    if claude:
        lines.append(CLAUDE_PREFERS)
    return "\n".join(lines) + "\n"

def find(name, project=None):
    want, every = (name or "").strip().lstrip("/"), skills(project)
    for test in (lambda s: s["id"] == want, lambda s: s["id"].casefold() == want.casefold()):
        if hit := [s for s in every if test(s)]:
            return hit[0]
    bare = [s for s in every if s["name"].casefold() == want.casefold()]
    if len(bare) == 1:
        return bare[0]
    if len(bare) > 1:
        raise LookupError("Several skills are called '%s': %s. Give the full name." % (want, ", ".join(s["id"] for s in bare)))
    if ":" in want and want.rsplit(":", 1)[1].strip():
        return find(want.rsplit(":", 1)[1], project)
    near = [s["id"] for s in every if want.casefold() in s["id"].casefold()][:8]
    raise LookupError("No skill called '%s'.%s Call rbx_skill with action 'list' for every skill."
                      % (want, (" Did you mean: %s?" % ", ".join(near)) if near else ""))

def _files(d):
    out = []
    for root, dirs, fs in os.walk(d):
        dirs[:] = sorted(x for x in dirs if not x.startswith(".") and x not in SKIP_DIRS)
        for f in sorted(fs):
            if not f.startswith("."):
                out.append(os.path.relpath(os.path.join(root, f), d).replace(os.sep, "/"))
            if len(out) > FILES_MAX:
                return out
    return out

def _fill(text, s):
    text = text.replace("${CLAUDE_SKILL_DIR}", s["dir"])
    return text.replace("${CLAUDE_PLUGIN_ROOT}", s["plugin_root"]) if s.get("plugin_root") else text

def load_head(s):
    files = [f for f in _files(s["dir"]) if f != "SKILL.md"]
    origin = ORIGIN_LABEL.get(s["origin"], s["origin"]) + (" (shared by %s)" % s["credit"] if s["origin"] == "vault" and s.get("credit") else "")
    head = ["# Skill %s (%s)" % (s["id"], origin), "Base directory: %s" % s["dir"]]
    if s["description"]:
        head.append("When to use: %s" % s["description"])
    if files:
        head.append("Its files%s: %s" % (" (and more)" if len(files) >= FILES_MAX else "", ", ".join(files)))
    return "\n".join(head)

def load(name, project=None):
    s = find(name, project)
    return load_head(s) + "\n\n---\n\n" + _fill(front(_read(os.path.join(s["dir"], "SKILL.md")))[1].strip(), s) + LOAD_TAIL

def read_file(name, path, project=None):
    s = find(name, project)
    base = os.path.realpath(s["dir"])
    full = os.path.realpath(os.path.join(base, (path or "").replace("\\", "/").lstrip("/")))
    if not rbxpaths.is_inside(full, base):
        raise LookupError("'%s' is outside the skill's folder." % path)
    if not os.path.isfile(full):
        raise LookupError("No file '%s' in skill %s. Its files: %s" % (path, s["id"], ", ".join(_files(s["dir"])[:40])))
    with open(full, "rb") as f:
        raw = f.read(READ_MAX + 1)
    if b"\0" in raw[:4096]:
        raise LookupError("'%s' is not a text file; use it from a shell by its full path: %s" % (path, full))
    cut = "\n\n[cut at %d KB; read the rest from %s]" % (READ_MAX // 1000, full) if len(raw) > READ_MAX else ""
    return "%s/%s\n\n%s%s" % (s["id"], path, _fill(raw[:READ_MAX].decode("utf-8", errors="replace"), s), cut)

def listing(project=None):
    every = skills(project)
    if not every:
        return "No skills are installed."
    return "\n".join(["%d skills (rbx_skill action 'load' with a name):" % len(every)] + [
        "- %s [%s]: %s" % (s["id"], ORIGIN_LABEL.get(s["origin"], s["origin"]), short(s["description"], 240)) for s in every])

# ------------------------------------------------------------------ import, overlap, decisions
def _now():
    return time.strftime("%Y-%m-%dT%H:%M:%S")

def _tree(d):
    out = []
    for root, dirs, files in os.walk(d):
        dirs[:] = [x for x in dirs if not x.startswith(".") and x not in SKIP_DIRS]
        for f in files:
            if not f.startswith("."):
                full = os.path.join(root, f)
                out.append((os.path.relpath(full, d).replace(os.sep, "/"), full))
    return sorted(out)

def _digest(items):
    h = hashlib.sha256()
    for rel, data in items:
        h.update(rel.encode("utf-8") + b"\0" + hashlib.sha256(data).digest())
    return h.hexdigest()

def _bytes(path):
    try:
        return rbxpaths.slurp(path, binary=True)
    except OSError:
        return b""

def folder_hash(d):
    return _digest((rel, _bytes(full)) for rel, full in _tree(d))

def _ignore(folder, names):
    return [n for n in names if n.startswith(".") or n in SKIP_DIRS or os.path.islink(os.path.join(folder, n))]

def _write_text(path, text):
    rbxpaths.write_atomic(path, text, newline="")
    _invalidate_skills_cache(path)

def _write_json(path, data):
    _write_text(path, json.dumps(data, ensure_ascii=False, indent=1) + "\n")

def _record(d):
    path = os.path.join(d, SOURCE_FILE)
    sig = rbxpaths.path_sig(path, with_size=True)
    if sig is None:
        return None
    with _SKILLS_LOCK:
        hit = _RECORD_CACHE.get(path)
    if hit is not None and hit[0] == sig:
        return dict(hit[1]) if hit[1] is not None else None
    val = _read_json(path, {}) or None
    with _SKILLS_LOCK:
        if len(_RECORD_CACHE) > 512:
            _RECORD_CACHE.clear()
        _RECORD_CACHE[path] = (sig, dict(val) if val is not None else None)
    return val

def _locked(root):
    return rbxpaths.locked(os.path.join(root, ".lock"), LOCK_WAIT, LOCK_STALE,
                           rbxpaths.KitError("Another task is changing the skills library. Try again in a moment."))

def _safe(name):
    safe = _SAFE_RE.sub("-", name).strip(" .") or "skill"
    return safe + "-skill" if safe.split(".")[0].lower() in _DEVICE_NAMES else safe

def _free(parent, name, sep):
    path, n = os.path.join(parent, name), 2
    while os.path.lexists(path):
        path, n = os.path.join(parent, "%s%s%d" % (name, sep, n)), n + 1
    return path

def _set_front(path, updates):
    _write_text(path, front_with(_read(path), updates))

def front_with(text, updates):
    lines = ["%s: [%s]" % (k, ", ".join(_front_flow_item(x) for x in v)) if isinstance(v, list) else
             "%s: %s" % (k, _front_scalar(v))
             for k, v in updates.items()]
    m = _FM_RE.match(text)
    if not m:
        return "---\n%s\n---\n\n%s" % ("\n".join(lines), text)
    keep, skipping = [], False
    for line in m.group(2).splitlines():
        if km := _FM_KEY_ONLY_RE.match(line):
            skipping = km.group(1) in updates
            if skipping:
                continue
        elif skipping and (line[:1] in (" ", "\t") or _FM_DASH_RE.match(line)):
            continue
        else:
            skipping = False
        keep.append(line)
    return m.group(1) + "\n".join(keep + lines) + m.group(3) + text[m.end():]

def _place(src, dst, rec=None, patch=None):
    parent = os.path.dirname(dst)
    os.makedirs(parent, exist_ok=True)
    tmp = os.path.join(parent, ".tmp-" + uuid.uuid4().hex[:10])
    try:
        shutil.copytree(src, tmp, ignore=_ignore)
        if patch:
            _set_front(os.path.join(tmp, "SKILL.md"), patch)
        if rec is not None:
            rec["hash"] = folder_hash(tmp)
            _write_json(os.path.join(tmp, SOURCE_FILE), rec)
        if os.path.lexists(dst):
            old, moved = os.path.join(parent, ".tmp-" + uuid.uuid4().hex[:10]), []
            os.rename(dst, old)
            try:
                _carry(old, tmp, moved)
                os.rename(tmp, dst)
            except BaseException:
                for a, b in reversed(moved):
                    os.rename(b, a)
                os.rename(old, dst)
                raise
            shutil.rmtree(old, ignore_errors=True)
        else:
            os.rename(tmp, dst)
        _invalidate_skills_cache()
    except BaseException:
        shutil.rmtree(tmp, ignore_errors=True)
        raise

def _carry(old, new, moved):
    for root, dirs, files in os.walk(old):
        rel = os.path.relpath(root, old)
        there = new if rel == "." else os.path.join(new, rel)
        for n in dirs + files:
            if n.startswith(".") or n in SKIP_DIRS:
                a, b = os.path.join(root, n), os.path.join(there, n)
                if not os.path.lexists(b):
                    os.makedirs(there, exist_ok=True)
                    os.rename(a, b)
                    moved.append((a, b))
        dirs[:] = [x for x in dirs if not (x.startswith(".") or x in SKIP_DIRS)]

def _key(c):
    if c["plugin"]:
        return "plugin:" + c["id"]
    return ("synced:" + c["name"]) if c["origin"] == "synced" else ("path:" + os.path.normpath(c["dir"]))

def _installed_copies():
    try:
        import install
        built = install.claude_skills(install.core_guides(KIT))
    except Exception:
        return {}
    out = {}
    for name, files in built.items():
        guide, hashes = os.path.basename(os.path.dirname(files["SKILL.md"])), set()
        for kit in {rbxpaths.SRC, install.SRC}:
            items = []
            for rel, src in files.items():
                if any(p.startswith(".") or p in SKIP_DIRS for p in rel.split("/")):
                    continue
                try:
                    data = (install.built_text(src, rbxpaths.slurp(src).replace("{{RBXKIT}}", kit.replace("\\", "/")).replace("{{RBXKIT_WIN}}", kit)).replace("\n", os.linesep).encode("utf-8")
                            if src.lower().endswith(TEXT_EXT) else rbxpaths.slurp(src, binary=True))
                except (OSError, UnicodeDecodeError):
                    break
                items.append((rel, data))
            else:
                hashes.add(_digest(sorted(items)))
        out[name] = (guide, hashes)
    return out

def _unfill(text, kit_text):
    found = {mm.group(1) for m in re.finditer(r"\{\{RBXKIT(?:_WIN)?\}\}([^\s`'\"()<>\[\]]+)", kit_text)
             for mm in re.finditer(r"([^\s`'\"()<>\[\]]+?)" + re.escape(m.group(1)), text)}
    for path in sorted(found, key=len, reverse=True):
        text = text.replace(path, "{{RBXKIT}}")
    return text

class _FridaeCopies:
    def __init__(self):
        self.installed = _installed_copies()
        try:
            import install
            self.guides = {os.path.basename(d): d for d in install.core_guides(KIT)}
            folders, fm_names = install.CLAUDE_SKILL_NAMES, install.CLAUDE_FM_NAMES
        except Exception:
            self.guides, folders, fm_names = {}, {}, {}
        self.names = {}
        for g in self.guides:
            for n in (g, folders.get(g, g), fm_names.get(g, g)):
                self.names.setdefault(n.casefold(), g)

    def guide(self, d, h):
        mark = _read_json(os.path.join(d, INSTALLED_FILE), {})
        if mark.get("skill") in self.guides and mark.get("hash") == h:
            return mark["skill"]
        if (hit := self.installed.get(os.path.basename(d))) and h in hit[1]:
            return hit[0]
        if mark:
            return None
        try:
            fm, body = front(_read(os.path.join(d, "SKILL.md")))
            g = self.names.get(os.path.basename(d).casefold()) or self.names.get(_fm_name(fm, d).casefold())
            if not g:
                return None
            kfm, kbody = front(_read(os.path.join(self.guides[g], "SKILL.md")))
        except OSError:
            return None
        kit_text = ("%s\n%s" % (kfm.get("description") or "", kbody)).replace("{{RBXKIT_WIN}}", "{{RBXKIT}}")
        return g if _cosine(_unfill("%s\n%s" % (fm.get("description") or "", body), kit_text), kit_text) >= OLD_COPY_MIN else None

# ---- overlap check
def _idf(texts):
    import rbxvault
    df = collections.Counter(t for text in texts for t in set(rbxvault.ptokens(text)))
    n = len(texts)
    return lambda w: math.log((n + 1) / (df.get(w, 0) + 1)) + 1

def _cosine(a, b, idf=None):
    import rbxvault
    wa, wb, w = collections.Counter(rbxvault.ptokens(a)), collections.Counter(rbxvault.ptokens(b)), idf or (lambda _t: 1.0)
    dot = sum(c * wb[t] * w(t) ** 2 for t, c in wa.items() if t in wb)
    na, nb = math.sqrt(sum((c * w(t)) ** 2 for t, c in wa.items())), math.sqrt(sum((c * w(t)) ** 2 for t, c in wb.items()))
    return dot / (na * nb) if na and nb else 0.0

def _name_key(s):
    return _NAME_KEY_RE.sub("-", str(s.get("name") or s.get("id") or "").rsplit(":", 1)[-1].strip().casefold())

def similar(a, b, idf=None):
    import rbxvault
    if _name_key(a) == _name_key(b):
        return 1.0
    wa, wb = set(rbxvault.ptokens(_name_key(a).replace("-", " "))), set(rbxvault.ptokens(_name_key(b).replace("-", " ")))
    name = len(wa & wb) / len(wa | wb) if wa and wb else 0.0
    return round(min(1.0, max(name, _cosine(summary(a), summary(b), idf))), 4)

# ---- decision store
def _decisions():
    return [d for d in _read_json(os.path.join(user_dir(), DECISIONS), []) if isinstance(d, dict)]

def _save_decisions(decs):
    _write_json(os.path.join(user_dir(), DECISIONS), decs)

def has_scripts(d):
    return any(rel.startswith("scripts/") or (rel.lower().endswith(_WINDOWS_RUNNABLE) if os.name == "nt" else os.access(full, os.X_OK))
               for rel, full in _tree(d))

def side_meta(d):
    if not d or not os.path.isfile(os.path.join(d, "SKILL.md")):
        return None
    owner, kit = _kit_owner(d)
    e = _entry(d, "user", owner if kit else "user", kit=kit)
    return {k: e[k] for k in ("description", "owner", "licence", "source")} | {"scripts": has_scripts(d)}

def side_hash(path):
    if not isinstance(path, str) or not path:
        return None
    return folder_hash(path) if os.path.isdir(path) else (hashlib.sha256(_bytes(path)).hexdigest() if os.path.isfile(path) else None)

def _note_there(d):
    return all(isinstance(d.get(k), str) and os.path.isfile(d[k]) for k in ("a_dir", "b_dir"))

def _waiting(d):
    return isinstance(d.get("b_dir"), str) and bool(d["b_dir"]) and os.path.isdir(d["b_dir"])

def pending():
    out, gone = [], set()
    for d in _decisions():
        if d.get("state") != "open":
            continue
        if d.get("kind", "skill") == "skill":
            if not _waiting(d):
                gone.add(d.get("id"))
                continue
            d["a_meta"], d["b_meta"] = side_meta(d.get("a_dir")), side_meta(d.get("b_dir"))
        elif d.get("kind") == "note" and not _note_there(d):
            continue
        d["a_hash"], d["b_hash"] = side_hash(d.get("a_dir")), side_hash(d.get("b_dir"))
        out.append(d)
    if gone:
        _close_gone(gone)
    return out

def _close_gone(ids):
    with contextlib.suppress(rbxpaths.KitError, OSError), _locked(user_dir()):
        decs, changed = _decisions(), False
        for d in decs:
            if d.get("id") in ids and d.get("state") == "open" and d.get("kind", "skill") == "skill" and not _waiting(d):
                d.update(state="gone", decided=_now())
                changed = True
        if changed:
            _save_decisions(decs)

def add_note_decisions(items):
    with _locked(user_dir()):
        decs, changed = _decisions(), False
        for d in decs:
            if d.get("kind") == "note" and d.get("state") == "open" and not _note_there(d):
                d.update(state="gone", decided=_now())
                changed = True
        settled = {d.get("source_key") for d in decs if d.get("kind") == "note"
                   and (d.get("state") == "open" or (d.get("state") == "done" and d.get("choice") == "keep_both"))}
        added, room = 0, NOTE_OPEN_MAX - sum(1 for d in decs if d.get("kind") == "note" and d.get("state") == "open")
        for it in items or ():
            key = it.get("source_key")
            if not key or key in settled:
                continue
            if added >= room:
                break
            settled.add(key)
            decs.append({"id": uuid.uuid4().hex[:12], "kind": "note", "relation": it.get("relation"),
                         "a": it.get("a"), "b": it.get("b"), "a_dir": it.get("a_dir"), "b_dir": it.get("b_dir"),
                         "made": _now(), "recommendation": None, "state": "open", "reason": it.get("reason", ""),
                         "lines": it.get("lines") or {}, "source": "upkeep", "source_key": key})
            added += 1
        if changed or added:
            _save_decisions(decs)
        return {"added": added, "open": sum(1 for d in decs if d.get("kind") == "note" and d.get("state") == "open")}

# ---- import
class _Importer:
    def __init__(self, root, out):
        import rbxcategories
        self.root, self.out, self.decisions, self.changed = root, out, _decisions(), False
        self.open = {d.get("source_key"): d for d in self.decisions if d.get("state") == "open" and d.get("source_key")}
        self.live, self.replaced, self.heads = {}, {}, {}
        vault = {os.path.normcase(os.path.realpath(d)) for d in vault_skill_dirs()}
        for d in rbxcategories.skill_dirs(root):
            if os.path.normcase(os.path.realpath(d)) not in vault and not d.endswith(UPDATE_SUFFIX):
                if (rec := _record(d)) and rec.get("key"):
                    self.live.setdefault(rec["key"], d)
        for d in _subdirs(os.path.join(root, REPLACED)):
            if (rec := _record(d)) and rec.get("key"):
                old = self.replaced.get(rec["key"])
                if old is None or str(rec.get("imported", "")) >= str(old.get("imported", "")):
                    self.replaced[rec["key"]] = rec
        self.fridae, self.lib = _FridaeCopies(), library()
        self.idf = _idf([summary(e) for e in self.lib])

    def run(self):
        seen = set()
        for c in _copies(None):
            key = _key(c)
            if key in seen or c["name"].casefold() in APP_ONLY or os.path.basename(c["dir"]).casefold() in APP_ONLY:
                seen.add(key)
                continue
            seen.add(key)
            with contextlib.suppress(OSError, ValueError, shutil.Error):
                self.one(c, key)
        for key, d in self.live.items():
            if (rec := _record(d)) is not None and bool(rec.get("gone")) != (key not in seen):
                rec["gone"] = key not in seen
                _write_json(os.path.join(d, SOURCE_FILE), rec)
        if self.changed:
            _save_decisions(self.decisions)

    def link(self, c, key, h):
        return {"source": c["dir"], "key": key, "hash": h, "upstream": h, "imported": _now(), "gone": False,
                "origin": c["origin"], "plugin": c["plugin"], "plugin_root": c["plugin_root"]}

    def ask(self, a, b, a_dir, b_dir, key, src, reason):
        d = {"id": uuid.uuid4().hex[:12], "kind": "skill", "a": a, "b": b, "a_dir": a_dir, "b_dir": b_dir,
             "made": _now(), "recommendation": None, "state": "open", "reason": reason, "source": src, "source_key": key}
        self.decisions.append(d)
        self.open[key], self.changed = d, True
        self.out["pending"].append(b)

    def identical(self, src, h):
        want = hashlib.sha256(_bytes(os.path.join(src, "SKILL.md"))).hexdigest()
        for e in self.lib:
            if e["dir"] not in self.heads:
                self.heads[e["dir"]] = hashlib.sha256(_bytes(os.path.join(e["dir"], "SKILL.md"))).hexdigest()
            if self.heads[e["dir"]] == want and folder_hash(e["dir"]) == h:
                return e
        return None

    def one(self, c, key):
        src, name, h = c["dir"], c["name"], folder_hash(c["dir"])
        if dec := self.open.get(key):
            bd = dec.get("b_dir") or ""
            if (rec := _record(bd) if os.path.isdir(bd) else None) is not None and rec.get("upstream") != h:
                _place(src, bd, dict(rec, upstream=h, source=src))
            return
        if d := self.live.get(key):
            rec = _record(d) or {}
            if rec.get("upstream") == h:
                return
            if folder_hash(d) == rec.get("hash"):
                rec.update(upstream=h, source=src, refreshed=_now(), gone=False, plugin_root=c["plugin_root"])
                _place(src, d, rec, rec.get("patch"))
                self.out["refreshed"].append(name)
            else:
                ud = _free(os.path.dirname(d), os.path.basename(d) + UPDATE_SUFFIX, " ")
                _place(src, ud, self.link(c, key, h))
                self.ask(_entry(d, "user", "user")["id"], name, d, ud, key, src, "update")
            return
        if (old := self.replaced.get(key)) and old.get("upstream") == h:
            return
        if self.fridae.guide(src, h):
            self.out["linked"].append(name)
            return
        if (same := self.identical(src, h)) is not None:
            if same["origin"] == "user" and _record(same["dir"]) is None:
                _write_json(os.path.join(same["dir"], SOURCE_FILE), self.link(c, key, h))
                self.live[key] = same["dir"]
            self.out["linked"].append(name)
            return
        m = meta(front(_read(os.path.join(src, "SKILL.md"), 8000))[0], src, "user")
        best, score = max(((e, similar(e, dict(m, id=m["name"]), self.idf)) for e in self.lib), key=lambda x: x[1], default=(None, 0.0))
        if best is not None and score >= OVERLAP:
            inc = _free(os.path.join(self.root, INCOMING), _safe(m["name"]), " ")
            _place(src, inc, self.link(c, key, h))
            self.ask(best["id"], m["name"], best["dir"], inc, key, src, "overlap")
            return
        target, _ = skill_home(self.root, m["name"], m["description"])
        rec = self.link(c, key, h)
        patch = {"name": os.path.basename(target)} if os.path.basename(target) != m["name"] else None
        if patch:
            rec["patch"] = patch
        _place(src, target, rec, patch)
        self.live[key] = target
        self.lib.append(_entry(target, "user", "user"))
        self.out["added"].append(name)

def import_external():
    root, out = user_dir(), {"added": [], "linked": [], "refreshed": [], "pending": []}
    with _locked(root):
        try:
            _Importer(root, out).run()
        finally:
            _touch(os.path.join(root, STAMP))
    return out

def save_skill(name, description, text, category=None, replace=False):
    name = _SAVE_NAME_RE.sub("-", str(name or "").strip().casefold()).strip("-")[:64]
    description, text = " ".join(str(description or "").split()), str(text or "").strip()
    for bad, msg in ((not name, "A skill needs a name: a few words joined by hyphens, like 'tween-menus'."),
                     (not description, "A skill needs a description: what it is for and when to use it, in one or two sentences."),
                     (not text, "A skill needs its instructions in 'text'."),
                     (len(text) > SKILL_TEXT_MAX, "A skill holds at most %d characters of instructions." % SKILL_TEXT_MAX),
                     (name in APP_ONLY, "'%s' is a name kept for the desktop app's own skills." % name)):
        if bad:
            raise ValueError(msg)
    root = user_dir()
    with _locked(root):
        old = {e["id"].casefold(): e for e in library()}.get(name)
        if old is not None and not (replace and old["origin"] == "user"):
            raise ValueError("A skill called '%s' is there already (%s). Pick another name%s." % (
                name, ORIGIN_LABEL.get(old["origin"], old["origin"]), ", or set replace to rewrite it" if old["origin"] == "user" else ""))
        folder, filed = ((old["dir"], {"category": category_of_skill(old["dir"]), "made": False, "why": ""}) if old is not None
                         else skill_home(root, name, description, category=category))
        os.makedirs(folder, exist_ok=True)
        body = "---\nname: %s\ndescription: %s\nowner: user\nupdated: %s\n---\n\n%s\n" % (
            os.path.basename(folder), json.dumps(description, ensure_ascii=False), time.strftime("%Y-%m-%d"), text)
        _write_text(os.path.join(folder, "SKILL.md"), body)
    return {"name": os.path.basename(folder), "path": os.path.join(folder, "SKILL.md"), "category": filed["category"],
            "made": bool(filed.get("made")), "why": filed.get("why", ""), "replaced": old is not None}

def _untouched_copy(d):
    import rbxcategories
    know, real = rbxpaths.knowledge_dir(), os.path.normcase(os.path.realpath(d))
    try:
        rel = os.path.relpath(d, know).replace(os.sep, "/")
    except ValueError:
        return False
    if rel.startswith("../"):
        return False
    ship = rbxcategories.shipped()["skills"].get(rel)
    if isinstance(ship, str) and ship == folder_hash(d):
        return True
    base, files = _read_base(know), {}
    for p, sha in base["files"].items():
        parts = p.replace("\\", "/").split("/")
        if len(parts) >= 4 and parts[1] == "Skills":
            unit = "/".join(parts[:3])
            if os.path.normcase(os.path.realpath(os.path.join(know, *base["renamed"].get(unit, unit).split("/")))) == real:
                files[p[len(unit) + 1:]] = str(sha).lower()
    return bool(files) and {r: hashlib.sha256(_bytes(full)).hexdigest() for r, full in _tree(d)} == files

def patch_skill(skill_id, old, new, by, read, project=None, chat=None, why=None):
    import rbxlearn
    try:
        s = find(skill_id, project)
    except LookupError as e:
        return {"ok": False, "path": "", "why": str(e)}
    path = os.path.join(s["dir"], "SKILL.md")
    fail = lambda msg: {"ok": False, "path": path, "why": msg}
    seen = {str(x).strip().lstrip("/").casefold() for x in (read or ())}
    old, new = str(old or ""), str(new or "")
    for bad, msg in (
        (not ({s["id"].casefold(), s["name"].casefold()} & seen), READ_FIRST),
        (s["origin"] in ("app", "shipped") or s.get("owner") == "app", VAULT_SKILL),
        (s["origin"] not in ("user", "vault", "project"), OTHER_TOOL),
        (os.path.islink(s["dir"]) or os.path.islink(path), "That skill is a link; Fridae will not patch through it."),
        (s["origin"] == "project" and project and not rbxpaths.is_inside(s["dir"], project), "That skill lies outside the project folder."),
        ((s["origin"] in ("user", "vault") and _untouched_copy(s["dir"])) or (s["origin"] == "vault" and not _mine(s["dir"])), VAULT_SKILL),
        (not old.strip(), "Give 'old': the exact text in the skill to change."),
        (old == new, "'new' is the same as 'old'."),
    ):
        if bad:
            return fail(msg)
    lock_root = (user_dir() if s["origin"] != "project" else
                 os.path.join(rbxpaths.WORK, "locks", "skill-" + hashlib.sha256(os.path.normcase(os.path.realpath(s["dir"])).encode("utf-8")).hexdigest()[:16]))
    with _locked(lock_root):
        try:
            text = rbxpaths.slurp(path, binary=True).decode("utf-8")
        except (OSError, UnicodeDecodeError) as e:
            return fail("The skill could not be read: %s" % e)
        if (n := text.count(old)) == 0:
            return fail("'old' was not found in the skill's text; copy it exactly as rbx_skill load shows it.")
        if n > 1:
            return fail("'old' occurs %d times in the skill; give more of the text around it so it occurs once." % n)
        after = text.replace(old, new, 1)
        if len(after) > SKILL_TEXT_MAX + 4000:
            return fail("A skill holds at most %d characters of instructions." % SKILL_TEXT_MAX)
        flag = rbxlearn.flag_of(new)
        if flag and by == "reviewer":
            return fail("Not saved: the safety scan found %s." % ", ".join(flag))
        _write_text(path, after)
    chat = (by[3:] if by.startswith("ai:") and by[3:] != "unknown" else None) if chat is None else chat
    entry_id = None
    with contextlib.suppress(OSError, rbxpaths.KitError):
        entry_id = rbxlearn.record("skill", "patch", path, text, after, by, chat=chat, why=why, flag=flag)
    return {"ok": True, "path": path, **({"entry": entry_id} if entry_id else {}), **({"flag": flag} if flag else {})}

def categories_line():
    import rbxcategories
    cats = [c for c in rbxcategories.existing(user_dir()) if c not in (rbxcategories.OTHER, rbxcategories.FRIDAE)]
    return ("When you save a note or a skill, give it a `category`: one of %s. If none fits, name a new one in 1 to 4 "
            "plain words, like those. Fridae files it in that folder (a near-duplicate name goes to the existing one)." % ", ".join(cats))

def _touch(path):
    with contextlib.suppress(OSError):
        open(path, "a").close()
        os.utime(path, None)

def maybe_import():
    if time.time() - _mtime(os.path.join(user_dir(), STAMP)) < IMPORT_EVERY:
        return None
    try:
        return import_external()
    except Exception:
        _touch(os.path.join(user_dir(), STAMP))
        return None

# ---- deciding
def _kit_owner(d):
    real = os.path.realpath(d)
    return next(((e["owner"], True) for e in kit_skills() if os.path.realpath(e["dir"]) == real), ("user", False))

def _mine(d):
    if not isinstance(d, str) or not d:
        return False
    root, real = os.path.realpath(user_dir()), os.path.realpath(d)
    return real != root and rbxpaths.is_inside(real, root)

def _aside(d, name):
    if not _mine(d):
        raise ValueError(NOT_MINE)
    if os.path.isdir(d):
        dst = _free(os.path.join(user_dir(), REPLACED), _safe(name), " ")
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        os.rename(d, dst)
        _invalidate_skills_cache()

def _mark(d, updates):
    path = os.path.join(d, "SKILL.md")
    fm, _ = front(_read(path))
    if "supersedes" in updates:
        have = _list(fm.get("supersedes"))
        updates = dict(updates, supersedes=have + [n for n in updates["supersedes"] if n not in have])
    rec = _record(d)
    unedited = rec is not None and folder_hash(d) == rec.get("hash")
    _set_front(path, updates)
    if rec is not None:
        rec["patch"] = dict(rec.get("patch") or {}, **updates)
        if unedited:
            rec["hash"] = folder_hash(d)
        _write_json(os.path.join(d, SOURCE_FILE), rec)

def _note_trash_copy(path):
    import rbxnotes
    trash, base = os.path.join(rbxnotes.home_notes(), rbxnotes.TRASH), os.path.basename(path)[:-3]
    os.makedirs(trash, exist_ok=True)
    dest, n = os.path.join(trash, base + ".md"), 2
    while os.path.exists(dest):
        dest, n = os.path.join(trash, "%s %d.md" % (base, n)), n + 1
    shutil.copy2(path, dest)

def _merged_note(old, title, merged):
    text = merged.strip()
    if text.startswith("---"):
        return text + "\n"
    fm = _MERGED_FM_RE.match(old)
    if not _MERGED_H_RE.match(text):
        text = "# %s\n\n%s" % (title, text)
    return (fm.group(0).rstrip("\r\n") + "\n\n" if fm else "") + text + "\n"

def _decide_note(dec, choice, merged_text):
    import rbxnotes
    a_path, b_path = dec.get("a_dir") or "", dec.get("b_dir") or ""
    for p in (a_path, b_path):
        if not p.endswith(".md") or (os.path.isfile(p) and not rbxnotes.is_home_note(p)):
            raise ValueError("That note is not in your notes folder: %s" % p)
        if not os.path.isfile(p):
            raise LookupError("The note is no longer there: %s" % p)
    if choice == "merge" and not (merged_text or "").strip():
        raise ValueError("A merge needs the merged note.")
    title = lambda p: os.path.basename(p)[:-3]
    if choice in ("keep", "replace"):
        rbxnotes.forget(title(b_path if choice == "keep" else a_path), "all")
    elif choice == "merge":
        old = rbxpaths.slurp(a_path)
        _note_trash_copy(a_path)
        rbxnotes._atomic_write(a_path, _merged_note(old, title(a_path), merged_text))
        rbxnotes.forget(title(b_path), "all")

def _front_lines(text, keys):
    m, out, taking = _FM_RE.match(text), [], False
    for line in (m.group(2).splitlines() if m else []):
        if km := _FM_KEY_ONLY_RE.match(line):
            taking = km.group(1) in keys
        elif not (line[:1] in (" ", "\t") or _FM_DASH_RE.match(line)):
            taking = False
        if taking:
            out.append(line)
    return out

def _add_front(path, lines):
    text = _read(path)
    m = _FM_RE.match(text)
    _write_text(path, "---\n%s\n---\n\n%s" % ("\n".join(lines), text) if not m
                else m.group(1) + "\n".join([m.group(2)] + lines) + m.group(3) + text[m.end():])

def _stale_merge(dec, merged_text):
    rec = dec.get("recommendation") or {}
    suggested = rec.get("merged") if isinstance(rec.get("merged"), str) else ""
    if not suggested.strip() or (merged_text or "").strip() != suggested.strip():
        return False
    return not rec.get("a_hash") or not rec.get("b_hash") or (rec.get("a_hash"), rec.get("b_hash")) != (
        side_hash(dec.get("a_dir")), side_hash(dec.get("b_dir")))

def _merge_skill(root, a, a_dir, a_kit, merged_text, b, differ, update=False, upstream=None, category=None):
    a_text = _read(os.path.join(a_dir, "SKILL.md")) if os.path.isfile(os.path.join(a_dir, "SKILL.md")) else ""
    if a_kit:
        target, _ = skill_home(root, a, near=a_dir, category=category)
        shutil.copytree(a_dir, target, ignore=_ignore)
    else:
        target = a_dir
        shutil.copytree(a_dir, _free(os.path.join(root, REPLACED), _safe(a), " "), ignore=_ignore)
    path = os.path.join(target, "SKILL.md")
    _write_text(path, merged_text)
    fm, a_fm = front(merged_text)[0], front(a_text)[0]
    if carry := [k for k in MERGE_KEEPS if k in a_fm and k not in fm and not (a_kit and k == "owner")]:
        _add_front(path, _front_lines(a_text, carry))
    patch = {} if _fm_name(fm, target) == os.path.basename(target) else {"name": os.path.basename(target)}
    have = _list(fm.get("supersedes"))
    have += [n for n in _list(a_fm.get("supersedes")) if n not in have] + ([b] if differ and b not in have else [])
    if have:
        patch["supersedes"] = have
    if patch:
        _set_front(path, patch)
    if (rec := _record(target)) is not None:
        if "supersedes" in patch:
            rec["patch"] = dict(rec.get("patch") or {}, supersedes=patch["supersedes"])
        if update:
            rec["upstream"] = upstream
        _write_json(os.path.join(target, SOURCE_FILE), rec)
    return target

def _refuse_stale(decs, dec, choice, merged_text):
    if choice == "merge" and _stale_merge(dec, merged_text):
        dec["recommendation"] = None
        _save_decisions(decs)
        raise ValueError(STALE)

def decide(id, choice, merged_text=None):
    if choice not in CHOICES:
        raise ValueError("Choose keep, replace, merge or keep_both.")
    root = user_dir()
    with _locked(root):
        decs = _decisions()
        dec = next((d for d in decs if d.get("id") == id and d.get("state") == "open"), None)
        if dec is None:
            raise LookupError("No open decision '%s'." % id)
        _refuse_stale(decs, dec, choice, merged_text)
        kind = dec.get("kind", "skill")
        if kind == "note":
            _decide_note(dec, choice, merged_text)
        elif kind != "skill":
            raise ValueError("That decision is of a kind this Fridae does not know.")
        else:
            a, b, a_dir, b_dir = dec["a"], dec["b"], dec["a_dir"], dec["b_dir"]
            owner, a_kit = _kit_owner(a_dir)
            if owner == "app" and choice in ("replace", "merge"):
                raise ValueError(APP_SKILL)
            if choice == "merge" and not (merged_text or "").strip():
                raise ValueError("A merge needs the merged SKILL.md.")
            b_there, a_mine = os.path.isdir(b_dir), not a_kit and _mine(a_dir)
            if not b_there and choice in ("replace", "merge"):
                raise LookupError("The waiting skill's folder is missing: %s" % b_dir)
            if (not a_kit and not a_mine and choice in ("replace", "merge")) or (b_there and not _mine(b_dir) and choice != "keep"):
                raise ValueError(NOT_MINE)
            if b_there:
                update, upstream, differ = dec.get("reason") == "update", (_record(b_dir) or {}).get("upstream"), a.casefold() != b.casefold()
                if choice == "keep":
                    if _mine(b_dir):
                        _aside(b_dir, b)
                    if (rec := _record(a_dir) if update and a_mine else None) is not None:
                        rec["upstream"] = upstream
                        _write_json(os.path.join(a_dir, SOURCE_FILE), rec)
                    if a_mine and differ and os.path.isdir(a_dir):
                        _mark(a_dir, {"supersedes": [b]})
                elif choice == "replace":
                    aside_to = None
                    if not a_kit:
                        if not _mine(a_dir):
                            raise ValueError(NOT_MINE)
                        if os.path.isdir(a_dir):
                            aside_to = _free(os.path.join(user_dir(), REPLACED), _safe(a), " ")
                            os.makedirs(os.path.dirname(aside_to), exist_ok=True)
                            os.rename(a_dir, aside_to)
                    try:
                        bm = side_meta(b_dir)
                        target, _ = skill_home(root, b, bm["description"] if bm else "", near=a_dir if (a_mine or a_kit) else None)
                        os.makedirs(os.path.dirname(target), exist_ok=True)
                        os.rename(b_dir, target)
                    except BaseException:
                        if aside_to and os.path.isdir(aside_to) and not os.path.lexists(a_dir):
                            os.rename(aside_to, a_dir)
                        raise
                    patch = {**({"name": os.path.basename(target)} if os.path.basename(target) != b else {}),
                             **({"supersedes": [a]} if differ else {})}
                    if patch:
                        _mark(target, patch)
                elif choice == "merge":
                    _merge_skill(root, a, a_dir, a_kit, merged_text, b, differ, update, upstream)
                    _aside(b_dir, b)
                else:
                    import rbxcategories
                    taken = {e["id"].casefold() for e in library()} | set(rbxcategories.skill_names(root))
                    home, _ = skill_home(root, b, near=a_dir if (a_mine or a_kit) else None)
                    base, n, i = _safe(b), _safe(b), 2
                    while n.casefold() in taken or os.path.lexists(os.path.join(os.path.dirname(home), n)):
                        n, i = "%s-%d" % (base, i), i + 1
                    target = os.path.join(os.path.dirname(home), n)
                    os.makedirs(os.path.dirname(target), exist_ok=True)
                    os.rename(b_dir, target)
                    if n != b:
                        _mark(target, {"name": n})
                    if update and a_mine and os.path.isfile(os.path.join(a_dir, SOURCE_FILE)):
                        os.remove(os.path.join(a_dir, SOURCE_FILE))
        dec.update(state="done", choice=choice, decided=_now())
        _save_decisions(decs)
        return dec

def advise(id, rec):
    rec = rec if isinstance(rec, dict) else {}
    text = lambda k: rec[k] if isinstance(rec.get(k), str) else ""
    choice = rec.get("choice") if rec.get("choice") in ADVICE else None
    merged = text("merged") if choice == "merge" else ""
    if choice == "merge" and not merged.strip():
        choice, merged = None, ""
    with _locked(user_dir()):
        decs = _decisions()
        dec = next((d for d in decs if d.get("id") == id and d.get("state") == "open"), None)
        if dec is None:
            raise LookupError("No open decision '%s'." % id)
        why = text("why").strip()
        if choice in ("replace", "merge") and dec.get("kind", "skill") == "skill" and _kit_owner(dec.get("a_dir") or "")[0] == "app":
            choice, merged, why = "keep", "", KEEP_APP_WHY
        dec["recommendation"] = {
            "choice": choice, "why": why, "merged": merged, "by": text("by").strip(), "made": _now(),
            "a_hash": text("a_hash") or side_hash(dec.get("a_dir")), "b_hash": text("b_hash") or side_hash(dec.get("b_dir")),
        }
        _save_decisions(decs)
        return dec

# ---- Claude native & index
def native_ids(project=None, config=None, _lib=None):
    acct, keys, fridae, guides = claude_account(config), set(), None, set()
    for c in _copies(project, claude_only=True, acct=acct):
        if c["origin"] in CLAUDE_NATIVE or (acct and c["bucket"].endswith("_" + acct)):
            keys.add(_key(c))
            if c["origin"] == "claude":
                fridae = _FridaeCopies() if fridae is None else fridae
                if g := fridae.guide(c["dir"], folder_hash(c["dir"])):
                    guides.add(g.casefold())
    out = set()
    for s in (library(project) if _lib is None else _lib):
        sid = s["id"].casefold()
        if s["origin"] == "project" or (s["origin"] in ("app", "shipped") and sid in guides):
            out.add(sid)
        elif s["origin"] == "user" and (rec := _record(s["dir"])) and rec.get("key") in keys and folder_hash(s["dir"]) == rec.get("hash"):
            out.add(sid)
    return out

def index(project=None, config=None):
    maybe_import()
    every = library(project)
    native = native_ids(project, config, _lib=every)
    return [dict({k: s[k] for k in INDEX_FIELDS}, claude_native=s["id"].casefold() in native, pinned=pinned(s))
            for s in every]

# ------------------------------------------------------------------ CLI
def register(sub):
    p = sub.add_parser("skills", help="the user's skills, for every AI: catalog, list, load, read, import, pending, decide, index")
    p.add_argument("action", choices=["catalog", "list", "load", "read", "import", "pending", "decide", "index", "batch"])
    p.add_argument("name", nargs="?", default="", help="load, read: the skill; decide: the decision's id")
    p.add_argument("path", nargs="?", default="", help="read: the file; decide: keep, replace, merge or keep_both (advise: store recommendation from --json-file)")
    for flag, kw in (("--ai", {"default": "", "help": "catalog: target AI"}), ("--project", {"default": "", "help": "project folder"}),
                     ("--claude-config", {"default": "", "help": "catalog, index: Claude config folder"}),
                     ("--kind", {"default": "", "choices": ["", "game", "plain"], "help": "catalog: project kind"}),
                     ("--no-import", {"action": "store_true", "help": "catalog: skip external import"}),
                     ("--json", {"action": "store_true", "help": "pending, decide: answer in JSON"}),
                     ("--merged-file", {"default": "", "help": "decide merge: merged SKILL.md"}),
                     ("--json-file", {"default": "", "help": "decide advise: recommendation JSON"})):
        p.add_argument(flag, **kw)
    p.set_defaults(fn=cmd_skills)

def _decide_cli(a):
    try:
        if a.path == "advise":
            dec = advise(a.name, _read_json(a.json_file, {}) if a.json_file else {})
            return json.dumps({"ok": True, "decision": dec}, ensure_ascii=False) if a.json else "Recommendation stored for %s / %s." % (dec["a"], dec["b"])
        dec = decide(a.name, a.path, _read(a.merged_file) if a.merged_file else None)
    except (LookupError, ValueError, OSError, rbxpaths.KitError) as e:
        if a.json:
            return json.dumps({"ok": False, "error": str(e)}, ensure_ascii=False)
        raise SystemExit(str(e))
    return json.dumps({"ok": True, "decision": dec}, ensure_ascii=False) if a.json else "Decided: %s (%s / %s)." % (dec["choice"], dec["a"], dec["b"])

def _answer(a):
    project = a.project or None
    if a.action == "catalog":
        return catalog(a.ai, project, a.claude_config or None, a.kind, not a.no_import)
    if a.action == "list":
        return listing(project)
    if a.action == "load":
        return load(a.name, project)
    if a.action == "read":
        return read_file(a.name, a.path, project)
    if a.action == "import":
        return json.dumps(import_external(), ensure_ascii=False)
    if a.action == "pending":
        items = pending()
        return json.dumps(items, ensure_ascii=False) if a.json else (
            "\n".join("%s: %s / %s (%s)" % (d["id"], d["a"], d["b"], d.get("reason", "")) for d in items)
            or "No skill decisions are waiting.")
    if a.action == "index":
        return json.dumps(index(project, a.claude_config or None), ensure_ascii=False)
    if a.action == "batch":  # several of the above in one go: their arguments in, their answers out, both as JSON lists
        return json.dumps([_answer(_parser().parse_args(["skills", *asked])) for asked in json.load(sys.stdin)], ensure_ascii=False)
    return _decide_cli(a)

def cmd_skills(a):
    try:
        out = _answer(a)
    except LookupError as e:
        raise SystemExit(str(e))
    print(out, end="" if a.action == "catalog" else "\n")

def _parser():
    import argparse
    ap = argparse.ArgumentParser(prog="rbxskills")
    register(ap.add_subparsers(dest="cmd", required=True))
    return ap

if __name__ == "__main__":
    args = _parser().parse_args()
    args.fn(args)
