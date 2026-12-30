"""Markdown and front matter helpers for named guides, manual skills and archive maintenance."""
import contextlib, functools, os, re, threading
from collections import Counter, defaultdict

import rbxpaths
from rbxpaths import KIT, project_dir


def guides_dir():
    mine, shipped = os.path.join(rbxpaths.knowledge_dir(), "Roblox"), os.path.join(rbxpaths.KIT, "vault", "Roblox")
    return shipped if os.path.isdir(shipped) else mine

KB = guides_dir()
_KB_AT_START = KB
API_DIR = os.path.join(KIT, "vault", "Fridae", "Data")
SKIP_ROOT = {"SYMPTOMS.md", "LICENSE.md"}
STOP = set("a an and are as at be but by can do does for from get got how i if in into is it its make "
           "my me of on or so that the then there this to too up use using want way what when where which while "
           "why will with without you your we our not no just also should would could any some all".split())
SYN = {
    "lag": ["performance", "fps"], "laggy": ["performance", "fps"], "stutter": ["performance", "hitch"],
    "fps": ["performance", "frame"], "slow": ["performance"], "crash": ["memory", "crash"],
    "save": ["datastore"], "saving": ["datastore"], "saves": ["datastore"], "data": ["datastore"],
    "progress": ["datastore"], "wipe": ["datastore", "reset"], "dupe": ["duplication", "exploit"],
    "buy": ["purchase"], "bought": ["purchase", "receipt"], "robux": ["purchase", "monetization"],
    "exploit": ["exploiter", "security"], "hack": ["exploit", "exploiter"], "cheat": ["exploit", "anticheat"],
    "gui": ["ui"], "ui": ["gui"], "menu": ["ui", "gui"], "button": ["ui", "button"], "hud": ["ui", "hud"],
    "phone": ["mobile"], "mobile": ["phone", "touch"], "controller": ["gamepad"], "xbox": ["gamepad", "console"],
    "sword": ["weapon", "blade", "tool"], "weapon": ["tool", "weapon"], "anim": ["animation"],
    "particles": ["particle", "vfx"], "effect": ["vfx"], "effects": ["vfx"], "sound": ["audio", "sound"],
    "music": ["audio", "sound"], "npc": ["npc", "humanoid", "enemy"], "enemy": ["npc", "enemy"],
    "map": ["level", "world"], "blender": ["blender", "export"], "model": ["mesh", "model"],
    "remote": ["remoteevent"], "remotes": ["remoteevent"], "server": ["server"], "lobby": ["hub", "lobby"],
    "shop": ["shop", "store"], "pets": ["pet"], "eggs": ["egg", "hatch"], "leaderboard": ["leaderboard", "ordereddatastore"],
    "pass": ["gamepass"], "passes": ["gamepass"], "gamepass": ["game", "pass"], "gamepasses": ["game", "pass"],
    "leave": ["playerremoving", "bindtoclose"], "leaves": ["playerremoving", "bindtoclose"], "quit": ["playerremoving"],
    "servers": ["crossserver", "messagingservice"], "touches": ["touched"], "touch": ["touched"],
    "click": ["clickdetector", "mouseclick"], "clicks": ["clickdetector", "mouseclick"],
    "filter": ["textservice", "filterstringasync"], "timer": ["countdown", "round"], "round": ["round", "intermission"],
}
_API_LOCK = threading.Lock()
_API = None
_TOK_RE, _CAMEL_RE, _WORD_AZ_RE = re.compile(r"[A-Za-z][A-Za-z0-9]*|\d+"), re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|\d+"), re.compile(r"[a-z]+")
_FM_LINE_RE, _FM_LIST_SPLIT_RE = re.compile(r"^([A-Za-z_][\w.-]*):[ \t]*(.*)$"), re.compile(r"[,\s]+")
_PLAIN_WIKI1, _PLAIN_WIKI2 = re.compile(r"\[\[([^\]\|]+)\|([^\]]+)\]\]"), re.compile(r"\[\[([^\]#\|]+)(#[^\]]*)?\]\]")
_PLAIN_MDLINK, _PLAIN_EMPH = re.compile(r"!?\[([^\]]*)\]\([^)]*\)"), re.compile(r"[*_`]{1,3}")
_LIST_DASH_RE = re.compile(r"^[ \t]*-[ \t]+(.+)$")

