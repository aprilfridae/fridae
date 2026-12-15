#!/usr/bin/env python
"""Build Fridae: the Rust window plus the Python tools, in one folder.

    python build_app.py            ->  <build dir>/dist/Fridae  (the program is Fridae.exe)

Needs Rust (cargo), PyInstaller, numpy, pillow, opencv-python, fastembed 0.9 and qdrant-client 1.20 (the knowledge index) and graphifyy 0.9 (the code map).

Where things go:
    FRIDAE_BUILD_DIR   build folder (default: H:\\rbxkit-build if H: exists, else ./build-out)
    FRIDAE_RUST_HOME   a self-contained Rust install to use instead of the one on PATH
                       (a folder holding rustup/, cargo/ and target/). With the GNU
                       toolchain it links with the bundled rust-lld, so no Visual
                       Studio or MinGW install is needed.
"""
import glob, os, re, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))  # <repo>/packaging
KIT = os.path.dirname(HERE)
APP_RS = os.path.join(KIT, "app-rs")
BUILD = os.environ.get("FRIDAE_BUILD_DIR") or (r"H:\rbxkit-build" if os.path.isdir("H:\\") else os.path.join(KIT, "build-out"))
APP_NAME = "Fridae"
EXE_NAME = APP_NAME + ".exe"


def rust_env():
    """Environment for cargo, and the folder its output lands in."""
    env = dict(os.environ)
    home = os.environ.get("FRIDAE_RUST_HOME") or (r"H:\rust" if os.path.isdir(r"H:\rust\cargo") else "")
    if not home:
        return env, os.environ.get("CARGO_TARGET_DIR") or os.path.join(APP_RS, "target")
    target = os.path.join(home, "target")
    env.update(RUSTUP_HOME=os.path.join(home, "rustup"), CARGO_HOME=os.path.join(home, "cargo"), CARGO_TARGET_DIR=target)
    paths = [os.path.join(home, "cargo", "bin")]
    gnu = glob.glob(os.path.join(home, "rustup", "toolchains", "*-pc-windows-gnu", "lib", "rustlib", "*-pc-windows-gnu", "bin"))
    mingw = os.path.join(home, "mingw64", "bin")
    if gnu and os.path.isfile(os.path.join(mingw, "dlltool.exe")):
        # a full MinGW-w64 (e.g. WinLibs unpacked to <home>/mingw64): its dlltool and linker, as `cargo test` uses
        # them. Its own target folder, so nothing linked the shim's way below is reused.
        target = os.path.join(home, "target-mingw")
        env["CARGO_TARGET_DIR"] = target
        paths.append(mingw)
    elif gnu:
        # the GNU toolchain's own linker mishandles the import libraries rustc makes here; rust-lld does not
        lld = os.path.join(gnu[0], "rust-lld.exe").replace("\\", "/")
        # one flag per item, so a linker path with a space in it stays whole (RUSTFLAGS would split it)
        env.pop("RUSTFLAGS", None)
        env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(["-C", "linker-flavor=ld.lld", "-C", "linker=" + lld, "-C", "link-self-contained=yes"])
        paths += [os.path.join(home, "shim"), os.path.join(gnu[0], "self-contained")]
    env["PATH"] = os.pathsep.join(paths + [env.get("PATH", "")])
    return env, target


def build_window():
    """Compile the Rust program. Returns the folder holding fridae.exe."""
    env, target = rust_env()
    cargo = shutil.which("cargo", path=env["PATH"])
    if not cargo:
        sys.exit("cargo was not found: install Rust from https://rustup.rs, or set FRIDAE_RUST_HOME")
    subprocess.run([cargo, "build", "--release"], cwd=APP_RS, env=env, check=True)
    out = os.path.join(target, "release")
    if not os.path.isfile(os.path.join(out, "fridae.exe")):
        sys.exit("cargo finished but %s is missing" % os.path.join(out, "fridae.exe"))
    return out, env


def webview_loader(env):
    """Microsoft's WebView2Loader.dll, which the window needs beside it (it ships inside the webview2-com-sys crate)."""
    cargo_home = env.get("CARGO_HOME") or os.path.join(os.path.expanduser("~"), ".cargo")
    lock_path = os.path.join(APP_RS, "Cargo.lock")
    ver = None
    if os.path.isfile(lock_path):
        with open(lock_path, encoding="utf-8") as fh:
            m = re.search(r'name\s*=\s*"webview2-com-sys"\s*\r?\n\s*version\s*=\s*"([^"]+)"', fh.read())
            if m:
                ver = m.group(1)
    if not ver:
        sys.exit("webview2-com-sys version was not found in %s" % lock_path)
    hits = sorted(glob.glob(os.path.join(cargo_home, "registry", "src", "*", "webview2-com-sys-%s" % ver, "x64", "WebView2Loader.dll")))
    if not hits:
        sys.exit("WebView2Loader.dll for webview2-com-sys %s was not found in the cargo registry" % ver)
    return hits[-1]


