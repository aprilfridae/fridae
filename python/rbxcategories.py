"""Categories: one folder per kind of know-how, holding its notes and its skills, in the user's Knowledge folder.

  <home>/Knowledge/<Category>/[<Section>/]<note>.md       notes (a section is a sub-folder: "05 UI and UX", "Ideas")
  <home>/Knowledge/<Category>/Skills/<skill>/SKILL.md      skills
  <home>/Knowledge/Roblox/Games/<Game>/                    one Roblox game's notes and its House rules

The folders are the truth: a note or skill moved in Finder or Obsidian is in its new category from then on. The app's
own vault/ has the same shape (vault/<Category>/Skills/...), with Fridae's own instructions in vault/Fridae.

What lives here:
  - the chooser (choose, choose_section): a name table and keywords, from vault/Fridae/Data/categories.json, which
    app-rs/src/categories.rs reads too;
  - the category check every writer goes through (file_into): an agent's own category name is reused when it is a
    near-duplicate of one there is, refused when it is too vague, else made;
  - Roblox games' note folders (game_dir), linked by the project's path in Knowledge/.fridae-vault/games.json, so a
    renamed project keeps its folder;
  - what of Knowledge was copied from the app (the shipped manifest) and the one-time move into Knowledge (migrate).
"""
import difflib
import hashlib
import json
import os
import re
import shutil
import time
import unicodedata

import rbxpaths

OTHER = "Other"
SKILLS = "Skills"
GAMES = "Games"
ROBLOX = "Roblox"
FRIDAE = "Fridae"
STATE = ".fridae-vault"          # Knowledge's hidden folder (the vault engine's base record lives there too)
GAMES_FILE = "games.json"        # {project path key: game folder name}
SHIPPED_FILE = "shipped.json"    # {version, made, files: {path: sha256}, skills: {folder path: folder hash}}
SORTED_FILE = "sorted.json"      # what the one-time move did
MAX_WORDS = 4
NAME_MAX = 60
# notes folders that are not sections: Skills and Games, the upkeep reports, dot-folders (the trash)
NOT_SECTIONS = {SKILLS.casefold(), GAMES.casefold(), "_tools", "_data"}
# what is never moved out of the old folders as a note: the files the notes code keeps by name
RULES_NAME, LESSONS_NAME, SIDECAR = "House rules.md", "studio-lessons.md", "superseded.json"
_DEFAULT = {"categories": ["Roblox", "UI and UX", "Coding workflow", "Product and UX research", "Documents",
                           "Art and assets", "Cloud GPUs", "Writing", "Fridae", "Other"],
            "vague": ["other", "misc", "miscellaneous", "notes", "note", "stuff", "general"],
            "names": {}, "keywords": {}}
_TABLE = {}


class CategoryError(ValueError):
    pass


def knowledge():
    return rbxpaths.knowledge_dir()


def state_dir(root=None):
    return os.path.join(root or knowledge(), STATE)


def made(root=None):
    """Whether the one-time move into Knowledge has happened (rbxsort writes its record then): until it has, the old
    <home>/skills and <home>/notes are read and written while they are there (categories.rs made says the same)."""
    return os.path.isfile(os.path.join(state_dir(root), SORTED_FILE))


def table():
    """The chooser's table (vault/Fridae/Data/categories.json), read once per file change; the built-in list when it
    cannot be read."""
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
    return re.findall(r"[a-z0-9][a-z0-9+#-]*", unicodedata.normalize("NFKD", str(text or "")).casefold())


def _hits(word_list, phrase):
    p = phrase.casefold().split()
    if len(p) == 1:
        return sum(1 for w in word_list if w == p[0])
    n = len(p)
    return sum(1 for i in range(len(word_list) - n + 1) if word_list[i:i + n] == p)


def scores(name, text=""):
    """{category: score} of the keywords in a name (three times) and a text."""
    nw = _words(str(name or "").replace("-", " ").replace("_", " "))
    tw = _words(text)
    out = {}
    for cat, kws in (table().get("keywords") or {}).items():
        s = sum(3 * _hits(nw, k) + _hits(tw, k) for k in kws if isinstance(k, str))
        if s:
            out[cat] = s
    return out


