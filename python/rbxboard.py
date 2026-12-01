"""The game's board: what is being worked on, what is done, and what the user needs to do.

One board per game project, kept in <project>/.fridae/board.json so it travels with the game (and its git history).
The Fridae app shows it as a board the user can move cards on; agents read and update it with rbx_board.
"""
import json
import os
import time
import uuid

import rbxpaths
from rbxpaths import KitError

COLUMNS = {"todo": "To do", "doing": "Working on", "needs": "Needs you", "done": "Done"}
ALIASES = {"to do": "todo", "backlog": "todo", "working": "doing", "in progress": "doing", "working on": "doing",
           "needs you": "needs", "needs_you": "needs", "blocked": "needs", "finished": "done"}


def _column(name, default):
    c = (name or default or "").strip().lower()
    c = ALIASES.get(c, c)
    if c not in COLUMNS:
        raise KitError("column must be one of: " + ", ".join(COLUMNS) + ".")
    return c


def board_file(project):
    return os.path.join(project, ".fridae", "board.json")


def load(project):
    """The board's cards. A board file that is there but does not read is copied to board.json.bad and refused, so a
    change never writes an empty board over the cards that were in it."""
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
            import shutil
            shutil.copyfile(path, path + ".bad")
        except OSError:
            pass
        raise KitError("The board file (%s) cannot be read, so it was left as it is (a copy is beside it as board.json.bad). "
                       "Fix or delete it, then try again." % path)
    return {"cards": []}


def save(project, data):
    path = board_file(project)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    rbxpaths.write_json(path, data, indent=1)       # a temporary file of its own: another writer never shares it


def _find(data, card_id):
    card_id = (card_id or "").strip()
    for c in data["cards"]:
        if c["id"] == card_id:
            return c
    raise KitError("No card with id %r. Call with action 'list' to see the ids." % card_id)


def _show(data):
    lines = []
    for col, title in COLUMNS.items():
        cards = [c for c in data["cards"] if c.get("column") == col]
        if col == "done":
            cards = cards[-12:]
        lines.append("%s (%d)" % (title, len([c for c in data["cards"] if c.get("column") == col])))
        for c in cards:
            lines.append("  [%s] %s%s%s" % (c["id"], c["title"], " - " + c["note"] if c.get("note") else "",
                                          "  (" + c["by"] + ")" if c.get("by") else ""))
    return "\n".join(lines)


def run(action, a):
    project = (a.get("project") or os.environ.get("RBXKIT_PROJECT") or "").strip()
    if not project or not os.path.isdir(project):
        raise KitError("This chat has no project, so there is no board. Boards belong to project folders.")
    if action in ("add", "move", "update"):
        # the card is read, changed and written back under a lock, so two agents' changes never undo each other
        path = board_file(project) + ".lock"
        os.makedirs(os.path.dirname(path), exist_ok=True)
        mine = rbxpaths.wait_lock(path, 5.0, 10.0, KitError("Another agent is changing the board. Try again in a moment."))
        try:
            return _change(project, action, a)
        finally:
            rbxpaths.free_lock(path, mine)
    return _change(project, action, a)


def _change(project, action, a):
    data = load(project)
    me = os.environ.get("RBXKIT_AGENT_NAME") or "agent"
    chat = os.environ.get("RBXKIT_AGENT_ID") or ""
    now = time.time()
    if action == "list":
        return _show(data)
    if action == "add":
        title = (a.get("title") or "").strip()
        if not title:
            raise KitError("Give the card a short title: what is being done, or what the user needs to do.")
        card = {"id": uuid.uuid4().hex[:6], "title": title[:120], "note": (a.get("note") or "").strip()[:600],
                "column": _column(a.get("column"), "doing"), "by": me, "chat": chat, "created": now, "updated": now}
        data["cards"].append(card)
        save(project, data)
        return "Added [%s] to %s.\n\n%s" % (card["id"], COLUMNS[card["column"]], _show(data))
    if action in ("move", "update"):
        card = _find(data, a.get("id"))
        if a.get("column"):
            card["column"] = _column(a.get("column"), None)
        if a.get("title"):
            card["title"] = a["title"].strip()[:120]
        if a.get("note") is not None:
            card["note"] = a["note"].strip()[:600]
        card["updated"] = now
        # a card moved to the end of the list keeps the columns in the order work happened
        data["cards"].remove(card)
        data["cards"].append(card)
        save(project, data)
        return "Card [%s] is now in %s.\n\n%s" % (card["id"], COLUMNS[card["column"]], _show(data))
    raise KitError("action must be list, add, move or update.")
