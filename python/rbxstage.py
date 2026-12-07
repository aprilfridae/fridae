"""Studio mode: run state, review items for user sign-off, decisions, and lessons in <project>/.fridae/."""
import os, shutil, tempfile, time, uuid
from contextlib import contextmanager

import rbxpaths, rbxroster
from rbxpaths import KitError

STAGES = ["idea", "design", "build", "test", "launch", "promote"]
DEFAULT_GATES = ["design", "launch"]
MEDIA_EXT = (".png", ".jpg", ".jpeg", ".webp", ".mp4", ".mov")
MAX_MEDIA = 8
MAX_MEDIA_BYTES = 200 * 1024 * 1024
OPEN = ("waiting", "changes")
LOCK_WAIT, LOCK_STALE = 5.0, 10.0

def _dir(project):
    return os.path.join(project, ".fridae")

def lock_file(project):
    return os.path.join(_dir(project), ".lock")

@contextmanager
def locked(project):
    with rbxpaths.locked(lock_file(project), LOCK_WAIT, LOCK_STALE,
                         KitError("Another Fridae process is updating this project's studio run files. Try again in a moment.")):
        yield

def _write_json(path, data):
    rbxpaths.write_json(path, data, indent=1, ensure_ascii=False)

def _read_json(path):
    data = rbxpaths.read_json(path)
    return data if isinstance(data, dict) else None

def run_file(project):
    return os.path.join(_dir(project), "studio.json")

def load_run(project):
    run = {"on": False, "stage": "", "stages": [{"id": s, "status": "todo", "started": 0, "ended": 0} for s in STAGES],
           "gates": list(DEFAULT_GATES), "max_experts": 2, "lead": "", "idea": "", "started": 0, "paused": False,
           "read_decisions": []}
    data = _read_json(run_file(project))
    if data:
        run.update(data)
        have = {s.get("id") for s in run["stages"] if isinstance(s, dict)}
        run["stages"] = ([s for s in run["stages"] if isinstance(s, dict)]
                         + [{"id": s, "status": "todo", "started": 0, "ended": 0} for s in STAGES if s not in have])
    return run

def save_run(project, run):
    _write_json(run_file(project), run)

def _review_dir(project):
    return os.path.join(_dir(project), "review")

def _item_path(project, item_id):
    item_id = (item_id or "").strip()
    if not item_id or item_id in (".", "..") or any(c in item_id for c in "/\\\0") or os.path.basename(item_id) != item_id:
        raise KitError("%r is not a review item id. Call with action 'status' to see the ids." % item_id)
    return os.path.join(_review_dir(project), item_id + ".json")

def load_items(project):
    items = []
    try:
        names = sorted(os.listdir(_review_dir(project)))
    except OSError:
        return items
    for n in names:
        if n.endswith(".json"):
            d = _read_json(os.path.join(_review_dir(project), n))
            if d and d.get("id"):
                items.append(d)
    items.sort(key=lambda i: i.get("created") or 0)
    return items

def _find_project(a):
    project = (a.get("project") or os.environ.get("RBXKIT_PROJECT") or "").strip()
    if not project or not os.path.isdir(project):
        raise KitError("This chat has no project, so there is no studio run. Studio mode belongs to project folders.")
    return project

def _unread(run, items):
    read = set(run.get("read_decisions") or [])
    return [i for i in items if i.get("status") in ("approved", "changes") and "%s:%s" % (i["id"], i["status"]) not in read]

