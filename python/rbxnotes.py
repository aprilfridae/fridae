"""User notes, House rules.md, and About you.md (global Knowledge/ and per-game folders)."""
import contextlib, errno, json, os, re, threading, time, unicodedata
import rbxpaths
from rbxpaths import KitError, project_dir

NOTE_CAP, RULE_CAP, RULES_FILE_CAP = 1500, 240, 2000
RULES_NAME, ABOUT_NAME, LESSONS_NAME = "House rules.md", "About you.md", "studio-lessons.md"
ABOUT_CAP, ABOUT_LINE_CAP, TITLE_MAX, NOTES_DEPTH = 1500, 200, 80, 6
TRASH, SIDECAR, LOCK_WAIT, LOCK_STALE = ".trash", "superseded.json", 5.0, 10.0
_RESERVED = {"con", "prn", "aux", "nul"} | {"com%s" % i for i in "123456789¹²³"} | {"lpt%s" % i for i in "123456789¹²³"}
_KEPT_NAMES = {RULES_NAME[:-3].casefold(), LESSONS_NAME[:-3].casefold(), ABOUT_NAME[:-3].casefold()}
_FM_RE = re.compile(r"^\ufeff?---[ \t]*\r?\n(.*?)\r?\n---[ \t]*(?:\r?\n|$)", re.S)
_FRONT_SIMPLE_RE = re.compile(r"^---\r?\n(.*?)\r?\n---\r?\n?", re.S)
_CONT_LINE_RE = re.compile(r"^[ \t]+-|^[ \t]+\S")
_PROFILE_BULLET_RE = re.compile(r"^[-*]\s+")
_SIDE_CACHE = {}
_SIDE_LOCK = threading.Lock()

def old_home_notes(): return os.path.join(rbxpaths.HOME_DIR, "notes")
def old_game_notes(project): return os.path.join(project, ".fridae", "notes")

def home_notes():
    import rbxcategories
    old = old_home_notes()
    return old if not rbxcategories.made() and os.path.isdir(old) else rbxpaths.knowledge_dir()

def game_notes(project):
    import rbxcategories
    return rbxcategories.game_dir(project) if rbxcategories.is_roblox(project) and rbxcategories.made() else old_game_notes(project)

def _where_expected(root, base):
    tries = 5 if os.name == "nt" else 1
    for n in range(tries):
        want = os.path.join(os.path.realpath(base), os.path.relpath(root, base))
        if os.path.normcase(os.path.realpath(root)) == os.path.normcase(os.path.normpath(want)):
            return True
        if n + 1 < tries: time.sleep(0.01)
    return False

def folder(scope, project):
    if scope == "all":
        root = base = home_notes()
    elif not project:
        raise KitError("This chat has no project, so there are no notes for one project. Use scope 'all'.")
    else:
        root = game_notes(project)
        base = project if root == old_game_notes(project) else home_notes()
    if not _where_expected(root, base):
        raise KitError("The notes folder %s leads somewhere else (a link); notes are not read or written there." % root)
    return root

def scope_arg(a, project, default=True):
    scope = str(a.get("scope") or "").strip().lower()
    if not scope:
        if not default: return None
        scope = "game" if project else "all"
    if scope not in ("game", "all"):
        raise KitError("scope must be 'game' (this project) or 'all' (every project).")
    return scope

# ------------------------------------------------------------------ titles & safe paths
def safe_title(title):
    t = unicodedata.normalize("NFC", str(title or ""))
    t = " ".join("".join(" " if (unicodedata.category(c)[0] == "C" or c in '/\\:*?"<>|') else c for c in t).split()).strip(" .")
    if len(t) > TITLE_MAX:
        t = t[:TITLE_MAX].rsplit(" ", 1)[0].strip(" .") or t[:TITLE_MAX].strip(" .")
    t = t or "Note"
    if t.split(".")[0].strip().casefold() in _RESERVED: return "Note - " + t
    return t + " note" if t.casefold() in _KEPT_NAMES else t

def title_from(text, words=8):
    w = " ".join(text.split()).split(" ")
    return " ".join(w[:words]) + ("…" if len(w) > words else "")

def _inside(root, path):
    r, p = os.path.realpath(root), os.path.realpath(path)
    try: return os.path.commonpath([r, p]) == r
    except ValueError: return False

