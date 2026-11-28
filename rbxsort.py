"""The one-time move into Knowledge: the user's skill library (<home>/skills) and notes (<home>/notes), and each
Roblox game's notes (<game>/.fridae/notes), go into the one Knowledge folder, sorted by category (rbxcategories), and
the app's shipped notes and skills are copied in once so the folders match the Knowledge map.

  <home>/skills/<skill>/            -> Knowledge/<Category>/Skills/<skill>/
  <home>/notes/<note>.md            -> Knowledge/<Category>/[<Section>/]<note>.md
  <home>/notes/House rules.md       -> Knowledge/House rules.md (merged with one there is)
  <game>/.fridae/notes/*            -> Knowledge/Roblox/Games/<Game>/* (a README.txt left behind says where)
  the app's vault/<Category>/...    -> copied to Knowledge/<Category>/... (never over a file there is; not Fridae's
                                       own instructions, not its app-owned skills), recorded in .fridae-vault/shipped.json

Safety: everything that moves is copied to a dated backup in the app's own data folder first (never in Documents);
nothing is ever overwritten (a clash keeps both and is reported); a failure part way puts everything back. It runs
when the app starts (`rbx skills sort --backup <folder>`): the shipped copy once, the moves again only when something
new turned up in the old folders. Its answer's `message` is the line Setup shows once.
"""
import hashlib
import json
import os
import re
import shutil
import time

import rbxcategories as cats
import rbxpaths

DROP = {".lock", ".imported", ".DS_Store", "Thumbs.db", "desktop.ini"}   # what the old folders may hold that is not kept
README = "README.txt"
README_TEXT = ("The notes for this game moved to Fridae's Knowledge folder:\n\n  %s\n\nThey are read from there now, "
               "for this game's chats only. This folder is no longer used.\n")


def _now():
    return time.strftime("%Y-%m-%dT%H:%M:%S")


def _listdir(d):
    try:
        return sorted(os.listdir(d))
    except OSError:
        return []


def _is_dir(p):
    return os.path.isdir(p) and not os.path.islink(p)


class _Journal:
    """What the move did, to put back in reverse order when something fails."""

    def __init__(self):
        self.ops = []

    def move(self, src, dst):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        if os.path.lexists(dst):
            raise OSError("%s is there already" % dst)
        shutil.move(src, dst)
        self.ops.append(("move", src, dst))

    def copy(self, src, dst):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        if os.path.lexists(dst):
            raise OSError("%s is there already" % dst)
        shutil.copy2(src, dst)
        self.ops.append(("copy", src, dst))

    def write(self, path, text):
        old = None
        if os.path.isfile(path):
            with open(path, "rb") as f:
                old = f.read()
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path + ".tmp", "w", encoding="utf-8", newline="") as f:
            f.write(text)
        rbxpaths.replace(path + ".tmp", path)
        self.ops.append(("write", path, old))

    def remove(self, path):
        """A file dropped from an old folder (.lock and the like): kept aside in memory to put back."""
        with open(path, "rb") as f:
            data = f.read()
        os.remove(path)
        self.ops.append(("remove", path, data))

    def undo(self):
        for op in reversed(self.ops):
            try:
                if op[0] == "move":
                    os.makedirs(os.path.dirname(op[1]), exist_ok=True)
                    shutil.move(op[2], op[1])
                elif op[0] == "copy":
                    os.remove(op[2])
                elif op[0] == "write":
                    if op[2] is None:
                        os.remove(op[1])
                    else:
                        with open(op[1], "wb") as f:
                            f.write(op[2])
                elif op[0] == "remove":
                    with open(op[1], "wb") as f:
                        f.write(op[2])
            except OSError:
                pass
        self.ops = []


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


def _sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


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


def _game_notes_waiting(project):
    src = os.path.join(project, ".fridae", "notes")
    return _is_dir(src) and any(n not in DROP and n != README for n in _listdir(src))


def loose(home=None, projects=None):
    """What waits in the old places: {"skills": [folders], "notes": [entries of the old notes folder], "games":
    [(project, name)]} (empty lists: nothing to move)."""
    skills_dir, notes_dir = old_dirs(home)
    skills = [os.path.join(skills_dir, n) for n in _listdir(skills_dir) if n not in DROP]
    notes = [os.path.join(notes_dir, n) for n in _listdir(notes_dir) if n not in DROP]
    projects = roblox_projects() if projects is None else projects
    return {"skills": skills, "notes": notes, "games": [(p, n) for p, n in projects if _game_notes_waiting(p)]}


