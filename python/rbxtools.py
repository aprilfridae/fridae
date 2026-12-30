"""The rbxkit tool server behind rbxkit_mcp.py (stdio transport, stdlib-only). Modules only some calls need are imported
in those calls, so the server is up sooner."""
import contextlib, json, os, re, sys, threading, time

try:
    import fcntl
except ImportError:
    fcntl = None

import rbxpaths
import rbxpromo
from rbxpaths import KIT, VERSION, KitError, cli, fill, mcp_command, no_window, rm_quiet

MAX_IMAGE, MAX_IMAGES = 1_500_000, 4
INSTRUCTIONS = (
    "rbxkit: Roblox Studio toolkit alongside Studio MCP (execute_luau, screen_capture, start_stop_play). "
    "rbx_studio_snippet returns ready-made Luau; rbx_codemap maps scripts and remotes; rbx_image generates or keeps "
    "project artwork (never upload unasked); rbx_generate_texture creates surface textures/decals; rbx_project handles "
    "script checkpoints; rbx_economy simulates progression/drops; rbx_market looks up public experiences. "
    "Inspect every generated image or capture before reporting done.\n"
)
ROBLOX_TOOLS = frozenset({
    "rbx_studio_snippet", "rbx_blender", "rbx_texture", "rbx_check_images", "rbx_icon", "rbx_animation",
    "rbx_studio_lock", "rbx_generate_texture", "rbx_vfx_package", "rbx_project", "rbx_economy",
    "rbx_research", "rbx_market", "rbx_guide", "rbx_doctor",
})
PROJECT_TOOLS = frozenset({"rbx_codemap", "rbx_board"})
SHORTS_TOOLS = frozenset({"rbx_promo"})
# all a project's manager has: it hands work out and does none (app-rs/src/manager/lock.rs)
MANAGER_TOOLS = frozenset({"rbx_vault", "rbx_board", "rbx_skill", "rbx_codemap"})
PREFACE = (
    "> How to read this guide from an MCP client: tool names such as `execute_luau`, `screen_capture` or\n"
    "> `open_cloud_invoke` belong to the Roblox Studio MCP server. Where it says to run `rbx.py <command>`, you can\n"
    "> call the matching tool instead: blender -> rbx_blender, tex -> rbx_texture, sheet -> rbx_check_images,\n"
    "> icon -> rbx_icon, image -> rbx_image, video -> rbx_video, anim -> rbx_animation, package -> rbx_vfx_package. A file under\n"
    "> `studio/` is fetched with rbx_studio_snippet. Another guide (\"the roblox-vfx skill\") is rbx_guide with\n"
    "> that topic. Mentions of ToolSearch or skills are Claude Code details you can ignore.\n\n"
)
WEB_GUIDES = {"emil-design-eng", "motion-design", "redesign-skill", "reference-design-contract",
              "soft-skill", "minimalist-skill", "brutalist-skill"}
WEB_NOTE = ("> This guide was written for websites. For Roblox, take its judgement and translate its CSS with the "
            "`web-to-roblox` guide (rbx_guide topic web-to-roblox).\n\n")
GUIDE_FILES = {
    "ui-helpers": ("vault/Roblox/Skills/ui-design/helpers.lua", "Luau UI builder functions to paste into a builder"),
    "ui-audit": ("vault/Roblox/Skills/ui-design/audit.lua", "Luau UI defect check to run in Studio"),
    "vfx-basics": ("vault/Roblox/Skills/vfx/references/vfx-basics.md", "VFX craft notes: layers, timing, brightness, budgets"),
    "tester": ("agents/roblox-tester.md", "Instructions for a sub-agent that only runs playtests"),
    "web-to-roblox": ("vault/Roblox/Skills/ui-design/web-to-roblox.md", "How to apply the design guides below in Roblox (CSS to Roblox table)"),
}
_CAPTURED = None

def _general_instructions():
    if rbxpaths.is_manager():
        return ("rbxkit: Fridae tools. rbx_vault searches/saves persistent notes and profile; rbx_skill lists/loads skills; "
                "rbx_codemap maps project code; rbx_board tracks todo/doing/needs/done cards.")
    proj = os.environ.get("RBXKIT_PROJECT", "").strip()
    extra = (" rbx_codemap maps project code on request; rbx_board tracks todo/doing/needs/done cards."
             if proj or "RBXKIT_PROJECT" not in os.environ else "")
    shorts = " rbx_promo creates vertical Shorts and Caramel-2/Kokoro voiceovers." if shorts_on() else ""
    return ("rbxkit: Fridae tools. rbx_vault searches/saves persistent notes and profile; rbx_skill lists/loads skills; "
            "rbx_image creates/crops images; rbx_video inspects video." + shorts + extra)

def roblox_on():
    return rbxpaths.plugin_enabled("roblox") and os.environ.get("RBXKIT_ROBLOX", "1").strip() != "0"

def shorts_on():
    return rbxpaths.plugin_enabled("shorts") and os.environ.get("RBXKIT_SHORTS", "1").strip() != "0"

def project_on():
    return "RBXKIT_PROJECT" not in os.environ or bool(os.environ.get("RBXKIT_PROJECT", "").strip())

def listed_tools():
    tools = TOOLS + _extra_tools()
    if rbxpaths.is_manager():
        tools = [t for t in tools if t[0] in MANAGER_TOOLS]
    if not roblox_on():
        tools = [t for t in tools if t[0] not in ROBLOX_TOOLS]
    if not shorts_on():
        tools = [t for t in tools if t[0] not in SHORTS_TOOLS]
    elif os.environ.get("RBXKIT_SHORTS_ORIGINALS", "1").strip() == "0":
        for i, (name, _, spec, handler) in enumerate(tools):
            if name == "rbx_promo":
                props = dict(spec["properties"])
                for field in ("storyboard","stage","requestId","production_id","revision","beat_id","restore","resume","patch","review"):
                    props.pop(field, None)
                props["action"] = _e([a for a in props["action"]["enum"] if a not in
                                      ("explainer","production","production_cancel")])
                tools[i] = (name, "Edit supplied footage and narrate Shorts. Load the promo skill.",
                            dict(spec, properties=props), handler)
    return [t for t in tools if t[0] not in PROJECT_TOOLS] if not project_on() else tools

def _is_true(a, key):
    return a.get(key) is True or str(a.get(key)).lower() == "true"

def run_rbx(args, stdin=None, timeout=600):
    import subprocess
    p = subprocess.run(cli(args), input=stdin, capture_output=True, text=True, creationflags=no_window(),
                       encoding="utf-8", errors="replace", timeout=timeout)
    out, err = (p.stdout or "").strip(), (p.stderr or "").strip()
    return p.returncode == 0, (out + (("\n" + err) if err else "")) or "(no output)"

def images_in(text):
    found = []
    for m in re.finditer(r'"((?:[A-Za-z]:)?[^"\n]+?\.(?:png|jpg|jpeg))"', text):
        path = m.group(1).replace("\\\\", "\\")
        with contextlib.suppress(OSError):
            if path not in found and os.path.isfile(path) and os.path.getsize(path) <= MAX_IMAGE:
                found.append(path)
    found.sort(key=lambda p: -1 if os.path.basename(p) == "sheet.jpg" else 0 if any(k in p for k in ("_check", "_preview", "shots", "sheet_")) else 1)
    return found[:MAX_IMAGES]

def note_pictures(paths):
    if _CAPTURED is not None:
        if paths:
            _CAPTURED.append(list(paths))
        return
    where = os.environ.get("FRIDAE_TOOL_PICTURES")
    if where and paths:
        with contextlib.suppress(OSError):
            with open(where, "a", encoding="utf-8") as f:
                f.write(json.dumps({"images": list(paths)}) + "\n")

def _rbx(args, stdin=None, timeout=600, with_images=True):
    ok, text = run_rbx(args, stdin=stdin, timeout=timeout)
    return result(text, ok, with_images)

def _image(path):
    import base64
    return {"type": "image", "data": base64.b64encode(rbxpaths.slurp(path, binary=True)).decode("ascii"),
            "mimeType": "image/png" if path.lower().endswith(".png") else "image/jpeg"}

def result(text, ok=True, with_images=True):
    content = [{"type": "text", "text": text}]
    if with_images and ok:
        imgs = images_in(text)
        note_pictures(imgs)
        for path in imgs:
            with contextlib.suppress(OSError):
                content.append(_image(path))
    return {"content": content, "isError": not ok}


# ------------------------------------------------------------------- guides & skills
GUIDE_GROUPS = {"https://github.com/EL4CTEO/roblox-skills": "Roblox: ", "LihFolk Vault V2": "LihFolk: "}
LIHFOLK_SOURCE = "LihFolk Vault V2"
_GUIDES_CACHE = _LIHFOLK_CACHE = None

def _ensure_kit_guides():
    global _GUIDES_CACHE, _LIHFOLK_CACHE
    if _GUIDES_CACHE is not None:
        return _GUIDES_CACHE, _LIHFOLK_CACHE
    import rbxskills
    out, lihf = {}, set()
    for s in rbxskills.kit_skills():
        rel = os.path.relpath(s["dir"], KIT).replace("\\", "/")
        desc = s["description"]
        out.setdefault(s["id"], (rel + "/SKILL.md", GUIDE_GROUPS.get(s.get("source") or "", "") + ((desc[:110] + "...") if len(desc) > 110 else desc)))
        if s.get("source") == LIHFOLK_SOURCE:
            lihf.add(s["id"])
    for name, entry in GUIDE_FILES.items():
        out.setdefault(name, entry)
    _GUIDES_CACHE, _LIHFOLK_CACHE = out, lihf
    return out, lihf

class _LazyProxy:
    _idx = 0
    def _v(self): return _ensure_kit_guides()[self._idx]
    def __contains__(self, k): return k in self._v()
    def __iter__(self): return iter(self._v())
    def __len__(self): return len(self._v())
    def __bool__(self): return bool(self._v())
    def __repr__(self): return repr(self._v())
    def __eq__(self, other): return self._v() == other

class _LazyGuidesSet(_LazyProxy):
    _idx = 1

