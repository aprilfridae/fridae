"""The one-time move into Knowledge: the user's skill library (<home>/skills) and notes (<home>/notes), and each
Roblox game's notes (<game>/.fridae/notes), go into the one Knowledge folder, sorted by category (rbxcategories), and
the app's shipped notes and skills are copied in once so the folders match the Knowledge map.

  <home>/skills/<skill>/            -> Knowledge/<Category>/Skills/<skill>/
  <home>/notes/<note>.md            -> Knowledge/<Category>/[<Section>/]<note>.md
  <home>/notes/House rules.md       -> Knowledge/House rules.md (added under a heading to one there is)
  <game>/.fridae/notes/*            -> Knowledge/Roblox/Games/<Game>/* (a README.txt left behind says where)
  the app's vault/<Category>/...    -> copied to Knowledge/<Category>/... (never over a file there is; not Fridae's
                                       own instructions, not its app-owned skills), recorded in .fridae-vault/shipped.json

Safety, since the user's own files go through this:
- Everything that moves is copied to a dated backup in the app's own data folder first (never in Documents).
- Nothing is ever overwritten: a clash keeps both and is reported.
- Every change is written to a journal on disk (in the app's data folder) before it is made. One item that cannot
  move (a skill, a note, a game's file) is put back and left where it was, reported (Settings lists it), and the rest
  goes on; it is tried again at every start, and only it is backed up again. A move cut short (the app closed, the
  computer off) is put back from the journal at the next start, then made again; a copy that was whole and checked is
  always what is kept, never an original half deleted. Something a writer made at an old place meanwhile (the old
  folders stay in use until the move is made) is never deleted for it: the moved copy is kept beside it under a free
  name ("House rules 2.md") and reported.
- Backups are never removed after a failure or a put-back move; of the finished moves' backups, the 3 newest and any
  younger than 30 days are kept.
- Copies are made under a hidden temporary name and renamed into place, so a half-copied file is never taken for a
  note or for one of the app's.
- One move at a time: an exclusive lock in the app's data folder (a second copy of the app leaves it alone), and the
  library's and the notes' own lock files held throughout (with this process's pid and a token in them: removed only
  while ours, taken over at once when their process has stopped or the computer has restarted since, never while
  the same process runs; one not refreshed for 5 minutes whose process cannot be told apart from a new one goes).
- A linked skill (a link whose target has a SKILL.md) moves as a link, never followed. What the move leaves on
  purpose (other links, dot-folders such as .obsidian/, folders without a skill) is never counted as waiting, so the
  move does not run again for it; an old folder is removed only when nothing of the user's is in it.

It runs when the app starts (`rbx skills sort --backup <folder>`): the shipped copy once, the moves again only when
something new turned up in the old folders. Its answer's `message` is the line Setup shows once.
"""
import contextlib
import errno
import hashlib
import json
import os
import re
import shutil
import threading
import time

import rbxcategories as cats
import rbxpaths

DROP = {".lock", ".imported", ".DS_Store", "Thumbs.db", "desktop.ini"}   # what the old folders may hold that is not kept
README = "README.txt"
README_TEXT = ("The notes for this game moved to Fridae's Knowledge folder:\n\n  %s\n\nThey are read from there now, "
               "for this game's chats only. This folder is no longer used.\n")
JOURNAL = "knowledge-move.journal"   # in the app's data folder, while a move is under way
ASIDE = "knowledge-move.aside"       # the old contents of files the move rewrites or removes, until it is done
APP_LOCK = "knowledge-move.lock"
OURS = ".fridae-move-"               # the hidden names of the move's own temporary files
RULES_HEADING = "## From the old notes folder"
LOCK_WAIT, LOCK_STALE, LOCK_BEAT = 15.0, 120.0, 2.0


class SortError(Exception):
    """The move could not run or stopped; its text says what is where."""


def _now():
    return time.strftime("%Y-%m-%dT%H:%M:%S")


def _listdir(d):
    try:
        return sorted(os.listdir(d))
    except OSError:
        return []


def _is_dir(p):
    return os.path.isdir(p) and not os.path.islink(p)


def _rename(src, dst):
    """One rename; the single place a move touches the disk to move (tests stand in another volume here)."""
    os.rename(src, dst)


def _rm(path):
    if os.path.islink(path) or os.path.isfile(path):
        os.remove(path)
    elif os.path.isdir(path):
        shutil.rmtree(path)


def _part(dst):
    return os.path.join(os.path.dirname(dst), OURS + "part-" + os.path.basename(dst))


def _gone(src):
    return os.path.join(os.path.dirname(src), OURS + "gone-" + os.path.basename(src))


def _sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def _copy_any(src, dst):
    """A file, a folder (links in it copied as links) or a link, to dst."""
    if os.path.islink(src):
        os.symlink(os.readlink(src), dst)
    elif os.path.isdir(src):
        shutil.copytree(src, dst, symlinks=True)
    else:
        shutil.copy2(src, dst)


def _listing(root):
    """{relative path: sha256 of a file, the target of a link, or None for a folder} of everything under root."""
    if not _is_dir(root):
        return {"": os.readlink(root) if os.path.islink(root) else _sha(root)}
    out = {}
    for folder, dirs, files in os.walk(root):
        for d in dirs:
            p = os.path.join(folder, d)
            out[os.path.relpath(p, root)] = os.readlink(p) if os.path.islink(p) else None
        for f in files:
            p = os.path.join(folder, f)
            out[os.path.relpath(p, root)] = os.readlink(p) if os.path.islink(p) else _sha(p)
    return out


def _relocate(src, dst):
    """src to dst: a rename on one volume. Across volumes: copied beside dst under a hidden name, checked file by file,
    renamed into place; then src is renamed aside (hidden) and deleted. A copy that cannot be made or checked, or a
    source that cannot be taken away, leaves src as it was and no copy."""
    try:
        _rename(src, dst)
        return
    except OSError as e:
        if e.errno != errno.EXDEV:
            raise
    part, gone = _part(dst), _gone(src)
    try:
        _copy_any(src, part)
        if _listing(src) != _listing(part):
            raise OSError(errno.EIO, "the copy did not match the original", src)
        os.rename(part, dst)
    except BaseException:
        if os.path.lexists(part):
            _rm(part)
        raise
    try:
        os.rename(src, gone)
    except BaseException:
        _rm(dst)
        raise
    try:
        _rm(gone)
    except OSError:
        pass  # a hidden leftover beside where it was; the file itself is safe in its new place