def choose(name="", text="", default=OTHER):
    """The category for a skill or note: the name table, then the keywords (the most hits; the table's order breaks a
    tie), else `default`."""
    names = table().get("names") or {}
    bare = str(name or "").strip().rsplit(":", 1)[-1].strip()
    for key in (bare, bare.casefold()):
        if key in names:
            return names[key]
    sc = scores(bare, text)
    if not sc:
        return default
    order = {c: i for i, c in enumerate(base_categories())}
    return max(sc, key=lambda c: (sc[c], -order.get(c, 99)))


# ------------------------------------------------------------------ names of categories
# the invisible characters a folder name never keeps (they hide or reverse what is shown); the joiners stay, so an
# emoji made of several (a family, a flag) keeps its shape. categories.rs FORMAT_DROP is the same list.
FORMAT_DROP = frozenset("­​‎‏‪‫‬‭‮⁦⁧⁨⁩﻿")


def safe_name(name):
    """A category or game name made safe for a folder on every system: no separators, controls (Cc), hidden
    characters of FORMAT_DROP or the characters Windows refuses, no leading dot, _ or space (a folder starting with
    one is hidden everywhere), no trailing dot or space, at most NAME_MAX characters. categories.rs safe_name keeps
    the same rule (without the NFC step: a name the app links is read from the games file, never made again)."""
    t = unicodedata.normalize("NFC", str(name or ""))
    t = "".join(" " if (unicodedata.category(c) in ("Cc", "Cs") or c in FORMAT_DROP or c in '/\\:*?"<>|') else c
                for c in t)
    t = " ".join(t.split())
    t = re.sub(r"[\s.]+$", "", re.sub(r"^[\s._]+", "", t))
    if len(t) > NAME_MAX:
        t = t[:NAME_MAX].rsplit(" ", 1)[0].strip(" .") or t[:NAME_MAX].strip(" .")
    stem = t.split(".")[0].strip().casefold()
    if stem in ("con", "prn", "aux", "nul", "conin$", "conout$") or re.fullmatch(r"(com|lpt)[0-9¹²³]", stem):
        t = "Folder " + t
    return t


def _singular(w):
    if len(w) > 4 and w.endswith("ies"):
        return w[:-3] + "y"
    if len(w) > 4 and w.endswith("sses"):
        return w[:-2]
    if len(w) > 3 and w.endswith("s") and not w.endswith("ss"):
        return w[:-1]
    return w


def key(name):
    """What two category names have in common when they are the same category: their words in any case and order,
    singular, with & read as and."""
    words = _words(str(name or "").replace("&", " and "))
    return " ".join(sorted(_singular(w) for w in words))


def _tidy(name):
    t = safe_name(name)
    if t and t == t.lower():
        t = t[0].upper() + t[1:]  # "game audio" becomes "Game audio", like the categories there are
    return t


def existing(root=None):
    """The categories there are: the built-in ones and every folder at the top of Knowledge (not dot-folders, not the
    old vault download's Skills/)."""
    out = list(base_categories())
    root = root or knowledge()
    try:
        names = sorted(os.listdir(root))
    except OSError:
        names = []
    have = {key(c) for c in out}
    for n in names:
        p = os.path.join(root, n)
        if n.startswith((".", "_")) or n.casefold() == SKILLS.casefold() or not os.path.isdir(p) or os.path.islink(p):
            continue
        if key(n) not in have:
            out.append(n)
            have.add(key(n))
    return out


def resolve(given, there=None, root=None):
    """(category, made): the category an agent named, as one there is when it is a near-duplicate of it (the same
    words in another case or order, singular or plural, & or and, or a very close spelling), else the new name
    tidied. CategoryError when it is empty, too long or too vague ("Other", "Misc", "Notes"...)."""
    there = there if there is not None else existing(root)
    name = _tidy(given)
    if not name:
        raise CategoryError("The category has no usable name.")
    k = key(name)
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
    best, ratio = None, 0.0
    for c in there:
        r = difflib.SequenceMatcher(None, key(c), k).ratio()
        if r > ratio:
            best, ratio = c, r
    if best is not None and len(k) >= 5 and ratio >= 0.88:
        return best, False
    return name, True


