#!/usr/bin/env python
"""rbxkit MCP server: exposes the toolkit to any agent that speaks the Model
Context Protocol (Claude, Cursor, Codex, Gemini CLI, Windsurf, ...).

Start it with:  python rbxkit_mcp.py     (stdio transport, no dependencies)

It works beside Roblox's own Studio MCP server, which is what actually touches
Studio. This server supplies everything around it: Blender, textures, icons,
animation and video tools, the Luau snippets to run in Studio, and the guides
that say how to use it all.
"""
import base64, json, os, re, subprocess, sys, tempfile, threading, time, uuid
try:
    import fcntl
except ImportError:
    fcntl = None

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rbxpaths
from rbxpaths import KIT, SRC, VERSION, KitError, cli, mcp_command, no_window
MAX_IMAGE = 1_500_000
MAX_IMAGES = 4

# which guides to load for which kind of request lives in routing.txt (the app uses the same file)
INSTRUCTIONS = """rbxkit: Roblox Studio toolkit. It works beside the Roblox Studio MCP tools (execute_luau, screen_capture,
start_stop_play, ...). rbx_studio_snippet returns ready-made Luau to run in Studio. Tools that produce images return
them: always look before reporting a model, texture or icon as done. rbx_codemap is a map of the game's code (which
script requires which module, who fires and answers each remote): ask it before searching or opening scripts.

{routing}- Generated textures: `rbx_generate_texture` makes surface materials, particle sprites and decals (through the user's Gemini
  key, or by asking the user to make the image in their Gemini chat). For plain tileable surfaces prefer Studio's generate_material.
  Use it only for textures, never for UI, icons, logos or typography.
- Generated images: `rbx_image` makes a picture from a prompt at an exact size and saves it in the game's project folder
  (on the user's own Gemini plan, through Antigravity; `transparent: true` cuts the subject out). Good for the game
  icon, thumbnail key art, UI art and concept art. Each picture costs some of the user's plan: make a few considered
  ones, never batches. Captured footage of the real game is still what shows gameplay; never another game's characters
  or art. Lettering and layout are still built natively with real fonts. rbx_image uploads nothing; uploads follow
  the guide's upload rules.
To pick the style guide, look at the place first (its existing UI, materials and colours); if it is new or unclear,
choose the closest and say which you chose. Guides already read in this chat do not need loading again.

More tools, for when they fit:
- `rbx_project`: the game's project folder. `checkpoint` before and after a risky change to scripts (it saves every script to
  files and commits them; it does not cover parts or UI), `changes` to see which scripts differ, `restore_scripts` to put
  scripts back (a dry run unless `confirm` is true), `info` at the start of a task.
- `rbx_economy`: before settling prices, upgrade costs, rebirths or drop rates, simulate them: it shows how long each
  purchase takes and flags slow starts, walls, runaway inflation and content that runs out.
- `rbx_market`: live public numbers for Roblox experiences (players now, visits, like ratio) when comparing with existing games.
- `rbx_research`: Roblox's public charts summarised (genres, openings, rising new games, the top of each chart) when
  deciding what to make or how a genre is doing.
- `rbx_team`: inside the app, hand an independent piece of work to a worker, or finished work to a critic, then `wait`
  for their reports. Give each a full brief; they start knowing nothing.
- Studio snippets (rbx_studio_snippet): `vet_asset` before trusting an inserted model, `perf_capture` for frame time and
  instance budgets, `session_recorder` to record what a playtest was like for the player, `sound_probe` to measure a sound.
""".replace("{routing}", rbxpaths.slurp(os.path.join(SRC, "routing.txt")))

# What a chat whose project is not a Roblox one is told (RBXKIT_ROBLOX=0): the general tools only.
GENERAL_INSTRUCTIONS = """rbxkit: Fridae's tools for any project. rbx_vault searches the user's knowledge vault and permanent notes (search
it before answering or starting work, and whenever the user drops random tidbits, preferences, facts, or says "remember",
save and organize them with action 'note'), rbx_skill lists and loads the user's skills, rbx_guide reads a guide,
rbx_board keeps the project's board, rbx_team runs a parallel swarm of specialist workers on the team board whenever the
user asks to swarm or work in parallel (in plain English or /swarm), rbx_image makes or keeps an image on the user's own
Gemini plan (a few considered ones, never batches), and rbx_video looks at a video. Tools that produce images return them:
look before reporting visual work as done.
rbx_codemap is a map of the project's code: ask it where something lives and what uses it before searching or opening
files, then open only the lines it points to.
"""

# The tools only a Roblox project gets: Studio, Blender, textures and effects, the place's scripts, Roblox's market and
# charts, the game's numbers and promos. Every other chat lists the rest (RBXKIT_ROBLOX=0, set by the app).
ROBLOX_TOOLS = frozenset({"rbx_studio_snippet", "rbx_blender", "rbx_texture", "rbx_check_images", "rbx_icon", "rbx_animation",
                          "rbx_studio_lock", "rbx_generate_texture", "rbx_vfx_package", "rbx_project", "rbx_economy",
                          "rbx_research", "rbx_market", "rbx_promo"})


def roblox_on():
    """Whether this chat's project is a Roblox project: RBXKIT_ROBLOX from the app; unset (outside the app), yes."""
    return os.environ.get("RBXKIT_ROBLOX", "1").strip() != "0"


def listed_tools():
    """The tools this chat gets: all of them for a Roblox project, else the general ones."""
    tools = TOOLS + _extra_tools()
    return tools if roblox_on() else [t for t in tools if t[0] not in ROBLOX_TOOLS]


PREFACE = """> How to read this guide from an MCP client: tool names such as `execute_luau`, `screen_capture` or
> `open_cloud_invoke` belong to the Roblox Studio MCP server. Where it says to run `rbx.py <command>`, you can
> call the matching tool instead: blender -> rbx_blender, tex -> rbx_texture, sheet -> rbx_check_images,
> icon -> rbx_icon, image -> rbx_image, video -> rbx_video, anim -> rbx_animation, package -> rbx_vfx_package. A file under
> `studio/` is fetched with rbx_studio_snippet. Another guide ("the roblox-vfx skill") is rbx_guide with
> that topic. Mentions of ToolSearch or skills are Claude Code details you can ignore.

"""

WEB_GUIDES = {"emil-design-eng", "motion-design", "redesign-skill", "reference-design-contract",
              "soft-skill", "minimalist-skill", "brutalist-skill"}
WEB_NOTE = ("> This guide was written for websites. For Roblox, take its judgement and translate its CSS with the "
            "`web-to-roblox` guide (rbx_guide topic web-to-roblox)." + chr(10) + chr(10))

# Guides are skills: each folder <name>/ holding SKILL.md under the app's skill folders (rbxskills.kit_roots) is the
# guide <name> (KIT_GUIDES below). These guides are files, not skills; like the app's own skills, no user or
# project skill takes their names.
GUIDE_FILES = {
    "ui-helpers": ("vault/Roblox/Skills/ui-design/helpers.lua", "Luau UI builder functions to paste into a builder"),
    "ui-audit": ("vault/Roblox/Skills/ui-design/audit.lua", "Luau UI defect check to run in Studio"),
    "vfx-basics": ("vault/Roblox/Skills/vfx/references/vfx-basics.md", "VFX craft notes: layers, timing, brightness, budgets"),
    "tester": ("agents/roblox-tester.md", "Instructions for a sub-agent that only runs playtests"),
    "web-to-roblox": ("vault/Roblox/Skills/ui-design/web-to-roblox.md", "How to apply the design guides below in Roblox (CSS to Roblox table)"),
}


def fill(text):
    """Replace the install-location placeholders in guides."""
    return text.replace("{{RBXKIT}}", SRC.replace("\\", "/")).replace("{{RBXKIT_WIN}}", SRC)


def run_rbx(args, stdin=None, timeout=600):
    p = subprocess.run(cli(args), input=stdin, capture_output=True, text=True, creationflags=no_window(),
                       encoding="utf-8", errors="replace", timeout=timeout)
    out = (p.stdout or "").strip()
    err = (p.stderr or "").strip()
    text = out + (("\n" + err) if err else "")
    return p.returncode == 0, text or "(no output)"


def images_in(text):
    """Image files named in a tool's output, to hand back as pictures."""
    found = []
    for m in re.finditer(r'"((?:[A-Za-z]:)?[^"\n]+?\.(?:png|jpg|jpeg))"', text):
        path = m.group(1).replace("\\\\", "\\")
        try:
            if path not in found and os.path.isfile(path) and os.path.getsize(path) <= MAX_IMAGE:
                found.append(path)
        except OSError:
            continue
    # prefer review images over raw outputs
    found.sort(key=lambda p: 0 if ("_check" in p or "_preview" in p or "shots" in p or "sheet_" in p) else 1)
    return found[:MAX_IMAGES]


_CAPTURED = None


def note_pictures(paths):
    """Tell the app which image files this result names. An AI kept open over ACP (Gemini) hands the app no tool
    results, so the app reads them here: one JSON line per result in the file it names (FRIDAE_TOOL_PICTURES).
    Never in the way of the result itself."""
    if _CAPTURED is not None:     # inside a job (see "long calls"): kept with the result, noted when it is given
        if paths:
            _CAPTURED.append(list(paths))
        return
    where = os.environ.get("FRIDAE_TOOL_PICTURES")
    if not where or not paths:
        return
    try:
        with open(where, "a", encoding="utf-8") as f:
            f.write(json.dumps({"images": list(paths)}) + "\n")
    except OSError:
        pass


def result(text, ok=True, with_images=True):
    content = [{"type": "text", "text": text}]
    if with_images and ok:
        imgs = images_in(text)
        note_pictures(imgs)
        for path in imgs:
            mime = "image/png" if path.lower().endswith(".png") else "image/jpeg"
            try:
                with open(path, "rb") as f:
                    data = f.read()
            except OSError:
                continue
            content.append({"type": "image", "data": base64.b64encode(data).decode("ascii"), "mimeType": mime})
    return {"content": content, "isError": not ok}


# ------------------------------------------------------------------- tools
def t_doctor(a):
    ok, text = run_rbx(["doctor"], timeout=120)
    return result(text, True, False)


# the label a guide's description is led by in the guide list, by where it comes from (its front matter's source)
GUIDE_GROUPS = {"https://github.com/EL4CTEO/roblox-skills": "Roblox: ", "LihFolk Vault V2": "LihFolk: "}
LIHFOLK_SOURCE = "LihFolk Vault V2"
LIHFOLK_GUIDES = set()  # the topics of LihFolk's guides (their source says so), filled with KIT_GUIDES
KIT_ORIGINS = ("app", "shipped")  # library origins of the skills the app ships (its guides)


def _kit_guides():
    """{topic: (path under KIT, description)}: the skills the app ships, each by its name (its folder's name), then
    GUIDE_FILES. Frozen at start and never shadowed: the roster and the guides shelf key on it."""
    import rbxskills
    out = {}
    for s in rbxskills.kit_skills():
        rel = os.path.relpath(s["dir"], KIT).replace("\\", "/")
        desc = s["description"]
        desc = (desc[:110] + "...") if len(desc) > 110 else desc
        out.setdefault(s["id"], (rel + "/SKILL.md", GUIDE_GROUPS.get(s.get("source") or "", "") + desc))
        if s.get("source") == LIHFOLK_SOURCE:
            LIHFOLK_GUIDES.add(s["id"])
    for name, entry in GUIDE_FILES.items():
        out.setdefault(name, entry)
    return out


KIT_GUIDES = _kit_guides()
GUIDES = KIT_GUIDES  # its older name


def _project():
    return os.environ.get("RBXKIT_PROJECT") or None


def _topic_file(topic):
    """The file behind a skill or guide name, resolved now: one of GUIDE_FILES, else the library's skill with that
    exact id (the project's, else the user's, else the app's: rbxskills.library); None when there is none."""
    if topic in GUIDE_FILES:
        return os.path.join(KIT, GUIDE_FILES[topic][0])
    s = _lib_entry(topic)
    return os.path.join(s["dir"], "SKILL.md") if s else None


def _lib_entry(topic):
    """The library entry with exactly this id (ignoring case), or None."""
    import rbxskills
    want = topic.casefold()
    return next((s for s in rbxskills.library(_project()) if s["id"].casefold() == want), None)


def _holder(path):
    """The library skill whose folder holds path (its SKILL.md or a reference file), or None."""
    import rbxskills
    real = os.path.normcase(os.path.realpath(path))
    for s in rbxskills.library(_project()):
        d = os.path.normcase(os.path.realpath(s["dir"]))
        if real.startswith(d + os.sep):
            return s
    return None


def _is_kit(topic):
    """True when the name resolves to the app's own copy (not a user or project skill of the same name)."""
    path = _topic_file(topic)
    return bool(path and topic in KIT_GUIDES and
                os.path.normcase(os.path.normpath(path)) ==
                os.path.normcase(os.path.normpath(os.path.join(KIT, KIT_GUIDES[topic][0]))))


def _canonical(topic):
    """One id per skill: the library id (a skill's folder name for the app's), found by its exact id first, then by
    an old name (GUIDE_ALIASES), then loosely as rbxskills.find matches; as given when nothing matches."""
    import rbxskills
    head, sep, rest = topic.partition("/")
    want = head.casefold()
    lib = rbxskills.library(_project())
    hit = head if head in GUIDE_FILES else next((s["id"] for s in lib if s["id"].casefold() == want), None)
    if hit is None and head in GUIDE_ALIASES:
        alias = GUIDE_ALIASES[head].casefold()
        hit = next((s["id"] for s in lib if s["id"].casefold() == alias), None)
    if hit is None:
        try:
            hit = rbxskills.find(head, _project())["id"]
        except LookupError:
            return topic
    return hit + sep + rest


def _guide_path(topic):
    """The file behind a guide topic or a reference topic like 'roblox-luau/type-system', or None."""
    path = _topic_file(topic)
    if path:
        return path
    if "/" not in topic:
        return None
    skill, ref = topic.split("/", 1)
    base = _topic_file(skill)
    if not base:
        return None
    folder = os.path.join(os.path.dirname(base), "references")
    ref = os.path.basename(ref)
    for cand in (ref, ref + ".md"):
        path = os.path.join(folder, cand)
        if rbxpaths.is_inside(path, folder) and os.path.isfile(path):
            return path
    return None


