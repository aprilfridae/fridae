"""Ask the desktop app to start extra agents, and collect what they report.

The app watches the work folder. This module only writes requests and reads
results; the app does the rest.

  request   WORK/team-requests/<id>.json   written here (as .tmp, then renamed)
            {"id", "from", "role": "worker" | "critic", "name", "task", "created"}
            plus, when an expert from the Studio roster was asked for (rbxroster, filled in here, not by the app):
            "expert": id, "expert_name", "expert_text", "writes": bool; "role" is then the expert's kind
  result    WORK/team-results/<id>.json    written and updated by the app
            {"id", "agent", "name", "role", "status": "running" | "done" | "refused", "reason", "text"}
            and, from spawn, where it runs: "ai", "model" and "note" (when that is not what was asked for, and why)
  models    WORK/team-models.json          kept up to date by the app: what each AI offers
            {"lead_may_pick", "ais": [{"id", "name", "installed", "default", "models": [ids], "note"}]}

A worker does a piece of the job; a critic reviews work and reports problems.
Agents started this way cannot start more.

The swarm (app-rs/src/swarm.rs): a Lead's experts work at once, each writer in its own copy, on one board.
  index     WORK/swarm/members.json        the app's: {agent id: {"run", "name", "role", "lead", "board", "is_lead"}}
  board     WORK/swarm/<run>/board.jsonl   the app's: one post per line {"t", "from", "to", "kind", "text"}
  post and the Studio turn go through the app as requests {"id", "op": "post" | "studio", "from", ...}; their results
  are read once and removed (so 'status' never lists them).
  seen      WORK/swarm/<run>/seen/<agent id>  the time of the newest post this member was shown (only moved forward):
            the board is a live thread (app-rs/src/swarm/live.rs). The app's hook shows Claude and Gemini what is new at
            their next step; every tool result of ours carries it too (`unseen_note`), and 'board' and 'wait_board' mark
            what they show. The app does not send a member again what it was shown.
"""
import json, os, random, time

import rbxpaths
from rbxpaths import WORK, KitError, read_json, write_json

REQUESTS = os.path.join(WORK, "team-requests")
RESULTS = os.path.join(WORK, "team-results")
NUDGES = os.path.join(WORK, "team-nudge")  # WORK/team-nudge/<agent id>: the app has something waiting for that Lead
MODELS = os.path.join(WORK, "team-models.json")
SWARM = os.path.join(WORK, "swarm")
INDEX = os.path.join(SWARM, "members.json")
BOARD_SHOWN = 40   # posts a member reads at once ('board'), to save tokens
POST_SHOWN = 400   # characters of one post shown when reading the board
MODELS_SHOWN = 40  # of one AI's models, when every AI is listed (Cursor offers hundreds)
ROLES = ("worker", "critic")
FINISHED = ("done", "refused")
PICKUP = 15       # seconds to wait for the app to answer a spawn
MAX_WAIT = 840
LEAD_WAIT = 120   # a studio run's Lead waits at most this long at a time, so messages and decisions reach it
LEAD_BOARD_WAIT = 60  # a swarm's Lead waits on the board at most this long: it sees new posts at its next step anyway
UNSEEN_SHOWN = 12     # posts appended to a tool result at once
RUN_ENDED = "This project's studio run was ended."


class TeamError(KitError):
    pass


def _result(rid):
    data = read_json(os.path.join(RESULTS, rid + ".json"))  # None while missing, or caught halfway through being written
    return data if isinstance(data, dict) else None


def _safe(rid):
    rid = str(rid or "").strip()
    if not rid or any(c in rid for c in "/\\:.*?\"<>|"):
        raise TeamError("\"%s\" is not a task id. Ids look like w1731850000000abcd and come from spawn." % rid)
    return rid


def _my_run():
    """The studio run this chat leads ({"on", "paused", "ended", ...} from <project>/.fridae/studio.json), or None
    when it leads none (no project, no run, or another chat's run)."""
    me = (os.environ.get("RBXKIT_AGENT_ID") or "").strip()
    project = (os.environ.get("RBXKIT_PROJECT") or "").strip()
    if not me or not project:
        return None
    run = read_json(os.path.join(project, ".fridae", "studio.json"))
    return run if isinstance(run, dict) and run.get("lead") == me else None


