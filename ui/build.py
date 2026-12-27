#!/usr/bin/env python
"""Bundle the front end's new screens:  python ui/build.py  ->  ui/app.js, ui/app.css, ui/chunks/* and ui/graph3d.js

ui/src/main.tsx and what it imports (Preact components in TypeScript, each screen's CSS) become a split ESM bundle
with dynamic chunks for secondary screens, which ui/index.html loads. The bundler is esbuild and Preact is the copy
in ui/vendor/preact: nothing is downloaded and no Node is needed. Types are stripped, not checked.
Overview's 3D views (ui/src/graph3d) and Three.js (the copy in ui/vendor/three) are a second script, ui/graph3d.js,
which app.js fetches the first time a 3D view opens.

    python ui/build.py            one build
    python ui/build.py --watch    rebuild whenever a file under ui/src changes
"""
import hashlib, json, os, re, shutil, subprocess, sys, time

UI = os.path.dirname(os.path.abspath(__file__))
KIT = os.path.dirname(UI)
OUT_JS, OUT_CSS = os.path.join(UI, "app.js"), os.path.join(UI, "app.css")
OUT_3D = os.path.join(UI, "graph3d.js")
CHUNKS_DIR = os.path.join(UI, "chunks")


def esbuild():
    """The bundler: the one in tools/ on Windows, else one on PATH; None when there is neither."""
    own = os.path.join(KIT, "tools", "esbuild.exe")
    if os.name == "nt" and os.path.isfile(own):
        return own
    return shutil.which("esbuild")


def read_version():
    """Read VERSION from python/rbxpaths.py."""
    try:
        sys.path.insert(0, os.path.join(KIT, "python"))
        from rbxpaths import VERSION
        return str(VERSION)
    except Exception:
        return ""


def bundle(watch=False):
    """Write ui/app.js, ui/app.css, ui/chunks/* and ui/graph3d.js."""
    exe = esbuild()
    if not exe:
        if os.path.isfile(OUT_JS) and os.path.isfile(OUT_CSS) and os.path.isfile(OUT_3D):
            print("esbuild was not found: using ui/app.js, ui/app.css and ui/graph3d.js as they are.")
            return
        sys.exit("esbuild was not found and ui/app.js or ui/graph3d.js is missing: the front end cannot be built")
    if not watch:
        shutil.rmtree(CHUNKS_DIR, ignore_errors=True)
        os.makedirs(CHUNKS_DIR, exist_ok=True)
    preact = os.path.join(UI, "vendor", "preact")
    ui_version = read_version()
    cmd = [exe, os.path.join(UI, "src", "main.tsx"), "--bundle", "--splitting", "--format=esm",
           "--jsx=automatic", "--jsx-import-source=preact",
           "--alias:preact=" + preact, "--alias:preact/hooks=" + os.path.join(preact, "hooks"),
           "--alias:preact/jsx-runtime=" + os.path.join(preact, "jsx-runtime"),
           "--define:__FRIDAE_UI_VERSION__=" + json.dumps(ui_version),
           # the Mermaid renderer for diagrams in replies: its own chunk, fetched with the first diagram (chat/diagram.ts)
           "--alias:pele=" + os.path.join(UI, "vendor", "pele", "pele.js"),
           # the page's own code stays one file: as every screen that loads later counts it as its own too, none of it
           # is split off to be shared (it came in three dozen small files, each a request the first load waited for)
           "--inject:" + os.path.join(UI, "src", "main.tsx"),
           "--minify", "--target=es2020", "--legal-comments=none",
           "--outdir=" + UI, "--entry-names=app", "--chunk-names=chunks/[name]-[hash]"]
    # the 3D views: Three.js's add-ons import it as "three", which is the vendored copy
    three = [exe, os.path.join(UI, "src", "graph3d", "index.ts"), "--bundle", "--format=esm",
             "--alias:three=" + os.path.join(UI, "vendor", "three", "three.module.js"),
             "--minify", "--target=es2020", "--legal-comments=none", "--outfile=" + OUT_3D]
    tail = ["--watch", "--log-level=info"] if watch else ["--log-level=warning"]
    cmd.append("--define:__FRIDAE_3D__=" + json.dumps(""))
    if watch:
        side = subprocess.Popen(three + tail, cwd=KIT)
        try:
            subprocess.run(cmd + tail, cwd=KIT)
        finally:
            side.terminate()
        return
    meta_path = os.path.join(UI, ".esbuild-meta.json")
    try:
        for one in (three, cmd):   # the 3D views first: the page's code names them by their content
            if one is cmd:
                cmd[-1] = "--define:__FRIDAE_3D__=" + json.dumps(content_id(OUT_3D))
                cmd.append("--metafile=" + meta_path)
            if subprocess.run(one + tail, cwd=KIT).returncode:
                sys.exit("The front end did not bundle (ui/src): see the errors above")
        chunks = []
        if os.path.isdir(CHUNKS_DIR):
            for fname in sorted(os.listdir(CHUNKS_DIR)):
                if fname.endswith(".css"):
                    os.remove(os.path.join(CHUNKS_DIR, fname))
                elif fname.endswith(".js"):
                    full = os.path.join(CHUNKS_DIR, fname)
                    if os.path.getsize(full) == 0:
                        with open(full, "wb") as fh:
                            fh.write(b"\n")
                    chunks.append(fname)
        update_boot_preloads(meta_path)
    finally:
        if os.path.exists(meta_path):
            os.remove(meta_path)
    name_by_content()
    write_manifest()
    print("Bundled ui/app.js (%.1f KB, %d chunks), ui/app.css (%.1f KB) and ui/graph3d.js (%.1f KB)."
          % (os.path.getsize(OUT_JS) / 1024, len(chunks), os.path.getsize(OUT_CSS) / 1024, os.path.getsize(OUT_3D) / 1024))


