"""Made-up projects and chats for the README's screenshots (MOCK_DEMO=1 tests/remote-page/mock.py): nothing here
is anyone's real work. A few games and a plain project, a finished chat with its steps and a code block, and one
chat still at work."""

G1, G2, P1, P2 = "/Users/demo/Games/Skyline Obby", "/Users/demo/Games/Lantern Tales", "/Users/demo/Work/Portfolio", "/Users/demo/Work/Clip Cutter"

# `box`: the sidebar's box each is listed in (app-rs projects.rs describe)
PROJECTS = [{"path": G1, "name": "Skyline Obby", "type": "game", "kind": "game", "bible": True, "box": "game"},
            {"path": G2, "name": "Lantern Tales", "type": "game", "kind": "game", "bible": True, "box": "game"},
            {"path": P1, "name": "Portfolio site", "type": "plain", "kind": "plain", "bible": False, "box": "website"},
            {"path": P2, "name": "Clip Cutter", "type": "plain", "kind": "plain", "bible": False, "box": "program"}]

LAVA = """The lava stage is in. Six jumps over a pool of lava that rises a little every ten seconds, with a checkpoint after every third jump.

**What changed**
- `LavaStage.server.luau` raises the lava on the server, so every player sees the same height.
- `Checkpoint.luau` saves where a player last touched a pad and puts them back there when the lava gets them.
- The jumps get 4 studs wider apart as you climb, so the end is harder than the start.

```lua
local RISE_EVERY, RISE_BY = 10, 0.6
while true do
    task.wait(RISE_EVERY)
    lava.Position += Vector3.new(0, RISE_BY, 0)
end
```

I playtested it in Studio: the lava resets when the round ends and nobody falls through the checkpoints.

STATUS: DONE"""

SHOP = """The shop opens from the coin button at the top right. It has three tabs (Trails, Pets, Boosts), each item shows its price in coins, and anything you can't afford yet is greyed out with how many coins you still need.

Purchases are checked on the server before the coins are taken.

STATUS: DONE"""


def events(now):
    ev = []

    def add(**e):
        e["id"] = len(ev) + 1
        ev.append(e)

    def chat(aid, name, path, ai="claude"):
        add(kind="agent_new", agent=aid, name=name, ai=ai)
        pr = next(p for p in PROJECTS if p["path"] == path)
        add(**dict(pr, kind="project", agent=aid))

    chat("a1", "Lava stage", G1)
    add(kind="user", agent="a1", text="Build a lava stage: six jumps, the lava rises slowly, and a checkpoint every three jumps.")
    add(kind="busy", agent="a1", value=True)
    for label in ["Reading the game bible", "Looking at the existing stages", "Writing LavaStage.server.luau",
                  "Writing Checkpoint.luau", "Playtesting in Studio"]:
        add(kind="tool", agent="a1", label=label)
    add(kind="text", agent="a1", text=LAVA)
    add(kind="done", agent="a1")
    add(kind="context", agent="a1", used=182000, max=1000000, threshold=967000, cache_until=None, at=now - 600)

    chat("a2", "Coin shop", G1)
    add(kind="user", agent="a2", text="Add a shop where players spend coins on trails, pets and boosts.")
    add(kind="busy", agent="a2", value=True)
    for label in ["Designing the shop screen", "Writing ShopController.client.luau", "Writing ShopService.server.luau"]:
        add(kind="tool", agent="a2", label=label)
    add(kind="text", agent="a2", text=SHOP)
    add(kind="done", agent="a2")

    chat("a3", "Night market quest", G2, ai="gemini")
    add(kind="user", agent="a3", text="Write the night market quest: three lantern makers, one of them is lying.")
    add(kind="busy", agent="a3", value=True)
    add(kind="tool", agent="a3", label="Reading the story notes")
    add(kind="tool", agent="a3", label="Writing the quest's dialogue")

    chat("a4", "Landing page", P1, ai="opencode")
    add(kind="user", agent="a4", text="Make the landing page load faster on phones.")
    add(kind="busy", agent="a4", value=True)
    add(kind="tool", agent="a4", label="Measuring the page")
    add(kind="text", agent="a4", text="The hero image was 4 MB. It is now a 180 KB WebP with a phone-sized version, and the fonts load without blocking the text.\n\nSTATUS: DONE")
    add(kind="done", agent="a4")
    return ev


DOUBLE = """Double jump is in. Press jump again in the air for a second, smaller hop, once per jump.

**What changed**
- `DoubleJump.client.luau` listens for the second press and gives a 70% hop.
- The lava stage's widest gaps are now made for it, so the climb still feels fair.

```lua
humanoid.StateChanged:Connect(function(_, new)
    if new == Enum.HumanoidStateType.Landed then canDouble = true end
end)
```

I playtested it in Studio: one extra jump per leap, and it resets on landing.

STATUS: DONE"""


def reply(aid):
    """A made-up answer to whatever is sent in the demo, for the README's GIFs: (seconds to wait, event) pairs, so the
    steps tick by one after another and the answer comes in after them, as a real turn does."""
    out = [(0.6, {"kind": "busy", "agent": aid, "value": True})]
    for label in ["Reading LavaStage.server.luau", "Writing DoubleJump.client.luau", "Tuning the jump gaps", "Playtesting in Studio"]:
        out.append((0.9, {"kind": "tool", "agent": aid, "label": label}))
    out.append((1.1, {"kind": "text", "agent": aid, "text": DOUBLE}))
    out.append((0.2, {"kind": "done", "agent": aid}))
    return out


