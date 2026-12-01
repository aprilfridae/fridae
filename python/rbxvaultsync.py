"""The shared Fridae vault: what was downloaded from it, as the base record remembers it, and applying an update
without overriding the user (replace what is untouched, combine what both changed, otherwise keep the user's file and
open a clash that waits for their choice). A skill is decided as one folder, any other file on its own."""
import contextlib
import copy
import difflib
import hashlib
import json
import os
import re
import shutil
import time
import unicodedata
import uuid

import rbxmerge
import rbxpaths

BASE_NAME = "base.json"
SKILLS = "Skills"
# the code's own data under Roblox/: it stays in the app and never travels (vault_sync::CODE_DATA)
CODE_DATA = ("Roblox/_tools/", "Roblox/_data/")
# a Roblox game's own lessons and House rules: never shared, published or downloaded (vault_sync::GAMES)
GAMES = "Roblox/Games/"
SHARED_UNITS = "shared.json"  # rbxshare's record of what went out, keyed by unit (rewritten by relayout)
BAD = "This vault update looked wrong, so nothing was changed."
NOT_WAITING = "That choice is not waiting any more."
SHOW_MAX = 300  # the most lines of each side a clash card shows
SAVE_EVERY = 50  # the base record is saved after this many files outside Skills/ (and after each skill folder)
# at most 20,000 files, 8 MiB each, 256 MiB in all (vault_sync's limits: the guides are 1,352 files and 21 MB)
MAX_FILES, MAX_FILE, MAX_TOTAL = 20_000, 8 << 20, 256 << 20


def state_dir():
    """The one place the vault's base record and moved-aside files live."""
    return os.path.join(rbxpaths.KNOWLEDGE_DIR, ".fridae-vault")


def base_path():
    return os.path.join(state_dir(), BASE_NAME)


def read_base():
    """The base record (<Knowledge>/.fridae-vault/base.json), every field filled: a missing or broken file, or a
    field of the wrong type, gives that field's empty value."""
    base = {"format": 1, "release": "", "files": {}, "deleted": [], "declined": [], "renamed": {}, "waiting": {},
            "patch": {}, "clashes": {}}
    data = rbxpaths.read_json(base_path())
    if not isinstance(data, dict):
        return base
    for key, empty in base.items():
        val = data.get(key)
        if key == "format":
            if isinstance(val, int) and not isinstance(val, bool):
                base[key] = val
        elif key == "release":
            if isinstance(val, str):
                base[key] = val
        elif isinstance(val, type(empty)):
            base[key] = val
    return base


_DEVICES = ("con", "prn", "aux", "nul", "conin$", "conout$")
_DEVICE_DIGITS = "0123456789¹²³"
_NOT_IN_NAMES = '<>:"|?*\\'


def _seg_ok(seg):
    """vault_sync::seg_ok: whether one part of a path may be a file's or folder's name on every system. Not empty, not
    dot-started, at most 255 bytes, and nothing Windows would read as a drive, a stream or a device, or would change:
    no ':' or '<>"|?*\\', no control character, no trailing dot or space and no leading space, and none of CON PRN AUX
    NUL CONIN$ CONOUT$ COM0-9 LPT0-9 (also with the superscript 1, 2, 3), in any case, with or without an extension."""
    if not seg or seg.startswith(".") or len(seg.encode("utf-8", "surrogatepass")) > 255:
        return False
    if any(c in _NOT_IN_NAMES or unicodedata.category(c) == "Cc" for c in seg):
        return False
    if seg.endswith((".", " ")) or seg.startswith(" "):
        return False
    stem = seg.split(".")[0].rstrip(" ").lower()  # lower(), as Rust's to_lowercase, so both sides agree
    if stem in _DEVICES:
        return False
    return not (len(stem) == 4 and stem[:3] in ("com", "lpt") and stem[3] in _DEVICE_DIGITS)


def check_path(p):
    """True when p travels with the vault: a file in a category folder of Knowledge (<Category>/[<Section>/]<file>),
    never a top-level file (House rules.md), a dot-folder, the code's data (CODE_DATA) or a Roblox game's own notes
    (Roblox/Games/...). Under a category's Skills/, only inside a skill's folder (<Category>/Skills/<skill>/<file>);
    the old layout's Skills/<skill>/<file> at the top is still read. No leading slash, and every segment a safe name
    (_seg_ok). The folder names are compared in any case (a Mac or Windows disk would put "roblox/games" in
    Roblox/Games). The same rule as vault_sync::check_path."""
    if not isinstance(p, str) or p.startswith("/"):
        return False
    parts = p.split("/")
    if len(parts) < 2 or not all(_seg_ok(seg) for seg in parts):
        return False
    low = p.lower()  # lower(), as Rust's to_lowercase, so both sides agree
    if any(low.startswith(c.lower()) for c in CODE_DATA):
        return False
    top, second = parts[0].lower(), parts[1].lower()
    if [top, second] == GAMES.lower().split("/")[:2]:
        return False
    if top == "skills":  # the old layout: Skills/<skill>/<file>
        return parts[0] == SKILLS and second != "skills" and len(parts) >= 3
    if second == "skills":  # skills live in folders: <Category>/Skills/<skill>/<file>
        return parts[1] == SKILLS and len(parts) >= 4
    return True


def _skill_of(p):
    """(unit, skill name) when a vault path lies inside a skill: <Category>/Skills/<name>/... gives
    ("<Category>/Skills/<name>", name), the old layout's Skills/<name>/... ("Skills/<name>", name); None else
    (vault_sync::skill_of)."""
    parts = p.split("/") if isinstance(p, str) else []
    if len(parts) >= 3 and parts[0] == SKILLS:
        return SKILLS + "/" + parts[1], parts[1]
    if len(parts) >= 4 and parts[1] == SKILLS:
        return "/".join(parts[:3]), parts[2]
    return None


def is_skill_unit(u):
    """Whether u is a skill's unit (<Category>/Skills/<name>, or the old Skills/<name>) whose files travel."""
    s = _skill_of(u + "/SKILL.md") if isinstance(u, str) else None
    return bool(s) and s[0] == u and check_path(u + "/SKILL.md")


def unit_of(p):
    """What a clash is decided for: a skill whole ("<Category>/Skills/<name>", or the old "Skills/<name>"), anything
    else per file (vault_sync::unit_of)."""
    s = _skill_of(p)
    return s[0] if s else p


def _sha(data):
    return hashlib.sha256(data).hexdigest()