def update_boot_preloads(meta_path):
    """Inject `<link rel="modulepreload">` tags for app.js's exact static chunk graph from esbuild's metafile."""
    idx_path = os.path.join(UI, "index.html")
    if not os.path.isfile(idx_path) or not os.path.isfile(meta_path):
        return
    start_mark, end_mark = "<!-- PRELOAD_CHUNKS:START -->", "<!-- PRELOAD_CHUNKS:END -->"
    with open(idx_path, "r", encoding="utf-8") as fh:
        html = fh.read()
    a, b = html.find(start_mark), html.find(end_mark)
    if a < 0 or b < a:
        return
    with open(meta_path, "r", encoding="utf-8") as fh:
        meta = json.load(fh)
    outputs = meta.get("outputs", {})
    norm = lambda p: p.replace("\\", "/")
    by_rel = {norm(k): v for k, v in outputs.items()}
    entry_key = next((k for k in by_rel if k == "ui/app.js" or k.endswith("/ui/app.js")), None)
    seen, order, queue = set(), [], [entry_key] if entry_key else []
    while queue:
        cur = queue.pop(0)
        info = by_rel.get(cur) or {}
        for imp in info.get("imports", []):
            if imp.get("kind") != "import-statement":
                continue
            target = norm(imp.get("path", ""))
            if not target.endswith(".js") or "/chunks/" not in target and not target.startswith("chunks/"):
                continue
            name = os.path.basename(target)
            if name in seen:
                continue
            full = os.path.join(CHUNKS_DIR, name)
            if os.path.isfile(full) and os.path.getsize(full) > 2:
                seen.add(name)
                order.append(name)
                queue.append(target)
    for name in order:  # nearly all of it runs at once: compiled whole on a thread of its own (V8's hint), not piecemeal on the page's
        path = os.path.join(CHUNKS_DIR, name)
        with open(path, encoding="utf-8") as fh:
            code = fh.read()
        with open(path, "w", encoding="utf-8") as fh:
            fh.write("//# allFunctionsCalledOnLoad\n" + code)
    tags = "\n".join(f'<link rel="modulepreload" href="chunks/{name}">' for name in order)
    block = f"{start_mark}\n{tags}\n{end_mark}" if tags else f"{start_mark}{end_mark}"
    updated = html[:a] + block + html[b + len(end_mark):]
    if updated != html:
        with open(idx_path, "w", encoding="utf-8") as fh:
            fh.write(updated)


def content_id(path):
    """The start of a file's SHA-256, which ui/manifest.json holds whole."""
    with open(path, "rb") as fh:
        return hashlib.sha256(fh.read()).hexdigest()[:12]


def name_by_content():
    """`app.js?v=<content>` in index.html, and the same for app.css and themes.js: these keep their names from one build to
    the next, and WebKit takes a script it still has in memory without asking the server, a page that was just loaded again
    too. It then ran the old code beside the new styles until the app was restarted. index.html itself is always asked for."""
    idx_path = os.path.join(UI, "index.html")
    if not os.path.isfile(idx_path):
        return
    for name in os.listdir(CHUNKS_DIR):   # one that imports app.js by its bare name would run the page a second time
        with open(os.path.join(CHUNKS_DIR, name), encoding="utf-8") as fh:
            if re.search(r"""(from|import)\s*\(?["']\.\./app\.js""", fh.read()):
                sys.exit("ui/chunks/%s imports app.js: see name_by_content in ui/build.py" % name)
    with open(idx_path, "r", encoding="utf-8") as fh:
        html = fh.read()
    updated = html
    for name in ("app.js", "app.css", "themes.js"):
        pattern = r'(?<=")%s(\?v=[0-9a-f]+)?(?=")' % re.escape(name)
        if not re.search(pattern, updated):
            sys.exit("ui/index.html does not load %s" % name)
        updated = re.sub(pattern, "%s?v=%s" % (name, content_id(os.path.join(UI, name))), updated)
    if updated != html:
        with open(idx_path, "w", encoding="utf-8") as fh:
            fh.write(updated)


def write_manifest():
    """Write ui/manifest.json with SHA-256 checksums for instant LAN UI sync."""
    files = {}
    def add(rel, full):
        if not os.path.isfile(full):
            return
        with open(full, "rb") as fh:
            data = fh.read()
        files[rel] = {"sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}

    for name in ("index.html", "app.js", "app.css", "graph3d.js", "themes.js", "logo.png"):
        add(name, os.path.join(UI, name))
    for sub in ("chunks", "fonts"):
        sub_dir = os.path.join(UI, sub)
        if os.path.isdir(sub_dir):
            for fname in sorted(os.listdir(sub_dir)):
                if sub == "chunks" and not fname.endswith(".js"):
                    continue
                add(f"{sub}/{fname}", os.path.join(sub_dir, fname))
    h = hashlib.sha256()
    for rel in sorted(files):
        h.update(f"{rel}:{files[rel]['sha256']}\n".encode("utf-8"))
    version = read_version()
    manifest = {
        "version": version,
        "built_at": int(time.time()),
        "hash": h.hexdigest(),
        "files": files,
    }
    with open(os.path.join(UI, "manifest.json"), "w", encoding="utf-8") as fh:
        json.dump(manifest, fh, indent=2, sort_keys=True)


if __name__ == "__main__":
    bundle(watch="--watch" in sys.argv[1:])
