"""Build Roblox XML files (.rbxmx): the VFX module package and KeyframeSequence animations."""
import json, os, shutil, sys
from xml.sax.saxutils import escape

import rbxpaths
from rbxpaths import KIT, WORK, slurp

HEAD = '<roblox xmlns:xmime="http://www.w3.org/2005/05/xmlmime" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:noNamespaceSchemaLocation="http://www.roblox.com/roblox.xsd" version="4">\n'
IDENTITY = [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1]
PRIORITY = {"Idle": 0, "Movement": 1, "Action": 2, "Action2": 3, "Action3": 4, "Action4": 5, "Core": 1000}
_ref = [0]

def _item(cls, name, props="", children=""):
    _ref[0] += 1
    return ('<Item class="%s" referent="RBX%d"><Properties><string name="Name">%s</string>%s</Properties>%s</Item>\n'
            % (cls, _ref[0], escape(name), props, children))

def _module(name, source):
    return _item("ModuleScript", name, '<ProtectedString name="Source"><![CDATA[%s]]></ProtectedString>'
                 % source.replace("]]>", "]]]]><![CDATA[>"))

def build_vfx_package(out=None):
    out = out or os.path.join(WORK, "package", "RbxKitVFX.rbxmx")
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    mods = "".join(_module(n, slurp(os.path.join(KIT, "studio", n + ".lua"))) for n in ("Emit", "Lightning"))
    with open(out, "w", encoding="utf-8") as f:
        f.write(HEAD + _item("Folder", "VFX", "", mods) + "</roblox>\n")
    return out

def _cframe(name, c):
    tags = ("X", "Y", "Z", "R00", "R01", "R02", "R10", "R11", "R12", "R20", "R21", "R22")
    return '<CoordinateFrame name="%s">%s</CoordinateFrame>' % (name, "".join("<%s>%.6g</%s>" % (t, v, t) for t, v in zip(tags, c)))

def build_animation(data, out):
    kids, root = {}, None
    for part, parent in data["tree"].items():
        if parent is None:
            root = part
        else:
            kids.setdefault(parent, []).append(part)

    def pose(part, poses):
        props = (_cframe("CFrame", poses.get(part, IDENTITY))
                 + '<float name="Weight">%d</float><token name="EasingStyle">0</token><token name="EasingDirection">0</token>'
                 % (1 if part in poses else 0))
        return _item("Pose", part, props, "".join(pose(k, poses) for k in kids.get(part, [])))

    frames = "".join(_item("Keyframe", "Keyframe%d" % i, '<float name="Time">%.5f</float>' % fr["time"], pose(root, fr["poses"]))
                     for i, fr in enumerate(data["frames"]))
    props = '<bool name="Loop">%s</bool><token name="Priority">%d</token>' % (
        "true" if data.get("loop") else "false", PRIORITY.get(data.get("priority", "Action"), 2))
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with open(out, "w", encoding="utf-8") as f:
        f.write(HEAD + _item("KeyframeSequence", data.get("name", "Animation"), props, frames) + "</roblox>\n")
    return out

def stage(path):
    content = rbxpaths.studio_content_dir()
    if not content:
        return None
    dest = os.path.join(content, "rbxkit")
    try:
        os.makedirs(dest, exist_ok=True)
        shutil.copyfile(path, os.path.join(dest, os.path.basename(path)))
    except OSError:
        return None
    return "rbxasset://rbxkit/" + os.path.basename(path)

def _cmd_package(a):
    path = build_vfx_package()
    out, url = {"package": path}, stage(path)
    if url:
        out["local_url"] = url
        out["install_luau"] = ('local objs = game:GetObjects("%s") local vfx = game.ReplicatedStorage:FindFirstChild("VFX") '
                               'or Instance.new("Folder") vfx.Name = "VFX" vfx.Parent = game.ReplicatedStorage '
                               'local added = {} for _, m in ipairs(objs[1]:GetChildren()) do if not vfx:FindFirstChild(m.Name) then '
                               'm.Parent = vfx table.insert(added, m.Name) end end return "added: " .. table.concat(added, ", ")') % url
    print(json.dumps(out, indent=1))

def _cmd_anim(a):
    with open(a.json, encoding="utf-8") as f:
        data = json.load(f)
    try:
        out = rbxpaths.confine(a.out or os.path.splitext(a.json)[0] + ".rbxmx", *rbxpaths.write_roots())
    except rbxpaths.KitError as e:
        sys.exit(str(e))
    print(json.dumps({"animation": build_animation(data, out), "frames": len(data["frames"])}))

def register(sub):
    sub.add_parser("package", help="build work/package/RbxKitVFX.rbxmx (Emit + Lightning modules)").set_defaults(fn=_cmd_package)
    an = sub.add_parser("anim", help="turn an animation JSON baked by rbx.bake_animation into a .rbxmx KeyframeSequence")
    an.add_argument("json")
    an.add_argument("--out")
    an.set_defaults(fn=_cmd_anim)
