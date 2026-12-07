"""Per-project Kanban board in <project>/.fridae/board.json."""
import json, os, shutil, time, uuid

import rbxpaths
from rbxpaths import KitError

COLUMNS = {"todo": "To do", "doing": "Working on", "needs": "Needs you", "done": "Done"}
ALIASES = {"to do": "todo", "backlog": "todo", "working": "doing", "in progress": "doing", "working on": "doing",
           "needs you": "needs", "needs_you": "needs", "blocked": "needs", "finished": "done"}

def _column(name, default):
    c = ALIASES.get((name or default or "").strip().lower(), (name or default or "").strip().lower())
    if c not in COLUMNS:
        raise KitError("column must be one of: " + ", ".join(COLUMNS) + ".")
    return c

def board_file(project):
    return os.path.join(project, ".fridae", "board.json")

def load(project):
    path = board_file(project)
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except FileNotFoundError:
        return {"cards": []}
    except (OSError, ValueError):
        data = None
    if isinstance(data, dict) and isinstance(data.get("cards"), list):
        return data
    if os.path.exists(path):
        try:
            shutil.copyfile(path, path + ".bad")
        except OSError:
            pass
        raise KitError("The board file (%s) cannot be read, so it was left as it is (a copy is beside it as board.json.bad). "
                       "Fix or delete it, then try again." % path)
    return {"cards": []}

def save(project, data):
    rbxpaths.write_json(board_file(project), data, indent=1)

def _text(val, name):
    if val is None:
        return ""
    if isinstance(val, (str, int, float)) and not isinstance(val, bool):
        return str(val).strip()
    raise KitError("%s must be text." % name)

def _find(data, card_id):
    card_id = _text(card_id, "id")
    for c in data["cards"]:
        if isinstance(c, dict) and str(c.get("id") or "") == card_id:
            return c
    raise KitError("No card with id %r. Call with action 'list' to see the ids." % card_id)

def _show(data):
    lines, valid = [], [c for c in data["cards"] if isinstance(c, dict)]
    for col, title in COLUMNS.items():
        all_in_col = [c for c in valid if c.get("column") == col]
        lines.append("%s (%d)" % (title, len(all_in_col)))
        for c in (all_in_col[-12:] if col == "done" else all_in_col):
            cnote, cby = (str(c["note"]) if c.get("note") else ""), (str(c["by"]) if c.get("by") else "")
            lines.append("  [%s] %s%s%s" % (str(c.get("id") or "?"), str(c.get("title") or "(untitled)"),
                                            " - " + cnote if cnote else "", "  (" + cby + ")" if cby else ""))
    return "\n".join(lines)

def run(action, a):
    project = (a.get("project") or os.environ.get("RBXKIT_PROJECT") or "").strip()
    if not project or not os.path.isdir(project):
        raise KitError("This chat has no project, so there is no board. Boards belong to project folders.")
    if action in ("add", "move", "update"):
        with rbxpaths.locked(board_file(project) + ".lock", 5.0, 10.0,
                             KitError("Another agent is changing the board. Try again in a moment.")):
            return _change(project, action, a)
    return _change(project, action, a)

def _change(project, action, a):
    data, now = load(project), time.time()
    if action == "list":
        return _show(data)
    if action == "add":
        title = _text(a.get("title"), "title")
        if not title:
            raise KitError("Give the card a short title: what is being done, or what the user needs to do.")
        card = {"id": uuid.uuid4().hex[:6], "title": title[:120], "note": _text(a.get("note"), "note")[:600],
                "column": _column(a.get("column"), "doing"), "by": os.environ.get("RBXKIT_AGENT_NAME") or "agent",
                "chat": os.environ.get("RBXKIT_AGENT_ID") or "", "created": now, "updated": now}
        data["cards"].append(card)
        save(project, data)
        return "Added [%s] to %s.\n\n%s" % (card["id"], COLUMNS[card["column"]], _show(data))
    if action in ("move", "update"):
        card = _find(data, a.get("id"))
        if a.get("column"):
            card["column"] = _column(a.get("column"), None)
        if a.get("title") is not None:
            t = _text(a.get("title"), "title")
            if t:
                card["title"] = t[:120]
        if a.get("note") is not None:
            card["note"] = _text(a.get("note"), "note")[:600]
        card["updated"] = now
        data["cards"].remove(card)
        data["cards"].append(card)
        save(project, data)
        return "Card [%s] is now in %s.\n\n%s" % (card.get("id", "?"), COLUMNS.get(card.get("column"), str(card.get("column") or "")), _show(data))
    raise KitError("action must be list, add, move or update.")