def _read_filled(path):
    """A guide or skill file with its install paths filled in: {{RBXKIT}}, a skill's ${CLAUDE_SKILL_DIR} (its
    folder) and, for an imported plugin skill, ${CLAUDE_PLUGIN_ROOT} (its plugin's folder, as rbxskills.load does)."""
    with open(path, encoding="utf-8") as f:
        text = fill(f.read())
    s = _holder(path)
    text = text.replace("${CLAUDE_SKILL_DIR}", (s["dir"] if s else os.path.dirname(path)).replace("\\", "/"))
    if s and s.get("plugin_root"):
        text = text.replace("${CLAUDE_PLUGIN_ROOT}", s["plugin_root"])
    return text


def _reference(topic):
    """A topic like 'roblox-luau/type-system' is a file in that guide's references folder."""
    if "/" not in topic:
        return None
    path = _guide_path(topic)
    if not path:
        return None
    return _read_filled(path)


def _guide_extras(topic):
    """What follows a guide's own text: where its reference files and other files are, and its credit. A skill that
    is not one of the app's (the user's, the project's) names its folder and files in its head instead
    (rbxskills.load_head)."""
    path = _topic_file(topic)
    if not path:
        return ""
    text = ""
    kit = _is_kit(topic)
    refs = os.path.join(os.path.dirname(path), "references")
    if topic != "vfx" and os.path.isdir(refs):
        files = sorted(f[:-3] for f in os.listdir(refs) if f.endswith(".md"))
        if files:
            what, how = ("guide", "rbx_guide topic") if kit else ("skill", "rbx_skill load, name")
            text += "\n\nReference files for this %s (load with %s `%s/<name>`): %s" % (what, how, topic, ", ".join(files))
    if topic == "vfx" and os.path.isdir(refs):
        text += "\n\nReference files present: " + ", ".join(sorted(f for f in os.listdir(refs) if f.endswith(".md")))
    if kit and topic in LIHFOLK_GUIDES:
        # its code (Luau modules, examples, Blender scripts, rubrics) is read straight from the folder
        folder = os.path.dirname(path)
        files = sorted(os.path.relpath(os.path.join(r, f), folder).replace("\\", "/")
                       for r, _, fs in os.walk(folder) for f in fs if os.path.join(r, f) != path)
        text += "\n\nThis guide's folder is %s" % folder.replace("\\", "/")
        if files:
            text += "; read its files from there: " + ", ".join(files)
        text += ("\n\n(From LihFolk Vault V2 by LihFolk, CC BY 4.0. Search the full vault with rbx_vault. Where a step "
                 "names a slash command or agent from the LihFolk plugin, do that step yourself.)")
    return text


def _one_guide(topic):
    path = _topic_file(topic)
    if not path or not os.path.exists(path):
        return None
    text = _read_filled(path)
    if text.startswith("---"):
        parts = text.split("---", 2)
        if len(parts) == 3:     # a front matter that never closes is part of the text
            text = parts[2].lstrip()  # drop the skill front matter
    if topic in WEB_GUIDES and _is_kit(topic):
        text = WEB_NOTE + text
    return text + _guide_extras(topic)


# Old names -> skill ids: the Claude Code skill names (the workflow guide's table uses them; install.py builds those
# skills under them). Tried only after a skill with the exact name is not found.
GUIDE_ALIASES = {"roblox-studio-workflow": "workflow", "roblox-playtest": "playtest", "roblox-ui-design": "ui-design",
                 "roblox-sim-ui": "sim-ui", "roblox-vfx": "vfx", "roblox-promo": "promo",
                 "industrial-brutalist-ui": "brutalist-skill", "minimalist-ui": "minimalist-skill",
                 "redesign-existing-projects": "redesign-skill", "high-end-visual-design": "soft-skill"}


def resolve_alias(topic):
    """A guide name as rbx_guide knows it, also for 'alias/reference' topics."""
    head, sep, rest = topic.partition("/")
    return GUIDE_ALIASES.get(head, head) + sep + rest


# Guides an agent always gets whole: they hold rules that must be followed, not looked up (see DEVELOPING.md,
# "How agents find knowledge"). Any guide under OUTLINE_OVER bytes is also always whole.
ALWAYS_WHOLE = ("workflow", "studio", "critic", "producer", "game-bible")
OUTLINE_OVER = 12 * 1024


# An outline always carries a guide's rules in full: sections whose heading reads like a rule, plus named ones.
RULES_HEADING = re.compile(r"\b(rules?|do not|don'?t|never|must|always|checklist)\b", re.I)
ALWAYS_SECTIONS = {  # rules-like sections the heading pattern misses
    "roblox-blender-modeling": ["Pipeline (do every step)", "Known traps"],
    "motion-design": ["Quality while composing"],
}
RULES_CAP = 8000     # bytes of rules sections an outline carries; past that they are listed by name
OPENING_CAP = 1500   # bytes of a guide's opening an outline carries


def _rules_sections(topic, p):
    """The sections an outline must show in full (outermost only: a rules section inside another is already there)."""
    named = [n.casefold() for n in ALWAYS_SECTIONS.get(topic, [])]
    out = []
    for s in p["sections"]:
        if not s["level"]:
            continue
        h = s["heading"].casefold()
        if RULES_HEADING.search(s["heading"]) or any(h.startswith(n) for n in named):
            if not any(o["start"] <= s["start"] < o["end"] for o in out):
                out.append(s)
    return out


def _guide_outline(topic, raw):
    """A guide's description, its opening (cut at OPENING_CAP), its rules sections in full and its section table."""
    import rbxvault
    p, lines = rbxvault.sections_listing(raw, "guides", topic)
    first = next((s["start"] for s in p["sections"] if s["level"]), None)
    if first is None:
        return None  # no headings to choose from: the guide comes whole
    opening = p["body"][:first].strip()
    if len(opening.encode("utf-8")) > OPENING_CAP:
        cut = opening.encode("utf-8")[:OPENING_CAP].decode("utf-8", "ignore")
        opening = cut[:cut.rfind("\n")].rstrip() if "\n" in cut else cut
        opening += "\n\n(Opening cut; read it whole with `section` \"opening\".)"
    head = ("> " + p["description"] + "\n\n") if p["description"] else ""
    if topic in WEB_GUIDES and _is_kit(topic):
        head = WEB_NOTE + head
    rules, listed, used = [], [], 0
    for s in _rules_sections(topic, p):
        text = p["body"][s["start"]:s["end"]].strip()
        n = len(text.encode("utf-8"))
        if used + n > RULES_CAP:
            listed.append(s["heading"])
            continue
        rules.append(text)
        used += n
    body = head + opening
    if rules or listed:
        body += "\n\n## Rules from this guide (always shown)\n\n" + "\n\n".join(rules)
        if listed:
            body += "\n\nRules sections you must read (rbx_guide `section`): " + " · ".join(listed)
    size = len(raw.encode("utf-8"))
    return (body + "\n\n## Sections of this guide\n\n" + "\n".join("- " + l for l in lines) +
            "\n\n(Outline of a %s guide: its opening, its rules and its sections. Read the sections the task needs: "
            "rbx_guide topic `%s` with `section` set to heading words, or search with rbx_vault (shelf guides). "
            "`whole: true` returns all of it.)" % (rbxvault.size_text(size), topic))


def _guide_section(topic, heading):
    """One section of one guide (or reference file)."""
    import rbxvault
    path = _guide_path(topic)
    if not path or not os.path.exists(path):
        return None
    raw = _read_filled(path)
    p, lines = rbxvault.sections_listing(raw, "guides", topic)
    s = rbxvault.find_section(p, heading)
    if s is None:
        raise KitError("No section like '%s' in the %s guide. Its sections:\n%s" % (heading, topic, "\n".join(lines)))
    body = p["body"][s["start"]:s["end"]].rstrip()
    if not s["level"] and p["description"]:
        body = "> " + p["description"] + "\n\n" + body.lstrip()
    sub = [(x["level"], x["heading"]) for x in p["sections"] if s["start"] < x["start"] < s["end"]]
    return "Section '%s' (%s)\n\n%s" % (s["heading"], rbxvault.size_text(len(body.encode("utf-8"))),
                                        rbxvault.cap_text(body, sub, topic, "guides"))


def guide_text(topic, whole=False, outline=False):
    """What rbx_guide returns for one topic: the whole guide, or its outline when asked for one or when it is large
    and not on ALWAYS_WHOLE."""
    text = _reference(topic) if "/" in topic else _one_guide(topic)
    if text is None or whole:
        return text
    if not outline and (topic in ALWAYS_WHOLE or len(text.encode("utf-8")) <= OUTLINE_OVER):
        return text
    path = _guide_path(topic)
    if not path.endswith(".md"):
        return text
    outline = _guide_outline(topic, _read_filled(path))
    return text if outline is None else outline + _guide_extras(topic)


GUIDE_CAP = 30000         # bytes one rbx_guide call returns at most to a helper agent (past the first guide)
GUIDE_CAP_CHAT = 120000   # and to an ordinary chat, which loads its guides in one call (routing.txt)


