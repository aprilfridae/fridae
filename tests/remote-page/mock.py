"""A stand-in for the app with remote control: serves ui/index.html, this computer's /api, the client's
/api/remote/* (machines, discover, pair, forget) and /m/<machine>/... for fake paired computers, as the contract in
.superpowers/sdd/2026-11-26-remote-control says. 127.0.0.1 only."""
import copy, json, os, sys, threading, time
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
from urllib.parse import urlparse, parse_qs

UI = os.environ.get("MOCK_UI") or "H:/fridae-remote-page/ui"
TYPES = {".png": "image/png", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".woff2": "font/woff2", ".ttf": "font/ttf"}
NOW = float(os.environ.get("MOCK_NOW") or time.time())
A = "H:/games/obby-rush"
CASTLE = "D:/games/castle"
PNG = bytes.fromhex("89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000d49444154789c6360f8cfc0f01f0005000201a5f6c9a40000000049454e44ae426082")

STATUS = {"ok": True, "version": "1.2.3", "studio": True, "blender": True, "swarm_ceiling": 4, "commands": ["git"], "max_agents": 8,
          "plugin": {"connected": False}, "update": {"status": "", "auto": True},
          "ai": {"offered": ["claude", "gemini", "cursor", "opencode"], "installed": {"claude": True, "gemini": True, "cursor": True, "opencode": True}, "default": "claude",
                 "caps": {"cursor": {"effort": False}, "opencode": {"effort": False, "grouped_models": True}},
                 "models": {"gemini": [["gemini-4-carbon-low", "Gemini 4 Carbon (Low)"], ["gemini-4-carbon-medium", "Gemini 4 Carbon (Medium)"], ["gemini-4-carbon-high", "Gemini 4 Carbon (High)"], ["gemini-4-neon-high", "Gemini 4 Neon (High)"], ["gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)"], ["gemini-pro-orchestrator", "Gemini Pro Orchestrator"]], "opencode": [["opencode-go/beam-free", "OpenCode Go · beam-free"], ["opencode-go/claude-haiku-5-5", "OpenCode Go · claude-haiku-5-5"], ["opencode-go/deepseek-v4-pro", "OpenCode Go · deepseek-v4-pro"], ["opencode-go/deepseek-v4.1-flash", "OpenCode Go · deepseek-v4.1-flash"], ["opencode-go/gemini-4-argon", "OpenCode Go · gemini-4-argon"], ["opencode-go/glm-5.3", "OpenCode Go · glm-5.3"], ["opencode-go/glm-5.3-flash", "OpenCode Go · glm-5.3-flash"], ["opencode-go/gpt-5.6-luna", "OpenCode Go · gpt-5.6-luna"], ["opencode-go/gpt-6-luna", "OpenCode Go · gpt-6-luna"], ["opencode-go/grok-4.7", "OpenCode Go · grok-4.7"], ["opencode-go/hy4", "OpenCode Go · hy4"], ["opencode-go/hy4-flash-free", "OpenCode Go · hy4-flash-free"], ["opencode-go/kimi-k2.7-code", "OpenCode Go · kimi-k2.7-code"], ["opencode-go/kimi-k3", "OpenCode Go · kimi-k3"], ["opencode-go/kimi-k3.1-pro", "OpenCode Go · kimi-k3.1-pro"], ["opencode-go/minimax-m3", "OpenCode Go · minimax-m3"], ["opencode-go/qwen3.8-max", "OpenCode Go · qwen3.8-max"], ["opencode-go/qwen4-max", "OpenCode Go · qwen4-max"], ["opencode/beam-free", "OpenCode Zen · beam-free"], ["opencode/big-pickle", "OpenCode Zen · big-pickle"], ["opencode/claude-opus-5-5", "OpenCode Zen · claude-opus-5-5"], ["opencode/glm-5.3", "OpenCode Zen · glm-5.3"]],
                            "cursor": [["auto", "Auto"], ["composer-2.5", "Composer 2.5"], ["composer-2.5-fast", "Composer 2.5 Fast"], ["gpt-5.3-codex-low", "Codex 5.3 Low"], ["gpt-5.3-codex-low-fast", "Codex 5.3 Low Fast"], ["gpt-5.3-codex", "Codex 5.3"], ["gpt-5.3-codex-fast", "Codex 5.3 Fast"], ["gpt-5.3-codex-high", "Codex 5.3 High"], ["gpt-5.3-codex-high-fast", "Codex 5.3 High Fast"], ["gpt-5.3-codex-xhigh", "Codex 5.3 Extra High"], ["gpt-5.3-codex-xhigh-fast", "Codex 5.3 Extra High Fast"], ["claude-opus-5-5", "Claude Opus 5.5"], ["claude-opus-5-5-thinking", "Claude Opus 5.5 Thinking"], ["claude-opus-5-5-thinking-fast", "Claude Opus 5.5 Thinking Fast"], ["claude-opus-5-5-max-fast", "Claude Opus 5.5 Max Fast"], ["grok-5", "Grok 5"]]},
                 "default_models": {"gemini": "gemini-4-carbon-medium", "opencode": "opencode-go/glm-5.3", "cursor": "auto"},
                 "sign_in": {"claude": {"offered": True, "state": "in", "who": "you@example.com"}, "claude:work": {"offered": True, "state": "in", "who": "work@example.com"},
                             "gemini": {"offered": True, "state": "in", "who": "personal@example.com"}, "cursor": {"offered": True, "state": "out"}},
                 "accounts": {"claude": {"offered": True, "accounts": [{"id": "claude:work", "name": "work", "n": 2}], "most": 20}},
                 "opencode": {"signed_in": ["OpenCode Go"], "known": True}},
          "compact_idle": "on_return", "compact_after": 400000}
# what the other computer installs when asked (Settings, Connections), and its status while it does
INSTALLING = ["gemini", "cursor"]
# the AIs whose own account Sign out signs out (their tools have a sign-out; agy has none)
SIGNS_OUT = ("claude", "cursor", "chatgpt")
def R(mid):
    """one paired computer's own state in the stand-in: sign-ins pressed from here, its install, its added accounts"""
    return S.setdefault("rs", {}).setdefault(mid, {"rsign": {}, "racc": None})
def rstatus(mid="m1"):
    r = R(mid)
    st = json.loads(json.dumps(RSTATUS if not (ACCOUNTS and mid in RSTATUS_ACC) else RSTATUS_ACC[mid])); ai = st["ai"]
    ai["install"] = {"can": ["claude", "gemini", "chatgpt", "cursor", "opencode"], "now": None, "waiting": [], "done": {}}
    # its added accounts (MOCK_ACCOUNTS): as added and removed from here
    if r["racc"] is not None: ai.setdefault("accounts", {}).setdefault("claude", {"offered": True, "most": 20})["accounts"] = [dict(x, n=i + 2) for i, x in enumerate(r["racc"])]
    began = r.get("inst_at")
    if began:
        n = (time.time() - began) / 3
        for k, x in enumerate(INSTALLING):
            if n >= k + 1: ai["installed"][x] = True; ai["install"]["done"][x] = {"ok": True, "note": "Installed. Sign in to it next."}; ai["sign_in"][x] = {"offered": True, "state": "out"}
            elif n >= k: ai["install"]["now"] = x
            else: ai["install"]["waiting"].append(x)
    # MOCK_SIGNIN=1: that computer has Claude, Gemini and Cursor installed and signed out, to sign in from here (the
    # link way, app-rs/src/signin.rs); each press below changes what its status says
    if os.environ.get("MOCK_SIGNIN"):
        for x in ("claude", "gemini", "cursor"):
            ai["installed"][x] = True; ai["sign_in"][x] = {"offered": True, "state": "out", "login": {"state": "", "message": ""}}
    for x, v in r["rsign"].items():
        if x == "opencode": ai["opencode"] = v
        else: ai["sign_in"][x] = v
    for x, v in ai["sign_in"].items():
        if ":" not in x: v["sign_out"] = x in SIGNS_OUT
    return st
# a sign-in pressed here for that computer (MOCK_SIGNIN): the link, code and paste each tool gives the link way (made up)
LINKS = {"claude": ("https://claude.ai/oauth/authorize?code=true&demo=1", "", True), "gemini": ("https://accounts.google.com/o/oauth2/auth?demo=1", "", True),
         "cursor": ("https://cursor.com/loginDeepControl?demo=1", "", False), "opencode": ("https://opencode.ai/auth/device?demo=1", "WXYZ-1234", False)}
def rsign(rest, body, mid="m1"):
    r = R(mid); sg = r["rsign"]; x = body.get("ai") or "opencode"; act = body.get("action")
    if rest == "/api/opencode":
        if act == "login": sg[x] = {"signed_in": [], "known": True, "login": {"state": "waiting", "url": LINKS[x][0], "code": LINKS[x][1], "message": ""}}; r["rsign_at"] = time.time()
        elif act == "cancel": sg[x] = {"signed_in": [], "known": True, "login": {"state": "", "url": "", "code": "", "message": ""}}
        return dict(sg.get(x, {}).get("login", {}), ok=True)
    cur = rstatus(mid)["ai"]["sign_in"].get(x, {})
    if act == "login":
        if not body.get("elsewhere"): return {"ok": False, "error": "Not from here."}
        if cur.get("state") == "in" and not body.get("sure"):
            return dict(cur, ok=False, confirm=True, error="Claude says it is signed in as " + (cur.get("who") or "an account") + ". Signing in again replaces that sign-in, also outside Fridae. Press again to go on.")
        url, code, paste = LINKS[x.split(":")[0]]
        sg[x] = {"offered": True, "state": "out", "login": {"state": "waiting", "message": "", "link": True, "url": url, "code": code, "paste": paste, "pasted": False}}
        r["rsign_at"] = time.time()
    elif act == "paste":
        if not (body.get("text") or "").strip(): return {"ok": False, "error": "Paste the code from the sign-in page first."}
        if "bad" in body["text"]:
            sg[x] = {"offered": True, "state": "out", "login": {"state": "failed", "message": "Couldn't log in: That code wasn't accepted."}}
        else:
            sg[x]["login"]["pasted"] = True; r["rsign_done"] = (x, time.time())
    elif act == "cancel":
        sg[x] = {"offered": True, "state": "out", "login": {"state": "", "message": ""}}
    elif act == "logout":   # Sign out on the AI's own account (signin.rs logout): Gemini has none
        if x not in SIGNS_OUT: return {"ok": False, "error": "Gemini has no sign-out of its own. Sign out in its own app."}
        sg[x] = {"offered": True, "state": "out", "sign_out": True, "login": {"state": "", "message": ""}}
        return {"ok": True}
    return dict(sg.get(x, cur), ok=True)
def rsign_tick(mid="m1"):
    """a sign-in that needs nothing pasted (Cursor, OpenCode) finishes 6 s after it started; a pasted code in 2 s"""
    r = R(mid); sg = r["rsign"]; now = time.time()
    for x, v in list(sg.items()):
        login = v.get("login", {})
        if login.get("state") != "waiting": continue
        who = "extra@example.com" if ":" in x else "you@example.com"
        if x == "opencode" and now - r.get("rsign_at", now) > 6: sg[x] = {"signed_in": ["OpenCode Go"], "known": True, "login": {"state": "done", "url": "", "code": "", "message": ""}}
        elif x == "cursor" and now - r.get("rsign_at", now) > 6: sg[x] = {"offered": True, "state": "in", "who": who, "login": {"state": "done", "message": ""}}
        elif login.get("pasted") and r.get("rsign_done", ("", 0))[0] == x and now - r["rsign_done"][1] > 2: sg[x] = {"offered": True, "state": "in", "who": who, "login": {"state": "done", "message": ""}}
# More accounts on a paired computer, pressed here (MOCK_ACCOUNTS): Add makes one and starts its sign-in the link way
# (`elsewhere`, as app-rs/src/signin.rs add_account); Remove takes it away
def raccount(body, mid):
    r = R(mid); ai = body.get("ai"); act = body.get("action")
    if ai != "claude": return {"ok": False, "error": "Another account is not offered for that AI here."}
    if r["racc"] is None: r["racc"] = [dict(x) for x in (rstatus(mid)["ai"].get("accounts", {}).get("claude", {}).get("accounts") or [])]
    if act == "add":
        if not body.get("elsewhere"): return {"ok": False, "error": "Not from here."}
        r["n"] = r.get("n", 0) + 1; name = "claude-2-demo" + str(r["n"]); i = "claude:" + name
        r["racc"].append({"id": i, "name": name}); r["rsign"][i] = {"offered": True, "state": "out", "login": {"state": "", "message": ""}}
        return dict(rsign("/api/signin", {"ai": i, "action": "login", "elsewhere": True}, mid), id=i)
    if act == "remove":
        r["racc"] = [x for x in r["racc"] if x["name"] != body.get("name")]; r["rsign"].pop("claude:" + (body.get("name") or ""), None)
        return {"ok": True, "left": None}
    return {"ok": False}