def _ended(run):
    return bool(run) and run.get("on") is not True and isinstance(run.get("ended"), (int, float)) \
        and not isinstance(run.get("ended"), bool)


def spawn(role, name, task, expert=None, ai=None, model=None, member=None):
    mine = (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip().lower()
    if mine in ROLES:
        raise TeamError("You were started as a %s by another agent, and such agents may not start more. Do the task "
                        "yourself and say in your reply what else is needed." % mine)
    entry = None
    expert = str(expert or "").strip().lower()
    if expert and _ended(_my_run()):
        raise TeamError(RUN_ENDED + " Start no more experts: finish what you are doing and report.")
    if expert:
        import rbxroster  # lazy: only Studio mode needs the roster
        entry = rbxroster.expert(expert, os.environ.get("RBXKIT_PROJECT") or None)  # KitError lists the valid ids
        if entry["kind"] not in ROLES:
            raise TeamError("The %s is the game's own chat, not a helper, so it cannot be started with rbx_team. Pick another "
                            "expert." % entry["name"])
        role = entry["kind"]  # the roster decides what the helper is started as
    role = str(role or "").strip().lower()
    if role not in ROLES:
        raise TeamError("Give 'role': \"worker\" (does a piece of the job) or \"critic\" (reviews work and reports problems).")
    name = " ".join(str(name or "").split())
    if not name:
        raise TeamError("Give 'name': a short title for the agent, such as \"Shop UI\" (34 characters at most).")
    task = str(task or "").strip()
    if len(task) < 80:
        raise TeamError("The task is too short (%d characters; at least 80). The new agent starts knowing nothing: say what "
                        "to do, where (instance paths, file names), what is already done, what to leave alone, and what to "
                        "report back." % len(task))
    rid = "w%d%s" % (int(time.time() * 1000), "".join(random.choice("abcdefghjkmnpqrstuvwxyz23456789") for _ in range(4)))
    req = {"id": rid, "from": os.environ.get("RBXKIT_AGENT_ID") or "", "role": role, "name": name[:34], "task": task,
           "created": time.time()}
    # where it runs (optional): the app checks it, and the user's Setup > Experts table wins over it
    ai = str(ai or "").strip().lower()
    model = str(model or "").strip()
    if ai:
        req["ai"] = ai
    if model:
        req["model"] = model
    member = str(member or "").strip()
    if member:
        req["member"] = member[:40]  # its handle on the swarm's board ("@shop-ui"); the app makes it unique
    if entry:
        req.update({"expert": entry["id"], "expert_name": entry["name"], "expert_text": entry["text"],
                    "writes": bool(entry["writes"])})
    os.makedirs(REQUESTS, exist_ok=True)
    path = os.path.join(REQUESTS, rid + ".json")
    write_json(path, req)
    deadline = time.time() + PICKUP
    while time.time() < deadline:
        res = _result(rid)
        if res:
            return rid, res
        time.sleep(0.025)
    try:
        os.remove(path)  # nobody took it: do not leave it to start an agent later, unannounced
    except OSError:
        pass
    return rid, None


def _new_id(prefix):
    return "%s%d%s" % (prefix, int(time.time() * 1000), "".join(random.choice("abcdefghjkmnpqrstuvwxyz23456789") for _ in range(4)))


def _ask_app(op, fields):
    """A request the app answers at once (a post, the Studio turn): its result, read once and removed."""
    rid = _new_id("q")
    req = dict(fields, id=rid, op=op, **{"from": os.environ.get("RBXKIT_AGENT_ID") or ""})
    os.makedirs(REQUESTS, exist_ok=True)
    path = os.path.join(REQUESTS, rid + ".json")
    write_json(path, req)
    deadline = time.time() + PICKUP
    while time.time() < deadline:
        res = _result(rid)
        if res:
            try:
                os.remove(os.path.join(RESULTS, rid + ".json"))
            except OSError:
                pass
            if res.get("status") == "refused":
                raise TeamError(res.get("reason") or "The app refused it.")
            return res.get("text") or "Done."
        time.sleep(0.2)
    try:
        os.remove(path)
    except OSError:
        pass
    raise TeamError("The app did not answer within %d seconds. The board only works when this chat runs inside the "
                    "Fridae app with it open." % PICKUP)


def _me():
    """This chat in the swarm ({"run", "name", "role", "lead", "board", "is_lead"}), or a TeamError."""
    me = (os.environ.get("RBXKIT_AGENT_ID") or "").strip()
    index = read_json(INDEX)
    entry = index.get(me) if isinstance(index, dict) and me else None
    if not isinstance(entry, dict) or not isinstance(entry.get("run"), str):
        raise TeamError("This chat is not part of a swarm, so it has no board. A Lead's swarm starts with its first "
                        "rbx_team spawn in a project folder.")
    entry["board"] = os.path.join(SWARM, os.path.basename(entry["run"]), "board.jsonl")  # never a path from the file
    return entry


def read_board(path):
    out = []
    try:
        with open(path, encoding="utf-8") as f:
            for line in f:
                try:
                    p = json.loads(line)
                except ValueError:
                    continue  # (a line being written)
                if isinstance(p, dict):
                    out.append(p)
    except OSError:
        pass
    return out


def _plain(s):
    s = str(s or "")
    return bool(s) and len(s) <= 80 and all(c.isalnum() or c in "-_" for c in s)


def _seen_file(run, agent):
    if not (_plain(run) and _plain(agent)):
        return None
    return os.path.join(SWARM, run, "seen", agent)


def seen(run, agent):
    """The time of the newest post this member was shown (0 when never)."""
    path = _seen_file(run, agent)
    try:
        with open(path, encoding="utf-8") as f:
            return float(f.read().strip())
    except (OSError, ValueError, TypeError):
        return 0.0


def mark_seen(run, agent, t):
    """This member was shown every post up to `t` (never moved back)."""
    path = _seen_file(run, agent)
    try:
        t = float(t)
    except (TypeError, ValueError):
        return
    if not path or not t > seen(run, agent):
        return
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = "%s.%d.tmp" % (path, os.getpid())
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(repr(t))
        rbxpaths.replace(tmp, path)
    except OSError:
        try:
            os.remove(tmp)
        except OSError:
            pass


def _mark_shown(me, posts):
    ts = [p.get("t") for p in posts if for_me(p, me) and isinstance(p.get("t"), (int, float))]
    if ts:
        mark_seen(me["run"], os.environ.get("RBXKIT_AGENT_ID") or "", max(ts))


def unseen_note():
    """New posts for this chat it has not been shown, as lines to add to a tool result (marking them shown), or ""
    when it is in no swarm or there is nothing new. Never raises."""
    try:
        me = _me()
    except Exception:
        return ""
    try:
        agent = os.environ.get("RBXKIT_AGENT_ID") or ""
        since = seen(me["run"], agent)
        new = [p for p in read_board(me["board"]) if (p.get("t") or 0) > since and for_me(p, me)]
        if not new:
            return ""
        left = max(0, len(new) - UNSEEN_SHOWN)
        lines = ["[Fridae, live] New on the swarm's board for you (no need to read the board for these%s):"
                 % (", and %d older ones are on the board" % left if left else "")]
        lines.append(_show(new[left:]))
        lines.append("Answer with rbx_team action 'post' only when one needs an answer, then carry on.")
        _mark_shown(me, new)
        return "\n".join(lines)
    except Exception:
        return ""


def for_me(post, me):
    """Whether a post mentions this member (name, role or everyone); the Lead hears every post but its own."""
    if post.get("from") == me["name"]:
        return False
    if me.get("is_lead"):
        return True
    to = [str(t).lstrip("@").lower() for t in post.get("to") or []]
    return "all" in to or me["name"] in to or (me.get("role") and me["role"] in to)


def _show(posts, me=None):
    lines = []
    for p in posts:
        text = " ".join(str(p.get("text") or "").split())
        if len(text) > POST_SHOWN:
            text = text[:POST_SHOWN] + " ..."
        to = " ".join(p.get("to") or []) or "board"
        mark = "* " if me and for_me(p, me) else "  "
        lines.append("%s[%.1f] @%s -> %s (%s): %s" % (mark, p.get("t") or 0, p.get("from"), to, p.get("kind"), text))
    return "\n".join(lines)


def post(to, text, kind="msg"):
    _me()
    if isinstance(to, str):
        to = [to]
    to = [str(t).strip() for t in to or [] if str(t).strip()]
    kind = str(kind or "msg").strip().lower()
    return _ask_app("post", {"to": to, "kind": kind, "text": str(text or "").strip()})


def board(since=None, limit=None):
    me = _me()
    posts = read_board(me["board"])
    if since not in (None, ""):
        posts = [p for p in posts if (p.get("t") or 0) > float(since)]
    limit = max(1, min(BOARD_SHOWN, int(limit or BOARD_SHOWN)))
    left = max(0, len(posts) - limit)
    posts = posts[-limit:]
    if not posts:
        return "The board has no posts%s." % (" since then" if since not in (None, "") else "")
    head = "You are @%s. Posts marked * are for you.%s Newest last; pass since=<the last [t]> to read only newer ones.\n" % (
        me["name"], " (%d older posts not shown.)" % left if left else "")
    _mark_shown(me, posts)
    return head + _show(posts, me)


def wait_board(timeout=300, since=None):
    """Wait for a post that mentions this member (the Lead: any post), newer than `since` (default: now)."""
    me = _me()
    timeout = max(1, min(MAX_WAIT, int(timeout or 300)))
    if me.get("is_lead"):
        timeout = min(timeout, LEAD_BOARD_WAIT)  # the Lead stays free for the user: see LEAD_BOARD_WAIT
    since = float(since) if since not in (None, "") else time.time()
    deadline = time.time() + timeout
    while True:
        new = [p for p in read_board(me["board"]) if (p.get("t") or 0) > since and for_me(p, me)]
        if new:
            _mark_shown(me, new)
            return "New for you:\n" + _show(new[-BOARD_SHOWN:], me)
        if time.time() >= deadline:
            if me.get("is_lead"):
                return ("Nothing new after %d seconds. Do not wait again: give the user a short update if there is news, "
                        "then end your turn. You are woken with one line when a post needs you, and new posts are shown "
                        "to you at your next step while you work." % timeout)
            return ("Nothing new for you after %d seconds. If you have nothing else to do, end your turn: you are woken "
                    "when a post mentions you." % timeout)
        time.sleep(0.5)


def studio_turn(op):
    op = str(op or "status").strip().lower()
    if op not in ("take", "give", "status"):
        raise TeamError("Give 'op': take (before changing the Studio place), give (as soon as you are done) or status.")
    return _ask_app("studio", {"turn": op})


def known():
    """Every task that has a result file, oldest first."""
    try:
        names = os.listdir(RESULTS)
    except OSError:
        return []
    out = []
    for n in names:
        res = _result(n[:-5]) if n.endswith(".json") else None
        if res:
            res.setdefault("id", n[:-5])
            out.append(res)
    return sorted(out, key=lambda r: str(r.get("id")))


def _take_nudge():
    """What the app has waiting for this chat ({"typed": n, "wakes": n}), taken so the next wait does not return
    for it again; None when there is nothing."""
    me = (os.environ.get("RBXKIT_AGENT_ID") or "").strip()
    if not me or any(c in me for c in "/\\:."):
        return None
    path = os.path.join(NUDGES, me)
    if not os.path.exists(path):
        return None
    data = read_json(path)
    try:
        os.remove(path)
    except OSError:
        pass
    return data if isinstance(data, dict) else {}


def _early(run, since):
    """Why a studio Lead's wait (begun at `since`) should return now, or None. A run that ended before the wait began is
    no run at all: the former Lead's chat then waits on its helpers like any chat."""
    if run is not None:
        if _ended(run):
            return "ended" if run["ended"] >= since else None
        if run.get("on") is True and run.get("paused") is True:
            return "paused"
    nudge = _take_nudge() if run is not None and run.get("on") is True else None
    if nudge is not None:
        return "message" if nudge.get("typed") else "decision"
    return None


def wait(ids, timeout=600):
    """Wait for the tasks to finish; returns ({id: result}, why) where `why` is None (all finished, or the time ran
    out) or why a studio run's Lead was handed back early: "ended", "paused", "message", "decision" or "slice"
    (LEAD_WAIT passed). Callers that lead no studio run wait as before."""
    ids = [_safe(i) for i in ids or []]
    if not ids:
        raise TeamError("Give 'ids': the task ids to wait for (spawn returns them).")
    timeout = max(1, min(MAX_WAIT, int(timeout or 600)))
    began = time.time()
    first = _my_run()
    lead = first is not None and not _ended(first)  # an ended run's former Lead waits as before
    slice_end = began + LEAD_WAIT if lead else None
    deadline = began + timeout
    while True:
        res = {i: _result(i) for i in ids}
        if all(r and r.get("status") in FINISHED for r in res.values()) or time.time() >= deadline:
            return res, None
        if lead:
            why = _early(_my_run(), began)
            if why:
                return res, why
            if time.time() >= slice_end:
                return res, "slice"
        time.sleep(0.5)


EARLY = {
    "ended": "the studio run was ended. Start nothing new: finish up and report",
    "paused": "the studio run was paused. Hand out nothing new; finish what you are doing and report",
    "message": "the user sent you a message. It reaches you when this turn ends, so end the turn with a short note "
               "(your experts keep working; wait for them again next turn)",
    "decision": "a decision or other news is waiting for you. Call rbx_stage action 'decisions', act on it, then wait again",
    "slice": "a studio Lead waits at most %d seconds at a time, so messages and decisions reach it. Call rbx_stage "
             "action 'decisions', act on anything new, then wait again" % LEAD_WAIT,
}


def models(ai=None):
    """What each AI offers, as text: whether it is installed, its default model and its model ids, with what the app
    knows about why an AI has few (OpenCode that is not signed in). `ai` lists that one in full."""
    data = read_json(MODELS)
    ais = data.get("ais") if isinstance(data, dict) else None
    if not isinstance(ais, list) or not ais:
        raise TeamError("The app has not listed its AIs' models. This only works when this chat runs inside the Fridae app "
                        "with it open; if it is, try again in a few seconds.")
    # only entries shaped as the app writes them (the file is the app's, but nothing here trusts its shape)
    ais = [a for a in ais if isinstance(a, dict) and isinstance(a.get("id"), str) and a["id"]]
    if not ais:
        raise TeamError("The app's list of models could not be read. Try again in a few seconds.")
    known = ", ".join(a["id"] for a in ais)
    want = str(ai or "").strip().lower()
    if want:
        ais = [a for a in ais if a["id"] == want]
        if not ais:
            raise TeamError("\"%s\" is not an AI this app runs agents on. Use one of %s, or leave ai out to list them all."
                            % (want, known))
    out = ["Where an agent can run (rbx_team spawn's 'ai' and 'model'; leave both out and it runs like you). Model ids "
           "are given exactly as written here."]
    if data.get("lead_may_pick") is False:
        out.append("The user has switched off \"The Lead may pick an AI for a job\" in Setup, so leave ai and model out: "
                   "this list is for your information only.")
    for a in ais:
        head = "%s (%s): " % (a["id"], a["name"] if isinstance(a.get("name"), str) and a["name"] else a["id"])
        ids = [m for m in a["models"] if isinstance(m, str)] if isinstance(a.get("models"), list) else []
        if not a.get("installed"):
            out.append(head + "not installed")
        elif not ids:
            out.append(head + "its model list has not arrived yet (a model you name is passed on as it is)")
        else:
            shown = ids if want or len(ids) <= MODELS_SHOWN else ids[:MODELS_SHOWN]
            more = "" if len(shown) == len(ids) else " ... and %d more (give ai \"%s\" to see them all)" % (len(ids) - len(shown), a["id"])
            default = a["default"] if isinstance(a.get("default"), str) and a["default"] else "its own choice"
            out.append("%sdefault model %s. Models: %s%s" % (head, default, ", ".join(shown), more))
        if isinstance(a.get("note"), str) and a["note"]:
            out.append("  note: %s" % a["note"])
    return "\n".join(out)


def _line(rid, r):
    if not r:
        return "%s  unknown: the app has no record of this task" % rid
    return "%s  %-8s %-7s %s%s" % (rid, r.get("status") or "?", r.get("role") or "", r.get("name") or "",
                                   "  (%s)" % r["reason"] if r.get("status") == "refused" and r.get("reason") else "")


def run(action, a=None):
    """Do one action and return the text to show. Raises TeamError with a plain message."""
    a = a or {}
    action = (action or "status").lower()
    if action == "spawn":
        rid, res = spawn(a.get("role"), a.get("name"), a.get("task"), expert=a.get("expert"), ai=a.get("ai"),
                         model=a.get("model"), member=a.get("member"))
        if res is None:
            return ("NOT STARTED. The app did not pick up the request within %d seconds, so it was withdrawn. Extra agents "
                    "only work when this chat runs inside the Fridae app with it open. Carry on by yourself." % PICKUP)
        status = res.get("status")
        if status == "refused":
            return "REFUSED: %s\nThe agent was not started. Carry on by yourself." % (res.get("reason") or "the app gave no reason")
        where = ""
        if res.get("ai"):
            where = "\nruns on: %s%s" % (res["ai"], (" (model %s)" % res["model"]) if res.get("model") else " (its default model)")
        if res.get("note"):
            where += "\nnote: %s" % res["note"]
        return ("id: %s\nstatus: %s%s\n%s \"%s\" was started. Keep working on your own part, then collect its report with "
                "rbx_team action 'wait' and ids [\"%s\"]." % (rid, status, where, (res.get("role") or a.get("role") or "agent").capitalize(),
                                                            res.get("name") or a.get("name"), rid))
    if action == "status":
        ids = [_safe(i) for i in a.get("ids") or []]
        rows = [(i, _result(i)) for i in ids] if ids else [(str(r.get("id")), r) for r in known()]
        if not rows:
            return "No tasks yet. Start one with action 'spawn'."
        return "id                     status   role    name\n" + "\n".join(_line(i, r) for i, r in rows)
    if action == "wait":
        t0 = time.time()
        res, why = wait(a.get("ids"), a.get("timeout"))
        left = [i for i, r in res.items() if not r or r.get("status") not in FINISHED]
        out = []
        for i, r in res.items():
            out.append(_line(i, r))
            if r and r.get("status") == "done":
                out.append((r.get("text") or "(the agent finished without a reply)").strip())
            out.append("")
        if left and why:
            out.append("Returned early after %d seconds: %s. Still running: %s. They have not failed and keep working; "
                       "collect them with wait later." % (time.time() - t0, EARLY[why], ", ".join(left)))
        elif left:
            out.append("Still not finished after %d seconds: %s. Call wait again, or carry on and check later with 'status'."
                       % (time.time() - t0, ", ".join(left)))
        else:
            out.append("All finished. Check the work yourself before reporting it as done.")
        return "\n".join(out)
    if action == "models":
        return models(a.get("ai"))
    if action == "post":
        return post(a.get("to"), a.get("text"), a.get("kind"))
    if action == "board":
        return board(a.get("since"), a.get("limit"))
    if action == "wait_board":
        return wait_board(a.get("timeout"), a.get("since"))
    if action == "studio_turn":
        return studio_turn(a.get("op"))
    raise TeamError("Unknown action '%s'. Use spawn, status, wait, models, post, board, wait_board or studio_turn." % action)