def file_into(given, name="", text="", kind="note", root=None):
    """Where a new note or skill goes: {category, made (a new category folder), folder (the category's folder, or its
    Skills/ for a skill), why (when the agent's name was not used)}. The agent's category when it passes resolve; else
    the chooser's (choose), with OTHER the last resort. The folder is made."""
    root = root or knowledge()
    why = ""
    cat, made = None, False
    if str(given or "").strip():
        try:
            cat, made = resolve(given, root=root)
        except CategoryError as e:
            why = str(e)
    if cat is None:
        cat, made = choose(name, text), False  # (the chooser picks only the built-in categories)
    folder = os.path.join(root, cat, SKILLS) if kind == "skill" else os.path.join(root, cat)
    made = made and not os.path.isdir(os.path.join(root, cat))
    os.makedirs(folder, exist_ok=True)
    return {"category": cat, "made": made, "folder": folder, "why": why}


def sections(cat_dir):
    """The sections of a category: its sub-folders that are not Skills, Games or hidden."""
    try:
        names = sorted(os.listdir(cat_dir))
    except OSError:
        return []
    return [n for n in names if not n.startswith((".", "_")) and n.casefold() not in NOT_SECTIONS
            and os.path.isdir(os.path.join(cat_dir, n)) and not os.path.islink(os.path.join(cat_dir, n))]


def section_words(section):
    """A section's words without its number ("05 UI and UX" is ui, and, ux)."""
    return [w for w in _words(re.sub(r"^\d+[ ._-]*", "", section)) if w not in ("and", "the", "of", "a", "for", "to", "in")]


def choose_section(cat_dir, title, text=""):
    """The section of a category a note fits best: the one whose name shares most words with the note's title (three
    times) and text, at least one in the title or two in the text; "" (the category's own folder) when none fits."""
    tw, xw = set(_words(title)), _words(text)
    best, score = "", 0
    for s in sections(cat_dir):
        ws = {_singular(w) for w in section_words(s)}
        if not ws:
            continue
        t = sum(3 for w in tw if _singular(w) in ws)
        x = sum(1 for w in xw if _singular(w) in ws)
        if (t or x >= 2) and t + x > score:
            best, score = s, t + x
    return best


# ------------------------------------------------------------------ paths inside Knowledge and the vault
def skill_unit(path):
    """(unit, skill name) when a vault path (with /) lies inside a skill: <Category>/Skills/<name>/... gives
    ("<Category>/Skills/<name>", name), and the old layout's Skills/<name>/... ("Skills/<name>", name). None else."""
    parts = str(path or "").replace("\\", "/").split("/")
    if len(parts) >= 4 and parts[1] == SKILLS and parts[0] and parts[2]:
        return "/".join(parts[:3]), parts[2]
    if len(parts) >= 3 and parts[0] == SKILLS and parts[1]:
        return "/".join(parts[:2]), parts[1]
    return None


def is_game_path(path):
    """Whether a vault path is a Roblox game's own notes (Roblox/Games/...): never shared or published."""
    parts = str(path or "").replace("\\", "/").split("/")
    return len(parts) >= 2 and parts[0] == ROBLOX and parts[1] == GAMES


def category_of(path, root):
    """(category, section) of a file inside a Knowledge-shaped folder: its top folder and the folder below it
    ("Skills", or "Games/<Game>" for a game's notes); ("", "") for a file at the top."""
    try:
        rel = os.path.relpath(path, root).replace(os.sep, "/")
    except ValueError:
        return "", ""
    parts = rel.split("/")
    if len(parts) < 2 or parts[0].startswith("."):
        return "", ""
    if len(parts) >= 4 and parts[1] == GAMES:
        return parts[0], GAMES + "/" + parts[2]
    return parts[0], (parts[1] if len(parts) >= 3 else "")