class _LazyGuidesDict(_LazyProxy):
    _idx = 0
    def __getitem__(self, k): return self._v()[k]
    def get(self, k, default=None): return self._v().get(k, default)
    def keys(self): return self._v().keys()
    def values(self): return self._v().values()
    def items(self): return self._v().items()
    def copy(self): return self._v().copy()

LIHFOLK_GUIDES, KIT_GUIDES = _LazyGuidesSet(), _LazyGuidesDict()
GUIDE_ALIASES = {
    "roblox-studio-workflow": "workflow", "roblox-playtest": "playtest", "roblox-ui-design": "ui-design",
    "roblox-sim-ui": "sim-ui", "roblox-vfx": "vfx", "roblox-promo": "promo",
    "industrial-brutalist-ui": "brutalist-skill", "minimalist-ui": "minimalist-skill",
    "redesign-existing-projects": "redesign-skill", "high-end-visual-design": "soft-skill",
}
ALWAYS_WHOLE = ("workflow", "studio", "critic", "producer", "game-bible")
OUTLINE_OVER = 12 * 1024
RULES_HEADING = re.compile(r"\b(rules?|do not|don'?t|never|must|always|checklist)\b", re.I)
ALWAYS_SECTIONS = {"roblox-blender-modeling": ["Pipeline (do every step)", "Known traps"], "motion-design": ["Quality while composing"]}
RULES_CAP, OPENING_CAP, GUIDE_CAP, GUIDE_CAP_CHAT = 8000, 1500, 30000, 120000
READ_SKILLS = set()

def _project():
    return os.environ.get("RBXKIT_PROJECT") or None

def _lib_entry(topic):
    import rbxskills
    want = topic.casefold()
    return next((s for s in rbxskills.library(_project()) if s["id"].casefold() == want), None)

def _topic_file(topic):
    if topic in GUIDE_FILES:
        return os.path.join(KIT, GUIDE_FILES[topic][0])
    s = _lib_entry(topic)
    return os.path.join(s["dir"], "SKILL.md") if s else None

def _holder(path):
    import rbxskills
    real = os.path.normcase(os.path.realpath(path))
    return next((s for s in rbxskills.library(_project()) if real.startswith(os.path.normcase(os.path.realpath(s["dir"])) + os.sep)), None)

def _is_kit(topic):
    path = _topic_file(topic)
    return bool(path and topic in KIT_GUIDES and os.path.normcase(os.path.normpath(path)) == os.path.normcase(os.path.normpath(os.path.join(KIT, KIT_GUIDES[topic][0]))))

def _canonical(topic):
    import rbxskills
    head, sep, rest = topic.partition("/")
    want, lib = head.casefold(), rbxskills.library(_project())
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
    path = _topic_file(topic)
    if path or "/" not in topic:
        return path
    skill, ref = topic.split("/", 1)
    base = _topic_file(skill)
    if not base:
        return None
    folder, ref = os.path.join(os.path.dirname(base), "references"), os.path.basename(ref)
    for cand in (ref, ref + ".md"):
        p = os.path.join(folder, cand)
        if rbxpaths.is_inside(p, folder) and os.path.isfile(p):
            return p
    return None

def _read_filled(path):
    text, s = fill(rbxpaths.slurp(path)), _holder(path)
    text = text.replace("${CLAUDE_SKILL_DIR}", (s["dir"] if s else os.path.dirname(path)).replace("\\", "/"))
    return text.replace("${CLAUDE_PLUGIN_ROOT}", s["plugin_root"]) if s and s.get("plugin_root") else text

def _reference(topic):
    path = _guide_path(topic) if "/" in topic else None
    return _read_filled(path) if path else None

def _guide_extras(topic):
    path = _topic_file(topic)
    if not path:
        return ""
    text, kit, refs = "", _is_kit(topic), os.path.join(os.path.dirname(path), "references")
    if os.path.isdir(refs):
        md = sorted(f for f in os.listdir(refs) if f.endswith(".md"))
        if topic == "vfx":
            text += "\n\nReference files present: " + ", ".join(md)
        elif md:
            what, how = ("guide", "rbx_guide topic") if kit else ("skill", "rbx_skill load, name")
            text += "\n\nReference files for this %s (load with %s `%s/<name>`): %s" % (what, how, topic, ", ".join(f[:-3] for f in md))
    if kit and topic in LIHFOLK_GUIDES:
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
        if len(parts) == 3:
            text = parts[2].lstrip()
    return (WEB_NOTE if topic in WEB_GUIDES and _is_kit(topic) else "") + text + _guide_extras(topic)

def _rules_sections(topic, p):
    named, out = [n.casefold() for n in ALWAYS_SECTIONS.get(topic, [])], []
    for s in p["sections"]:
        if s["level"] and (RULES_HEADING.search(s["heading"]) or any(s["heading"].casefold().startswith(n) for n in named)):
            if not any(o["start"] <= s["start"] < o["end"] for o in out):
                out.append(s)
    return out

def _guide_outline(topic, raw):
    import rbxvault
    p, lines = rbxvault.sections_listing(raw, "guides", topic)
    first = next((s["start"] for s in p["sections"] if s["level"]), None)
    if first is None:
        return None
    opening = p["body"][:first].strip()
    if len(opening.encode("utf-8")) > OPENING_CAP:
        cut = opening.encode("utf-8")[:OPENING_CAP].decode("utf-8", "ignore")
        opening = (cut[:cut.rfind("\n")].rstrip() if "\n" in cut else cut) + "\n\n(Opening cut; read it whole with `section` \"opening\".)"
    head = (WEB_NOTE if topic in WEB_GUIDES and _is_kit(topic) else "") + (("> " + p["description"] + "\n\n") if p["description"] else "")
    rules, listed, used = [], [], 0
    for s in _rules_sections(topic, p):
        text = p["body"][s["start"]:s["end"]].strip()
        n = len(text.encode("utf-8"))
        if used + n > RULES_CAP:
            listed.append(s["heading"])
        else:
            rules.append(text)
            used += n
    body = head + opening
    if rules or listed:
        body += "\n\n## Rules from this guide (always shown)\n\n" + "\n\n".join(rules)
        if listed:
            body += "\n\nRules sections you must read (rbx_guide `section`): " + " · ".join(listed)
    return (body + "\n\n## Sections of this guide\n\n" + "\n".join("- " + l for l in lines)
            + "\n\n(Outline of a %s guide: its opening, its rules and its sections. Read the sections the task needs: "
            "rbx_guide topic `%s` with `section` set to heading words, or search with rbx_vault (shelf guides). "
            "`whole: true` returns all of it.)" % (rbxvault.size_text(len(raw.encode("utf-8"))), topic))

def _guide_section(topic, heading):
    import rbxvault
    path = _guide_path(topic)
    if not path or not os.path.exists(path):
        return None
    p, lines = rbxvault.sections_listing(_read_filled(path), "guides", topic)
    s = rbxvault.find_section(p, heading)
    if s is None:
        raise KitError("No section like '%s' in the %s guide. Its sections:\n%s" % (heading, topic, "\n".join(lines)))
    body, sub = rbxvault.section_text(p, s)
    return "Section '%s' (%s)\n\n%s" % (s["heading"], rbxvault.size_text(len(body.encode("utf-8"))),
                                        rbxvault.cap_text(body, sub, topic, "guides"))

def guide_text(topic, whole=False, outline=False):
    text = _reference(topic) if "/" in topic else _one_guide(topic)
    if text is None or whole or (not outline and (topic in ALWAYS_WHOLE or len(text.encode("utf-8")) <= OUTLINE_OVER)):
        return text
    path = _guide_path(topic)
    if not path.endswith(".md"):
        return text
    out = _guide_outline(topic, _read_filled(path))
    return text if out is None else out + _guide_extras(topic)

def _role():
    """What this chat was made to do for another one; empty in a chat the user is talking to (a project's manager too)."""
    return "" if rbxpaths.is_manager() else (os.environ.get("RBXKIT_AGENT_ROLE") or "").strip()

def _guide_cap():
    return GUIDE_CAP if _role() else GUIDE_CAP_CHAT

def _category_hint():
    try:
        import rbxcategories
        cats = [c for c in rbxcategories.existing() if c not in (rbxcategories.OTHER, rbxcategories.FRIDAE)]
    except Exception:
        cats = []
    return ("Categories now: %s. Pick the one it belongs in; if none fits, name a new category in 1 to 4 plain words "
            "like those (a near-duplicate of one there is goes to that one; vague names like Other or Misc are refused)."
            % ", ".join(cats)) if cats else ""

_CATEGORY_HINT = _category_hint()

def _note_read(names, project):
    import rbxskills
    for n in names:
        n = str(n or "").strip().lstrip("/").split("/", 1)[0]
        if n:
            READ_SKILLS.add(n.casefold())
            with contextlib.suppress(LookupError, OSError, ValueError, KitError):
                s = rbxskills.find(n, project)
                READ_SKILLS.update((s["id"].casefold(), s["name"].casefold()))

def _search_k(a):
    try:
        return max(1, min(int(a.get("k") or 5), 10))
    except (TypeError, ValueError):
        return 5