class _Journal:
    """Every change of a move, written to <app data>/knowledge-move.journal before it is made (one JSON line each), so
    a move cut short is put back from it at the next start (recover), and one item that fails is put back on the spot
    (undo_to). The old contents of a file it rewrites or removes are kept in knowledge-move.aside/ until it is done.
    Putting back looks at what is on disk, so doing it twice does no harm."""

    def __init__(self, root, backup="", ops=None):
        self.root = root
        self.path = os.path.join(root, JOURNAL)
        self.aside = os.path.join(root, ASIDE)
        self.backup = backup
        self.ops = ops or []
        self.kept = []  # [{name, kept_as, path}]: a moved copy kept beside something made at its old place since
        self._f = None

    @classmethod
    def begin(cls, root, backup):
        j = cls(root, backup)
        os.makedirs(root, exist_ok=True)
        if os.path.lexists(j.path):
            raise SortError("An earlier move's record is still in the app's data folder.")
        j._rewrite()
        return j

    @classmethod
    def load(cls, root):
        path = os.path.join(root, JOURNAL)
        head, ops = {}, []
        with open(path, encoding="utf-8") as f:
            for line in f:
                try:
                    rec = json.loads(line)
                except ValueError:
                    continue  # the last line, cut short when the move was
                if not isinstance(rec, dict):
                    continue
                if rec.get("op") == "begin":
                    head = rec
                elif isinstance(rec, dict) and rec.get("op"):
                    ops.append(rec)
        return cls(root, head.get("backup") or "", ops)

    def _rewrite(self):
        if self._f:
            self._f.close()
        tmp = "%s.%d.tmp" % (self.path, os.getpid())
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(json.dumps({"op": "begin", "backup": self.backup, "at": _now()}, ensure_ascii=False) + "\n")
            for rec in self.ops:
                f.write(json.dumps(rec, ensure_ascii=False) + "\n")
            f.flush()
            os.fsync(f.fileno())
        rbxpaths.replace(tmp, self.path)
        self._f = open(self.path, "a", encoding="utf-8")

    def _log(self, rec):
        self._f.write(json.dumps(rec, ensure_ascii=False) + "\n")
        self._f.flush()
        os.fsync(self._f.fileno())
        self.ops.append(rec)

    def _keep_aside(self, path):
        os.makedirs(self.aside, exist_ok=True)
        aside = os.path.join(self.aside, "%d" % len(self.ops))
        shutil.copy2(path, aside)
        return aside

    # ---- the changes
    def makedirs(self, path):
        missing, p = [], path
        while not os.path.isdir(p):
            missing.append(p)
            parent = os.path.dirname(p)
            if parent == p:
                break
            p = parent
        for p in reversed(missing):
            self._log({"op": "mkdir", "path": p})
            os.mkdir(p)

    def move(self, src, dst):
        if os.path.lexists(dst):
            raise OSError(errno.EEXIST, "There is something there already", dst)
        self.makedirs(os.path.dirname(dst))
        self._log({"op": "move", "src": src, "dst": dst})
        _relocate(src, dst)

    def relink(self, src, dst):
        """A link moved as a link (never followed): made again at dst, pointing where it pointed (a relative one made
        absolute, so it still leads there), then the old one removed."""
        if os.path.lexists(dst):
            raise OSError(errno.EEXIST, "There is something there already", dst)
        self.makedirs(os.path.dirname(dst))
        text = os.readlink(src)
        target = text if os.path.isabs(text) else os.path.normpath(os.path.join(os.path.dirname(src), text))
        self._log({"op": "link", "src": src, "dst": dst, "text": text})
        os.symlink(target, dst, target_is_directory=True)
        os.remove(src)

    def copy(self, src, dst):
        if os.path.lexists(dst):
            raise OSError(errno.EEXIST, "There is something there already", dst)
        self.makedirs(os.path.dirname(dst))
        self._log({"op": "copy", "dst": dst})
        part = _part(dst)
        try:
            shutil.copy2(src, part)
            os.rename(part, dst)
        except BaseException:
            if os.path.lexists(part):
                os.remove(part)
            raise

    def write(self, path, text):
        self.makedirs(os.path.dirname(path))
        aside = self._keep_aside(path) if os.path.isfile(path) else None
        self._log({"op": "write", "path": path, "aside": aside})
        part = _part(path)
        with open(part, "w", encoding="utf-8", newline="") as f:
            f.write(text)
        rbxpaths.replace(part, path)

    def remove(self, path):
        """A file dropped from an old folder (.lock and the like): kept aside until the move is done."""
        aside = self._keep_aside(path)
        self._log({"op": "remove", "path": path, "aside": aside})
        os.remove(path)

    # ---- putting back
    def mark(self):
        return len(self.ops)

    @staticmethod
    def _undo_one(op):
        kind = op["op"]
        if kind == "mkdir":
            try:
                os.rmdir(op["path"])
            except OSError as e:
                if e.errno not in (errno.ENOENT, errno.ENOTEMPTY, errno.EEXIST):
                    raise
        elif kind == "move":
            return _undo_move(op["src"], op["dst"])
        elif kind == "link":
            src, dst = op["src"], op["dst"]
            if not os.path.lexists(src):  # the link where it was first, then the new one goes
                os.makedirs(os.path.dirname(src), exist_ok=True)
                os.symlink(op["text"], src, target_is_directory=True)
            if os.path.islink(dst):
                os.remove(dst)
        elif kind == "copy":
            for p in (_part(op["dst"]), op["dst"]):
                if os.path.lexists(p):
                    os.remove(p)
        elif kind == "write":
            path = op["path"]
            if os.path.lexists(_part(path)):
                os.remove(_part(path))
            if op.get("aside"):
                if os.path.isfile(op["aside"]):
                    _restore(op["aside"], path)
            elif os.path.lexists(path):
                os.remove(path)
        elif kind == "remove":
            if not os.path.lexists(op["path"]) and op.get("aside") and os.path.isfile(op["aside"]):
                _restore(op["aside"], op["path"])

    def undo_to(self, mark):
        """Put back every change after `mark`, newest first. SortError (the journal kept, to try again at the next
        start) naming what could not be put back."""
        failed = []
        for op in reversed(self.ops[mark:]):
            try:
                kept = self._undo_one(op)
                if kept:
                    self.kept.append({"name": os.path.basename(op["src"]), "kept_as": os.path.basename(kept),
                                      "path": kept})
            except OSError as e:
                failed.append("%s (%s)" % (op.get("dst") or op.get("path") or "", e.strerror or e))
        if failed:
            raise SortError("Some of the move could not be put back, and Fridae will try again at the next start: "
                            + "; ".join(failed[:5]) + (" and %d more" % (len(failed) - 5) if len(failed) > 5 else ""))
        self.ops = self.ops[:mark]
        self._rewrite()

    def close(self):
        """The journal's open file let go (kept on disk). Windows will not replace or remove a file still open."""
        if self._f:
            self._f.close()
            self._f = None

    def done(self):
        """The move is finished (or wholly put back): the journal and the kept-aside contents go."""
        self.close()
        import glob
        for p in [self.path] + glob.glob(glob.escape(self.path) + ".*tmp"):
            if os.path.lexists(p):
                os.remove(p)
        shutil.rmtree(self.aside, ignore_errors=True)


