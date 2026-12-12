#!/usr/bin/env python
"""rbxkit installer. Run install.bat (Windows) or: python install.py

  python install.py              set up everything it can find
  python install.py --no-pip     skip installing Python libraries
  python install.py --print      only print the connection settings
"""
import argparse, json, os, re, shutil, subprocess, sys

SRC = os.path.dirname(os.path.abspath(__file__))
KIT = SRC if getattr(sys, "frozen", False) else os.path.dirname(SRC)
HOME = os.path.expanduser("~")
SERVER = os.path.join(SRC, "rbxkit_mcp.py")
LIBS = (("numpy", "numpy"), ("PIL", "pillow"), ("cv2", "opencv-python"),
        ("fastembed", "fastembed==0.9.*"), ("qdrant_client", "qdrant-client==1.20.*"), ("graphify", "graphifyy==0.9.123"),
        ("sherpa_onnx", "sherpa-onnx==2.0.*"))
CORE_GUIDE_NAMES = ("brutalist-skill", "critic", "economy-design", "emil-design-eng", "game-bible", "game-brainstorm",
                    "game-design", "market-research", "minimalist-skill", "motion-design", "player-testing", "playtest",
                    "producer", "promo", "rea-games", "redesign-skill", "reference-design-contract", "sim-ui",
                    "soft-skill", "sound-design", "studio", "ui-design", "unslop", "vfx", "workflow")
CORE_GUIDES = None
CLAUDE_SKILL_NAMES = {"workflow": "roblox-studio-workflow", "playtest": "roblox-playtest", "ui-design": "roblox-ui-design",
                      "sim-ui": "roblox-sim-ui", "vfx": "roblox-vfx", "promo": "roblox-promo"}
CLAUDE_FM_NAMES = dict(CLAUDE_SKILL_NAMES, **{
    "brutalist-skill": "industrial-brutalist-ui", "minimalist-skill": "minimalist-ui",
    "redesign-skill": "redesign-existing-projects", "soft-skill": "high-end-visual-design"})
INSTALLED_MARKER = ".fridae-installed.json"

def say(msg=""):
    print(msg, flush=True)

def fill(text):
    return text.replace("{{RBXKIT}}", SRC.replace("\\", "/")).replace("{{RBXKIT_WIN}}", SRC)

def install_libs():
    missing = []
    for mod, pipname in LIBS:
        try:
            __import__(mod)
        except ImportError:
            missing.append(pipname)
    if not missing:
        say("  Python libraries: already installed")
        return True
    say("  Installing Python libraries: " + ", ".join(missing))
    if subprocess.run([sys.executable, "-m", "pip", "install", "--quiet"] + missing).returncode != 0:
        say("  !! pip failed. Run this yourself:  python -m pip install " + " ".join(missing))
        return False
    return True

def _copy_one(src, dst, xform=fill):
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    if src.lower().endswith((".md", ".lua", ".txt")):
        with open(src, encoding="utf-8") as f:
            text = xform(f.read())
        with open(dst, "w", encoding="utf-8", newline="") as f:
            f.write(text)
    else:
        shutil.copyfile(src, dst)

def copy_filled(src, dst):
    for root, _dirs, files in os.walk(src):
        rel = os.path.relpath(root, src)
        out = os.path.join(dst, rel) if rel != "." else dst
        for name in files:
            _copy_one(os.path.join(root, name), os.path.join(out, name))

def core_guides(kit=None):
    vault, out = os.path.join(kit or KIT, "vault"), {}
    try:
        cats = sorted(os.listdir(vault))
    except OSError:
        return []
    for cat in cats:
        skills = os.path.join(vault, cat, "Skills")
        if not cat.startswith(".") and os.path.isdir(skills):
            for name in os.listdir(skills):
                if name in CORE_GUIDE_NAMES and os.path.isfile(os.path.join(skills, name, "SKILL.md")):
                    out.setdefault(name, os.path.join(skills, name))
    return [out[n] for n in sorted(out)]

def built_text(src, text):
    text, guide = fill(text), os.path.basename(os.path.dirname(src))
    if os.path.basename(src) == "SKILL.md" and guide in CLAUDE_FM_NAMES:
        text = re.sub(r"\A(---\r?\n(?:.*\r?\n)*?)name:[^\r\n]*", lambda m: m.group(1) + "name: " + CLAUDE_FM_NAMES[guide],
                      text, count=1)
    return text