def kb_dir():
    return KB if KB != _KB_AT_START else guides_dir()

def has_guides():
    return rbxpaths.plugin_enabled("vault", "guides") and os.path.isdir(kb_dir())

def stem(w):
    n = len(w)
    if n > 6:
        if w.endswith("ies"):
            return w[:-3] + "y"
        if w.endswith("ing"):
            return w[:-3]
    if n > 5:
        if w.endswith("ed"):
            return w[:-2]
        if w.endswith("es"):
            return w[:-2]
    if n > 4 and w.endswith("s"):
        return w[:-1]
    return w

def tokens(s):
    out, stop = [], STOP
    for word in _TOK_RE.findall(s):
        if len(word) < 2:
            continue
        low = word.lower()
        if low in stop:
            continue
        out.append(stem(low))
        if not (word.isalpha() and (word[1:].islower() or word.isupper())) and not word.isdigit():
            parts = _CAMEL_RE.findall(word)
            if len(parts) > 1:
                for p in parts:
                    if len(p) > 1:
                        pl = p.lower()
                        if pl not in stop:
                            out.append(stem(pl))
    return out

def read(path):
    return rbxpaths.slurp(path)

def note_files():
    import rbxcategories
    kb = kb_dir()
    know = os.path.dirname(os.path.abspath(kb))
    mine = os.path.normcase(os.path.abspath(kb)) == os.path.normcase(os.path.abspath(os.path.join(rbxpaths.knowledge_dir(), "Roblox")))
    files = []
    ship, vault = rbxcategories.provenance(know) if mine else (set(), set())
    check_yours, skip_dirs = mine and (bool(ship) or bool(vault)), (rbxcategories.SKILLS, rbxcategories.GAMES)

    def _walk(folder, depth):
        try:
            with os.scandir(folder) as it: entries = list(it)
        except OSError: return
        sub_dirs, md_files = [], []
        for e in entries:
            n = e.name
            with contextlib.suppress(OSError):
                if e.is_dir(follow_symlinks=False):
                    if not n.startswith((".", "_")) and not (depth == 0 and n in skip_dirs):
                        sub_dirs.append((n, e.path))
                    continue
            if n.endswith(".md") and not (depth == 0 and n in SKIP_ROOT):
                md_files.append((n, e.path))
        for _, p in sorted(md_files):
            if not (check_yours and rbxcategories.is_yours(p, know, _prov=(ship, vault))):
                files.append(p)
        for _, sp in sorted(sub_dirs):
            _walk(sp, depth + 1)

    _walk(kb, 0)
    return files

def query_terms(q):
    terms = Counter(tokens(q))
    for w in _WORD_AZ_RE.findall(q.lower()):
        syns = SYN.get(w)
        if syns:
            for s in syns:
                terms[stem(s)] += 0.4
    return terms

def api_index():
    global _API
    with _API_LOCK:
        if _API is None:
            api = defaultdict(list)
            for cls, info in rbxpaths.read_json(os.path.join(API_DIR, "roblox_api.json"), {}).get("classes", {}).items():
                api[cls].append((None, info.get("deprecated", 0)))
                for m, st in info.get("members", {}).items():
                    api[m].append((cls, st))
            for key, st in rbxpaths.read_json(os.path.join(API_DIR, "api_overrides.json"), {}).items():
                if not key.startswith("_") and "." in key:
                    cls, m = key.split(".", 1)
                    api[m][:] = [r for r in api[m] if r[0] != cls] + [(cls, st)]
            _API = api
        return _API

def api_status(cls, mem):
    return [r for r in api_index().get(mem or cls, []) if mem is None or r[0] == cls]

