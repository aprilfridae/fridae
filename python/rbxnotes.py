"""The user's notes: what agents learn when the user steers them, kept with the user's own data.

Two places, same shape (Markdown notes, plus `House rules.md`):
  <home>/Knowledge/                       for everything: each note in its category's folder, in the section that
                                          fits it (Knowledge/<Category>/[<Section>/]<title>.md, rbxcategories), the
                                          House rules at the top. Only the user's own notes count: not the notes the
                                          app copied in or the vault gave (rbxcategories.is_yours), not Skills/ or
                                          Roblox/Games/.
  one game's folder (game_notes)          for one game: a Roblox game's is Knowledge/Roblox/Games/<Game>/ (linked to
                                          the project's path, rbxcategories.game_dir), any other project's
                                          <project>/.fridae/notes/
They are searched as rbx_vault shelves `yours` and `game` (indexed fresh each time), and the app appends both House
rules files to every agent's instructions. Nothing here reads or writes outside those places.
"""
import contextlib
import errno
import json
import os
import re
import tempfile
import threading
import time
import unicodedata

import rbxpaths
from rbxpaths import KitError

NOTE_CAP = 1500         # characters in one note
RULE_CAP = 240          # characters in one house rule
RULES_FILE_CAP = 2000   # characters in one House rules.md
RULES_NAME = "House rules.md"
ABOUT_NAME = "About you.md"
ABOUT_CAP = 1500        # characters in About you.md
ABOUT_LINE_CAP = 200    # characters in one About you line
LESSONS_NAME = "studio-lessons.md"  # lessons for every game, from before notes (moved here from the work folder)
TRASH = ".trash"
TITLE_MAX = 80
_RESERVED = ({"con", "prn", "aux", "nul"} | {"com%s" % i for i in "123456789¹²³"} |
             {"lpt%s" % i for i in "123456789¹²³"})
LOCK_WAIT, LOCK_STALE = 5.0, 10.0
SIDECAR = "superseded.json"  # {old title: {"by": new title, "date": YYYY-MM-DD, "shelf": the old note's shelf}} for
# shipped notes (read only); an entry without a shelf (written before it was kept) is a shipped note's
_KEPT_NAMES = {RULES_NAME[:-3].casefold(), LESSONS_NAME[:-3].casefold(), ABOUT_NAME[:-3].casefold()}


def home_notes():
    """The notes for everything: the Knowledge folder (its House rules at the top, the notes in category folders);
    until the one-time move into Knowledge has happened (rbxsort), the old <home>/notes while it is there, as
    categories.rs all_notes answers."""
    import rbxcategories
    old = old_home_notes()
    if not rbxcategories.made() and os.path.isdir(old):
        return old
    return rbxpaths.knowledge_dir()


def old_home_notes():
    """Where the notes for everything were before Knowledge (<home>/notes): the one-time move empties it (rbxsort)."""
    return os.path.join(rbxpaths.HOME_DIR, "notes")


def old_game_notes(project):
    return os.path.join(project, ".fridae", "notes")


def game_notes(project):
    """One game's notes: a Roblox game's own folder under Knowledge/Roblox/Games (rbxcategories.game_dir, kept by the
    project's path, so a renamed project keeps it) once the one-time move into Knowledge has happened; before it (or
    while it is under way, or after it failed), and for any other project, <project>/.fridae/notes, as
    categories.rs project_notes answers."""
    import rbxcategories
    if rbxcategories.is_roblox(project) and rbxcategories.made():
        return rbxcategories.game_dir(project)
    return old_game_notes(project)


def project_dir():
    p = (os.environ.get("RBXKIT_PROJECT") or "").strip()
    return p if p and os.path.isdir(p) else None


def folder(scope, project):
    """The notes folder for a scope ('game' needs a project). Refused when the folder (or the game's .fridae) is a
    link that leads somewhere else: notes are read and written only where they belong."""
    if scope == "all":
        root, base = home_notes(), home_notes()  # Knowledge itself may be a link; nothing below it may
    elif not project:
        raise KitError("This chat has no project, so there are no notes for one project. Use scope 'all'.")
    else:
        root = game_notes(project)
        base = project if root == old_game_notes(project) else home_notes()
    if not _where_expected(root, base):
        raise KitError("The notes folder %s leads somewhere else (a link); notes are not read or written there." % root)
    return root


def _where_expected(root, base):
    """True when root, followed through any links, is still base's own sub-folder of the same name."""
    tries = 5 if os.name == "nt" else 1  # Windows resolves a folder wrongly for an instant while another writer is in it
    for n in range(tries):
        want = os.path.join(os.path.realpath(base), os.path.relpath(root, base))
        if os.path.normcase(os.path.realpath(root)) == os.path.normcase(os.path.normpath(want)):
            return True
        if n + 1 < tries:
            import time
            time.sleep(0.01)
    return False


def scope_arg(a, project, default=True):
    scope = str(a.get("scope") or "").strip().lower()
    if not scope:
        if not default:
            return None
        scope = "game" if project else "all"
    if scope not in ("game", "all"):
        raise KitError("scope must be 'game' (this project) or 'all' (every project).")
    return scope