def t_skill(a):
    import rbxskills
    project = _project()
    action = str(a.get("action") or ("load" if a.get("name") or a.get("names") else "list")).strip().lower()
    try:
        if action == "list":
            return result(rbxskills.listing(project), True, False)
        if action == "search":
            import rbxvault
            q, kind = str(a.get("query") or "").strip(), str(a.get("kind") or "").strip().lower()
            if not q:
                return result("search needs a query: the task in plain words.", False)
            if kind not in ("", "game", "plain"):
                return result("kind must be game or plain.", False)
            return result(rbxvault.skills_answer(q, _search_k(a), kind), True, False)
        if action == "load":
            return _load(a.get("name"), a.get("names"), a, "rbx_skill")
        if action == "read":
            name = _canonical(str(a.get("name") or "").strip())
            res = result(rbxskills.read_file(name, str(a.get("path") or ""), project), True, False)
            _note_read([name], project)
            return res
        if action == "patch":
            if _role():
                return result("Only a chat the user is talking to changes skills; tell your Lead what you learned.", False)
            import rbxlearn
            skill = _canonical(str(a.get("skill") or a.get("name") or "").strip())
            if not skill:
                return result("Give 'skill' (its name as listed), 'old' (the exact text to change) and 'new'.", False)
            by, chat = rbxlearn.ai_by()
            out = rbxskills.patch_skill(skill, a.get("old"), a.get("new"), by, READ_SKILLS, project, chat=chat)
            if not out["ok"]:
                return result(out["why"], False)
            return result("Skill '%s' patched: %s.%s" % (skill, out["path"], rbxlearn.flagged_text(out.get("flag") or [])), True, False)
        if action == "save":
            if _role():
                return result("Only a chat the user is talking to saves skills; tell your Lead what you learned.", False)
            import rbxlearn
            with rbxlearn.watching([(rbxskills, "_write_text")]) as seen:
                out = rbxskills.save_skill(a.get("name"), a.get("description"), a.get("text"), a.get("category"), _is_true(a, "replace"))
            said = "Skill '%s' saved in %s%s: %s." % (out["name"], out["category"], " (a new category)" if out["made"] else "", out["path"])
            if out["why"]:
                said += " (%s It went where it fits best instead.)" % out["why"]
            return _recorded(result(said, True, False), seen)
    except (LookupError, OSError, ValueError, KitError) as e:
        return result(str(e), False)
    return result("Unknown action '%s': use list, search, load, read, save or patch." % action, False)

def t_guide(a): return _load(a.get("topic"), a.get("topics"), a, "rbx_guide")

def _framed(topic, text):
    import rbxskills
    head, _, sub = topic.partition("/")
    s = None if _is_kit(head) else _lib_entry(head)
    if s is None:
        return "=" * 20 + " GUIDE: " + topic + " " + "=" * 20 + "\n\n" + text, True
    lead = rbxskills.load_head(s) + ("\nThis part: its reference file `%s`" % sub if sub else "")
    return lead + "\n\n---\n\n" + text + rbxskills.LOAD_TAIL, False

def _load(name, names, a, tool):
    res = _loaded(name, names, a, tool)
    if not res.get("isError"):
        _note_read([name] + (names if isinstance(names, list) else []), _project())
    return res

def _loaded(name, names, a, tool):
    wanted = [str(t).strip().lower() for t in (names if isinstance(names, list) else [])]
    if name:
        wanted.insert(0, str(name).strip().lower())
    wanted = list(dict.fromkeys(_canonical(t) for t in wanted if t))
    missing = (". Call rbx_guide with no arguments to list the topics." if tool == "rbx_guide"
               else ". Call rbx_skill with action 'list' (or 'search') to find one.")
    if not wanted:
        if tool == "rbx_skill":
            return result("Give 'name' (or several in 'names'): the skill to load" + missing, False)
        return result("\n".join(["Guide topics (call rbx_guide with one, or several in `topics`):"]
                                + ["- %s: %s" % (k, v[1]) for k, v in KIT_GUIDES.items()]), True, False)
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
    whole, outline, cap = _is_true(a, "whole"), _is_true(a, "outline"), _guide_cap()
    out, unknown, left, size, any_kit = [], [], [], len(PREFACE.encode("utf-8")), False
    for topic in wanted:
        text = guide_text(topic, whole, outline and not (topic in ALWAYS_WHOLE and len(wanted) > 1))
        if text is None:
            unknown.append(topic)
            continue
        part, kit = _framed(topic, text)
        n = len(part.encode("utf-8")) + 2
        if out and (left or size + n > cap):
            left.append(topic)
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


# ------------------------------------------------------------------- tools
def t_doctor(a):
    return result(run_rbx(["doctor"], timeout=120)[1], True, False)

def t_snippet(a):
    import rbxstudio
    if rbxstudio.studio_off():
        return result(rbxstudio.STUDIO_OFF, False)
    folder = os.path.join(KIT, "studio")
    names = sorted(f[:-4] for f in os.listdir(folder) if f.endswith(".lua"))
    name = (a.get("name") or "").replace(".lua", "")
    if name not in names:
        lines = []
        for n in names:
            with open(os.path.join(folder, n + ".lua"), encoding="utf-8") as f:
                first = f.readline().strip()
            lines.append("- %s%s" % (n, ": " + first.lstrip("- ").rstrip(".") if first.startswith("--") else ""))
        return result("Studio snippets:\n" + "\n".join(lines) + "\nCall rbx_studio_snippet with one of these names.", True, False)
    return result(rbxpaths.slurp(os.path.join(folder, name + ".lua")), True, False)

def _opt_int(a, key):
    """An optional whole-number argument: (value, None), or (None, a clean message) for bad input."""
    raw = a.get(key)
    if raw is None or raw == "":
        return None, None
    try:
        return int(raw), None
    except (TypeError, ValueError):
        return None, "'%s' must be a whole number." % key

def t_blender(a):
    code = a.get("code")
    if not code:
        return result("Give 'code': Python to run in Blender. `bpy` and the `rbx` helpers are available; set `result = {...}` to return values.", False)
    timeout, bad = _opt_int(a, "timeout")
    if bad:
        return result(bad, False)
    args = ["blender", "--script", "-"]
    if a.get("file"):
        args.append("--file=" + str(a["file"]))
    elif a.get("model"):
        if rbxpaths.plain_name(a["model"], "") != str(a["model"]):
            return result("'model' must be a plain model name, not a path.", False)
        args.append("--model=" + str(a["model"]))
    if rbxpaths.truthy(a.get("nosave")):
        args.append("--nosave")
    return _rbx(args, stdin=code, timeout=max(1, timeout or 600))

def t_texture(a):
    import tempfile
    code = a.get("code")
    if not isinstance(code, str) or not code:
        return result("Give 'code': Python that calls rbx.draw_texture / rbx.draw_flipbook.", False)
    script = None
    try:
        with tempfile.NamedTemporaryFile("w", suffix=".py", delete=False, encoding="utf-8") as f:
            script = f.name
            f.write(code)
        args = ["tex", "--script", script] + (["--folder=" + str(a["folder"])] if a.get("folder") else []) + (["--nopreview"] if rbxpaths.truthy(a.get("no_preview")) else [])
        return _rbx(args, timeout=600)
    finally:
        if script:
            rm_quiet(script)

def t_check_images(a):
    paths = a.get("paths") or []
    if not paths:
        return result("Give 'paths': a list of PNG files to check.", False)
    return _rbx(["sheet"] + (["--nopreview"] if rbxpaths.truthy(a.get("no_preview")) else []) + ["--"] + [str(p) for p in paths])

def t_icon(a):
    if not a.get("screenshot") or not a.get("name"):
        return result("Give 'screenshot' (the icon-booth capture file) and 'name'.", False)
    size, bad = _opt_int(a, "size")
    if bad:
        return result(bad, False)
    args = (["icon", "--name=" + str(a["name"])] + (["--folder=" + str(a["folder"])] if a.get("folder") else [])
            + (["--size=%d" % max(1, size)] if size else []) + ["--", str(a["screenshot"])])
    return _rbx(args)

def t_image(a):
    import rbximage
    try:
        return result(json.dumps(rbximage.run(a.get("action"), a), indent=1, ensure_ascii=False))
    except KitError as e:
        return result(str(e), False)

def t_video(a):
    if not a.get("path"):
        return result("Give 'path' to a video file.", False)
    action = a.get("action") or "frames"
    args = ["video", action] + (["--%s=%s" % (k, a[k]) for k in ("start", "end", "count") if a.get(k) is not None] if action == "frames" else [])
    return _rbx(args + ["--", str(a["path"])])

def t_animation(a):
    if not a.get("json"):
        return result("Give 'json': the file written by rbx.bake_animation.", False)
    return _rbx(["anim", "--", str(a["json"])], with_images=False)

def t_gen(a):
    if not a.get("prompt"):
        return result("Give 'prompt': what the texture shows.", False)
    size, bad = _opt_int(a, "size")
    if bad:
        return result(bad, False)
    args = (["gen", "--kind=" + str(a.get("kind") or "surface")]
            + ["--%s=%s" % (k, a[k]) for k in ("name", "folder", "reference", "model") if a.get(k)]
            + (["--from-image=" + str(a["from_image"])] if a.get("from_image") else [])
            + (["--size=%d" % max(1, size)] if size else [])
            + (["--seamless=" + ("yes" if rbxpaths.truthy(a["seamless"]) else "no")] if a.get("seamless") is not None else []))
    return _rbx(args + ["--", str(a["prompt"])], timeout=720)

def t_package(a):
    return _rbx(["package"], with_images=False)

def t_lock(a):
    from rbxpaths import WORK
    me = os.environ.get("RBXKIT_AGENT_ID") or "pid-%d" % os.getppid()
    name, path = os.environ.get("RBXKIT_AGENT_NAME") or me, os.path.join(WORK, "studio.lock")
    os.makedirs(WORK, exist_ok=True)
    read_lock = lambda p: h if isinstance(h := rbxpaths.read_json(p), dict) else None
    held_now = lambda: h if (h := read_lock(path)) and isinstance(h.get("since"), (int, float)) and time.time() - h["since"] <= 900 else None
    ours = lambda p: bool((h := read_lock(p)) and h.get("owner") == me)

    def may_go(p):
        held = read_lock(p)
        if held is None:
            try:
                return time.time() - os.stat(p).st_mtime > 5
            except OSError:
                return False
        return not isinstance(held.get("since"), (int, float)) or time.time() - held["since"] > 900

    def turn(is_ours, rewrite=None):
        for _ in range(20):
            if not os.path.exists(path):
                return False
            if rbxpaths.break_lock_if(path, is_ours, rewrite):
                return True
            if not ours(path):
                return False
            time.sleep(0.05)
        return False

    action, held = (a.get("action") or "status").lower(), held_now()
    if action == "acquire":
        for _ in range(3):
            if held and held.get("owner") != me:
                return result('BUSY: held by "%s" for %d seconds. Do work that does not need Studio\'s playtest or camera, then try again.'
                              % (held.get("name"), time.time() - held["since"]), True, False)
            try:
                payload = {"owner": me, "name": name, "since": time.time()}
                if held:
                    if not turn(ours, json.dumps(payload)):
                        held = held_now()
                        continue
                else:
                    if os.path.exists(path):
                        rbxpaths.break_lock_if(path, may_go)
                    with os.fdopen(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY), "w", encoding="utf-8") as f:
                        json.dump(payload, f)
                return result("ACQUIRED. Release it as soon as you finish.", True, False)
            except FileExistsError:
                time.sleep(0.1)
                held = held_now()
        return result("BUSY: another agent is taking it. Try again in a moment.", True, False)
    if action == "release":
        if held and held.get("owner") == me:
            turn(ours)
            return result("RELEASED.", True, False)
        return result("You did not hold the lock.", True, False)
    return result("FREE." if not held else 'Held by "%s" for %d seconds.' % (held.get("name"), time.time() - held["since"]), True, False)

