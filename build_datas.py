"""What of vault/ the build bundles (rbxkit.spec): every category's skills (vault/<Category>/Skills/), Fridae's own
team and code data, file by file. Dot-folders and dot-files (Obsidian's .obsidian/ and .trash/, .DS_Store) stay out,
and so do the Roblox notes (everything of vault/Roblox but its Skills/): they come from the Fridae vault into
<home>/Knowledge/Roblox, never with the app."""
import os


def vault_datas(here):
    """[(source file, destination folder relative to here)] for every file the app carries from here/vault."""
    out = []
    root = os.path.join(here, "vault")
    roblox = os.path.join(root, "Roblox")
    for folder, dirs, files in os.walk(root):
        rel = os.path.relpath(folder, here)
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and not (folder == roblox and d != "Skills"))
        if folder == roblox:
            continue  # the Roblox notes at its top (its licence, glossary, start note) stay with the notes
        out += [(os.path.join(folder, f), rel) for f in sorted(files) if not f.startswith(".")]
    return out