def _status(project):
    run, items = load_run(project), load_items(project)
    lines = ["No run yet. Start the first stage with action 'stage'." if not run.get("on") and not run.get("started") else
             "Run: %s%s. Current stage: %s." % ("on" if run.get("on") else "off",
                                                ", paused" if run.get("paused") else "", run.get("stage") or "none"),
             "Stages: " + "  ".join("%s (%s)" % (s["id"], s.get("status", "todo")) for s in run["stages"]),
             "Experts at once (max_experts): %s. Gates (the run waits for you to approve): %s" % (
                 run.get("max_experts") or 2, ", ".join(run.get("gates") or []) or "none")]
    roster = ["%s [%s, %s%s]" % (e["name"] or e["id"], e["id"], e["stage"], ", changes the place" if e["writes"] else "")
              for e in rbxroster.load(project)]
    if roster:
        lines.append("Team (name [id for rbx_team, stage]): " + ", ".join(roster))
    open_items, read = [i for i in items if i.get("status") in OPEN], set(run.get("read_decisions") or [])
    lines.append("Open review items (%d):" % len(open_items) if open_items else "No open review items.")
    for i in open_items:
        line = "  [%s] %s (%s%s, %s)" % (i["id"], i.get("title", ""), i.get("stage", ""),
                                         ", blocking" if i.get("blocking") else "", i.get("status"))
        if i.get("status") == "changes":
            line += ". Note: %s%s" % (i.get("note") or "(no note)",
                                      " (already handed over by 'decisions')" if "%s:changes" % i["id"] in read else "")
        lines.append(line)
    unread = _unread(run, items)
    if unread:
        lines.append("%d decision%s not read yet (call 'decisions'):" % (len(unread), "" if len(unread) == 1 else "s"))
        lines += ["  [%s] %s: %s" % (i["id"], i.get("title", ""), i["status"]) for i in unread]
    return "\n".join(lines)

def _supersede_old_changes(project, sid):
    mine = [i for i in load_items(project) if i.get("stage") == sid and i.get("blocking") and i.get("status") != "superseded"]
    approved, keep = [i for i in mine if i.get("status") == "approved"], []
    for i in mine:
        newer = [a for a in approved if (a.get("created") or 0) > (i.get("created") or 0)]
        if i.get("status") == "changes" and newer:
            i.update(status="superseded", superseded_by=newer[-1]["id"])
            _write_json(_item_path(project, i["id"]), i)
        else:
            keep.append(i)
    return keep

def _request_checkpoint(project, stage, lead):
    rid = "s%d%s" % (int(time.time() * 1000), uuid.uuid4().hex[:6])
    try:
        _write_json(os.path.join(rbxpaths.WORK, "stage-requests", rid + ".json"),
                    {"project": project, "stage": stage, "lead": lead})
        return True
    except OSError:
        return False

def _stage(project, a):
    sid, status = (a.get("id") or "").strip().lower(), (a.get("status") or "").strip().lower()
    if sid not in STAGES:
        raise KitError("Stage id must be one of: " + ", ".join(STAGES) + ".")
    if status not in ("start", "done"):
        raise KitError("status must be 'start' or 'done'.")
    with locked(project):
        run = load_run(project)
        if run.get("ended") and not run.get("on"):
            raise KitError("This studio run was ended in the app, so its stages no longer change. Stop here; a "
                           "new run starts from the app.")
        entry, now = [s for s in run["stages"] if s["id"] == sid][0], time.time()
        if status == "start":
            run.update(on=True, stage=sid, started=run.get("started") or now)
            entry.update(status="doing", started=now, ended=0)
            msg = "Stage %s started." % sid
        else:
            if sid in (run.get("gates") or []):
                mine = _supersede_old_changes(project, sid)
                if not any(i.get("status") == "approved" for i in mine) or any(i.get("status") in OPEN for i in mine):
                    msg = ("The %s stage is a gate: the user has to approve its blocking review item first, and none of its "
                           "blocking items may still be waiting or need changes. File one with action 'review' "
                           "(blocking true), wait for the decision, then finish the stage." % sid)
                    for i in mine:
                        if i.get("status") == "changes":
                            msg += (" [%s] %s still has changes wanted: file the redo with action 'review', blocking true and "
                                    "replaces=%s." % (i["id"], i.get("title", ""), i["id"]))
                    raise KitError(msg)
            entry.update(status="done", ended=now)
            msg = "Stage %s done." % sid
        save_run(project, run)
        if status == "done":
            _request_checkpoint(project, sid, run.get("lead") or os.environ.get("RBXKIT_AGENT_ID") or "")
        return msg