def _guide_cap():
    return GUIDE_CAP if (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip() else GUIDE_CAP_CHAT


def _category_hint():
    """What the note and skill tools say about categories: the ones there are now, read from the folders."""
    try:
        import rbxcategories
        cats = [c for c in rbxcategories.existing() if c not in (rbxcategories.OTHER, rbxcategories.FRIDAE)]
    except Exception:
        cats = []
    return ("Categories now: %s. Pick the one it belongs in; if none fits, name a new category in 1 to 4 plain words "
            "like those (a near-duplicate of one there is goes to that one; vague names like Other or Misc are "
            "refused)." % ", ".join(cats)) if cats else ""


_CATEGORY_HINT = _category_hint()


READ_SKILLS = set()  # the skills this chat loaded or read (this server runs for one chat): rbx_skill patch needs one


def _note_read(names, project):
    """Adds the skills named (as asked, and as the library knows them) to READ_SKILLS."""
    import rbxskills
    for n in names:
        n = str(n or "").strip().lstrip("/").split("/", 1)[0]
        if not n:
            continue
        READ_SKILLS.add(n.casefold())
        try:
            s = rbxskills.find(n, project)
        except (LookupError, OSError, ValueError, KitError):
            continue
        READ_SKILLS.update((s["id"].casefold(), s["name"].casefold()))


def t_skill(a):
    """Every skill in the library, the same for every AI: list, load (what rbx_guide did, for every skill), read,
    save and patch."""
    import rbxskills
    project = os.environ.get("RBXKIT_PROJECT") or None
    action = str(a.get("action") or ("load" if a.get("name") or a.get("names") else "list")).strip().lower()
    try:
        if action == "list":
            return result(rbxskills.listing(project), True, False)
        if action == "search":
            import rbxvault
            q = str(a.get("query") or "").strip()
            if not q:
                return result("search needs a query: the task in plain words.", False)
            kind = str(a.get("kind") or "").strip().lower()
            if kind not in ("", "game", "plain"):
                return result("kind must be game or plain.", False)
            return result(rbxvault.skills_answer(q, _search_k(a), kind), True, False)
        if action == "load":
            res = _load(a.get("name"), a.get("names"), a, "rbx_skill")
            if not res.get("isError"):
                _note_read([a.get("name")] + (a.get("names") if isinstance(a.get("names"), list) else []), project)
            return res
        if action == "read":
            name = _canonical(str(a.get("name") or "").strip())
            res = result(rbxskills.read_file(name, str(a.get("path") or ""), project), True, False)
            _note_read([name], project)
            return res
        if action == "patch":
            if (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip():
                return result("Only a chat the user is talking to changes skills; tell your Lead what you learned.", False)
            import rbxlearn
            skill = _canonical(str(a.get("skill") or a.get("name") or "").strip())
            if not skill:
                return result("Give 'skill' (its name as listed), 'old' (the exact text to change) and 'new'.", False)
            by, chat = rbxlearn.ai_by()
            out = rbxskills.patch_skill(skill, a.get("old"), a.get("new"), by, READ_SKILLS, project, chat=chat)
            if not out["ok"]:
                return result(out["why"], False)
            return result("Skill '%s' patched: %s.%s" % (skill, out["path"], rbxlearn.flagged_text(out.get("flag") or [])),
                          True, False)
        if action == "save":
            if (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip():
                return result("Only a chat the user is talking to saves skills; tell your Lead what you learned.", False)
            import rbxlearn
            with rbxlearn.watching([(rbxskills, "_write_text")]) as seen:
                out = rbxskills.save_skill(a.get("name"), a.get("description"), a.get("text"), a.get("category"),
                                           a.get("replace") is True or str(a.get("replace")).lower() == "true")
            said = "Skill '%s' saved in %s%s: %s." % (out["name"], out["category"], " (a new category)" if out["made"] else "",
                                                     out["path"])
            if out["why"]:
                said += " (%s It went where it fits best instead.)" % out["why"]
            return _recorded(result(said, True, False), seen)
    except (LookupError, OSError, ValueError, KitError) as e:
        return result(str(e), False)
    return result("Unknown action '%s': use list, search, load, read, save or patch." % action, False)


def _search_k(a):
    try:
        return max(1, min(int(a.get("k") or 5), 10))
    except (TypeError, ValueError):
        return 5


def t_guide(a):
    """One or several guides in a single call: rbx_skill load under its old name and arguments."""
    res = _load(a.get("topic"), a.get("topics"), a, "rbx_guide")
    if not res.get("isError"):
        names = [a.get("topic")] + (a.get("topics") if isinstance(a.get("topics"), list) else [])
        _note_read(names, _project())
    return res


def _load(name, names, a, tool):
    """One or several skills or guides (name, then names), whole, as an outline or one section (a's section,
    whole, outline), within the size cap."""
    wanted = [str(t).strip().lower() for t in (names if isinstance(names, list) else [])]
    if name:
        wanted.insert(0, str(name).strip().lower())
    wanted = list(dict.fromkeys(_canonical(t) for t in wanted if t))
    missing = (". Call rbx_guide with no arguments to list the topics." if tool == "rbx_guide" else
               ". Call rbx_skill with action 'list' (or 'search') to find one.")
    if not wanted:
        if tool == "rbx_skill":
            return result("Give 'name' (or several in 'names'): the skill to load" + missing, False)
        lines = ["Guide topics (call rbx_guide with one, or several in `topics`):"] + ["- %s: %s" % (k, v[1]) for k, v in KIT_GUIDES.items()]
        return result("\n".join(lines), True, False)
    section = str(a.get("section") or "").strip()
    if section:
        topic = wanted[0]
        try:
            text = _guide_section(topic, section)
        except KitError as e:
            return result(str(e), False)
        if text is None:
            return result("No such guide: %s%s" % (topic, missing), False)
        note = ("\n\n(`section` reads one guide; not loaded: %s.)" % ", ".join(wanted[1:])) if len(wanted) > 1 else ""
        part, kit = _framed(topic, text)
        return result((PREFACE if kit else "") + part + note, True, False)
    whole = a.get("whole") is True or str(a.get("whole")).lower() == "true"
    outline = a.get("outline") is True or str(a.get("outline")).lower() == "true"
    cap = _guide_cap()
    out, unknown, left, size, any_kit = [], [], [], len(PREFACE.encode("utf-8")), False
    for topic in wanted:
        # a rules guide bundled with others comes whole; only a call for that one guide alone gets its outline
        text = guide_text(topic, whole, outline and not (topic in ALWAYS_WHOLE and len(wanted) > 1))
        if text is None:
            unknown.append(topic)
            continue
        part, kit = _framed(topic, text)
        n = len(part.encode("utf-8")) + 2
        if out and (left or size + n > cap):
            left.append(topic)  # the first guide always comes whole; the rest only while the answer stays small
            continue
        out.append(part)
        size += n
        any_kit = any_kit or kit
    if not out:
        return result("No such guide: " + ", ".join(unknown) + missing, False)
    body = (PREFACE if any_kit else "") + "\n\n".join(out)
    if left:
        body += ("\n\n(Left out to keep this answer under %d KB: %s. Ask for them in another rbx_guide call, two topics "
                 "at a time.)" % (cap // 1000, ", ".join(left)))
    if unknown:
        body += "\n\n(No such guide: " + ", ".join(unknown) + ")"
    return result(body, True, False)


def _framed(topic, text):
    """(one loaded part, whether it is the app's): one of the app's own guides (or its reference file) under its GUIDE
    banner, which the Roblox PREFACE goes before; any other skill framed as rbxskills.load frames it, neutral."""
    import rbxskills
    head, _, sub = topic.partition("/")
    s = None if _is_kit(head) else _lib_entry(head)
    if s is None:
        return "=" * 20 + " GUIDE: " + topic + " " + "=" * 20 + "\n\n" + text, True
    lead = rbxskills.load_head(s) + ("\nThis part: its reference file `%s`" % sub if sub else "")
    return lead + "\n\n---\n\n" + text + rbxskills.LOAD_TAIL, False


def t_snippet(a):
    import rbxstudio
    if rbxstudio.studio_off():
        return result(rbxstudio.STUDIO_OFF, False)
    folder = os.path.join(KIT, "studio")
    names = sorted(f[:-4] for f in os.listdir(folder) if f.endswith(".lua"))
    name = (a.get("name") or "").replace(".lua", "")
    if name not in names:
        lines = []
        for n in names:  # each file's first comment line says what it is
            with open(os.path.join(folder, n + ".lua"), encoding="utf-8") as f:
                first = f.readline().strip()
            lines.append("- %s%s" % (n, ": " + first.lstrip("- ").rstrip(".") if first.startswith("--") else ""))
        return result("Studio snippets:\n" + "\n".join(lines) + "\nCall rbx_studio_snippet with one of these names.", True, False)
    src = rbxpaths.slurp(os.path.join(folder, name + ".lua"))
    return result(src, True, False)


def t_blender(a):
    code = a.get("code")
    if not code:
        return result("Give 'code': Python to run in Blender. `bpy` and the `rbx` helpers are available; set `result = {...}` to return values.", False)
    args = ["blender", "--script", "-"]
    if a.get("file"):
        args += ["--file=" + str(a["file"])]
    elif a.get("model"):
        if rbxpaths.plain_name(a["model"], "") != str(a["model"]):
            return result("'model' must be a plain model name, not a path.", False)
        args += ["--model=" + str(a["model"])]
    if rbxpaths.truthy(a.get("nosave")):
        args.append("--nosave")
    ok, text = run_rbx(args, stdin=code, timeout=int(a.get("timeout") or 600))
    return result(text, ok)


def t_texture(a):
    code = a.get("code")
    if not isinstance(code, str) or not code:
        return result("Give 'code': Python that calls rbx.draw_texture / rbx.draw_flipbook.", False)
    script = None
    try:
        with tempfile.NamedTemporaryFile("w", suffix=".py", delete=False, encoding="utf-8") as f:
            script = f.name
            f.write(code)
        args = ["tex", "--script", script]
        if a.get("folder"):
            args += ["--folder=" + str(a["folder"])]
        if rbxpaths.truthy(a.get("no_preview")):
            args.append("--nopreview")
        ok, text = run_rbx(args, timeout=600)
    finally:
        if script:
            try:
                os.remove(script)
            except OSError:
                pass
    return result(text, ok)


def t_check_images(a):
    paths = a.get("paths") or []
    if not paths:
        return result("Give 'paths': a list of PNG files to check.", False)
    ok, text = run_rbx(["sheet"] + (["--nopreview"] if rbxpaths.truthy(a.get("no_preview")) else []) + ["--"] + [str(p) for p in paths])
    return result(text, ok)


def t_icon(a):
    if not a.get("screenshot") or not a.get("name"):
        return result("Give 'screenshot' (the icon-booth capture file) and 'name'.", False)
    args = ["icon", "--name=" + str(a["name"])]
    if a.get("folder"):
        args += ["--folder=" + str(a["folder"])]
    if a.get("size"):
        args += ["--size=%d" % int(a["size"])]
    ok, text = run_rbx(args + ["--", str(a["screenshot"])])
    return result(text, ok)


def t_image(a):
    """An AI-generated image, or an existing one, saved in the game's project at an exact size (rbximage). The
    answer names the saved file and carries the picture, as the other picture tools' do."""
    import rbximage
    try:
        out = rbximage.run(a.get("action"), a)
    except KitError as e:
        return result(str(e), False)
    return result(json.dumps(out, indent=1, ensure_ascii=False))     # paths as they are, so the picture is found


def t_video(a):
    if not a.get("path"):
        return result("Give 'path' to a video file.", False)
    action = a.get("action") or "frames"
    args = ["video", action]
    for k in ("start", "end", "count"):
        if a.get(k) is not None and action == "frames":
            args += ["--%s=%s" % (k, a[k])]
    ok, text = run_rbx(args + ["--", str(a["path"])])
    return result(text, ok)


def t_animation(a):
    if not a.get("json"):
        return result("Give 'json': the file written by rbx.bake_animation.", False)
    ok, text = run_rbx(["anim", "--", str(a["json"])])
    return result(text, ok, False)


def t_gen(a):
    if not a.get("prompt"):
        return result("Give 'prompt': what the texture shows.", False)
    args = ["gen", "--kind=" + str(a.get("kind") or "surface")]
    for k in ("name", "folder", "reference", "model"):
        if a.get(k):
            args += ["--%s=%s" % (k, a[k])]
    if a.get("from_image"):
        args += ["--from-image=" + str(a["from_image"])]
    if a.get("size"):
        args += ["--size=%d" % int(a["size"])]
    if a.get("seamless") is not None:
        args += ["--seamless=" + ("yes" if rbxpaths.truthy(a["seamless"]) else "no")]
    ok, text = run_rbx(args + ["--", str(a["prompt"])], timeout=720)
    return result(text, ok)


def t_package(a):
    ok, text = run_rbx(["package"])
    return result(text, ok, False)


def t_lock(a):
    """A simple shared lock so several agents take turns with Studio's one playtest and camera. The file is made
    exclusively, so two agents asking at the same moment cannot both get it."""
    import time
    from rbxpaths import WORK
    me = os.environ.get("RBXKIT_AGENT_ID") or "pid-%d" % os.getppid()
    name = os.environ.get("RBXKIT_AGENT_NAME") or me
    path = os.path.join(WORK, "studio.lock")
    os.makedirs(WORK, exist_ok=True)

    def held_now():
        """Who holds it (None when no one, or the holder stopped without releasing and 15 minutes went by)."""
        try:
            with open(path, encoding="utf-8") as f:
                held = json.load(f)
        except (OSError, ValueError):
            return None
        if not isinstance(held, dict) or not isinstance(held.get("since"), (int, float)):
            return None
        return None if time.time() - held["since"] > 900 else held

    def may_go(p):
        """A lock that is expired, or that has not read for 5 seconds (not one just made and not yet written)."""
        try:
            with open(p, encoding="utf-8") as f:
                held = json.load(f)
        except (OSError, ValueError):
            try:
                return time.time() - os.stat(p).st_mtime > 5
            except OSError:
                return False
        return not isinstance(held, dict) or not isinstance(held.get("since"), (int, float)) or time.time() - held["since"] > 900

    def ours(p):
        try:
            with open(p, encoding="utf-8") as f:
                held = json.load(f)
        except (OSError, ValueError):
            return False
        return isinstance(held, dict) and held.get("owner") == me

    def turn(is_ours, rewrite=None):
        """Look at the lock and remove it (or rewrite it) only if it is still ours, taking turns with anyone breaking
        it (see rbxpaths.break_lock_if); tried again for a moment when someone else has the turn."""
        for _ in range(20):
            if not os.path.exists(path):
                return False
            if rbxpaths.break_lock_if(path, is_ours, rewrite):
                return True
            if not ours(path):
                return False
            time.sleep(0.05)
        return False

    action = (a.get("action") or "status").lower()
    held = held_now()
    if action == "acquire":
        for _ in range(3):
            if held and held.get("owner") != me:
                return result("BUSY: held by \"%s\" for %d seconds. Do work that does not need Studio's playtest or camera, then try again."
                              % (held.get("name"), time.time() - held["since"]), True, False)
            try:
                if held:        # ours already: written again to refresh the time, only while the file is still ours
                    if not turn(lambda p: ours(p), json.dumps({"owner": me, "name": name, "since": time.time()})):
                        held = held_now()
                        continue
                else:
                    if os.path.exists(path):
                        rbxpaths.break_lock_if(path, may_go)
                    fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
                    with os.fdopen(fd, "w", encoding="utf-8") as f:
                        json.dump({"owner": me, "name": name, "since": time.time()}, f)
                return result("ACQUIRED. Release it as soon as you finish.", True, False)
            except FileExistsError:     # another agent took it between our look and our write
                time.sleep(0.1)
                held = held_now()
        return result("BUSY: another agent is taking it. Try again in a moment.", True, False)
    if action == "release":
        if held and held.get("owner") == me:
            turn(ours)
            return result("RELEASED.", True, False)
        return result("You did not hold the lock.", True, False)
    return result("FREE." if not held else "Held by \"%s\" for %d seconds." % (held.get("name"), time.time() - held["since"]), True, False)


def _direct(run, *args):
    """Run a tool that lives in this process. Its own errors (KitError) are messages for the agent, shown as they are."""
    try:
        return result(run(*args), True, False)
    except KitError as e:
        return result(str(e), False)


PROJECT_ACTIONS = ("info", "export_scripts", "checkpoint", "changes", "restore_scripts")


def t_project(a):
    import rbxproject
    action = str(a.get("action") or "info").lower()
    if action not in PROJECT_ACTIONS:   # save_scripts, which writes into any folder, is for the app's own command line
        return result("Unknown action '%s'. Use %s." % (action[:40], ", ".join(PROJECT_ACTIONS)), False)
    return _direct(rbxproject.run, action, a)


def t_economy(a):
    import rbxeconomy
    if a.get("example"):
        return result("Example inputs for `config`, one per mode:\n" + json.dumps(rbxeconomy.EXAMPLES, indent=1)
                      + "\n\nAll the fields are described here:\n" + rbxeconomy.__doc__.split("PROGRESSION", 1)[1], True, False)
    cfg = a.get("config")
    if cfg is None and ("upgrades" in a or "items" in a):
        cfg = a  # the description was given directly instead of inside `config`
    if cfg is None:
        return result("Give 'config': one object describing the economy (income, upgrades, ...) or the drop table "
                      "(mode \"drops\", items). Call with example true to see both shapes.", False)
    return _direct(rbxeconomy.run, cfg)


def t_market(a):
    import rbxmarket
    return _direct(rbxmarket.run, a.get("action") or ("details" if a.get("universe_ids") else "search"), a)


def t_research(a):
    import rbxresearch
    return _direct(rbxresearch.run, a.get("action") or "snapshot", a)


def t_team(a):
    import rbxteam
    return _direct(rbxteam.run, a.get("action") or "status", a)


def t_board(a):
    import rbxboard
    return _direct(rbxboard.run, a.get("action") or "list", a)


def t_stage(a):
    import rbxstage
    action = a.get("action") or "status"
    if action != "lesson":
        return _direct(rbxstage.run, action, a)
    import rbxlearn
    import rbxnotes
    with rbxlearn.watching([(rbxnotes, "_atomic_write")]) as seen:
        res = _direct(rbxstage.run, action, a)
    return _recorded(res, seen)


LEDGER_VAULT_ACTIONS = ("note", "forget", "rule_edit")


def t_vault(a):
    import rbxvault
    action = a.get("action") or "search"
    if action == "profile":
        return _vault_profile(a)
    if action not in LEDGER_VAULT_ACTIONS:
        return _direct(rbxvault.run, action, a)
    import rbxlearn
    import rbxnotes
    # every note, house rule and forget is a line in the change history (rbxlearn), with the safety scan's flag
    with rbxlearn.watching([(rbxnotes, "_atomic_write")]) as seen:
        if action == "forget":
            gone = _forget_target(rbxnotes, a)
            if gone:
                seen[os.path.abspath(gone)] = rbxlearn._read(gone)
        res = _direct(rbxvault.run, action, a)
    return _recorded(res, seen)


def _vault_profile(a):
    """Updates Knowledge/About you.md via `rbxnotes.profile_ops`; `profile_ops` handles the ledger and safety scan."""
    import rbxlearn
    import rbxnotes
    if rbxnotes.is_helper():
        return result("Only a chat the user is talking to can edit About you; tell your Lead instead.", False)
    ops = a.get("ops")
    if not isinstance(ops, list) or not ops:
        return result("profile needs 'ops': a list of {op: 'add'|'replace'|'remove', old?, text?}.", False)
    by, chat = rbxlearn.ai_by()
    try:
        out = rbxnotes.profile_ops(ops, by=by, chat=chat)
    except (KitError, OSError, ValueError) as e:
        return result(str(e), False)
    if not out["ok"]:
        return result(out.get("why") or "Could not update About you.", False)
    msg = "About you updated (%d/%s characters)." % (out["used"], f"{out['cap']:,}")
    if out.get("flag"):
        msg += rbxlearn.flagged_text(out["flag"])
    return result(msg, True, False)


def _forget_target(rbxnotes, a):
    """The note `forget` would move to the trash (its exact title, as rbxnotes.forget finds it), or None."""
    try:
        project = rbxnotes.project_dir()
        want = " ".join(str(a.get("title") or "").split()).casefold()
        hit = [p for t, p in rbxnotes.note_files(rbxnotes.folder(rbxnotes.scope_arg(a, project), project)) if t.casefold() == want]
        return hit[0] if want and len(hit) == 1 else None
    except (KitError, OSError):
        return None


def _recorded(res, seen):
    """Records what a tool call changed (rbxlearn.record_watched, by ai:<this chat>) and, when the safety scan flagged
    it, says so in the reply. The save itself never fails for its history."""
    try:
        import rbxlearn
        by, chat = rbxlearn.ai_by()
        flags = rbxlearn.record_watched(seen, by, chat)
    except Exception:  # noqa: BLE001  (the history is a record of the save, never a reason for it to fail)
        return res
    if flags and not res.get("isError") and res.get("content"):
        res["content"][0]["text"] += rbxlearn.flagged_text(flags)
    return res


def t_codemap(a):
    """Ask the project's code map (rbxcodemap.py; the app keeps it up to date in FRIDAE_CODEMAP). A map not built yet is
    built first, from the code alone."""
    out = os.environ.get("FRIDAE_CODEMAP", "").strip()
    project = os.environ.get("RBXKIT_PROJECT", "").strip()
    if not out:
        return result("This chat has no project folder on this computer, so it has no code map: search the files instead.", False)
    what = a.get("action") or "query"
    text = (a.get("question") or a.get("name") or "").strip()
    if what != "report" and not text:
        return result("Give 'question' (query) or 'name' (explain, path, affected).", False)
    if not os.path.exists(os.path.join(out, "out", "graph.json")) and project and os.path.isdir(project):
        ok, said = run_rbx(["codemap", "build", "--project=" + project, "--out=" + out], timeout=300)
        if not ok:
            return result("The code map could not be built, so search the files instead: " + said[-400:], False)
    args = ["codemap", "ask", "--out=" + out, "--what=" + what, "--text=" + text]
    if what == "path":
        if not (a.get("to") or "").strip():
            return result("path needs 'to': the second thing to connect 'name' with.", False)
        args += ["--to=" + a["to"].strip()]
    if a.get("budget"):
        args += ["--budget=%d" % max(300, min(int(a["budget"]), 8000))]
    ok, said = run_rbx(args, timeout=120)
    return result(said, ok, False)


# ------------------------------------------------------------ promo tool
# A render can outlast the client's call timeout, so it runs in a thread and the call returns a job id once it
# would take longer than PROMO_SYNC_SECONDS. The child processes rbxpromo starts never read our stdin (the
# protocol channel) and never write our stdout.
PROMO_SYNC_SECONDS = 60
PROMO_JOB_WAIT_SECONDS = 45     # action 'job' waits this long for a running job before replying "running"
PROMO_JOB_READ_TTL = 300        # a finished job is forgotten this long after its result was read
PROMO_JOB_KEEP = 3600           # ... or this long after it finished if nobody read it
_JOBS = {}
_JOBS_LOCK = threading.Lock()


def _promo_wait(seconds):
    """How long a promo call waits for a render: as ever, or less where the AI cuts a call off sooner (see "long calls")."""
    budget = _budget()
    return seconds if budget is None else max(0.0, min(seconds, budget - BUDGET_SLACK))


def _promo_text(data):
    return json.dumps(data, indent=1, ensure_ascii=False)


def _promo_failure(e):
    from rbxpromo.tool import problems_text
    return result(problems_text(e), False)


def _promo_expected_errors():
    from rbxpromo.recipe import RecipeError
    return (KitError, RecipeError, ValueError, FileNotFoundError, RuntimeError)


def _forget_old_jobs():
    now = time.time()
    with _JOBS_LOCK:
        for jid, j in list(_JOBS.items()):
            if not j["finished"]:
                continue
            since, ttl = (j["read"], PROMO_JOB_READ_TTL) if j["read"] else (j["finished"], PROMO_JOB_KEEP)
            if now - since > ttl:
                del _JOBS[jid]


def _start_promo_job(fn, args):
    job = {"id": uuid.uuid4().hex, "progress": 0.0, "result": None, "error": None, "finished": None, "read": None}

    def work():
        try:
            job["result"] = fn(args, lambda x: job.__setitem__("progress", x))
        except _promo_expected_errors() as e:
            job["error"] = e
        except Exception as e:  # a bug inside a render is the job's error, not a crash of the server
            job["error"] = RuntimeError("%s: %s" % (type(e).__name__, e))
        job["finished"] = time.time()

    job["thread"] = threading.Thread(target=work, daemon=True)
    with _JOBS_LOCK:
        _JOBS[job["id"]] = job
    job["thread"].start()
    return job


def _job_reply(job):
    if job["finished"] is None:
        return result(_promo_text({"job": job["id"], "state": "running", "progress": round(job["progress"], 3),
                                   "next": "Still running. Call rbx_promo again with action 'job' and this id (each call waits up to %d s)." % _promo_wait(PROMO_JOB_WAIT_SECONDS)}), True, False)
    job["read"] = time.time()
    if job["error"] is not None:
        return _promo_failure(job["error"])
    return result(_promo_text(job["result"]))


def t_promo(a):
    from rbxpromo import engine, tool
    action = a.get("action")
    if not action:
        return result("Give 'action': " + ", ".join(list(tool.ACTIONS) + ["job"]) + ". Read the guide first: rbx_guide topic `promo`.", False)
    _forget_old_jobs()
    if action == "job":
        with _JOBS_LOCK:
            job = _JOBS.get(a.get("id") or "")
        if not job:
            return result("No promo job with id '%s'. A job is forgotten after its result was read, or an hour after it "
                          "finished, and when the app restarts. Start the render again." % a.get("id", ""), False)
        job["thread"].join(_promo_wait(PROMO_JOB_WAIT_SECONDS))      # well under the client's 600 s call timeout
        return _job_reply(job)
    if action == "install":
        return result("The app installs the promo engine: ask the user to open Setup and press Install on the Promo engine row.", False)
    fn = tool.ACTIONS.get(action)
    if fn is None:
        return result("Unknown action '%s'. Actions: %s, job." % (action, ", ".join(tool.ACTIONS)), False)
    if action in tool.NEEDS_ENGINE:
        st = engine.status()
        if not st["ready"]:
            return result("The promo engine is not installed. Install the promo engine in Setup (about %s MB; it continues if "
                          "interrupted). Missing parts: %s." % (st["download_mb"], ", ".join(st["missing"])), False)
    args = {k: a.get(k) for k in ("paths", "path", "recipe", "text", "voice", "out", "layout", "lang")}
    try:
        if action == "render":
            job = _start_promo_job(fn, args)
            job["thread"].join(_promo_wait(PROMO_SYNC_SECONDS))
            if job["finished"] is None:
                return result(_promo_text({"job": job["id"], "state": "running", "progress": round(job["progress"], 3),
                                           "next": "This render is still running. Call rbx_promo with action 'job' and this id "
                                                   "to see progress and, when done, the result."}), True, False)
            return _job_reply(job)
        data = fn(args, None)
        if action == "styles":      # one labelled sheet of all styles; the stills are in the list, not attached
            res = result(_promo_text(data), True, False)
            with open(data["sheet"], "rb") as f:
                res["content"].append({"type": "image", "data": base64.b64encode(f.read()).decode("ascii"),
                                       "mimeType": "image/jpeg"})
            note_pictures([data["sheet"]])
            return res
        return result(_promo_text(data))
    except _promo_expected_errors() as e:
        return _promo_failure(e)


# -------------------------------------------------------------- long calls
# Some AIs cut every call to a tool server off after a fixed time, whatever the server asks for (measured: Cursor
# after 60 seconds, Gemini's kept process after three minutes). For those the app sets RBXKIT_CALL_BUDGET in this
# server's entry: the seconds a call may take before it must answer. With no budget nothing in this section runs and
# every tool behaves as ever.
#
# With a budget, a tool runs as a job: a child process of this server (this same program, started with JOB_ENV set)
# that runs the one tool exactly as this server would have and hands its result back whole. A call that is not done
# when the budget runs out answers "not finished yet" with the job's name, and `rbx_job` picks the result up later.
# Calls are then answered each on a thread of its own, so a wait never holds another call up.
#
# Jobs run one at a time, in the order asked for, as calls did on the one thread (BESIDE lists the few that need not).
#
# A job child is the leader of a process group of its own. When a job ends, for any reason (by itself, by its own
# time limit, cancelled, its turn over, the server ending), what is left of that group is ended too, also what
# ignores SIGTERM: always before the leader is reaped, so the group's number cannot have become another's. A job
# lives JOB_LIFE at most. Jobs never outlive this server: it ends them when its input closes or it is told to end,
# and a small watcher process (REAPER_ENV) ends them should the server be killed outright. Jobs live in this
# process's memory only, and each chat has its own server: one chat cannot see, wait on or cancel another's.
BUDGET_SLACK = 2.0           # a call that waits on purpose (rbx_team wait, a promo render) stops this long before the budget
JOB_ENV = "RBXKIT_JOB_CHILD"
REAPER_ENV = "RBXKIT_JOB_REAPER"
KILL_GRACE = 0.3             # seconds between SIGTERM and SIGKILL for a job's process group
JOB_LIFE = 900.0             # the longest a job runs once started: the 15 minutes a process per message gives a call
LIFE_MARGIN = 20.0           # past a tool's own time limit, so the tool can say so itself first
# the seconds each tool's own code gives its work (run_rbx's limit); rbx_blender's is its `timeout` argument
OWN_LIMIT = {"rbx_doctor": 120, "rbx_texture": 600, "rbx_check_images": 600, "rbx_icon": 600, "rbx_video": 600,
             "rbx_animation": 600, "rbx_vfx_package": 600, "rbx_generate_texture": 720, "rbx_image": 600}
# answered by this process itself: instant, or tied to this process (the lock's owner, the promo renders it keeps)
INLINE = ("rbx_guide", "rbx_skill", "rbx_studio_snippet", "rbx_studio_lock", "rbx_board")
PROMO_INLINE = (None, "", "job", "render", "install")
# The tools that may run beside any other job, each with why. Everything else takes its turn: tools share files
# (two texture calls write one folder's _check.png; Blender, a package and an icon read and write one model's files;
# a checkpoint commits the project folder while another tool writes into it).
BESIDE = {
    "rbx_market": "reads Roblox's public web APIs and writes no file",
    "rbx_research": "reads the public charts and writes no file",
    "rbx_economy": "a calculation on its own arguments; writes no file",
    "rbx_doctor": "looks for installed programs; writes no file",
}
STILL = "NOT FINISHED YET"

_LONG = {}                   # job name -> _Job, in the order they were started
_LONG_LOCK = threading.RLock()
_LANE_TURN = threading.Condition(_LONG_LOCK)
_INLINE_LOCK = threading.Lock()
_NOTES_LOCK = threading.Lock()
_REAPER = None
_WATCHING = False
_GIVEN_UP = set()            # ids of calls the client cancelled: no answer is written, and no result is spent on them
_NO_ANSWER = object()


def _budget():
    """The seconds a call may take before it must answer (RBXKIT_CALL_BUDGET), or None: no limit, all as ever."""
    try:
        b = float(os.environ.get("RBXKIT_CALL_BUDGET") or 0)
    except ValueError:
        return None
    return b if b > 0 else None


def _job_life(tool, args):
    """The longest this job may run once started: the tool's own time limit where it has one (and a little more, so
    the tool reports it itself), otherwise JOB_LIFE; never more than JOB_LIFE."""
    own = OWN_LIMIT.get(tool)
    try:
        if tool == "rbx_blender":
            own = int(args.get("timeout") or 600)
        elif tool == "rbx_test_slow" and args.get("life"):
            return float(args["life"])
    except (TypeError, ValueError):
        own = 600
    return JOB_LIFE if own is None else max(1.0, min(own + LIFE_MARGIN, JOB_LIFE))


def _beside(tool, args):
    """Whether this call may run beside other jobs instead of taking its turn."""
    return tool in BESIDE or (tool == "rbx_test_slow" and bool(args.get("beside")))


class _Job:
    def __init__(self, tool, args):
        import secrets
        self.name = "job-" + secrets.token_hex(6)
        self.tool, self.args = tool, args
        self.queued = not _beside(tool, args)       # takes its turn behind the jobs before it
        self.life = _job_life(tool, args)
        self.began = time.monotonic()
        self.noted = time.time()                    # for the app's "turn ended" line, which carries its own time
        self.state = "queued" if self.queued else "running"
        self.proc = None
        self.started = None                         # when its process started (its life runs from here, not from the queue)
        self.closing = False                        # its output has ended: too late to call it expired
        self.result = None
        self.pictures = []
        self.cancelled = False                      # cancelled or dropped: it has no result
        self.expired = False                        # ended for running longer than its life
        self.gate = threading.Lock()                # held while its group is signalled, and while its leader is reaped
        self.done = threading.Event()


def _note_job(line):
    """One line for the app in the file it named (FRIDAE_TOOL_JOBS): which jobs were started and which were given
    back, so it can say when a turn ended with work thrown away. Never in the way of the work itself."""
    where = os.environ.get("FRIDAE_TOOL_JOBS")
    if not where:
        return
    try:
        with _NOTES_LOCK:
            os.makedirs(os.path.dirname(where), exist_ok=True)
            with open(where, "a", encoding="utf-8") as f:
                # the app rewrites this file under the same lock (Mac and Linux), so a line is never lost between its
                # read and its rewrite
                if os.name != "nt":
                    import fcntl
                    fcntl.flock(f.fileno(), fcntl.LOCK_EX)
                f.write(json.dumps(line) + "\n")
    except OSError:
        pass


def _read_turn_events(path, offset=0):
    """Read complete JSON turn-ended events from byte 0 (capped at 1 MB) under LOCK_SH; callers dedup with `seen`."""
    try:
        with open(path, "rb") as f:
            locked = False
            if fcntl is not None:
                try:
                    fcntl.flock(f.fileno(), fcntl.LOCK_SH)
                    locked = True
                except OSError:
                    pass
            try:
                size = os.fstat(f.fileno()).st_size
                if size == 0:
                    return [], 0
                f.seek(0)
                data = f.read(1 << 20)
            finally:
                if locked:
                    try:
                        fcntl.flock(f.fileno(), fcntl.LOCK_UN)
                    except OSError:
                        pass
    except OSError:
        return [], offset
    end = data.rfind(b"\n")
    if end < 0:
        return [], offset
    chunk = data[:end + 1]
    out = []
    for raw in chunk.splitlines():
        try:
            line = json.loads(raw.decode("utf-8"))
        except ValueError:
            continue
        if isinstance(line, dict) and line.get("turn") == "ended" and isinstance(line.get("at"), (int, float)):
            out.append(line["at"])
    return out, len(chunk)


def _turn_lines(path):
    """Compat wrapper returning all recorded turn-ended timestamps in `path`."""
    return _read_turn_events(path, 0)[0]


def _watch_turns(path):
    """The app's side of that file: a line {"turn": "ended", "at": t} means a turn is over, so every job noted up to
    then goes, with its result (answered with {"dropped": [names], "at": t}). Parks on `_LANE_TURN` with zero idle
    disk polling whenever `_LONG` has no in-flight jobs."""
    seen_vals, offset = _read_turn_events(path, 0)
    seen = set(seen_vals)
    while True:
        with _LANE_TURN:
            while not _LONG:
                _LANE_TURN.wait()
            _LANE_TURN.wait(timeout=0.2)
        evs, offset = _read_turn_events(path, offset)
        for at in evs:
            if at in seen:
                continue
            seen.add(at)
            with _LONG_LOCK:
                jobs = [j for j in _LONG.values() if j.noted <= at]
            _note_job({"dropped": _end_jobs(jobs), "at": at})


def _reaper_tell(sign, pid):
    """Tell the watcher process which process groups are jobs ('+') and which are gone ('-')."""
    global _REAPER
    if os.name != "posix":
        return
    with _LONG_LOCK:
        for _ in range(2):      # a watcher that has died is started again, once, and told
            try:
                if _REAPER is None:
                    env = dict(os.environ)
                    env[REAPER_ENV] = "1"
                    # in this server's own process group (no new one: the app counts groups a turn leaves behind)
                    _REAPER = subprocess.Popen(mcp_command(), stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, env=env)
                _REAPER.stdin.write(("%s%d\n" % (sign, pid)).encode("ascii"))
                _REAPER.stdin.flush()
                return
            except OSError:     # BrokenPipeError too
                dead, _REAPER = _REAPER, None
                if dead is not None:
                    try:
                        dead.kill()
                        dead.wait(timeout=5)
                    except (OSError, subprocess.SubprocessError):
                        pass


def _reaper_main():
    """The watcher: reads job process groups from the server; when the server is gone, however it went, kills them."""
    import signal
    for s in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(s, signal.SIG_IGN)
    groups = set()
    for raw in sys.stdin.buffer:
        line = raw.decode("ascii", "replace").strip()
        if line[:1] == "+" and line[1:].isdigit():
            groups.add(int(line[1:]))
        elif line[:1] == "-" and line[1:].isdigit():
            groups.discard(int(line[1:]))
    for g in groups:
        try:
            os.killpg(g, signal.SIGKILL)
        except OSError:
            pass


def _signal_group(proc, sig):
    import signal
    try:
        if os.name == "posix":
            os.killpg(proc.pid, getattr(signal, sig))
        elif sig == "SIGKILL":
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True, creationflags=no_window())
    except OSError:
        pass


def _group_has_others(proc):
    """Whether the job's process group still has a running member besides its leader (Unix; `ps`)."""
    if os.name != "posix":
        return False
    try:
        out = subprocess.run(["ps", "-A", "-o", "pid=,pgid=,stat="], capture_output=True, text=True, timeout=10).stdout
    except (OSError, subprocess.SubprocessError):
        return True     # cannot tell: treat it as having some
    for line in out.splitlines():
        f = line.split()
        if len(f) >= 3 and f[1] == str(proc.pid) and f[0] != str(proc.pid) and not f[2].startswith("Z"):
            return True
    return False


def _end_group_locked(job):
    p = job.proc
    if p is None or p.returncode is not None:
        return
    _signal_group(p, "SIGTERM")
    time.sleep(KILL_GRACE)
    _signal_group(p, "SIGKILL")


def _end_group(job):
    """End the job's whole process group: SIGTERM, then SIGKILL a moment later. Only while the leader is unreaped
    (`returncode` is None under the gate: only `_run_job` reaps, and under the same gate), so the group's number is
    still this job's."""
    with job.gate:
        _end_group_locked(job)


def _end_jobs(jobs):
    """End these jobs with everything they started; they have no result. Returns their names."""
    with _LONG_LOCK:
        for j in jobs:
            j.cancelled = True
            _LONG.pop(j.name, None)
        _LANE_TURN.notify_all()
    for j in jobs:
        _end_group(j)
    return [j.name for j in jobs]


def _drop_all():
    """Every job goes, running or finished and not yet given back. Returns their names."""
    with _LONG_LOCK:
        jobs = list(_LONG.values())
    return _end_jobs(jobs)


def _lane_ahead(job):
    """The job a queued one waits behind (call with the lock held)."""
    before = None
    for j in _LONG.values():
        if j is job:
            return before
        if j.queued and not j.done.is_set():
            before = j
    return before


def _expire(job):
    """The job has run longer than its life: it is ended with all it started, and that is its result."""
    with job.gate:
        if job.done.is_set() or job.cancelled or job.closing:
            return
        job.expired = True
        _end_group_locked(job)


def _run_job(job):
    timer = None
    try:
        with _LONG_LOCK:
            while job.queued and not job.cancelled and _lane_ahead(job) is not None:
                _LANE_TURN.wait()
            if job.cancelled:
                return
            env = {k: v for k, v in os.environ.items() if k not in ("RBXKIT_CALL_BUDGET", "FRIDAE_TOOL_PICTURES", "FRIDAE_TOOL_JOBS")}
            env[JOB_ENV] = "1"
            own = {"start_new_session": True} if os.name == "posix" else {"creationflags": no_window() | 0x00000200}
            job.proc = p = subprocess.Popen(mcp_command(), stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env, **own)
            job.state = "running"
            job.started = time.monotonic()
        _reaper_tell("+", p.pid)
        timer = threading.Timer(job.life, _expire, (job,))
        timer.daemon = True
        timer.start()
        try:
            p.stdin.write(json.dumps({"name": job.tool, "arguments": job.args}).encode("utf-8"))
            p.stdin.close()
        except OSError:
            pass
        out = p.stdout.read()       # to its end: the child has written its result and gone, or was ended
        timer.cancel()
        with job.gate:
            job.closing = not job.expired
            # whatever the job started and left running goes with it, before the leader is reaped
            if job.cancelled or job.expired or _group_has_others(p):
                _signal_group(p, "SIGTERM")
                if _group_has_others(p):
                    time.sleep(KILL_GRACE)
                _signal_group(p, "SIGKILL")
            p.wait()
            expired = job.expired
        _reaper_tell("-", p.pid)
        if expired:
            job.result = result("%s was ended: it ran for %d seconds, longer than a job may (%d seconds for this one). "
                                "Everything it started was ended with it and it has no result. Do not wait for it again; "
                                "if the work is still needed, start it again in smaller parts, or tell the user it "
                                "could not be finished." % (job.tool, time.monotonic() - job.started, job.life), False)
            return
        try:
            got = json.loads(out.decode("utf-8"))
            job.result, job.pictures = got["result"], got.get("pictures") or []
        except (ValueError, KeyError, TypeError):
            job.result = result("%s ended without a result (exit code %s)." % (job.tool, p.returncode), False)
    except Exception as e:  # the job could not be run at all: that is its result
        job.result = result("%s: %s" % (type(e).__name__, e), False)
        p = job.proc
        if p is not None:       # what it started does not go on without anyone to take its result
            try:
                with job.gate:
                    _end_group_locked(job)
                    if p.returncode is None:
                        p.wait(timeout=10)
            except (OSError, subprocess.SubprocessError):
                pass
            _reaper_tell("-", p.pid)
    finally:
        if timer is not None:
            timer.cancel()
        p = job.proc
        if p is not None and p.stdout is not None:
            try:
                p.stdout.close()
            except OSError:
                pass
        with _LONG_LOCK:
            job.state = "finished"
            job.done.set()
            _LANE_TURN.notify_all()


def _start_job(tool, args):
    global _WATCHING
    job = _Job(tool, args)
    with _LONG_LOCK:
        notes = os.environ.get("FRIDAE_TOOL_JOBS")
        if notes and not _WATCHING:
            _WATCHING = True
            threading.Thread(target=_watch_turns, args=(notes,), daemon=True).start()
        _LONG[job.name] = job
        _LANE_TURN.notify_all()
    _note_job({"job": job.name, "tool": job.tool, "at": "started"})
    threading.Thread(target=_run_job, args=(job,), daemon=True).start()
    return job


def _still_going(job):
    """What a call answers when the job is not done in time. Worded so that no model takes it for the tool's result or
    for a failure (checked with real turns on Cursor and Gemini: see DEVELOPING.md, "Long tool calls")."""
    with _LONG_LOCK:
        ahead = _lane_ahead(job) if job.state == "queued" else None
    if ahead is not None:
        what = ('%s, as job "%s", has not started. It is queued behind %s (%s), because the rbx tools that make or '
                'change files run one at a time, and it starts by itself when that ends.' % (job.tool, job.name, ahead.name, ahead.tool))
    else:
        what = ('%s is still working as job "%s" (%d seconds so far) and nothing has failed.'
                % (job.tool, job.name, time.monotonic() - job.began))
    return result('%s. This is not the tool\'s result: %s\n'
                  'The result comes from one call only: rbx_job with action "wait" and job "%s". Call it now, and call it '
                  'again every time it answers %s. Until it returns the result, do not report this work as done or as '
                  'failed, and do not start it again.' % (STILL, what, job.name, STILL), True, False)


def _wait_job(job, deadline, call=None):
    """The job's result if it comes before `deadline`, given once and exactly as the tool returned it; else 'not
    finished yet'. A call the client has given up on (`call`, its request id) takes nothing: the result stays for
    the next wait."""
    while not job.done.wait(min(0.25, max(0.0, deadline - time.monotonic()))):
        if call is not None and call in _GIVEN_UP:
            return _NO_ANSWER
        if time.monotonic() >= deadline:
            return _still_going(job)
    if call is not None and call in _GIVEN_UP:
        return _NO_ANSWER
    with _LONG_LOCK:
        if _LONG.pop(job.name, None) is None:
            return _no_job(job.name)        # another call took it, or it was cancelled meanwhile
    for paths in job.pictures:              # noted for the app now, with the call that hands them over
        note_pictures(paths)
    _note_job({"job": job.name, "at": "collected"})
    return job.result


def _no_job(name):
    with _LONG_LOCK:
        mine = ", ".join(_LONG) or "none"
    return result('No job "%s" in this chat: do not wait for it again. A job\'s result is given once, and jobs end when '
                  'the turn they were started in ends; start the work again if it is still needed. This chat\'s jobs '
                  'now: %s.' % (name, mine), False)


def t_job(a, deadline, call=None):
    action = (a.get("action") or "wait").lower()
    name = str(a.get("job") or a.get("id") or "").strip()
    with _LONG_LOCK:
        jobs = list(_LONG.values())
        job = _LONG.get(name)
        if job is None and not name and len(jobs) == 1 and action in ("wait", "cancel"):
            job = jobs[0]
        if action == "list":
            if not jobs:
                return result("No jobs are running in this chat.", True, False)
            lines = []
            for j in jobs:
                ahead = _lane_ahead(j) if j.state == "queued" else None
                state = ("queued behind %s" % ahead.name if ahead is not None else
                         'finished: collect its result with action "wait"' if j.done.is_set() else
                         "working, %d seconds so far" % (time.monotonic() - j.began))
                lines.append("%s  %s  %s" % (j.name, j.tool, state))
            return result("\n".join(lines), True, False)
    if action not in ("wait", "cancel"):
        return result("Give 'action': wait, list or cancel.", False)
    if job is None:
        return _no_job(name) if name else result("Give 'job': the job name from the %s answer. This chat's jobs now: %s."
                                                 % (STILL, ", ".join(j.name for j in jobs) or "none"), False)
    if action == "cancel":
        _end_jobs([job])
        _note_job({"job": job.name, "at": "collected"})
        return result("Cancelled %s (%s). Everything it started was ended; it has no result." % (job.name, job.tool), True, False)
    return _wait_job(job, deadline, call)


def _run_tool(fn, args):
    """One tool, with its failures reported as tool errors, not protocol errors."""
    try:
        return fn(args)
    except subprocess.TimeoutExpired:
        return result("The command timed out.", False)
    except Exception as e:  # report tool failures as tool errors, not protocol errors
        return result("%s: %s" % (type(e).__name__, e), False)


def _team_in_time(fn, args, deadline):
    """rbx_team under a budget. Its `wait` is already a wait: it returns inside the budget saying who is still
    working and to wait again; no job."""
    if (args.get("action") or "").lower() in ("wait", "wait_board"):
        left = int(deadline - time.monotonic() - BUDGET_SLACK)
        args = dict(args, timeout=max(1, min(int(args.get("timeout") or 600), left)))
    return fn(args)


def _budgeted(name, fn, args, deadline, call=None, placed=None):
    """A call under a budget: answered by `deadline`, with the tool's result or with 'not finished yet'. `placed` is
    set once the call has its place in the order of jobs (or needs none), so calls sent together queue as sent."""
    as_job = not (name == "rbx_job" or name in INLINE or name == "rbx_team" or (name == "rbx_promo" and args.get("action") in PROMO_INLINE))
    if placed is not None and not as_job:
        placed.set()
    if name == "rbx_job":
        return _run_tool(lambda a: t_job(a, deadline, call), args)
    if name in INLINE:
        with _INLINE_LOCK:
            return _run_tool(fn, args)
    if name == "rbx_team":
        return _run_tool(lambda a: _team_in_time(fn, a, deadline), args)
    if name == "rbx_promo" and args.get("action") in PROMO_INLINE:
        return _run_tool(fn, args)      # its renders are this process's own and already answer in time (_promo_wait)
    job = _start_job(name, args)
    if placed is not None:
        placed.set()
    return _wait_job(job, deadline, call)


def _job_main():
    """A job child: one tool, run as the server runs it, its result written whole to the server."""
    global _CAPTURED
    os.environ.pop(JOB_ENV, None)       # nothing the tool starts is a job child
    out = os.fdopen(os.dup(1), "wb")
    sys.stdout.flush()
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    req = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    _CAPTURED = []
    res = _run_tool(_handler(req["name"]), req.get("arguments") or {})
    out.write(json.dumps({"result": res, "pictures": _CAPTURED}).encode("utf-8"))
    out.flush()


def _tiny_png(rgb, size=16):
    import struct, zlib
    rows = b"".join(b"\x00" + bytes(rgb) * size for _ in range(size))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def t_test_slow(a):
    """A stand-in for a slow tool, offered only under RBXKIT_TEST_TOOLS=1 (tests and live trials; never to users):
    it works for `seconds`, then returns a line with a word in it and one small picture."""
    import hashlib
    from rbxpaths import WORK
    word = re.sub(r"[^a-z0-9]", "", str(a.get("word") or "done").lower()) or "done"
    seconds = float(a.get("seconds") or 0)

    def log(what):
        if a.get("log"):
            with open(a["log"], "a", encoding="utf-8") as f:
                f.write("%s:%s\n" % (what, word))
    log("start")
    if a.get("child_pidfile"):      # something the job starts that will not go when asked (a shell: also in a packaged build)
        if os.name == "nt":  # no /bin/sh; a child that ends by itself, so a test run never leaves one behind
            cmd = [sys.executable, "-c", "import time; time.sleep(300)"]
        else:
            cmd = ["/bin/sh", "-c", 'trap "" TERM; while :; do sleep 600; done']
        p = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                             creationflags=no_window())
        with open(a["child_pidfile"] + ".tmp", "w") as f:
            f.write(str(p.pid))
        rbxpaths.replace(a["child_pidfile"] + ".tmp", a["child_pidfile"])
    time.sleep(seconds)
    log("end")
    if a.get("fail"):
        return result("The stand-in tool failed on purpose (%s)." % word, False)
    folder = os.path.join(WORK, "test-tool")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, word + "_check.png")
    with open(path, "wb") as f:
        f.write(_tiny_png(hashlib.sha256(word.encode()).digest()[:3]))
    return result('The stand-in tool worked for %g seconds and finished. Its result word is %s. It made "%s"'
                  % (seconds, word.upper(), path.replace("\\", "/")))


JOB_TOOL = ("rbx_job", "Pick up work that one of the rbx tools is still doing. A tool that needs longer than one call may take "
            "answers NOT FINISHED YET with a job name instead of its result. Action 'wait' (job) then returns that tool's "
            "real result, text and pictures, or NOT FINISHED YET again: call it again until the result comes. 'list' shows "
            "this chat's jobs; 'cancel' (job) ends one and everything it started. A result is given once, and jobs end "
            "when the turn ends.",
            {"type": "object", "properties": {"action": {"type": "string", "enum": ["wait", "list", "cancel"]},
                                              "job": {"type": "string", "description": "wait, cancel: the job name from the NOT FINISHED YET answer"}},
             "required": ["action"]}, None)
TEST_TOOL = ("rbx_test_slow", "A stand-in for a slow tool, present in test runs only: it works for `seconds`, then returns one "
             "line with a result word in it and one small picture.",
             {"type": "object", "properties": {"seconds": {"type": "number"}, "word": {"type": "string"}}, "required": ["seconds"]},
             t_test_slow)


def _extra_tools():
    """Tools beyond the fixed list: rbx_job where calls have a budget, the stand-in in test runs."""
    extra = [JOB_TOOL] if _budget() is not None else []
    if os.environ.get("RBXKIT_TEST_TOOLS") == "1":
        extra.append(TEST_TOOL)
    return extra


# Tools whose arguments are not all listed in their schema: rbx_economy also takes the economy itself as its arguments
# (its numbers write no file).
LOOSE_ARGUMENTS = frozenset({"rbx_economy"})


def clean_arguments(name, args):
    """The arguments of a call, as a dict, with only those the tool lists in its schema. What an AI adds beyond them
    (an `out`, a `project`, a hidden action) is dropped: those are for the command line, and they could write files
    or read folders the tool was never meant to touch. The stand-in and job tools of tests and budgets are left as sent."""
    if args is None:
        return {}
    if not isinstance(args, dict):
        raise ValueError("the arguments of a tool call must be an object")
    entry = next((t for t in TOOLS if t[0] == name), None)
    if entry is None or name in LOOSE_ARGUMENTS:
        return args
    listed = entry[2].get("properties") or {}
    return {k: v for k, v in args.items() if k in listed}


def _handler(name):
    fn = HANDLERS.get(name)
    if fn is None:
        fn = next((f or t_job for n, _, _, f in _extra_tools() if n == name), None)
    return fn


def schema(props, required=()):
    return {"type": "object", "properties": props, "required": list(required)}


S = {"type": "string"}
TOOLS = [
    ("rbx_codemap", "A map of this project's code, built from the code alone and kept up to date after every turn: files, "
     "functions and what calls or uses what (in a Roblox game also which script require()s which module, and which "
     "scripts fire and answer each RemoteEvent and RemoteFunction, listed as '<name> (remote)'). Ask it BEFORE grep or "
     "opening files: it names the files and line numbers to read. 'query' (question: plain words, e.g. 'where is the "
     "throw power worked out') returns the matching functions and files with their neighbours; 'explain' (name: a "
     "file, function or remote) shows one thing and everything connected to it; 'path' (name, to) the chain linking "
     "two things; 'affected' (name) what may break if it changes; 'report' the map's overview (main parts, most "
     "connected files). Each result gives src= (file) and loc= (line) to open. A truncated answer says how to narrow it.",
     schema({"action": {"type": "string", "enum": ["query", "explain", "path", "affected", "report"]},
             "question": {"type": "string", "description": "query: what you are looking for, in plain words"},
             "name": {"type": "string", "description": "explain/path/affected: a file (ThrowMath.luau), function (powerFactor) or remote (Throw)"},
             "to": {"type": "string", "description": "path: the second thing"},
             "budget": {"type": "integer", "description": "query: about how many tokens the answer may use (default 1500)"}},
            ["action"]),
     t_codemap),
    ("rbx_guide", "Read rbxkit guides that must be read in full (always 'workflow'), or one section of a guide. A guide over 12 KB "
     "comes as its opening plus a list of its sections with sizes (except workflow, studio, critic, producer, game-bible, "
     "which always come whole): then ask for the sections the task needs with `section`. For anything else, look it up "
     "with rbx_vault (shelf guides) and read only the sections that apply. One answer holds about 30 KB at most for a "
     "helper agent (120 KB for a chat): topics left out are named. With no arguments, lists the topics. Guides are skills: "
     "this is rbx_skill action 'load' under its old name.",
     schema({"topics": {"type": "array", "items": {"type": "string"},
                        "description": "Guide names: workflow, playtest, ui-design, ui-helpers, ui-audit, sim-ui, vfx, vfx-basics, tester, web-to-roblox, "
                                       "emil-design-eng, motion-design, redesign-skill, reference-design-contract, "
                                       "soft-skill, minimalist-skill, brutalist-skill, and the Roblox subject "
                                       "guides (roblox-luau, roblox-architecture, roblox-security, roblox-networking, roblox-data-stores, roblox-ui, "
                                       "roblox-world-building, ...). Call with no arguments for the full list"},
             "topic": {"type": "string", "description": "A single guide name (same as one entry in topics)"},
             "section": {"type": "string", "description": "Heading words: return only that section of the guide in `topic` "
                                                          "(or the first of `topics`)"},
             "whole": {"type": "boolean", "description": "true returns large guides in full instead of their outline"},
             "outline": {"type": "boolean", "description": "true returns each guide's outline (opening, rules sections in "
                                                          "full, section table) whatever its size"}}), t_guide),
    ("rbx_skill", "The user's skills: packaged instructions for particular kinds of work (UI/UX design, debugging, "
     "test-driven development, planning, documents, Roblox systems and more), the same for every AI. Your standing "
     "instructions list them under Skills; Fridae's guides (workflow, ui-design, roblox-luau, ...) are skills too. When "
     "one fits the task, load it before you start and follow it. 'load' (name, or several in names) returns its "
     "instructions and its files; a skill over 12 KB comes as its opening, its rules and a list of its sections (except "
     "workflow, studio, critic, producer, game-bible): then ask for a section with `section`. 'name/ref' loads its "
     "references/ref.md. One answer holds about 30 KB at most for a helper agent (120 KB for a chat): skills left out "
     "are named. 'read' (name, path) returns one of its files; 'list' names every skill; 'search' (query: the task in plain words; kind: game or plain, to leave out skills for the other) finds the ones that fit it. "
     "'save' (name, description, text, category; replace) writes a new skill of the user's when you learned a "
     "procedure worth following again: the instructions in text, filed in its category's Skills folder. 'patch' (skill, "
     "old, new) fixes a skill you loaded or read in this chat in place: old must occur exactly once in its text. "
     + _CATEGORY_HINT,
     schema({"action": {"type": "string", "enum": ["list", "search", "load", "read", "save", "patch"]},
             "skill": {"type": "string", "description": "patch: the skill's name as listed (load or read it first)"},
             "old": {"type": "string", "description": "patch: the exact text in the skill to change, occurring once"},
             "new": {"type": "string", "description": "patch: the text to put in its place"},
             "description": {"type": "string", "description": "save: what the skill is for and when to use it, one or two sentences"},
             "text": {"type": "string", "description": "save: the skill's instructions (Markdown)"},
             "category": {"type": "string", "description": "save: the category it belongs in (see the tool's description); a new one in 1 to 4 plain words when none fits"},
             "replace": {"type": "boolean", "description": "save: true rewrites the user's own skill of that name"},
             "name": {"type": "string", "description": "load, read: the skill's name as listed, such as ui-ux-pro-max, workflow or superpowers:systematic-debugging; load also takes 'skill/reference'"},
             "names": {"type": "array", "items": {"type": "string"}, "description": "load: several skills in one call"},
             "query": {"type": "string", "description": "search: the task or problem in plain words"},
             "kind": {"type": "string", "enum": ["game", "plain"], "description": "search: this project's kind; skills that apply only to the other kind are left out"},
             "k": {"type": "integer", "description": "search: results (default 5, at most 10)"},
             "section": {"type": "string", "description": "load: heading words; return only that section of the skill in `name` (or the first of `names`)"},
             "whole": {"type": "boolean", "description": "load: true returns large skills in full instead of their outline"},
             "outline": {"type": "boolean", "description": "load: true returns each skill's outline whatever its size"},
             "path": {"type": "string", "description": "read: a file inside the skill's folder, as 'load' lists it, such as references/quick-reference.md"}},
            ["action"]), t_skill),
    ("rbx_vault", "One lookup for Roblox knowledge (the Roblox guides of the Fridae vault, which the user downloads in Setup: 1,300+ notes dated October 2026), Fridae's own guides, "
     "the Studio team's expert notes and this game's own notes (PROJECT.md with its decision log, lessons). Search first, then "
     "read ONE section. 'search' (query: the task or bug in plain words; shelf: all, vault, guides, team or game; k: results, "
     "default 5) returns ranked sections labelled by shelf and by kind, source (or 'this game') and month, each with a "
     "snippet, its size and the exact arguments to read it; up to two may be notes the first results link to, marked "
     "'linked from'; vault results add matching symptom lines. Optional filters: game ('this' or 'general'), kind, "
     "source, since (a date). When the knowledge index is on, search finds sections by meaning as "
     "well as by words. 'read' (title, heading words, optional shelf) returns one section in "
     "full (about 12 KB at most). 'sections' (title) lists a file's headings with sizes, 'list' (folder) browses the vault, "
     "'api' (names, e.g. 'BadgeService.AwardBadge') says whether an API is current or deprecated. Use the vault for limits, "
     "quotas, prices, policy and anything changed in 2025-2026. Trust labels: 'Roblox docs' and 'Measured' beat 'Rule of "
     "thumb'. Cite note titles you used. The user's own notes: shelf 'yours' (how they like things, every game) and "
     "'game' (this game) hold what the user taught agents; search them before design or build work. 'note' (text, at "
     "most 1,500 characters; optional title; scope game or all; rule: true for a standing preference, one short "
     "sentence added to the House rules every agent gets) saves one; 'notes' lists them, 'forget' (title, scope) moves "
     "one to the trash, 'rule_edit' (scope, old: words of a rule, text: new wording or empty to remove) changes a rule. "
     "A note that makes older ones out of date names them in 'supersedes': they are kept, marked, ranked below it "
     "and shown as '(replaced by ...)'. 'note' refuses a near-duplicate (it shows the existing note) unless force is "
     "true, and lists notes the new one may contradict for you to resolve. 'upkeep' writes a report of duplicates, "
     "contradictions, stale and broken links in the notes folder. 'profile' (ops: [{op: add|replace|remove, old?, text?}]) "
     "updates About you (1,500 chars max, 200 per line; batch-checked). A note for every game ('all') is filed in a category "
     "of the user's Knowledge folder: give 'category'. " + _CATEGORY_HINT + " A note for this game only (scope game) of a "
     "Roblox project is kept in that game's own folder and seen only in its chats.",
     schema({"action": {"type": "string", "enum": ["search", "read", "sections", "list", "api", "note", "notes",
                                                   "forget", "rule_edit", "profile", "upkeep"]},
             "ops": {"type": "array", "description": "profile: batch of changes [{op: 'add'|'replace'|'remove', old?, text?}]",
                     "items": {"type": "object", "properties": {
                         "op": {"type": "string", "enum": ["add", "replace", "remove"]},
                         "old": {"type": "string"},
                         "text": {"type": "string"}}, "required": ["op"]}},
             "query": {"type": "string", "description": "search: the task or bug in plain words"},
             "shelf": {"type": "string", "enum": ["all", "vault", "guides", "team", "game", "yours", "skills"],
                       "description": "search/read/sections: where to look; default all (game only when the chat has a game project)"},
             "text": {"type": "string", "description": "note: what you were doing, what the user wants instead and why "
                      "(their words where you can); rule_edit: the rule's new wording, empty to remove it"},
             "scope": {"type": "string", "enum": ["game", "all"], "description": "note/notes/forget/rule_edit: this "
                       "game, or everything (default game when the chat has a game project)"},
             "rule": {"type": "boolean", "description": "note: true adds one House rule (only for a standing "
                      "preference: 'always', 'never', 'from now on')"},
             "replace": {"type": "boolean", "description": "note: true updates the note with exactly this title instead of adding another"},
             "supersedes": {"type": "string", "description": "note: the exact title of an older note this one "
                            "replaces (several: separate with ' | '); it is kept and marked, and ranks below"},
             "force": {"type": "boolean", "description": "note: true files it even when a near-duplicate exists"},
             "category": {"type": "string", "description": "note (scope all): the category it belongs in (see the tool's description); a new one in 1 to 4 plain words when none fits"},
             "old": {"type": "string", "description": "rule_edit: a few words of the rule to change"},
             "k": {"type": "integer", "description": "search: results to return, default 5 (3 for shelf vault), at most 8"},
             "game": {"type": "string", "enum": ["this", "general", "all"], "description": "search: 'this' = only "
                      "this game's own notes, 'general' = only notes for every game; default all"},
             "kind": {"type": "string", "description": "search: only these kinds (comma-separated): rule, lesson, "
                      "taste, reference, guide"},
             "source": {"type": "string", "description": "search: only these sources (comma-separated): lihfolk, "
                        "user, agent, community, game, fridae"},
             "since": {"type": "string", "description": "search: only notes dated on or after this (YYYY, YYYY-MM or "
                       "YYYY-MM-DD); only notes with a date in their front matter match, undated notes are left out"},
             "count": {"type": "integer", "description": "search: same as k (older name)"},
             "title": {"type": "string", "description": "read/sections: the title from a search result; note: optional "
                       "title; forget: the note's title"},
             "heading": {"type": "string", "description": "read: words from the heading of the one section to read"},
             "folder": {"type": "string", "description": "list: a folder like '24 Worked Builds'; empty for the top level"},
             "names": {"type": "string", "description": "api: API names separated by spaces"}}, ["action"]), t_vault),
    ("rbx_doctor", "Check that Python libraries, Blender and Roblox Studio are found, and say how to fix what is missing.",
     schema({}), t_doctor),
    ("rbx_studio_snippet", "Get ready-made Luau to run in Roblox Studio through the Studio MCP's execute_luau: Emit and Lightning VFX "
     "modules, vfx_capture, icon_booth, place_model, export_rig, reset_data, vet_asset (check an inserted model's scripts), "
     "perf_capture (frame time, memory, instance budgets), session_recorder (what a playtest was like for the player), "
     "sound_probe (length and loudness of a sound). Each file's header says where to run it. With no name, lists them.",
     schema({"name": S}), t_snippet),
    ("rbx_blender", "RUNS THE PYTHON CODE YOU GIVE IT as a program on the user's computer, with full access to it, like a shell "
     "command (so the user is asked first). Runs it in headless Blender against a saved .blend (created if missing). The scene persists between calls; "
     "variables do not. `bpy` and the `rbx` helpers are available (check_model, shot, export_model, import_rig, pose, bake_animation, "
     "vfx_arc, vfx_ring, flipbook, ...). Set `result = {...}` to return values. Renders named in the result come back as images.",
     schema({"code": {"type": "string", "description": "Python source"},
             "model": {"type": "string", "description": "Model name; uses work/models/<name>/<name>.blend"},
             "file": {"type": "string", "description": "Explicit .blend path instead of model"},
             "nosave": {"type": "boolean"}, "timeout": {"type": "integer", "description": "Seconds, default 600"}}, ["code"]), t_blender),
    ("rbx_texture", "RUNS THE PYTHON CODE YOU GIVE IT as a program on the user's computer, with full access to it, like a shell "
     "command (so the user is asked first). Draws VFX particle textures and flipbook sheets with numpy. The code calls rbx.draw_texture / rbx.draw_flipbook and the "
     "helpers: tex_coords(size), tex_polar(x, y), tex_noise(size, scale, octaves, seed), tex_cells, tex_sample, tex_curve(points), "
     "tex_stroke(x, y, path, width, start, end), tex_blob(x, y, radius, lumps, roughness, seed), tex_warp, tex_edge(value, at, soft), "
     "tex_ease, ring(x, y, radius, width), glow(x, y, radius, power), flare(x, y, arms). numpy is available as np. "
     "Returns a pixel-level check of each file, a contact sheet image, and a free local Studio preview id.",
     schema({"code": S, "folder": {"type": "string", "description": "Subfolder of work/vfx, e.g. the effect name"},
             "no_preview": {"type": "boolean"}}, ["code"]), t_texture),
    ("rbx_check_images", "Check PNG textures or flipbook sheets made another way: grid, per-frame coverage, problems, and a contact sheet.",
     schema({"paths": {"type": "array", "items": S}, "no_preview": {"type": "boolean"}}, ["paths"]), t_check_images),
    ("rbx_icon", "Cut a transparent icon out of a screenshot of the Studio icon booth (see the 'workflow' guide, Icons).",
     schema({"screenshot": S, "name": S, "folder": S, "size": {"type": "integer"}}, ["screenshot", "name"]), t_icon),
    ("rbx_image", "Make an AI-generated image, or keep one that already exists, saved in the project folder at an exact size. "
     "Good for icons, illustrations, key art (a game's icon and thumbnails too), UI art and concept art. Action 'generate' makes a new picture from `prompt` "
     "(through Google's Antigravity on the user's own Gemini plan; it can take a minute or two). Each picture costs some of "
     "that plan: make a few considered ones, never batches; a chat may start 12 in an hour and a game's whole team 30 "
     "(generated textures count too), and the user can switch this off in Setup. Action 'keep' brings an existing image "
     "file in instead and costs nothing: `source` is its full path (the file your own image tool made, or an image in the "
     "project, this chat's own folder, or the app's images, icons, textures and shots). Either "
     "way the picture is cropped about its middle to the shape of `size` and resized to exactly that; it is never "
     "stretched, and an existing file is never replaced. With `transparent: true` the subject is cut out onto a "
     "transparent background and placed whole inside `size` (an item or shop icon): generate asks for it on a flat "
     "colour and removes that; hard-edged subjects cut out cleanly, soft ones (smoke, glow, fur, glass) less so. Anything "
     "in the background's own colour is cleared, also inside the subject (a white highlight on a white background): the "
     "answer says when that happened. When the background is not flat the picture is saved as it is and the answer says "
     "so. The answer names the saved file "
     "and carries the picture: look at it before you use or report it. Captured footage of the real game is still what "
     "shows gameplay; never another game's characters or art, and no lettering (add text natively with real fonts). "
     "rbx_image uploads nothing; uploads follow the guide's upload rules.",
     schema({"action": {"type": "string", "enum": ["generate", "keep"]},
             "transparent": {"type": "boolean", "description": "Cut the subject out onto a transparent background (PNG). Default false"},
             "prompt": {"type": "string", "description": "generate: what the image shows, in plain words: subject, setting, style, light, mood"},
             "source": {"type": "string", "description": "keep: full path of the image file to bring in. Read only from the project, this chat's own "
                                                         "folder, the app's images, icons, textures, shots, attachments and chat pictures, or the "
                                                         "file your own image tool made"},
             "size": {"type": "string", "description": "WIDTHxHEIGHT in pixels, e.g. 512x512 (icon) or 1920x1080 (thumbnail). "
                                                       "generate: default 1024x1024; keep: default the image's own size"},
             "name": {"type": "string", "description": "File name; saved as .png unless it ends in .jpg"},
             "folder": {"type": "string", "description": "Folder inside the game's project folder, e.g. store/thumbnails. Default: art"}},
            ["action"]), t_image),
    ("rbx_video", "Look at a video: action 'info' for metadata, or 'frames' for frames tiled into a sheet (optionally start/end seconds and count).",
     schema({"path": S, "action": {"type": "string", "enum": ["info", "frames"]}, "start": {"type": "number"},
             "end": {"type": "number"}, "count": {"type": "integer"}}, ["path"]), t_video),
    ("rbx_animation", "Turn an animation JSON baked in Blender (rbx.bake_animation) into a Roblox .rbxmx KeyframeSequence to upload.",
     schema({"json": S}, ["json"]), t_animation),
    ("rbx_studio_lock", "When several agents share one Studio place: take turns with its single playtest and camera. Call with action "
     "'acquire' before start_stop_play, a VFX capture, the icon booth or a bulk change, and 'release' as soon as you finish. 'status' shows who holds it.",
     schema({"action": {"type": "string", "enum": ["acquire", "release", "status"]}}, ["action"]), t_lock),
    ("rbx_generate_texture", "Get a generated TEXTURE from Google's Gemini. With the user's Gemini API key it is automatic. Without one, this call shows the "
     "prompt to the user, who makes the image in their own Gemini chat, and WAITS (up to 10 minutes) for them to paste or copy it; "
     "it then returns as normal, so just call it and tell the user first that a prompt is waiting for them. For plain tileable "
     "surfaces on parts, prefer Roblox Studio's free generate_material tool. "
     "kind 'surface' = a seamless tileable material (wood, stone, metal, fabric, ground); 'particle' = one white VFX sprite, returned on "
     "transparency; 'decal' = one isolated mark (scorch, crack, stain) on transparency. ONLY for textures: never for UI, icons, logos, "
     "typography or any graphic design, and never for images containing text. Returns the file, a review image to look at, and a free "
     "local Studio preview id. Nothing is uploaded.",
     schema({"prompt": {"type": "string", "description": "What the texture shows, e.g. 'weathered oak planks' or 'jagged impact star'"},
             "kind": {"type": "string", "enum": ["surface", "particle", "decal"]},
             "name": {"type": "string", "description": "File name without extension"},
             "folder": {"type": "string", "description": "Subfolder of work/textures"},
             "size": {"type": "integer", "description": "Pixels per side; default 1024 for surface, 512 otherwise"},
             "seamless": {"type": "boolean", "description": "surface only; default true"},
             "reference": {"type": "string", "description": "Path to an image whose style to match (API mode only)"},
             "from_image": {"type": "string", "description": "Path to an image the user already made: process it instead of generating"}},
            ["prompt"]), t_gen),
    ("rbx_vfx_package", "Build the Emit and Lightning modules into one file staged for Studio, and return the one-line Luau that installs "
     "them into ReplicatedStorage.VFX without uploading or pasting source.", schema({}), t_package),
    ("rbx_project", "The game's project folder: the scripts of the open Studio place as files, with checkpoints in git. Talks to Studio "
     "itself, so script sources never pass through this chat. Actions: 'info' (project folder, PROJECT.md, git branch and recent "
     "checkpoints, the open place); 'export_scripts' (write every Script, LocalScript and ModuleScript to <project>/src with Rojo-style "
     "names; returns counts written, unchanged, removed); 'checkpoint' (export, then commit with `message` if the project is a git "
     "repository, and leave a marker in Studio's undo history; returns the commit and changed files); 'changes' (which scripts in "
     "the place differ from the last export, with line counts; writes nothing); 'restore_scripts' (write script sources from src, "
     "or from `commit`, back into the place, only where they differ; it only REPORTS what would change unless `confirm` is true). "
     "Checkpoints cover SCRIPTS ONLY: parts, UI, terrain and other instances are not saved by this tool (Studio's undo and the "
     "place's version history cover those), and a restored script is not recreated if its instance was deleted. Needs Studio open.",
     schema({"action": {"type": "string", "enum": ["info", "export_scripts", "checkpoint", "changes", "restore_scripts"]},
             "message": {"type": "string", "description": "checkpoint: a few words saying what this checkpoint is"},
             "commit": {"type": "string", "description": "restore_scripts: commit to restore from; default is the files now in src"},
             "paths": {"type": "array", "items": S, "description": "restore_scripts: only these scripts. Files or folders under src "
                       "(src/ServerScriptService/Shop.server.luau) or instance paths (ServerScriptService.Shop)"},
             "confirm": {"type": "boolean", "description": "restore_scripts: true to really overwrite scripts in the place. Default "
                         "false: a dry run that lists what would change"}}, ["action"]), t_project),
    ("rbx_economy", "Simulate a game's numbers before building them. Mode 'progression': give income (per second, or per action with "
     "actions per minute), upgrades (base_cost, growth flat / linear / polynomial / exponential or a list of costs, max_level, effect "
     "add or multiply, optional requires), a buying policy (cheapest, payback, in_order), and optionally a rebirth rule, a session "
     "model and milestones. Returns a purchase timeline, income over time, time to first purchase and to finish, the longest wait and "
     "where it is, and flags: first purchase over a minute, walls (a wait over 3x any before it), runaway inflation, content gone in "
     "under an hour. Mode 'drops': give items with weights or probabilities and optional pity; returns exact odds, expected "
     "attempts per item and for the full set, and p50/p90/p99. It models one player who buys the moment they can afford it, earning "
     "only while playing: a guide to the shape of the curve, not a forecast. Call with example true for the input format.",
     schema({"config": {"type": "object", "description": "The economy or drop table. Progression: {income: {per_second | per_action, "
                        "actions_per_minute}, upgrades: [{name, base_cost, growth: {type, rate | step | power}, max_level, effect: "
                        "{type: add | multiply, amount | factor}}], policy, rebirth, session: {minutes, per_day}, milestones, max_hours}. "
                        "Drops: {mode: 'drops', items: [{name, weight | probability, pity}], set, trials, seed}"},
             "example": {"type": "boolean", "description": "true: return example inputs and the full field list instead of simulating"}}),
     t_economy),
    ("rbx_research", "What is working on Roblox right now, from the public charts the website shows a signed-out visitor (nothing is "
     "sent but a random session id). Action 'snapshot': a genre table (players, like ratios, how much of each genre is young games, how "
     "many are in Top Earning and Up-and-Coming), observations worth a second look, new games already charting, and the top 15 of "
     "each main chart. Action 'chart' (chart id, e.g. 'top-earning' or 'trending-in-survival'): one chart in full. Takes about a "
     "minute. Players are a count at this moment; only about the top hundred of each chart are visible.",
     schema({"action": {"type": "string", "enum": ["snapshot", "chart"]},
             "chart": {"type": "string", "description": "chart: the chart's id, as listed at the end of a snapshot"}}, ["action"]), t_research),
    ("rbx_market", "Look up live Roblox experiences from Roblox's public web APIs (no login; only the search words or ids are sent). "
     "Action 'search' (query, limit up to 20) or 'details' (universe_ids). Each result: name, universe id, place id, players now, total "
     "visits, like ratio, created and updated dates, genre, first 200 characters of the description. Sorted by players now. Search "
     "also returns loosely related popular experiences, so read the names. Numbers are a snapshot at the time of the call.",
     schema({"action": {"type": "string", "enum": ["search", "details"]},
             "query": {"type": "string", "description": "search: the words to look for, e.g. 'pet simulator'"},
             "limit": {"type": "integer", "description": "search: how many to return, 1 to 20 (default 10)"},
             "universe_ids": {"type": "array", "items": {"type": "integer"}, "description": "details: universe ids (not place ids), up to 50"}},
            ["action"]), t_market),
    ("rbx_board", "The project's board (the user sees its needs cards at the end of the project's chat), with columns todo (planned), doing (being worked on now), "
     "needs (something only the user can do or decide) and done. Only for chats that belong to a project. Keep it true: "
     "'add' a card in doing when you start a real piece of work, 'move' it to done when it is finished and checked, add one in "
     "needs for each thing you need from the user (one clear action per card), and add planned work in todo. Action 'list' "
     "shows every card with its id. Titles are short and plain, like a task on a sticky note.",
     schema({"action": {"type": "string", "enum": ["list", "add", "move", "update"]},
             "title": {"type": "string", "description": "add/update: a few words, e.g. 'Shop menu' or 'Upload the coin sound'"},
             "note": {"type": "string", "description": "add/update: optional detail, one or two sentences"},
             "column": {"type": "string", "enum": ["todo", "doing", "needs", "done"], "description": "add (default doing) / move"},
             "id": {"type": "string", "description": "move/update: the card's id from list or add"}}, ["action"]), t_board),
    ("rbx_stage", "Studio mode: move the project through its stages (idea, design, build, test, launch, promote), file review items "
     "with pictures or clips for the user to approve in the app, read their decisions, and keep lessons. Load the `studio` guide "
     "before using it.",
     schema({"action": {"type": "string", "enum": ["status", "stage", "review", "decisions", "lesson"]},
             "id": {"type": "string", "enum": ["idea", "design", "build", "test", "launch", "promote"], "description": "stage: which stage"},
             "status": {"type": "string", "enum": ["start", "done"], "description": "stage: start or finish it"},
             "title": {"type": "string", "description": "review: short title"},
             "summary": {"type": "string", "description": "review: what was done and what the user should check"},
             "media": {"type": "array", "items": {"type": "string"}, "description": "review: picture or video file paths (png, jpg, webp, mp4, mov; 8 at most)"},
             "expert": {"type": "string", "description": "review: the expert that made the work"},
             "blocking": {"type": "boolean", "description": "review: true if the run must wait for the user's yes"},
             "replaces": {"type": "string", "description": "review: id of the older item this one replaces"},
             "force": {"type": "boolean", "description": "review: replace even an item the user already approved (only when the plan itself must change)"},
             "text": {"type": "string", "description": "lesson: one short sentence"},
             "scope": {"type": "string", "enum": ["game", "all"], "description": "lesson: this game or every game (default game)"}},
            ["action"]), t_stage),
    ("rbx_team", "Start extra agents through the Fridae app and collect their reports. Only works when this chat runs inside the "
     "app. Action 'spawn' (role, name, task): role 'worker' does an independent piece of the job, 'critic' reviews work and reports "
     "problems; the task must be a full brief (at least 80 characters: what to do, where, what is done already, what to leave alone, "
     "what to report), because the new agent knows nothing about this chat. Returns an id and status, or says the app did not pick "
     "it up. Optional 'ai' and 'model' run it on another AI (see the studio guide; the user's Setup > Experts table wins); the answer "
     "says which AI and model it runs on, with a note whenever that is not what you asked for. 'models' (optional ai) lists what each "
     "AI offers: its default model and its model ids. The swarm: the experts you start work at once, each writer in its own copy "
     "of the project, on a shared board. 'post' (to: [\"@name\"], [\"@role\"], [\"@all\"] or [\"@lead\"]; text; kind msg, done "
     "or verify) posts on it; 'board' (optional since, limit) reads the recent posts; 'wait_board' (timeout) waits for a post "
     "that mentions you; 'studio_turn' (op take, give or status) takes turns with the one Studio place. 'status' (optional ids) lists tasks. 'wait' (ids, timeout seconds, default 600, at most 840) blocks until they are done "
     "or refused and returns each agent's final reply (a studio run's Lead is handed back after 120 seconds at most, or sooner when a "
     "message or decision is waiting or the run was paused or ended; it says why). Agents started this way cannot start more. They share the one Studio: use "
     "rbx_studio_lock around playtests.",
     schema({"action": {"type": "string", "enum": ["spawn", "status", "wait", "models", "post", "board", "wait_board", "studio_turn"]},
             "member": {"type": "string", "description": "spawn (optional): the member's handle on the board, such as \"shop-ui\" (default: from name)"},
             "to": {"type": "array", "items": S, "description": "post: who it is for: \"@name\", \"@role\", \"@all\" or \"@lead\""},
             "text": {"type": "string", "description": "post: the message (for kind done, a one-line summary of your part)"},
             "kind": {"type": "string", "enum": ["msg", "done", "verify"], "description": "post: msg (default); done when your part is finished; verify for a verifier's PASS or FAIL"},
             "since": {"type": "number", "description": "board, wait_board: only posts after this time (a [t] from the board)"},
             "limit": {"type": "integer", "description": "board: posts to show, at most 40"},
             "op": {"type": "string", "enum": ["take", "give", "status"], "description": "studio_turn"},
             "role": {"type": "string", "enum": ["worker", "critic"], "description": "spawn"},
             "name": {"type": "string", "description": "spawn: short title shown in the app, 34 characters at most"},
             "task": {"type": "string", "description": "spawn: the full instructions for the new agent"},
             "ids": {"type": "array", "items": S, "description": "status (optional) and wait: task ids returned by spawn"},
             "timeout": {"type": "integer", "description": "wait: seconds, default 600, at most 840; wait_board: default 300"},
             "expert": {"type": "string", "description": "spawn (Studio mode): a roster expert id such as coder or security; its role comes from the roster and the task is added to the expert's own instructions"},
             "ai": {"type": "string", "enum": ["claude", "gemini", "cursor", "opencode"], "description": "spawn (optional, use sparingly): run the new agent on this AI instead of your own. The user's Setup > Experts choice for that expert wins over it; an AI that is not installed is refused with the reason. models (optional): list this AI's models in full"},
             "model": {"type": "string", "description": "spawn (optional): a model id of that AI (or of yours when ai is left out), exactly as action 'models' lists it; one it does not offer runs on the nearest it has or on its default, and the result says which and why"}}, ["action"]), t_team),
    ("rbx_promo", "Make vertical promo videos for a game (TikTok, Shorts, Reels): probe clips, render a recipe, check it. "
     "Read the guide first: rbx_guide topic `promo`. A long render returns a job id; poll it with action 'job'.",
     schema({"action": {"type": "string", "enum": ["status", "probe", "reference", "voice", "transcribe", "render", "check", "styles", "job"]},
             "paths": {"type": "array", "items": S, "description": "probe: clip files"},
             "path": {"type": "string", "description": "reference, transcribe: the media file; check: the rendered promo.mp4"},
             "recipe": {"type": "string", "description": "render, check: path of promo.json"},
             "text": {"type": "string", "description": "voice: the words to speak"},
             "voice": {"type": "string", "description": "voice: voice name, default af_heart"},
             "out": {"type": "string", "description": "output folder (probe, reference, styles, render) or wav file (voice)"},
             "layout": {"type": "string", "description": "check: path of layout.json (default: the one beside the video)"},
             "lang": {"type": "string", "description": "transcribe: the spoken language, default en"},
             "id": {"type": "string", "description": "job: the id render returned"}}, ["action"]), t_promo),
]
HANDLERS = {name: fn for name, _, _, fn in TOOLS}


# --------------------------------------------------------------- protocol
def handle(msg, began=None, placed=None):
    method = msg.get("method")
    mid = msg.get("id")
    params = msg.get("params") or {}
    if not isinstance(params, dict):
        raise ValueError("params must be an object")
    if method == "initialize":
        return {"protocolVersion": params.get("protocolVersion", "2024-11-05"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "rbxkit", "version": VERSION},
                "instructions": INSTRUCTIONS if roblox_on() else GENERAL_INSTRUCTIONS}
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [{"name": n, "description": d, "inputSchema": s} for n, d, s, _ in listed_tools()]}
    if method == "tools/call":
        if params.get("name") in ROBLOX_TOOLS and not roblox_on():
            raise KeyError("%s is for Roblox projects. This chat's project is not marked as one (the user can mark it in "
                           "the project's settings)." % params.get("name"))
        fn = _handler(params.get("name"))
        if not fn:
            raise KeyError("unknown tool: %s" % params.get("name"))
        arguments = clean_arguments(params.get("name"), params.get("arguments"))
        budget = _budget()
        if budget is not None:      # an AI that cuts calls off: answered in time (see "long calls")
            return _with_board(_budgeted(params.get("name"), fn, arguments, (began or time.monotonic()) + budget, mid, placed))
        return _with_board(_run_tool(fn, arguments))
    if mid is None:
        return None  # a notification we do not act on
    raise NotImplementedError(method)


def _with_board(res):
    # A tool result with what is new for this chat on its swarm's board added (the live thread, rbxteam.unseen_note):
    # every AI sees new posts at its next tool call, mid-turn. Unchanged outside a swarm.
    if not isinstance(res, dict) or not isinstance(res.get("content"), list):
        return res
    try:
        import rbxteam
        note = rbxteam.unseen_note()
    except Exception:
        note = ""
    if note:
        res["content"].append({"type": "text", "text": note})
    return res


def _reply(msg, began=None, placed=None):
    """The line that answers one message, or None for a notification."""
    mid = msg.get("id")
    try:
        res = handle(msg, began, placed)
        if mid is None or res is _NO_ANSWER:    # a notification, or a call the client gave up on
            return None
        return {"jsonrpc": "2.0", "id": mid, "result": res}
    except NotImplementedError as e:
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "method not found: %s" % e}}
    except Exception as e:
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32602, "message": str(e)}}


