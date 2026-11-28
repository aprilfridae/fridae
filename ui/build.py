#!/usr/bin/env python
"""Bundle the front end's new screens:  python ui/build.py  ->  ui/app.js, ui/app.css and ui/graph3d.js

ui/src/main.tsx and what it imports (Preact components in TypeScript, each screen's CSS) become one small script
and one stylesheet, which ui/index.html loads. The bundler is the esbuild program in tools/ and Preact is the copy
in ui/vendor/preact: nothing is downloaded and no Node is needed. Types are stripped, not checked.
Overview's 3D views (ui/src/graph3d) and Three.js (the copy in ui/vendor/three) are a second script, ui/graph3d.js,
which app.js fetches the first time a 3D view opens: app.js, which the Remote page loads too, stays small.

    python ui/build.py            one build
    python ui/build.py --watch    rebuild whenever a file under ui/src changes

Both outputs are committed, so a build on a computer without esbuild (the Mac build, until esbuild for macOS is in
tools/) still ships the screens.
"""
import os, shutil, subprocess, sys

UI = os.path.dirname(os.path.abspath(__file__))
KIT = os.path.dirname(UI)
OUT_JS, OUT_CSS = os.path.join(UI, "app.js"), os.path.join(UI, "app.css")
OUT_3D = os.path.join(UI, "graph3d.js")


def esbuild():
    """The bundler: the one in tools/ on Windows, else one on PATH; None when there is neither."""
    own = os.path.join(KIT, "tools", "esbuild.exe")
    if os.name == "nt" and os.path.isfile(own):
        return own
    return shutil.which("esbuild")


def bundle(watch=False):
    """Write ui/app.js, ui/app.css and ui/graph3d.js. Exits with a message when the bundling fails."""
    exe = esbuild()
    if not exe:
        if os.path.isfile(OUT_JS) and os.path.isfile(OUT_CSS) and os.path.isfile(OUT_3D):
            print("esbuild was not found: using ui/app.js, ui/app.css and ui/graph3d.js as they are.")
            return
        sys.exit("esbuild was not found and ui/app.js or ui/graph3d.js is missing: the front end cannot be built")
    preact = os.path.join(UI, "vendor", "preact")
    cmd = [exe, os.path.join(UI, "src", "main.tsx"), "--bundle", "--format=esm", "--jsx=automatic", "--jsx-import-source=preact",
           "--alias:preact=" + preact, "--alias:preact/hooks=" + os.path.join(preact, "hooks"),
           "--alias:preact/jsx-runtime=" + os.path.join(preact, "jsx-runtime"),
           "--minify", "--target=es2020", "--legal-comments=none", "--outfile=" + OUT_JS]
    # the 3D views: Three.js's add-ons import it as "three", which is the vendored copy
    three = [exe, os.path.join(UI, "src", "graph3d", "index.ts"), "--bundle", "--format=esm",
             "--alias:three=" + os.path.join(UI, "vendor", "three", "three.module.js"),
             "--minify", "--target=es2020", "--legal-comments=none", "--outfile=" + OUT_3D]
    tail = ["--watch", "--log-level=info"] if watch else ["--log-level=warning"]
    if watch:
        # both rebuild on a change; the 3D one in the background
        side = subprocess.Popen(three + tail, cwd=KIT)
        try:
            subprocess.run(cmd + tail, cwd=KIT)
        finally:
            side.terminate()
        return
    for one in (cmd, three):
        if subprocess.run(one + tail, cwd=KIT).returncode:
            sys.exit("The front end did not bundle (ui/src): see the errors above")
    print("Bundled ui/app.js (%.1f KB), ui/app.css (%.1f KB) and ui/graph3d.js (%.1f KB)."
          % (os.path.getsize(OUT_JS) / 1024, os.path.getsize(OUT_CSS) / 1024, os.path.getsize(OUT_3D) / 1024))


if __name__ == "__main__":
    bundle(watch="--watch" in sys.argv[1:])