# the other computer offers fewer AIs and starts new chats on OpenCode: the message box's AI chip must read its status
RSTATUS = {"ok": True, "version": "1.2.3", "studio": False, "blender": False, "max_agents": 8, "plugin": {"connected": False}, "update": {},
           "ai": {"offered": ["claude", "opencode"], "installed": {"claude": True, "opencode": True}, "default": "opencode",
                  "sign_in": {"claude": {"offered": True, "state": "in", "who": "you@example.com"}}, "opencode": {"signed_in": [], "known": True},
                  "models": {"opencode": [["oc/big", "OpenCode Zen · big-pickle"]]}, "default_models": {"opencode": "oc/big"}}}

# MOCK_ACCOUNTS=1: Settings, Connections one computer at a time. Desktop (a Windows PC) has Claude signed in with an
# added account and Gemini signed in; dockert1 (a Linux server, no screen) has everything signed out (no second
# Gemini account there: Linux offers none); Studio laptop is offline. This computer has Claude with an added account,
# Gemini, Cursor signed out, OpenCode on free models and ChatGPT not installed.
ACCOUNTS = bool(os.environ.get("MOCK_ACCOUNTS"))
OUT = {"offered": True, "state": "out", "login": {"state": "", "message": ""}}
RSTATUS_ACC = {
    "m1": {"ok": True, "version": "1.2.3", "studio": False, "blender": False, "max_agents": 8, "plugin": {"connected": False}, "update": {},
           "ai": {"offered": ["claude", "gemini", "chatgpt", "opencode"], "installed": {"claude": True, "gemini": True, "chatgpt": False, "opencode": True}, "default": "claude",
                  "sign_in": {"claude": {"offered": True, "state": "in", "who": "you@example.com"}, "claude:claude-2-a1b2c3": {"offered": True, "state": "in", "who": "work@example.com"},
                              "gemini": {"offered": True, "state": "in", "who": "studio@example.com"}, "chatgpt": OUT},
                  "accounts": {"claude": {"offered": True, "accounts": [{"id": "claude:claude-2-a1b2c3", "name": "claude-2-a1b2c3", "n": 2, "broken": False, "ready": True}], "most": 20},
                               "gemini": {"offered": True, "accounts": [], "most": 20}},
                  "opencode": {"signed_in": ["OpenCode Go"], "known": True}, "models": {}, "default_models": {}}},
    "m3": {"ok": True, "version": "1.2.3", "studio": False, "blender": False, "max_agents": 8, "plugin": {"connected": False}, "update": {},
           "ai": {"offered": ["claude", "gemini", "chatgpt", "cursor", "opencode"], "installed": {"claude": True, "gemini": True, "chatgpt": False, "cursor": True, "opencode": True}, "default": "claude",
                  "sign_in": {"claude": OUT, "gemini": OUT, "cursor": OUT, "chatgpt": OUT},
                  "accounts": {"claude": {"offered": True, "accounts": [], "most": 20},
                               "gemini": {"offered": False, "why_not": "A second Gemini account isn't available on Linux yet: it could share the sign-in of your own.", "accounts": [], "most": 20}},
                  "opencode": {"signed_in": [], "known": True, "free_only": True}, "models": {}, "default_models": {}}},
}
if ACCOUNTS:
    STATUS["ai"]["offered"] = ["claude", "gemini", "chatgpt", "cursor", "opencode"]
    STATUS["ai"]["installed"]["chatgpt"] = False
    STATUS["ai"]["sign_in"] = {"claude": {"offered": True, "state": "in", "who": "you@example.com"}, "claude:claude-2-work": {"offered": True, "state": "in", "who": "work@example.com"},
                               "gemini": {"offered": True, "state": "in", "who": "personal@example.com"}, "cursor": OUT, "chatgpt": OUT}
    STATUS["ai"]["accounts"] = {"claude": {"offered": True, "accounts": [{"id": "claude:claude-2-work", "name": "claude-2-work", "n": 2, "broken": False, "ready": True}], "most": 20, "left": []},
                                "gemini": {"offered": True, "accounts": [], "most": 20, "left": []}}
    STATUS["ai"]["opencode"] = {"signed_in": [], "known": True, "free_only": True}
    for _x, _v in STATUS["ai"]["sign_in"].items():
        if ":" not in _x: _v["sign_out"] = _x in SIGNS_OUT
    STATUS["ai"]["install"] = {"can": ["claude", "gemini", "chatgpt", "cursor", "opencode"], "now": None, "waiting": [], "done": {}}

# MOCK_NEW_INSTALL=1: a brand-new install (server/first_run.rs): no project, no chat, no paired computer, Claude
# installed but signed out, nothing else, so the empty start shows the welcome card. POST /mock/status merges into the
# status, to walk through its steps (e.g. {"ai": {...}} with Claude signed in, or {"studio": true, "blender": true}).
NEW_INSTALL = bool(os.environ.get("MOCK_NEW_INSTALL"))
QUESTIONS = bool(os.environ.get("MOCK_QUESTIONS"))
if NEW_INSTALL:
    STATUS.update({"first_run": True, "studio": False, "blender": False})
    STATUS["ai"]["installed"] = {"claude": True, "gemini": False, "cursor": False, "opencode": False}
    STATUS["ai"]["sign_in"] = {"claude": {"offered": True, "state": "out", "checked": True}, "gemini": {"offered": True, "state": "unknown"}, "cursor": {"offered": True, "state": "unknown"}}
    STATUS["ai"]["accounts"] = {}
    STATUS["ai"]["opencode"] = {"signed_in": [], "known": True}

if os.environ.get("MOCK_DEMO"):   # the README's pictures show the app's real version, not the tests' made-up one
    import re as _re
    _v = _re.search(r'^VERSION = "([^"]+)"', open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "python", "rbxpaths.py")).read(), _re.M)
    if _v:
        STATUS["version"] = _v.group(1)


def local0():
    if os.environ.get("MOCK_DEMO"):   # the README's screenshots: made-up projects and chats (demo.py)
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import demo
        return demo.local(NOW)
    if NEW_INSTALL: return {"projects": [], "events": [], "history": {"chats": [], "deleted": []}, "next": 1}
    if QUESTIONS:   # MOCK_QUESTIONS=1: ask_user cards (one open, one answered, one skipped), an app card waiting its turn,
        # a second chat whose question waits (the sidebar's dot) and a review item to approve (compact cards)
        Q = lambda qid, q, state, **more: dict({"kind": "question", "agent": "a1", "card": qid, "question": q, "why": "", "other": True, "state": state,
            "options": [{"label": "A portal in the hub", "description": "Same place, quick to build, loads instantly."}, {"label": "Unlocked after the forest zone"}]}, **more)
        ev = [{"kind": "agent_new", "agent": "a1", "name": "Winter map", "ai": "claude"},
              {"kind": "project", "agent": "a1", "path": A, "name": "Obby Rush", "type": "game", "bible": True},
              {"kind": "user", "agent": "a1", "text": "lets add a winter area", "from": "you"},
              {"kind": "text", "agent": "a1", "text": "Two things decide most of the build."},
              Q("q1", "Should the winter area have its own music?", "answered", answer="Yes, a calm loop"),
              Q("q2", "Do you want snow particles on low-end phones?", "skipped"),
              {"kind": "done", "agent": "a1"},
              {"kind": "user", "agent": "a1", "text": "Not right now: Do you want snow particles on low-end phones?", "from": "you"},
              {"kind": "text", "agent": "a1", "text": "Pet Valley has three zones today, all reached from the hub. One thing decides most of the build:"},
              {"kind": "appcard", "agent": "a1", "card": "k1", "title": "Rename project", "text": "Rename Obby Rush to Pet Valley.", "allow": "Rename it"},
              Q("q3", "How should players get to the winter area?", "open", why="It decides whether I build a new place or extend the map you have.",
                options=[{"label": "A portal in the hub", "description": "Same place, quick to build, loads instantly."},
                         {"label": "Unlocked after the forest zone", "description": "A reason to progress; needs a gate and a quest step."},
                         {"label": "A separate place players teleport to", "description": "Room for a big map; a short loading screen."}]),
              {"kind": "done", "agent": "a1"},
              {"kind": "agent_new", "agent": "a2", "name": "Shop menu redo", "ai": "claude"},
              {"kind": "project", "agent": "a2", "path": A, "name": "Obby Rush", "type": "game", "bible": True},
              {"kind": "user", "agent": "a2", "text": "Redo the shop menu", "from": "you"},
              dict(Q("q4", "Which layout for the shop?", "open"), agent="a2"),
              {"kind": "done", "agent": "a2"}]
        for i, e in enumerate(ev): e["id"] = i + 1
        return {"projects": [{"path": A, "name": "Obby Rush", "type": "game", "bible": True}], "events": ev, "history": {"chats": [], "deleted": []}, "next": 1}
    return {"projects": [{"path": A, "name": "Obby Rush", "type": "game", "bible": True}],
            "events": [{"id": 1, "kind": "agent_new", "agent": "a1", "name": "Lava stage", "ai": "claude"},
                       {"id": 2, "kind": "project", "agent": "a1", "path": A, "name": "Obby Rush", "type": "game", "bible": True},
                       {"id": 3, "kind": "user", "agent": "a1", "text": "Build the lava stage"},
                       # chat compaction (docs/superpowers/specs/2026-11-28-chat-compaction-design.md): a reply, a finished
                       # compaction row, and how full the context is now; two hours old, so "Compact and send" shows
                       {"id": 4, "kind": "text", "agent": "a1", "text": "The lava stage is in: six jumps over rising lava."},
                       {"id": 5, "kind": "done", "agent": "a1"},
                       {"id": 6, "kind": "compact", "agent": "a1", "cid": "seed1", "state": "done", "why": "manual", "before": 905000, "after": 118000, "error": None},
                       {"id": 7, "kind": "context", "agent": "a1", "used": 640000, "max": 1000000, "threshold": 967000, "cache_until": None, "at": NOW - 7200}],
            "history": {"chats": [], "deleted": []}, "next": 1}

def remote0(mid):
    if mid != "m1": return {"projects": [], "events": [], "history": {"chats": [], "deleted": []}, "off": False, "next": 1, "boot": "boot0"}
    return {"projects": [{"path": CASTLE, "name": "Castle", "type": "game", "bible": True}],
            "events": [{"id": 1, "kind": "agent_new", "agent": "r1", "name": "Castle gates", "ai": "claude"},
                       {"id": 2, "kind": "project", "agent": "r1", "path": CASTLE, "name": "Castle", "type": "game", "bible": True},
                       {"id": 3, "kind": "user", "agent": "r1", "text": "Build the gates"},
                       {"id": 4, "kind": "text", "agent": "r1", "text": "The gates are up."},
                       {"id": 5, "kind": "done", "agent": "r1"},
                       {"id": 6, "kind": "agent_new", "agent": "r2", "name": "Desk question", "ai": "claude"},
                       {"id": 7, "kind": "user", "agent": "r2", "text": "What is on this computer?"}],
            "history": {"chats": [{"id": "s9", "name": "Old castle chat", "project": CASTLE, "ai": "claude", "updated": NOW - 9000, "messages": 4}], "deleted": []},
            "off": False, "next": 1, "boot": "boot0"}

FP1, FP2 = "a1" * 32, "b2" * 32
def machines0():
    if NEW_INSTALL: return {}
    ms = {"m1": {"id": "m1", "name": "Desktop", "addr": "192.168.1.20", "port": 47530, "fp": FP1, "online": True, "last_seen": NOW}}
    if ACCOUNTS:
        ms["m3"] = {"id": "m3", "name": "dockert1", "addr": "192.168.1.40", "port": 47530, "fp": "c3" * 32, "online": True, "last_seen": NOW}
        ms["m2"] = {"id": "m2", "name": "Studio laptop", "addr": "192.168.1.31", "port": 47530, "fp": FP2, "online": False, "last_seen": NOW - 86400}
    return ms
FOUND = [{"id": "m2", "name": "Studio laptop", "addr": "192.168.1.31", "port": 47530, "fp": FP2},
         {"id": "m1", "name": "Desktop", "addr": "192.168.1.20", "port": 47530, "fp": FP1}]