# ------------------------------------------------------------------ titles and safe paths
def safe_title(title):
    """A title that is also a safe file name on every system: spaces and accents are fine; path separators, control
    characters and the characters Windows refuses are not; never a Windows device name or one of the kept files."""
    t = unicodedata.normalize("NFC", str(title or ""))
    t = "".join(" " if (unicodedata.category(c)[0] == "C" or c in '/\\:*?"<>|') else c for c in t)
    t = " ".join(t.split()).strip(" .")
    if len(t) > TITLE_MAX:
        t = t[:TITLE_MAX].rsplit(" ", 1)[0].strip(" .") or t[:TITLE_MAX].strip(" .")
    if not t:
        t = "Note"
    stem = t.split(".")[0].strip().casefold()
    if stem in _RESERVED:
        t = "Note - " + t  # a Windows device name before the first dot, whatever follows it
    elif t.casefold() in _KEPT_NAMES:
        t += " note"
    return t


def title_from(text, words=8):
    w = " ".join(text.split()).split(" ")
    return " ".join(w[:words]) + ("…" if len(w) > words else "")


def _inside(root, path):
    """True when path is root or inside it (after resolving links)."""
    r, p = os.path.realpath(root), os.path.realpath(path)
    try:
        return os.path.commonpath([r, p]) == r
    except ValueError:
        return False


def _note_path(root, name, folder=None):
    """root/name, or folder/name for a note filed in a folder below root (a category or its section): a plain name, in
    a folder that really lies inside root."""
    if folder is not None and os.path.normcase(os.path.abspath(folder)) != os.path.normcase(os.path.abspath(root)):
        if not _inside(root, folder) or any(c in name for c in '/\\') or name in ("", ".", ".."):
            raise KitError("That title cannot be used as a note name.")
        return _note_path(folder, name)
    path = os.path.join(root, name)
    if os.name == "nt":
        # Windows cannot resolve a file for the moment another writer replaces it ("Access is denied"), so the same
        # two things are checked without resolving the file: a plain name directly in root (no separator, no ".." and
        # no ":" stream), and no link in its place
        ok = (name not in ("", ".", "..") and not any(c in name for c in '/\\:') and not os.path.islink(path)
              and _where_expected(os.path.dirname(path), root))
    else:
        ok = _inside(root, path) and os.path.dirname(os.path.realpath(path)) == os.path.realpath(root)
    if not ok:
        raise KitError("That title cannot be used as a note name.")
    return path


def _atomic_write(path, text):
    d = os.path.dirname(path)
    os.makedirs(d, exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix=".tmp-", suffix=".md", dir=d)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        rbxpaths.replace(tmp, path)
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


@contextlib.contextmanager
def _locked(root):
    """One writer at a time for a notes folder's House rules: <root>/.lock created exclusively, retried for about
    5 seconds, taken over when its writer has stopped (or, naming none, is older than 10 seconds), never from a
    writer still running (rbxpaths.wait_lock)."""
    os.makedirs(root, exist_ok=True)
    path = os.path.join(root, ".lock")
    mine = rbxpaths.wait_lock(path, LOCK_WAIT, LOCK_STALE, KitError("Another agent is changing the house rules. Try again in a moment."))
    try:
        yield
    finally:
        rbxpaths.free_lock(path, mine)