def _note_path(root, name, folder=None):
    if folder is not None and os.path.normcase(os.path.abspath(folder)) != os.path.normcase(os.path.abspath(root)):
        if not _inside(root, folder) or any(c in name for c in '/\\') or name in ("", ".", ".."):
            raise KitError("That title cannot be used as a note name.")
        return _note_path(folder, name)
    path = os.path.join(root, name)
    ok = ((name not in ("", ".", "..") and not any(c in name for c in '/\\:') and not os.path.islink(path)
           and _where_expected(os.path.dirname(path), root)) if os.name == "nt"
          else (_inside(root, path) and os.path.dirname(os.path.realpath(path)) == os.path.realpath(root)))
    if not ok: raise KitError("That title cannot be used as a note name.")
    return path

def _atomic_write(path, text):
    rbxpaths.write_atomic(path, text, newline="\n")

def _locked(root):
    return rbxpaths.locked(os.path.join(root, ".lock"), LOCK_WAIT, LOCK_STALE,
                           KitError("Another agent is changing the house rules. Try again in a moment."))

def _reserve(root, title, folder=None):
    folder = folder or root
    os.makedirs(folder, exist_ok=True)
    taken, n = ({t.casefold() for t, _ in note_files(root)} if folder != root else set()), 1
    while True:
        t = title if n == 1 else "%s %d" % (title, n)
        if t.casefold() not in taken:
            path = _note_path(root, t + ".md", folder)
            try:
                os.close(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
                return t, path
            except FileExistsError:
                pass
        n += 1

# ------------------------------------------------------------------ reading
def _front(text):
    m = _FRONT_SIMPLE_RE.match(text)
    return {k.strip(): v.strip().strip('"') for line in (m.group(1).splitlines() if m else ())
            for k, sep, v in (line.partition(":"),) if sep}

def note_files(root):
    if not os.path.isdir(root):
        return []
    import rbxcategories
    home = os.path.normcase(os.path.realpath(root)) == os.path.normcase(os.path.realpath(home_notes()))
    prov = rbxcategories.provenance(root) if home else None
    out = []
    skills_name, roblox_name, games_name = rbxcategories.SKILLS, rbxcategories.ROBLOX, rbxcategories.GAMES
    skip_root_files = (RULES_NAME, ABOUT_NAME)

    def _walk(fld, depth):
        try:
            with os.scandir(fld) as it:
                entries = list(it)
        except OSError:
            return
        sub_dirs, md_files = [], []
        fld_base = os.path.basename(fld) if (home and depth == 1) else ""
        for e in entries:
            n = e.name
            if n.startswith("."):
                continue
            try:
                if e.is_symlink(): continue
                is_d = e.is_dir(follow_symlinks=False)
                is_f = (not is_d and n.endswith(".md") and e.is_file(follow_symlinks=False))
            except OSError:
                continue
            if is_d:
                if (not n.startswith("_") and depth < NOTES_DEPTH
                        and not (home and n == skills_name)
                        and not (home and depth == 1 and fld_base == roblox_name and n == games_name)):
                    sub_dirs.append((n, e.path))
            elif is_f and not (depth == 0 and n in skip_root_files):
                md_files.append((n, e.path))
        for f, p in sorted(md_files):
            if not (home and depth and not rbxcategories.is_yours(p, root, _prov=prov)):
                out.append((f[:-3], p))
        for _, sp in sorted(sub_dirs):
            _walk(sp, depth + 1)

    _walk(root, 0)
    return out

def is_home_note(path):
    rp = os.path.normcase(os.path.realpath(path))
    return any(os.path.normcase(os.path.realpath(p)) == rp for _, p in note_files(home_notes()))

def shelf_files(root):
    files, rules = note_files(root), os.path.join(root, RULES_NAME)
    return files + ([(RULES_NAME[:-3], rules)] if os.path.isfile(rules) and not os.path.islink(rules) else [])

def rules_text(root):
    p = os.path.join(root, RULES_NAME)
    if os.path.islink(p): return ""
    try: return rbxpaths.slurp(p)
    except (OSError, UnicodeDecodeError): return ""

def rule_lines(text):
    return [l for l in text.splitlines() if l.lstrip().startswith(("- ", "* "))]

def migrate_lessons():
    old, new = os.path.join(rbxpaths.WORK, LESSONS_NAME), os.path.join(home_notes(), LESSONS_NAME)
    if os.path.isfile(old) and not os.path.exists(new):
        with contextlib.suppress(OSError):
            os.makedirs(home_notes(), exist_ok=True)
            try: rbxpaths.replace(old, new)
            except OSError as e:
                if e.errno != errno.EXDEV: raise
                rbxpaths.copy_atomic(old, new)
                os.remove(old)

def yours_files():
    migrate_lessons()
    files, old = shelf_files(home_notes()), os.path.join(rbxpaths.WORK, LESSONS_NAME)
    return files + ([(LESSONS_NAME[:-3], old)] if os.path.isfile(old) and not any(t == LESSONS_NAME[:-3] for t, _ in files) else [])

# ------------------------------------------------------------------ superseded notes
def sidecar_read(root):
    path = os.path.join(root, SIDECAR)
    sig = rbxpaths.path_sig(path, with_size=True)
    if sig is None: return {}
    with _SIDE_LOCK:
        hit = _SIDE_CACHE.get(path)
    if hit and hit[0] == sig: return hit[1]
    data = {str(k): v for k, v in rbxpaths.read_json(path, {}).items() if isinstance(v, dict) and str(v.get("by") or "").strip()}
    with _SIDE_LOCK:
        if len(_SIDE_CACHE) > 64: _SIDE_CACHE.clear()
        _SIDE_CACHE[path] = (sig, data)
    return data

def sidecars(project=None):
    roots = [home_notes()] + ([game_notes(project)] if project else [])
    return {" ".join(old.split()).casefold(): " ".join(str(v["by"]).split())
            for root in roots for old, v in sidecar_read(root).items()}

def sidecar_marks(project=None):
    roots = [(home_notes(), "yours")] + ([(game_notes(project), "game")] if project else [])
    return [(" ".join(old.split()), str(v.get("shelf") or "").strip() or None, " ".join(str(v["by"]).split()), where)
            for root, where in roots for old, v in sidecar_read(root).items()]

def supersedes_arg(v):
    if v in (None, "", []): return []
    out, seen = [], set()
    for x in (v if isinstance(v, list) else str(v).split("|")):
        t = " ".join(str(x).split())
        t = t[:-3] if t.casefold().endswith(".md") else t
        if t and t.casefold() not in seen:
            seen.add(t.casefold())
            out.append(t)
    return out

def _shipped_titles():
    import rbxvault
    files = []
    with contextlib.suppress(Exception):
        if os.path.isdir(rbxvault.kb_dir()):
            files += [(os.path.basename(p)[:-3], "vault") for p in rbxvault.note_files()]
        files += [(t, "guides") for t, _ in rbxvault.guide_files()] + [(t, "team") for t, _ in rbxvault.team_files(rbxvault.kit_team_dir())]
    out = {}
    for t, shelf in files: out.setdefault(t.casefold(), (t, shelf))
    return out

def supersede_targets(olds, new_title, scope, project=None):
    other = "all" if scope == "game" else ("game" if project else None)
    roots = [(scope, folder(scope, project))] + ([(other, folder(other, project))] if other else [])
    shipped, out = None, []
    for old in olds:
        want = old.casefold()
        if want == new_title.casefold():
            raise KitError("A note cannot supersede itself ('%s'). Name the older note it replaces." % old)
        if hit := next(((sc, found[0]) for sc, root in roots if (found := [(t, p) for t, p in note_files(root) if t.casefold() == want])), None):
            sc, (t, p) = hit
            if sc == "all" and is_helper():
                raise KitError("'%s' is a note for every game: an expert marks only this game's notes. Tell your Lead it is out of date instead." % t)
            out.append((t, p, "game" if sc == "game" else "yours"))
            continue
        shipped = _shipped_titles() if shipped is None else shipped
        if want in shipped:
            out.append((shipped[want][0], None, shipped[want][1]))
            continue
        near = sorted({t for _, root in roots for t, _ in note_files(root) if want in t.casefold()})[:12]
        raise KitError("No note called '%s' to supersede.%s Give the old note's exact title (action 'notes' lists them)."
                       % (old, " Did you mean: %s?" % "; ".join(near) if near else ""))
    return out

def _front_set(text, pairs):
    m = _FM_RE.match(text)
    lines, rest = (m.group(1).splitlines() if m else []), (text[m.end():] if m else text)
    for key, val in pairs:
        line = "%s: %s" % (key, json.dumps(val, ensure_ascii=False))
        at = next((i for i, l in enumerate(lines) if re.match(r"^%s[ \t]*:" % re.escape(key), l)), None)
        if at is None:
            lines.append(line)
        else:
            end = at + 1
            while end < len(lines) and _CONT_LINE_RE.match(lines[end]): end += 1
            lines[at:end] = [line]
    return "---\n" + "\n".join(lines) + "\n---\n" + rest

def _front_unset(text, keys):
    if not (m := _FM_RE.match(text)): return text
    out, skipping = [], False
    for line in m.group(1).splitlines():
        if skipping and _CONT_LINE_RE.match(line): continue
        skipping = any(re.match(r"^%s[ \t]*:" % re.escape(k), line) for k in keys)
        if not skipping: out.append(line)
    return "---\n" + "\n".join(out) + ("\n" if out else "") + "---\n" + text[m.end():]

def unmark_superseded(text, new_title, scope, project=None):
    import rbxvault
    want, olds = " ".join(new_title.split()).casefold(), {" ".join(t.split()).casefold() for t in rbxvault.supersession(text)[0]}
    done, roots = [], [folder(scope, project)]
    if other := ("all" if scope == "game" else ("game" if project else None)):
        with contextlib.suppress(KitError): roots.append(folder(other, project))
    for root in roots:
        for t, path in note_files(root):
            if t.casefold() in olds:
                try: old = rbxpaths.slurp(path)
                except (OSError, UnicodeDecodeError): continue
                if (by := rbxvault.supersession(old)[1]) and " ".join(by.split()).casefold() == want:
                    _atomic_write(path, _front_unset(old, ("superseded_by", "superseded_on")))
                    done.append(t)
    root = folder(scope, project)
    path = _note_path(root, SIDECAR)
    if os.path.isfile(path):
        with _locked(root):
            if isinstance(data := rbxpaths.read_json(path), dict):
                if gone := [k for k, v in data.items() if isinstance(v, dict) and " ".join(str(v.get("by") or "").split()).casefold() == want]:
                    for k in gone: del data[k]
                    _atomic_write(path, json.dumps(data, ensure_ascii=False, indent=1) + "\n")
                    done += gone
    return done

def mark_superseded(targets, new_title, scope, project=None):
    day, side = time.strftime("%Y-%m-%d"), []
    for t, path, shelf in targets:
        if path is None or (scope == "game" and shelf == "yours"):
            side.append((t, shelf))
        else:
            with contextlib.suppress(OSError, UnicodeDecodeError):
                _atomic_write(path, _front_set(rbxpaths.slurp(path), [("superseded_by", new_title), ("superseded_on", day)]))
    if side:
        root = folder(scope, project)
        with _locked(root):
            path = _note_path(root, SIDECAR)
            data = rbxpaths.read_json(path, {})
            for t, shelf in side: data[t] = {"by": new_title, "date": day, "shelf": shelf}
            _atomic_write(path, json.dumps(data, ensure_ascii=False, indent=1) + "\n")
    return [t[0] for t in targets]

# ------------------------------------------------------------------ writing
def _by(): return " ".join((os.environ.get("RBXKIT_AGENT_NAME") or "agent").split())[:60]

def target_title(text, title, scope, project=None, replace=False):
    want = safe_title(title or title_from((text or "").strip()))
    if replace and title:
        hit = [(t, p) for t, p in note_files(folder(scope, project)) if t.casefold() == want.casefold()]
        if len(hit) == 1 and os.path.basename(hit[0][1]) not in (RULES_NAME, LESSONS_NAME, ABOUT_NAME):
            return hit[0]
    return want, None

class _PerThread:
    def __init__(self): self._here = threading.local()
    def _d(self):
        if not hasattr(self._here, "d"): self._here.d = {}
        return self._here.d
    def __getitem__(self, k): return self._d()[k]
    def get(self, k, default=None): return self._d().get(k, default)
    def update(self, *a, **kw): self._d().update(*a, **kw)
    def clear(self): self._d().clear()

LAST_FILED = _PerThread()

def write_note(text, title=None, scope="all", project=None, by=None, kind="note", replace=False, supersedes=None, category=None):
    text = (text or "").strip()
    if not text: raise KitError("Give the note in 'text': what you were doing, what the user wants instead and why.")
    if len(text) > NOTE_CAP:
        raise KitError("A note holds at most %d characters (this one has %d). Keep the point and the user's words; drop the rest." % (NOTE_CAP, len(text)))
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
    sup = ("supersedes: %s\n" % json.dumps(targets[0][0] if len(targets) == 1 else [t[0] for t in targets], ensure_ascii=False)) if targets else ""
    body = "---\ntitle: %s\nwhen: %s\nscope: %s\nby: %s\nkind: %s\n%s---\n\n# %s\n\n%s\n" % (
        title, time.strftime("%Y-%m-%d %H:%M"), scope, by or _by(), kind, sup, title, text)
    _atomic_write(path, body)
    if targets: mark_superseded([t for t in targets if t[1] != path], title, scope, project)
    return title, path

def add_rule(text, scope="all", project=None, with_snapshot=False):
    rule = " ".join((text or "").split())
    if not rule: raise KitError("Give the rule in 'text', as one short sentence.")
    if len(rule) > RULE_CAP:
        raise KitError("A house rule holds at most %d characters (this one has %d). Shorten it, keeping the user's key words, and put the reasons in a note." % (RULE_CAP, len(rule)))
    root = folder(scope, project)
    path = _note_path(root, RULES_NAME)
    with _locked(root):
        before = None
        if os.path.isfile(path) and not os.path.islink(path):
            with contextlib.suppress(OSError, UnicodeDecodeError):
                before = rbxpaths.slurp(path, binary=True).decode("utf-8")
        old = rules_text(root).rstrip("\n")
        new = (old + "\n" if old else "# House rules\n\n") + "- " + rule + "\n"
        if len(new) > RULES_FILE_CAP:
            raise KitError("The %s house rules are full (%d characters at most). Merge or replace an existing rule with "
                           "action 'rule_edit' (old: a fragment of the rule, text: the new wording, or empty to remove)."
                           % ("game's" if scope == "game" else "for-everything", RULES_FILE_CAP))
        _atomic_write(path, new)
    return (path, before, new) if with_snapshot else path

def rule_edit(old, new, scope, project=None):
    old, new = " ".join((old or "").split()).casefold(), " ".join((new or "").split())
    if not old: raise KitError("rule_edit needs 'old': a few words of the rule to change.")
    if len(new) > RULE_CAP: raise KitError("A house rule holds at most %d characters. Shorten it, keeping the user's key words." % RULE_CAP)
    root = folder(scope, project)
    path = _note_path(root, RULES_NAME)
    with _locked(root):
        text = rules_text(root)
        lines = text.splitlines()
        hits = [i for i, l in enumerate(lines) if l.lstrip().startswith(("- ", "* ")) and old in " ".join(l.split()).casefold()]
        if not hits: raise KitError("No house rule contains '%s'. The rules:\n%s" % (old, "\n".join(rule_lines(text)) or "(none)"))
        if len(hits) > 1: raise KitError("Several house rules contain '%s'; give more of the words:\n%s" % (old, "\n".join(lines[i] for i in hits)))
        if new: lines[hits[0]] = "- " + new
        else: del lines[hits[0]]
        out = "\n".join(lines).rstrip("\n") + "\n"
        if len(out) > RULES_FILE_CAP and len(out) > len(text):
            raise KitError("That would make the house rules longer than %d characters; say it shorter." % RULES_FILE_CAP)
        _atomic_write(path, out)
    return "changed" if new else "removed"

def _about_path():
    root = folder("all", None)
    return root, _note_path(root, ABOUT_NAME)

def about_text():
    try: _, path = _about_path()
    except KitError: return ""
    if os.path.islink(path): return ""
    try: raw = rbxpaths.slurp(path)
    except (OSError, UnicodeDecodeError): return ""
    return raw.rstrip("\r\n") if raw.strip() else ""

def _profile_line(raw):
    body = _PROFILE_BULLET_RE.sub("", " ".join(str(raw or "").split())).strip()
    if not body: return None, "Give a non-empty fact in 'text'."
    if len(body) > ABOUT_LINE_CAP: return None, "Each About you line holds at most %d characters (this one has %d)." % (ABOUT_LINE_CAP, len(body))
    return "- " + body, None

def _match_profile_line(lines, old_raw):
    old = " ".join(str(old_raw or "").split()).casefold()
    if not old: return None, "Give 'old': a few words of the line to change."
    hits = [i for i, l in enumerate(lines) if old in " ".join(l.split()).casefold()]
    if not hits: return None, "No line in About you matches '%s'." % old_raw
    return (None, "Several lines in About you match '%s'; give more of the words." % old_raw) if len(hits) > 1 else (hits[0], None)

def _apply_profile_ops(lines, ops, allow_set):
    work, set_mode = list(lines), False
    for item in ops:
        if not isinstance(item, dict): return None, False, "Each profile op must be an object."
        op = str(item.get("op") or "").strip().lower()
        if op == "set" and allow_set:
            work, set_mode = str(item.get("text") or "").replace("\r\n", "\n").replace("\r", "\n").strip("\n").splitlines(), True
        elif op == "add":
            line, why = _profile_line(item.get("text"))
            if why: return None, False, why
            work.append(line)
        elif op in ("remove", "replace"):
            idx, why = _match_profile_line(work, item.get("old"))
            if why: return None, False, why
            if op == "remove":
                del work[idx]
            else:
                line, why = _profile_line(item.get("text"))
                if why: return None, False, why
                work[idx] = line
        else:
            return None, False, "Unknown profile op '%s': use add, replace or remove." % op
    return work, set_mode, None

def profile_ops(ops, by, chat=None, why=None):
    import rbxlearn
    who, cur = str(by or ""), about_text()
    err = lambda msg, body=cur: {"ok": False, "text": body, "used": len(body), "cap": ABOUT_CAP, "why": msg}
    if who.startswith("ai:") and is_helper(): return err("Only a chat the user is talking to can edit About you; tell your Lead instead.")
    if not isinstance(ops, list) or not ops: return err("Give one or more profile ops.")
    try: root, path = _about_path()
    except KitError as e: return err(str(e))
    if os.path.islink(path): return err("About you.md is a link; Fridae will not write through it.", "")
    entry_id = None
    with _locked(root):
        before_disk = rbxlearn._read(path)
        cur_body = before_disk.rstrip("\r\n") if (before_disk and before_disk.strip()) else ""
        next_lines, set_mode, err_why = _apply_profile_ops([l for l in cur_body.splitlines() if l.strip()], ops, who == "user")
        if err_why: return err(err_why, cur_body)
        final_body = ("\n".join(next_lines).strip("\n") if set_mode else "\n".join(next_lines)) if next_lines else ""
        final_body = final_body if final_body.strip() else ""
        used = len(final_body)
        if used > ABOUT_CAP:
            return err("Not saved: About you would be %d over its %s characters. Remove or merge lines in the same call."
                       % (used - ABOUT_CAP, f"{ABOUT_CAP:,}"), cur_body)
        flags = None
        if final_body:
            if who == "reviewer" and (findings := rbxlearn.scan(final_body)):
                return err("Refused by safety scan: " + "; ".join(f["what"] for f in findings), cur_body)
            if who.startswith("ai:"): flags = rbxlearn.flag_of(final_body)
        after_disk = (final_body + "\n") if final_body else ""
        if before_disk != after_disk:
            _atomic_write(path, after_disk)
            entry_id = rbxlearn.record("profile", "create" if before_disk is None else "edit", path, before_disk, after_disk, by=who, chat=chat, why=why, flag=flags)
    return {"ok": True, "text": final_body, "used": used, "cap": ABOUT_CAP,
            **({"entry": entry_id} if entry_id else {}), **({"flag": flags} if flags else {})}

def forget(title, scope, project=None):
    want = " ".join((title or "").split()).casefold()
    if not want: raise KitError("forget needs the note's 'title' (action 'notes' lists them).")
    root = folder(scope, project)
    files = note_files(root)
    hit = [p for t, p in files if t.casefold() == want]
    if len(hit) != 1:
        if near := [t for t, _ in files if want in t.casefold()]:
            raise KitError("No note is called exactly '%s'. Did you mean: %s? Give the exact title." % (title, "; ".join(near[:20])))
        raise KitError("No note called '%s'. Notes: %s" % (title, ", ".join(t for t, _ in files[:30])))
    src, trash = hit[0], os.path.join(root, TRASH)
    os.makedirs(trash, exist_ok=True)
    base = os.path.basename(src)[:-3]
    if not _inside(root, src): raise KitError("That note is not in the notes folder.")
    dest, n = os.path.join(trash, base + ".md"), 2
    while True:
        try:
            os.close(os.open(dest, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
            break
        except FileExistsError:
            dest, n = os.path.join(trash, "%s %d.md" % (base, n)), n + 1
    if not _inside(root, dest):
        os.remove(dest)
        raise KitError("That note is not in the notes folder.")
    try: text = rbxpaths.slurp(src)
    except (OSError, UnicodeDecodeError): text = ""
    try: rbxpaths.replace(src, dest)
    except OSError:
        rbxpaths.rm_quiet(dest)
        raise
    unmark_superseded(text, base, scope, project)
    return base

def list_notes(scope=None, project=None):
    scopes, out = ([scope] if scope else (["game", "all"] if project else ["all"])), []
    for sc in scopes:
        for t, p in note_files(folder(sc, project)):
            try:
                with open(p, encoding="utf-8") as f: when = _front(f.read(600)).get("when", "")
            except (OSError, UnicodeDecodeError): when = ""
            out.append((when or time.strftime("%Y-%m-%d %H:%M", time.localtime(os.path.getmtime(p))), t, sc))
    return sorted(out, key=lambda x: x[0], reverse=True)

# ------------------------------------------------------------------ rbx_vault actions
def is_helper(): return bool((os.environ.get("RBXKIT_AGENT_ROLE") or "").strip()) and not rbxpaths.is_manager()
def _flag(v): return v is True or str(v).lower() == "true"

def check_helper(scope, rule=False):
    if not is_helper(): return
    if rule: raise KitError("Only a chat the user is talking to can add a house rule. Report the user's preference to your Lead instead.")
    if scope == "all":
        raise KitError("An expert saves notes and lessons for this game only (scope game): what holds for every game is the user's to say, through the Lead or their own chat.")

def run(action, a):
    project = project_dir()
    if action == "note":
        scope, rule = scope_arg(a, project), _flag(a.get("rule"))
        check_helper(scope, rule)
        if rule:
            add_rule(a.get("text"), scope, project)
            return "House rule saved (%s). Every agent gets it from the next turn on." % ("this project" if scope == "game" else "everything")
        replace, olds = _flag(a.get("replace")), supersedes_arg(a.get("supersedes"))
        import rbxupkeep
        want, updating = target_title(a.get("text"), a.get("title"), scope, project, replace)
        if not _flag(a.get("force")) and (a.get("text") or "").strip():
            if dup := rbxupkeep.find_duplicate(a.get("text"), want, scope, project, skip=olds, exclude=updating, titled=bool(str(a.get("title") or "").strip())):
                return rbxupkeep.duplicate_text(dup, scope, want)
        title, path = write_note(a.get("text"), a.get("title"), scope, project, replace=replace, supersedes=olds, category=a.get("category"))
        out = "Note saved as '%s' (%s). Search finds it: rbx_vault action 'search' with shelf '%s'." % (
            title, "this project" if scope == "game" else "everything", "game" if scope == "game" else "yours")
        if LAST_FILED.get("category"):
            out += " Filed in %s%s%s: %s." % (LAST_FILED["category"], " › " + LAST_FILED["section"] if LAST_FILED["section"] else "",
                                              " (a new category)" if LAST_FILED["made"] else "", path)
            if LAST_FILED.get("why"): out += " (%s It went where it fits best instead.)" % LAST_FILED["why"]
        if olds:
            out += " It replaces %s: kept, marked superseded, and ranked below it in search." % ", ".join("'%s'" % t for t in olds)
        found = rbxupkeep.find_conflicts(a.get("text"), title, scope, project, skip=olds, exclude=path)
        return out + rbxupkeep.conflicts_text(found, title) if found else out
    if action == "notes":
        rows = list_notes(scope_arg(a, project, default=False), project)
        return "Notes, newest first:\n" + "\n".join("- %s  (%s, %s)" % (t, sc, w) for w, t, sc in rows[:60]) if rows else "No notes yet."
    if action == "forget":
        scope = scope_arg(a, project)
        check_helper(scope)
        return "Moved '%s' to the notes folder's .trash (not deleted)." % forget(a.get("title"), scope, project)
    if action == "upkeep":
        import rbxupkeep
        return rbxupkeep.summary_text(rbxupkeep.sweep(projects=[project] if project else []))
    if action == "rule_edit":
        scope = scope_arg(a, project)
        check_helper(scope, rule=True)
        return "House rule %s." % rule_edit(a.get("old"), a.get("text") if a.get("text") is not None else a.get("new"), scope, project)
    raise KitError("Unknown notes action: %s." % action)

def lesson(text, scope, project):
    check_helper(scope)
    text = " ".join((text or "").split())
    if not text: raise KitError("Give the lesson as one short sentence in 'text'.")
    return write_note(text, "Lesson - " + title_from(text, 6), scope, project, kind="lesson")
