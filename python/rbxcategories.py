"""Categories in Knowledge: chooser, category resolution, skill/game folder layout, and shipped provenance."""
import os, re, unicodedata

import rbxpaths

OTHER, SKILLS, GAMES, ROBLOX, FRIDAE = "Other", "Skills", "Games", "Roblox", "Fridae"
STATE = ".fridae-vault"
GAMES_FILE, SHIPPED_FILE, SORTED_FILE = "games.json", "shipped.json", "sorted.json"
MAX_WORDS, NAME_MAX = 4, 60
NOT_SECTIONS = {SKILLS.casefold(), GAMES.casefold(), "_tools", "_data"}
RULES_NAME, LESSONS_NAME, SIDECAR = "House rules.md", "studio-lessons.md", "superseded.json"
FORMAT_DROP = frozenset("­​‎‏‪‫‬‭‮⁦⁧⁨⁩﻿")
_MARKERS = ("default.project.json", "wally.toml", "rokit.toml", "aftman.toml")
_DEFAULT = {"categories": ["Roblox", "UI and UX", "Coding workflow", "Product and UX research", "Documents",
                           "Art and assets", "Cloud GPUs", "Writing", "Fridae", "Other"],
            "vague": ["other", "misc", "miscellaneous", "notes", "note", "stuff", "general"],
            "names": {}, "keywords": {}}
_TABLE, _PROV = {}, {}
_WORDS_RE = re.compile(r"[a-z0-9][a-z0-9+#-]*")
_SAFE_LEAD_RE = re.compile(r"^[\s._]+")
_SAFE_TRAIL_RE = re.compile(r"[\s.]+$")
_DEV_RE = re.compile(r"(com|lpt)[0-9¹²³]")
_SEC_NUM_RE = re.compile(r"^\d+[ ._-]*")
_SEP_SPLIT_RE = re.compile(r"[\\/]")


class CategoryError(ValueError):
    pass

def knowledge():
    return rbxpaths.knowledge_dir()

def state_dir(root=None):
    return os.path.join(root or knowledge(), STATE)

def made(root=None):
    return os.path.isfile(os.path.join(state_dir(root), SORTED_FILE))

def table():
    path = os.path.join(rbxpaths.KIT, "vault", "Fridae", "Data", "categories.json")
    try:
        sig = (path, os.stat(path).st_mtime_ns)
    except OSError:
        return _DEFAULT
    if _TABLE.get("sig") != sig:
        data = rbxpaths.read_json(path)
        if not isinstance(data, dict) or not isinstance(data.get("categories"), list):
            return _DEFAULT
        _TABLE.update(sig=sig, data=dict(_DEFAULT, **data))
    return _TABLE["data"]

def base_categories():
    return [c for c in table()["categories"] if isinstance(c, str)]

def _words(text):
    return _WORDS_RE.findall(unicodedata.normalize("NFKD", str(text or "")).casefold())

def _hits(word_list, phrase):
    p = phrase.casefold().split()
    if len(p) == 1:
        return sum(1 for w in word_list if w == p[0])
    n = len(p)
    return sum(1 for i in range(len(word_list) - n + 1) if word_list[i:i + n] == p)

def scores(name, text=""):
    nw, tw, out = _words(str(name or "").replace("-", " ").replace("_", " ")), _words(text), {}
    for cat, kws in (table().get("keywords") or {}).items():
        s = sum(3 * _hits(nw, k) + _hits(tw, k) for k in kws if isinstance(k, str))
        if s:
            out[cat] = s
    return out

def choose(name="", text="", default=OTHER):
    names, bare = table().get("names") or {}, str(name or "").strip().rsplit(":", 1)[-1].strip()
    for k in (bare, bare.casefold()):
        if k in names:
            return names[k]
    sc = scores(bare, text)
    if not sc:
        return default
    order = {c: i for i, c in enumerate(base_categories())}
    return max(sc, key=lambda c: (sc[c], -order.get(c, 99)))