def history(now):
    return {"chats": [{"id": "s1", "name": "Spawn area polish", "project": G1, "ai": "claude", "updated": now - 86400, "messages": 12},
                      {"id": "s2", "name": "Lantern glow shader", "project": G2, "ai": "claude", "updated": now - 3 * 86400, "messages": 8}],
            "deleted": []}


def local(now):
    return {"projects": PROJECTS, "events": events(now), "history": history(now), "next": 1}


def limits(now):
    """Plan limits as the app's status has them (limits.rs): two Claude accounts and a Gemini one, one running low."""
    H, W = 18000, 604800
    return {"accounts": [
        {"ai": "claude", "account": "own", "label": "Claude · Account 1", "checked": now - 120, "windows": [
            {"id": "five_hour", "label": "Session", "used": 0.38, "resets": now + 2 * 3600 + 600, "length": H},
            {"id": "seven_day", "label": "Weekly", "used": 0.46, "resets": now + 3 * 86400, "length": W},
            {"id": "seven_day_opus", "label": "Weekly · Opus", "used": 0.84, "resets": now + 3 * 86400, "length": W}]},
        {"ai": "claude", "account": "claude-2-demo", "label": "Claude · Account 2", "checked": now - 300, "windows": [
            {"id": "five_hour", "label": "Session", "used": 0.05, "resets": now + 4 * 3600, "length": H},
            {"id": "seven_day", "label": "Weekly", "used": 0.21, "resets": now + 5 * 86400, "length": W}]},
        {"ai": "gemini", "account": "own", "label": "Gemini · Account 1", "checked": now - 240, "windows": [
            {"id": "5h", "label": "Session", "used": 0.12, "resets": now + 3 * 3600, "length": H},
            {"id": "weekly", "label": "Weekly", "used": 0.31, "resets": now + 6 * 86400, "length": W}]}]}


def usage(now):
    """Two weeks of turns (usage.rs's lines), made up: busier on some days, more Claude than the rest."""
    import random
    rnd, out = random.Random(7), []
    for d in range(14):
        day = now - (13 - d) * 86400
        for ai, turns, size in (("claude", 6 + (d * 5) % 11, 90000), ("gemini", (d * 3) % 6, 60000), ("opencode", (d % 4 == 1) * 3, 40000), ("cursor", (d % 5 == 2) * 2, 50000)):
            for _ in range(turns):
                inp, outp, cache = rnd.randint(size // 3, size), rnd.randint(size // 20, size // 6), rnd.randint(size, size * 4)
                out.append({"t": day - rnd.randint(0, 6 * 3600), "ai": ai, "input": inp, "output": outp, "cache_read": cache, "total": inp + outp + cache,
                            "cost": round((inp * 3 + outp * 15) / 1e6, 4) if ai == "claude" else None})
    return out


def promos(now):
    """Skyline Obby's finished promos (lib.ts Card), from its two chats: two today, two yesterday, one last week. One
    check found a problem."""
    import datetime
    def at(days, hour):
        d = datetime.datetime.fromtimestamp(now).replace(hour=hour, minute=10, second=0, microsecond=0) - datetime.timedelta(days=days)
        return d.astimezone().isoformat(), d.timestamp()
    out = []
    for pid, agent, folder, style, secs, days, hour, cap, check in [
        ("lava-reveal", "a1", "Lava stage reveal", "hype-cut", 30, 0, 9, "The floor is lava. For real this time #roblox #obby", {"passed": True}),
        ("coin-shop", "a2", "Coin shop tour", "update-log", 15, 0, 8, "New shop just dropped: trails, pets and boosts", {"passed": False, "problems": ["The shop sign sits under TikTok's buttons for 2 seconds."]}),
        ("speedrun", "a1", "Speedrun to the top", "fast-cuts", 30, 1, 17, "Can you beat 2:14?", {"passed": True}),
        ("checkpoint-fails", "a1", "Checkpoint fails", "funny-moments", 15, 1, 12, "When the checkpoint saves you", {"passed": True}),
        ("night-teaser", "a2", "Night mode teaser", "cinematic", 60, 6, 20, "Something's coming after dark...", {"passed": True, "notes": ["The music fades out a second early."]}),
    ]:
        iso, t = at(days, hour)
        out.append({"id": pid, "agent": agent, "folder": "/Users/demo/Promos/" + folder, "style": style, "duration": secs,
                    "created": iso, "mtime": t, "caption_text": cap, "check": check})
    return out


def cover(pid):
    """A promo's cover: a tall grey picture, a little different for each promo (no colour stands for anything)."""
    h = sum(map(ord, pid)) % 5
    y = 40 + h * 12
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="180" height="320" viewBox="0 0 180 320">'
            '<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2b2b2f"/><stop offset="1" stop-color="#111113"/></linearGradient>'
            '<radialGradient id="r" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#77777c"/><stop offset="1" stop-color="#77777c" stop-opacity="0"/></radialGradient></defs>'
            '<rect width="180" height="320" fill="url(#g)"/><circle cx="%d" cy="%d" r="70" fill="url(#r)"/>'
            '<rect y="250" width="180" height="70" fill="#3a3a3e"/></svg>' % (50 + h * 20, y + 80)).encode()
