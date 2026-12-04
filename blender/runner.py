"""Runs inside Blender (started by rbx.py). Executes user code with the `rbx`
helper module available, then saves the .blend and prints a JSON result line."""
import bpy, sys, os, json, traceback

argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
# The options come as JSON on the command line, or as "@path" naming a JSON file. A file keeps a long script
# off the command line, which Windows cuts off at about 32 KB.
if argv and argv[0].startswith("@"):
    with open(argv[0][1:], encoding="utf-8") as fh:
        opts = json.load(fh)
else:
    opts = json.loads(argv[0]) if argv else {}
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rbxb as rbx  # noqa: E402
if opts.get("work"):
    rbx.WORK = opts["work"]

blend = opts.get("file")
if blend and not os.path.exists(blend):
    # new file: start from an empty scene
    for o in list(bpy.data.objects):
        bpy.data.objects.remove(o, do_unlink=True)
    for c in list(bpy.data.collections):
        bpy.data.collections.remove(c)

scope = {"bpy": bpy, "rbx": rbx, "result": None, "WORK": opts.get("work", "")}
out = {"ok": True}
try:
    if opts.get("code") is not None:
        src = opts["code"]
    else:
        with open(opts["script"], encoding="utf-8") as fh:
            src = fh.read()
    exec(compile(src, opts.get("script") or "<code>", "exec"), scope)
    out["result"] = scope.get("result")
    if blend and not opts.get("nosave"):
        abs_blend = os.path.abspath(blend)
        os.makedirs(os.path.dirname(abs_blend), exist_ok=True)
        bpy.ops.wm.save_as_mainfile(filepath=abs_blend, check_existing=False)
        out["saved"] = blend
except Exception:
    out = {"ok": False, "error": traceback.format_exc()}

# a leading newline, so the marker starts its own line even when the script's last print had no newline
print("\nRBXRESULT " + json.dumps(out, default=str))
sys.stdout.flush()
if not out["ok"]:
    sys.exit(1)