# ------------------------------------------------------------------ names of categories
def safe_name(name):
    t = unicodedata.normalize("NFC", str(name or ""))
    t = "".join(" " if (unicodedata.category(c) in ("Cc", "Cs") or c in FORMAT_DROP or c in '/\\:*?"<>|') else c for c in t)
    t = _SAFE_TRAIL_RE.sub("", _SAFE_LEAD_RE.sub("", " ".join(t.split())))
    if len(t) > NAME_MAX:
        t = t[:NAME_MAX].rsplit(" ", 1)[0].strip(" .") or t[:NAME_MAX].strip(" .")
    stem = t.split(".")[0].strip().casefold()
    if stem in ("con", "prn", "aux", "nul", "conin$", "conout$") or _DEV_RE.fullmatch(stem):
        t = "Folder " + t
    return t

def _singular(w):
    if len(w) > 4 and w.endswith("ies"):
        return w[:-3] + "y"
    if len(w) > 4 and w.endswith("sses"):
        return w[:-2]
    return w[:-1] if len(w) > 3 and w.endswith("s") and not w.endswith("ss") else w

def key(name):
    return " ".join(sorted(_singular(w) for w in _words(str(name or "").replace("&", " and "))))

def _tidy(name):
    t = safe_name(name)
    return (t[0].upper() + t[1:]) if t and t == t.lower() else t

def _entry_is_dir(e):
    try: return e.is_dir(follow_symlinks=False)
    except OSError: return False

def existing(root=None):
    out, root = list(base_categories()), root or knowledge()
    have, sk_cf = {key(c) for c in out}, SKILLS.casefold()
    for n, e in rbxpaths.scandir_sorted(root):
        if not n.startswith((".", "_")) and n.casefold() != sk_cf and _entry_is_dir(e):
            if (kn := key(n)) not in have: out.append(n); have.add(kn)
    return out

def resolve(given, there=None, root=None):
    there = existing(root) if there is None else there
    name = _tidy(given)
    k = key(name) if name else ""
    if not k:
        raise CategoryError("The category has no usable name.")
    vague = {_singular(v) for v in table().get("vague") or ()}
    if k in vague or all(w in vague for w in k.split()):
        raise CategoryError("'%s' is too vague for a category." % name)
    if len(k.split()) > MAX_WORDS:
        raise CategoryError("'%s' is longer than %d words; a category is 1 to 4 plain words." % (name, MAX_WORDS))
    for c in there:
        if key(c) == k:
            return c, False
    import difflib
    best, ratio = max(((c, difflib.SequenceMatcher(None, key(c), k).ratio()) for c in there), key=lambda x: x[1], default=(None, 0.0))
    return (best, False) if best is not None and len(k) >= 5 and ratio >= 0.88 else (name, True)

def file_into(given, name="", text="", kind="note", root=None):
    root, why, cat, is_new = root or knowledge(), "", None, False
    if str(given or "").strip():
        try:
            cat, is_new = resolve(given, root=root)
        except CategoryError as e:
            why = str(e)
    if cat is None:
        cat, is_new = choose(name, text), False
    folder = os.path.join(root, cat, SKILLS) if kind == "skill" else os.path.join(root, cat)
    is_new = is_new and not os.path.isdir(os.path.join(root, cat))
    os.makedirs(folder, exist_ok=True)
    return {"category": cat, "made": is_new, "folder": folder, "why": why}

def sections(cat_dir):
    return [n for n, e in rbxpaths.scandir_sorted(cat_dir)
            if not n.startswith((".", "_")) and n.casefold() not in NOT_SECTIONS and _entry_is_dir(e)]

def section_words(section):
    return [w for w in _words(_SEC_NUM_RE.sub("", section)) if w not in ("and", "the", "of", "a", "for", "to", "in")]