_END_PIPE = None


def _end_with_jobs(signum, frame):
    """Told to end while jobs may run: all this does is write the signal's number into a pipe. A thread that waits on
    the pipe (_watch_for_end) does the real work, so nothing here can meet a lock the interrupted code holds."""
    try:
        os.write(_END_PIPE[1], bytes([signum]))
    except (OSError, TypeError):
        os._exit(128 + signum)


def _watch_for_end(read_fd):
    """Wait for the signal handler's note, then end the jobs first and the server after, with the exit code a process
    killed by that signal would show. A timer ends the server anyway should the jobs get stuck."""
    try:
        data = os.read(read_fd, 1)
    except OSError:
        return
    signum = data[0] if data else signal_number_default()
    killer = threading.Timer(KILL_GRACE * 20, os._exit, (1,))
    killer.daemon = True
    killer.start()
    try:
        _drop_all()
    finally:
        os._exit(128 + signum)


def signal_number_default():
    import signal
    return int(signal.SIGTERM)


def _install_end_handlers():
    """Where calls have a budget: the signals that end the server go through _end_with_jobs. Main thread only."""
    global _END_PIPE
    import signal
    _END_PIPE = os.pipe()
    os.set_blocking(_END_PIPE[1], False)
    threading.Thread(target=_watch_for_end, args=(_END_PIPE[0],), daemon=True).start()
    for s in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(s, _end_with_jobs)