def state(root=None):
    data = rbxpaths.read_json(os.path.join(cats.state_dir(root), cats.SORTED_FILE))
    return data if isinstance(data, dict) else {}


# ------------------------------------------------------------------ the move
def migrate(backup_root, home=None, projects=None, kit=None):
    """Move the old folders into Knowledge and copy the app's shipped notes and skills in once (see the module's text).
    backup_root: the app's own data folder for the backup. Returns {ran, skills, notes, games, categories, clashes,
    shipped: {notes, skills}, backup, message, relayout}; {ran: False} when there was nothing to do. Raises (with
    everything put back) when a step fails."""
    home = home or rbxpaths.HOME_DIR
    know = rbxpaths.knowledge_dir()
    kit = kit or rbxpaths.KIT
    waiting = loose(home, projects)
    st = state(know)
    copy_shipped = not st.get("shipped")
    if not (waiting["skills"] or waiting["notes"] or waiting["games"] or copy_shipped):
        return {"ran": False}
    stamp = time.strftime("%Y-%m-%d-%H%M%S")
    backup = ""
    if waiting["skills"] or waiting["notes"] or waiting["games"]:
        backup = _backup(backup_root, stamp, home, waiting)
    j = _Journal()
    out = {"ran": True, "skills": 0, "notes": 0, "games": 0, "categories": 0, "clashes": [], "backup": backup,
           "shipped": {"notes": 0, "skills": 0}, "message": "", "relayout": None}
    used, moved_paths = set(), []
    try:
        os.makedirs(know, exist_ok=True)
        manifest = cats.shipped(know)
        if copy_shipped:  # first, so the notes moved next find the sections they fit
            _copy_shipped(j, kit, know, out, manifest, _waiting_skill_names(waiting["skills"]))
        _move_skills(j, home, know, waiting["skills"], out, used, moved_paths)
        _move_notes(j, home, know, waiting["notes"], out, used, moved_paths)
        for project, name in waiting["games"]:
            _move_game(j, know, project, name, out, moved_paths)
        _rewrite_decisions(j, know, moved_paths)
        rec = dict(st, shipped=bool(st.get("shipped") or copy_shipped), version=rbxpaths.VERSION,
                   runs=(st.get("runs") if isinstance(st.get("runs"), list) else [])[-9:] + [
                       {"at": _now(), "skills": out["skills"], "notes": out["notes"], "games": out["games"],
                        "clashes": out["clashes"], "backup": backup}])
        j.write(os.path.join(cats.state_dir(know), cats.SORTED_FILE), json.dumps(rec, ensure_ascii=False, indent=1) + "\n")
        if copy_shipped:
            j.write(os.path.join(cats.state_dir(know), cats.SHIPPED_FILE),
                    json.dumps(manifest, ensure_ascii=False, indent=1) + "\n")
    except BaseException:
        j.undo()
        raise
    for d in old_dirs(home):
        _remove_if_empty(d)
    try:
        import rbxvaultsync
        out["relayout"] = rbxvaultsync.relayout(know)
    except Exception as e:  # the old vault layout stays as it was; it is read as it is
        out["relayout"] = {"error": str(e)}
    out["categories"] = len(used)
    out["message"] = message(out)
    return out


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
    return " ".join(parts)


def _backup(backup_root, stamp, home, waiting):
    """Copy what will move to <backup_root>/backups/<stamp>/ (links copied as links). Raises when it cannot: then
    nothing has moved."""
    dest, n = os.path.join(backup_root, "backups", "knowledge-move-" + stamp), 2
    while os.path.lexists(dest):
        dest, n = os.path.join(backup_root, "backups", "knowledge-move-%s-%d" % (stamp, n)), n + 1
    skills_dir, notes_dir = old_dirs(home)
    if waiting["skills"]:
        shutil.copytree(skills_dir, os.path.join(dest, "skills"), symlinks=True)
    if waiting["notes"]:
        shutil.copytree(notes_dir, os.path.join(dest, "notes"), symlinks=True)
    for project, name in waiting["games"]:
        shutil.copytree(os.path.join(project, ".fridae", "notes"),
                        os.path.join(dest, "games", cats.safe_name(name) or "game", "notes"), symlinks=True)
        with open(os.path.join(dest, "games", cats.safe_name(name) or "game", "project.txt"), "w", encoding="utf-8") as f:
            f.write(project + "\n")
    return dest