# Markdown parsing for direct reads and explicit archive maintenance.
READ_CAP = 12000
OPENING, WHOLE = "(opening)", "(whole file)"
_FM_RE = re.compile(r"^\ufeff?---[ \t]*\r?\n(.*?)\r?\n---[ \t]*(\r?\n|$)", re.S)
_FENCE = re.compile(r"^[ \t]{0,3}(```+|~~~+)")
_HEAD = re.compile(r"^(#{1,6})[ \t]+(.+?)[ \t]*#*[ \t]*$")
KINDS = ("rule", "lesson", "taste", "reference", "guide")
SOURCES = ("lihfolk", "user", "agent", "community", "game", "fridae")
_KIND_WORDS = {
    "rule": "rule", "rules": "rule", "house-rule": "rule", "house-rules": "rule", "policy": "rule",
    "lesson": "lesson", "lessons": "lesson", "learned": "lesson", "learning": "lesson", "note": "lesson",
    "taste": "taste", "style": "taste", "preference": "taste",
    "reference": "reference", "atlas": "reference", "glossary": "reference", "case-study": "reference",
    "hub": "reference", "api": "reference", "card": "reference", "concept": "reference", "teardown": "reference",
    "guide": "guide", "how-to": "guide", "howto": "guide", "tutorial": "guide", "checklist": "guide",
    "recipe": "guide", "build": "guide", "template": "guide", "troubleshooting": "guide", "playbook": "guide",
}
_REFERENCE_FOLDERS = ("46 Resource Library/", "52 Core Concepts/", "57 API and Concept Atlas/", "62 Engine Reference Cards/")
_CREDIT = re.compile(r"(CC BY[^\n]{0,40}LihFolk|LihFolk[^\n]{0,40}CC BY|\(c\)[^\n]{0,20}LihFolk)", re.I)
_DATE = re.compile(r"\b(\d{4})-(\d{2})(?:-(\d{2}))?\b")
_USER_BY = {"user", "you", "me", "the user", "owner", "human"}
_WIKILINK = re.compile(r"\[\[([^\]\|#\n]+)(?:#[^\]\|\n]*)?(?:\|[^\]\n]*)?\]\]")
_WIKI_VALUE = re.compile(r"^\[\[([^\]\|#]+)(?:#[^\]\|]*)?(?:\|[^\]]*)?\]\]$")
_LIST_ITEM = re.compile(r'\s*(?:"((?:[^"\\]|\\.)*)"|\'([^\']*)\'|([^,]+?))\s*(?:,|$)')
LINKS_MAX = 40
_IRREGULAR = {
    "chos": "choos", "chosen": "choos", "picked": "pick", "mad": "mak", "made": "mak", "built": "build",
    "went": "go", "gone": "go", "ran": "run", "wrote": "writ", "written": "writ", "liked": "lik",
    "hated": "hat", "hate": "hat", "felt": "feel", "saw": "see", "seen": "see", "kept": "keep",
    "bought": "buy", "sold": "sell", "paid": "pay", "taught": "teach", "thought": "think", "led": "lead",
}
_JOIN = re.compile(r"\b(data)[ \t-]+(stores?)\b", re.I)
TEAM = os.path.join(KIT, "vault", "Fridae", "Team")

def size_text(n):
    return "%.1f KB" % (n / 1024)

def split_front(text):
    m = _FM_RE.match(text or "")
    if not m:
        return {}, text
    fm, key = {}, None
    for line in m.group(1).splitlines():
        mm = _FM_LINE_RE.match(line)
        if mm:
            key, val = mm.group(1), mm.group(2).strip()
            fm[key] = "" if val in (">", "|", ">-", "|-", ">+", "|+") else val.strip("\"'")
        elif key and line[:1] in (" ", "\t"):
            fm[key] = (fm[key] + " " + line.strip()).strip()
    return fm, text[m.end():]

def game_name(project):
    return os.path.basename(os.path.normpath(project)) if project else ""