def main():
    if os.environ.get(REAPER_ENV):
        return _reaper_main()
    if os.environ.get(JOB_ENV):
        return _job_main()
    stdin = sys.stdin.buffer
    # The protocol goes out on a private copy of fd 1. Fd 1 and sys.stdout then point at stderr before any thread
    # starts, so a stray print, a library or a child process writing to "stdout" can never corrupt the protocol,
    # and tools that capture stdout with redirect_stdout still work.
    out = os.fdopen(os.dup(1), "wb")
    sys.stdout.flush()
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    writing = threading.Lock()

    def answer(msg, began=None, after=None, placed=None):
        if after is not None:
            after.wait(5)       # the call read before this one has taken its place in line first
        try:
            reply = _reply(msg, began, placed)
        finally:
            if placed is not None:
                placed.set()
        if reply is not None:
            with writing:
                try:
                    out.write((json.dumps(reply) + "\n").encode("utf-8"))
                    out.flush()
                except (BrokenPipeError, OSError):
                    return

    budgeted = _budget() is not None
    before = None
    if budgeted and os.name == "posix":
        _install_end_handlers()
    try:
        for raw in stdin:
            raw = raw.strip()
            if not raw:
                continue
            try:
                msg = json.loads(raw.decode("utf-8"))
            except ValueError:
                continue
            if not isinstance(msg, dict) or isinstance(msg.get("id"), (dict, list, bool, float)):
                continue            # not a message of the protocol: nothing to answer
            if budgeted and msg.get("method") == "notifications/cancelled":
                asked = msg.get("params")
                gone = asked.get("requestId") if isinstance(asked, dict) else None
                if isinstance(gone, (str, int)):
                    _GIVEN_UP.add(gone)     # its waiting call answers nothing and takes no result
                continue
            if budgeted and msg.get("method") == "tools/call" and msg.get("id") is not None:
                # each call on a thread of its own, timed from here: a wait never holds another call up
                placed = threading.Event()
                threading.Thread(target=answer, args=(msg, time.monotonic(), before, placed), daemon=True).start()
                before = placed
                continue
            answer(msg)
    except (BrokenPipeError, OSError):
        pass
    finally:
        if budgeted:
            _drop_all()     # the client is gone: nothing of this server's runs on


if __name__ == "__main__":
    main()
