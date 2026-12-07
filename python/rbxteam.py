"""Ask the desktop app to start extra agents (workers/critics/experts) and run the swarm board."""
import contextlib, json, os, random, time
import rbxpaths
from rbxpaths import WORK, KitError, read_json, write_json

REQUESTS, RESULTS, NUDGES = os.path.join(WORK, "team-requests"), os.path.join(WORK, "team-results"), os.path.join(WORK, "team-nudge")
MODELS, SWARM = os.path.join(WORK, "team-models.json"), os.path.join(WORK, "swarm")
INDEX = os.path.join(SWARM, "members.json")
BOARD_SHOWN, POST_SHOWN, MODELS_SHOWN, UNSEEN_SHOWN = 40, 400, 40, 12
ROLES, FINISHED = ("worker", "critic"), ("done", "refused")
PICKUP, MAX_WAIT, LEAD_WAIT, LEAD_BOARD_WAIT = 15, 840, 120, 60
RUN_ENDED = "This project's studio run was ended."
EARLY = {
    "ended": "the studio run was ended. Start nothing new: finish up and report",
    "paused": "the studio run was paused. Hand out nothing new; finish what you are doing and report",
    "message": "the user sent you a message. It reaches you when this turn ends, so end the turn with a short note "
               "(your experts keep working; wait for them again next turn)",
    "decision": "a decision or other news is waiting for you. Call rbx_stage action 'decisions', act on it, then wait again",
    "slice": "a studio Lead waits at most %d seconds at a time, so messages and decisions reach it. Call rbx_stage "
             "action 'decisions', act on anything new, then wait again" % LEAD_WAIT,
}

class TeamError(KitError): pass

def _result(rid):
    data = read_json(os.path.join(RESULTS, rid + ".json"))
    return data if isinstance(data, dict) else None

def _safe(rid):
    rid = str(rid or "").strip()
    if not rid or any(c in rid for c in '/\\:.*?"<>|'):
        raise TeamError('"%s" is not a task id. Ids look like w1731850000000abcd and come from spawn.' % rid)
    return rid

def _new_id(prefix):
    return "%s%d%s" % (prefix, int(time.time() * 1000), "".join(random.choice("abcdefghjkmnpqrstuvwxyz23456789") for _ in range(4)))

def _poll_request(rid, req, interval):
    path = os.path.join(REQUESTS, rid + ".json")
    write_json(path, req)
    deadline = time.time() + PICKUP
    while time.time() < deadline:
        if res := _result(rid): return res
        time.sleep(interval)
    rbxpaths.rm_quiet(path)
    return None

def _my_run():
    me, project = (os.environ.get("RBXKIT_AGENT_ID") or "").strip(), (os.environ.get("RBXKIT_PROJECT") or "").strip()
    if not me or not project: return None
    r = read_json(os.path.join(project, ".fridae", "studio.json"))
    return r if isinstance(r, dict) and r.get("lead") == me else None

def _ended(r):
    return bool(r) and r.get("on") is not True and isinstance(r.get("ended"), (int, float)) and not isinstance(r.get("ended"), bool)