def _fm_list(v):
    v = (v or "").strip()
    v = v[1:-1] if v.startswith("[") and v.endswith("]") else v
    return [x.strip().strip("'\"") for x in _FM_LIST_SPLIT_RE.split(v) if x.strip().strip("'\"")]

def _kind_word(w):
    w = (w or "").strip().casefold()
    w = w.split("/", 1)[1] if w.startswith(("type/", "kind/")) else w
    return _KIND_WORDS.get(w) or (w if w in KINDS else "")

def _in_kb(path):
    try:
        kb = os.path.abspath(kb_dir())
        return os.path.commonpath([kb, os.path.abspath(path)]) == kb
    except ValueError:
        return False

def note_labels(shelf, title, path, fm=None, body="", project=""):
    fm, norm = fm or {}, (path or "").replace(os.sep, "/")
    base, t = os.path.basename(norm), (title or "").casefold()
    kb_rel = os.path.relpath(path, kb_dir()).replace(os.sep, "/") if path and _in_kb(path) else ""
    kind = _kind_word(fm.get("kind")) or _kind_word(fm.get("type")) or next(
        (kw for tag in _fm_list(fm.get("tags")) if (tag.casefold().startswith(("type/", "kind/")) or tag.casefold() in KINDS) and (kw := _kind_word(tag))), "")
    if not kind:
        kind = ("rule" if t in ("house rules", "house rules.md") else
                "taste" if "/taste/" in "/" + norm.casefold() else
                "lesson" if t in ("lessons.md", "studio-lessons", "lessons") else
                "reference" if kb_rel.startswith(_REFERENCE_FOLDERS) or t == "glossary" or base in ("PROJECT.md", "GAME.md") else
                {"vault": "reference", "guides": "guide", "team": "guide"}.get(shelf, "lesson"))
    src = (fm.get("source") or fm.get("origin") or "").strip().casefold()
    source = (src if src in SOURCES else
              "community" if fm.get("contributor") or fm.get("submitted_by") else
              "game" if shelf == "game" else
              ("user" if fm["by"].strip().casefold() in _USER_BY else "agent") if fm.get("by") else
              "lihfolk" if kb_rel or "/lihfolk/" in norm.casefold() or (body and _CREDIT.search(body[-4000:] + body[:2000])) else
              "agent" if t in ("studio-lessons", "lessons.md") else
              "fridae" if shelf in ("guides", "team") else "user")
    day = next(("%s-%s-%s" % (m.group(1), m.group(2), m.group(3) or "01")
                for key in ("updated", "date", "when", "created", "verified", "last_verified")
                if (m := _DATE.search(fm.get(key) or ""))), "")
    return {"game": game_name(project) if project else "all", "kind": kind, "source": source, "date": day}

def _plain(s):
    if "[[" in s:
        s = _PLAIN_WIKI1.sub(r"\2", s)
        s = _PLAIN_WIKI2.sub(r"\1", s)
    if "[" in s:
        s = _PLAIN_MDLINK.sub(r"\1", s)
    return " ".join(_PLAIN_EMPH.sub("", s).split())

def wikilinks(text, limit=LINKS_MAX):
    out, seen = [], set()
    for m in _WIKILINK.finditer(text or ""):
        t = " ".join(m.group(1).split()).casefold()
        t = (t[:-3] if t.endswith(".md") else t).rsplit("/", 1)[-1]
        if t and t not in seen:
            seen.add(t)
            out.append(t)
            if len(out) >= limit:
                break
    return out

def _title_value(v):
    v = v.strip().strip("\"'").strip()
    m = _WIKI_VALUE.match(v)
    v = " ".join((m.group(1) if m else v).replace('\\"', '"').split())
    return (v[:-3] if v.casefold().endswith(".md") else v).rsplit("/", 1)[-1].strip()

@functools.lru_cache(maxsize=64)
def _front_key_re(key):
    """The frontmatter line pattern for one key; callers repeat a handful of keys, so compile each once."""
    return re.compile(r"^%s[ \t]*:[ \t]*(.*)$" % re.escape(key))