def check_page():
    """Refuse to build if the window's page does not start cleanly: one bad line in its script leaves every
    button dead. Serves ui/ over loopback HTTP so ES module imports (app.js + chunks/) execute cleanly."""
    import functools, http.server, tempfile, threading
    ui_dir = os.path.join(KIT, "ui")
    if not os.path.isfile(os.path.join(ui_dir, "app.js")):
        sys.exit("Cannot check the window's page: ui/app.js is missing")
    browser = next((p for p in (r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
                                r"C:\Program Files\Google\Chrome\Application\chrome.exe") if os.path.exists(p)), None)
    if not browser:
        sys.exit("Cannot check the window's page: Edge or Chrome is needed")
    with open(os.path.join(ui_dir, "index.html"), encoding="utf-8") as fh:
        page = fh.read()
    trap = ("<script>window.__errors = []; window.onerror = function (m, s, l) { if (/ResizeObserver loop/.test(m)) return; window.__errors.push(m + ' (line ' + l + ')'); };"
            "window.fetch = function () { return new Promise(function () {}); };</script>")
    # app.js loads its chunks before it sets window.fridae, so the verdict waits for the page to be ready (or to
    # throw) instead of reading it once at a fixed moment, which a slow runner can reach before the chunks arrive.
    # With no draft, the composer mounts the microphone. Typing must turn that same button into Send so its icon can morph.
    verdict = ("<script>(function () { var tries = 0, action = null; function judge() {"
               " var box = document.getElementById('box');"
               " var mounted = box && document.getElementById('proj-list') && document.getElementById('screen');"
               " if (window.__errors.length) { document.title = 'PAGE-BROKEN ' + window.__errors.join(' | '); return; }"
               " if (window.fridae && mounted && !action && document.querySelector('.c-write .c-mic')) {"
               "   action = document.querySelector('.c-write .c-mic'); box.value = 'test'; box.dispatchEvent(new Event('input', { bubbles: true }));"
               " } else if (mounted && action && action === document.querySelector('#send:enabled') && !document.querySelector('.c-write .c-mic')) {"
               "   document.title = 'PAGE-OK'; return; }"
               " if (++tries < 90) { setTimeout(judge, 100); return; }"
               " document.title = !window.fridae ? 'PAGE-BROKEN window.fridae is missing' : 'PAGE-BROKEN app.js did not mount the window or switch the microphone to Send'; }"
               " setTimeout(judge, 300); })();</script>")
    probe_page = page.replace("<head>", "<head>" + trap, 1).replace("</body>", verdict + "</body>", 1)
    probe_path = os.path.join(ui_dir, "_probe.html")
    with open(probe_path, "w", encoding="utf-8") as f:
        f.write(probe_page)
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=ui_dir)
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    try:
        url = f"http://127.0.0.1:{srv.server_address[1]}/_probe.html"
        with tempfile.TemporaryDirectory() as tmp:
            out = subprocess.run([browser, "--headless=new", "--disable-gpu", "--user-data-dir=" + os.path.join(tmp, "profile"), "--virtual-time-budget=12000",
                                  "--dump-dom", url], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=90).stdout
    finally:
        srv.shutdown()
        srv.server_close()
        if os.path.exists(probe_path):
            os.remove(probe_path)
    title = re.search(r"<title>(.*?)</title>", out or "", flags=re.S)
    verdict = title.group(1) if title else "no answer from the browser"
    if verdict != "PAGE-OK":
        sys.exit("ui/index.html is broken and was not built: %s" % verdict)
    print("The window's page starts cleanly.")


def bundle_ui():
    """ui/src -> ui/app.js and ui/app.css (ui/build.py). A front end that does not bundle stops the build."""
    sys.path.insert(0, os.path.join(KIT, "ui"))
    import build as ui_build
    ui_build.bundle()


def build(quiet=False):
    bundle_ui()
    check_page()
    dist = os.path.join(BUILD, "dist")
    app = os.path.join(dist, APP_NAME)
    print("Building the window (Rust) ...")
    out, env = build_window()
    print("Building the tools (Python) ...")
    pipe = subprocess.DEVNULL if quiet else None
    subprocess.run([sys.executable, "-m", "PyInstaller", os.path.join(HERE, "rbxkit.spec"), "--noconfirm",
                    "--distpath", dist, "--workpath", os.path.join(BUILD, "build")], cwd=KIT, check=True, stdout=pipe, stderr=pipe)
    exe = os.path.join(app, EXE_NAME)
    shutil.copyfile(os.path.join(out, "fridae.exe"), exe)
    shutil.copyfile(webview_loader(env), os.path.join(app, "WebView2Loader.dll"))
    from PyInstaller import config
    from PyInstaller.utils.win32 import icon
    config.CONF.setdefault("workpath", os.path.join(BUILD, "build"))
    icon.CopyIcons(exe, os.path.join(KIT, "ui", "fridae.ico"))
    print("Built", app)
    return app


if __name__ == "__main__":
    build()