def _direct(run, *args):
    try:
        return result(run(*args), True, False)
    except KitError as e:
        return result(str(e), False)

def _mod_tool(mod_name, default_action):
    return lambda a: _direct(__import__(mod_name).run, default_action(a) if callable(default_action) else (a.get("action") or default_action), a)

PROJECT_ACTIONS = ("info", "export_scripts", "checkpoint", "changes", "restore_scripts")
LEDGER_VAULT_ACTIONS = ("note", "forget", "rule_edit")
t_market = _mod_tool("rbxmarket", lambda a: a.get("action") or ("details" if a.get("universe_ids") else "search"))
t_research = _mod_tool("rbxresearch", "snapshot")
t_board = _mod_tool("rbxboard", "list")

def t_project(a):
    import rbxproject
    action = str(a.get("action") or "info").lower()
    if action not in PROJECT_ACTIONS:
        return result("Unknown action '%s'. Use %s." % (action[:40], ", ".join(PROJECT_ACTIONS)), False)
    return _direct(rbxproject.run, action, a)

def t_economy(a):
    import rbxeconomy
    if a.get("example"):
        return result("Example inputs for `config`, one per mode:\n" + json.dumps(rbxeconomy.EXAMPLES, indent=1)
                      + "\n\nAll the fields are described here:\n" + rbxeconomy.__doc__.split("PROGRESSION", 1)[1], True, False)
    cfg = a.get("config")
    if cfg is None and ("upgrades" in a or "items" in a):
        cfg = a
    if cfg is None:
        return result("Give 'config': one object describing the economy (income, upgrades, ...) or the drop table "
                      '(mode "drops", items). Call with example true to see both shapes.', False)
    return _direct(rbxeconomy.run, cfg)

def t_vault(a):
    import rbxvault
    action = a.get("action") or "search"
    if action == "profile":
        return _vault_profile(a)
    if action not in LEDGER_VAULT_ACTIONS:
        return _direct(rbxvault.run, action, a)
    import rbxlearn, rbxnotes
    with rbxlearn.watching([(rbxnotes, "_atomic_write")]) as seen:
        if action == "forget":
            gone = _forget_target(rbxnotes, a)
            if gone:
                seen[os.path.abspath(gone)] = rbxlearn._read(gone)
        res = _direct(rbxvault.run, action, a)
    return _recorded(res, seen)

def _vault_profile(a):
    import rbxlearn, rbxnotes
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
    return result(msg + (rbxlearn.flagged_text(out["flag"]) if out.get("flag") else ""), True, False)

def _forget_target(rbxnotes, a):
    try:
        project, want = rbxnotes.project_dir(), " ".join(str(a.get("title") or "").split()).casefold()
        hit = [p for t, p in rbxnotes.note_files(rbxnotes.folder(rbxnotes.scope_arg(a, project), project)) if t.casefold() == want]
        return hit[0] if want and len(hit) == 1 else None
    except (KitError, OSError):
        return None

def _recorded(res, seen):
    try:
        import rbxlearn
        flags = rbxlearn.record_watched(seen, *rbxlearn.ai_by())
    except Exception:
        return res
    if flags and not res.get("isError") and res.get("content"):
        res["content"][0]["text"] += rbxlearn.flagged_text(flags)
    return res

def t_codemap(a):
    out, project = os.environ.get("FRIDAE_CODEMAP", "").strip(), os.environ.get("RBXKIT_PROJECT", "").strip()
    what, text = a.get("action") or "query", (a.get("question") or a.get("name") or "").strip()
    if what != "report" and not text:
        return result("Give 'question' (query) or 'name' (explain, path, affected).", False)
    budget, bad = _opt_int(a, "budget")
    if bad:
        return result(bad, False)
    if what not in ("query", "explain", "path", "affected", "report"):
        return result("Unknown code map action.", False)
    if what == "path" and not (a.get("to") or "").strip():
        return result("path needs a second name in 'to'.", False)
    if not out or not project or not os.path.isdir(project):
        return result("This chat has no project folder on this computer, so it has no code map.", False)
    # The CLI serializes builds and reuses an unchanged graph. With no background
    # watcher, a graph on disk alone says nothing about the latest checkout.
    ok, said = run_rbx(["codemap", "build", "--project=" + project, "--out=" + out], timeout=300)
    if not ok:
        return result("The code map could not be built. " + said[-400:], False)
    args = ["codemap", "ask", "--out=" + out, "--what=" + what, "--text=" + text]
    if what == "path":
        args.append("--to=" + a["to"].strip())
    if budget:
        args.append("--budget=%d" % max(300, min(budget, 8000)))
    return _rbx(args, timeout=120, with_images=False)


# ------------------------------------------------------------ promo tool
PROMO_SYNC_SECONDS, PROMO_JOB_WAIT_SECONDS, PROMO_JOB_READ_TTL, PROMO_JOB_KEEP = 60, 45, 300, 3600
_JOBS, _JOBS_LOCK = {}, threading.Lock()

def _promo_wait(seconds):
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
            if j["finished"] and now - (j["read"] or j["finished"]) > (PROMO_JOB_READ_TTL if j["read"] else PROMO_JOB_KEEP):
                del _JOBS[jid]

def _start_promo_job(fn, args, identity=None):
    import uuid
    job = {"id": uuid.uuid4().hex, "progress": 0.0, "result": None, "error": None, "finished": None, "read": None}
    def work():
        try:
            job["result"] = fn(args, lambda x: job.__setitem__("progress", x))
        except _promo_expected_errors() as e:
            job["error"] = e
        except Exception as e:
            job["error"] = RuntimeError("%s: %s" % (type(e).__name__, e))
        job["finished"] = time.time()
    job["thread"] = threading.Thread(target=work, daemon=True)
    with _JOBS_LOCK:
        if identity is not None:
            for existing in _JOBS.values():
                if existing.get("identity") == identity and existing["finished"] is None:
                    return existing
            job["identity"] = identity
        _JOBS[job["id"]] = job
        job["thread"].start()
    return job

def _job_reply(job):
    if job["finished"] is None:
        return result(_promo_text({"job": job["id"], "state": "running", "progress": round(job["progress"], 3),
                                   "next": "Still running. Call rbx_promo again with action 'job' and this id (each call waits up to %d s)." % _promo_wait(PROMO_JOB_WAIT_SECONDS)}), True, False)
    job["read"] = time.time()
    return _promo_failure(job["error"]) if job["error"] is not None else result(_promo_text(job["result"]))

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
        job["thread"].join(_promo_wait(PROMO_JOB_WAIT_SECONDS))
        return _job_reply(job)
    if action == "install":
        return result("The app installs the promo engine: ask the user to open Setup and press Install on the Promo engine row.", False)
    fn = tool.ACTIONS.get(action)
    if fn is None:
        return result("Unknown action '%s'. Actions: %s, job." % (action, ", ".join(tool.ACTIONS)), False)
    if action in tool.NEEDS_ENGINE:
        caramel_voice = action == "voice" and str(a.get("voice") or "").strip().lower().startswith("caramel-2")
        if not caramel_voice:
            st = engine.status()
            if not st["ready"]:
                return result("The promo engine is not installed. Install the promo engine in Setup (about %s MB; it continues if "
                              "interrupted). Missing parts: %s." % (st["download_mb"], ", ".join(st["missing"])), False)
    args = {k: a.get(k) for k in (
        "paths", "path", "recipe", "text", "voice", "tone", "seed", "best_of", "out", "layout", "lang",
        "name", "prompt", "duration_seconds", "references", "guide_id", "lesson", "rules", "saved_from",
        "platform", "account", "accounts", "publish_at", "short_id", "title", "caption", "chat_id", "video_url", "tiktok_mode", "id",
    )}
    try:
        if action in ("explainer", "production", "production_cancel"):
            from rbxpromo import director
            if action != "explainer":
                return result(_promo_text(fn(a)))
            request = director.prepare(a)
            key = (request["production_id"], request["revision"], request["stage"])
            job = _start_promo_job(director.execute, request, key)
            return result(_promo_text(dict(request, job=job["id"], state="running",
                        next="Poll action job with id. After restart use production with production_id and revision.")), True, False)
        if action in ("render","music","sound_effect"):
            job = _start_promo_job(fn, args)
            job["thread"].join(_promo_wait(PROMO_SYNC_SECONDS))
            if job["finished"] is None:
                return result(_promo_text({"job": job["id"], "state": "running", "progress": round(job["progress"], 3),
                                           "next": "This job is still running. Call rbx_promo with action 'job' and this id to see progress and, when done, the result."}), True, False)
            return _job_reply(job)
        data = fn(args, None)
        if action == "styles":
            res = result(_promo_text(data), True, False)
            res["content"].append(_image(data["sheet"]))
            note_pictures([data["sheet"]])
            return res
        return result(_promo_text(data))
    except _promo_expected_errors() as e:
        return _promo_failure(e)


# -------------------------------------------------------------- long calls
BUDGET_SLACK, KILL_GRACE, JOB_LIFE, LIFE_MARGIN = 2.0, 0.3, 900.0, 20.0
JOB_ENV, REAPER_ENV, STILL = "RBXKIT_JOB_CHILD", "RBXKIT_JOB_REAPER", "NOT FINISHED YET"
OWN_LIMIT = {"rbx_doctor": 120, "rbx_texture": 600, "rbx_check_images": 600, "rbx_icon": 600, "rbx_video": 600,
             "rbx_animation": 600, "rbx_vfx_package": 600, "rbx_generate_texture": 720, "rbx_image": 600}