def _front_block_titles(fm_block, key):
    if key not in fm_block:
        return []
    lines = fm_block.splitlines()
    key_re = _front_key_re(key)
    for n, line in enumerate(lines):
        mm = key_re.match(line)
        if not mm:
            continue
        v = mm.group(1).strip()
        if not v:
            vals = []
            for nxt in lines[n + 1:]:
                item = _LIST_DASH_RE.match(nxt)
                if not item:
                    break
                vals.append(item.group(1))
        elif v.startswith("[") and not v.startswith("[["):
            vals = [a or b or c for a, b, c in _LIST_ITEM.findall(v[1:-1] if v.endswith("]") else v[1:])]
        else:
            vals = [v]
        out, seen = [], set()
        for x in vals:
            t = _title_value(x)
            if t and t.casefold() not in seen:
                seen.add(t.casefold())
                out.append(t)
        return out
    return []

def supersession(text):
    m = _FM_RE.match(text or "")
    if not m:
        return [], ""
    by = _front_block_titles(m.group(1), "superseded_by")
    return _front_block_titles(m.group(1), "supersedes"), (by[0] if by else "")

def superseded_map(entries=(), sidecars=None):
    claims, marks = {}, {}
    for d in entries:
        if d.get("superseded_by"):
            marks.setdefault(d["title"].casefold(), d["superseded_by"])
        for old in d.get("supersedes") or ():
            claims.setdefault(old.casefold(), d["title"])
    return {old: new for old, new in {**claims, **(sidecars or {}), **marks}.items() if new and new.casefold() != old}

def parse_sections(text):
    fm, body = split_front(text)
    heads, fence, pos = [], None, 0
    for line in body.splitlines(keepends=True):
        f = _FENCE.match(line)
        if f:
            mark = f.group(1)
            if fence is None:
                fence = mark
            elif mark[0] == fence[0] and len(mark) >= len(fence) and not line.strip()[len(mark):].strip():
                fence = None
        elif fence is None:
            h = _HEAD.match(line.rstrip("\r\n"))
            if h and len(h.group(1)) <= 3:
                heads.append((pos, len(h.group(1)), h.group(2).strip()))
        pos += len(line)
    label, first_h1 = "", None
    if heads and heads[0][1] == 1 and not body[:heads[0][0]].strip():
        first_h1 = heads.pop(0)
        label = first_h1[2]
    label, secs, first = label or fm.get("name", ""), [], (heads[0][0] if heads else len(body))
    open_from = (first if (nl := body.find("\n", first_h1[0])) < 0 else min(nl + 1, first)) if first_h1 else 0
    if body[open_from:first].strip():
        secs.append({"heading": OPENING if heads else WHOLE, "level": 0, "parents": [], "start": 0, "own_end": first, "end": first})
    stack = []
    for i, (p, lvl, h) in enumerate(heads):
        own_end = heads[i + 1][0] if i + 1 < len(heads) else len(body)
        end = next((q for q, ll, _ in heads[i + 1:] if ll <= lvl), len(body))
        stack = [s for s in stack if s[0] < lvl]
        secs.append({"heading": h, "level": lvl, "parents": [s[1] for s in stack], "start": p, "own_end": own_end, "end": end})
        stack.append((lvl, h))
    return {"fm": fm, "body": body, "label": label, "description": fm.get("description", ""), "sections": secs}

def _norm(t):
    return t[:-1] if len(t) > 4 and t.endswith("e") else t

def _pfold(t):
    t = _norm(t)
    return _IRREGULAR.get(t, t)

def _fold_terms(q, fold):
    terms = Counter()
    for t, w in query_terms(q).items():
        terms[fold(t)] += w
    return terms

def ptokens(s): return [_pfold(t) for t in tokens(_JOIN.sub(r"\1\2", s))]