GOOD = "ABCDEFGHJK"

KN_TARGETS = {}
# Overview's Knowledge map (knowledge_graph.rs): every note in its category (the top folder) and section (the folder
# below it), skills as <Category>/Skills/<skill>/SKILL.md, a Roblox game's notes in Roblox/Games/<Game>/. Each note:
# {id, title, group (= category), category, section, sectionKind (section | skills | game | top), kind (note |
# skill), shelf, path}, and the answer carries `categories` in order. With MOCK_KNOWLEDGE=<n>, n made-up notes
# instead, to see how the map copes with a big vault; with MOCK_KNOWLEDGE=vault, the app's own vault/ folder read by
# those rules (links by name or by a path's ending, the same folder first), with two made-up games and two made-up
# categories beside it, and each note's resolved links (`targets`) sent with its text.
CATEGORY_ORDER = ["Roblox", "UI and UX", "Coding workflow", "Product and UX research", "Documents", "Art and assets", "Cloud GPUs", "Writing", "Fridae", "Other"]
def kn_note(i, title, category, section, kind_of_section, path, kind="note", shelf="vault"):
    return {"id": i, "title": title, "group": category, "category": category, "section": section, "sectionKind": kind_of_section, "kind": kind, "shelf": shelf, "path": path}
def kn_categories(notes):
    have = []
    for n in notes:
        if n["category"] not in have: have.append(n["category"])
    return [c for c in CATEGORY_ORDER if c in have] + sorted(c for c in have if c not in CATEGORY_ORDER)

KN_GROUPS = {   # (category, section, sectionKind): titles
    ("Roblox", "UI and UX", "section"): ["Menu Motion", "Accessibility", "ScreenGui Fundamentals", "Shop Screens", "HUD Layout", "Text Size", "Buttons That Feel Good"],
    ("Roblox", "Luau Scripting", "section"): ["Tweening Basics", "Parallel Luau and Actors", "Buffers and Binary Data", "Instances Attributes and Tags", "CollectionService Patterns", "Signals"],
    ("Roblox", "Data and Persistence", "section"): ["DataStore Fundamentals", "Saving Correctly - Autosave and BindToClose", "Session Locking", "Schema Versions"],
    ("Roblox", "Gameplay Systems", "section"): ["Core Loops and Session Design", "Retention and Return Hooks", "Checkpoints", "Lava and Hazards", "Leaderboards"],
    ("Roblox", "Lighting VFX and Audio", "section"): ["The Audio API", "AudioEmitter", "Glow and Bloom", "Particles"],
    ("Roblox", "Skills", "skills"): ["game-bible", "economy-design"],
    ("Roblox", "Obby Rush", "game"): ["Lava stage", "Stage list", "Playtest notes"],
    ("UI and UX", "Skills", "skills"): ["ui-ux-pro-max"],
    ("Fridae", "", "top"): ["Start Here", "Working With Agents", "Reviewing a Run"],
    ("Fridae", "Team", "section"): ["Designer", "Builder", "Scripter", "Tester"],
    ("Other", "", "top"): ["Shop ideas", "House rules", "Colour palette"],
}
KN_LINKS = [("Menu Motion", "Tweening Basics"), ("Menu Motion", "Accessibility"), ("Accessibility", "Text Size"), ("ScreenGui Fundamentals", "HUD Layout"),
            ("Shop Screens", "ScreenGui Fundamentals"), ("Shop Screens", "Buttons That Feel Good"), ("Buttons That Feel Good", "Tweening Basics"), ("HUD Layout", "Text Size"),
            ("Parallel Luau and Actors", "Buffers and Binary Data"), ("CollectionService Patterns", "Instances Attributes and Tags"), ("Signals", "CollectionService Patterns"),
            ("DataStore Fundamentals", "Saving Correctly - Autosave and BindToClose"), ("DataStore Fundamentals", "Session Locking"), ("Session Locking", "Schema Versions"),
            ("Core Loops and Session Design", "Retention and Return Hooks"), ("Checkpoints", "Saving Correctly - Autosave and BindToClose"), ("Lava and Hazards", "Particles"),
            ("Leaderboards", "DataStore Fundamentals"), ("The Audio API", "AudioEmitter"), ("Glow and Bloom", "Particles"), ("Start Here", "Working With Agents"),
            ("Working With Agents", "Reviewing a Run"), ("Start Here", "Designer"), ("Designer", "Builder"), ("Builder", "Scripter"), ("Scripter", "Tester"),
            ("Shop ideas", "Shop Screens"), ("Colour palette", "Accessibility"), ("Lava stage", "Lava and Hazards"), ("Lava stage", "Checkpoints"), ("Stage list", "Lava stage"),
            ("Playtest notes", "Stage list"), ("Retention and Return Hooks", "Leaderboards"), ("Menu Motion", "Shop Screens"), ("Tweening Basics", "Signals"),
            ("game-bible", "Core Loops and Session Design"), ("economy-design", "Shop Screens"), ("ui-ux-pro-max", "Accessibility"), ("ui-ux-pro-max", "Menu Motion")]
# made up beside the real vault: two games' notes and two categories of the user's own, each with sections
KN_EXTRA = {
    ("Roblox", "Games/Obby Rush"): {"Stage list": ["Lava stage", "Checkpoint ideas"], "Lava stage": ["Playtest notes"], "Playtest notes": ["Stage list"], "Checkpoint ideas": ["Stage list"], "Shop plan": ["Stage list", "Playtest notes"]},
    ("Roblox", "Games/Castle"): {"Castle layout": ["Drawbridge puzzle", "Throne room"], "Drawbridge puzzle": ["Castle layout"], "Throne room": ["Knight NPCs"], "Knight NPCs": ["Castle layout"], "Quest outline": ["Throne room", "Knight NPCs"]},
    ("Writing", "Story bible"): {"World overview": ["Characters", "Timeline"], "Characters": ["Timeline"], "Timeline": ["World overview"], "Places": ["World overview"]},
    ("Writing", "Dialogue"): {"Voice guide": ["Characters"], "Shopkeeper lines": ["Voice guide"], "Tutorial lines": ["Voice guide"]},
    ("Writing", ""): {"Writing goals": ["World overview", "Voice guide"]},
    ("Art and assets", "Icons"): {"Icon style": ["Icon list", "Palette notes"], "Icon list": ["Icon style"], "Gemini prompts": ["Icon style"]},
    ("Art and assets", "Textures"): {"Texture sizes": ["Palette notes"], "Stone and wood": ["Texture sizes"], "Water": ["Texture sizes"]},
    ("Art and assets", ""): {"Palette notes": ["Icon style"]},
}

def vault_knowledge():
    import re
    root = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "vault"))
    found = []
    def add(rel, path, text=None):
        parts = rel.split("/"); name = parts[-1][:-3]; kind = "note"
        if len(parts) == 1: cat, sec, sk = "Fridae", "", "top"
        elif len(parts) == 2: cat, sec, sk = parts[0], "", "top"
        elif parts[1] == "Skills":
            if len(parts) == 3: cat, sec, sk = parts[0], "Skills", "skills"
            elif len(parts) == 4 and parts[3] == "SKILL.md": cat, sec, sk, name, kind = parts[0], "Skills", "skills", parts[2], "skill"
            else: return   # a skill's other files are the skill's, not notes
        elif parts[0] == "Roblox" and parts[1] == "Games" and len(parts) >= 4: cat, sec, sk = "Roblox", parts[2], "game"
        else: cat, sec, sk = parts[0], re.sub(r"^\d+[ ._-]*", "", parts[1]) or parts[1], "section"
        n = kn_note(len(found), name, cat, sec, sk, path, kind); n["rel"] = rel[:-3].lower(); n["text"] = text
        found.append(n)
    for folder, dirs, files in os.walk(root):
        dirs[:] = sorted(d for d in dirs if not d.startswith((".", "_")))
        for f in sorted(files):
            if f.startswith(".") or not f.lower().endswith(".md"): continue
            path = os.path.join(folder, f); add(os.path.relpath(path, root).replace(os.sep, "/"), path)
    for (cat, sec), notes in KN_EXTRA.items():
        for t, to in notes.items():
            rel = "/".join(x for x in (cat, sec, t + ".md") if x)
            body = "# " + t + "\n\nA made-up note for the stand-in page, in " + cat + (" / " + sec.split("/")[-1] if sec else "") + ". It links on to " + ", ".join("[[" + x + "]]" for x in to) + ".\n"
            add(rel, os.path.join(root, rel), body)
    by = {}
    for n in found: by.setdefault(n["title"].lower(), []).append(n["id"])
    def key(inner):
        t = inner.split("|")[0]
        t = t[:-1] if t.endswith("\\") else t
        t = t.split("#")[0].strip().replace("\\", "/")
        while t.startswith("./"): t = t[2:]
        t = t.lstrip("/").strip().lower()
        return t[:-3] if t.endswith(".md") else t
    def resolve(k, i):
        cands = by.get(k.rsplit("/", 1)[-1], [])
        if "/" in k: return next((j for j in cands if found[j]["rel"] == k or found[j]["rel"].endswith("/" + k)), None)
        here = found[i]["rel"].rsplit("/", 1)[0] if "/" in found[i]["rel"] else ""
        return min(cands, key=lambda j: 0 if (found[j]["rel"].rsplit("/", 1)[0] if "/" in found[j]["rel"] else "") == here else 1, default=None)
    links, texts = set(), {}
    for n in found:
        text = n["text"] if n["text"] is not None else open(n["path"], encoding="utf-8", errors="replace").read()
        texts[n["path"]] = text; mine = {}
        fenced = False
        for line in text.splitlines():
            if line.lstrip().startswith(("```", "~~~")): fenced = not fenced; continue
            if fenced: continue
            for k, part in enumerate(line.split("`")):
                if k % 2: continue
                for inner in re.findall(r"\[\[(.*?)\]\]", part):
                    kk = key(inner); j = resolve(kk, n["id"]) if kk else None
                    if j is None: continue
                    mine[kk] = j
                    if j != n["id"]: links.add((min(j, n["id"]), max(j, n["id"])))
        KN_TARGETS[n["path"]] = mine
    notes = [{k: v for k, v in n.items() if k not in ("rel", "text")} for n in found]
    return {"notes": notes, "links": sorted(links), "categories": kn_categories(notes)}, texts

def knowledge0():
    if os.environ.get("MOCK_KNOWLEDGE") == "vault": return vault_knowledge()
    big = int(os.environ.get("MOCK_KNOWLEDGE") or 0)
    if big:
        import random
        rnd = random.Random(7)
        places = [("Roblox", "Section %02d" % k, "section") for k in range(24)] + [("Roblox", "Skills", "skills"), ("Roblox", "Obby Rush", "game"), ("Roblox", "Castle", "game"),
                  ("UI and UX", "Patterns", "section"), ("UI and UX", "Skills", "skills"), ("Coding workflow", "Skills", "skills"), ("Writing", "Story bible", "section"),
                  ("Writing", "", "top"), ("Fridae", "", "top"), ("Fridae", "Team", "section"), ("Other", "", "top")]
        notes = []
        for i in range(big):
            cat, sec, sk = places[min(len(places) - 1, int(rnd.random() ** 1.3 * len(places)))]
            skill = sk == "skills"
            notes.append(kn_note(i, ("skill-%d" % i) if skill else "Note %d" % i, cat, sec, sk, ("/mock/Knowledge/%s/Skills/skill-%d/SKILL.md" % (cat, i)) if skill else "/mock/Knowledge/Note %d.md" % i, "skill" if skill else "note"))
        links = set()
        for i in range(big):
            for _ in range(rnd.choice([0, 1, 1, 2, 2, 3])):
                same = [j for j in range(max(0, i - 60), min(big, i + 60)) if notes[j]["section"] == notes[i]["section"] and notes[j]["category"] == notes[i]["category"] and j != i]
                j = rnd.choice(same) if same and rnd.random() < 0.8 else rnd.randrange(big)
                if j != i: links.add((min(i, j), max(i, j)))
        texts = {n["path"]: "# %s\n\nA made-up note." % n["title"] for n in notes}
        return {"notes": notes, "links": sorted(links), "categories": kn_categories(notes)}, texts
    notes, by, texts = [], {}, {}
    for (cat, sec, sk), titles in KN_GROUPS.items():
        shelf = "game" if sk == "game" else "yours" if cat == "Other" else "team" if sec == "Team" else "guides" if cat == "Fridae" else "vault"
        for t in titles:
            if sk == "skills": path = "H:/Fridae/vault/" + cat + "/Skills/" + t + "/SKILL.md"
            elif sk == "game": path = A + "/.fridae/notes/" + t + ".md"
            else: path = "H:/Fridae/vault/" + "/".join(x for x in (cat, sec, t + ".md") if x)
            by[t] = len(notes); notes.append(kn_note(len(notes), t, cat, sec, sk, path, "skill" if sk == "skills" else "note", shelf))
    out = {t: [] for t in by}
    for a, b in KN_LINKS: out[a].append(b)
    for t, i in by.items():
        links = out[t]
        if notes[i]["kind"] == "skill":
            body = "---\nname: " + t + "\ndescription: A made-up skill for the stand-in page.\n---\n# " + t + "\n\nA skill. Use it with " + (", ".join("[[" + l + "]]" for l in links) or "anything") + ".\n"
        else:
            body = "---\ntags: [mock]\n---\n# " + t + "\n\n<!-- tldr:start -->\n> [!tldr] TL;DR\n> - A short note for the stand-in page.\n<!-- tldr:end -->\n\n"
            body += "This is **" + t + "**, a note in " + notes[i]["category"] + ". It links on to " + (", ".join("[[" + l + "]]" for l in links) or "nothing yet") + ".\n\n"
            body += "## Related\n\n" + "\n".join("- [[" + l + "|" + l.lower() + "]]" for l in links) + "\n- [[A note that is not there]]\n\n```lua\nlocal x = 1 -- [[not a link]]\n```\n"
        texts[notes[i]["path"]] = body
    return {"notes": notes, "links": sorted({(min(by[a], by[b]), max(by[a], by[b])) for a, b in KN_LINKS}), "categories": kn_categories(notes)}, texts