def skill_dirs(root, legacy_flat=True):
    """Every skill folder in a Knowledge-shaped folder: <root>/<Category>/Skills/<name>/ and, with legacy_flat, the
    old flat <root>/<name>/; each holding SKILL.md, sorted, never through a link or a dot-folder."""
    out = []
    try:
        names = sorted(os.listdir(root))
    except OSError:
        return out
    for n in names:
        p = os.path.join(root, n)
        if n.startswith(".") or os.path.islink(p) or not os.path.isdir(p):
            continue
        if os.path.isfile(os.path.join(p, "SKILL.md")):
            if legacy_flat:
                out.append(p)
            continue
        sk = os.path.join(p, SKILLS)
        if n.casefold() == SKILLS.casefold() or os.path.islink(sk) or not os.path.isdir(sk):
            continue
        for m in sorted(os.listdir(sk)):
            d = os.path.join(sk, m)
            if not m.startswith(".") and not os.path.islink(d) and os.path.isfile(os.path.join(d, "SKILL.md")):
                out.append(d)
    return out


def skill_names(root):
    """{casefolded folder name: folder} of every skill in a Knowledge-shaped folder."""
    return {os.path.basename(d).casefold(): d for d in skill_dirs(root)}


def free_skill_dir(root, category, name, sep="-"):
    """<root>/<category>/Skills/<name>, or <name>-2, -3... when that name is taken by a skill in any category."""
    taken = skill_names(root)
    n, k = name, 2
    while n.casefold() in taken or os.path.lexists(os.path.join(root, category, SKILLS, n)):
        n, k = "%s%s%d" % (name, sep, k), k + 1
    return os.path.join(root, category, SKILLS, n)


# ------------------------------------------------------------------ Roblox games' notes
def path_key(project):
    """A project's path as the games file keys it (projects.rs `same`: / and \\ alike, no trailing one, any case)."""
    return str(project or "").replace("/", "\\").rstrip("\\").lower()


def _config_projects():
    data = rbxpaths.read_json(rbxpaths.CONFIG)
    items = data.get("projects") if isinstance(data, dict) else None
    return [p for p in items or () if isinstance(p, dict) and isinstance(p.get("path"), str)]


_MARKERS = ("default.project.json", "wally.toml", "rokit.toml", "aftman.toml")


def _looks_roblox(project):
    """projects.rs looks_roblox: a place file, a Rojo project, Wally/Rokit/Aftman, the app's exported scripts
    (src/.manifest.json), or a .luau file within three folders of src/ (at most 2000 entries looked at)."""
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
    """Whether a project is a Roblox one: the app's word for this chat's project (RBXKIT_ROBLOX), else the kind the
    user set in the project list, else how its folder looks (projects.rs is_game)."""
    if not project:
        return False
    if path_key(os.environ.get("RBXKIT_PROJECT") or "") == path_key(project) and os.environ.get("RBXKIT_ROBLOX"):
        return os.environ.get("RBXKIT_ROBLOX", "1").strip() != "0"
    e = project_entry(project)
    kind = e.get("kind").strip().lower() if e and isinstance(e.get("kind"), str) else ""
    if kind in ("game", "roblox", "plain"):  # projects.rs kind_word
        return kind != "plain"
    return _looks_roblox(project)


def project_name(project):
    e = project_entry(project)
    name = e.get("name") if e and isinstance(e.get("name"), str) and e["name"].strip() else ""
    return name or os.path.basename(os.path.normpath(project))


def _base(project):
    return re.split(r"[\\/]", str(project).rstrip("\\/"))[-1]


def games(root=None):
    data = rbxpaths.read_json(os.path.join(state_dir(root), GAMES_FILE))
    return {k: v for k, v in data.items() if isinstance(k, str) and isinstance(v, str)} if isinstance(data, dict) else {}