def _reserve(root, title, folder=None):
    """Claim a free file name for a title ('Title.md', then 'Title 2.md', ...) without racing another writer; in
    `folder` (a category's folder below root) when given, never a title another note anywhere in root has."""
    folder = folder or root
    os.makedirs(folder, exist_ok=True)
    taken = {t.casefold() for t, _ in note_files(root)} if folder != root else set()
    n = 1
    while True:
        t = title if n == 1 else "%s %d" % (title, n)
        if t.casefold() in taken:
            n += 1
            continue
        path = _note_path(root, t + ".md", folder)
        try:
            os.close(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
            return t, path
        except FileExistsError:
            n += 1


# ------------------------------------------------------------------ reading
def _front(text):
    m = re.match(r"^---\r?\n(.*?)\r?\n---\r?\n?", text, re.S)
    fm = {}
    if m:
        for line in m.group(1).splitlines():
            k, sep, v = line.partition(":")
            if sep:
                fm[k.strip()] = v.strip().strip('"')
    return fm


NOTES_DEPTH = 6  # folders down a notes folder is read (a category, its section, a few more of the user's own)


def note_files(root):
    """[(title, path)] of the notes in a folder and the folders below it (not House rules, not the trash or any hidden
    folder, not links, not temporary files). In the Knowledge folder only the user's own notes: not Skills/ folders,
    not Roblox/Games/, not what the app copied in or the vault gave (rbxcategories.is_yours)."""
    if not os.path.isdir(root):
        return []
    import rbxcategories
    home = os.path.normcase(os.path.realpath(root)) == os.path.normcase(os.path.realpath(home_notes()))
    out = []
    for folder, dirs, files in os.walk(root):
        rel = os.path.relpath(folder, root)
        depth = 0 if rel == "." else rel.count(os.sep) + 1
        dirs[:] = sorted(d for d in dirs if not d.startswith((".", "_")) and depth < NOTES_DEPTH
                         and not os.path.islink(os.path.join(folder, d))
                         and not (home and d == rbxcategories.SKILLS)
                         and not (home and depth == 1 and os.path.basename(folder) == rbxcategories.ROBLOX
                                  and d == rbxcategories.GAMES))
        for f in sorted(files):
            p = os.path.join(folder, f)
            if not f.endswith(".md") or f.startswith(".") or os.path.islink(p) or not os.path.isfile(p):
                continue
            if depth == 0 and f in (RULES_NAME, ABOUT_NAME):
                continue
            if home and depth and not rbxcategories.is_yours(p, root):
                continue
            out.append((f[:-3], p))
    return out


def is_home_note(path):
    """Whether a file is one of the user's notes for everything (in the Knowledge folder, the user's own)."""
    return any(os.path.normcase(os.path.realpath(p)) == os.path.normcase(os.path.realpath(path))
               for _, p in note_files(home_notes()))


def shelf_files(root):
    """Everything a shelf indexes from a notes folder: the notes and House rules.md."""
    files = note_files(root)
    rules = os.path.join(root, RULES_NAME)
    if os.path.isfile(rules) and not os.path.islink(rules):
        files.append((RULES_NAME[:-3], rules))
    return files


def rules_text(root):
    if os.path.islink(os.path.join(root, RULES_NAME)):
        return ""
    try:
        with open(os.path.join(root, RULES_NAME), encoding="utf-8") as f:
            return f.read()
    except (OSError, UnicodeDecodeError):
        return ""


def rule_lines(text):
    return [l for l in text.splitlines() if l.lstrip().startswith(("- ", "* "))]


def migrate_lessons():
    """Move the old work-folder studio-lessons.md into the notes folder once (both are still read if this fails)."""
    old = os.path.join(rbxpaths.WORK, LESSONS_NAME)
    new = os.path.join(home_notes(), LESSONS_NAME)
    if os.path.isfile(old) and not os.path.exists(new):
        try:
            os.makedirs(home_notes(), exist_ok=True)
            try:
                rbxpaths.replace(old, new)
            except OSError as e:
                if e.errno != errno.EXDEV:   # the two folders are on different disks: copy, then remove the old one
                    raise
                rbxpaths.copy_atomic(old, new)
                os.remove(old)
        except OSError:
            pass


def yours_files():
    """[(title, path)] for the yours shelf: the for-everything notes, House rules and lessons (old place too)."""
    migrate_lessons()
    files = shelf_files(home_notes())
    old = os.path.join(rbxpaths.WORK, LESSONS_NAME)
    if os.path.isfile(old) and not any(t == LESSONS_NAME[:-3] for t, _ in files):
        files.append((LESSONS_NAME[:-3], old))
    return files


# ------------------------------------------------------------------ superseded notes
# A note that replaces others names them (front matter `supersedes`); the old ones are kept and marked
# (`superseded_by`, `superseded_on`), and search shows them right after their replacement (rbxvault.place_superseded). The shipped
# notes (vault/Roblox, vault/Fridae) are never written: their marks go to the notes folder's superseded.json.
_SIDE_CACHE = {}  # path -> ((mtime_ns, size), entries)


def sidecar_read(root):
    """{old title: {"by", "date"}} from a notes folder's superseded.json ({} when there is none or it does not read)."""
    path = os.path.join(root, SIDECAR)
    try:
        st = os.stat(path)
    except OSError:
        return {}
    sig = (st.st_mtime_ns, st.st_size)
    hit = _SIDE_CACHE.get(path)
    if hit and hit[0] == sig:
        return hit[1]
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError, UnicodeDecodeError):
        data = {}
    data = {str(k): v for k, v in data.items() if isinstance(v, dict) and str(v.get("by") or "").strip()} \
        if isinstance(data, dict) else {}
    _SIDE_CACHE[path] = (sig, data)
    return data


def sidecars(project=None):
    """{old title casefolded: new title} from the for-everything notes folder's superseded.json and, with a project,
    the game's (which wins). By title only: the upkeep sweep's view (search uses sidecar_marks)."""
    roots = [home_notes()] + ([game_notes(project)] if project else [])
    out = {}
    for root in roots:
        for old, v in sidecar_read(root).items():
            out[" ".join(old.split()).casefold()] = " ".join(str(v["by"]).split())
    return out


def sidecar_marks(project=None):
    """[(old title, its shelf or None for a shipped note named before the shelf was kept, new title, the shelf the
    new note is on first: "yours" or "game")] from the for-everything notes folder's superseded.json and, with a
    project, the game's (later, so it wins)."""
    roots = [(home_notes(), "yours")] + ([(game_notes(project), "game")] if project else [])
    out = []
    for root, where in roots:
        for old, v in sidecar_read(root).items():
            shelf = str(v.get("shelf") or "").strip() or None
            out.append((" ".join(old.split()), shelf, " ".join(str(v["by"]).split()), where))
    return out


def supersedes_arg(v):
    """The titles a 'note' call supersedes: one title, a list, or several separated by ' | '."""
    if v in (None, "", []):
        return []
    vals = v if isinstance(v, list) else str(v).split("|")
    out = []
    for x in vals:
        t = " ".join(str(x).split())
        if t.casefold().endswith(".md"):
            t = t[:-3]
        if t and t.casefold() not in {o.casefold() for o in out}:
            out.append(t)
    return out