def _move_skills(j, home, know, entries, out, used, moved):
    """Each skill folder of the old library to its category's Skills folder (a folder already in a category,
    <Category>/Skills/<skill>, keeps its category). The library's own state (.decisions.json, .incoming, .replaced)
    moves to the top of Knowledge."""
    for src in entries:
        name = os.path.basename(src)
        if os.path.islink(src):
            continue
        if name == ".decisions.json":
            _merge_decisions(j, src, os.path.join(know, name))
            continue
        if name in (".incoming", ".replaced") and _is_dir(src):
            for child in _listdir(src):
                dst = _free_file(os.path.join(know, name), child)
                j.move(os.path.join(src, child), dst)
                moved.append((os.path.join(src, child), dst))
            continue
        if name.startswith(".") or not _is_dir(src):
            if os.path.isfile(src) and name.startswith("."):
                j.remove(src)
            continue
        if os.path.isfile(os.path.join(src, "SKILL.md")):
            _one_skill(j, know, src, cats.choose(name, _front_desc(src)), out, used, moved)
        elif _is_dir(os.path.join(src, cats.SKILLS)):  # an earlier category folder: <Category>/Skills/<skill>
            for child in _listdir(os.path.join(src, cats.SKILLS)):
                d = os.path.join(src, cats.SKILLS, child)
                if _is_dir(d) and os.path.isfile(os.path.join(d, "SKILL.md")):
                    _one_skill(j, know, d, name, out, used, moved)


def _one_skill(j, know, src, category, out, used, moved):
    name = os.path.basename(src)
    dst = os.path.join(know, category, cats.SKILLS, name)
    taken = cats.skill_names(know)
    if name.casefold() in taken or os.path.lexists(dst):
        dst = cats.free_skill_dir(know, category, name)
        out["clashes"].append({"kind": "skill", "name": name, "kept_as": os.path.basename(dst), "category": category})
    j.move(src, dst)
    moved.append((src, dst))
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


def _merge_rules(j, src, dst):
    """The old House rules into Knowledge's: its rules added where Knowledge's lack them."""
    with open(src, encoding="utf-8", errors="replace") as f:
        old = f.read()
    if not os.path.exists(dst):
        j.move(src, dst)
        return
    with open(dst, encoding="utf-8", errors="replace") as f:
        have = f.read()
    lines = [l for l in old.splitlines() if l.lstrip().startswith(("- ", "* ")) and l.strip() not in
             {x.strip() for x in have.splitlines()}]
    if lines:
        j.write(dst, have.rstrip("\n") + "\n" + "\n".join(lines) + "\n")
    j.remove(src)


def _move_notes(j, home, know, entries, out, used, moved):
    """Each note of the old notes folder into its category (and the section that fits it); House rules, the old
    lessons file and superseded.json to the top of Knowledge; the trash and the upkeep reports to hidden folders."""
    for src in entries:
        name = os.path.basename(src)
        if os.path.islink(src):
            continue
        if name == cats.RULES_NAME and os.path.isfile(src):
            _merge_rules(j, src, os.path.join(know, name))
            continue
        if name in (cats.LESSONS_NAME, cats.SIDECAR) and os.path.isfile(src) and not os.path.exists(os.path.join(know, name)):
            j.move(src, os.path.join(know, name))
            continue
        if name in (".trash", "upkeep") and _is_dir(src):
            target = os.path.join(know, ".trash" if name == ".trash" else ".upkeep")
            for child in _listdir(src):
                j.move(os.path.join(src, child), _free_file(target, child))
            continue
        if name.startswith("."):
            if os.path.isfile(src):
                j.remove(src)
            continue
        if os.path.isfile(src) and name.lower().endswith(".md"):
            title = name[:-3]
            text = _note_text(src)
            category = cats.choose(title, text)
            cat_dir = os.path.join(know, category)
            section = cats.choose_section(cat_dir, title, text)
            folder = os.path.join(cat_dir, section) if section else cat_dir
            dst = _free_file(folder, name)
            if os.path.basename(dst) != name:
                out["clashes"].append({"kind": "note", "name": title, "kept_as": os.path.basename(dst)[:-3], "category": category})
            j.move(src, dst)
            moved.append((src, dst))
            out["notes"] += 1
            used.add(category)
        elif _is_dir(src):  # a folder of the user's own, or an earlier category folder: kept whole in its category
            category = name if cats.key(name) in {cats.key(c) for c in cats.existing(know)} else cats.choose(name)
            dst = os.path.join(know, category) if category == name else os.path.join(know, category, name)
            if os.path.lexists(dst):
                for child in _listdir(src):
                    c_dst = _free_file(dst, child)
                    j.move(os.path.join(src, child), c_dst)
                    moved.append((os.path.join(src, child), c_dst))
            else:
                j.move(src, dst)
                moved.append((src, dst))
            n = sum(1 for _, _, fs in os.walk(dst) for f in fs if f.endswith(".md"))
            out["notes"] += n
            if n:
                used.add(category)
        elif os.path.isfile(src):  # a picture or other file beside the notes: to Other, kept
            j.move(src, _free_file(os.path.join(know, cats.OTHER), name))