KN, KN_TEXT = knowledge0()
# MOCK_LEARNING=1: what Fridae learned (the learning loop's marks): a few notes and skills made by the reviewer or an
# AI (madeBy), one skill unused (stale) and one put away (archived, not drawn); the change history; and the Usage
# page's reviewer turns and learned events
LEARNING = bool(os.environ.get("MOCK_LEARNING"))
LEARNED_BY = {"Menu Motion": ("reviewer", "active"), "Buttons That Feel Good": ("reviewer", "active"), "Shop Screens": ("ai", "active"),
              "Lava stage": ("reviewer", "active"), "Checkpoints": ("ai", "active"), "Colour palette": ("user", "active"),
              "economy-design": ("reviewer", "stale"), "game-bible": ("ai", "active"), "ui-ux-pro-max": ("ai", "archived")}
for _n in KN["notes"]:
    _m = LEARNED_BY.get(_n["title"]) if LEARNING else None
    _n["madeBy"], _n["uses"], _n["state"] = (_m[0], 3, _m[1]) if _m else (None, 0, "active")
def learning_history(now):
    rows = [("Menus use the logo's soft blue, never purple.md", "note", "create", "reviewer", "Shop menu redo", "Claude", None, 240),
            ("roblox-ui-kit/SKILL.md", "skill", "patch", "reviewer", "Shop menu redo", "Claude", None, 260),
            ("egg-hatch-sequence/SKILL.md", "skill", "create", "ai:c2", "Egg hatch effects", "Claude", ["exfil"], 26 * 3600),
            ("About you.md", "profile", "edit", "user", None, None, None, 2 * 86400),
            ("Lava stage.md", "note", "create", "reviewer", "Lava pass", "Gemini", None, 3 * 86400),
            ("Checkpoints.md", "rule", "create", "ai:c1", "Obby polish", "Gemini", None, 4 * 86400),
            ("pet-trade-dupe-check/SKILL.md", "skill", "archive", "cleanup", None, None, None, 6 * 86400)]
    out = []
    for k, (path, kind, action, by, chat, ai, flag, ago) in enumerate(rows):
        c = {"id": "%d-%06x" % (int((now - ago) * 1000), k), "at": now - ago, "by": by, "chat": "c%d" % k if chat else None, "kind": kind, "action": action,
             "path": "/Users/demo/Fridae Studios/Knowledge/UI and UX/" + ("Skills/" if kind == "skill" else "") + path, "flag": flag}
        if chat: c["chat_name"], c["chat_ai"] = chat, ai
        out.append(c)
    return out
_cats = {n["category"] for n in KN["notes"]}
SORTED = {"line": {"message": "Sorted %d skills and %d notes into %d categories." % (sum(1 for n in KN["notes"] if n["kind"] == "skill"), 15, len(_cats)), "at": NOW}}

COND = threading.Condition()
S = {}
COPYING = {}   # a slow copy's job -> (bytes gone, bytes in all)
HERE = {"given": ""}   # the name given in Settings › Other computers ("" = this computer's own, Laptop)
POSTS = []
def reset():
    with COND:
        S["local"] = local0(); S["machines"] = machines0(); S["remote"] = {"m1": remote0("m1")}; S["found"] = copy.deepcopy(FOUND)
        if ACCOUNTS: S["remote"]["m3"] = remote0("m3"); S["remote"]["m2"] = dict(remote0("m2"), off=True)
        S.pop("rs", None); HERE["given"] = ""
        del POSTS[:]; COND.notify_all()
reset()

def push(events, e):
    e["id"] = (events[-1]["id"] if events else 0) + 1; events.append(e)

def wait_events(events, after, alive=lambda: True):
    with COND:
        ev = [e for e in events if e["id"] > after]
        end = time.time() + 15
        while not ev and alive() and time.time() < end:
            COND.wait(end - time.time()); ev = [e for e in events if e["id"] > after]
    return ev

def compacted(st, aid, why, cid=None):
    """A finished compaction of chat `aid` (COND held): its row, then the smaller context it left."""
    if not cid:
        cid = "c" + str(st["next"]); st["next"] += 1
    ctx = [e for e in st["events"] if e.get("agent") == aid and e["kind"] == "context"]
    before = ctx[-1]["used"] if ctx else None
    after = int(before * 0.15) if before else None
    push(st["events"], {"kind": "compact", "agent": aid, "cid": cid, "state": "done", "why": why, "before": before, "after": after, "error": None})
    if ctx: push(st["events"], dict(ctx[-1], used=after, at=time.time()))

# what /api/changes answers: a turn that changed a Luau script, a Rust file and a stylesheet, added one and deleted one
CHANGES = [
    {"path": "src/server/Shop.server.lua", "status": "M", "add": 6, "del": 2, "binary": False, "big": False, "diff":
     "@@ -12,9 +12,13 @@ local Shop = {}\n local Players = game:GetService(\"Players\")\n local Remotes = require(script.Parent.Remotes)\n \n-local PRICE = 100\n-function Shop.buy(player, item)\n+local PRICE = 120 -- the new price\n+function Shop.buy(player: Player, item: string): boolean\n+\tlocal coins = player:GetAttribute(\"Coins\") or 0\n+\tif coins < PRICE then\n+\t\treturn false\n+\tend\n \tplayer:SetAttribute(\"Coins\", coins - PRICE)\n \treturn true\n end\n@@ -40,3 +44,3 @@ function Shop.init()\n \tRemotes.Buy.OnServerInvoke = Shop.buy\n-\tprint(\"shop ready\")\n+\tprint(\"Shop ready\")\n end"},
    {"path": "app-rs/src/turns.rs", "status": "M", "add": 3, "del": 1, "binary": False, "big": False, "diff":
     "@@ -101,6 +101,8 @@ fn safe_id(chat: &str) -> String {\n /// The snapshot repository of a project folder.\n pub fn repo_for(root: &Path, project: &Path) -> PathBuf {\n-    let canon = project.to_path_buf();\n+    // links followed, so one folder has one repository\n+    let canon = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());\n+    let hash = Sha256::digest(canon.to_string_lossy().as_bytes());\n     root.join(format!(\"{key}.git\"))\n }"},
    {"path": "ui/src/shop.css", "status": "A", "add": 4, "del": 0, "binary": False, "big": False, "diff":
     "@@ -0,0 +1,4 @@\n+.shop { display: grid; gap: 8px; }\n+.shop button { border-radius: 10px; }\n+.shop .price { color: #e5a23c; font-weight: 600; }\n+/* sold out */"},
    {"path": "notes/old-plan.md", "status": "D", "add": 0, "del": 2, "binary": False, "big": False, "diff":
     "@@ -1,2 +0,0 @@\n-# The old plan\n-Sell hats first."},
]