INLINE = ("rbx_guide", "rbx_skill", "rbx_studio_snippet", "rbx_studio_lock", "rbx_board")
PROMO_INLINE = (None, "", "job", "render", "music", "sound_effect", "install", "explainer", "production", "production_cancel")
BESIDE = {"rbx_market": "reads Roblox's public web APIs and writes no file",
          "rbx_research": "reads the public charts and writes no file",
          "rbx_economy": "a calculation on its own arguments; writes no file",
          "rbx_doctor": "looks for installed programs; writes no file"}
_LONG, _LONG_LOCK = {}, threading.RLock()
_LANE_TURN = threading.Condition(_LONG_LOCK)
_INLINE_LOCK, _NOTES_LOCK = threading.Lock(), threading.Lock()
_REAPER, _WATCHING, _GIVEN_UP, _NO_ANSWER, _END_PIPE = None, False, set(), object(), None

def _budget():
    try:
        b = float(os.environ.get("RBXKIT_CALL_BUDGET") or 0)
        return b if b > 0 else None
    except ValueError:
        return None

def _job_life(tool, args):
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
    return tool in BESIDE or (tool == "rbx_test_slow" and bool(args.get("beside")))

class _Job:
    def __init__(self, tool, args):
        import secrets
        self.name, self.tool, self.args = "job-" + secrets.token_hex(6), tool, args
        self.queued, self.life = not _beside(tool, args), _job_life(tool, args)
        self.began, self.noted = time.monotonic(), time.time()
        self.state = "queued" if self.queued else "running"
        self.proc = self.started = self.result = None
        self.closing = self.cancelled = self.expired = False
        self.pictures, self.gate, self.done = [], threading.Lock(), threading.Event()

def _note_job(line):
    where = os.environ.get("FRIDAE_TOOL_JOBS")
    if where:
        with contextlib.suppress(OSError), _NOTES_LOCK:
            os.makedirs(os.path.dirname(where), exist_ok=True)
            with open(where, "a", encoding="utf-8") as f:
                if os.name != "nt":
                    fcntl.flock(f.fileno(), fcntl.LOCK_EX)
                f.write(json.dumps(line) + "\n")

def _read_turn_events(path, offset=0):
    try:
        with open(path, "rb") as f:
            locked = False
            if fcntl is not None:
                with contextlib.suppress(OSError):
                    fcntl.flock(f.fileno(), fcntl.LOCK_SH)
                    locked = True
            try:
                size = os.fstat(f.fileno()).st_size
                if size == 0:
                    return [], 0
                # A replaced or truncated file restarts from the beginning; otherwise read only what is new since
                # `offset`, so long jobs do not re-parse the whole (growing) file every 200 ms.
                if size < offset:
                    offset = 0
                f.seek(offset)
                data = f.read()
            finally:
                if locked:
                    with contextlib.suppress(OSError):
                        fcntl.flock(f.fileno(), fcntl.LOCK_UN)
    except OSError:
        return [], offset
    end = data.rfind(b"\n")
    if end < 0:
        return [], offset
    chunk, out = data[:end + 1], []
    for raw in chunk.splitlines():
        try:
            line = json.loads(raw.decode("utf-8"))
        except ValueError:
            continue
        if isinstance(line, dict) and line.get("turn") == "ended" and isinstance(line.get("at"), (int, float)):
            out.append(line["at"])
    return out, offset + len(chunk)

def _watch_turns(path):
    seen_vals, offset = _read_turn_events(path, 0)
    seen = set(seen_vals)
    while True:
        with _LANE_TURN:
            while not _LONG:
                _LANE_TURN.wait()
            _LANE_TURN.wait(timeout=0.2)
        evs, offset = _read_turn_events(path, offset)
        for at in evs:
            if at not in seen:
                seen.add(at)
                with _LONG_LOCK:
                    jobs = [j for j in _LONG.values() if j.noted <= at]
                _note_job({"dropped": _end_jobs(jobs), "at": at})

def _reaper_tell(sign, pid):
    import subprocess
    global _REAPER
    if os.name != "posix":
        return
    with _LONG_LOCK:
        for _ in range(2):
            try:
                if _REAPER is None:
                    _REAPER = subprocess.Popen(mcp_command(), stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                                               env=dict(os.environ, **{REAPER_ENV: "1"}))
                _REAPER.stdin.write(("%s%d\n" % (sign, pid)).encode("ascii"))
                _REAPER.stdin.flush()
                return
            except OSError:
                dead, _REAPER = _REAPER, None
                if dead is not None:
                    with contextlib.suppress(OSError, subprocess.SubprocessError):
                        dead.kill()
                        dead.wait(timeout=5)

def _reaper_main():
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
        with contextlib.suppress(OSError):
            os.killpg(g, signal.SIGKILL)

def _signal_group(proc, sig):
    import subprocess
    import signal
    with contextlib.suppress(OSError):
        if os.name == "posix":
            os.killpg(proc.pid, getattr(signal, sig))
        elif sig == "SIGKILL":
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True, creationflags=no_window())

def _group_has_others(proc):
    import subprocess
    if os.name != "posix":
        return False
    try:
        out = subprocess.run(["ps", "-A", "-o", "pid=,pgid=,stat="], capture_output=True, text=True, timeout=10).stdout
    except (OSError, subprocess.SubprocessError):
        return True
    pid = str(proc.pid)
    return any(len(f) >= 3 and f[1] == pid and f[0] != pid and not f[2].startswith("Z")
               for f in (line.split() for line in out.splitlines()))

def _end_group_locked(job):
    p = job.proc
    if p is not None and p.returncode is None:
        _signal_group(p, "SIGTERM")
        time.sleep(KILL_GRACE)
        _signal_group(p, "SIGKILL")

def _end_jobs(jobs):
    with _LONG_LOCK:
        for j in jobs:
            j.cancelled = True
            _LONG.pop(j.name, None)
        _LANE_TURN.notify_all()
    for j in jobs:
        with j.gate:
            _end_group_locked(j)
    return [j.name for j in jobs]

def _end_renders():
    renderer = sys.modules.get("rbxpromo.studio_render")  # nothing is rendering when it was never loaded
    if renderer is not None:
        renderer.shutdown()

def _drop_all():
    _end_renders()
    with _LONG_LOCK:
        jobs = list(_LONG.values())
    return _end_jobs(jobs)

def _lane_ahead(job):
    before = None
    for j in _LONG.values():
        if j is job:
            return before
        if j.queued and not j.done.is_set():
            before = j
    return before

def _expire(job):
    with job.gate:
        if not (job.done.is_set() or job.cancelled or job.closing):
            job.expired = True
            _end_group_locked(job)

def _run_job(job):
    import subprocess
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
            job.state, job.started = "running", time.monotonic()
        _reaper_tell("+", p.pid)
        timer = threading.Timer(job.life, _expire, (job,))
        timer.daemon = True
        timer.start()
        with contextlib.suppress(OSError):
            p.stdin.write(json.dumps({"name": job.tool, "arguments": job.args}).encode("utf-8"))
            p.stdin.close()
        out = p.stdout.read()
        timer.cancel()
        with job.gate:
            job.closing = not job.expired
            if job.cancelled or job.expired or _group_has_others(p):
                _signal_group(p, "SIGTERM")
                if _group_has_others(p):
                    time.sleep(KILL_GRACE)
                _signal_group(p, "SIGKILL")
            p.wait()
            expired = job.expired
        _reaper_tell("-", p.pid)
        if expired:
            job.result = result(
                "%s was ended: it ran for %d seconds, longer than a job may (%d seconds for this one). "
                "Everything it started was ended with it and it has no result. Do not wait for it again; "
                "if the work is still needed, start it again in smaller parts, or tell the user it "
                "could not be finished." % (job.tool, time.monotonic() - job.started, job.life), False)
            return
        try:
            got = json.loads(out.decode("utf-8"))
            job.result, job.pictures = got["result"], got.get("pictures") or []
        except (ValueError, KeyError, TypeError):
            job.result = result("%s ended without a result (exit code %s)." % (job.tool, p.returncode), False)
    except Exception as e:
        job.result = result("%s: %s" % (type(e).__name__, e), False)
        p = job.proc
        if p is not None:
            with contextlib.suppress(OSError, subprocess.SubprocessError), job.gate:
                _end_group_locked(job)
                if p.returncode is None:
                    p.wait(timeout=10)
            _reaper_tell("-", p.pid)
    finally:
        if timer is not None:
            timer.cancel()
        if job.proc is not None and job.proc.stdout is not None:
            with contextlib.suppress(OSError):
                job.proc.stdout.close()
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
    with _LONG_LOCK:
        ahead = _lane_ahead(job) if job.state == "queued" else None
    what = ('%s, as job "%s", has not started. It is queued behind %s (%s), because the rbx tools that make or '
            'change files run one at a time, and it starts by itself when that ends.' % (job.tool, job.name, ahead.name, ahead.tool)
            if ahead is not None else
            '%s is still working as job "%s" (%d seconds so far) and nothing has failed.' % (job.tool, job.name, time.monotonic() - job.began))
    return result('%s. This is not the tool\'s result: %s\n'
                  'The result comes from one call only: rbx_job with action "wait" and job "%s". Call it now, and call it '
                  'again every time it answers %s. Until it returns the result, do not report this work as done or as '
                  'failed, and do not start it again.' % (STILL, what, job.name, STILL), True, False)

def _no_job(name):
    with _LONG_LOCK:
        mine = ", ".join(_LONG) or "none"
    return result('No job "%s" in this chat: do not wait for it again. A job\'s result is given once, and jobs end when '
                  'the turn they were started in ends; start the work again if it is still needed. This chat\'s jobs '
                  'now: %s.' % (name, mine), False)

def _wait_job(job, deadline, call=None):
    while not job.done.wait(min(0.25, max(0.0, deadline - time.monotonic()))):
        if call is not None and call in _GIVEN_UP:
            return _NO_ANSWER
        if time.monotonic() >= deadline:
            return _still_going(job)
    if call is not None and call in _GIVEN_UP:
        return _NO_ANSWER
    with _LONG_LOCK:
        if _LONG.pop(job.name, None) is None:
            return _no_job(job.name)
    for paths in job.pictures:
        note_pictures(paths)
    _note_job({"job": job.name, "at": "collected"})
    return job.result