def claude_skills(core=CORE_GUIDES):
    if core is None:
        core = core_guides()
    folders = [os.path.join(core, g) for g in sorted(os.listdir(core))] if isinstance(core, str) else list(core)
    out = {}
    for folder in folders:
        guide, main_md = os.path.basename(folder), os.path.join(folder, "SKILL.md")
        if not os.path.isfile(main_md):
            continue
        files = {}
        for root, dirs, names in os.walk(folder):
            dirs[:] = [d for d in dirs if not d.startswith(".")]
            for name in names:
                if name != ".DS_Store":
                    src = os.path.join(root, name)
                    files["SKILL.md" if src == main_md else os.path.relpath(src, folder).replace(os.sep, "/")] = src
        out[CLAUDE_SKILL_NAMES.get(guide, guide)] = files
    return out

def build_claude_skills(dest, core=CORE_GUIDES):
    from rbxskills import folder_hash
    skills = claude_skills(core)
    for name, files in skills.items():
        for rel, src in files.items():
            _copy_one(src, os.path.join(dest, name, *rel.split("/")), lambda t, s=src: built_text(s, t))
        folder = os.path.join(dest, name)
        guide = os.path.basename(os.path.dirname(files["SKILL.md"]))
        with open(os.path.join(folder, INSTALLED_MARKER), "w", encoding="utf-8") as f:
            json.dump({"skill": guide, "hash": folder_hash(folder)}, f)
    return len(skills)

def install_claude():
    base = os.path.join(HOME, ".claude")
    if not os.path.isdir(base):
        return False
    n = build_claude_skills(os.path.join(base, "skills"))
    copy_filled(os.path.join(KIT, "agents"), os.path.join(base, "agents"))
    say("  Claude Code: %d skills and the roblox-tester agent installed in %s" % (n, base))
    return True

def server_entry():
    return {"command": sys.executable, "args": [SERVER]}

def add_json_server(path, label, key="mcpServers"):
    cfg = {}
    if os.path.exists(path):
        try:
            with open(path, encoding="utf-8") as f:
                cfg = json.load(f)
        except ValueError:
            say("  %s: %s is not valid JSON, left alone. Add the entry by hand." % (label, path))
            return False
        shutil.copyfile(path, path + ".rbxkit-backup")
    cfg.setdefault(key, {})["rbxkit"] = server_entry()
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(cfg, f, indent=2)
    say("  %s: connected (%s)" % (label, path))
    return True

def add_codex():
    path = os.path.join(HOME, ".codex", "config.toml")
    if not os.path.isdir(os.path.dirname(path)):
        return False
    if os.path.exists(path) and "[mcp_servers.rbxkit]" in open(path, encoding="utf-8").read():
        say("  Codex: already connected (%s)" % path)
        return True
    with open(path, "a", encoding="utf-8") as f:
        f.write('\n[mcp_servers.rbxkit]\ncommand = %s\nargs = [%s]\n' % (json.dumps(sys.executable), json.dumps(SERVER)))
    say("  Codex: connected (%s)" % path)
    return True

def print_settings():
    say("\nTo connect any other agent that supports MCP servers, add this server:")
    say(json.dumps({"mcpServers": {"rbxkit": server_entry()}}, indent=2))
    say("\nCommand form:  %s %s" % (json.dumps(sys.executable), json.dumps(SERVER)))
    say("Claude Code:   claude mcp add rbxkit -- %s %s" % (json.dumps(sys.executable), json.dumps(SERVER)))

def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--no-pip", action="store_true")
    ap.add_argument("--print", action="store_true", dest="only_print")
    a = ap.parse_args()
    if a.only_print:
        return print_settings()
    say("rbxkit setup\n")
    say("1. Requirements")
    if sys.version_info < (3, 9):
        say("  !! Python 3.9 or newer is needed (this is %s)." % sys.version.split()[0])
        sys.exit(1)
    if not a.no_pip:
        install_libs()
    say("\n2. Connecting to your AI agents")
    found = install_claude()
    for folder, fname, label in (
        (os.path.join(HOME, ".cursor"), "mcp.json", "Cursor"),
        (os.path.join(HOME, ".codeium", "windsurf"), "mcp_config.json", "Windsurf"),
        (os.path.join(HOME, ".gemini"), "settings.json", "Gemini CLI"),
    ):
        if os.path.isdir(folder):
            found |= add_json_server(os.path.join(folder, fname), label)
    desktop = os.path.join(os.environ.get("APPDATA", ""), "Claude")
    if os.environ.get("APPDATA") and os.path.isdir(desktop):
        found |= add_json_server(os.path.join(desktop, "claude_desktop_config.json"), "Claude desktop app")
    found |= add_codex()
    if not found:
        say("  No known agent found on this computer.")
    print_settings()
    say("\n3. Check")
    subprocess.run([sys.executable, os.path.join(SRC, "rbx.py"), "doctor"])
    say("\nLast step, in Roblox Studio: turn on the Studio MCP server (Assistant settings) and connect it to")
    say("your agent too. rbxkit supplies the tools around Studio; the Studio MCP is what edits your place.")
    say("Restart your agent so it picks up the new tools.")

if __name__ == "__main__":
    main()