def chat_api(st, p, q, body, prefix):
    """What both this computer and a fake remote answer for a chat: new, send, ai, project, history, review."""
    if p == "/api/new":
        with COND:
            aid = prefix + str(100 + st["next"]); st["next"] += 1
            push(st["events"], {"kind": "agent_new", "agent": aid, "name": "New chat", "ai": body.get("ai") or "claude"}); COND.notify_all()
        return {"ok": True, "agent": aid}
    if p == "/api/chat/answer":   # a question card's button (app-rs/src/app_mcp/tools/ask.rs answer)
        with COND:
            card = next((e for e in reversed(st["events"]) if e.get("kind") == "question" and e.get("card") == body.get("card") and e.get("agent") == body.get("chat")), None)
            if not card: return {"ok": False, "error": "That question is gone."}
            upd = {k: v for k, v in card.items() if k not in ("id", "answer")}
            if body.get("skip"): upd["state"], msg = "skipped", "Not right now: " + card["question"]
            else:
                ans = body.get("choice") or body.get("text") or ""
                upd["state"], upd["answer"], msg = "answered", ans, "Answer: " + ans
            push(st["events"], upd)
            push(st["events"], {"kind": "user", "agent": body.get("chat"), "text": msg, "from": "you"})
            COND.notify_all()
        return {"ok": True}
    if p == "/api/send":
        with COND:
            push(st["events"], {"kind": "user", "agent": body.get("agent"), "text": body.get("text")})
            if body.get("compact_first"):   # When you return: compacted before the message goes
                compacted(st, body.get("agent"), "before_send")
            COND.notify_all()
        if os.environ.get("MOCK_DEMO"):   # the README's GIFs: the demo answers, step by step (demo.reply)
            import demo
            def play(aid=body.get("agent")):
                for wait, e in demo.reply(aid):
                    time.sleep(wait)
                    with COND: push(st["events"], dict(e)); COND.notify_all()
            threading.Thread(target=play, daemon=True).start()
        return {"ok": True}
    if p == "/api/btw":   # a side question: asked at once, answered a moment later, never in the chat
        aid, bid = body.get("agent"), "b" + str(st["next"])
        with COND:
            st["next"] += 1
            push(st["events"], {"kind": "btw", "agent": aid, "bid": bid, "question": body.get("question"), "state": "asking"}); COND.notify_all()
        def answer():
            with COND: push(st["events"], {"kind": "btw", "agent": aid, "bid": bid, "state": "done", "answer": "I'm **reading** the shop's script, then I'll add the buy button."}); COND.notify_all()
        threading.Timer(1.2, answer).start()
        return {"ok": True, "bid": bid}
    # the changes view (app-rs turns.rs): a sample turn's files with real diffs, and Revert / Put it back
    if p == "/api/changes": return {"ok": True, "files": CHANGES}
    if p == "/api/changes/revert":
        if (body.get("path") or "").startswith("/") or ".." in (body.get("path") or "").split("/"):
            return {"ok": False, "error": "That file is outside the project."}
        return {"ok": True, "undo": "u" + str(int(time.time() * 1000))}
    if p == "/api/changes/put-back":
        return {"ok": True} if (body.get("undo") or "").startswith("u") else {"ok": False, "error": "That can't be put back any more."}
    if p == "/api/compact":
        aid = body.get("agent")
        with COND:
            ev = [e for e in st["events"] if e.get("agent") == aid]
            if not any(e["kind"] == "user" for e in ev): return {"error": "Start a conversation before compacting this chat."}
            cid = "c" + str(st["next"]); st["next"] += 1
            push(st["events"], {"kind": "compact", "agent": aid, "cid": cid, "state": "running", "why": "manual", "before": None, "after": None, "error": None}); COND.notify_all()
        def finish():
            with COND: compacted(st, aid, "manual", cid); COND.notify_all()
        threading.Timer(2.5, finish).start()
        return {"ok": True}
    if p == "/api/project" and body and body.get("action") == "use":
        pr = next((x for x in st["projects"] if x["path"] == body.get("path")), None)
        if not pr: return {"ok": False, "error": "No such project."}
        with COND:
            push(st["events"], dict(pr, kind="project", agent=body.get("agent"))); COND.notify_all()
        return {"ok": True, "project": pr}
    if p == "/api/project" and body and body.get("action") == "delete":   # agents.rs delete_project: off the list, its chats closed
        pr = next((x for x in st["projects"] if x["path"] == body.get("path")), None)
        if not pr: return {"ok": False, "error": "That is not one of your projects."}
        with COND:
            st["projects"].remove(pr)
            for a in [e.get("agent") for e in st["events"] if e.get("kind") == "project" and e.get("path") == pr["path"]]:
                push(st["events"], {"kind": "agent_removed", "agent": a})
            COND.notify_all()
        return {"ok": True}
    if p == "/api/project" and body and body.get("action") == "create":   # New project (projects.rs create): a folder in the usual place
        name = (body.get("name") or "").strip()
        if not name: return {"ok": False, "error": "Give the project a name first."}
        parent = body.get("parent") or ("H:/work" if body.get("kind") == "plain" else "H:/games")
        pr = {"path": parent + "/" + name, "name": name, "type": "game" if body.get("kind") == "game" else "plain"}
        with COND: st["projects"].append(pr); COND.notify_all()
        return {"ok": True, "project": pr}
    if p == "/api/project" and body and body.get("action") == "box":   # "Move to" in a project's menu (projects.rs set_box)
        pr = next((x for x in st["projects"] if x["path"] == body.get("path")), None)
        if not pr: return {"ok": False, "error": "That is not one of your projects."}
        pr.setdefault("box_auto", pr.get("box", "program"))   # what its files say, for "Let its files decide"
        if body.get("box") in ("game", "program", "website"): pr["box"], pr["box_set"] = body["box"], True
        else: pr["box"], pr["box_set"] = pr["box_auto"], False
        return {"ok": True, "project": pr}
    if p == "/api/projects": return {"projects": st["projects"], "default_parent": "H:/games", "default_parent_plain": "H:/work", "git": True}
    if p == "/api/history": return st["history"]
    if p == "/api/review":
        path = q.get("path", [""])[0] if body is None else body.get("path")
        # the demo's Skyline Obby has a studio run going (its play/pause and menu sit on the top bar: chat/Head.tsx)
        if os.environ.get("MOCK_DEMO") and "Skyline Obby" in (path or ""):
            run = st.setdefault("demo_run", {"on": True, "lead": "a1", "stage": "build", "paused": False, "gates": [], "max_experts": 2, "checkpoints": [],
                                             "stages": [{"id": "plan", "status": "done"}, {"id": "build", "status": "working"}, {"id": "test", "status": "todo"}]})
            return {"ok": True, "project": path, "key": "k", "run": run, "lead_live": True, "lead_active": True, "waiting": False, "items": [], "needs": []}
        if QUESTIONS:
            return {"ok": True, "project": path, "key": "k", "run": {"on": False}, "needs": [{"id": "n1", "title": "Add the Roblox API key"}],
                    "items": [{"id": "r1", "title": "Plan ready: Winter area, stage 1", "summary": "Hub portal, snowy biome with 3 pet spawns.", "status": "waiting", "blocking": False, "created": NOW - 60, "media": [], "by_chat": "a1"}]}
        return {"ok": True, "project": path, "key": "k", "run": {"on": False}, "items": [], "needs": []}
    if p == "/api/chat-move":   # moving a chat between computers (agents.rs hold_for_move / move_out / move_in / moved_away)
        act, aid = body.get("action"), body.get("agent")
        if act == "check":   # the computer it goes to says first that the chat can carry on there
            return {"ok": True, "ai": "claude", "same_ai": True, "installed": True, "signed_out": False, "room": True, "name": "Claude"}
        if act == "hold":
            st.setdefault("held", {})[aid] = bool(body.get("on")); return {"ok": True}
        if act == "out":
            with COND: ev = [dict(e) for e in st["events"] if e.get("agent") == aid]
            if not any(e["kind"] == "user" for e in ev): return {"ok": False, "error": "Nothing has been said in this chat yet."}
            flags = [e for e in ev if e["kind"] in ("busy", "done")]
            if flags and flags[-1]["kind"] == "busy" and flags[-1].get("value"): return {"ok": False, "error": "It is still working. It moves when the reply is over."}
            name = next((e["name"] for e in ev if e["kind"] == "agent_new"), "Chat")
            evs = [{k: v for k, v in e.items() if k not in ("id", "agent")} for e in ev if e["kind"] != "agent_new"]
            return {"ok": True, "chat": {"id": aid, "name": name, "ai": "claude", "model": None, "events": evs, "handover": "[chat so far]", "queued": []}}
        if act == "in":
            chat = body.get("chat") or {}
            with COND:
                # the same chat keeps its id, unless this computer has a chat by that id
                taken = {e.get("agent") for e in st["events"] if e["kind"] == "agent_new"} - {e.get("agent") for e in st["events"] if e["kind"] == "agent_removed"}
                aid = chat.get("id") if chat.get("id") and chat.get("id") not in taken else prefix + "m" + str(st["next"])
                st["next"] += 1
                push(st["events"], {"kind": "agent_new", "agent": aid, "name": chat.get("name") or "Chat", "ai": chat.get("ai") or "claude", "restored": True})
                for e in chat.get("events") or []:
                    if e.get("kind") != "project": push(st["events"], dict(e, agent=aid))
                pr = next((x for x in st["projects"] if x["path"] == body.get("project")), None)
                if pr: push(st["events"], dict(pr, kind="project", agent=aid))
                push(st["events"], {"kind": "done", "agent": aid}); COND.notify_all()
            return {"ok": True, "agent": aid}
        if act == "away":
            with COND: push(st["events"], {"kind": "agent_removed", "agent": aid}); COND.notify_all()
            return {"ok": True}
        return {"ok": False, "error": "Unknown action."}
    if p == "/api/project-copy" and body.get("action") == "progress":   # how far a copy with that job has got
        at = COPYING.get(body.get("job") or "")
        return {"ok": True, "done": at[0], "total": at[1]} if at else {"ok": False, "error": "No such copy."}
    if p == "/api/project-copy" and body.get("action") == "copy":   # project_copy.rs: run by the page's own app
        side = lambda m: S["local"] if not m else S["remote"][m]
        # MOCK_COPY_MS=<ms>: the copy takes that long, 430 MB going in ten steps, its progress asked by its job
        slow, job = int(os.environ.get("MOCK_COPY_MS") or 0), body.get("job") or ""
        for i in range(11 if slow else 0):
            COPYING[job] = (i * 43_000_000, 430_000_000); time.sleep(slow / 10000)
        COPYING.pop(job, None)
        src = next((x for x in side(body.get("from"))["projects"] if x["path"] == body.get("path")), None)
        if not src: return {"ok": False, "error": "That project isn't on that computer's list."}
        dst = side(body.get("to"))
        with COND:
            there = next((x for x in dst["projects"] if x["name"].lower() == src["name"].lower()), None)
            if not there:
                there = dict(src, path="H:/games/" + src["name"]); dst["projects"].append(there)
        return {"ok": True, "path": there["path"], "files": 3, "bytes": 1200}
    if p in ("/api/rewind", "/api/fork"):   # agents.rs rewind and fork: a chat drawn again (or a new one) from its log up to a message
        aid = body.get("agent")
        with COND:
            mine = [e for e in st["events"] if e.get("agent") == aid]
            back = max((i for i, e in enumerate(mine) if e["kind"] == "rewound"), default=-1)
            log = [e for e in mine[back + 1:] if e["kind"] not in ("agent_new", "busy", "starting", "queued", "model")]
            users = [i for i, e in enumerate(log) if e["kind"] == "user"]
            if p == "/api/rewind":
                n = body.get("n")
                if not isinstance(n, int) or n >= len(users) or log[users[n]].get("text") != body.get("text"):
                    return {"ok": False, "error": "That message is no longer in this chat."}
                push(st["events"], {"kind": "rewound", "agent": aid}); to = aid
                kept = log[:users[n]]
            else:
                upto = body.get("upto", 10 ** 9)
                kept = [e for e in log[:users[upto] if upto < len(users) else len(log)] if e["kind"] in ("user", "text", "images", "error", "tool", "tool_out", "ai")]
                if not any(e["kind"] == "user" for e in kept): return {"ok": False, "error": "There is nothing to fork yet."}
                to = prefix + str(100 + st["next"]); st["next"] += 1
                name = next((e.get("name") for e in reversed(mine) if e["kind"] in ("agent_new", "renamed") and e.get("name")), "Chat")
                push(st["events"], {"kind": "agent_new", "agent": to, "name": name + " (fork)", "ai": "claude"})
            for e in kept:
                push(st["events"], {k: v for k, v in dict(e, agent=to).items() if k != "id"})
            push(st["events"], {"kind": "done", "agent": to}); COND.notify_all()
        return {"ok": True, "agent": to} if p == "/api/fork" else {"ok": True}
    if p == "/api/export-chat":   # agents.rs export_markdown: written into Downloads and shown in Finder
        return {"ok": True, "path": "/Users/you/Downloads/" + "Shop chat 20261201-101500.md"}
    if p == "/api/open-chat":
        with COND:
            aid = prefix + "o" + str(st["next"]); st["next"] += 1
            push(st["events"], {"kind": "agent_new", "agent": aid, "name": "Opened " + str(body.get("id")), "ai": "claude", "restored": True}); COND.notify_all()
        return {"ok": True, "agent": aid}
    return None

def codemap_of(path):
    """A made-up code map for a project (Overview > Chats draws it around the project): files tied where one uses
    another, and a few remotes; the same every time for the same project."""
    import random
    if not path or (os.environ.get("MOCK_ONE_MAP") and os.environ["MOCK_ONE_MAP"] not in path):
        return {"none": True, "files": [], "links": []}   # MOCK_ONE_MAP=<part of a path>: only that project has a map
    r = random.Random(path)
    words = ["Main", "Data", "Config", "Shop", "Pets", "Eggs", "Rebirth", "UI", "HUD", "Sounds", "Camera", "Input",
             "Leaderstats", "Quests", "Trails", "Codes", "Gamepasses", "Zones", "Spawner", "Effects", "Tween", "Signal"]
    files = [{"id": "src/%s.luau" % w, "label": w + ".luau", "size": r.randint(2, 40)} for w in r.sample(words, r.randint(12, 20))]
    links = []
    for i, f in enumerate(files[1:], 1):
        for j in r.sample(range(i), min(i, r.randint(1, 2))):
            links.append([files[j]["id"], f["id"], r.randint(1, 6), "uses"])
    for name in r.sample(["Buy", "Hatch", "Rebirth", "Equip", "Claim"], 3):
        files.append({"id": "remote:" + name, "label": name, "kind": "remote"})
        links.append(["remote:" + name, r.choice(files[:5])["id"], 1, "remote"])
        links.append(["remote:" + name, r.choice(files[5:12])["id"], 1, "remote"])
    return {"state": {"ok": True}, "building": False, "files": files, "links": links, "total_files": len(files)}


# ---- the project panel's git (app-rs projects.rs git) and the sidebar's Pin to top and Archive (agents.rs) ----
def git0():
    """A project's repository as projects.rs git_state says it: two branches, ahead and behind its online copy as the
    local tracking branch last saw it, and two files changed (so switching branches is refused until they're committed)."""
    return {"installed": True, "repo": True, "branch": "main", "branches": ["main", "shop-menu"], "ahead": True, "ahead_by": 2, "behind_by": 1,
            "upstream": "origin/main", "changes": [" M src/server/Shop.server.luau", "?? src/shared/Coins.luau"],
            "commits": [{"hash": "4f2a9c1", "when": "2 hours ago", "subject": "Add the lava stage"}, {"hash": "b81e0d3", "when": "yesterday", "subject": "First version of the obby"}],
            "remote": "https://github.com/you/obby-rush.git", "identity": True}

