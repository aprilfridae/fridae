#!/usr/bin/env python3
"""Build Fridae for macOS:  python3 build_mac.py  ->  build-out/Fridae-macOS.dmg

Needs Rust (cargo), and PyInstaller, numpy, pillow, opencv-python, fastembed 0.9 (the knowledge
index) and graphifyy 0.9 (the code map) in the Python running this (`python3 install.py` installs the libraries).
The download is a .dmg on purpose: the Windows app updates itself from the first .zip in the
latest release, so a Mac .zip there could be installed over a Windows copy.
The app is not signed with an Apple Developer ID, so the first open needs "Open Anyway".
"""
import io, json, os, platform, shutil, struct, subprocess, sys, tempfile, wave

HERE = os.path.dirname(os.path.abspath(__file__))  # <repo>/packaging
KIT = os.path.dirname(HERE)
sys.path[:0] = [HERE, os.path.join(KIT, "python")]
from rbxpaths import VERSION

OUT = os.environ.get("FRIDAE_BUILD_DIR") or os.path.join(KIT, "build-out")
APP_NAME = "Fridae"
# the folder PyInstaller makes (rbxkit.spec's COLLECT name)
TOOLS_NAME = "Fridae"


_MACHO_MAGICS = (
    b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf",
    b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xce",
    b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca",
)


def is_macho(path):
    if os.path.islink(path) or not os.path.isfile(path):
        return False
    try:
        with open(path, "rb") as f:
            return f.read(4) in _MACHO_MAGICS
    except OSError:
        return False


def sign_tools(tools_dir):
    """Ad-hoc sign every Mach-O executable and library under Contents/Resources/tools/.
    `codesign --deep` does not traverse Contents/Resources/, so Apple Silicon requires
    these binaries to be signed explicitly before signing the outer .app bundle."""
    signed = 0
    for root, _dirs, files in os.walk(tools_dir):
        for name in files:
            p = os.path.join(root, name)
            if is_macho(p):
                run("codesign", "--force", "--sign", "-", p)
                signed += 1
    print(f"Ad-hoc signed {signed} Mach-O binaries in Contents/Resources/tools")


