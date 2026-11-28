"""What of vault/ the build bundles (rbxkit.spec): every category's notes and skills, Fridae's own team and code data,
file by file. The Roblox guides ship whole (their sections, Skills/, licence, glossary and start note): the one-time
move into Knowledge (rbxsort) copies them into <home>/Knowledge/Roblox, and until then the vault shelf reads them in
the app. Dot-folders and dot-files (Obsidian's .obsidian/ and .trash/, .DS_Store) stay out, and so does vault/Roblox's
_tools/ (LihFolk's own build scripts, which the app never runs)."""
import os


def vault_datas(here):
    """[(source file, destination folder relative to here)] for every file the app carries from here/vault."""
    out = []
    root = os.path.join(here, "vault")
    roblox = os.path.join(root, "Roblox")
    for folder, dirs, files in os.walk(root):
        rel = os.path.relpath(folder, here)
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and not (folder == roblox and d.startswith("_")))
        out += [(os.path.join(folder, f), rel) for f in sorted(files) if not f.startswith(".")]
    return out