def choose_section(cat_dir, title, text=""):
    tw, xw, best, score = set(_words(title)), _words(text), "", 0
    for s in sections(cat_dir):
        ws = {_singular(w) for w in section_words(s)}
        if ws:
            t = sum(3 for w in tw if _singular(w) in ws)
            x = sum(1 for w in xw if _singular(w) in ws)
            if (t or x >= 2) and t + x > score:
                best, score = s, t + x
    return best


# ------------------------------------------------------------------ paths inside Knowledge and the vault
def skill_unit(path):
    parts = str(path or "").replace("\\", "/").split("/")
    if len(parts) >= 4 and parts[1] == SKILLS and parts[0] and parts[2]:
        return "/".join(parts[:3]), parts[2]
    if len(parts) >= 3 and parts[0] == SKILLS and parts[1]:
        return "/".join(parts[:2]), parts[1]
    return None

def is_game_path(path):
    parts = str(path or "").replace("\\", "/").split("/")
    return len(parts) >= 2 and parts[0] == ROBLOX and parts[1] == GAMES

def skill_dirs(root, legacy_flat=True):
    out, sk_cf = [], SKILLS.casefold()
    for n, e in rbxpaths.scandir_sorted(root):
        if n.startswith(".") or not _entry_is_dir(e): continue
        p = e.path
        if os.path.isfile(os.path.join(p, "SKILL.md")):
            if legacy_flat: out.append(p)
            continue
        sk = os.path.join(p, SKILLS)
        if n.casefold() == sk_cf or os.path.islink(sk): continue
        for m, se in rbxpaths.scandir_sorted(sk):
            if not m.startswith("."):
                try:
                    if not se.is_symlink() and os.path.isfile(os.path.join(se.path, "SKILL.md")): out.append(se.path)
                except OSError: pass
    return out

def skill_names(root):
    return {os.path.basename(d).casefold(): d for d in skill_dirs(root)}

def free_skill_dir(root, category, name, sep="-"):
    taken, n, k = skill_names(root), name, 2
    while n.casefold() in taken or os.path.lexists(os.path.join(root, category, SKILLS, n)):
        n, k = "%s%s%d" % (name, sep, k), k + 1
    return os.path.join(root, category, SKILLS, n)


# ------------------------------------------------------------------ Roblox games' notes
def path_key(project):
    return str(project or "").replace("/", "\\").rstrip("\\").lower()

def _config_projects():
    data = rbxpaths.read_json(rbxpaths.CONFIG)
    items = data.get("projects") if isinstance(data, dict) else None
    return [p for p in items or () if isinstance(p, dict) and isinstance(p.get("path"), str)]

def _looks_roblox(project):
    try:
        top = [n.lower() for n in os.listdir(project)]
    except OSError:
        return False
    if any(n in _MARKERS or n.endswith((".project.json", ".rbxl", ".rbxlx")) for n in top):
        return True
    src = os.path.join(project, "src")
    if os.path.isfile(os.path.join(src, ".manifest.json")):
        return True
    seen = [0]

    def luau(d, depth):
        try:
            entries = os.listdir(d)
        except OSError:
            return False
        subs = []
        for n in entries:
            seen[0] += 1
            if seen[0] > 2000:
                return False
            low = n.lower()
            if low.endswith(".luau"):
                return True
            if depth > 0 and not low.startswith(".") and low != "node_modules" and os.path.isdir(os.path.join(d, n)):
                subs.append(os.path.join(d, n))
        return any(luau(x, depth - 1) for x in subs)
    return luau(src, 3)

def project_entry(project):
    k = path_key(project)
    return next((p for p in _config_projects() if path_key(p["path"]) == k), None)

def is_roblox(project):
    if not project:
        return False
    if path_key(os.environ.get("RBXKIT_PROJECT") or "") == path_key(project) and os.environ.get("RBXKIT_ROBLOX"):
        return os.environ.get("RBXKIT_ROBLOX", "1").strip() != "0"
    e = project_entry(project)
    kind = e.get("kind").strip().lower() if e and isinstance(e.get("kind"), str) else ""
    return kind != "plain" if kind in ("game", "roblox", "plain") else _looks_roblox(project)