def t_job(a, deadline, call=None):
    action, name = (a.get("action") or "wait").lower(), str(a.get("job") or a.get("id") or "").strip()
    with _LONG_LOCK:
        jobs, job = list(_LONG.values()), _LONG.get(name)
        if job is None and not name and len(jobs) == 1 and action in ("wait", "cancel"):
            job = jobs[0]
        if action == "list":
            if not jobs:
                return result("No jobs are running in this chat.", True, False)
            lines = []
            for j in jobs:
                ahead = _lane_ahead(j) if j.state == "queued" else None
                state = ("queued behind %s" % ahead.name if ahead is not None
                         else 'finished: collect its result with action "wait"' if j.done.is_set()
                         else "working, %d seconds so far" % (time.monotonic() - j.began))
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
    import subprocess
    try:
        return fn(args)
    except subprocess.TimeoutExpired:
        return result("The command timed out.", False)
    except Exception as e:
        return result("%s: %s" % (type(e).__name__, e), False)

def _budgeted(name, fn, args, deadline, call=None, placed=None):
    as_job = not (name == "rbx_job" or name in INLINE
                  or (name == "rbx_promo" and args.get("action") in PROMO_INLINE))
    if placed is not None and not as_job:
        placed.set()
    if name == "rbx_job":
        return _run_tool(lambda a: t_job(a, deadline, call), args)
    if name in INLINE:
        with _INLINE_LOCK:
            return _run_tool(fn, args)
    if name == "rbx_promo" and args.get("action") in PROMO_INLINE:
        return _run_tool(fn, args)
    job = _start_job(name, args)
    if placed is not None:
        placed.set()
    return _wait_job(job, deadline, call)

def _redirect_stdout():
    out = os.fdopen(os.dup(1), "wb")
    sys.stdout.flush()
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    return out

def _job_main():
    global _CAPTURED
    os.environ.pop(JOB_ENV, None)
    out = _redirect_stdout()
    req = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    _CAPTURED = []
    res = _run_tool(_handler(req["name"]), req.get("arguments") or {})
    out.write(json.dumps({"result": res, "pictures": _CAPTURED}).encode("utf-8"))
    out.flush()

def _tiny_png(rgb, size=16):
    import struct, zlib
    rows = b"".join(b"\x00" + bytes(rgb) * size for _ in range(size))
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")

def t_test_slow(a):
    import hashlib, subprocess
    from rbxpaths import WORK
    word = re.sub(r"[^a-z0-9]", "", str(a.get("word") or "done").lower()) or "done"
    seconds = float(a.get("seconds") or 0)
    def log(what):
        if a.get("log"):
            with open(a["log"], "a", encoding="utf-8") as f:
                f.write("%s:%s\n" % (what, word))
    log("start")
    if a.get("child_pidfile"):
        cmd = ([sys.executable, "-c", "import time; time.sleep(300)"] if os.name == "nt"
               else ["/bin/sh", "-c", 'trap "" TERM; while :; do sleep 600; done'])
        p = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=no_window())
        rbxpaths.write_atomic(a["child_pidfile"], str(p.pid))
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


# --------------------------------------------------------------- tool schemas
def schema(props, required=()):
    return {"type": "object", "properties": props, "required": list(required)}

def _p(t="string", desc=None, **kw):
    return {"type": t, **({"description": desc} if desc else {}), **kw}

S = {"type": "string"}
_s = lambda desc=None: _p("string", desc)
_b = lambda desc=None: _p("boolean", desc)
_i = lambda desc=None: _p("integer", desc)
_n = lambda desc=None: _p("number", desc)
_e = lambda vals, desc=None: _p("string", desc, enum=vals)
_a = lambda desc=None, items=S: _p("array", desc, items=items)

JOB_TOOL = (
    "rbx_job",
    "Pick up work that one of the rbx tools is still doing. A tool that needs longer than one call may take "
    "answers NOT FINISHED YET with a job name instead of its result. Action 'wait' (job) then returns that tool's "
    "real result, text and pictures, or NOT FINISHED YET again: call it again until the result comes. 'list' shows "
    "this chat's jobs; 'cancel' (job) ends one and everything it started. A result is given once, and jobs end "
    "when the turn ends.",
    schema({"action": _e(["wait", "list", "cancel"]),
            "job": _s("wait, cancel: the job name from the NOT FINISHED YET answer")}, ["action"]),
    None,
)
TEST_TOOL = (
    "rbx_test_slow",
    "A stand-in for a slow tool, present in test runs only: it works for `seconds`, then returns one "
    "line with a result word in it and one small picture.",
    schema({"seconds": _n(), "word": S}, ["seconds"]),
    t_test_slow,
)
LOOSE_ARGUMENTS = frozenset({"rbx_economy"})

def _extra_tools():
    return ([JOB_TOOL] if _budget() is not None else []) + ([TEST_TOOL] if os.environ.get("RBXKIT_TEST_TOOLS") == "1" else [])

def clean_arguments(name, args):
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
    return HANDLERS.get(name) or next((f or t_job for n, _, _, f in _extra_tools() if n == name), None)

