"""`rbx promo ...`: CLI argument parsing and JSON/text output for rbxpromo.tool."""
import json, sys

def _show(data):
    print(json.dumps(data, indent=1, ensure_ascii=False))

def _guarded(fn):
    def run(a):
        from rbxpaths import KitError
        from rbxpromo.recipe import RecipeError
        from rbxpromo.tool import problems_text
        try:
            return fn(a)
        except (KitError, RecipeError, ValueError, FileNotFoundError, RuntimeError) as e:
            sys.exit(problems_text(e))
    return run

def _status(a):
    from rbxpromo import engine
    st = engine.status()
    if a.json:
        return _show(dict(st, folder=engine.engine_dir()))
    for k in ("node", "renderer", "browser", "whisper", "voice", "missing", "download_mb"):
        print("%s: %s" % (k, st[k]))
    print("ready: " + str(st["ready"]).lower())

def _install(a):
    from rbxpromo import engine
    st = engine.status()
    if not st["ready"] and not a.json_progress:
        print("Downloading about %s MB into %s" % (st["download_mb"], engine.engine_dir()), flush=True)
    seen = {}

    def progress(step, fraction):
        if a.json_progress:
            print(json.dumps({"step": step, "fraction": round(fraction, 4)}), flush=True)
            return
        decile = int(fraction * 10)
        if seen.get(step) != decile:
            seen[step] = decile
            print("%s: %d%%" % (step, int(fraction * 100)), flush=True)
    done = engine.install(progress)
    print(json.dumps({"ready": done["ready"], "missing": done["missing"]}) if a.json_progress
          else "ready: " + str(done["ready"]).lower(), flush=True)

def _action(name, **fixed):
    def run(a):
        from rbxpromo import tool
        args = {**{k: getattr(a, k, None) for k in ("paths", "path", "recipe", "text", "voice", "tone", "seed", "best_of", "out", "layout", "lang")}, **fixed}
        step = {"last": -1}

        def progress(x):
            tenth = int(x * 10)
            if tenth != step["last"]:
                step["last"] = tenth
                print("%s: %d%%" % (name, int(x * 100)), file=sys.stderr, flush=True)
        _show(tool.ACTIONS[name](args, progress))
    return _guarded(run)

def register(sub):
    p = sub.add_parser("promo", help="vertical promo videos for a game: probe clips, render, check")
    s = p.add_subparsers(dest="promo_cmd", required=True)
    from rbxpromo import signin
    s.add_parser("account-login",help="Internal sign-in bridge, reads one request from stdin").set_defaults(fn=signin.run)
    for cmd, help_text, fn, opts in (
        ("status", "is the promo engine installed", _guarded(_status), [(("--json",), {"action": "store_true"})]),
        ("install", "download and install the promo engine (resumes where it stopped)", _guarded(_install),
         [(("--json-progress",), {"action": "store_true", "help": "one JSON line per progress step, for the app"})]),
        ("probe", "read clips: length, cuts, loud moments, a frame sheet each", _action("probe"),
         [(("paths",), {"nargs": "+"}), (("--out",), {"help": "folder for the frame sheets"})]),
        ("reference", "break a saved reference video into shots, words and beats", _action("reference"),
         [(("path",), {}), (("--out",), {"help": "folder for the sheet"})]),
        ("voice", "speak text with the local voice (Caramel-2 or Kokoro)", _action("voice"),
         [(("text",), {}), (("--voice",), {"help": "voice name (e.g. caramel-2-female, caramel-2-male, af_heart)"}),
          (("--tone",), {"help": "Caramel-2 delivery tone (normal, thinking, happy, excited, serious, shout)"}),
          (("--seed",), {"type": int, "help": "Caramel-2 random seed"}),
          (("--best-of",), {"dest": "best_of", "type": int, "help": "Caramel-2 takes to pick from (1-4)"}),
          (("--out",), {"help": "wav file to write"})]),
        ("transcribe", "word timings of a voice or song file", _action("transcribe"),
         [(("path",), {}), (("--lang",), {"default": "en"})]),
        ("render", "render a promo.json recipe, then check it", _action("render"),
         [(("recipe",), {}), (("--out",), {"help": "output folder (default: a new folder under work/promos)"})]),
        ("check", "run the safe-area, hook, contrast and loudness checks on a rendered promo", _action("check"),
         [(("path",), {"help": "the promo.mp4"}), (("--recipe",), {"help": "default: promo.json beside the video"}),
          (("--layout",), {"help": "default: layout.json beside the video"})]),
        ("styles", "list the styles with a still of each", _action("styles"),
         [(("--out",), {"help": "folder for the stills"})]),
        ("run-due", "publish any scheduled YouTube/Instagram/TikTok shorts that are now due", _action("run_due"), []),
        ("refresh-stats", "fetch latest view/like/comment/share metrics for posted shorts", _action("refresh_stats"), []),
        ("guides", "list saved Shorts style guides", _action("guide_list"), []),
        ("connections", "list connected YouTube/Instagram/TikTok accounts", _action("connections"), []),
    ):
        x = s.add_parser(cmd, help=help_text)
        for flags, kw in opts:
            x.add_argument(*flags, **kw)
        x.set_defaults(fn=fn)