def git_and_pins(st, p, body):
    g = st.setdefault("git", git0()); h = st["history"]
    h.setdefault("pinned", []); h.setdefault("archived", [{"id": "s20", "name": "Old shop prices", "project": A, "ai": "claude", "updated": NOW - 3 * 86400, "messages": 6, "archived": True}])
    if p == "/api/history": return h
    if p == "/api/project" and body and body.get("action") == "apps":   # Open in...: the apps installed here
        return {"ok": True, "apps": [{"id": "vscode", "name": "VS Code"}, {"id": "cursor", "name": "Cursor"}, {"id": "terminal", "name": "Terminal"}]}
    if p == "/api/project" and body and body.get("action") == "open": return {"ok": True}
    if p == "/api/git":
        act = body.get("action")
        if act == "switch":
            if (body.get("branch") or "") not in g["branches"]: return {"ok": False, "text": "That branch is not in this project. Pick one from the list.", "state": g}
            if g["changes"]: return {"ok": False, "text": "Some files have changes that are not committed. Commit them first, then switch: Fridae never switches branches over work that is not saved in a commit.", "state": g}
            g["branch"] = body["branch"]; g["ahead_by"] = g["behind_by"] = 0 if g["branch"] != "main" else g["ahead_by"]
            return {"ok": True, "text": "Switched to branch '" + g["branch"] + "'", "state": g}
        if act == "branch":
            name = (body.get("name") or "").strip()
            if not name: return {"ok": False, "text": "Type a name for the new branch first.", "state": g}
            if name.startswith("-") or " " in name: return {"ok": False, "text": "A branch name cannot start with a dash or have spaces in it. Try something like fix-the-menu.", "state": g}
            if name in g["branches"]: return {"ok": False, "text": "There is already a branch called " + name + ". Pick it from the list to switch to it.", "state": g}
            g["branches"] = sorted(g["branches"] + [name]); g["branch"] = name; g["upstream"] = ""; g["ahead_by"] = g["behind_by"] = 0
            return {"ok": True, "text": "Switched to a new branch '" + name + "'", "state": g}
        if act == "message":
            time.sleep(1.2)
            if not g["changes"]: return {"ok": False, "text": "Nothing has changed since the last commit, so there is nothing to describe.", "state": g}
            return {"ok": True, "message": "Raise the shop's prices and add a coins module\n\nShop.server.luau charges 120 coins; Coins.luau keeps each player's balance.", "text": "Written by DeepSeek 4.1 Flash. Read it over, then press Commit.", "state": g}
        if act == "commit":
            if not (body.get("message") or "").strip(): return {"ok": False, "text": "Write a short note about what changed first.", "state": g}
            g["commits"].insert(0, {"hash": "9c0ffee", "when": "just now", "subject": body["message"].split("\n")[0]}); g["changes"] = []
            if g["upstream"]: g["ahead_by"] += 1
            return {"ok": True, "text": "[" + g["branch"] + " 9c0ffee] " + body["message"].split("\n")[0], "state": g}
        if act in ("push", "pull"):
            if act == "push": g["ahead_by"] = 0
            else: g["behind_by"] = 0
            return {"ok": True, "text": "Done.", "state": g}
        return {"ok": True, "text": "", "state": g}
    if p == "/api/chat-pin":
        i = body.get("id"); h["pinned"] = [x for x in h["pinned"] if x != i] + ([i] if body.get("on", True) else [])
        return {"ok": True}
    if p == "/api/chat-archive":
        i = body.get("id")
        if body.get("action") == "put_back":
            c = next((x for x in h["archived"] if x["id"] == i), None)
            if not c: return {"ok": False}
            h["archived"].remove(c); h["chats"].insert(0, dict(c, archived=False)); return {"ok": True}
        with COND:
            ev = [e for e in st["events"] if e.get("agent") == i]
            if not any(e["kind"] == "user" for e in ev): return {"ok": False, "error": "This chat is empty, so there is nothing to archive. Close it instead."}
            flags = [e for e in ev if e["kind"] in ("busy", "done")]
            if flags and flags[-1]["kind"] == "busy" and flags[-1].get("value"): return {"ok": False, "error": "It is still working. Stop it or let it finish, then archive it."}
            name = next((e["name"] for e in reversed(ev) if e["kind"] in ("agent_new", "renamed")), "Chat")
            proj = next((e.get("path") for e in reversed(ev) if e["kind"] == "project"), "")
            push(st["events"], {"kind": "agent_removed", "agent": i}); COND.notify_all()
        h["archived"].insert(0, {"id": i, "name": name, "project": proj, "ai": "claude", "updated": time.time(), "messages": sum(1 for e in ev if e["kind"] == "user"), "archived": True, "pinned": i in h["pinned"]})
        return {"ok": True}
    return None