def _copy_media(project, item_id, paths):
    kept, skipped, used = [], [], set()
    folder, roots = os.path.join(_review_dir(project), item_id), [project, rbxpaths.WORK, tempfile.gettempdir()]
    protected = list(rbxpaths.protected_places()) + [os.path.join(project, n) for n in rbxpaths.PROJECT_PROTECTED]
    for p in paths or []:
        p = os.path.expanduser(str(p))
        name = os.path.basename(p)
        if os.path.islink(p):
            skipped.append("%s (symlinks are not attached)" % (name or p))
            continue
        real = os.path.realpath(p)
        if not any(rbxpaths.is_inside(real, r) for r in roots):
            skipped.append("%s (only files in the project or the app's work folder)" % (name or p))
            continue
        real_folded = rbxpaths._folded(real)
        in_git = any(rbxpaths.is_inside(real, r) and ".git" in os.path.relpath(real_folded, rbxpaths._folded(r)).split(os.sep)
                     for r in roots)
        if in_git or any(rbxpaths.is_inside(real, place) for place in protected):
            skipped.append("%s (protected app or git folder)" % (name or p))
            continue
        if (os.path.splitext(name)[1].lower() not in MEDIA_EXT
                or os.path.splitext(os.path.basename(real))[1].lower() not in MEDIA_EXT):
            skipped.append("%s (only %s files)" % (name or p, ", ".join(e[1:] for e in MEDIA_EXT)))
            continue
        try:
            st = os.stat(p)
        except OSError:
            skipped.append("%s (file not found)" % name)
            continue
        if not os.path.isfile(real):
            skipped.append("%s (not a file)" % name)
            continue
        if st.st_size > MAX_MEDIA_BYTES:
            skipped.append("%s (over %d MB)" % (name, MAX_MEDIA_BYTES // 1024 // 1024))
            continue
        if len(kept) >= MAX_MEDIA:
            skipped.append("%s (only %d files per item)" % (name, MAX_MEDIA))
            continue
        base, ext = os.path.splitext(name)
        final, n = name, 1
        while final.casefold() in used:
            n += 1
            final = "%s-%d%s" % (base, n, ext)
        try:
            rbxpaths.copy_atomic(real, os.path.join(folder, final))
        except OSError as e:
            skipped.append("%s (could not copy: %s)" % (name, e.strerror or e))
            continue
        kept.append(final)
        used.add(final.casefold())
    return kept, skipped

def _refuse_approved(old, a):
    if old.get("status") == "approved" and not rbxpaths.truthy(a.get("force")):
        raise KitError("Not filed: [%s] %s was already approved by the user, so it is not replaced. Call 'decisions' and "
                       "carry on from the approval; record small additions in PROJECT.md's decision log. Give 'force' true "
                       "only when the plan itself must change." % (old.get("id") or "?", old.get("title") or ""))

def _review(project, a):
    title, replaces, old = (a.get("title") or "").strip(), (a.get("replaces") or "").strip(), None
    if not title:
        raise KitError("Give the review item a short title.")
    if replaces:
        old = _read_json(_item_path(project, replaces))
        if not old:
            raise KitError("No review item with id %r to replace." % replaces)
        _refuse_approved(old, a)
    run, item_id = load_run(project), uuid.uuid4().hex[:8]
    kept, skipped = _copy_media(project, item_id, a.get("media"))
    item = {"id": item_id, "stage": (a.get("stage") or run.get("stage") or "").strip(), "expert": (a.get("expert") or "").strip(),
            "title": title[:120], "summary": (a.get("summary") or "").strip()[:4000], "media": kept,
            "blocking": rbxpaths.truthy(a.get("blocking")), "status": "waiting", "note": "", "created": time.time(),
            "decided": 0, "replaces": replaces, "by_chat": os.environ.get("RBXKIT_AGENT_ID") or ""}
    note = ""
    with locked(project):
        if old:
            try:
                _refuse_approved(_read_json(_item_path(project, replaces)) or {}, a)
            except KitError:
                shutil.rmtree(os.path.join(_review_dir(project), item_id), ignore_errors=True)
                raise
        _write_json(_item_path(project, item_id), item)
        if old:
            cur = _read_json(_item_path(project, replaces))
            if cur and cur.get("status") in OPEN:
                cur.update(status="superseded", superseded_by=item_id)
                _write_json(_item_path(project, replaces), cur)
            elif cur:
                note = " The old item [%s] was already %s, so it was left as it is." % (replaces, cur.get("status"))
    msg = "Filed review item [%s] %s%s." % (item_id, title, " (blocking)" if item["blocking"] else "")
    if replaces:
        msg += " It replaces [%s]." % replaces + note
    return msg + ("\nNot attached: " + "; ".join(skipped) + "." if skipped else "")

def _decisions(project):
    with locked(project):
        run = load_run(project)
        new = _unread(run, load_items(project))
        if not new:
            return "No new decisions."
        lines = ["[%s] %s: approved.%s" % (i["id"], i.get("title", ""), " Note: " + i["note"] if i.get("note") else "")
                 if i["status"] == "approved" else
                 "[%s] %s: changes wanted. %s" % (i["id"], i.get("title", ""), i.get("note") or "(no note)") for i in new]
        run["read_decisions"] = list(run.get("read_decisions") or []) + ["%s:%s" % (i["id"], i["status"]) for i in new]
        save_run(project, run)
        return "\n".join(lines)

def _lesson(project, a):
    import rbxnotes
    scope = (a.get("scope") or "game").strip().lower()
    if scope not in ("game", "all"):
        raise KitError("scope must be 'game' or 'all'.")
    title, _ = rbxnotes.lesson(a.get("text"), scope, project)
    return ("Lesson saved for %s as the note '%s'. Notes are searchable: rbx_vault action 'search' with shelf '%s'." % (
        "this project" if scope == "game" else "all projects", title, "game" if scope == "game" else "yours"))

def run(action, a):
    project = _find_project(a)
    if action == "status":
        return _status(project)
    if action == "stage":
        return _stage(project, a)
    if action == "review":
        return _review(project, a)
    if action == "decisions":
        return _decisions(project)
    if action == "lesson":
        return _lesson(project, a)
    raise KitError("action must be status, stage, review, decisions or lesson.")

def _cmd(args):
    print(run(args.action, {"project": args.project, "id": args.id, "status": args.state, "title": args.title,
                            "summary": args.summary, "media": args.media, "expert": args.expert,
                            "blocking": args.blocking, "replaces": args.replaces, "text": args.text, "scope": args.scope}))

def register(sub):
    g = sub.add_parser("stage", help="Studio mode: the run, review items, decisions and lessons")
    g.add_argument("action", choices=["status", "stage", "review", "decisions", "lesson"])
    g.add_argument("--project", help="the game's project folder (default: RBXKIT_PROJECT)")
    g.add_argument("--id", help="stage: idea, design, build, test, launch or promote")
    g.add_argument("--state", choices=["start", "done"], help="stage: start or finish it")
    g.add_argument("--title")
    g.add_argument("--summary")
    g.add_argument("--media", nargs="*", help="review: picture or video files to attach")
    g.add_argument("--expert")
    g.add_argument("--blocking", action="store_true")
    g.add_argument("--replaces", help="review: id of the item this one replaces")
    g.add_argument("--text", help="lesson: the sentence to keep")
    g.add_argument("--scope", choices=["game", "all"], default="game")
    g.set_defaults(fn=_cmd)