def project_name(project):
    e = project_entry(project)
    name = e.get("name") if e and isinstance(e.get("name"), str) and e["name"].strip() else ""
    return name or os.path.basename(os.path.normpath(project))

def games(root=None):
    data = rbxpaths.read_json(os.path.join(state_dir(root), GAMES_FILE))
    return {k: v for k, v in data.items() if isinstance(k, str) and isinstance(v, str)} if isinstance(data, dict) else {}

def _pick_game_folder(have, k, project, name):
    if k in have and have[k] and safe_name(have[k]) == unicodedata.normalize("NFC", have[k]):
        return have[k], True
    taken = {v.casefold() for kk, v in have.items() if kk != k}
    want = safe_name(name or project_name(project)) or "Game"
    folder = want
    if folder.casefold() in taken:
        folder = safe_name("%s (%s)" % (want, re.split(r"[\\/]", str(project).rstrip("\\/"))[-1])) or want
    n = 2
    while folder.casefold() in taken:
        folder, n = "%s %d" % (want, n), n + 1
    return folder, False

def game_folder(project, name=None, root=None, save=True):
    root, k = root or knowledge(), path_key(project)
    folder, linked = _pick_game_folder(games(root), k, project, name)
    if linked or not save:
        return folder
    path = os.path.join(state_dir(root), GAMES_FILE)
    try:
        with rbxpaths.locked(path + ".lock", 5.0, 30.0, OSError("busy")):
            data = rbxpaths.read_json(path)
            if (data is None and os.path.exists(path)) or (data is not None and not isinstance(data, dict)):
                return folder
            have = {kk: v for kk, v in (data or {}).items() if isinstance(kk, str) and isinstance(v, str)}
            folder, linked = _pick_game_folder(have, k, project, name)
            if not linked:
                have[k] = folder
                rbxpaths.write_json(path, have, indent=1, ensure_ascii=False)
    except OSError:
        return folder
    return folder

def game_dir(project, name=None, root=None, save=True):
    root = root or knowledge()
    return os.path.join(root, ROBLOX, GAMES, game_folder(project, name, root, save))


# ------------------------------------------------------------------ what came from the app
def shipped(root=None):
    data = rbxpaths.read_json(os.path.join(state_dir(root), SHIPPED_FILE))
    out = {"version": "", "made": "", "files": {}, "skills": {}}
    if isinstance(data, dict):
        for k in out:
            if isinstance(data.get(k), type(out[k])):
                out[k] = data[k]
    return out

def provenance(root=None):
    root = root or knowledge()
    sp, bp = os.path.join(state_dir(root), SHIPPED_FILE), os.path.join(state_dir(root), "base.json")
    sig = []
    for p in (sp, bp):
        try:
            st = os.stat(p)
            sig.append((st.st_ino, st.st_mtime_ns, st.st_size))
        except OSError:
            sig.append(None)
    sig = tuple(sig)
    hit = _PROV.get(root)
    if hit and hit[0] == sig:
        return hit[1]
    ship = set(shipped(root)["files"])
    base = rbxpaths.read_json(bp)
    vault = set(base.get("files") or {}) if isinstance(base, dict) and isinstance(base.get("files"), dict) else set()
    res = (ship, vault)
    _PROV[root] = (sig, res)
    return res

def is_yours(path, root=None, _prov=None):
    root = root or knowledge()
    try:
        rel = os.path.relpath(path, root).replace(os.sep, "/")
    except ValueError:
        return False
    if rel.startswith("../") or skill_unit(rel) or is_game_path(rel) or any(p.startswith(".") for p in rel.split("/")):
        return False
    ship, vault = provenance(root) if _prov is None else _prov
    return rel not in ship and rel not in vault