def spawn(role, name, task, expert=None, ai=None, model=None, member=None):
    mine = (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip().lower()
    if mine in ROLES:
        raise TeamError("You were started as a %s by another agent, and such agents may not start more. Do the task "
                        "yourself and say in your reply what else is needed." % mine)
    entry, expert = None, str(expert or "").strip().lower()
    if expert and _ended(_my_run()):
        raise TeamError(RUN_ENDED + " Start no more experts: finish what you are doing and report.")
    if expert:
        import rbxroster
        entry = rbxroster.expert(expert, os.environ.get("RBXKIT_PROJECT") or None)
        if entry["kind"] not in ROLES:
            raise TeamError("The %s is the game's own chat, not a helper, so it cannot be started with rbx_team. Pick another expert." % entry["name"])
        role = entry["kind"]
    role, name, task = str(role or "").strip().lower(), " ".join(str(name or "").split()), str(task or "").strip()
    if role not in ROLES:
        raise TeamError('Give \'role\': "worker" (does a piece of the job) or "critic" (reviews work and reports problems).')
    if not name: raise TeamError('Give \'name\': a short title for the agent, such as "Shop UI" (34 characters at most).')
    if len(task) < 80:
        raise TeamError("The task is too short (%d characters; at least 80). The new agent starts knowing nothing: say what "
                        "to do, where (instance paths, file names), what is already done, what to leave alone, and what to report back." % len(task))
    rid = _new_id("w")
    req = {"id": rid, "from": os.environ.get("RBXKIT_AGENT_ID") or "", "role": role, "name": name[:34], "task": task, "created": time.time(),
           **{k: v for k, v in (("ai", str(ai or "").strip().lower()), ("model", str(model or "").strip()), ("member", str(member or "").strip()[:40])) if v},
           **({"expert": entry["id"], "expert_name": entry["name"], "expert_text": entry["text"], "writes": bool(entry["writes"])} if entry else {})}
    return rid, _poll_request(rid, req, 0.025)

def _ask_app(op, fields):
    rid = _new_id("q")
    res = _poll_request(rid, dict(fields, id=rid, op=op, **{"from": os.environ.get("RBXKIT_AGENT_ID") or ""}), 0.2)
    if res is None:
        raise TeamError("The app did not answer within %d seconds. The board only works when this chat runs inside the Fridae app with it open." % PICKUP)
    rbxpaths.rm_quiet(os.path.join(RESULTS, rid + ".json"))
    if res.get("status") == "refused": raise TeamError(res.get("reason") or "The app refused it.")
    return res.get("text") or "Done."

def _me():
    me, index = (os.environ.get("RBXKIT_AGENT_ID") or "").strip(), read_json(INDEX)
    entry = index.get(me) if isinstance(index, dict) and me else None
    if not isinstance(entry, dict) or not isinstance(entry.get("run"), str):
        raise TeamError("This chat is not part of a swarm, so it has no board. A Lead's swarm starts with its first rbx_team spawn in a project folder.")
    entry["board"] = os.path.join(SWARM, os.path.basename(entry["run"]), "board.jsonl")
    return entry

def read_board(path):
    out = []
    with contextlib.suppress(OSError):
        with open(path, encoding="utf-8") as f:
            for line in f:
                with contextlib.suppress(ValueError):
                    if isinstance(p := json.loads(line), dict): out.append(p)
    return out

def _plain(s):
    s = str(s or "")
    return bool(s) and len(s) <= 80 and all(c.isalnum() or c in "-_" for c in s)

def _seen_file(run_id, agent): return os.path.join(SWARM, run_id, "seen", agent) if _plain(run_id) and _plain(agent) else None

def seen(run_id, agent):
    try: return float(rbxpaths.slurp(_seen_file(run_id, agent)).strip())
    except (OSError, ValueError, TypeError): return 0.0

def mark_seen(run_id, agent, t):
    path = _seen_file(run_id, agent)
    try: t = float(t)
    except (TypeError, ValueError): return
    if path and t > seen(run_id, agent):
        with contextlib.suppress(OSError): rbxpaths.write_atomic(path, repr(t))

def _mark_shown(me, posts):
    if ts := [p.get("t") for p in posts if for_me(p, me) and isinstance(p.get("t"), (int, float))]:
        mark_seen(me["run"], os.environ.get("RBXKIT_AGENT_ID") or "", max(ts))

def for_me(post_item, me):
    if post_item.get("from") == me["name"]: return False
    if me.get("is_lead"): return True
    to = [str(t).lstrip("@").lower() for t in post_item.get("to") or []]
    return "all" in to or me["name"] in to or (me.get("role") and me["role"] in to)

def _show(posts, me=None):
    out = []
    for p in posts:
        text = " ".join(str(p.get("text") or "").split())
        if len(text) > POST_SHOWN: text = text[:POST_SHOWN] + " ..."
        out.append("%s[%.1f] @%s -> %s (%s): %s" % (
            "* " if me and for_me(p, me) else "  ", p.get("t") or 0, p.get("from"), " ".join(p.get("to") or []) or "board", p.get("kind"), text))
    return "\n".join(out)

def unseen_note():
    try:
        me = _me()
        since = seen(me["run"], os.environ.get("RBXKIT_AGENT_ID") or "")
        if not (new := [p for p in read_board(me["board"]) if (p.get("t") or 0) > since and for_me(p, me)]):
            return ""
        left = max(0, len(new) - UNSEEN_SHOWN)
        _mark_shown(me, new)
        return "\n".join(["[Fridae, live] New on the swarm's board for you (no need to read the board for these%s):"
                          % (", and %d older ones are on the board" % left if left else ""),
                          _show(new[left:]), "Answer with rbx_team action 'post' only when one needs an answer, then carry on."])
    except Exception:
        return ""

def post(to, text, kind="msg"):
    _me()
    to = [to] if isinstance(to, str) else (to or [])
    return _ask_app("post", {"to": [str(t).strip() for t in to if str(t).strip()],
                             "kind": str(kind or "msg").strip().lower(), "text": str(text or "").strip()})

def board(since=None, limit=None):
    me = _me()
    posts = read_board(me["board"])
    if since not in (None, ""): posts = [p for p in posts if (p.get("t") or 0) > float(since)]
    limit = max(1, min(BOARD_SHOWN, int(limit or BOARD_SHOWN)))
    left, posts = max(0, len(posts) - limit), posts[-limit:]
    if not posts: return "The board has no posts%s." % (" since then" if since not in (None, "") else "")
    head = "You are @%s. Posts marked * are for you.%s Newest last; pass since=<the last [t]> to read only newer ones.\n" % (
        me["name"], " (%d older posts not shown.)" % left if left else "")
    _mark_shown(me, posts)
    return head + _show(posts, me)

def wait_board(timeout=300, since=None):
    me = _me()
    timeout = max(1, min(MAX_WAIT, int(timeout or 300)))
    if me.get("is_lead"): timeout = min(timeout, LEAD_BOARD_WAIT)
    since, deadline = (float(since) if since not in (None, "") else time.time()), time.time() + timeout
    while True:
        if new := [p for p in read_board(me["board"]) if (p.get("t") or 0) > since and for_me(p, me)]:
            _mark_shown(me, new)
            return "New for you:\n" + _show(new[-BOARD_SHOWN:], me)
        if time.time() >= deadline:
            return (("Nothing new after %d seconds. Do not wait again: give the user a short update if there is news, "
                     "then end your turn. You are woken with one line when a post needs you, and new posts are shown "
                     "to you at your next step while you work.") if me.get("is_lead")
                    else "Nothing new for you after %d seconds. If you have nothing else to do, end your turn: you are woken when a post mentions you.") % timeout
        time.sleep(0.5)

def studio_turn(op):
    op = str(op or "status").strip().lower()
    if op not in ("take", "give", "status"):
        raise TeamError("Give 'op': take (before changing the Studio place), give (as soon as you are done) or status.")
    return _ask_app("studio", {"turn": op})

def known():
    try: names = os.listdir(RESULTS)
    except OSError: return []
    out = []
    for n in names:
        if n.endswith(".json") and (res := _result(n[:-5])):
            res.setdefault("id", n[:-5])
            out.append(res)
    return sorted(out, key=lambda r: str(r.get("id")))

def _take_nudge():
    me = (os.environ.get("RBXKIT_AGENT_ID") or "").strip()
    if not me or any(c in me for c in "/\\:.") or not os.path.exists(path := os.path.join(NUDGES, me)):
        return None
    data = read_json(path)
    rbxpaths.rm_quiet(path)
    return data if isinstance(data, dict) else {}

def _early(r, since):
    if r is not None:
        if _ended(r): return "ended" if r["ended"] >= since else None
        if r.get("on") is True and r.get("paused") is True: return "paused"
    nudge = _take_nudge() if r is not None and r.get("on") is True else None
    return ("message" if nudge.get("typed") else "decision") if nudge is not None else None

def wait(ids, timeout=600):
    ids = [_safe(i) for i in ids or []]
    if not ids: raise TeamError("Give 'ids': the task ids to wait for (spawn returns them).")
    timeout, began = max(1, min(MAX_WAIT, int(timeout or 600))), time.time()
    first = _my_run()
    lead = first is not None and not _ended(first)
    slice_end, deadline = (began + LEAD_WAIT if lead else None), began + timeout
    while True:
        res = {i: _result(i) for i in ids}
        if all(r and r.get("status") in FINISHED for r in res.values()) or time.time() >= deadline: return res, None
        if lead:
            if why := _early(_my_run(), began): return res, why
            if time.time() >= slice_end: return res, "slice"
        time.sleep(0.5)

def models(ai=None):
    data = read_json(MODELS)
    ais = data.get("ais") if isinstance(data, dict) else None
    if not isinstance(ais, list) or not ais:
        raise TeamError("The app has not listed its AIs' models. This only works when this chat runs inside the Fridae app with it open; if it is, try again in a few seconds.")
    ais = [a for a in ais if isinstance(a, dict) and isinstance(a.get("id"), str) and a["id"]]
    if not ais: raise TeamError("The app's list of models could not be read. Try again in a few seconds.")
    known_ids, want = ", ".join(a["id"] for a in ais), str(ai or "").strip().lower()
    if want:
        if not (ais := [a for a in ais if a["id"] == want]):
            raise TeamError('"%s" is not an AI this app runs agents on. Use one of %s, or leave ai out to list them all.' % (want, known_ids))
    out = ["Where an agent can run (rbx_team spawn's 'ai' and 'model'; leave both out and it runs like you). Model ids are given exactly as written here."]
    if data.get("lead_may_pick") is False:
        out.append('The user has switched off "The Lead may pick an AI for a job" in Setup, so leave ai and model out: this list is for your information only.')
    for a in ais:
        head = "%s (%s): " % (a["id"], a["name"] if isinstance(a.get("name"), str) and a["name"] else a["id"])
        ids = [m for m in a["models"] if isinstance(m, str)] if isinstance(a.get("models"), list) else []
        if not a.get("installed"): out.append(head + "not installed")
        elif not ids: out.append(head + "its model list has not arrived yet (a model you name is passed on as it is)")
        else:
            shown = ids if want or len(ids) <= MODELS_SHOWN else ids[:MODELS_SHOWN]
            more = "" if len(shown) == len(ids) else ' ... and %d more (give ai "%s" to see them all)' % (len(ids) - len(shown), a["id"])
            default = a["default"] if isinstance(a.get("default"), str) and a["default"] else "its own choice"
            out.append("%sdefault model %s. Models: %s%s" % (head, default, ", ".join(shown), more))
        if isinstance(a.get("note"), str) and a["note"]: out.append("  note: %s" % a["note"])
    return "\n".join(out)

def _line(rid, r):
    if not r: return "%s  unknown: the app has no record of this task" % rid
    return "%s  %-8s %-7s %s%s" % (rid, r.get("status") or "?", r.get("role") or "", r.get("name") or "",
                                   "  (%s)" % r["reason"] if r.get("status") == "refused" and r.get("reason") else "")

def run(action, a=None):
    a, action = a or {}, (action or "status").lower()
    if action == "spawn":
        rid, res = spawn(a.get("role"), a.get("name"), a.get("task"), expert=a.get("expert"), ai=a.get("ai"), model=a.get("model"), member=a.get("member"))
        if res is None:
            return ("NOT STARTED. The app did not pick up the request within %d seconds, so it was withdrawn. Extra agents "
                    "only work when this chat runs inside the Fridae app with it open. Carry on by yourself." % PICKUP)
        if (status := res.get("status")) == "refused":
            return "REFUSED: %s\nThe agent was not started. Carry on by yourself." % (res.get("reason") or "the app gave no reason")
        where = ("\nruns on: %s%s" % (res["ai"], (" (model %s)" % res["model"]) if res.get("model") else " (its default model)")
                 if res.get("ai") else "") + ("\nnote: %s" % res["note"] if res.get("note") else "")
        return ('id: %s\nstatus: %s%s\n%s "%s" was started. Keep working on your own part, then collect its report with '
                'rbx_team action \'wait\' and ids ["%s"].' % (rid, status, where, (res.get("role") or a.get("role") or "agent").capitalize(),
                                                              res.get("name") or a.get("name"), rid))
    if action == "status":
        ids = [_safe(i) for i in a.get("ids") or []]
        rows = [(i, _result(i)) for i in ids] if ids else [(str(r.get("id")), r) for r in known()]
        return "No tasks yet. Start one with action 'spawn'." if not rows else "id                     status   role    name\n" + "\n".join(_line(i, r) for i, r in rows)
    if action == "wait":
        t0 = time.time()
        res, why = wait(a.get("ids"), a.get("timeout"))
        left = [i for i, r in res.items() if not r or r.get("status") not in FINISHED]
        out = [l for i, r in res.items() for l in ([_line(i, r)] + ([(r.get("text") or "(the agent finished without a reply)").strip()] if r and r.get("status") == "done" else []) + [""])]
        if left and why:
            out.append("Returned early after %d seconds: %s. Still running: %s. They have not failed and keep working; collect them with wait later." % (time.time() - t0, EARLY[why], ", ".join(left)))
        elif left:
            out.append("Still not finished after %d seconds: %s. Call wait again, or carry on and check later with 'status'." % (time.time() - t0, ", ".join(left)))
        else:
            out.append("All finished. Check the work yourself before reporting it as done.")
        return "\n".join(out)
    if action == "models": return models(a.get("ai"))
    if action == "post": return post(a.get("to"), a.get("text"), a.get("kind"))
    if action == "board": return board(a.get("since"), a.get("limit"))
    if action == "wait_board": return wait_board(a.get("timeout"), a.get("since"))
    if action == "studio_turn": return studio_turn(a.get("op"))
    raise TeamError("Unknown action '%s'. Use spawn, status, wait, models, post, board, wait_board or studio_turn." % action)