def verify_speech_tools(app):
    """Smoke-test the signed bundled fridae-cli speech engine (sherpa_onnx + numpy + serve protocol)
    so macOS AMFI / signature / dynamic-loader regressions fail the build before shipping."""
    cli = os.path.join(app, "Contents", "Resources", "tools", "fridae-cli")
    with tempfile.TemporaryDirectory() as tmp:
        chk = subprocess.run([cli, "--rbx", "stt", "check", "--data", tmp], capture_output=True, text=True, timeout=60)
        if chk.returncode != 0 or "engine: True" not in chk.stdout:
            raise RuntimeError(f"Signed fridae-cli stt check failed (rc={chk.returncode}): stdout={chk.stdout!r} stderr={chk.stderr!r}")

        wav_path = os.path.join(tmp, "silent.wav")
        buf = io.BytesIO()
        with wave.open(buf, "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(16000)
            w.writeframes(b"\x00\x00" * 4800)
        wav = buf.getvalue()
        with open(wav_path, "wb") as f:
            f.write(wav)

        tr = subprocess.run([cli, "--rbx", "stt", "transcribe", "--data", tmp, "--file", wav_path], capture_output=True, text=True, timeout=60)
        if tr.returncode != 0 or not json.loads(tr.stdout.strip()).get("ok"):
            raise RuntimeError(f"Signed fridae-cli stt transcribe smoke failed (rc={tr.returncode}): stdout={tr.stdout!r} stderr={tr.stderr!r}")

        srv = subprocess.run(
            [cli, "--rbx", "stt", "serve", "--data", tmp],
            input=struct.pack("<I", len(wav)) + wav,
            capture_output=True,
            timeout=60,
        )
        if srv.returncode != 0:
            raise RuntimeError(f"Signed fridae-cli stt serve smoke failed (rc={srv.returncode}): stdout={srv.stdout!r} stderr={srv.stderr!r}")
        reply = json.loads(srv.stdout.decode("utf-8", "replace").strip().splitlines()[0])
        if "ok" not in reply:
            raise RuntimeError(f"Signed fridae-cli stt serve returned unexpected JSON: {reply!r}")
    print("Verified signed fridae-cli speech engine (sherpa_onnx + numpy + serve protocol OK)")


def run(*cmd, **kw):
    subprocess.run(list(cmd), check=True, **kw)


def icns(dest):
    """ui/fridae.ico -> AppIcon.icns."""
    with tempfile.TemporaryDirectory() as tmp:
        iconset = os.path.join(tmp, "AppIcon.iconset")
        os.makedirs(iconset)
        from PIL import Image
        img = Image.open(os.path.join(KIT, "ui", "fridae.ico"))
        img = img.convert("RGBA")
        for s in (16, 32, 128, 256, 512):
            img.resize((s, s), Image.LANCZOS).save(os.path.join(iconset, "icon_%dx%d.png" % (s, s)))
            img.resize((s * 2, s * 2), Image.LANCZOS).save(os.path.join(iconset, "icon_%dx%d@2x.png" % (s, s)))
        run("iconutil", "-c", "icns", iconset, "-o", dest)


def main():
    if sys.platform != "darwin":
        sys.exit("build_mac.py builds on a Mac only")
    os.makedirs(OUT, exist_ok=True)
    # the new screens (ui/app.js, ui/app.css) ship with the rest of ui/: bundled again when esbuild is on this Mac,
    # else the committed bundle as it is
    sys.path.insert(0, os.path.join(KIT, "ui"))
    import build as ui_build
    ui_build.bundle()
    print("Building the window (Rust) ...")
    run("cargo", "build", "--release", cwd=os.path.join(KIT, "app-rs"))
    print("Building the tools (Python) ...")
    dist, work = os.path.join(OUT, "dist"), os.path.join(OUT, "build")
    run(sys.executable, "-m", "PyInstaller", os.path.join(HERE, "rbxkit.spec"), "--noconfirm", "--distpath", dist, "--workpath", work, cwd=KIT)

    app = os.path.join(OUT, APP_NAME + ".app")
    shutil.rmtree(app, ignore_errors=True)
    macos = os.path.join(app, "Contents", "MacOS")
    os.makedirs(macos)
    # the tools go in Resources: code signing allows only programs in Contents/MacOS.
    # Never run `strip` on bundled Mach-O libraries here: it invalidates code signatures, and
    # `codesign --deep` does not re-sign files under Contents/Resources/, causing AMFI SIGKILL on Apple Silicon.
    tools_dst = os.path.join(app, "Contents", "Resources", "tools")
    shutil.copytree(os.path.join(dist, TOOLS_NAME), tools_dst, symlinks=True)
    # cargo's output folder: CARGO_TARGET_DIR when it is set (relative to where cargo ran), else app-rs/target
    target = os.path.join(KIT, "app-rs", os.environ.get("CARGO_TARGET_DIR") or "target")
    shutil.copyfile(os.path.join(target, "release", "fridae"), os.path.join(macos, APP_NAME))
    os.chmod(os.path.join(macos, APP_NAME), 0o755)
    res = os.path.join(app, "Contents", "Resources")
    os.makedirs(res, exist_ok=True)
    icns(os.path.join(res, "AppIcon.icns"))
    with open(os.path.join(app, "Contents", "Info.plist"), "w", encoding="utf-8") as f:
        f.write("""<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{n}</string>
<key>CFBundleDisplayName</key><string>{n}</string>
<key>CFBundleIdentifier</key><string>io.github.aprilfridae.fridae-studios</string><!-- kept: macOS ties permissions to it -->
<key>CFBundleVersion</key><string>{v}</string>
<key>CFBundleShortVersionString</key><string>{v}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>{n}</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Fridae finds and connects to your other computers on this network, for remote control (Settings, Other computers).</string>
<key>NSMicrophoneUsageDescription</key><string>Fridae listens while you record a voice message in a chat, and turns your words into text on this computer.</string>
<key>NSBluetoothAlwaysUsageDescription</key><string>Fridae pairs with the Muse app on your phone, when you connect Muse as a Bot.</string>
</dict></plist>
""".format(n=APP_NAME, v=VERSION))
    sign_tools(tools_dst)
    run("codesign", "--force", "--deep", "--sign", "-", app)
    run("codesign", "--verify", "--deep", "--strict", app)
    verify_speech_tools(app)

    dmg = os.path.join(OUT, "Fridae-macOS.dmg")
    with tempfile.TemporaryDirectory() as stage:
        shutil.copytree(app, os.path.join(stage, APP_NAME + ".app"), symlinks=True)
        os.symlink("/Applications", os.path.join(stage, "Applications"))
        if os.path.exists(dmg):
            os.remove(dmg)
        run("hdiutil", "create", "-volname", APP_NAME, "-srcfolder", stage, "-format", "UDZO", "-imagekey", "zlib-level=9", "-ov", dmg)
    print("Built", dmg)

    # Self-installing .tar.gz archive for macOS auto-update on reopen (never a .zip, which Windows picks first).
    arch = "arm64" if platform.machine().lower() in ("arm64", "aarch64") else "x86_64"
    tgz = os.path.join(OUT, f"Fridae-macOS-{arch}.tar.gz")
    if os.path.exists(tgz):
        os.remove(tgz)
    run("tar", "-czf", tgz, "-C", OUT, APP_NAME + ".app")
    print("Built", tgz)


if __name__ == "__main__":
    main()