def _move_game(j, know, project, name, out, moved):
    src = os.path.join(project, ".fridae", "notes")
    dst = cats.game_dir(project, name, know)
    for child in _listdir(src):
        if child in DROP or child == README:
            continue
        a = os.path.join(src, child)
        if os.path.islink(a):
            continue
        b = _free_file(dst, child)
        if os.path.basename(b) != child:
            out["clashes"].append({"kind": "game note", "name": child, "kept_as": os.path.basename(b), "category": "Roblox"})
        j.move(a, b)
        moved.append((a, b))
    j.write(os.path.join(src, README), README_TEXT % dst)
    out["games"] += 1


def _waiting_skill_names(entries):
    """{casefolded name} of the skills waiting in the old library (flat, or in an earlier category folder)."""
    out = set()
    for src in entries:
        if not _is_dir(src) or os.path.basename(src).startswith("."):
            continue
        if os.path.isfile(os.path.join(src, "SKILL.md")):
            out.add(os.path.basename(src).casefold())
        else:
            out.update(n.casefold() for n in _listdir(os.path.join(src, cats.SKILLS)))
    return out


def _copy_shipped(j, kit, know, out, manifest, mine=()):
    """The app's vault/<Category>/ for every category but Fridae: its notes (not _tools/ or _data/, the code's data;
    Roblox's LICENSE.md as CREDITS.md) and its skills that are not app-owned, copied where nothing is yet. A skill of
    the user's by that name (in Knowledge, or `mine`: waiting in the old library) supersedes the app's: not copied."""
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
                j.copy(os.path.join(folder, f), dst)
                manifest["files"][rel_path] = _sha(dst)
                if f.lower().endswith(".md"):
                    out["shipped"]["notes"] += 1
        skills = os.path.join(src_cat, cats.SKILLS)
        for n in _listdir(skills):
            s = os.path.join(skills, n)
            if n.startswith(".") or os.path.islink(s):
                continue
            if os.path.isfile(s):  # the licences beside the skills
                dst = os.path.join(know, cat, cats.SKILLS, n)
                if not os.path.lexists(dst):
                    j.copy(s, dst)
                    manifest["files"]["%s/%s/%s" % (cat, cats.SKILLS, n)] = _sha(dst)
                continue
            if not os.path.isfile(os.path.join(s, "SKILL.md")) or _owner_app(s) or n.casefold() in taken:
                continue  # app-owned skills stay the app's; a user's skill of that name already supersedes it
            dst_dir = os.path.join(know, cat, cats.SKILLS, n)
            for folder, dirs, files in os.walk(s):
                dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d not in ("__pycache__", "node_modules"))
                for f in sorted(files):
                    if f.startswith(".") or os.path.islink(os.path.join(folder, f)):
                        continue
                    rel = os.path.relpath(os.path.join(folder, f), s)
                    dst = os.path.join(dst_dir, rel)
                    j.copy(os.path.join(folder, f), dst)
                    manifest["files"]["%s/%s/%s/%s" % (cat, cats.SKILLS, n, rel.replace(os.sep, "/"))] = _sha(dst)
            import rbxskills
            manifest["skills"]["%s/%s/%s" % (cat, cats.SKILLS, n)] = rbxskills.folder_hash(dst_dir)
            taken[n.casefold()] = dst_dir
            out["shipped"]["skills"] += 1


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


def _remove_if_empty(d):
    """An old folder goes once nothing of the user's is left in it (only files of DROP)."""
    if not _is_dir(d):
        return
    for folder, dirs, files in os.walk(d):
        if any(f not in DROP for f in files):
            return
    shutil.rmtree(d, ignore_errors=True)