def _pick_game_folder(have, k, project, name):
    """(the folder name for this game, whether it was already linked)."""
    if k in have and have[k] and safe_name(have[k]) == unicodedata.normalize("NFC", have[k]):
        return have[k], True  # (as the app linked it: categories.rs makes the same name, without the NFC step)
    taken = {v.casefold() for kk, v in have.items() if kk != k}
    want = safe_name(name or project_name(project)) or "Game"
    folder = want
    if folder.casefold() in taken:
        folder = safe_name("%s (%s)" % (want, _base(project))) or want
    n = 2
    while folder.casefold() in taken:
        folder, n = "%s %d" % (want, n), n + 1
    return folder, False


def game_folder(project, name=None, root=None, save=True):
    """The folder name a Roblox game's notes have under Knowledge/Roblox/Games: the one linked to its path, else its
    name made safe (with the project folder's name added when another game has it), linked from now on. The links are
    read, changed and written back under a lock (the app's own, the same file), and never written over a file that is
    there but cannot be read: the name is still given, only not kept."""
    root = root or knowledge()
    k = path_key(project)
    folder, linked = _pick_game_folder(games(root), k, project, name)
    if linked or not save:
        return folder
    path = os.path.join(state_dir(root), GAMES_FILE)
    os.makedirs(state_dir(root), exist_ok=True)
    try:
        mine = rbxpaths.wait_lock(path + ".lock", 5.0, 30.0, OSError("busy"))
    except OSError:
        return folder
    try:
        data = rbxpaths.read_json(path)
        if data is None and os.path.exists(path):
            return folder       # there but unreadable: its links are not ours to lose
        have = {kk: v for kk, v in data.items() if isinstance(kk, str) and isinstance(v, str)} if isinstance(data, dict) else {}
        if data is not None and not isinstance(data, dict):
            return folder
        folder, linked = _pick_game_folder(have, k, project, name)     # looked at again: another may have linked it
        if not linked:
            have[k] = folder
            rbxpaths.write_json(path, have, indent=1, ensure_ascii=False)
    finally:
        rbxpaths.free_lock(path + ".lock", mine)
    return folder


def game_dir(project, name=None, root=None, save=True):
    root = root or knowledge()
    return os.path.join(root, ROBLOX, GAMES, game_folder(project, name, root, save))


# ------------------------------------------------------------------ what came from the app
def _sha_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def shipped(root=None):
    data = rbxpaths.read_json(os.path.join(state_dir(root), SHIPPED_FILE))
    out = {"version": "", "made": "", "files": {}, "skills": {}}
    if isinstance(data, dict):
        for k in out:
            if isinstance(data.get(k), type(out[k])):
                out[k] = data[k]
    return out


_PROV = {}


def provenance(root=None):
    """(the paths copied from the app, the paths the vault gave): Knowledge paths with /, read again when either record
    changes. A note in neither is the user's own (the yours shelf)."""
    root = root or knowledge()
    sp, bp = os.path.join(state_dir(root), SHIPPED_FILE), os.path.join(state_dir(root), "base.json")
    sig = []
    for p in (sp, bp):
        try:
            st = os.stat(p)
            sig.append((st.st_mtime_ns, st.st_size))
        except OSError:
            sig.append(None)
    hit = _PROV.get(root)
    if hit and hit[0] == sig:
        return hit[1]
    ship = set(shipped(root)["files"])
    base = rbxpaths.read_json(bp)
    vault = set(base.get("files") or {}) if isinstance(base, dict) and isinstance(base.get("files"), dict) else set()
    _PROV[root] = (sig, (ship, vault))
    return ship, vault


def is_yours(path, root=None):
    """Whether a Markdown file in Knowledge is the user's own note: outside Skills/ and Games/, not copied from the app
    and not given by the vault. When the user started their own vault (rbxpaths.vault_mode() == "own"), every note in
    Knowledge is theirs: an empty shipped record must not put their notes under Roblox/ on the vault shelf."""
    root = root or knowledge()
    try:
        rel = os.path.relpath(path, root).replace(os.sep, "/")
    except ValueError:
        return False
    if rel.startswith("../") or skill_unit(rel) or is_game_path(rel) or any(p.startswith(".") for p in rel.split("/")):
        return False
    if rbxpaths.vault_mode() == "own":
        return True
    ship, vault = provenance(root)
    return rel not in ship and rel not in vault
