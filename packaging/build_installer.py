#!/usr/bin/env python
"""Make Fridae-Setup.exe, the Windows installer, from the program build_app.py built.

    python build_app.py          ->  <build dir>/dist/Fridae
    python build_installer.py    ->  <build dir>/Fridae-Setup.exe

The installer's script is packaging/windows/Fridae.iss (what it installs, where, and why per account). It needs
Inno Setup 6.7 or newer (https://jrsoftware.org/isdl.php; GitHub's Windows runners have it): ISCC.exe is looked for
on PATH and where Inno Setup installs itself, or named by FRIDAE_ISCC.

    --app <folder>   the built program's folder, when it is not <build dir>/dist/Fridae
"""
import argparse, glob, os, re, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))  # <repo>/packaging
KIT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import build_app  # noqa: E402  (its build folder and program name)

SCRIPT = os.path.join(HERE, "windows", "Fridae.iss")
SETUP_NAME = "Fridae-Setup.exe"


def version():
    """The app's version, from the one place it is kept (python/rbxpaths.py), as Windows wants it: three numbers."""
    with open(os.path.join(KIT, "python", "rbxpaths.py"), encoding="utf-8") as fh:
        m = re.search(r'^VERSION = "(\d+\.\d+\.\d+)"', fh.read(), re.M)
    if not m:
        sys.exit('python/rbxpaths.py has no VERSION = "x.y.z" line')
    return m.group(1)


def iscc():
    """Inno Setup's compiler, newest install first."""
    named = os.environ.get("FRIDAE_ISCC")
    if named:
        if not os.path.isfile(named):
            sys.exit("FRIDAE_ISCC names %s, which is not there" % named)
        return named
    found = shutil.which("ISCC") or shutil.which("iscc")
    if found:
        return found
    roots = [os.environ.get(k) for k in ("ProgramFiles(x86)", "ProgramFiles")]
    roots.append(os.path.join(os.environ.get("LOCALAPPDATA", ""), "Programs"))
    hits = sorted((h for r in roots if r for h in glob.glob(os.path.join(r, "Inno Setup *", "ISCC.exe"))), reverse=True)
    if not hits:
        sys.exit("Inno Setup was not found: install Inno Setup 6.7 or newer, or set FRIDAE_ISCC to its ISCC.exe")
    return hits[0]


def build(app=None):
    app = os.path.abspath(app or os.path.join(build_app.BUILD, "dist", build_app.APP_NAME))
    for need in (build_app.EXE_NAME, "fridae-cli.exe", os.path.join("_internal", "ui", "index.html")):
        if not os.path.isfile(os.path.join(app, need)):
            sys.exit("%s has no %s: run build_app.py first" % (app, need))
    out = os.path.abspath(build_app.BUILD)
    ver = version()
    print("Making %s %s from %s ..." % (SETUP_NAME, ver, app))
    subprocess.run([iscc(), "/Qp", "/DAppVersion=" + ver, "/DAppFolder=" + app, "/DOutputDir=" + out, SCRIPT], check=True)
    setup = os.path.join(out, SETUP_NAME)
    if not os.path.isfile(setup):
        sys.exit("Inno Setup finished but %s is missing" % setup)
    print("Built", setup, "(%.0f MB)" % (os.path.getsize(setup) / 1e6))
    return setup


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description="Make Fridae-Setup.exe from the built program.")
    ap.add_argument("--app", help="the built program's folder (default: <build dir>/dist/Fridae)")
    build(ap.parse_args().app)