def _shipped_titles():
    """{title casefolded: (title, shelf)} of the shipped notes: the LihFolk vault notes, Fridae's guides and team
    files (in that order: the first of a title wins)."""
    import rbxvault
    files = []
    try:
        if os.path.isdir(rbxvault.kb_dir()):
            files += [(os.path.basename(p)[:-3], "vault") for p in rbxvault.note_files()]
        files += [(t, "guides") for t, _ in rbxvault.guide_files()]
        files += [(t, "team") for t, _ in rbxvault.team_files(rbxvault.kit_team_dir())]
    except Exception:  # the guide list needs the tool server; a missing part only narrows the lookup
        pass
    out = {}
    for t, shelf in files:
        out.setdefault(t.casefold(), (t, shelf))
    return out


def supersede_targets(olds, new_title, scope, project=None):
    """[(old title, path or None for a shipped note, its shelf)] for the titles a new note supersedes; refuses
    (before anything is written) an unknown title, the note's own title, and, for an expert, a note for every game.
    Looked for in this order: the scope's own notes, the other scope's, the shipped notes."""
    roots = [(scope, folder(scope, project))]
    other = "all" if scope == "game" else ("game" if project else None)
    if other:
        roots.append((other, folder(other, project)))
    shipped = None
    out = []
    for old in olds:
        want = old.casefold()
        if want == new_title.casefold():
            raise KitError("A note cannot supersede itself ('%s'). Name the older note it replaces." % old)
        hit = None
        for sc, root in roots:
            found = [(t, p) for t, p in note_files(root) if t.casefold() == want]
            if found:
                hit = (sc, found[0])
                break
        if hit:
            sc, (t, p) = hit
            if sc == "all" and is_helper():
                raise KitError("'%s' is a note for every game: an expert marks only this game's notes. Tell your "
                               "Lead it is out of date instead." % t)
            out.append((t, p, "game" if sc == "game" else "yours"))
            continue
        shipped = _shipped_titles() if shipped is None else shipped
        if want in shipped:
            out.append((shipped[want][0], None, shipped[want][1]))
            continue
        near = sorted({t for _, root in roots for t, _ in note_files(root) if want in t.casefold()})[:12]
        raise KitError("No note called '%s' to supersede.%s Give the old note's exact title (action 'notes' lists "
                       "them)." % (old, " Did you mean: %s?" % "; ".join(near) if near else ""))
    return out


def _front_set(text, pairs):
    """text with these front matter keys set (each value written as a JSON string), other lines kept."""
    m = re.match(r"^\ufeff?---[ \t]*\r?\n(.*?)\r?\n---[ \t]*(?:\r?\n|$)", text, re.S)
    lines = m.group(1).splitlines() if m else []
    rest = text[m.end():] if m else text
    for key, val in pairs:
        line = "%s: %s" % (key, json.dumps(val, ensure_ascii=False))
        at = next((i for i, l in enumerate(lines) if re.match(r"^%s[ \t]*:" % re.escape(key), l)), None)
        if at is None:
            lines.append(line)
            continue
        end = at + 1
        while end < len(lines) and re.match(r"^[ \t]+-|^[ \t]+\S", lines[end]):  # its block list or folded lines
            end += 1
        lines[at:end] = [line]
    return "---\n" + "\n".join(lines) + "\n---\n" + rest


def _front_unset(text, keys):
    """text without these front matter keys (and their block lists or folded lines), other lines kept."""
    m = re.match(r"^\ufeff?---[ \t]*\r?\n(.*?)\r?\n---[ \t]*(?:\r?\n|$)", text, re.S)
    if not m:
        return text
    lines, out, skipping = m.group(1).splitlines(), [], False
    for line in lines:
        if skipping and re.match(r"^[ \t]+-|^[ \t]+\S", line):
            continue
        skipping = any(re.match(r"^%s[ \t]*:" % re.escape(k), line) for k in keys)
        if not skipping:
            out.append(line)
    return "---\n" + "\n".join(out) + ("\n" if out else "") + "---\n" + text[m.end():]


def unmark_superseded(text, new_title, scope, project=None):
    """Take away the marks a note (its text, titled new_title, filed in scope) made when it was filed: superseded_by
    on the notes its front matter supersedes, where they still name it, and its entries in the scope's
    superseded.json. Returns the titles unmarked."""
    import rbxvault
    want = " ".join(new_title.split()).casefold()
    olds = {" ".join(t.split()).casefold() for t in rbxvault.supersession(text)[0]}
    done = []
    roots = [folder(scope, project)]
    other = "all" if scope == "game" else ("game" if project else None)
    if other:
        try:
            roots.append(folder(other, project))
        except KitError:  # a notes folder that leads somewhere else is never written
            pass
    for root in roots:
        for t, path in note_files(root):
            if t.casefold() not in olds:
                continue
            try:
                with open(path, encoding="utf-8") as f:
                    old = f.read()
            except (OSError, UnicodeDecodeError):
                continue
            by = rbxvault.supersession(old)[1]
            if by and " ".join(by.split()).casefold() == want:
                _atomic_write(path, _front_unset(old, ("superseded_by", "superseded_on")))
                done.append(t)
    root = folder(scope, project)
    path = _note_path(root, SIDECAR)
    if os.path.isfile(path):
        with _locked(root):
            try:
                with open(path, encoding="utf-8") as f:
                    data = json.load(f)
            except (OSError, ValueError, UnicodeDecodeError):
                data = None
            if isinstance(data, dict):
                gone = [k for k, v in data.items() if isinstance(v, dict) and
                        " ".join(str(v.get("by") or "").split()).casefold() == want]
                if gone:
                    for k in gone:
                        del data[k]
                    _atomic_write(path, json.dumps(data, ensure_ascii=False, indent=1) + "\n")
                    done += gone
    return done