class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, obj, code=200, ctype="application/json"):
        b = obj if isinstance(obj, bytes) else json.dumps(obj).encode()
        self.send_response(code); self.send_header("Content-Type", ctype); self.send_header("Content-Length", str(len(b))); self.send_header("Cache-Control", "no-store"); self.end_headers()
        try: self.wfile.write(b)
        except Exception: pass
    def do_GET(self): self.route(None)
    def refuse(self, st):
        """What this computer's client answers for a computer it cannot use (the contract's three answers)."""
        if st["off"] == "unpaired": return self.send({"error": "not paired"}, 401)
        if st["off"] == "changed": return self.send({"error": "identity changed"}, 502)
        return self.send({"error": "offline"}, 502)
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0); raw = self.rfile.read(n) if n else b""
        try: body = json.loads(raw or b"{}")
        except Exception: body = {}
        self.route(body)
    def route(self, body):
        u = urlparse(self.path); q = parse_qs(u.query); p = u.path
        if p in ("/", "/index.html"): return self.send(open(UI + "/index.html", "rb").read(), ctype="text/html; charset=utf-8")
        # MOCK_IMG=<folder>: this computer's chat pictures (/img/<name>, agents.rs pictures an AI's words show) from there
        if p.startswith("/img/") and os.environ.get("MOCK_IMG"):
            f = os.path.join(os.environ["MOCK_IMG"], os.path.basename(p))
            return self.send(open(f, "rb").read(), ctype="image/png") if os.path.isfile(f) else self.send({"error": "not found"}, 404)
        # ---- the harness's own ----
        if p == "/mock/reset": reset(); return self.send({"ok": True})
        if p == "/mock/status":   # merged into this computer's status (MOCK_NEW_INSTALL's steps)
            for k, v in (body or {}).items(): STATUS[k] = dict(STATUS.get(k) or {}, **v) if isinstance(v, dict) else v
            return self.send({"ok": True})
        if p == "/mock/posts": return self.send(POSTS)
        if p == "/mock/push":
            with COND: push(S["local"]["events"], body); COND.notify_all()
            return self.send({"ok": True})
        if p == "/mock/rpush":   # {"m": id, "event": {...}}
            with COND: push(S["remote"][body["m"]]["events"], body["event"]); COND.notify_all()
            return self.send({"ok": True})
        if p == "/mock/found":   # {"found": [...]}: who finding hears from now on
            S["found"] = body["found"]; return self.send({"ok": True})
        if p == "/mock/off":     # {"m": id, "off": false | true | "unpaired" | "changed"}
            o = body["off"]
            with COND: S["remote"][body["m"]]["off"] = ("off" if o is True else o or False); COND.notify_all()
            return self.send({"ok": True})
        # {"m": id, "fill": 0 | "equal" | n}: its app started again (a new boot): its event ids begin at 1, its chats
        # put back; with fill, what it did on starting numbers up to its old newest id ("equal") or n past it
        if p == "/mock/restart":
            with COND:
                st = S["remote"][body["m"]]; old = st["events"][-1]["id"] if st["events"] else 0
                ev = [dict(e, id=i + 1) for i, e in enumerate(remote0(body["m"])["events"][:3])]
                fill = body.get("fill") or 0
                upto = old if fill == "equal" else (old + fill if fill else 0)
                while len(ev) < upto: ev.append({"id": len(ev) + 1, "kind": "text", "agent": "r1", "text": "Put back " + str(len(ev) + 1) + "."})
                st["events"] = ev; st["boot"] = "boot" + str(time.time()); COND.notify_all()
            return self.send({"ok": True, "old": old, "newest": len(ev)})
        # ---- another computer, through this one's client ----
        if p.startswith("/m/"):
            parts = p.split("/", 3); mid = parts[2]; rest = "/" + (parts[3] if len(parts) > 3 else "")
            if mid not in S["machines"]: return self.send({"error": "unknown computer"}, 404)
            st = S["remote"].setdefault(mid, remote0(mid))
            if st["off"]: return self.refuse(st)
            if body is not None: POSTS.append(["/m/" + mid + rest, body])
            if rest == "/api/events":
                after = int(q.get("after", ["0"])[0])
                if q.get("wait", ["1"])[0] == "0":
                    with COND: return self.send({"events": [e for e in st["events"] if e["id"] > after], "boot": st["boot"]})
                ev = wait_events(st["events"], after, lambda: not st["off"])
                if st["off"]: return self.refuse(st)
                return self.send({"events": ev, "boot": st["boot"]})
            if rest == "/api/status": rsign_tick(mid); return self.send(rstatus(mid))
            if rest in ("/api/signin", "/api/opencode") and body is not None: return self.send(rsign(rest, body, mid))
            if rest == "/api/accounts" and body is not None: return self.send(raccount(body, mid))
            # Install / Install all missing on that computer: each takes 3 s, one after another
            if rest == "/api/ais/install":
                if not R(mid).get("inst_at"): R(mid)["inst_at"] = time.time()
                return self.send({"ok": True, "started": INSTALLING, "not_here": []})
            # a computer asking to connect to that one, until it is answered from here
            # MOCK_ASKS=1: a computer asks to connect to each paired one (off by default: its card covers the page's top)
            if rest == "/api/remote/asks": return self.send([] if S.get("answered") or not os.environ.get("MOCK_ASKS") else [{"req": "q1", "name": "Old laptop", "addr": "10.0.1.23", "at": 0}])
            if rest == "/api/remote/answer": S["answered"] = True; return self.send({"ok": True})
            if rest.startswith("/img/"): return self.send(PNG, ctype="image/png")
            r = chat_api(st, rest, q, body, "r")
            return self.send(r if r is not None else {"ok": True})
        if p.startswith("/media/promo/") and os.environ.get("MOCK_DEMO"):   # demo.py's promos: a cover, and no video
            sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import demo
            parts = p.split("/")
            if len(parts) >= 5 and parts[4] == "cover": return self.send(demo.cover(parts[3]), ctype="image/svg+xml")
            return self.send(b"", 404, "text/plain")
        if not p.startswith("/api/"):
            f = UI + p
            if os.path.isfile(f) and ".." not in p: return self.send(open(f, "rb").read(), ctype=TYPES.get(os.path.splitext(f)[1], "application/octet-stream"))
            return self.send(b"", 404, "text/plain")
        if body is not None: POSTS.append([p, body])
        # a sign-in's link, opened in this computer's browser (the stand-in only notes it)
        if p == "/api/open-link": return self.send({"ok": (body or {}).get("url", "").startswith("https://")})
        # ---- the client's page API (Task B) ----
        if p == "/api/remote/machines":
            ms = [dict(m, online=not S["remote"].get(m["id"], {}).get("off"), paired=S["remote"].get(m["id"], {}).get("off") != "unpaired") for m in S["machines"].values()]
            return self.send({"this": {"id": "me", "name": HERE["given"] or "Laptop"}, "machines": ms})
        if p == "/api/remote/discover":
            time.sleep(0.8)
            return self.send({"found": [dict(f, paired=f["id"] in S["machines"] and S["machines"][f["id"]]["fp"] == f["fp"] and S["remote"].get(f["id"], {}).get("off") != "unpaired") for f in S["found"]]})
        if p == "/api/remote/pair":
            code = "".join(c for c in (body.get("code") or "") if c.isalnum()).upper()
            f = next((x for x in S["found"] if x["addr"] == body.get("addr") or x["name"].lower() == (body.get("addr") or "").lower()), None)
            if not f: return self.send({"ok": False, "error": "Could not reach that computer. Check the name, and that it lets other computers connect."})
            if code != GOOD: return self.send({"ok": False, "error": "That code is not right. Check the code on the other computer and try again."})
            m = {"id": f["id"], "name": f["name"], "addr": f["addr"], "port": f["port"], "fp": f["fp"], "online": True, "last_seen": time.time()}
            with COND:
                S["machines"][f["id"]] = m; S["remote"].setdefault(f["id"], remote0(f["id"]))
                if S["remote"][f["id"]]["off"] in ("unpaired", "changed"): S["remote"][f["id"]]["off"] = False
                COND.notify_all()
            return self.send({"ok": True, "machine": m})
        # ---- pairing with no code: asked, then allowed on the other computer after a few seconds ----
        if p == "/api/remote/ask":
            f = next((x for x in S["found"] if x["addr"] == body.get("addr") or x["name"].lower() == (body.get("addr") or "").lower()), None)
            if not f: return self.send({"ok": False, "error": "Couldn't reach that computer."})
            S["asked"] = time.time()
            return self.send({"ok": False, "waiting": True, "addr": f["addr"], "port": f["port"], "fp": f["fp"], "host_id": f["id"], "name": f["name"], "req": "r1", "key": "k1", "life": 120})
        if p == "/api/remote/ask-wait":
            if time.time() - S.get("asked", 0) < 4: return self.send({"ok": False, "waiting": True})
            f = next(x for x in S["found"] if x["id"] == body.get("host_id"))
            m = {"id": f["id"], "name": f["name"], "addr": f["addr"], "port": f["port"], "fp": f["fp"], "online": True, "last_seen": time.time()}
            with COND:
                S["machines"][f["id"]] = m; S["remote"].setdefault(f["id"], remote0(f["id"])); COND.notify_all()
            return self.send({"ok": True, "machine": m})
        if p == "/api/remote/answer":
            S["answered"] = True
            return self.send({"ok": True})
        # ---- this computer letting others connect (Settings, Other computers) ----
        if p == "/api/remote/host":
            # {action: "rename", name}: this computer's own name ("Laptop") until one is given; blank gives it back
            if body and body.get("action") == "rename": HERE["given"] = "".join(c for c in body.get("name", "") if c.isprintable()).strip()[:60]
            return self.send({"on": True, "port": 47530, "id": "me", "name": HERE["given"] or "Laptop", "system_name": "Laptop", "fp": "c3" * 32, "devices": [], "code": None, "error": None})
        if p == "/api/notes": return self.send({"all": {"notes": 0, "rules": 0}})
        if p == "/api/about-you":
            ay = S.setdefault("about_you", "- Makes Roblox games as a hobby; Pet Valley is the main one\n- Works on a school laptop: keep playtests short\n- Prefers short replies and a screenshot over a long explanation\n- Likes soft, rounded, colourful UI; hates muted grey \"AI-looking\" screens")
            if body is not None:
                text = (body.get("text") or "").replace("\r\n", "\n").strip("\n")
                if len(text) > 1500:
                    return self.send({"ok": False, "text": ay, "used": len(ay), "cap": 1500, "why": "Not saved: About you would be %d over its 1,500 characters. Remove or merge lines in the same call." % (len(text) - 1500)})
                S["about_you"] = text
                return self.send({"ok": True, "text": text, "used": len(text), "cap": 1500})
            return self.send({"text": ay, "used": len(ay), "cap": 1500})
        if p == "/api/codemap": return self.send(codemap_of(q.get("path", [""])[0]))
        # the message box's "@" list (a project's files and the Knowledge notes), its "/" skills, and a chat's usage
        if p == "/api/mentions":
            files = ["README.md", "default.project.json", "src/client/DoubleJump.client.luau", "src/client/Ui/ShopMenu.client.luau", "src/server/Lava.server.luau", "src/shared/Config.luau", "docs/game bible.md"] if q.get("path", [""])[0] else []
            return self.send({"files": files, "notes": [{"title": n["title"], "path": n["path"], "category": n["category"]} for n in KN["notes"] if n["kind"] != "skill"]})
        if p == "/api/skill-list":
            return self.send({"skills": [{"id": "review", "description": "Review the changes for bugs before they ship.", "applies": "both", "native": True},
                                         {"id": "roblox-ui", "description": "Roblox UI and visual effects patterns: scaling, tweens, juicy game feel.", "applies": "game", "native": False},
                                         {"id": "test-plan", "description": "Write a test plan for a feature.", "applies": "both", "native": False}]})
        if p == "/api/chat-usage":
            return self.send({"turns": 6, "input": 18400, "output": 9200, "cache_read": 1203000, "cache_write": 64000, "total": 1294600, "cost": 2.41, "costed": 6, "unreported": 0})
        if p == "/api/learning/history" and LEARNING:
            HIST = S.setdefault("history", learning_history(time.time()))
            before = q.get("before", [""])[0]
            rows = HIST[[c["id"] for c in HIST].index(before) + 1:] if before in [c["id"] for c in HIST] else ([] if before else HIST)
            return self.send({"ok": True, "changes": rows[:int(q.get("limit", ["50"])[0])]})
        if p == "/api/learning/undo" and LEARNING:
            HIST = S.setdefault("history", learning_history(time.time()))
            hit = next((c for c in HIST if c["id"] == (body or {}).get("id")), None)
            if not hit: return self.send({"ok": False, "why": "No such change"})
            if hit["kind"] == "profile": return self.send({"ok": False, "why": "Changed since", "path": hit["path"]})
            HIST.insert(0, {"id": "%d-ffffff" % int(time.time() * 1000), "at": time.time(), "by": "user", "chat": None, "kind": hit["kind"], "action": "undo", "path": hit["path"], "flag": None, "undoes": hit["id"]})
            return self.send({"ok": True, "path": hit["path"]})
        if p == "/api/knowledge-graph": return self.send({"notes": KN["notes"], "links": [list(l) for l in KN["links"]], "categories": KN["categories"]})
        # Setup's skills: the library (one entry per skill on the map, with its category) and, once, the line saying
        # how the skills and notes were sorted into categories; {action: "sorted_seen"} says it was shown
        if p == "/api/skills":
            if body is not None:
                if body.get("action") == "sorted_seen": SORTED["line"] = None
                return self.send({"ok": True})
            sk = [{"id": n["title"], "name": n["title"], "description": "A skill in " + n["category"] + ".", "owner": "app", "applies": "both", "category": n["category"], "dir": os.path.dirname(n["path"])} for n in KN["notes"] if n["kind"] == "skill"]
            return self.send({"skills": sk, "pending": [], "sorted": SORTED["line"]})
        if p == "/api/knowledge-note":
            path = q.get("path", [""])[0]
            if ".." in path or not path.lower().endswith(".md") or path not in KN_TEXT: return self.send({"ok": False, "error": "That is not one of your notes."})
            return self.send({"ok": True, "text": KN_TEXT[path], "path": path, "targets": KN_TARGETS.get(path, {})})
        if p == "/api/knowledge-open":
            return self.send({"ok": True} if body.get("path") in KN_TEXT else {"ok": False, "error": "That is not one of your notes."})
        if p == "/api/remote/forget":
            S["machines"].pop(body.get("id"), None); return self.send({"ok": True})
        # ---- this computer ----
        if p == "/api/events":
            after = int(q.get("after", ["0"])[0])
            if q.get("wait", ["1"])[0] == "0":
                with COND: return self.send({"events": [e for e in S["local"]["events"] if e["id"] > after]})
            return self.send({"events": wait_events(S["local"]["events"], after)})
        # this computer's own More accounts and sign-ins (MOCK_ACCOUNTS): Add starts the new account's sign-in the
        # desktop way (its page would open in this computer's browser); Cancel ends it; Remove takes it away
        if ACCOUNTS and p == "/api/accounts" and body is not None:
            acc = STATUS["ai"]["accounts"].get(body.get("ai"))
            if not acc or not acc.get("offered"): return self.send({"ok": False, "error": "Another account is not offered for that AI here."})
            if body.get("action") == "add":
                S["ln"] = S.get("ln", 0) + 1; name = body["ai"] + "-2-new" + str(S["ln"]); i = body["ai"] + ":" + name
                acc["accounts"].append({"id": i, "name": name, "n": len(acc["accounts"]) + 2, "broken": False, "ready": False})
                STATUS["ai"]["sign_in"][i] = {"offered": True, "state": "out", "login": {"state": "waiting", "message": ""}}
                return self.send({"ok": True, "id": i, "login": {"state": "waiting", "message": ""}})
            if body.get("action") == "remove":
                acc["accounts"] = [dict(x, n=k + 2) for k, x in enumerate(x for x in acc["accounts"] if x["name"] != body.get("name"))]
                STATUS["ai"]["sign_in"].pop(body["ai"] + ":" + (body.get("name") or ""), None)
                return self.send({"ok": True, "left": None})
        if ACCOUNTS and p == "/api/signin" and body is not None:
            x = body.get("ai") or ""; cur = STATUS["ai"]["sign_in"].get(x)
            if cur is None: return self.send({"ok": False, "error": "Fridae cannot start that sign-in here."})
            if body.get("action") == "cancel": cur["login"] = {"state": "", "message": ""}
            elif body.get("action") == "login": cur["login"] = {"state": "waiting", "message": ""}
            elif body.get("action") == "logout":
                if x not in SIGNS_OUT: return self.send({"ok": False, "error": "Gemini has no sign-out of its own. Sign out in its own app."})
                STATUS["ai"]["sign_in"][x] = {"offered": True, "state": "out", "sign_out": True, "login": {"state": "", "message": ""}}
                return self.send({"ok": True})
            return self.send(dict(cur, ok=True))
        # the welcome card finished or skipped, and Settings › About's diagnostic report (made up, already cleaned)
        if p == "/api/first-run": STATUS["first_run"] = False; return self.send({"ok": True})
        if p == "/api/diagnostic":
            return self.send({"ok": True, "text": "Fridae " + STATUS["version"] + "\nSystem: macOS 15.2 (aarch64)\n\nAIs\n- Claude Code: found, version 2.1.40, signed in (new chats start on it)\n- Gemini (Antigravity): not found\n- Cursor: found, version 2025.11.25-d5b3271, signed out\n- OpenCode: found, version 1.4.0\n- ChatGPT (Codex): not found\n\nTools\n- Roblox Studio's MCP server: on\n- Studio plugin: version 7 installed, this app's is 7, connected\n- Blender: found\n- Git: found\n- Updates: current\n\nRecent errors (the last 2 since the app started, newest last)\n- Could not read ~/Documents/Obby Rush/src/a.lua: no such file\n- Claude is not signed in. Sign in, then send your message again."})
        if p == "/api/status":
            if os.environ.get("MOCK_DEMO"):   # the README's screenshots: plan limits (demo.py)
                sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import demo
                return self.send(dict(STATUS, limits=demo.limits(time.time())))
            return self.send(STATUS)
        if p == "/api/agy-fast":
            af = S.setdefault("agy_fast", {"ok": True, "available": True, "enabled": True, "version": "0.3.4",
                                           "node_ok": True, "node_version": "v26.13.0", "has_rg": True,
                                           "cli_available": True, "cli_installed": False, "cli_path": "~/.gemini/config/plugins/agy-fast"})
            if body is not None:
                act = body.get("action")
                if act == "toggle": af["enabled"] = bool(body.get("enabled", not af["enabled"]))
                elif act == "check": return self.send({"ok": True, "latency_ms": 24, "tools": ["batch_search", "quick_outline", "read_slices"]})
                elif act == "install_cli": af["cli_installed"] = True; return self.send(dict(af, note="Installed into ~/.gemini/config/plugins/agy-fast."))
                elif act == "remove_cli": af["cli_installed"] = False; return self.send(dict(af, note="Removed from Antigravity CLI plugins."))
            return self.send(af)
        if p == "/api/routines":
            now = time.time()
            bp = [
                {"id": "morning-brief", "title": "Morning Project Briefing", "tagline": "Start the day with git status, recent commits, and open blockers.", "icon": "sun",
                 "schedule": {"kind": "daily", "hour": 9, "minute": 0, "days": [1, 2, 3, 4, 5]}, "schedule_label": "Weekdays at 9:00 AM", "full_auto": False, "grace_minutes": 60,
                 "prompt": "Check git status, recent commits since yesterday, and any pending work in PROJECT.md or TODOs."},
                {"id": "test-watch", "title": "Test & Lint Watch", "tagline": "Run your test suite cleanly and surface only new regressions.", "icon": "shield",
                 "schedule": {"kind": "interval", "every_minutes": 360}, "schedule_label": "Every 6 hours", "full_auto": False, "grace_minutes": 30,
                 "prompt": "Run the project's fast checks (tests and typecheck/lint). Summarize only failures."},
                {"id": "eod-wrap", "title": "End-of-Day Progress Wrap", "tagline": "Summarize today's commits, changed files, and loose ends.", "icon": "moon",
                 "schedule": {"kind": "daily", "hour": 17, "minute": 30, "days": [1, 2, 3, 4, 5]}, "schedule_label": "Weekdays at 5:30 PM", "full_auto": False, "grace_minutes": 90,
                 "prompt": "Review today's git log and working tree changes. Draft a crisp end-of-day recap."},
                {"id": "weekly-sweep", "title": "Weekly Maintenance Sweep", "tagline": "Spot stale branches, outdated notes, and cleanup opportunities.", "icon": "sparkles",
                 "schedule": {"kind": "weekly", "hour": 10, "minute": 0, "days": [1]}, "schedule_label": "Mon at 10:00 AM", "full_auto": False, "grace_minutes": 180,
                 "prompt": "Audit the workspace for merged branches, dead TODOs, and docs that drifted from code."},
                {"id": "repo-watch", "title": "Repo Watch (Zero-Token)", "tagline": "Poll git status with exponential backoff (1m to 15m) and wake an agent only when changes appear.", "icon": "shield",
                 "schedule": {"kind": "interval", "every_minutes": 1}, "schedule_label": "Every minute", "full_auto": False, "grace_minutes": 15,
                 "pre_check": "git status --short && git rev-parse --short HEAD", "pre_check_mode": "on_change", "watch_backoff": True, "worktree": False,
                 "max_consecutive_failures": 3, "max_run_minutes": 10,
                 "prompt": "New repository changes were detected by the pre-check gate. Inspect the diff and summarize what changed concisely."},
                {"id": "custom", "title": "Custom Routine", "tagline": "Start from scratch with your own prompt, schedule, skills, and notepad.", "icon": "clock",
                 "schedule": {"kind": "manual"}, "schedule_label": "Manual only", "full_auto": False, "grace_minutes": 30, "prompt": ""},
            ]
            rt = S.setdefault("routines", [
                {"id": "rt-demo-1", "name": "Morning Project Briefing", "enabled": True, "project": A,
                 "schedule": {"kind": "daily", "hour": 9, "minute": 0, "days": [1, 2, 3, 4, 5]},
                 "schedule_label": "Weekdays at 9:00 AM", "effective_interval_minutes": None,
                 "prompt": "Summarize yesterday's commits, open PRs, and top blockers in PROJECT.md before standup.",
                 "skills": ["review"], "ai": "claude", "model": None, "effort": "medium", "full_auto": False, "notify": True, "grace_minutes": 60,
                 "pre_check": None, "pre_check_mode": "on_change", "watch_backoff": False, "backoff_step": 0,
                 "worktree": True, "worktree_branch": "fridae/routine-rt-demo-1", "context_from": ["rt-demo-2"],
                 "max_consecutive_failures": 3, "consecutive_failures": 1, "circuit_open": False, "max_run_minutes": 15,
                 "notepad": {"last_commit_sha": "4ff78e1", "focus_area": "ui/routines"}, "notepad_bytes": 38,
                 "created_at": now - 86400 * 5, "updated_at": now - 3600, "next_run_at": now + 14400, "last_run_at": now - 7200,
                 "last_status": "ok", "last_error": None, "last_chat_id": "a1", "running_chat_id": None,
                 "runs": [{"id": "run-101", "started_at": now - 7200, "finished_at": now - 7142, "status": "ok", "chat_id": "a1", "trigger": "schedule",
                           "summary": "All 1,388 desktop Rust tests green. Isolated worktree branch ready for review.", "error": None, "worktree_branch": "fridae/routine-rt-demo-1"}]},
                {"id": "rt-demo-2", "name": "Repo & CI Watch", "enabled": True, "project": A,
                 "schedule": {"kind": "interval", "every_minutes": 1}, "schedule_label": "Every minute", "effective_interval_minutes": 5,
                 "prompt": "Inspect new git diffs and run fast checks. Flag only newly broken tests or lint regressions.",
                 "skills": ["test-plan"], "ai": "gemini", "model": "gemini-4-carbon-high", "effort": None, "full_auto": True, "notify": True, "grace_minutes": 15,
                 "pre_check": "git status --short && git rev-parse --short HEAD", "pre_check_mode": "on_change", "watch_backoff": True, "backoff_step": 2,
                 "worktree": False, "worktree_branch": None, "context_from": [],
                 "max_consecutive_failures": 3, "consecutive_failures": 0, "circuit_open": False, "max_run_minutes": 10,
                 "notepad": {"last_green_suite": "1388/1388"}, "notepad_bytes": 25,
                 "created_at": now - 86400 * 2, "updated_at": now - 180, "next_run_at": now + 300, "last_run_at": now - 180,
                 "last_status": "skipped", "last_error": None, "last_chat_id": "a1", "running_chat_id": None,
                 "runs": [{"id": "run-102", "started_at": now - 180, "finished_at": now - 179, "status": "skipped", "chat_id": None, "trigger": "schedule",
                           "summary": "Pre-check unchanged (digest matched). Next check in 5m.", "error": None, "worktree_branch": None},
                          {"id": "run-100", "started_at": now - 21600, "finished_at": now - 21530, "status": "ok", "chat_id": "a1", "trigger": "schedule",
                           "summary": "Zero TypeScript errors; desktop and headless Rust suites both passed.", "error": None, "worktree_branch": None}]},
                {"id": "rt-demo-3", "name": "Nightly Dependency Audit", "enabled": False, "project": A,
                 "schedule": {"kind": "weekly", "hour": 10, "minute": 0, "days": [1]}, "schedule_label": "Mon at 10:00 AM", "effective_interval_minutes": None,
                 "prompt": "Check outdated crates and npm packages and report security advisories.",
                 "skills": [], "ai": None, "model": None, "effort": None, "full_auto": False, "notify": True, "grace_minutes": 180,
                 "pre_check": "cargo audit -q", "pre_check_mode": "on_nonzero", "watch_backoff": False, "backoff_step": 0,
                 "worktree": False, "worktree_branch": None, "context_from": [],
                 "max_consecutive_failures": 3, "consecutive_failures": 3, "circuit_open": True, "max_run_minutes": 15,
                 "notepad": {"_circuit_tripped_at": str(int(now - 3600)), "_last_failure": "Registry index unreachable (offline)."}, "notepad_bytes": 68,
                 "created_at": now - 86400 * 10, "updated_at": now - 3600, "next_run_at": None, "last_run_at": now - 3600,
                 "last_status": "circuit_open", "last_error": "Circuit breaker opened after 3 failures. Last error: Registry index unreachable (offline).",
                 "last_chat_id": "a1", "running_chat_id": None,
                 "runs": [{"id": "run-099", "started_at": now - 3600, "finished_at": now - 3590, "status": "error", "chat_id": None, "trigger": "schedule",
                           "summary": None, "error": "Registry index unreachable (offline).", "worktree_branch": None}]},
            ])
            if body is not None:
                act = body.get("action")
                if act == "preview_schedule":
                    sc = body.get("schedule") or {}
                    kind = sc.get("kind", "manual")
                    lbl = "Manual only" if kind == "manual" else ("Every %d min" % int(sc.get("every_minutes", 60)) if kind == "interval" else ("Cron: %s" % sc.get("expr", "")) if kind == "cron" else "Scheduled at %02d:%02d" % (int(sc.get("hour", 9)), int(sc.get("minute", 0))))
                    return self.send({"ok": True, "label": lbl, "next_run_at": None if kind == "manual" else now + 3600})
                if act == "test_pre_check":
                    return self.send({"ok": True, "exit_code": 0, "digest": "a8c91d4f20b3e7c1093a", "output": "M app-rs/src/routines.rs\n4ff78e1", "timed_out": False, "duration_ms": 14})
                if act == "reset_circuit":
                    for item in rt:
                        if item["id"] == body.get("id"):
                            item["circuit_open"] = False
                            item["consecutive_failures"] = 0
                            item["enabled"] = True
                            item["last_status"] = None
                            item["last_error"] = None
                            item["next_run_at"] = now + 3600
                if act == "toggle":
                    for item in rt:
                        if item["id"] == body.get("id"):
                            item["enabled"] = bool(body.get("enabled", not item["enabled"]))
                            if item["enabled"]:
                                item["circuit_open"] = False
                                item["consecutive_failures"] = 0
                            item["next_run_at"] = (now + 3600) if item["enabled"] else None
                elif act == "delete":
                    S["routines"] = [item for item in rt if item["id"] != body.get("id")]
                elif act == "create":
                    rt.insert(0, {"id": "rt-new-%d" % len(rt), "name": body.get("name", "Routine"), "enabled": True, "project": body.get("project"),
                                  "schedule": body.get("schedule", {"kind": "manual"}), "schedule_label": "Custom schedule", "effective_interval_minutes": None,
                                  "prompt": body.get("prompt", ""), "skills": body.get("skills", []), "ai": body.get("ai"), "model": body.get("model"),
                                  "effort": body.get("effort"), "full_auto": bool(body.get("full_auto")), "notify": bool(body.get("notify", True)),
                                  "grace_minutes": int(body.get("grace_minutes", 30)), "pre_check": body.get("pre_check"), "pre_check_mode": body.get("pre_check_mode", "on_change"),
                                  "watch_backoff": bool(body.get("watch_backoff")), "backoff_step": 0, "worktree": bool(body.get("worktree")), "worktree_branch": None,
                                  "context_from": body.get("context_from", []), "max_consecutive_failures": int(body.get("max_consecutive_failures", 3)),
                                  "consecutive_failures": 0, "circuit_open": False, "max_run_minutes": int(body.get("max_run_minutes", 15)),
                                  "notepad": body.get("notepad", {}), "notepad_bytes": 0,
                                  "created_at": now, "updated_at": now, "next_run_at": now + 3600, "last_run_at": None, "last_status": None,
                                  "last_error": None, "last_chat_id": None, "running_chat_id": None, "runs": []})
                elif act == "update":
                    for item in rt:
                        if item["id"] == body.get("id"):
                            for k in ("name", "prompt", "project", "schedule", "skills", "ai", "model", "effort", "full_auto", "notify", "grace_minutes",
                                      "pre_check", "pre_check_mode", "watch_backoff", "worktree", "context_from", "max_consecutive_failures", "max_run_minutes", "notepad"):
                                if k in body: item[k] = body[k]
                elif act == "notepad_set":
                    for item in rt:
                        if item["id"] == body.get("id"): item.setdefault("notepad", {})[body["key"]] = body.get("value", "")
                elif act == "notepad_del":
                    for item in rt:
                        if item["id"] == body.get("id"): item.get("notepad", {}).pop(body.get("key"), None)
            return self.send({"ok": True, "routines": S["routines"], "blueprints": bp})
        if p == "/api/promos" and os.environ.get("MOCK_DEMO"):
            sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import demo
            return self.send({"cards": demo.promos(time.time())})
        if p == "/api/promo-engine" and os.environ.get("MOCK_DEMO"):
            return self.send({"engine": {"ready": True, "short": "The promo engine is ready."}})
        if p == "/api/promo-styles" and os.environ.get("MOCK_DEMO"):
            return self.send({"ok": True, "styles": []})
        if p == "/api/usage" and os.environ.get("MOCK_DEMO"):
            sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import demo
            since = float((body or {}).get("since") or 0); now = time.time()
            recs = [r for r in demo.usage(now) if r["t"] >= since]
            learning = None
            if LEARNING:
                for k in range(9):
                    t = now - k * 70000 - 3000; ai = "claude" if k % 3 else "gemini"; i, o, c = 3200 + k * 150, 380, 600
                    if t >= since: recs.append({"t": t, "ai": ai, "chat": "c%d" % k, "tag": "reviewer", "input": i, "output": o, "cache_read": c, "cache_write": 0, "total": i + o + c, "cost": None})
                kinds = ["note", "note", "rule", "skill", "note", "profile", "note", "skill", "rule", "note", "profile", "note"]
                ev = [{"at": now - k * 50000 - 600, "kind": kd, "action": "patch" if kd == "skill" and k % 2 else "create", "by": "reviewer" if k % 3 else "ai", "path": ""} for k, kd in enumerate(kinds)]
                learning = {"learned": {"events": [e for e in ev if e["at"] >= since]}}
            return self.send({"ok": True, "records": recs, "learning": learning})
        if p == "/api/compact-settings":   # config compact_idle and compact_after
            if "idle" in body:
                if body["idle"] not in ("on_return", "before_cache_expires", "off"): return self.send({"error": "Pick one of the choices."})
                STATUS["compact_idle"] = body["idle"]
            if "after" in body:
                a = body["after"]
                if a is not None and not (isinstance(a, int) and 100000 <= a <= 1000000): return self.send({"error": "Use a number from 100,000 to 1,000,000, or leave it empty."})
                STATUS["compact_after"] = a
            return self.send({"ok": True})
        r = git_and_pins(S["local"], p, body)
        if r is not None: return self.send(r)
        r = chat_api(S["local"], p, q, body, "a")
        if r is not None: return self.send(r)
        return self.send({"ok": True, "events": [], "projects": [], "cards": [], "records": [], "chats": [], "items": [], "skills": [], "accounts": []})

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 8798), H).serve_forever()
