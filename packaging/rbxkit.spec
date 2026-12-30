# PyInstaller build for rbxkit. Run build_exe.bat.
# This builds fridae-cli.exe: the tool server and command line that agents start.
# Run build_app.py (or build_exe.bat), which also builds the window and puts the two together.
import os
import sys

HERE = os.path.dirname(os.path.abspath(SPECPATH))  # the repo's top folder (SPECPATH is this file's folder), wherever PyInstaller runs
SRC = os.path.join(HERE, "python")    # the Python tools
sys.path[:0] = [os.path.join(HERE, "packaging"), SRC]
import build_datas  # noqa: E402

datas = [(os.path.join(HERE, d), d) for d in ("blender", "studio", "agents", "rigs", "licenses", "agy-fast")]
# the window's page: index.html, the bundled screens (app.js, app.css), fonts and pictures; not the screens' source
# (ui/src), tests (ui/tests), libraries bundled into app.js (ui/vendor) or the bundling script
for folder, dirs, files in os.walk(os.path.join(HERE, "ui")):
    dirs[:] = [d for d in dirs if not (folder == os.path.join(HERE, "ui") and d in ("src", "tests", "vendor", "__pycache__"))]
    datas += [(os.path.join(folder, f), os.path.relpath(folder, HERE)) for f in files if f not in ("build.py", "tsconfig.json", ".DS_Store")]
# only Fridae's own vault folder (vault/Fridae: its guides, the Studio team and the code's data), file by file; the
# knowledge categories beside it are the maintainer's own vault and never ship, so Knowledge starts empty
datas += build_datas.vault_datas(HERE)
datas.append((os.path.join(HERE, "README.md"), "."))
datas.append((os.path.join(HERE, "THIRD_PARTY.md"), "."))
datas.append((os.path.join(SRC, "rbxcaramel.py"), "tts-runtime"))
# the promo engine's install copies this Remotion project into the engine folder; its node_modules are
# installed there by npm, never shipped (from source, `npm` may have left one here)
for folder, dirs, files in os.walk(os.path.join(HERE, "promo")):
    dirs[:] = [d for d in dirs if d != "node_modules"]
    datas += [
        (os.path.join(folder, f), os.path.relpath(folder, HERE))
        for f in files
        if f not in (".DS_Store", "font_metrics.py") and not f.endswith((".test.mjs", ".test.ts"))
    ]
hidden = ["rbx", "rbxtex", "rbximg", "rbximage", "rbxvideo", "rbxpack", "rbxgen", "rbxkit_mcp", "rbxtools", "rbxpaths",
          "rbxstudio", "rbxproject", "rbxeconomy", "rbxmarket", "rbxresearch", "rbxboard", "rbxvault", "rbxnotes", "rbxupkeep", "rbxskills", "rbxlearn", "rbxmemory_export", "rbxcodemap", "rbxcategories", "rbxstt", "rbxtts", "rbxcaramel",
          "rbxpromo", "rbxpromo.cli", "rbxpromo.tool", "rbxpromo.engine", "rbxpromo.probe", "rbxpromo.reference",
          "rbxpromo.director", "rbxpromo.production", "rbxpromo.takes", "rbxpromo.studio_render", "rbxpromo.explainer",
          "rbxpromo.audio", "rbxpromo.render", "rbxpromo.check", "rbxpromo.recipe", "rbxpromo.guides", "rbxpromo.publish", "rbxpromo.signin", "rbxpromo.soundtrack", "rbxpromo.creative",
          "rbxrag", "rbxrag.chunks", "rbxrag.engine", "rbxrag.stores", "rbxrag.models", "rbxrag.net", "rbxrag.setup",
          "rbxrag.serve", "rbxrag.cli"]
# the knowledge index (rbxrag): fastembed's models run on onnxruntime, count tokens with tokenizers, stem with
# py_rust_stemmers and hash with mmh3 (bm25). Heavy talks to Qdrant over plain HTTP (QdrantHttpStore), so
# qdrant-client, grpcio, pydantic and protobuf are never needed at runtime (~30 MB saved).
from PyInstaller.utils.hooks import collect_all, collect_dynamic_libs, copy_metadata
binaries = []