TOOLS = [
    ("rbx_codemap",
     "Only when the user requests a code map, build or update it from project files. Shows files, "
     "functions and what calls or uses what (in a Roblox game also which script require()s which module, and which "
     "scripts fire and answer each RemoteEvent and RemoteFunction, listed as '<name> (remote)'). It names "
     "the files and line numbers to read. 'query' (question: plain words, e.g. 'where is the "
     "throw power worked out') returns the matching functions and files with their neighbours; 'explain' (name: a "
     "file, function or remote) shows one thing and everything connected to it; 'path' (name, to) the chain linking "
     "two things; 'affected' (name) what may break if it changes; 'report' the map's overview (main parts, most "
     "connected files). Each result gives src= (file) and loc= (line) to open. A truncated answer says how to narrow it.",
     schema({"action": _e(["query", "explain", "path", "affected", "report"]),
             "question": _s("query: what you are looking for, in plain words"),
             "name": _s("explain/path/affected: a file (ThrowMath.luau), function (powerFactor) or remote (Throw)"),
             "to": _s("path: the second thing"),
             "budget": _i("query: about how many tokens the answer may use (default 1500)")}, ["action"]), t_codemap),
    ("rbx_guide",
     "Read rbxkit guides that must be read in full (always 'workflow'), or one section of a guide. A guide over 12 KB "
     "comes as its opening plus a list of its sections with sizes (except workflow, studio, critic, producer, game-bible, "
     "which always come whole): then ask for the sections the task needs with `section`. For anything else, look it up "
     "with rbx_vault (shelf guides) and read only the sections that apply. One answer holds about 30 KB at most for a "
     "helper agent (120 KB for a chat): topics left out are named. With no arguments, lists the topics. Guides are skills: "
     "this is rbx_skill action 'load' under its old name.",
     schema({"topics": _a("Guide names: workflow, playtest, ui-design, ui-helpers, ui-audit, sim-ui, vfx, vfx-basics, tester, web-to-roblox, "
                          "emil-design-eng, motion-design, redesign-skill, reference-design-contract, soft-skill, minimalist-skill, brutalist-skill, "
                          "and the Roblox subject guides (roblox-luau, roblox-architecture, roblox-security, roblox-networking, roblox-data-stores, "
                          "roblox-ui, roblox-world-building, ...). Call with no arguments for the full list"),
             "topic": _s("A single guide name (same as one entry in topics)"),
             "section": _s("Heading words: return only that section of the guide in `topic` (or the first of `topics`)"),
             "whole": _b("true returns large guides in full instead of their outline"),
             "outline": _b("true returns each guide's outline (opening, rules sections in full, section table) whatever its size")}), t_guide),
    ("rbx_skill",
     "Manage skills across AIs: 'list', 'search' (query, kind game|plain), 'load' (name/names, optional section/whole/outline), 'read' (name, path), 'save' (name, description, text, category, replace), 'patch' (skill, old, new). " + _CATEGORY_HINT,
     schema({"action": _e(["list", "search", "load", "read", "save", "patch"]),
             "skill": _s("patch: the skill's name as listed (load or read it first)"),
             "old": _s("patch: the exact text in the skill to change, occurring once"),
             "new": _s("patch: the text to put in its place"),
             "description": _s("save: what the skill is for and when to use it, one or two sentences"),
             "text": _s("save: the skill's instructions (Markdown)"),
             "category": _s("save: the category it belongs in (see the tool's description); a new one in 1 to 4 plain words when none fits"),
             "replace": _b("save: true rewrites the user's own skill of that name"),
             "name": _s("load, read: the skill's name as listed, such as ui-ux-pro-max, workflow or superpowers:systematic-debugging; load also takes 'skill/reference'"),
             "names": _a("load: several skills in one call"),
             "query": _s("search: the task or problem in plain words"),
             "kind": _e(["game", "plain"], "search: this project's kind; skills that apply only to the other kind are left out"),
             "k": _i("search: results (default 5, at most 10)"),
             "section": _s("load: heading words; return only that section of the skill in `name` (or the first of `names`)"),
             "whole": _b("load: true returns large skills in full instead of their outline"),
             "outline": _b("load: true returns each skill's outline whatever its size"),
             "path": _s("read: a file inside the skill's folder, as 'load' lists it, such as references/quick-reference.md")}, ["action"]), t_skill),
    ("rbx_vault",
     "Search and save persistent memory, notes, rules, profile, and read-only guides: 'search' (query, shelf all|vault|guides|team|game|yours|skills, k), 'read' (title, heading, shelf), 'sections', 'list', 'api', 'note' (text, title, scope game|all, rule, category, replace, supersedes, force), 'notes', 'forget', 'rule_edit', 'profile' (ops), 'upkeep'. " + _CATEGORY_HINT,
     schema({"action": _e(["search", "read", "sections", "list", "api", "note", "notes", "forget", "rule_edit", "profile", "upkeep"]),
             "ops": _a("profile: batch of changes [{op: 'add'|'replace'|'remove', old?, text?}]",
                       items=schema({"op": _e(["add", "replace", "remove"]), "old": S, "text": S}, ["op"])),
             "query": _s("search: the task or bug in plain words"),
             "shelf": _e(["all", "vault", "guides", "team", "game", "yours", "skills"],
                         "search/read/sections: where to look; default all (game only when the chat has a game project)"),
             "text": _s("note: what you were doing, what the user wants instead and why (their words where you can); rule_edit: the rule's new wording, empty to remove it"),
             "scope": _e(["game", "all"], "note/notes/forget/rule_edit: this game, or everything (default game when the chat has a game project)"),
             "rule": _b("note: true adds one House rule (only for a standing preference: 'always', 'never', 'from now on')"),
             "replace": _b("note: true updates the note with exactly this title instead of adding another"),
             "supersedes": _s("note: the exact title of an older note this one replaces (several: separate with ' | '); it is kept and marked, and ranks below"),
             "force": _b("note: true files it even when a near-duplicate exists"),
             "category": _s("note (scope all): the category it belongs in (see the tool's description); a new one in 1 to 4 plain words when none fits"),
             "old": _s("rule_edit: a few words of the rule to change"),
             "k": _i("search: results to return, default 5 (3 for shelf vault), at most 8"),
             "game": _e(["this", "general", "all"], "search: 'this' = only this game's own notes, 'general' = only notes for every game; default all"),
             "kind": _s("search: only these kinds (comma-separated): rule, lesson, taste, reference, guide"),
             "source": _s("search: only these sources (comma-separated): lihfolk, user, agent, community, game, fridae"),
             "since": _s("search: only notes dated on or after this (YYYY, YYYY-MM or YYYY-MM-DD); only notes with a date in their front matter match, undated notes are left out"),
             "count": _i("search: same as k (older name)"),
             "title": _s("read/sections: the title from a search result; note: optional title; forget: the note's title"),
             "heading": _s("read: words from the heading of the one section to read"),
             "folder": _s("list: a folder like '24 Worked Builds'; empty for the top level"),
             "names": _s("api: API names separated by spaces")}, ["action"]), t_vault),
    ("rbx_doctor", "Check that Python libraries, Blender and Roblox Studio are found, and say how to fix what is missing.", schema({}), t_doctor),
    ("rbx_studio_snippet",
     "Get ready-made Luau to run in Roblox Studio through the Studio MCP's execute_luau: Emit and Lightning VFX "
     "modules, vfx_capture, icon_booth, place_model, export_rig, reset_data, vet_asset (check an inserted model's scripts), "
     "perf_capture (frame time, memory, instance budgets), session_recorder (what a playtest was like for the player), "
     "sound_probe (length and loudness of a sound). Each file's header says where to run it. With no name, lists them.",
     schema({"name": S}), t_snippet),
    ("rbx_blender",
     "RUNS THE PYTHON CODE YOU GIVE IT as a program on the user's computer, with full access to it, like a shell "
     "command (so the user is asked first). Runs it in headless Blender against a saved .blend (created if missing). The scene persists between calls; "
     "variables do not. `bpy` and the `rbx` helpers are available (check_model, shot, export_model, import_rig, pose, bake_animation, "
     "vfx_arc, vfx_ring, flipbook, ...). Set `result = {...}` to return values. Renders named in the result come back as images.",
     schema({"code": _s("Python source"), "model": _s("Model name; uses work/models/<name>/<name>.blend"),
             "file": _s("Explicit .blend path instead of model"), "nosave": _b(), "timeout": _i("Seconds, default 600")}, ["code"]), t_blender),
    ("rbx_texture",
     "RUNS THE PYTHON CODE YOU GIVE IT as a program on the user's computer, with full access to it, like a shell "
     "command (so the user is asked first). Draws VFX particle textures and flipbook sheets with numpy. The code calls rbx.draw_texture / rbx.draw_flipbook and the "
     "helpers: tex_coords(size), tex_polar(x, y), tex_noise(size, scale, octaves, seed), tex_cells, tex_sample, tex_curve(points), "
     "tex_stroke(x, y, path, width, start, end), tex_blob(x, y, radius, lumps, roughness, seed), tex_warp, tex_edge(value, at, soft), "
     "tex_ease, ring(x, y, radius, width), glow(x, y, radius, power), flare(x, y, arms). numpy is available as np. "
     "Returns a pixel-level check of each file, a contact sheet image, and a free local Studio preview id.",
     schema({"code": S, "folder": _s("Subfolder of work/vfx, e.g. the effect name"), "no_preview": _b()}, ["code"]), t_texture),
    ("rbx_check_images", "Check PNG textures or flipbook sheets made another way: grid, per-frame coverage, problems, and a contact sheet.",
     schema({"paths": _a(), "no_preview": _b()}, ["paths"]), t_check_images),
    ("rbx_icon", "Cut a transparent icon out of a screenshot of the Studio icon booth (see the 'workflow' guide, Icons).",
     schema({"screenshot": S, "name": S, "folder": S, "size": _i()}, ["screenshot", "name"]), t_icon),
    ("rbx_image",
     "Generate ('generate' on the user's Gemini plan; make a few considered ones; never another game's characters or art) or crop ('keep' with source) a project icon, thumbnail, or artwork at WIDTHxHEIGHT (transparent cuts flat backgrounds; soft smoke, glow, fur, glass less so). rbx_image uploads nothing.",
     schema({"action": _e(["generate", "keep"]),
             "transparent": _b("Cut the subject out onto a transparent background (PNG). Default false"),
             "prompt": _s("generate: what the image shows, in plain words: subject, setting, style, light, mood"),
             "source": _s("keep: full path of the image file to bring in. Read only from the project, this chat's own folder, the app's images, icons, textures, shots, attachments and chat pictures, or the file your own image tool made"),
             "size": _s("WIDTHxHEIGHT in pixels, e.g. 512x512 (icon) or 1920x1080 (thumbnail). generate: default 1024x1024; keep: default the image's own size"),
             "name": _s("File name; saved as .png unless it ends in .jpg"),
             "folder": _s("Folder inside the game's project folder, e.g. store/thumbnails. Default: art")}, ["action"]), t_image),
    ("rbx_video", "Look at a video: action 'info' for metadata, or 'frames' for frames tiled into a sheet (optionally start/end seconds and count).",
     schema({"path": S, "action": _e(["info", "frames"]), "start": _n(), "end": _n(), "count": _i()}, ["path"]), t_video),
    ("rbx_animation", "Turn an animation JSON baked in Blender (rbx.bake_animation) into a Roblox .rbxmx KeyframeSequence to upload.",
     schema({"json": S}, ["json"]), t_animation),
    ("rbx_studio_lock",
     "When several agents share one Studio place: take turns with its single playtest and camera. Call with action "
     "'acquire' before start_stop_play, a VFX capture, the icon booth or a bulk change, and 'release' as soon as you finish. 'status' shows who holds it.",
     schema({"action": _e(["acquire", "release", "status"])}, ["action"]), t_lock),
    ("rbx_generate_texture",
     "Get a generated TEXTURE from Google's Gemini. With the user's Gemini API key it is automatic. Without one, this call shows the "
     "prompt to the user, who makes the image in their own Gemini chat, and WAITS (up to 10 minutes) for them to paste or copy it; "
     "it then returns as normal, so just call it and tell the user first that a prompt is waiting for them. For plain tileable "
     "surfaces on parts, prefer Roblox Studio's free generate_material tool. "
     "kind 'surface' = a seamless tileable material (wood, stone, metal, fabric, ground); 'particle' = one white VFX sprite, returned on "
     "transparency; 'decal' = one isolated mark (scorch, crack, stain) on transparency. ONLY for textures: never for UI, icons, logos, "
     "typography or any graphic design, and never for images containing text. Returns the file, a review image to look at, and a free "
     "local Studio preview id. Nothing is uploaded.",
     schema({"prompt": _s("What the texture shows, e.g. 'weathered oak planks' or 'jagged impact star'"),
             "kind": _e(["surface", "particle", "decal"]), "name": _s("File name without extension"),
             "folder": _s("Subfolder of work/textures"), "size": _i("Pixels per side; default 1024 for surface, 512 otherwise"),
             "seamless": _b("surface only; default true"), "reference": _s("Path to an image whose style to match (API mode only)"),
             "from_image": _s("Path to an image the user already made: process it instead of generating")}, ["prompt"]), t_gen),
    ("rbx_vfx_package", "Build the Emit and Lightning modules into one file staged for Studio, and return the one-line Luau that installs them into ReplicatedStorage.VFX without uploading or pasting source.",
     schema({}), t_package),
    ("rbx_project",
     "The game's project folder: the scripts of the open Studio place as files, with checkpoints in git. Talks to Studio "
     "itself, so script sources never pass through this chat. Actions: 'info' (project folder, PROJECT.md, git branch and recent "
     "checkpoints, the open place); 'export_scripts' (write every Script, LocalScript and ModuleScript to <project>/src with Rojo-style "
     "names; returns counts written, unchanged, removed); 'checkpoint' (export, then commit with `message` if the project is a git "
     "repository, and leave a marker in Studio's undo history; returns the commit and changed files); 'changes' (which scripts in "
     "the place differ from the last export, with line counts; writes nothing); 'restore_scripts' (write script sources from src, "
     "or from `commit`, back into the place, only where they differ; it only REPORTS what would change unless `confirm` is true). "
     "Checkpoints cover SCRIPTS ONLY: parts, UI, terrain and other instances are not saved by this tool (Studio's undo and the "
     "place's version history cover those), and a restored script is not recreated if its instance was deleted. Needs Studio open.",
     schema({"action": _e(["info", "export_scripts", "checkpoint", "changes", "restore_scripts"]),
             "message": _s("checkpoint: a few words saying what this checkpoint is"),
             "commit": _s("restore_scripts: commit to restore from; default is the files now in src"),
             "paths": _a("restore_scripts: only these scripts. Files or folders under src (src/ServerScriptService/Shop.server.luau) or instance paths (ServerScriptService.Shop)"),
             "confirm": _b("restore_scripts: true to really overwrite scripts in the place. Default false: a dry run that lists what would change")}, ["action"]), t_project),
    ("rbx_economy",
     "Simulate a game's numbers before building them. Mode 'progression': give income (per second, or per action with "
     "actions per minute), upgrades (base_cost, growth flat / linear / polynomial / exponential or a list of costs, max_level, effect "
     "add or multiply, optional requires), a buying policy (cheapest, payback, in_order), and optionally a rebirth rule, a session "
     "model and milestones. Returns a purchase timeline, income over time, time to first purchase and to finish, the longest wait and "
     "where it is, and flags: first purchase over a minute, walls (a wait over 3x any before it), runaway inflation, content gone in "
     "under an hour. Mode 'drops': give items with weights or probabilities and optional pity; returns exact odds, expected "
     "attempts per item and for the full set, and p50/p90/p99. It models one player who buys the moment they can afford it, earning "
     "only while playing: a guide to the shape of the curve, not a forecast. Call with example true for the input format.",
     schema({"config": _p("object", "The economy or drop table. Progression: {income: {per_second | per_action, actions_per_minute}, upgrades: [{name, base_cost, growth: {type, rate | step | power}, max_level, effect: {type: add | multiply, amount | factor}}], policy, rebirth, session: {minutes, per_day}, milestones, max_hours}. Drops: {mode: 'drops', items: [{name, weight | probability, pity}], set, trials, seed}"),
             "example": _b("true: return example inputs and the full field list instead of simulating")}), t_economy),
    ("rbx_research",
     "What is working on Roblox right now, from the public charts the website shows a signed-out visitor (nothing is "
     "sent but a random session id). Action 'snapshot': a genre table (players, like ratios, how much of each genre is young games, how "
     "many are in Top Earning and Up-and-Coming), observations worth a second look, new games already charting, and the top 15 of "
     "each main chart. Action 'chart' (chart id, e.g. 'top-earning' or 'trending-in-survival'): one chart in full. Takes about a "
     "minute. Players are a count at this moment; only about the top hundred of each chart are visible.",
     schema({"action": _e(["snapshot", "chart"]), "chart": _s("chart: the chart's id, as listed at the end of a snapshot")}, ["action"]), t_research),
    ("rbx_market",
     "Look up live Roblox experiences from Roblox's public web APIs (no login; only the search words or ids are sent). "
     "Action 'search' (query, limit up to 20) or 'details' (universe_ids). Each result: name, universe id, place id, players now, total "
     "visits, like ratio, created and updated dates, genre, first 200 characters of the description. Sorted by players now. Search "
     "also returns loosely related popular experiences, so read the names. Numbers are a snapshot at the time of the call.",
     schema({"action": _e(["search", "details"]), "query": _s("search: the words to look for, e.g. 'pet simulator'"),
             "limit": _i("search: how many to return, 1 to 20 (default 10)"),
             "universe_ids": _a("details: universe ids (not place ids), up to 50", items=_i())}, ["action"]), t_market),
    ("rbx_board",
     "The project's board (the user sees its needs cards at the end of the project's chat), with columns todo (planned), doing (being worked on now), "
     "needs (something only the user can do or decide) and done. Only for chats that belong to a project. Keep it true: "
     "'add' a card in doing when you start a real piece of work, 'move' it to done when it is finished and checked, add one in "
     "needs for each thing you need from the user (one clear action per card), and add planned work in todo. Action 'list' "
     "shows every card with its id. Titles are short and plain, like a task on a sticky note.",
     schema({"action": _e(["list", "add", "move", "update"]),
             "title": _s("add/update: a few words, e.g. 'Shop menu' or 'Upload the coin sound'"),
             "note": _s("add/update: optional detail, one or two sentences"),
             "column": _e(["todo", "doing", "needs", "done"], "add (default doing) / move"),
             "id": _s("move/update: the card's id from list or add")}, ["action"]), t_board),
    ("rbx_promo",
     "Make, edit, narrate, check and schedule Shorts. Read rbx_guide topic promo. For requested ElevenLabs music or sound_effect, pass prompt, duration_seconds (costs credits). Use audio.music or audio.effects [{path,start,volume}]. Only guide_create when asked. Poll job.",
     schema({"action": _e(["explainer", "production", "production_cancel", "status", "probe", "reference", "voice", "music", "sound_effect", "transcribe", "render", "check", "styles", "job",
                           "guide_list", "guide_create", "guide_learn", "guide_delete", "guide_restore",
                           "connections", "schedule", "scheduled_list", "schedule_cancel", "refresh_stats"]),
             "storyboard": _p("object", "explainer/1 visual plan. Optional audio.music and audio.effects [{path,start,volume}] use saved music and sound_effect files."),
             "stage": _e(["storyboard", "preview", "export"], "explainer stage"),
             "requestId": _s("Unique id per request"),
             "production_id": _s("Production ID"),
             "revision": _i("Parent revision"),
             "beat_id": _s("production: beat id"),
             "restore": _i("Restore revision"),
             "resume": _b("Resume cancelled"),
             "patch": _p("object", "Entity/beat/claim patch"),
             "review": _p("object", "Review notes"),
             "paths": _a("probe: clips"), "path": _s("media file"),
             "duration_seconds": _n("ElevenLabs music 3-180s or sound_effect 0.5-30s. Provide prompt. Each new take costs credits."),
             "recipe": _s("promo.json path"), "text": _s("voice: speech text"),
             "voice": _s("voice id"),
             "tone": _e(["normal", "thinking", "happy", "excited", "serious", "shout"], "Caramel-2 tone"),
             "seed": _i("voice seed"),
             "best_of": _i("takes (1-4)"),
             "out": _s("output path"),
             "layout": _s("layout.json"), "lang": _s("language"),
             "id": _s("job/schedule id"),
             "name": _s("guide name"), "prompt": _s("guide summary"),
             "saved_from": _s("source short title"),
             "rules": _p("object", "guide rules"),
             "references": _a("reference URLs/paths"),
             "guide_id": _s("style guide id"), "lesson": _s("guide takeaway"),
             "platform": _e(["youtube", "instagram", "tiktok"], "target platform"),
             "account": _s("account id"),
             "accounts": _a("account ids"),
             "publish_at": _s("ISO-8601 time"),
             "short_id": _s("Short card id"), "title": _s("video title"),
             "caption": _s("post caption"), "chat_id": _s("chat id"), "video_url": _s("IG HTTPS video URL"),
             "tiktok_mode": _e(["inbox", "direct"], "TikTok mode")}, ["action"]), t_promo),
]
HANDLERS = {name: fn for name, _, _, fn in TOOLS}