def mark_superseded(targets, new_title, scope, project=None):
    """Mark each old note as replaced by new_title: its front matter for the user's own notes, the scope's
    superseded.json for a shipped one, and the game's superseded.json for a note for every game that a game's note
    replaces (it still holds in every other game). Returns the titles marked."""
    day = time.strftime("%Y-%m-%d")
    side = []
    for t, path, shelf in targets:
        if path is None or (scope == "game" and shelf == "yours"):
            side.append((t, shelf))
            continue
        try:
            with open(path, encoding="utf-8") as f:
                old = f.read()
        except (OSError, UnicodeDecodeError):
            continue
        _atomic_write(path, _front_set(old, [("superseded_by", new_title), ("superseded_on", day)]))
    if side:
        root = folder(scope, project)
        with _locked(root):
            path = _note_path(root, SIDECAR)
            try:
                with open(path, encoding="utf-8") as f:
                    data = json.load(f)
                data = data if isinstance(data, dict) else {}
            except (OSError, ValueError, UnicodeDecodeError):
                data = {}
            for t, shelf in side:
                data[t] = {"by": new_title, "date": day, "shelf": shelf}
            _atomic_write(path, json.dumps(data, ensure_ascii=False, indent=1) + "\n")
    return [t[0] for t in targets]


# ------------------------------------------------------------------ writing
def _by():
    return " ".join((os.environ.get("RBXKIT_AGENT_NAME") or "agent").split())[:60]


def target_title(text, title, scope, project=None, replace=False):
    """(the title a note will be saved under, the path of the note it updates or None)."""
    want = safe_title(title or title_from((text or "").strip()))
    if replace and title:
        hit = [(t, p) for t, p in note_files(folder(scope, project)) if t.casefold() == want.casefold()]
        if len(hit) == 1 and os.path.basename(hit[0][1]) not in (RULES_NAME, LESSONS_NAME, ABOUT_NAME):
            return hit[0]
    return want, None


class _PerThread:
    """A small dict each thread has its own copy of: calls run on threads of their own, and one call's answer must not
    tell where another's note went."""

    def __init__(self):
        self._here = threading.local()

    def _d(self):
        if not hasattr(self._here, "d"):
            self._here.d = {}
        return self._here.d

    def __getitem__(self, k):
        return self._d()[k]

    def get(self, k, default=None):
        return self._d().get(k, default)

    def update(self, *a, **kw):
        self._d().update(*a, **kw)

    def clear(self):
        self._d().clear()


LAST_FILED = _PerThread()  # where write_note put the last note: {category, section, made, why} (for the tool's answer)


def write_note(text, title=None, scope="all", project=None, by=None, kind="note", replace=False, supersedes=None,
               category=None):
    """Save one note; returns (title, path). `replace`: a note with exactly this title is updated, not duplicated.
    `supersedes`: titles of older notes this one replaces (checked before anything is written, then marked). A note
    for everything goes in its category's folder (`category` as the agent named it, checked by
    rbxcategories.file_into; else the chooser's), in the section of it that fits (choose_section), else the category's
    own folder; LAST_FILED says where."""
    text = (text or "").strip()
    if not text:
        raise KitError("Give the note in 'text': what you were doing, what the user wants instead and why.")
    if len(text) > NOTE_CAP:
        raise KitError("A note holds at most %d characters (this one has %d). Keep the point and the user's words; "
                       "drop the rest." % (NOTE_CAP, len(text)))
    root = folder(scope, project)
    want, path = target_title(text, title, scope, project, replace)
    olds = supersedes_arg(supersedes)
    targets = supersede_targets(olds, want, scope, project) if olds else []
    LAST_FILED.clear()
    if path:
        title = want
    elif scope == "all":
        import rbxcategories
        filed = rbxcategories.file_into(category, want, text, "note", root=root)
        section = rbxcategories.choose_section(filed["folder"], want, text)
        title, path = _reserve(root, want, os.path.join(filed["folder"], section) if section else filed["folder"])
        LAST_FILED.update(category=filed["category"], section=section, made=filed["made"], why=filed["why"])
    else:
        title, path = _reserve(root, want)
    sup = ""
    if targets:
        names = [t[0] for t in targets]
        sup = "supersedes: %s\n" % json.dumps(names[0] if len(names) == 1 else names, ensure_ascii=False)
    body = ("---\ntitle: %s\nwhen: %s\nscope: %s\nby: %s\nkind: %s\n%s---\n\n# %s\n\n%s\n" % (
        title, time.strftime("%Y-%m-%d %H:%M"), scope, by or _by(), kind, sup, title, text))
    _atomic_write(path, body)
    if targets:
        mark_superseded([t for t in targets if t[1] != path], title, scope, project)
    return title, path