# Trim test suites, type stubs, C headers, static archives, proto specs and bytecode caches from third-party
# collect_all packages only (never filter project datas such as vault/Roblox/Skills/lihfolk-systems/tests/).
_SKIP_EXTS = (".pyi", ".pyc", ".h", ".hpp", ".a", ".proto")
_SKIP_DIRS = {"tests", "__pycache__", "include", "cmake"}
def _keep_collected(item):
    src = item[0].replace("/", os.sep).replace("\\", os.sep)
    dst = item[1].replace("/", os.sep).replace("\\", os.sep)
    if src.endswith(_SKIP_EXTS) or dst.endswith(_SKIP_EXTS):
        return False
    parts = set(src.split(os.sep)) | set(dst.split(os.sep))
    return not (parts & _SKIP_DIRS)

def _keep_hidden(mod):
    parts = mod.split(".")
    return "tests" not in parts and "test" not in parts and "__pyinstaller" not in parts and not parts[-1].startswith("test_")

# sherpa_onnx (voice messages, rbxstt) carries its own native runtime and reads its version from its metadata
for pkg in ("fastembed", "tokenizers", "py_rust_stemmers", "sherpa_onnx"):
    d, b, h = collect_all(pkg)
    datas += [x for x in d if _keep_collected(x)]
    binaries += [x for x in b if _keep_collected(x)]
    hidden += [m for m in h if _keep_hidden(m)]
# onnxruntime: its own hook (pyinstaller-hooks-contrib) brings the package; only the runtime is needed, not its
# training, quantization and transformers tools (which pull in onnx, sympy and torch when present)
binaries += [x for x in collect_dynamic_libs("onnxruntime") if _keep_collected(x)]
hidden += ["onnxruntime", "onnxruntime.capi._pybind_state", "mmh3", "loguru", "huggingface_hub"]
for dist in ("fastembed", "onnxruntime", "tokenizers", "huggingface-hub", "hf-xet", "py-rust-stemmers", "sherpa-onnx", "sherpa-onnx-core"):
    datas += copy_metadata(dist)
# the code map (rbxcodemap): Graphify (Apache-2.0, see THIRD_PARTY.md) reads code with tree-sitter, one reader package
# per language, each loaded by name only when a file of its language turns up; networkx keeps the map and rapidfuzz
# matches names. All go in whole, with Graphify's own metadata (it reads its version from it).
import pkgutil
for pkg in ["graphify", "networkx", "rapidfuzz", "yaml"] + sorted(m.name for m in pkgutil.iter_modules() if m.name.startswith("tree_sitter")):
    d, b, h = collect_all(pkg)
    datas += [x for x in d if _keep_collected(x)]
    binaries += [x for x in b if _keep_collected(x)]
    hidden += [m for m in h if _keep_hidden(m)]
datas += copy_metadata("graphifyy")

a = Analysis([os.path.join(SRC, "cli_main.py")], pathex=[SRC], datas=datas, binaries=binaries, hiddenimports=hidden, optimize=1,
             excludes=["tkinter", "matplotlib", "scipy", "pandas", "IPython", "pytest", "torch", "tensorflow", "webview", "clr",
                       "onnxruntime.training", "onnxruntime.quantization", "onnxruntime.transformers", "onnxruntime.tools", "onnx", "sympy",
                       "qdrant_client", "grpc", "grpcio", "grpc_tools", "protobuf", "google.protobuf", "portalocker",
                       "pydantic", "pydantic_core", "setuptools", "pkg_resources", "pip", "wheel", "distutils",
                       "pydoc_data", "unittest", "doctest", "pdb", "idlelib", "lib2to3", "ensurepip", "venv", "test",
                       "PIL.ImageTk", "PIL.ImageQt", "numpy.tests", "numpy.testing", "numpy.f2py", "networkx.tests"])
pyz = PYZ(a.pure)

# the window (Fridae.exe) is the Rust program in app-rs; build_app.py puts it beside these tools
# Never strip Mach-O binaries on macOS: stripping invalidates ad-hoc signatures under Contents/Resources/tools/.
cli = EXE(pyz, a.scripts, [], exclude_binaries=True, name="fridae-cli", console=True, strip=(sys.platform == "linux"), upx=False, icon=os.path.join(HERE, "ui", "fridae.ico"))
import shutil
coll = COLLECT(cli, a.binaries, a.datas, name="Fridae", upx=False)

# the Windows start note: the Mac and Linux builds have their own ways in (the .dmg, the AppImage)
if sys.platform == "win32":
    shutil.copyfile(os.path.join(HERE, "install", "START-HERE-app.txt"), os.path.join(DISTPATH, "Fridae", "START HERE.txt"))