def _undo_move(src, dst):
    """A move put back, whatever point it reached. A copy is renamed into place only once it is whole and checked, and
    only then is the original renamed aside (_gone) to be deleted; so where dst is, it is complete, and it is what is
    kept (moved back to src); an original renamed aside may be half deleted and is never brought back while dst is
    there. Half-made copies (_part) and what is left of an original or a copy being deleted (_gone) go.
    Something at src again beside dst is the same thing (a copy not yet taken away: dst goes) or something a writer
    made there since (the old folders are still in use until the move is made): then dst is kept too, beside it
    under a free name, which is returned (None otherwise)."""
    kept = None
    for leftover in (_part(dst), _part(src)):
        if os.path.lexists(leftover):
            _rm(leftover)
    if os.path.lexists(dst):
        if os.path.lexists(src):
            if _listing(src) == _listing(dst):
                _rm(dst)  # src is whole and the same: untouched, or the copy brought back and checked
            else:
                kept = _free_beside(src)
                _relocate(dst, kept)
        else:
            os.makedirs(os.path.dirname(src), exist_ok=True)
            _relocate(dst, src)
    elif not os.path.lexists(src) and os.path.lexists(_gone(src)):
        os.rename(_gone(src), src)  # nothing else is left of it (never so while the move's own steps ran)
    for leftover in (_gone(src), _gone(dst)):
        if os.path.lexists(leftover) and os.path.lexists(src):
            _rm(leftover)
    return kept


def _free_beside(path):
    """A free name beside `path`: 'House rules 2.md' for a file, 'skill-2' for a folder (as a clash is named)."""
    folder, name = os.path.split(path)
    if not _is_dir(path):
        return _free_file(folder, name)
    n = 2
    while os.path.lexists(os.path.join(folder, "%s-%d" % (name, n))):
        n += 1
    return os.path.join(folder, "%s-%d" % (name, n))


def _restore(aside, path):
    """A kept-aside file back in its place, whole or not at all."""
    part = _part(path)
    shutil.copy2(aside, part)
    rbxpaths.replace(part, path)


def recover(backup_root, kept=None):
    """A move cut short (its journal is still there) put back. Its backup is kept. SortError when something could
    not be put back (the journal stays for next time). A moved copy kept beside something made at its old place
    since is added to `kept` ({name, kept_as, path})."""
    if not os.path.lexists(os.path.join(backup_root, JOURNAL)):
        return False
    j = _Journal.load(backup_root)
    try:
        j.undo_to(0)
    finally:
        j.close()
        if kept is not None:
            kept.extend(j.kept)
    j.done()
    return True


DONE_MARK = "done.json"   # in a backup whose move finished
KEEP_BACKUPS, KEEP_DAYS = 3, 30


def prune_backups(backup_root, now=None):
    """Old backups of moves that finished go: one is removed only when it is neither among the KEEP_BACKUPS newest
    finished ones nor younger than KEEP_DAYS days. A backup of a move that failed or was put back is never removed."""
    folder = os.path.join(backup_root, "backups")
    done = []
    for n in _listdir(folder):
        p = os.path.join(folder, n)
        mark = os.path.join(p, DONE_MARK)
        if n.startswith("knowledge-move-") and _is_dir(p) and os.path.isfile(mark):
            done.append((os.stat(mark).st_mtime, p))
    done.sort(reverse=True)
    now = time.time() if now is None else now
    for at, p in done[KEEP_BACKUPS:]:
        if now - at > KEEP_DAYS * 86400:
            shutil.rmtree(p, ignore_errors=True)