def add_rule(text, scope="all", project=None, with_snapshot=False):
    rule = " ".join((text or "").split())
    if not rule:
        raise KitError("Give the rule in 'text', as one short sentence.")
    if len(rule) > RULE_CAP:
        raise KitError("A house rule holds at most %d characters (this one has %d). Shorten it, keeping the user's key "
                       "words, and put the reasons in a note." % (RULE_CAP, len(rule)))
    root = folder(scope, project)
    path = _note_path(root, RULES_NAME)
    with _locked(root):
        before = None
        if os.path.isfile(path) and not os.path.islink(path):
            try:
                with open(path, "rb") as f:
                    before = f.read().decode("utf-8")
            except (OSError, UnicodeDecodeError):
                before = None
        old = rules_text(root).rstrip("\n")
        new = (old + "\n" if old else "# House rules\n\n") + "- " + rule + "\n"
        if len(new) > RULES_FILE_CAP:
            raise KitError("The %s house rules are full (%d characters at most). Merge or replace an existing rule with "
                           "action 'rule_edit' (old: a fragment of the rule, text: the new wording, or empty to remove)." % (
                               "game's" if scope == "game" else "for-everything", RULES_FILE_CAP))
        _atomic_write(path, new)
    return (path, before, new) if with_snapshot else path


def rule_edit(old, new, scope, project=None):
    old = " ".join((old or "").split()).casefold()
    new = " ".join((new or "").split())
    if not old:
        raise KitError("rule_edit needs 'old': a few words of the rule to change.")
    if len(new) > RULE_CAP:
        raise KitError("A house rule holds at most %d characters. Shorten it, keeping the user's key words." % RULE_CAP)
    root = folder(scope, project)
    path = _note_path(root, RULES_NAME)
    with _locked(root):
        text = rules_text(root)
        lines = text.splitlines()
        hits = [i for i, l in enumerate(lines) if l.lstrip().startswith(("- ", "* ")) and old in " ".join(l.split()).casefold()]
        if not hits:
            raise KitError("No house rule contains '%s'. The rules:\n%s" % (old, "\n".join(rule_lines(text)) or "(none)"))
        if len(hits) > 1:
            raise KitError("Several house rules contain '%s'; give more of the words:\n%s" % (
                old, "\n".join(lines[i] for i in hits)))
        if new:
            lines[hits[0]] = "- " + new
        else:
            del lines[hits[0]]
        out = "\n".join(lines).rstrip("\n") + "\n"
        # the cap only stops a file from growing: an overfull file (edited by hand) can always shrink
        if len(out) > RULES_FILE_CAP and len(out) > len(text):
            raise KitError("That would make the house rules longer than %d characters; say it shorter." % RULES_FILE_CAP)
        _atomic_write(path, out)
    return "changed" if new else "removed"


def _about_path():
    """The notes folder and full path of Knowledge/About you.md."""
    root = folder("all", None)
    return root, _note_path(root, ABOUT_NAME)


def about_text():
    """The user's About you profile (Knowledge/About you.md), or empty when missing."""
    try:
        _, path = _about_path()
    except KitError:
        return ""
    if os.path.islink(path):
        return ""
    try:
        with open(path, encoding="utf-8") as f:
            raw = f.read()
    except (OSError, UnicodeDecodeError):
        return ""
    return raw.rstrip("\r\n") if raw.strip() else ""


def _profile_line(raw):
    """Normalises one About you bullet line and checks its length against ABOUT_LINE_CAP."""
    body = " ".join(str(raw or "").split())
    body = re.sub(r"^[-*]\s+", "", body).strip()
    if not body:
        return None, "Give a non-empty fact in 'text'."
    if len(body) > ABOUT_LINE_CAP:
        return None, "Each About you line holds at most %d characters (this one has %d)." % (ABOUT_LINE_CAP, len(body))
    return "- " + body, None


def _match_profile_line(lines, old_raw):
    """Finds the single line matching `old_raw` (case-insensitive, normalised whitespace)."""
    old = " ".join(str(old_raw or "").split()).casefold()
    if not old:
        return None, "Give 'old': a few words of the line to change."
    hits = [i for i, l in enumerate(lines) if old in " ".join(l.split()).casefold()]
    if not hits:
        return None, "No line in About you matches '%s'." % old_raw
    if len(hits) > 1:
        return None, "Several lines in About you match '%s'; give more of the words." % old_raw
    return hits[0], None


def _apply_profile_ops(lines, ops, allow_set):
    """Applies a batch of profile ops to `lines` in memory; returns (new_lines, set_mode, why)."""
    work = list(lines)
    set_mode = False
    for item in ops:
        if not isinstance(item, dict):
            return None, False, "Each profile op must be an object."
        op = str(item.get("op") or "").strip().lower()
        if op == "set" and allow_set:
            raw = str(item.get("text") or "").replace("\r\n", "\n").replace("\r", "\n").strip("\n")
            work = raw.splitlines()
            set_mode = True
        elif op == "add":
            line, why = _profile_line(item.get("text"))
            if why:
                return None, False, why
            work.append(line)
        elif op == "remove":
            idx, why = _match_profile_line(work, item.get("old"))
            if why:
                return None, False, why
            del work[idx]
        elif op == "replace":
            idx, why = _match_profile_line(work, item.get("old"))
            if why:
                return None, False, why
            line, why = _profile_line(item.get("text"))
            if why:
                return None, False, why
            work[idx] = line
        else:
            return None, False, "Unknown profile op '%s': use add, replace or remove." % op
    return work, set_mode, None