# --------------------------------------------------------------- protocol
def handle(msg, began=None, placed=None):
    method, mid, params = msg.get("method"), msg.get("id"), msg.get("params") or {}
    if not isinstance(params, dict):
        raise ValueError("params must be an object")
    if method == "initialize":
        return {"protocolVersion": params.get("protocolVersion", "2024-11-05"), "capabilities": {"tools": {}},
                "serverInfo": {"name": "rbxkit", "version": VERSION},
                "instructions": INSTRUCTIONS if roblox_on() and not rbxpaths.is_manager() else _general_instructions()}
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [{"name": n, "description": d, "inputSchema": s} for n, d, s, _ in listed_tools()]}
    if method == "tools/call":
        name = params.get("name")
        if rbxpaths.is_manager() and name not in MANAGER_TOOLS:
            raise KeyError("A project's manager hands work out and does none itself, so it has no %s. Start a job for it." % name)
        if name in ROBLOX_TOOLS and not roblox_on():
            raise KeyError("%s is for Roblox projects. This chat's project is not marked as one (the user can mark it in the project's settings)." % name)
        if name in SHORTS_TOOLS and not shorts_on():
            raise KeyError("%s is only available when the optional Shorts panel is enabled (Settings > General > Optional panels or project settings)." % name)
        if name in PROJECT_TOOLS and not project_on():
            raise KeyError("%s requires a project folder in this chat." % name)
        fn = _handler(name)
        if not fn:
            raise KeyError("unknown tool: %s" % name)
        arguments, budget = clean_arguments(name, params.get("arguments")), _budget()
        if budget is not None:
            return _budgeted(name, fn, arguments, (began or time.monotonic()) + budget, mid, placed)
        return _run_tool(fn, arguments)
    if mid is None:
        return None
    raise NotImplementedError(method)

def _reply(msg, began=None, placed=None):
    mid = msg.get("id")
    try:
        res = handle(msg, began, placed)
        return None if mid is None or res is _NO_ANSWER else {"jsonrpc": "2.0", "id": mid, "result": res}
    except NotImplementedError as e:
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "method not found: %s" % e}}
    except Exception as e:
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32602, "message": str(e)}}

def _end_with_jobs(signum, frame):
    try:
        os.write(_END_PIPE[1], bytes([signum]))
    except (OSError, TypeError):
        os._exit(128 + signum)

def _watch_for_end(read_fd):
    import signal
    try:
        data = os.read(read_fd, 1)
    except OSError:
        return
    signum = data[0] if data else int(signal.SIGTERM)
    killer = threading.Timer(KILL_GRACE * 20, os._exit, (1,))
    killer.daemon = True
    killer.start()
    try:
        _drop_all()
    finally:
        os._exit(128 + signum)

def _install_end_handlers():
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
    rbxpromo.track = _reaper_tell
    stdin, out, writing = sys.stdin.buffer, _redirect_stdout(), threading.Lock()

    def answer(msg, began=None, after=None, placed=None):
        if after is not None:
            after.wait(5)
        try:
            reply = _reply(msg, began, placed)
        finally:
            if placed is not None:
                placed.set()
        if reply is not None:
            with writing, contextlib.suppress(BrokenPipeError, OSError):
                out.write((json.dumps(reply) + "\n").encode("utf-8"))
                out.flush()

    budgeted, before = _budget() is not None, None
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
                continue
            if budgeted and msg.get("method") == "notifications/cancelled":
                asked = msg.get("params")
                gone = asked.get("requestId") if isinstance(asked, dict) else None
                if isinstance(gone, (str, int)):
                    _GIVEN_UP.add(gone)
                continue
            if budgeted and msg.get("method") == "tools/call" and msg.get("id") is not None:
                placed = threading.Event()
                threading.Thread(target=answer, args=(msg, time.monotonic(), before, placed), daemon=True).start()
                before = placed
                continue
            answer(msg)
    except (BrokenPipeError, OSError):
        pass
    finally:
        if budgeted:
            _drop_all()
        else:
            _end_renders()

if __name__ == "__main__":
    main()