# ------------------------------------------------------------------ locks
@contextlib.contextmanager
def _app_lock(root):
    """The one move at a time: an exclusive lock on <app data>/knowledge-move.lock, freed by the system when the app
    stops. Yields False when another copy of the app holds it."""
    os.makedirs(root, exist_ok=True)
    f = open(os.path.join(root, APP_LOCK), "a+")
    try:
        try:
            try:
                import fcntl
                fcntl.flock(f.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            except ImportError:
                import msvcrt
                f.seek(0)
                msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            yield False
            return
        yield True
    finally:
        f.close()


class _Held:
    """The library's and the notes' own lock files (<folder>/.lock, taken as rbxskills._locked and rbxnotes._locked
    take them) held for the whole move, touched every LOCK_BEAT seconds so their writers never take them over as
    stale. A lock a writer holds is waited for (LOCK_WAIT), then the move gives up for now (SortError)."""

    def __init__(self, folders):
        self.folders = folders
        self.held = []   # (path, what we wrote in it)
        self.stop = threading.Event()
        self.beat = None

    def __enter__(self):
        try:
            for d in self.folders:
                self._take(os.path.join(d, ".lock"))
        except BaseException:
            self._free()
            raise
        self.beat = threading.Thread(target=self._touch, daemon=True)
        self.beat.start()
        return self

    def _take(self, path):
        """The lock, with this process's pid and a random token in it: one whose process has stopped is taken over at
        once, one naming no process once it is LOCK_STALE old, one whose process runs never (rbxpaths.wait_lock)."""
        busy = SortError("Another task is changing the skills or notes; the move waits for the next start.")
        self.held.append((path, rbxpaths.wait_lock(path, LOCK_WAIT, LOCK_STALE, busy)))

    def _touch(self):
        while not self.stop.wait(LOCK_BEAT):
            for p, _ in self.held:
                try:
                    os.utime(p)
                except OSError:
                    pass

    def _free(self):
        self.stop.set()
        if self.beat:
            self.beat.join()
        for p, mine in self.held:
            rbxpaths.free_lock(p, mine)  # only while it is still ours
        self.held = []

    def __exit__(self, *exc):
        self._free()


# ------------------------------------------------------------------ what there is to do
def old_dirs(home=None):
    home = home or rbxpaths.HOME_DIR
    return os.path.join(home, "skills"), os.path.join(home, "notes")


def roblox_projects():
    """[(path, name)] of the known projects that are Roblox games and are there."""
    out = []
    for p in cats._config_projects():
        path = p["path"]
        if os.path.isdir(path) and cats.is_roblox(path):
            out.append((path, cats.project_name(path)))
    return out


def state(root=None):
    data = rbxpaths.read_json(os.path.join(cats.state_dir(root), cats.SORTED_FILE))
    return data if isinstance(data, dict) else {}


def _never(path):
    return False


def _ours(name):
    return name in DROP or name.startswith(OURS)


def _category_skills(src, skip):
    """The skill folders of an earlier <Category>/Skills/ folder."""
    sk = os.path.join(src, cats.SKILLS)
    if not _is_dir(sk):
        return []
    return [os.path.join(sk, n) for n in _listdir(sk) if not n.startswith(".") and _is_dir(os.path.join(sk, n))
            and os.path.isfile(os.path.join(sk, n, "SKILL.md")) and not skip(os.path.join(sk, n))]


def _movable_children(d, skip):
    return [os.path.join(d, n) for n in _listdir(d) if not _ours(n) and not os.path.islink(os.path.join(d, n))
            and not skip(os.path.join(d, n))]


def _skill_entry(src, skip):
    """What the move does with one entry of the old skill library: "decisions", "state" (.incoming or .replaced, with
    something in them), "drop" (another dot-file: deleted, kept in the backup), "skill", "category" (an earlier
    <Category>/ folder with skills in its Skills/); None: it is left where it is (a link, a dot-folder, a folder
    without a skill, a file that is not a dot-file)."""
    name = os.path.basename(src)
    if _ours(name) or skip(src):
        return None
    if os.path.islink(src):  # a linked skill moves as a link; any other link stays
        return "link" if not name.startswith(".") and os.path.isfile(os.path.join(src, "SKILL.md")) else None
    if name == ".decisions.json" and os.path.isfile(src):
        return "decisions"
    if name in (".incoming", ".replaced"):
        return "state" if _is_dir(src) and _movable_children(src, skip) else None
    if name.startswith("."):
        return "drop" if os.path.isfile(src) else None
    if not _is_dir(src):
        return None
    if os.path.isfile(os.path.join(src, "SKILL.md")):
        return "skill"
    return "category" if _category_skills(src, skip) else None


def _note_entry(src, know, skip):
    """What the move does with one entry of the old notes folder: "rules", "top" (the lessons file, superseded.json),
    "bin" (.trash, upkeep: their contents), "drop" (another dot-file), "note", "folder", "file"; None: left where it is
    (a link, a dot-folder such as .obsidian/, an empty folder)."""
    name = os.path.basename(src)
    if _ours(name) or os.path.islink(src) or skip(src):
        return None
    if name == cats.RULES_NAME and os.path.isfile(src):
        return "rules"
    if name in (cats.LESSONS_NAME, cats.SIDECAR) and os.path.isfile(src) and not os.path.lexists(os.path.join(know, name)):
        return "top"
    if name in (".trash", "upkeep") and _is_dir(src):
        return "bin" if _movable_children(src, skip) else None
    if name.startswith("."):
        return "drop" if os.path.isfile(src) else None
    if os.path.isfile(src):
        return "note" if name.lower().endswith(".md") else "file"
    if _is_dir(src):
        return "folder" if _listdir(src) else None
    return None


def _game_entries(project, skip):
    src = os.path.join(project, ".fridae", "notes")
    if not _is_dir(src):
        return []
    return [p for p in _movable_children(src, skip) if os.path.basename(p) != README]


def _plan(home, projects, know):
    """What the move does now. An item it could not move before is in it again: it is tried at every start (and only
    it is backed up again)."""
    skills_dir, notes_dir = old_dirs(home)
    skip = _never
    skills, notes, games = [], [], []
    for n in _listdir(skills_dir):
        p = os.path.join(skills_dir, n)
        kind = _skill_entry(p, skip)
        if kind:
            skills.append((p, kind))
    for n in _listdir(notes_dir):
        p = os.path.join(notes_dir, n)
        kind = _note_entry(p, know, skip)
        if kind:
            notes.append((p, kind))
    for project, name in (roblox_projects() if projects is None else projects):
        kids = _game_entries(project, skip)
        if kids:
            games.append((project, name, kids))
    return {"skills": skills, "notes": notes, "games": games, "skip": skip}


def loose(home=None, projects=None):
    """What waits in the old places: {"skills": [entries of the old library], "notes": [entries of the old notes
    folder], "games": [(project, name)]}, each only what the move would move (empty lists: nothing to move)."""
    plan = _plan(home or rbxpaths.HOME_DIR, projects, rbxpaths.knowledge_dir())
    return {"skills": [p for p, _ in plan["skills"]], "notes": [p for p, _ in plan["notes"]],
            "games": [(p, n) for p, n, _ in plan["games"]]}


# ------------------------------------------------------------------ the move
def migrate(backup_root, home=None, projects=None, kit=None):
    """Move the old folders into Knowledge and copy the app's shipped notes and skills in once (see the module's text).
    backup_root: the app's own data folder (the backup, the journal, the lock). Returns {ran, skills, notes, games,
    categories, clashes, left, shipped: {notes, skills}, backup, message, relayout}; {ran: False} when there was
    nothing to do ({ran: False, busy: True} when another copy of the app is moving). Raises SortError, with everything
    put back, when the move as a whole cannot go on."""
    home = home or rbxpaths.HOME_DIR
    know = rbxpaths.knowledge_dir()
    kit = kit or rbxpaths.KIT
    with _app_lock(backup_root) as mine:
        if not mine:
            return {"ran": False, "busy": True}
        kept = []
        recover(backup_root, kept)
        kept = [{"kind": "put back", "name": k["name"], "kept_as": k["kept_as"], "category": "",
                 "path": k["path"]} for k in kept]
        if not _plan_needed(home, projects, know):
            return {"ran": False, "clashes": kept} if kept else {"ran": False}
        os.makedirs(know, exist_ok=True)
        try:
            with _Held([know] + [d for d in old_dirs(home) if _is_dir(d)]):
                out = _migrate(backup_root, home, projects, know, kit)
        except SortError as e:
            if "Another task" in str(e):
                return {"ran": False, "busy": True, "error": str(e)}
            raise
    if not out["ran"]:
        return dict(out, clashes=kept) if kept else out
    out["clashes"] = kept + out["clashes"]
    for d in old_dirs(home):
        _remove_if_empty(d)
    try:
        import rbxvaultsync
        out["relayout"] = rbxvaultsync.relayout(know)
    except Exception as e:  # the old vault layout stays as it was; it is read as it is
        out["relayout"] = {"error": str(e)}
    out["message"] = message(out)
    return out


def _plan_needed(home, projects, know):
    plan = _plan(home, projects, know)
    return plan["skills"] or plan["notes"] or plan["games"] or _copy_wanted(state(know)) or _mark_wanted(state(know))


def _copy_wanted(st):
    """Whether the shipped copy runs now: only once the user chose Fridae's vault (rbxpaths.vault_mode), and only when
    it has not run yet, or the last record is own mode's (switching back copies again, never over a file there is).
    While the choice is unset the copy is held (the guides are read from inside the app meanwhile)."""
    if rbxpaths.vault_mode() != "fridae":
        return False
    return not st.get("shipped") or st.get("mode") == "own"


def _mark_wanted(st):
    return rbxpaths.vault_mode() == "own" and not (st.get("shipped") is True and st.get("mode") == "own")


def own_mode_mark(know=None):
    """The user started their own vault: sorted.json says shipped: true, mode: "own" (so the copy never runs), and
    shipped.json is empty (nothing in Knowledge is Fridae's). Whatever else sorted.json held is kept."""
    know = know or rbxpaths.knowledge_dir()
    st = state(know)
    rec = dict(st, shipped=True, mode="own", version=rbxpaths.VERSION)
    os.makedirs(cats.state_dir(know), exist_ok=True)
    rbxpaths.write_json(os.path.join(cats.state_dir(know), cats.SORTED_FILE), rec, ensure_ascii=False, indent=1)
    rbxpaths.write_json(os.path.join(cats.state_dir(know), cats.SHIPPED_FILE),
                        {"version": rbxpaths.VERSION, "made": _now(), "files": {}, "skills": {}},
                        ensure_ascii=False, indent=1)
    return rec


def copy_shipped_now(backup, home=None, projects=None, kit=None):
    """The held shipped copy, run now that the user chose Fridae's vault (vault_mode.rs runs it through `rbx skills
    sort`, which comes here by way of migrate). Never over a file there is. {notes, skills, left, ran}."""
    out = migrate(backup, home=home, projects=projects, kit=kit)
    shipped = out.get("shipped") or {"notes": 0, "skills": 0}
    return {"ran": bool(out.get("ran")), "notes": shipped.get("notes", 0), "skills": shipped.get("skills", 0),
            "left": out.get("left") or [], "busy": bool(out.get("busy"))}


def _migrate(backup_root, home, projects, know, kit):
    plan = _plan(home, projects, know)
    st = state(know)
    if _mark_wanted(st):
        st = own_mode_mark(know)
    copy_shipped = _copy_wanted(st)
    if not (plan["skills"] or plan["notes"] or plan["games"] or copy_shipped):
        return {"ran": False}
    backup = _backup(backup_root, time.strftime("%Y-%m-%d-%H%M%S"), home, plan) if (
        plan["skills"] or plan["notes"] or plan["games"]) else ""
    out = {"ran": True, "skills": 0, "notes": 0, "games": 0, "categories": 0, "clashes": [], "left": [],
           "backup": backup, "shipped": {"notes": 0, "skills": 0}, "message": "", "relayout": None}
    used, moved = set(), []
    j = _Journal.begin(backup_root, backup)
    try:
        j.makedirs(know)
        manifest = cats.shipped(know)
        if copy_shipped and st.get("mode") == "own":  # back from own mode: what is in Knowledge now is the user's
            manifest = {"version": "", "made": "", "files": {}, "skills": {}}
        if copy_shipped:  # first, so the notes moved next find the sections they fit
            _copy_shipped(j, kit, know, out, manifest, _waiting_skill_names(plan["skills"], plan["skip"]))
        _move_skills(j, know, plan["skills"], plan["skip"], out, used, moved)
        _move_notes(j, know, plan["notes"], plan["skip"], out, used, moved)
        for project, name, kids in plan["games"]:
            _move_game(j, know, project, name, kids, out, moved)
        _rewrite_decisions(j, know, moved)
        left = {x["path"]: {"reason": x["reason"], "at": _now()} for x in out["left"]}
        rec = dict({k: v for k, v in st.items() if not (copy_shipped and k == "mode")},
                   shipped=bool(st.get("shipped") or copy_shipped), version=rbxpaths.VERSION, left=left,
                   runs=(st.get("runs") if isinstance(st.get("runs"), list) else [])[-9:] + [
                       {"at": _now(), "skills": out["skills"], "notes": out["notes"], "games": out["games"],
                        "clashes": out["clashes"], "left": out["left"], "backup": backup}])
        j.write(os.path.join(cats.state_dir(know), cats.SORTED_FILE), json.dumps(rec, ensure_ascii=False, indent=1) + "\n")
        if copy_shipped:
            j.write(os.path.join(cats.state_dir(know), cats.SHIPPED_FILE),
                    json.dumps(manifest, ensure_ascii=False, indent=1) + "\n")
    except BaseException as e:
        try:
            j.undo_to(0)
        except SortError as u:
            j.close()  # kept for the next start, which must be able to rewrite it
            raise SortError("The move into Knowledge stopped (%s). %s" % (e, u)) from e
        j.done()  # (its backup is kept)
        if isinstance(e, Exception):
            raise SortError("Nothing was moved: %s" % e) from e
        raise
    j.done()
    if backup:
        try:
            with open(os.path.join(backup, DONE_MARK), "w", encoding="utf-8") as f:
                json.dump({"at": _now(), "skills": out["skills"], "notes": out["notes"], "games": out["games"]}, f)
            prune_backups(backup_root)
        except OSError:
            pass  # an unmarked backup is only ever kept
    out["categories"] = len(used)
    return out


def _item(j, out, path, fn):
    """One item (a skill, a note, a game's file, a shipped file): done whole, or put back and left where it was,
    reported in out["left"]. True when it was done."""
    mark = j.mark()
    try:
        fn()
        return True
    except Exception as e:
        j.undo_to(mark)  # a SortError here stops the whole move, which puts everything back
        out["left"].append({"path": path, "reason": (getattr(e, "strerror", None) or str(e) or type(e).__name__)})
        return False


def message(out):
    parts = []
    if out["skills"] or out["notes"]:
        parts.append("Sorted %d skill%s and %d note%s into %d categor%s." % (
            out["skills"], "" if out["skills"] == 1 else "s", out["notes"], "" if out["notes"] == 1 else "s",
            out["categories"], "y" if out["categories"] == 1 else "ies"))
    if out["games"]:
        parts.append("Moved the notes of %d game%s into Roblox › Games." % (out["games"], "" if out["games"] == 1 else "s"))
    if out["shipped"]["notes"] or out["shipped"]["skills"]:
        parts.append("Copied %d notes and %d skills from the app into Knowledge." % (
            out["shipped"]["notes"], out["shipped"]["skills"]))
    if out["clashes"]:
        parts.append("%d name%s clashed: both copies were kept." % (len(out["clashes"]), "" if len(out["clashes"]) == 1 else "s"))
    if out.get("left"):
        n = len(out["left"])
        parts.append("%d item%s could not be moved and stayed where %s." % (n, "" if n == 1 else "s",
                                                                          "it was" if n == 1 else "they were"))
    return " ".join(parts)


def _free_file(folder, name):
    """folder/name, or 'stem 2.ext', 'stem 3.ext'... when taken."""
    stem, ext = os.path.splitext(name)
    path, n = os.path.join(folder, name), 2
    while os.path.lexists(path):
        path, n = os.path.join(folder, "%s %d%s" % (stem, n, ext)), n + 1
    return path


def _front_desc(skill_dir):
    try:
        with open(os.path.join(skill_dir, "SKILL.md"), encoding="utf-8", errors="replace") as f:
            head = f.read(8000)
    except OSError:
        return ""
    m = re.search(r"^description:[ \t]*(.*)$", head, re.M)
    return m.group(1).strip().strip("'\"") if m else ""


def _note_text(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read(4000)
    except OSError:
        return ""


def _owner_app(skill_dir):
    try:
        with open(os.path.join(skill_dir, "SKILL.md"), encoding="utf-8", errors="replace") as f:
            head = f.read(8000)
    except OSError:
        return False
    m = re.match(r"^﻿?---\r?\n(.*?)\r?\n---", head, re.S)
    return bool(m and re.search(r"^owner:[ \t]*['\"]?app['\"]?[ \t]*$", m.group(1), re.M))


def _backup(backup_root, stamp, home, plan):
    """Copy what will move to <backup_root>/backups/knowledge-move-<stamp>/ (links copied as links): each item of the
    old library and notes folder that moves now, and each game's notes that move in games/<game>/ (a number added when
    two games share a name).
    SortError when it cannot: then nothing has moved, and the half-made backup is removed."""
    dest, n = os.path.join(backup_root, "backups", "knowledge-move-" + stamp), 2
    while os.path.lexists(dest):
        dest, n = os.path.join(backup_root, "backups", "knowledge-move-%s-%d" % (stamp, n)), n + 1
    try:
        os.makedirs(dest)
        for key in ("skills", "notes"):
            for src, _ in plan[key]:
                os.makedirs(os.path.join(dest, key), exist_ok=True)
                _copy_any(src, os.path.join(dest, key, os.path.basename(src)))
        for project, name, kids in plan["games"]:
            game = _free_file(os.path.join(dest, "games"), cats.safe_name(name) or "game")
            os.makedirs(os.path.join(game, "notes"))
            for kid in kids:
                _copy_any(kid, os.path.join(game, "notes", os.path.basename(kid)))
            with open(os.path.join(game, "project.txt"), "w", encoding="utf-8") as f:
                f.write(project + "\n")
    except (OSError, shutil.Error) as e:
        shutil.rmtree(dest, ignore_errors=True)
        raise SortError("Nothing was moved: the backup could not be made (%s)." % e) from e
    return dest


def _move_skills(j, know, entries, skip, out, used, moved):
    """Each skill folder of the old library to its category's Skills folder (a folder already in a category,
    <Category>/Skills/<skill>, keeps its category). The library's own state (.decisions.json, .incoming, .replaced)
    moves to the top of Knowledge."""
    for src, kind in entries:
        name = os.path.basename(src)
        if kind == "decisions":
            _item(j, out, src, lambda: _merge_decisions(j, src, os.path.join(know, name)))
        elif kind == "state":
            for child in _movable_children(src, skip):
                def one(child=child):
                    dst = _free_file(os.path.join(know, name), os.path.basename(child))
                    j.move(child, dst)
                    moved.append((child, dst))
                _item(j, out, child, one)
        elif kind == "drop":
            _item(j, out, src, lambda: j.remove(src))
        elif kind == "skill":
            _item(j, out, src, lambda: _one_skill(j, know, src, cats.choose(name, _front_desc(src)), out, used, moved))
        elif kind == "link":
            _item(j, out, src, lambda: _one_skill(j, know, src, cats.choose(name, _front_desc(src)), out, used, moved,
                                                  link=True))
        elif kind == "category":
            for d in _category_skills(src, skip):
                _item(j, out, d, lambda d=d: _one_skill(j, know, d, name, out, used, moved))
            _prune_empty(src)


def _one_skill(j, know, src, category, out, used, moved, link=False):
    name = os.path.basename(src)
    dst = os.path.join(know, category, cats.SKILLS, name)
    clash = name.casefold() in cats.skill_names(know) or os.path.lexists(dst)
    if clash:
        dst = cats.free_skill_dir(know, category, name)
    if link:
        j.relink(src, dst)
    else:
        j.move(src, dst)
    moved.append((src, dst))
    if clash:
        out["clashes"].append({"kind": "skill", "name": name, "kept_as": os.path.basename(dst), "category": category})
    out["skills"] += 1
    used.add(category)


def _merge_decisions(j, src, dst):
    mine = rbxpaths.read_json(src)
    have = rbxpaths.read_json(dst)
    have = have if isinstance(have, list) else []
    ids = {d.get("id") for d in have if isinstance(d, dict)}
    merged = have + [d for d in (mine if isinstance(mine, list) else []) if isinstance(d, dict) and d.get("id") not in ids]
    j.write(dst, json.dumps(merged, ensure_ascii=False, indent=1) + "\n")
    j.remove(src)


def merged_rules(have, old):
    """Knowledge's House rules with the old file's text added under RULES_HEADING: every line of it that Knowledge's
    lacks (headings, prose and rules alike), in its order; `have` as it was when nothing is new."""
    seen = {l.strip() for l in have.splitlines() if l.strip()}
    keep = [l.rstrip() for l in old.splitlines() if not l.strip() or l.strip() not in seen]
    text = re.sub(r"\n{3,}", "\n\n", "\n".join(keep)).strip("\n")
    if not text.strip():
        return have
    return have.rstrip("\n") + "\n\n" + RULES_HEADING + "\n\n" + text + "\n"


def _merge_rules(j, src, dst):
    """The old House rules into Knowledge's: moved when Knowledge has none, else its text added (merged_rules)."""
    if not os.path.exists(dst):
        j.move(src, dst)
        return
    with open(src, encoding="utf-8", errors="replace") as f:
        old = f.read()
    with open(dst, encoding="utf-8", errors="replace") as f:
        have = f.read()
    new = merged_rules(have, old)
    if new != have:
        j.write(dst, new)
    j.remove(src)


def _move_notes(j, know, entries, skip, out, used, moved):
    """Each note of the old notes folder into its category (and the section that fits it); House rules, the old
    lessons file and superseded.json to the top of Knowledge; the trash and the upkeep reports to hidden folders."""
    for src, kind in entries:
        name = os.path.basename(src)
        if kind == "rules":
            _item(j, out, src, lambda: _merge_rules(j, src, os.path.join(know, name)))
        elif kind == "top":
            _item(j, out, src, lambda: j.move(src, os.path.join(know, name)))
        elif kind == "bin":
            target = os.path.join(know, ".trash" if name == ".trash" else ".upkeep")
            for child in _movable_children(src, skip):
                _item(j, out, child, lambda child=child: j.move(child, _free_file(target, os.path.basename(child))))
        elif kind == "drop":
            _item(j, out, src, lambda: j.remove(src))
        elif kind == "note":
            _item(j, out, src, lambda: _one_note(j, know, src, out, used, moved))
        elif kind == "folder":
            _item(j, out, src, lambda: _one_folder(j, know, src, out, used, moved))
        elif kind == "file":  # a picture or other file beside the notes: to Other, kept
            _item(j, out, src, lambda: j.move(src, _free_file(os.path.join(know, cats.OTHER), name)))


def _one_note(j, know, src, out, used, moved):
    name = os.path.basename(src)
    title = name[:-3]
    text = _note_text(src)
    category = cats.choose(title, text)
    cat_dir = os.path.join(know, category)
    section = cats.choose_section(cat_dir, title, text)
    dst = _free_file(os.path.join(cat_dir, section) if section else cat_dir, name)
    j.move(src, dst)
    moved.append((src, dst))
    if os.path.basename(dst) != name:
        out["clashes"].append({"kind": "note", "name": title, "kept_as": os.path.basename(dst)[:-3], "category": category})
    out["notes"] += 1
    used.add(category)


def _one_folder(j, know, src, out, used, moved):
    """A folder of the user's own, or an earlier category folder: kept whole in its category (merged into one there
    is, entry by entry, never over one)."""
    name = os.path.basename(src)
    category = name if cats.key(name) in {cats.key(c) for c in cats.existing(know)} else cats.choose(name)
    dst = os.path.join(know, category) if category == name else os.path.join(know, category, name)
    if os.path.lexists(dst):
        pairs = [(os.path.join(src, c), _free_file(dst, c)) for c in _listdir(src) if not _ours(c)]
    else:
        pairs = [(src, dst)]
    n = 0
    for a, b in pairs:
        j.move(a, b)
        moved.append((a, b))     # recorded at once, so a failure part way still has the earlier moves to undo
        n += sum(1 for _, _, fs in os.walk(b) for f in fs if f.endswith(".md")) if _is_dir(b) else int(b.endswith(".md"))
    _prune_empty(src)
    out["notes"] += n
    if n:
        used.add(category)


def _move_game(j, know, project, name, kids, out, moved):
    """A Roblox game's notes into Knowledge/Roblox/Games/<its folder>, file by file; the game counts once a file moved,
    and only then is a README left where they were."""
    folder = cats.game_folder(project, name, know, save=False)
    key = cats.path_key(project)
    have = cats.games(know)
    if have.get(key) != folder:
        have[key] = folder
        j.write(os.path.join(cats.state_dir(know), cats.GAMES_FILE), json.dumps(have, ensure_ascii=False, indent=1) + "\n")
    dst = os.path.join(know, cats.ROBLOX, cats.GAMES, folder)
    n = 0
    for a in kids:
        def one(a=a):
            child = os.path.basename(a)
            b = _free_file(dst, child)
            j.move(a, b)
            moved.append((a, b))
            if os.path.basename(b) != child:
                out["clashes"].append({"kind": "game note", "name": child, "kept_as": os.path.basename(b), "category": "Roblox"})
        n += _item(j, out, a, one)
    if not n:
        return
    mark = j.mark()
    try:
        j.write(os.path.join(project, ".fridae", "notes", README), README_TEXT % dst)
    except OSError:
        j.undo_to(mark)  # the notes moved; only the pointer to them is missing
    out["games"] += 1


def _waiting_skill_names(entries, skip):
    """{casefolded name} of the skills waiting in the old library (flat, or in an earlier category folder)."""
    out = set()
    for src, kind in entries:
        if kind in ("skill", "link"):
            out.add(os.path.basename(src).casefold())
        elif kind == "category":
            out.update(os.path.basename(d).casefold() for d in _category_skills(src, skip))
    return out


def _copy_shipped(j, kit, know, out, manifest, mine=()):
    """The app's vault/<Category>/ for every category but Fridae: its notes (not _tools/ or _data/, the code's data;
    Roblox's LICENSE.md as CREDITS.md) and its skills that are not app-owned, copied where nothing is yet, each file
    (each skill) whole or not at all. A skill of the user's by that name (in Knowledge, or `mine`: waiting in the old
    library) supersedes the app's: not copied."""
    vault = os.path.join(kit, "vault")
    taken = dict(cats.skill_names(know), **{n: "" for n in mine})
    manifest.update(version=rbxpaths.VERSION, made=_now())
    for cat in _listdir(vault):
        src_cat = os.path.join(vault, cat)
        if cat.startswith((".", "_")) or cat == cats.FRIDAE or not _is_dir(src_cat):
            continue
        for folder, dirs, files in os.walk(src_cat):
            rel = os.path.relpath(folder, src_cat)
            dirs[:] = sorted(d for d in dirs if not d.startswith((".", "_")) and not (rel == "." and d == cats.SKILLS)
                             and not os.path.islink(os.path.join(folder, d)))
            for f in sorted(files):
                if f.startswith(".") or os.path.islink(os.path.join(folder, f)):
                    continue
                name = "CREDITS.md" if (rel == "." and f == "LICENSE.md") else f
                rel_path = os.path.normpath(os.path.join(cat, rel, name)).replace(os.sep, "/")
                dst = os.path.join(know, *rel_path.split("/"))
                if os.path.lexists(dst):
                    continue

                def one(src=os.path.join(folder, f), dst=dst, rel_path=rel_path, note=f.lower().endswith(".md")):
                    j.copy(src, dst)
                    manifest["files"][rel_path] = _sha(dst)
                    if note:
                        out["shipped"]["notes"] += 1
                _item(j, out, os.path.join(folder, f), one)
        skills = os.path.join(src_cat, cats.SKILLS)
        for n in _listdir(skills):
            s = os.path.join(skills, n)
            if n.startswith(".") or os.path.islink(s):
                continue
            if os.path.isfile(s):  # the licences beside the skills
                dst = os.path.join(know, cat, cats.SKILLS, n)
                if not os.path.lexists(dst):
                    def lic(s=s, dst=dst, key="%s/%s/%s" % (cat, cats.SKILLS, n)):
                        j.copy(s, dst)
                        manifest["files"][key] = _sha(dst)
                    _item(j, out, s, lic)
                continue
            if not os.path.isfile(os.path.join(s, "SKILL.md")) or _owner_app(s) or n.casefold() in taken:
                continue  # app-owned skills stay the app's; a user's skill of that name already supersedes it
            dst_dir = os.path.join(know, cat, cats.SKILLS, n)
            if os.path.lexists(dst_dir):
                continue

            def whole(s=s, n=n, cat=cat, dst_dir=dst_dir):
                files = {}
                for folder, dirs, fs in os.walk(s):
                    dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d not in ("__pycache__", "node_modules"))
                    for f in sorted(fs):
                        if f.startswith(".") or os.path.islink(os.path.join(folder, f)):
                            continue
                        rel = os.path.relpath(os.path.join(folder, f), s)
                        dst = os.path.join(dst_dir, rel)
                        j.copy(os.path.join(folder, f), dst)
                        files["%s/%s/%s/%s" % (cat, cats.SKILLS, n, rel.replace(os.sep, "/"))] = _sha(dst)
                import rbxskills
                manifest["files"].update(files)
                manifest["skills"]["%s/%s/%s" % (cat, cats.SKILLS, n)] = rbxskills.folder_hash(dst_dir)
                taken[n.casefold()] = dst_dir
                out["shipped"]["skills"] += 1
            _item(j, out, s, whole)


def _rewrite_decisions(j, know, moved):
    """The open decisions name skill folders and note files by path: the moved ones get their new paths."""
    path = os.path.join(know, ".decisions.json")
    decs = rbxpaths.read_json(path)
    if not isinstance(decs, list) or not moved:
        return
    changed = False
    for d in decs:
        if not isinstance(d, dict):
            continue
        for k in ("a_dir", "b_dir"):
            v = d.get(k)
            if not isinstance(v, str):
                continue
            for src, dst in moved:
                if v == src or v.startswith(src + os.sep):
                    d[k] = dst + v[len(src):]
                    changed = True
                    break
    if changed:
        j.write(path, json.dumps(decs, ensure_ascii=False, indent=1) + "\n")


def _holds_something(d):
    """Whether a folder holds anything of the user's: a file not in DROP, or a link (never followed, never removed)."""
    for folder, dirs, files in os.walk(d):
        if any(os.path.islink(os.path.join(folder, x)) for x in dirs):
            return True
        if any(f not in DROP for f in files):
            return True
    return False


def _prune_empty(d):
    """A folder the move emptied (an earlier category folder) goes, when nothing of the user's is left in it."""
    if _is_dir(d) and not _holds_something(d):
        shutil.rmtree(d, ignore_errors=True)


def _remove_if_empty(d):
    """An old folder goes once nothing of the user's is left in it (only files of DROP, empty folders)."""
    _prune_empty(d)