def profile_ops(ops, by, chat=None, why=None):
    """Apply a batch of edits (`add`, `replace`, `remove`; plus `set` for `by="user"`) to Knowledge/About you.md.
    Checks caps on the final text only, runs safety scan (`rbxlearn.scan`), writes atomically and records in ledger.
    Returns {ok, text, used, cap, entry?, why?, flag?}."""
    import rbxlearn
    who = str(by or "")
    cur = about_text()
    if who.startswith("ai:") and is_helper():
        return {"ok": False, "text": cur, "used": len(cur), "cap": ABOUT_CAP,
                "why": "Only a chat the user is talking to can edit About you; tell your Lead instead."}
    if not isinstance(ops, list) or not ops:
        return {"ok": False, "text": cur, "used": len(cur), "cap": ABOUT_CAP,
                "why": "Give one or more profile ops."}
    try:
        root, path = _about_path()
    except KitError as e:
        return {"ok": False, "text": cur, "used": len(cur), "cap": ABOUT_CAP, "why": str(e)}
    if os.path.islink(path):
        return {"ok": False, "text": "", "used": 0, "cap": ABOUT_CAP,
                "why": "About you.md is a link; Fridae will not write through it."}
    entry_id = None
    with _locked(root):
        before_disk = rbxlearn._read(path)
        cur_body = before_disk.rstrip("\r\n") if (before_disk and before_disk.strip()) else ""
        fail = lambda why_msg: {"ok": False, "text": cur_body, "used": len(cur_body), "cap": ABOUT_CAP, "why": why_msg}
        cur_lines = [l for l in cur_body.splitlines() if l.strip()]
        next_lines, set_mode, err_why = _apply_profile_ops(cur_lines, ops, allow_set=(who == "user"))
        if err_why:
            return fail(err_why)
        final_body = ("\n".join(next_lines).strip("\n") if set_mode else "\n".join(next_lines)) if next_lines else ""
        if not final_body.strip():
            final_body = ""
        used = len(final_body)
        if used > ABOUT_CAP:
            over = used - ABOUT_CAP
            return fail("Not saved: About you would be %d over its %s characters. Remove or merge lines in the same call."
                        % (over, f"{ABOUT_CAP:,}"))
        flags = None
        if final_body:
            if who == "reviewer":
                findings = rbxlearn.scan(final_body)
                if findings:
                    return fail("Refused by safety scan: " + "; ".join(f["what"] for f in findings))
            elif who.startswith("ai:"):
                flags = rbxlearn.flag_of(final_body)
        after_disk = (final_body + "\n") if final_body else ""
        if before_disk != after_disk:
            _atomic_write(path, after_disk)
            action = "create" if before_disk is None else "edit"
            entry_id = rbxlearn.record("profile", action, path, before_disk, after_disk, by=who, chat=chat, why=why, flag=flags)
    out = {"ok": True, "text": final_body, "used": used, "cap": ABOUT_CAP}
    if entry_id:
        out["entry"] = entry_id
    if flags:
        out["flag"] = flags
    return out


