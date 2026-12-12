"""What of vault/ the build bundles (rbxkit.spec): only Fridae's own folder, vault/Fridae (the app's guides, the
Studio team and the code's data), file by file. The knowledge categories beside it in the checkout (Roblox, UI and UX,
Coding workflow...) are the maintainer's own vault and are not shipped: a new install's Knowledge folder starts empty
and fills only with what the user and their AIs save. Dot-folders and dot-files (.DS_Store) stay out."""
import os

SHIPPED = ("Fridae",)   # the vault folders the app carries


def vault_datas(here):
    """[(source file, destination folder relative to here)] for every file the app carries from here/vault."""
    out = []
    root = os.path.join(here, "vault")
    for cat in SHIPPED:
        top = os.path.join(root, cat)
        if not os.path.isdir(top):
            continue
        for folder, dirs, files in os.walk(top):
            rel = os.path.relpath(folder, here)
            dirs[:] = sorted(d for d in dirs if not d.startswith("."))
            out += [(os.path.join(folder, f), rel) for f in sorted(files) if not f.startswith(".")]
    return out