def _read(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError:
        return None


def _read_existing(path):
    """The bytes of a target that may be there: None when nothing is, OSError when something is but is not a
    readable regular file (never mistaken for missing)."""
    if not os.path.lexists(path):
        return None
    if os.path.islink(path) or not os.path.isfile(path):
        raise OSError("not an ordinary file")
    with open(path, "rb") as f:
        return f.read()


def _inside(path, root):
    root = os.path.realpath(root)
    real = os.path.realpath(path)
    return real == root or real.startswith(root + os.sep)


def _target_ok(path, root):
    """The file itself is no symlink and its folder really lies inside root."""
    return not os.path.islink(path) and _inside(os.path.dirname(path), root)


def _write(path, data):
    """Write through a temporary file and rename it into place (rbxpaths.replace waits out a short Windows "Access is
    denied"). When the rename fails, the temporary file is removed and the error raised."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = os.path.join(os.path.dirname(path), ".%s.tmp" % uuid.uuid4().hex[:8])
    try:
        with open(tmp, "wb") as f:
            f.write(data)
        rbxpaths.replace(tmp, path)
    except OSError:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


def _save_base(base):
    os.makedirs(state_dir(), exist_ok=True)
    tmp = base_path() + ".%s.tmp" % uuid.uuid4().hex[:8]
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(json.dumps(base, ensure_ascii=False, indent=1) + "\n")
    rbxpaths.replace(tmp, base_path())


def _merge(local, base, new):
    """The clean three-way merge of three byte strings (rbxmerge.merge3, no git), or None (a clash, binary, too big,
    no base)."""
    if base is None or local is None:
        return None
    return rbxmerge.merge3(local, base, new)


@contextlib.contextmanager
def _at(root):
    """Work on another Knowledge folder for a while (relayout and vault_skill_dirs take a root)."""
    if not root or os.path.normcase(os.path.abspath(root)) == os.path.normcase(os.path.abspath(rbxpaths.KNOWLEDGE_DIR)):
        yield
        return
    was = rbxpaths.KNOWLEDGE_DIR
    rbxpaths.KNOWLEDGE_DIR = root
    try:
        yield
    finally:
        rbxpaths.KNOWLEDGE_DIR = was


def _real_dir(d):
    return os.path.isdir(d) and not os.path.islink(d)


def _find_home(local):
    """The category folder of Knowledge that holds a skill folder named local (<Category>/Skills/<local>, a real
    folder; the first in name order), or None. The old layout's Knowledge/Skills is no category."""
    know = rbxpaths.KNOWLEDGE_DIR
    try:
        names = sorted(os.listdir(know))
    except OSError:
        return None
    for n in names:
        if n.startswith(".") or n == SKILLS or not _seg_ok(n):
            continue
        cat, sk = os.path.join(know, n), os.path.join(know, n, SKILLS)
        if _real_dir(cat) and _real_dir(sk) and _real_dir(os.path.join(sk, local)):
            return n
    return None


def _skill_home(cat, local):
    """The category a vault skill sits in on this machine: the folders are the truth, so a skill moved to another
    category in Finder is found there; its upstream category while it is nowhere (vault_sync::skill_home)."""
    if os.path.lexists(os.path.join(rbxpaths.KNOWLEDGE_DIR, cat, SKILLS, local)):
        return cat
    return _find_home(local) or cat


def vault_skill_dirs(root=None):
    """The skill folders in Knowledge that came from the vault: the old layout's Knowledge/Skills/<name>/ (all of it is
    the vault's), and the folder of every skill the base record holds a file of, where it sits on this machine (its
    local name, its category folder). Sorted."""
    import rbxskills
    with _at(root):
        know = rbxpaths.KNOWLEDGE_DIR
        out = set()
        old = os.path.join(know, SKILLS)
        if _real_dir(old):
            out.update(d for d in rbxskills._skill_dirs(old) if not os.path.basename(d).startswith("."))
        base = read_base()
        for unit in sorted({s[0] for s in map(_skill_of, base["files"]) if s}):
            local = _unit_local(unit, base["renamed"])
            d = os.path.join(know, *local.split("/"))
            if check_path(local + "/SKILL.md") and _real_dir(d) and os.path.isfile(os.path.join(d, "SKILL.md")):
                out.add(d)
        return sorted(out)


def _skill(path):
    """The skill a path belongs to, or "" for anything outside a skill (declined and renamed name only skills)."""
    s = _skill_of(path)
    return s[1] if s else ""


def _local_path(path, renamed, home=True):
    """A vault path as this machine keeps it: a skill the user renamed lives in its new folder, and a skill sits in the
    category folder it is in (_skill_home; home=False: its upstream category). Any other path is kept as it is."""
    s = _skill_of(path)
    if not s:
        return path
    unit, name = s
    local = renamed.get(name, name) if isinstance(renamed, dict) else name
    if not isinstance(local, str):
        local = name
    rest = path[len(unit) + 1:]
    if unit.startswith(SKILLS + "/"):
        return "%s/%s/%s" % (SKILLS, local, rest)
    cat = unit.split("/")[0]
    if home:
        cat = _skill_home(cat, local)
    return "%s/%s/%s/%s" % (cat, SKILLS, local, rest)


def _top(p):
    """The real folder a vault path lands under: <Knowledge>/<its first part>."""
    return os.path.join(rbxpaths.KNOWLEDGE_DIR, p.split("/")[0])


def _no_symlinks(tops=(SKILLS,)):
    """Knowledge/<top> for each top folder, its Skills folder, and Knowledge/.fridae-vault are real folders (when they
    exist)."""
    for d in [os.path.join(rbxpaths.KNOWLEDGE_DIR, t) for t in tops] + \
             [os.path.join(rbxpaths.KNOWLEDGE_DIR, t, SKILLS) for t in tops if t != SKILLS] + [state_dir()]:
        if os.path.islink(d):  # Knowledge itself may be a link; what is below it may not
            raise ValueError(BAD)


def _validate(staged, manifest, renamed, src=None):
    """Everything that can be checked before the first write; raises ValueError(BAD). src: {manifest path: where it is
    staged} for paths that were moved to their category (_normalise); the others are staged at their own path."""
    smap = src or {}

    def src_of(p):
        return smap.get(p, p)
    try:
        if not isinstance(manifest, dict) or manifest.get("format") != 1:
            raise ValueError
        rel = manifest.get("release")
        if not isinstance(rel, str) or not rel or "/" in rel or "\\" in rel or "\0" in rel or rel.startswith("."):
            raise ValueError
        files = manifest.get("files")
        if not isinstance(files, list) or not files or len(files) > MAX_FILES:
            raise ValueError
        total = 0
        for f in files:  # the limits, from the manifest alone, before any staged file is read
            size = f.get("size") if isinstance(f, dict) else None
            if isinstance(size, bool) or not isinstance(size, int) or size < 0 or size > MAX_FILE:
                raise ValueError
            total += size
        if total > MAX_TOTAL:
            raise ValueError
        if not all(isinstance(f, dict) and check_path(f.get("path")) and check_path(src_of(f["path"]))
                   for f in files):
            raise ValueError
        names = {}  # each skill's name (any case) is one skill's: declined and renamed name skills
        for s in filter(None, (_skill_of(f["path"]) for f in files)):
            if names.setdefault(unicodedata.normalize("NFC", s[1]).casefold(), s[0]) != s[0]:
                raise ValueError
        locals_ = {f["path"]: _local_path(f["path"], renamed) for f in files}
        _no_symlinks(sorted({p.split("/")[0] for p in list(locals_) + list(locals_.values())}))
        seen, ups = set(), set()
        root = os.path.realpath(staged)
        for f in files:
            p, h, size = f.get("path"), f.get("sha256"), f.get("size")
            if not isinstance(h, str):
                raise ValueError
            lp = locals_[p]
            up = unicodedata.normalize("NFC", p).casefold()
            if up in ups:
                raise ValueError
            ups.add(up)
            key = unicodedata.normalize("NFC", lp).casefold()
            if not check_path(lp) or key in seen:
                raise ValueError
            seen.add(key)
            src = os.path.join(staged, *src_of(p).split("/"))
            if os.path.islink(src) or not _inside(os.path.dirname(src), root):
                raise ValueError
            data = _read(src)
            if data is None or _sha(data) != h or len(data) != size:
                raise ValueError
            if not _target_ok(os.path.join(rbxpaths.KNOWLEDGE_DIR, *lp.split("/")), _top(lp)):
                raise ValueError
    except (ValueError, TypeError, OSError):
        raise ValueError(BAD)


def apply(staged, manifest):
    """Apply a fetched vault release (files under staged/<path>, verified against the manifest) to <Knowledge>, never
    over what the user changed: a skill folder as one unit, any other file on its own. Returns the lists in the
    result; `clashes` holds the units waiting for the user's choice after this run."""
    import rbxskills
    base = read_base()
    _validate(staged, manifest, base["renamed"])
    with rbxskills._locked(state_dir()):
        _relayout(read_base())  # an old Knowledge/Skills first, so its skills are where this release expects them
        base = read_base()
        man, src = _normalise(staged, manifest, base)
        _validate(staged, man, base["renamed"], src)
        return _apply(staged, man, base, src)


def _description(path):
    """The description in a SKILL.md's front matter ("" when it cannot be read)."""
    import rbxskills
    try:
        d = rbxskills.front(rbxskills._read(path))[0].get("description")
    except (OSError, ValueError):
        return ""
    return d if isinstance(d, str) else ""


def _old_home(name, base, staged):
    """The category an old-layout release's skill Skills/<name> goes to: the one the base record already keeps it in;
    None (it stays in the old layout) while the base record still has it at Skills/<name> (relayout could not move
    it); else the folder the user already has a skill of that name in (folders are the truth); else the chooser's
    pick for its name and the description in its staged SKILL.md."""
    import rbxcategories
    units = {s[0] for s in map(_skill_of, list(base["files"]) + list(base["clashes"])) if s and s[1] == name}
    cats = sorted(u.split("/")[0] for u in units if not u.startswith(SKILLS + "/"))
    if cats:
        return cats[0]
    if SKILLS + "/" + name in units:
        return None
    local = base["renamed"].get(name, name)
    home = _find_home(local) if isinstance(local, str) and _seg_ok(local) else None
    if home:
        return home
    cat = rbxcategories.choose(name, _description(os.path.join(staged, SKILLS, name, "SKILL.md")))
    return cat if _seg_ok(cat) else rbxcategories.OTHER


def _normalise(staged, manifest, base):
    """(manifest, src): an old-layout release (Skills/<name>/... at the top) with each skill moved to its category
    (<Category>/Skills/<name>/..., _old_home), and src mapping each moved path to where it is staged. A release in
    the new layout comes back as it is."""
    files = manifest.get("files") if isinstance(manifest, dict) else None
    if not isinstance(files, list):
        return manifest, {}
    homes, out, src = {}, [], {}
    for f in files:
        p = f.get("path") if isinstance(f, dict) else None
        s = _skill_of(p) if isinstance(p, str) and check_path(p) else None
        if s and s[0].startswith(SKILLS + "/"):
            if s[1] not in homes:
                homes[s[1]] = _old_home(s[1], base, staged)
            if homes[s[1]]:
                key = "%s/%s" % (homes[s[1]], p)
                src[key] = p
                f = dict(f, path=key)
        out.append(f)
    return (dict(manifest, files=out), src) if src else (manifest, {})


def clash_dir():
    """Where the vault's copy of each unit waiting for the user's choice is kept (clash/<upstream path>)."""
    return os.path.join(state_dir(), "clash")


def replaced_dir():
    """Where the user's files go when they choose Keep the vault's (replaced/<time>/<local path>; never deleted)."""
    return os.path.join(state_dir(), "replaced")


def _copy_of(p):
    """The vault's waiting copy of p (a file, or a skill unit's folder) under clash/."""
    path = os.path.join(clash_dir(), *p.split("/"))
    if not _target_ok(path, clash_dir()):
        raise OSError("outside the vault record")
    return path


def _prune(d, root):
    """Remove d and its parents while they are empty and inside root (never root itself)."""
    top = os.path.realpath(root)
    while os.path.realpath(d).startswith(top + os.sep):
        try:
            os.rmdir(d)  # only an empty folder goes
        except OSError:
            break
        d = os.path.dirname(d)


def _remove_copy(unit):
    """The vault's waiting copy of a unit removed, and the folders it leaves empty."""
    path = _copy_of(unit)
    if os.path.isdir(path) and not os.path.islink(path):
        shutil.rmtree(path)
    elif os.path.lexists(path):
        os.remove(path)
    _prune(os.path.dirname(path), clash_dir())


def incoming_dir():
    """Where a new vault skill waits while the user decides about it."""
    return os.path.join(state_dir(), "incoming")


def _base_copy(p):
    return os.path.join(state_dir(), "base", *p.split("/"))


def _record_base(base, p, data, upstream=None):
    """Remember what upstream's file p is: its copy under .fridae-vault/base (data: the bytes as written locally, which
    for a renamed skill's SKILL.md are the upstream bytes with the local name) and upstream's own hash in the base
    record (upstream: those bytes, when they differ from data)."""
    copy = _base_copy(p)
    if not _target_ok(copy, state_dir()):
        raise OSError("outside the vault record")
    _write(copy, data)
    base["files"][p] = _sha(data if upstream is None else upstream)


def _forget_base(base, p):
    base["files"].pop(p, None)
    copy = _base_copy(p)
    try:
        if _target_ok(copy, state_dir()):
            os.remove(copy)
    except OSError:
        pass


def _cmp_hash(base, p):
    """The hash local files are compared with: that of the base copy (what was written locally), which is not
    upstream's hash for a renamed skill's SKILL.md."""
    data = _read(_base_copy(p))
    return _sha(data) if data is not None else base["files"].get(p)


def rename_front(data, local):
    """A renamed skill's upstream SKILL.md bytes with the front matter name set to its local name."""
    import rbxskills
    text = data.decode("utf-8", "surrogateescape")
    return rbxskills.front_with(text, {"name": local}).encode("utf-8", "surrogateescape")


def newcomer(name, staged_dir, ctx=None, category=None):
    """A skill new to this computer: see rbxvaultnew.newcomer. (Here so apply and its callers have one place.)"""
    import rbxvaultnew
    return rbxvaultnew.newcomer(name, staged_dir, ctx, category=category)


def decide_vault(dec, choice, merged_text):
    """Settle a decision about a vault skill: see rbxvaultnew.decide_vault."""
    import rbxvaultnew
    return rbxvaultnew.decide_vault(dec, choice, merged_text)


def _plan(p, local, old, base_bytes, new):
    """What to do with one vault file: (action, merged bytes or None). local: the user's bytes (None: no file);
    old: the hash it is compared with when the base record knows p (else None); base_bytes: the base copy; new: the
    vault's bytes as they would be written. Actions: add, record, write, keep, deleted, merge (with the merged bytes)
    and clash. Pictures and models are never combined."""
    import rbxmerge
    nh = _sha(new)
    if old is not None:
        if local is None:
            return "deleted", None
        if _sha(local) == nh:
            return "record", None
        if _sha(local) == old:
            return "write", None
        if nh == old:
            return "keep", None  # the user's edit stands, upstream did not change
        if rbxmerge.is_binary(p, local) or rbxmerge.is_binary(p, new):
            return "clash", None
        merged = _merge(local, base_bytes, new)
        return ("merge", merged) if merged is not None else ("clash", None)
    if local is None:
        return "add", None
    if _sha(local) == nh:
        return "record", None
    return "clash", None


def _now():
    return time.strftime("%Y-%m-%dT%H:%M:%S")


def _moves(base, new, units):
    """{base record path: manifest path} for what only changed path upstream, so its record follows it instead of a
    delete and an add: a skill the vault now keeps in another category (the same name, nothing recorded at the new
    place, its old place gone from the release), and a note republished at another path with the same bytes (one
    record and one new path with that hash, nothing at the new path on this machine)."""
    moves = {}
    known = {}
    for b in base["files"]:
        s = _skill_of(b)
        if s:
            known.setdefault(s[1], set()).add(s[0])
    for unit in units:
        s = _skill_of(unit + "/x")
        if not s or s[0] != unit or unit in known.get(s[1], {unit}):
            continue
        olds = [u for u in known.get(s[1], ()) if u not in units and not u.startswith(SKILLS + "/")]
        if len(olds) == 1:
            for b in base["files"]:
                if b.startswith(olds[0] + "/") and unit + b[len(olds[0]):] not in base["files"]:
                    moves[b] = unit + b[len(olds[0]):]
    gone, fresh = {}, {}
    for b, h in base["files"].items():
        if b not in new and not _skill_of(b) and isinstance(h, str):
            gone.setdefault(h, []).append(b)
    for p, f in new.items():
        if p not in base["files"] and not _skill_of(p):
            fresh.setdefault(f.get("sha256"), []).append(p)
    for h, ps in fresh.items():
        bs = gone.get(h, [])
        if len(ps) == 1 and len(bs) == 1 and not os.path.lexists(os.path.join(rbxpaths.KNOWLEDGE_DIR, *ps[0].split("/"))):
            moves[bs[0]] = ps[0]
    return moves


def _apply(staged, manifest, base, src=None):
    import rbxmerge
    import rbxskills
    import rbxvaultnew
    src = src or {}
    release = manifest["release"]
    res = {"release": release, "added": [], "updated": [], "merged": [], "removed": [], "skipped_deleted": [],
           "declined": [], "incoming": [], "settled": [], "clashes": [], "errors": []}
    renamed, declined, clashes = base["renamed"], set(base["declined"]), base["clashes"]
    new = {f["path"]: f for f in manifest["files"]}
    units = {}  # each unit's manifest paths, in order: a skill's folder, or one other file
    for p in sorted(new):
        units.setdefault(unit_of(p), []).append(p)

    def staged_path(p):
        return os.path.join(staged, *src.get(p, p).split("/"))

    def failed_on(p, e):
        res["errors"].append("%s: %s" % (p, e))

    def target_of(p):
        local = _local_path(p, renamed)
        target = os.path.join(rbxpaths.KNOWLEDGE_DIR, *local.split("/"))
        if not _target_ok(target, _top(local)):
            raise OSError("outside the Knowledge folder")
        return target

    def set_aside(src_path, rel):
        """Move src_path to removed/<release>/<rel> (a name already there gets a suffix)."""
        dest = os.path.join(state_dir(), "removed", release, *rel.split("/"))
        if not _target_ok(dest, state_dir()):
            raise OSError("outside the vault record")
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        if os.path.lexists(dest):
            dest += "." + uuid.uuid4().hex[:6]
        shutil.move(src_path, dest)

    def drop(p):
        """Upstream no longer has p: the user's file is set aside only if they never changed it."""
        try:
            if not check_path(p):
                _forget_base(base, p)
                return
            target = target_of(p)
            local = _read_existing(target)
            if local is not None and _sha(local) == _cmp_hash(base, p):
                set_aside(target, _local_path(p, renamed))
                res["removed"].append(p)
            _forget_base(base, p)
        except OSError as e:
            failed_on(p, e)

    copy_of, remove_copy = _copy_of, _remove_copy

    def open_clash(unit, kind, paths):
        """The unit waits for the user's choice: the vault's copy of it under clash/, its entry in the record. The
        user's files and the unit's base record are left as they are."""
        remove_copy(unit)
        for q in paths:
            _write(copy_of(q), _read(staged_path(q)))
        made = clashes[unit].get("made") if isinstance(clashes.get(unit), dict) else None
        clashes[unit] = {"release": release, "kind": kind, "paths": list(paths), "made": made or _now()}

    def close_clash(unit):
        if unit in clashes:
            remove_copy(unit)
            del clashes[unit]

    def staged_bytes(p, name):
        """(the bytes as written locally, upstream's bytes): a renamed skill's SKILL.md carries its local name."""
        data = _read(staged_path(p))
        if name in renamed and p == unit_of(p) + "/SKILL.md":  # compared and merged as written locally
            return rename_front(data, renamed[name]), data
        return data, data

    def plan(p, name=""):
        data, up = staged_bytes(p, name)
        target = target_of(p)
        local = _read_existing(target)
        old = _cmp_hash(base, p) if p in base["files"] else None
        action, merged = _plan(p, local, old, _read(_base_copy(p)) if old is not None else None, data)
        return {"p": p, "action": action, "merged": merged, "data": data, "up": up, "target": target,
                "local": local}

    def carry(pl):
        p, action, data, target = pl["p"], pl["action"], pl["data"], pl["target"]
        up = pl["up"] if pl["up"] != data else None
        if action == "deleted":
            base["deleted"].append(p)
            _forget_base(base, p)
            res["skipped_deleted"].append(p)
        elif action in ("add", "write", "merge"):
            _write(target, pl["merged"] if action == "merge" else data)
            _record_base(base, p, data, up)
            res[{"add": "added", "write": "updated", "merge": "merged"}[action]].append(p)
        elif action == "record":
            _record_base(base, p, data, up)
        # keep: the user's edit stands, upstream did not change

    # a Keep the vault's cut off part way is finished first, from its waiting copy (_settle), so its file is never
    # missing below and read as the user deleting it; one that cannot be finished stays waiting (skipped below)
    for unit in sorted(u for u, c in clashes.items() if isinstance(c, dict) and "keeping" in c):
        try:
            _settle(base, unit, "vault")
        except (OSError, LookupError, ValueError) as e:
            failed_on(unit, e)
    # what only changed path upstream keeps its record (a note's file moves with it), before anything is dropped
    moves = _moves(base, new, units)
    if moves:
        done = []       # (where it was, where it went): put back should a later move or the saving fail
        before = copy.deepcopy(base)    # the record as it was: carried below, and put back with the files should that fail
        try:
            for old, p in sorted(moves.items()):
                if _skill_of(old):
                    continue
                was, to = target_of(old), target_of(p)
                if os.path.isfile(was) and not os.path.islink(was) and not os.path.lexists(to):
                    os.makedirs(os.path.dirname(to), exist_ok=True)
                    os.rename(was, to)
                    done.append((was, to))
                    _prune(os.path.dirname(was), _top(_local_path(old, renamed)))
            _carry(base, moves, [])
            _carry_shared(moves, [])
            _save_base(base)
        except OSError as e:
            for was, to in reversed(done):      # a move that is not recorded would later read as the user deleting the file
                try:
                    os.makedirs(os.path.dirname(was), exist_ok=True)
                    os.rename(to, was)
                except OSError:
                    pass
            base.clear()
            base.update(before)
            failed_on(", ".join(sorted(moves)), e)
        renamed, clashes = base["renamed"], base["clashes"]     # carrying (or putting back) made new ones
    # what upstream dropped goes first, so a skill it renamed is not compared with its old self below; a dropped file
    # of a skill the vault still has goes with that skill, so a skill that clashes is left whole
    for p in sorted(b for b in base["files"] if unit_of(b) not in units and _skill(b) not in declined):
        drop(p)
    for unit in sorted(u for u in clashes if u not in units):  # a waiting unit the vault no longer has
        try:
            path = copy_of(unit)
            if os.path.lexists(path):
                set_aside(path, unit)
            remove_copy(unit)
            del clashes[unit]
        except OSError as e:
            failed_on(unit, e)

    ctx = rbxvaultnew.Ctx(release)  # the library is read once, when the first newcomer needs it
    own, failed = [], set()  # names whose own earlier share comes back (the user's copy is set aside once installed)

    def install(name, unit, first):
        """Whether the vault's skill `name` (its unit, <Category>/Skills/<name>) goes into Knowledge: known, or this
        very skill already there (its SKILL.md the same, in any category: the folders are the truth), or a newcomer
        the library agrees to (rbxvaultnew). The user's own earlier share in that folder is set aside first, so the
        vault's copy takes its place whole; any other skill of the user's with that name keeps it, and the vault's
        joins beside it as <name>-community."""
        s = _skill_of(src.get(first, first))
        staged_dir = os.path.join(staged, *s[0].split("/"))
        if name in base["waiting"]:  # its decision is still open: the newer copy replaces the waiting one
            try:
                kept = rbxvaultnew._renew(name, staged_dir)
            except (OSError, rbxpaths.KitError) as e:
                failed_on(first, e)
                return False
            if kept:
                base["waiting"][name] = release
                res["incoming"].append(name)
                return False
            del base["waiting"][name]  # nobody waits for it any more: it meets the library afresh
        if any(_skill(b) == name for b in base["files"]):
            return True
        folder = os.path.join(rbxpaths.KNOWLEDGE_DIR, *_unit_local(unit, renamed).split("/"))
        theirs = False  # a skill folder of that name is the user's: the vault's joins beside it, under another name
        if os.path.lexists(folder):
            here = _read(os.path.join(folder, "SKILL.md"))
            if here is not None and here == _read(os.path.join(staged_dir, "SKILL.md")):
                return True  # this very skill, written by a pull cut off before its record was saved: only recorded
            try:
                mine = ctx.own(name)
            except (OSError, ValueError, rbxpaths.KitError):
                mine = None
            if not (mine and os.path.realpath(mine) == os.path.realpath(folder)):
                theirs = True
        if not theirs and os.path.lexists(folder):
            try:
                with rbxskills._locked(rbxskills.user_dir()):  # the vault's lock is held: vault first, then library
                    rbxskills._aside(mine, os.path.basename(mine))
            except (OSError, ValueError, rbxpaths.KitError) as e:
                failed_on(first, e)
                return False
            res["settled"].append(name)
            ctx.installed.append(os.path.join(rbxpaths.KNOWLEDGE_DIR, *_unit_local(unit, renamed).split("/")))
            return True
        try:
            answer = newcomer(name, staged_dir, ctx=ctx, category=unit.split("/")[0])
        except (OSError, rbxpaths.KitError) as e:
            failed_on(first, e)
            return False
        what, _, arg = answer.partition(":")
        if theirs and what in ("install", "settled"):
            # the user's own skill keeps its folder and its name; the vault's joins as <name>-community (or the next
            # free name), as Keep both does, so neither is ever written over the other
            import rbxcategories
            taken = set(rbxcategories.skill_names(rbxpaths.KNOWLEDGE_DIR)) | {n.casefold() for n in renamed.values()
                                                                             if isinstance(n, str)}
            local, i = name + "-community", 1
            while local.casefold() in taken:
                i += 1
                local = "%s-community-%d" % (name, i)
            renamed[name] = local
            folder = os.path.join(rbxpaths.KNOWLEDGE_DIR, *_unit_local(unit, renamed).split("/"))
            what = "install"
        if what in ("install", "settled"):
            ctx.installed.append(folder)
        if what == "settled":
            own.append(name)
        elif what == "declined":
            res["declined"].append(name)
            if arg == "app":  # never installed, whatever a later release brings
                base["declined"].append(name)
                declined.add(name)
        elif what == "incoming":
            base["waiting"][name] = release
            res["incoming"].append(name)
        return what in ("install", "settled")

    def skill_unit(name, unit, paths):
        """A skill folder as one unit: planned whole, and written only when none of its files clashes."""
        if name in declined:
            if name not in res["declined"]:
                res["declined"].append(name)
            return
        live = []
        for p in paths:
            if p in base["deleted"]:
                res["skipped_deleted"].append(p)
            else:
                live.append(p)
        if not live or not install(name, unit, live[0]):
            return
        plans = []
        for p in live:
            try:
                plans.append(plan(p, name))
            except OSError as e:
                failed.add(name)
                failed_on(p, e)
        if any(pl["action"] == "clash" for pl in plans):
            try:
                open_clash(unit, "skill", paths)
            except OSError as e:
                failed.add(name)
                failed_on(unit, e)
            return
        for pl in plans:
            try:
                carry(pl)
            except OSError as e:
                failed.add(name)
                failed_on(pl["p"], e)
        for p in sorted(b for b in base["files"] if _skill(b) == name and b not in new):
            drop(p)
        try:
            close_clash(unit)
        except OSError as e:
            failed_on(unit, e)

    def file_unit(p):
        """Any file outside a skill is its own unit."""
        if p in base["deleted"]:
            res["skipped_deleted"].append(p)
            return
        try:
            pl = plan(p)
            if pl["action"] == "clash":
                binary = rbxmerge.is_binary(p, pl["data"]) or (pl["local"] is not None and
                                                               rbxmerge.is_binary(p, pl["local"]))
                open_clash(p, "binary" if binary else "file", [p])
            else:
                carry(pl)
                close_clash(p)
        except OSError as e:
            failed_on(p, e)

    others = 0
    for unit, paths in units.items():
        if isinstance(clashes.get(unit), dict) and "keeping" in clashes[unit]:
            continue  # a Keep the vault's that could not be finished: it stays waiting, never read as a deletion
        name = _skill(paths[0])
        if name:
            skill_unit(name, unit, paths)
            _save_base(base)  # the skill folder is done
        else:
            file_unit(unit)
            others += 1
            if others % SAVE_EVERY == 0:
                _save_base(base)
    for name in own:  # installed whole: only now is the user's own earlier share set aside
        if name in failed:
            continue
        try:
            with rbxskills._locked(rbxskills.user_dir()):  # the vault's lock is held: always vault first, then library
                d = rbxvaultnew._own_copy(name)
                if d:
                    rbxskills._aside(d, os.path.basename(d))
            res["settled"].append(name)
        except (OSError, ValueError, rbxpaths.KitError) as e:
            res["errors"].append("%s: %s" % (name, e))

    base["release"] = release
    res["clashes"] = sorted(clashes)
    _save_base(base)
    return res


# ---- moving to the category layout: the base record follows a file that only changed path
def _move_state(src, dst, undo):
    """Move one of the vault's own files or folders (under .fridae-vault) from src to dst when src is there and dst is
    not, noting it in undo."""
    if not os.path.lexists(src) or os.path.lexists(dst):
        return
    if not (_target_ok(src, state_dir()) and _target_ok(dst, state_dir())):
        raise OSError("outside the vault record")
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    os.rename(src, dst)
    undo.append((dst, src))
    _prune(os.path.dirname(src), state_dir())


def _carry(base, moves, undo):
    """Rewrite every record keyed by path for moves ({old path: new path}): the base record's files (and their base
    copies), the deleted list, the clashes (their units, paths, waiting copies and a cut-off Keep the vault's folder).
    Returns how many files' records were carried."""
    n = 0
    files = base["files"]
    for old, new in sorted(moves.items()):
        if old in files and new not in files:
            files[new] = files.pop(old)
            _move_state(_base_copy(old), _base_copy(new), undo)
            n += 1
    deleted = []
    for p in base["deleted"]:
        q = moves.get(p, p) if isinstance(p, str) else p
        if q not in deleted:
            deleted.append(q)
    base["deleted"] = deleted
    renamed, out = base["renamed"], {}
    for unit, c in base["clashes"].items():
        paths = c.get("paths") if isinstance(c, dict) else None
        if not isinstance(paths, list) or not any(isinstance(p, str) and p in moves for p in paths):
            out[unit] = c
            continue
        now = [moves.get(p, p) for p in paths]
        new_unit = moves.get(unit) or (unit_of(now[0]) if all(isinstance(p, str) for p in now) else unit)
        if any(unit_of(p) != new_unit for p in now) or new_unit in out or new_unit in base["clashes"] and new_unit != unit:
            out[unit] = c
            continue
        for old, new in zip(paths, now):
            if old != new:
                _move_state(os.path.join(clash_dir(), *old.split("/")), os.path.join(clash_dir(), *new.split("/")), undo)
        keeping = c.get("keeping")
        if isinstance(keeping, str) and _KEEPING_NAME.match(keeping):
            root = os.path.join(replaced_dir(), keeping)
            for old, new in zip(paths, now):
                lo, ln = _local_path(old, renamed, home=False), _local_path(new, renamed, home=False)
                if lo != ln:
                    _move_state(os.path.join(root, *lo.split("/")), os.path.join(root, *ln.split("/")), undo)
        out[new_unit] = dict(c, paths=now)
    base["clashes"] = out
    return n


def _carry_shared(moves, undo_files):
    """The units rbxshare noted as sent (shared.json) follow their files' moves. undo_files collects (path, old bytes)
    to put back if what follows fails."""
    import rbxskills
    path = os.path.join(state_dir(), SHARED_UNITS)
    if not os.path.isfile(path) or os.path.islink(path):
        return
    units = {}
    for old, new in moves.items():
        units[unit_of(old)] = unit_of(new)
    data = rbxskills._read_json(path, {})
    if not isinstance(data, dict) or not any(u in data for u in units):
        return
    out = {}
    for u, v in data.items():
        to = units.get(u, u)
        if to in out and isinstance(out[to], list) and isinstance(v, list):
            out[to] = out[to] + v
        else:
            out[to] = v
    undo_files.append((path, _read(path)))
    rbxskills._write_json(path, out)


def relayout(root=None):
    """Move the old layout's skills into their categories: each folder of Knowledge/Skills/<name>/ goes to
    Knowledge/<Category>/Skills/<name>/ (the category the base record already keeps it in, else the chooser's pick for
    its name and description), never over anything: a skill whose name a category's Skills folder has already is
    left where it is and reported. Every record keyed by path (the base record's files, deleted list and clashes,
    their copies, shared.json) follows, so a file that only moved is never read as a delete and an add. Safe to run
    when there is nothing to do; a failure part way puts every move back and changes no record.
    {"moved": [{"from", "to"}], "carried": number of files' records carried, "left": [{"skill", "why"}]}."""
    import rbxskills
    with _at(root):
        if not os.path.isdir(rbxpaths.KNOWLEDGE_DIR):
            return {"moved": [], "carried": 0, "left": []}
        old = os.path.join(rbxpaths.KNOWLEDGE_DIR, SKILLS)
        if not os.path.lexists(old) and not any(s and s[0].startswith(SKILLS + "/")
                                                for s in map(_skill_of, _keys(read_base()))):
            return {"moved": [], "carried": 0, "left": []}
        with rbxskills._locked(state_dir()):
            return _relayout(read_base())


def _keys(base):
    """Every path a base record holds: its files, deleted list and clashes' paths."""
    out = list(base["files"]) + [p for p in base["deleted"] if isinstance(p, str)]
    for c in base["clashes"].values():
        if isinstance(c, dict) and isinstance(c.get("paths"), list):
            out += [p for p in c["paths"] if isinstance(p, str)]
    return out


def _relayout(base):
    """relayout's work, with the vault's lock held; base is saved when anything changed."""
    import rbxcategories
    know = rbxpaths.KNOWLEDGE_DIR
    old_dir = os.path.join(know, SKILLS)
    renamed = base["renamed"]
    upstream_of = {v: k for k, v in renamed.items() if isinstance(v, str)}
    moved, left, undo, undo_files = [], [], [], []
    cats, stay = {}, set()
    names = sorted(os.listdir(old_dir)) if _real_dir(old_dir) else []
    if os.path.islink(old_dir) or os.path.islink(state_dir()):
        raise ValueError(BAD)
    before = _read(base_path())

    def kept_in(name):
        """The category the base record already keeps a skill of this name in, or None."""
        cs = sorted(s[0].split("/")[0] for s in map(_skill_of, _keys(base))
                    if s and s[1] == name and not s[0].startswith(SKILLS + "/"))
        return cs[0] if cs else None

    try:
        for local in names:
            d = os.path.join(old_dir, local)
            if local.startswith(".") or not _real_dir(d):
                continue
            name = upstream_of.get(local, local)
            home = _find_home(local)
            if home or not _seg_ok(local):
                left.append({"skill": "%s/%s" % (SKILLS, local),
                             "why": ("%s/%s/%s is there already" % (home, SKILLS, local)) if home else "not a safe name"})
                stay.add(name)
                continue
            cat = kept_in(name) or rbxcategories.choose(name, _description(os.path.join(d, "SKILL.md")))
            if not _seg_ok(cat) or cat == SKILLS:
                cat = rbxcategories.OTHER
            dest = os.path.join(know, cat, SKILLS, local)
            if os.path.lexists(dest) or os.path.islink(os.path.join(know, cat)) \
                    or os.path.islink(os.path.join(know, cat, SKILLS)):
                left.append({"skill": "%s/%s" % (SKILLS, local), "why": "%s/%s/%s is there already" % (cat, SKILLS, local)})
                stay.add(name)
                continue
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            os.rename(d, dest)
            undo.append((dest, d))
            moved.append({"from": "%s/%s" % (SKILLS, local), "to": "%s/%s/%s" % (cat, SKILLS, local)})
            cats[name] = cat
        # a skill the record holds in the old layout with no folder here (deleted, or waiting for a choice) moves too
        for s in map(_skill_of, _keys(base)):
            if s and s[0].startswith(SKILLS + "/") and s[1] not in cats and s[1] not in stay:
                desc = _description(_base_copy(s[0] + "/SKILL.md")) or \
                    _description(os.path.join(clash_dir(), *s[0].split("/"), "SKILL.md"))
                cat = kept_in(s[1]) or rbxcategories.choose(s[1], desc)
                cats[s[1]] = cat if _seg_ok(cat) and cat != SKILLS else rbxcategories.OTHER
        moves = {}
        for p in _keys(base) + list(base["clashes"]):
            s = _skill_of(p)
            if s and s[0].startswith(SKILLS + "/") and s[1] in cats:
                moves[p] = "%s/%s" % (cats[s[1]], p)
        carried = _carry(base, moves, undo) if moves else 0
        if moved or moves:
            _carry_shared(moves, undo_files)
            _save_base(base)
        try:
            os.rmdir(old_dir)  # only when it is left empty
        except OSError:
            pass
    except BaseException:
        for dst, src in reversed(undo):
            try:
                os.makedirs(os.path.dirname(src), exist_ok=True)
                os.rename(dst, src)
                _prune(os.path.dirname(dst), know)
            except OSError:
                pass
        for path, data in undo_files:
            try:
                if data is not None:
                    _write(path, data)
            except OSError:
                pass
        if before is not None and _read(base_path()) != before:
            try:
                _write(base_path(), before)
            except OSError:
                pass
        raise
    return {"moved": moved, "carried": carried, "left": left}


# ---- the clashes waiting for the user's choice: Keep the vault's / Keep mine
def _cut(lines):
    if len(lines) > SHOW_MAX:
        lines = lines[:SHOW_MAX] + ["\u2026 (%d more lines)" % (len(lines) - SHOW_MAX)]
    return "\n".join(lines)


def _changed(before, after):
    """How many lines were added or removed between two texts."""
    return sum(1 for x in difflib.ndiff(before.splitlines(), after.splitlines()) if x.startswith(("+ ", "- ")))


def _safe_read(path):
    try:
        return _read_existing(path)
    except OSError:
        return None


def _unit_local(unit, renamed, home=True):
    """A unit's path as this machine keeps it (a renamed skill in its new folder, a skill in the category it sits
    in)."""
    s = _skill_of(unit + "/x")
    if s and s[0] == unit:
        return _local_path(unit + "/x", renamed, home).rsplit("/", 1)[0]
    return _local_path(unit, renamed, home)


def clashes():
    """The units waiting for the user's choice, each with what a card shows: the name, both sides' size, how many
    lines each changed against the version both started from, and a short view of both changes."""
    import rbxmerge
    base = read_base()
    out = []
    for unit, c in sorted(base["clashes"].items()):
        if not isinstance(c, dict):
            continue
        paths = [p for p in c.get("paths", []) if isinstance(p, str) and check_path(p)]
        if not paths:
            continue
        skill = unit != paths[0] or unit_of(paths[0]) != paths[0]
        local_unit = _unit_local(unit, base["renamed"])
        both_new = not any(p in base["files"] for p in paths)
        binary = c.get("kind") == "binary"
        mine = {"path": local_unit, "changed": None if both_new else 0, "size": 0, "modified": None}
        vault = {"changed": None if both_new else 0, "size": 0}
        show = {"mine": [], "vault": []}
        files = []
        for p in paths:
            lp = _local_path(p, base["renamed"])
            local = _safe_read(os.path.join(rbxpaths.KNOWLEDGE_DIR, *lp.split("/")))
            theirs = _read(os.path.join(clash_dir(), *p.split("/")))
            before = _read(_base_copy(p)) if p in base["files"] else None
            mine["size"] += len(local or b"")
            vault["size"] += len(theirs or b"")
            rel = p[len(unit) + 1:] if skill else p
            if skill and local != theirs:
                files.append(rel)
            sides = [d for d in (local, theirs, before) if d is not None]
            if binary or any(rbxmerge.is_binary(p, d) for d in sides):
                mine["changed"] = vault["changed"] = None
                continue
            m = (local or b"").decode("utf-8")
            v = (theirs or b"").decode("utf-8")
            head = ["%s:" % rel] if skill and len(paths) > 1 else []
            if both_new:
                show["mine"] += head + m.splitlines()
                show["vault"] += head + v.splitlines()
                continue
            b = (before or b"").decode("utf-8")
            if mine["changed"] is not None:
                mine["changed"] += _changed(b, m)
                vault["changed"] += _changed(b, v)
            for side, text in (("mine", m), ("vault", v)):
                show[side] += list(difflib.unified_diff(b.splitlines(), text.splitlines(), p, p, lineterm=""))
        if binary:
            show = {"mine": [], "vault": []}
        try:
            mine["modified"] = os.path.getmtime(os.path.join(rbxpaths.KNOWLEDGE_DIR, *local_unit.split("/")))
        except OSError:
            pass
        name = local_unit.rsplit("/", 1)[-1]
        title = name if skill else (name[:-3] if name.lower().endswith(".md") else name)
        out.append({"unit": unit, "kind": c.get("kind", "file"), "title": title, "release": c.get("release", ""),
                    "made": c.get("made", ""), "both_new": both_new, "mine": mine, "vault": vault,
                    "files": files if skill else [], "show": {k: _cut(v) for k, v in show.items()}})
    return out


def decide_clash(unit, choice):
    """Settle one waiting unit. "vault": the user's files that differ from the vault's (for a skill, every file in its
    folder that is not the vault's) move to replaced/<time>/, and the vault's are written and recorded. "mine": the
    user's files stay, and the vault's version becomes the starting point (recorded as the base), so its later changes
    combine instead of asking again. Either way the waiting copy and the entry go."""
    import rbxskills
    if choice not in ("vault", "mine"):
        raise ValueError("Choose vault or mine.")
    with rbxskills._locked(state_dir()):
        base = read_base()
        replaced = _settle(base, unit, choice)
    return {"unit": unit, "choice": choice, "replaced": replaced}


_KEEPING_NAME = re.compile(r"^[0-9a-z-]{1,40}$")


def _settle(base, unit, choice):
    """decide_clash's work, with the vault's lock held; returns the replaced/ folder (Knowledge-relative) or None.
    Keep the vault's is made safe against being cut off part way (the app quits): before any of the user's files
    moves, the clash's entry gains "keeping" (the name of its replaced/ folder) and the record is saved. A unit left
    with "keeping" is finished, never read as the user deleting the file: by the next Pull newest (_apply), or by
    pressing Keep the vault's again (the same folder); Keep mine instead puts the user's files back from it."""
    c = base["clashes"].get(unit)
    paths = c.get("paths") if isinstance(c, dict) else None
    if not isinstance(paths, list) or not paths or not all(isinstance(p, str) and check_path(p) for p in paths) \
            or any(unit_of(p) != unit for p in paths):
        raise LookupError(NOT_WAITING)
    copies = {p: _read(_copy_of(p)) for p in paths}
    if any(d is None for d in copies.values()):
        raise LookupError(NOT_WAITING)
    renamed = base["renamed"]
    _no_symlinks(sorted({q.split("/")[0] for p in paths for q in (p, _local_path(p, renamed))}))
    name = _skill(paths[0])

    def bytes_of(p):
        """(as written locally, upstream's): a renamed skill's SKILL.md carries its local name."""
        data = copies[p]
        if name in renamed and p == unit + "/SKILL.md":
            return rename_front(data, renamed[name]), data
        return data, data

    def target(lp):
        t = os.path.join(rbxpaths.KNOWLEDGE_DIR, *lp.split("/"))
        if not _target_ok(t, _top(lp)):
            raise OSError("outside the Knowledge folder")
        return t

    def rel_of(path):
        return os.path.relpath(path, rbxpaths.KNOWLEDGE_DIR).replace(os.sep, "/")

    wanted = {_local_path(p, renamed): bytes_of(p)[0] for p in paths}
    keeping = c.get("keeping")
    root = None
    if isinstance(keeping, str) and _KEEPING_NAME.match(keeping):
        root = os.path.join(replaced_dir(), keeping)
        if not _target_ok(root, state_dir()):
            raise OSError("outside the vault record")
    replaced = None
    if choice == "vault":
        if root is None:  # the intent first: a cut from here on is finished on the next run
            stamp = time.strftime("%Y%m%d-%H%M%S")
            if os.path.lexists(os.path.join(replaced_dir(), stamp)):
                stamp += "-" + uuid.uuid4().hex[:6]
            root = os.path.join(replaced_dir(), stamp)
            c["keeping"] = stamp
            _save_base(base)
        mine = []  # (Knowledge-relative path, full path) of the user's files to set aside
        if name:
            folder = target(_unit_local(unit, renamed) + "/x")[:-2]
            for r, ds, fs in os.walk(folder):
                for f in fs:
                    full = os.path.join(r, f)
                    mine.append((rel_of(full), full))
        else:
            lp = _local_path(unit, renamed)
            if os.path.lexists(target(lp)):
                mine.append((lp, target(lp)))
        aside = [(rel, full) for rel, full in mine if rel not in wanted or _safe_read(full) != wanted[rel]]
        for rel, full in aside:
            dest = os.path.join(root, *rel.split("/"))
            if not _target_ok(dest, state_dir()):
                raise OSError("outside the vault record")
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            if os.path.lexists(dest):
                dest += "." + uuid.uuid4().hex[:6]
            shutil.move(full, dest)
        if aside and name:  # folders left empty inside the skill go too
            folder = target(_unit_local(unit, renamed) + "/x")[:-2]
            for r, ds, fs in os.walk(folder, topdown=False):
                if r != folder and not os.listdir(r):
                    os.rmdir(r)
        if os.path.isdir(root):
            replaced = rel_of(root)
        for p in paths:
            data, up = bytes_of(p)
            _write(target(_local_path(p, renamed)), data)
            _record_base(base, p, data, up if up != data else None)
            if p in base["deleted"]:
                base["deleted"].remove(p)
    else:
        if root is not None and os.path.isdir(root):  # a cut-off Keep the vault's: the user's files go back
            for r, ds, fs in os.walk(root):
                for f in fs:
                    full = os.path.join(r, f)
                    lp = os.path.relpath(full, root).replace(os.sep, "/")
                    if "/" not in lp or lp.startswith("."):
                        continue
                    t = target(lp)
                    if not os.path.lexists(t) or _safe_read(t) == wanted.get(lp):
                        os.makedirs(os.path.dirname(t), exist_ok=True)
                        rbxpaths.replace(full, t)
            _prune_tree(root, replaced_dir())
        for p in paths:
            data, up = bytes_of(p)
            _record_base(base, p, data, up if up != data else None)
    _remove_copy(unit)
    del base["clashes"][unit]
    _save_base(base)
    return replaced


def _prune_tree(root, top):
    """Remove the empty folders of root, root included when it is left empty (never top)."""
    for r, ds, fs in os.walk(root, topdown=False):
        if not os.listdir(r):
            os.rmdir(r)
    _prune(os.path.dirname(root), top)