def pquery_terms(q): return _fold_terms(_JOIN.sub(r"\1\2", q), _pfold)

def guide_files():
    import rbxtools
    out, seen, ref_dirs = [], set(), set()
    for name, (rel, _) in rbxtools.KIT_GUIDES.items():
        path = os.path.normpath(os.path.join(KIT, rel))
        if rel.endswith(".md") and os.path.isfile(path) and path not in seen:
            out.append((name, path))
            seen.add(path)
    for name, (rel, _) in rbxtools.KIT_GUIDES.items():
        refs = os.path.join(os.path.dirname(os.path.normpath(os.path.join(KIT, rel))), "references")
        if refs not in ref_dirs:
            ref_dirs.add(refs)
            for f, path in [(n, e.path) for n, e in rbxpaths.scandir_sorted(refs) if n.endswith(".md") and not n.startswith(".")]:
                if path not in seen:
                    out.append(("%s/%s" % (name, f[:-3]), path)); seen.add(path)
    return out

def kit_team_dir():
    return TEAM

def team_files(folder):
    return [(n[:-3], e.path) for n, e in rbxpaths.scandir_sorted(folder) if n.endswith(".md") and not n.startswith(".")]

def heading_arg(p, s):
    if not s["level"]:
        return s["heading"]
    same = [x for x in p["sections"] if x["heading"].casefold() == s["heading"].casefold()]
    return (s["parents"][-1] + " > " + s["heading"]) if len(same) > 1 and s["parents"] else s["heading"]

def find_section(p, heading):
    want, secs = " ".join(heading.split()).casefold(), p["sections"]
    if want in ("", "opening", OPENING, "whole", "whole file", WHOLE):
        return secs[0] if secs and not secs[0]["level"] else None
    hit = next((s for s in secs if s["heading"].casefold() == want), None)
    if hit:
        return hit
    if " > " in want:
        parent, child = [x.strip() for x in want.rsplit(" > ", 1)]
        hit = next((s for s in secs if s["parents"] and parent in s["parents"][-1].casefold() and child in s["heading"].casefold()), None)
        if hit:
            return hit
    return (next((s for s in secs if s["level"] and want in s["heading"].casefold()), None)
            or next((s for s in secs if s["level"] and all(w in s["heading"].casefold() for w in want.split())), None))

def cap_text(text, subheads, title, shelf, cap=READ_CAP):
    raw = text.encode("utf-8")
    if len(raw) <= cap:
        return text
    cut = raw[:cap].decode("utf-8", "ignore")
    cut = cut[:cut.rfind("\n")] if "\n" in cut else cut
    note = "\n\n(This section is %s; only its first %d KB is shown." % (size_text(len(raw)), cap // 1000)
    note += (" Read one of its parts by heading instead: " + " · ".join(h for _, h in subheads)
             + " (use the section heading in '%s')." % title if subheads else ")")
    return cut.rstrip() + note

def s_size(p, s):
    return len(p["body"][s["start"]:s["end"]].encode("utf-8"))

def sections_listing(d_or_path, shelf, title):
    p = parse_sections(d_or_path)
    return p, ["%s%s%s  (%s)" % ("  " * max(0, s["level"] - 2), ("#" * s["level"] + " ") if s["level"] else "", s["heading"], size_text(s_size(p, s)))
               for s in p["sections"]]

def section_text(p, s):
    """The words of one section (the file's description above its opening), and the headings inside it."""
    body = p["body"][s["start"]:s["end"]].rstrip()
    if not s["level"] and p["description"]:
        body = "> " + p["description"] + "\n\n" + body.lstrip()
    return body, [(x["level"], x["heading"]) for x in p["sections"] if s["start"] < x["start"] < s["end"]]

def skills_answer(q, k, kind=""):
    import rbxskills
    hits = rbxskills.search(q, kind, k, project_dir())
    return "\n".join(rbxskills.pointer(h) for h in hits) if hits else 'No skill matches "%s". Try other words, or rbx_skill action \'list\' for every skill.' % q