def forget(title, scope, project=None):
    """Move a note into the folder's .trash (never deleted), and take away the marks it made on the notes it
    replaced (unmark_superseded): with it gone, they are current again."""
    want = " ".join((title or "").split()).casefold()
    if not want:
        raise KitError("forget needs the note's 'title' (action 'notes' lists them).")
    root = folder(scope, project)
    files = note_files(root)
    hit = [p for t, p in files if t.casefold() == want]
    if len(hit) != 1:  # only an exact title moves a note; a partial one only lists the candidates
        near = [t for t, _ in files if want in t.casefold()]
        if near:
            raise KitError("No note is called exactly '%s'. Did you mean: %s? Give the exact title." % (
                title, "; ".join(near[:20])))
        raise KitError("No note called '%s'. Notes: %s" % (title, ", ".join(t for t, _ in files[:30])))
    src = hit[0]
    trash = os.path.join(root, TRASH)
    os.makedirs(trash, exist_ok=True)
    base = os.path.basename(src)[:-3]
    if not _inside(root, src):
        raise KitError("That note is not in the notes folder.")
    dest, n = os.path.join(trash, base + ".md"), 2
    while True:     # the name is claimed by making the file, so two notes of one name never take the same place
        try:
            os.close(os.open(dest, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
            break
        except FileExistsError:
            dest, n = os.path.join(trash, "%s %d.md" % (base, n)), n + 1
    if not _inside(root, dest):
        os.remove(dest)
        raise KitError("That note is not in the notes folder.")
    try:
        with open(src, encoding="utf-8") as f:
            text = f.read()
    except (OSError, UnicodeDecodeError):
        text = ""
    try:
        rbxpaths.replace(src, dest)
    except OSError:
        try:
            os.remove(dest)     # the place claimed above, empty
        except OSError:
            pass
        raise
    unmark_superseded(text, base, scope, project)
    return base


def list_notes(scope=None, project=None):
    """[(when, title, scope)] newest first."""
    scopes = [scope] if scope else (["game", "all"] if project else ["all"])
    out = []
    for sc in scopes:
        for t, p in note_files(folder(sc, project)):
            try:
                with open(p, encoding="utf-8") as f:
                    when = _front(f.read(600)).get("when", "")
            except (OSError, UnicodeDecodeError):
                when = ""
            if not when:
                when = time.strftime("%Y-%m-%d %H:%M", time.localtime(os.path.getmtime(p)))
            out.append((when, t, sc))
    out.sort(key=lambda x: x[0], reverse=True)
    return out


def counts(project=None):
    """{"all": {"notes", "rules", "folder"}, "game": {...} or None} for the app's Setup page."""
    def one(root):
        return {"notes": len(note_files(root)), "rules": len(rule_lines(rules_text(root))), "folder": root}
    return {"all": one(home_notes()), "game": one(game_notes(project)) if project else None}


# ------------------------------------------------------------------ rbx_vault actions
def is_helper():
    """An expert or helper started by another agent (it does not talk to the user directly)."""
    return bool((os.environ.get("RBXKIT_AGENT_ROLE") or "").strip())


def check_helper(scope, rule=False):
    """Helpers keep what they learn to this game: no notes or lessons for every game, and no house rules."""
    if not is_helper():
        return
    if rule:
        raise KitError("Only a chat the user is talking to can add a house rule. Report the user's preference to "
                       "your Lead instead.")
    if scope == "all":
        raise KitError("An expert saves notes and lessons for this game only (scope game): what holds for every game "
                       "is the user's to say, through the Lead or their own chat.")


def _flag(v):
    return v is True or str(v).lower() == "true"


def run(action, a):
    project = project_dir()
    if action == "note":
        scope = scope_arg(a, project)
        rule = a.get("rule") is True or str(a.get("rule")).lower() == "true"
        check_helper(scope, rule)
        if rule:
            add_rule(a.get("text"), scope, project)
            return ("House rule saved (%s). Every agent gets it from the next turn on." %
                    ("this project" if scope == "game" else "everything"))
        replace = _flag(a.get("replace"))
        olds = supersedes_arg(a.get("supersedes"))
        import rbxupkeep  # the checks when a note is filed: no model, only the notes' words
        want, updating = target_title(a.get("text"), a.get("title"), scope, project, replace)
        if not _flag(a.get("force")) and (a.get("text") or "").strip():
            titled = bool(str(a.get("title") or "").strip())  # else its title is the text's first words
            dup = rbxupkeep.find_duplicate(a.get("text"), want, scope, project, skip=olds, exclude=updating,
                                           titled=titled)
            if dup:
                return rbxupkeep.duplicate_text(dup, scope, want)
        title, path = write_note(a.get("text"), a.get("title"), scope, project, replace=replace, supersedes=olds,
                                 category=a.get("category"))
        out = ("Note saved as '%s' (%s). Search finds it: rbx_vault action 'search' with shelf '%s'." %
               (title, "this project" if scope == "game" else "everything", "game" if scope == "game" else "yours"))
        if LAST_FILED.get("category"):
            out += " Filed in %s%s%s: %s." % (LAST_FILED["category"], " › " + LAST_FILED["section"] if LAST_FILED["section"] else "",
                                              " (a new category)" if LAST_FILED["made"] else "", path)
            if LAST_FILED.get("why"):
                out += " (%s It went where it fits best instead.)" % LAST_FILED["why"]
        if olds:
            out += " It replaces %s: kept, marked superseded, and ranked below it in search." % ", ".join(
                "'%s'" % t for t in olds)
        found = rbxupkeep.find_conflicts(a.get("text"), title, scope, project, skip=olds, exclude=path)
        return out + rbxupkeep.conflicts_text(found, title) if found else out
    if action == "notes":
        rows = list_notes(scope_arg(a, project, default=False), project)
        if not rows:
            return "No notes yet."
        return "Notes, newest first:\n" + "\n".join("- %s  (%s, %s)" % (t, sc, w) for w, t, sc in rows[:60])
    if action == "forget":
        scope = scope_arg(a, project)
        check_helper(scope)
        name = forget(a.get("title"), scope, project)
        return "Moved '%s' to the notes folder's .trash (not deleted)." % name
    if action == "upkeep":
        import rbxupkeep
        return rbxupkeep.summary_text(rbxupkeep.sweep(projects=[project] if project else []))
    if action == "rule_edit":
        scope = scope_arg(a, project)
        check_helper(scope, rule=True)
        done = rule_edit(a.get("old"), a.get("text") if a.get("text") is not None else a.get("new"), scope, project)
        return "House rule %s." % done
    raise KitError("Unknown notes action: %s." % action)


def lesson(text, scope, project):
    """rbx_stage lesson: what an agent learned, kept apart from what the user said (front matter kind: lesson, shown
    as [lesson] in search, never a house rule). Helpers may only save lessons for this game."""
    check_helper(scope)
    text = " ".join((text or "").split())
    if not text:
        raise KitError("Give the lesson as one short sentence in 'text'.")
    return write_note(text, "Lesson - " + title_from(text, 6), scope, project, kind="lesson")
