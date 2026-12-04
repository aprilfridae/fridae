#!/usr/bin/env python
"""Publish a new version of Fridae so every installed copy updates itself.

    python publish.py 1.9.2 "What changed, in a line or two"

It checks the version in python/rbxpaths.py is the one asked for, committed and pushed (when it is not, it sets it
and stops, so the release's tag holds it), builds the program (build_app.py), zips it, and creates a GitHub release
in rbxpaths.UPDATE_REPO with the zip attached. Needs Rust, PyInstaller and the
GitHub CLI (`gh`) signed in to the account that owns the repository.
Everything in a release is public.
The Mac and Linux files (Fridae-macOS.dmg, Fridae-linux-<arch>.AppImage and .tar.gz) are attached by the
"Build for macOS" and "Build for Linux" workflows. Fridae.zip must stay the release's only .zip: older Windows
copies install the first .zip they find (update.rs, pick_asset).
"""
import os, re, subprocess, sys, zipfile

HERE = os.path.dirname(os.path.abspath(__file__))  # <repo>/packaging
KIT = os.path.dirname(HERE)
sys.path[:0] = [HERE, os.path.join(KIT, "python")]
from build_app import BUILD

OLD_EXE_NAME = "Fridae Studios.exe"


def git(*args):
    """The output of a git command run in the repository (no network: it only reads local state)."""
    return subprocess.run(["git", *args], cwd=KIT, check=True, capture_output=True, text=True).stdout


def main():
    if len(sys.argv) < 3 or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        sys.exit(__doc__)
    version, notes = sys.argv[1], sys.argv[2]
    path = os.path.join(KIT, "python", "rbxpaths.py")
    with open(path, encoding="utf-8") as fh:
        src = fh.read()
    repo = re.search(r'^UPDATE_REPO = "([^"]+)"', src, flags=re.M).group(1)
    if not re.search(r'^VERSION = "%s"' % re.escape(version), src, flags=re.M):
        src, n = re.subn(r'^VERSION = "[^"]+"', 'VERSION = "%s"' % version, src, count=1, flags=re.M)
        if n != 1:
            sys.exit("could not find VERSION in rbxpaths.py")
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(src)
        # The Mac and Linux builds run on GitHub from the release's tag, so the tag must hold this version. Nothing
        # is built until the bump is committed and pushed.
        sys.exit("VERSION in python/rbxpaths.py is now %s. Commit and push that, then run this again, so the "
                 "release's tag (and the Mac and Linux builds made from it) carries the same version." % version)
    # the whole tree must be committed and on the remote before a tag is made from it: the Mac and Linux builds
    # are made from the tag, so anything left out would be in the Windows zip and not in theirs
    # a new file in the code folders counts too (it would be in the Windows zip and not in the tag); untracked files
    # elsewhere, and ignored ones, do not
    new_files = git("ls-files", "--others", "--exclude-standard", "--", "app-rs/src", "ui/src", "python", "studio", "packaging", "blender", "agents", "rigs", "vault", "promo", "ui", "agy-fast")
    if git("status", "--porcelain", "--untracked-files=no").strip() or new_files.strip():
        sys.exit("There are changes that are not committed (git status shows them). Commit and push them, then run this again.")
    if git("rev-list", "@{u}..HEAD").strip():
        sys.exit("There are commits that are not pushed. Push them, then run this again, so the release's tag holds them.")
    head = git("rev-parse", "HEAD").strip()

    print("Building %s ..." % version)
    import build_app
    app = build_app.build(quiet=True)
    dist = os.path.dirname(app)
    zpath = os.path.join(BUILD, "Fridae.zip")
    count = 0
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
        for root, _dirs, files in os.walk(app):
            for f in files:
                full = os.path.join(root, f)
                z.write(full, os.path.relpath(full, dist))
                count += 1
        # copies from before the rename look for "Fridae Studios.exe" in the update: the same program under that
        # name lets them update; it installs and opens Fridae.exe
        z.write(os.path.join(app, build_app.EXE_NAME), os.path.join(os.path.basename(app), OLD_EXE_NAME))
    print("Zipped %d files (%.0f MB)" % (count, os.path.getsize(zpath) / 1e6))
    print("Publishing to %s ..." % repo)
    subprocess.run(["gh", "release", "create", "v" + version, zpath, "--repo", repo,
                    "--target", head, "--title", "Fridae " + version, "--notes", notes], check=True)
    print("Published. Installed copies pick it up within a few hours, or at once from Setup > Check now.")


if __name__ == "__main__":
    main()
