#!/usr/bin/env python3
"""Build Fridae for Linux:  python3 build_linux.py
    ->  build-out/Fridae-linux-<arch>.AppImage   (when linuxdeploy and appimagetool are there)
    ->  build-out/Fridae-linux-<arch>.tar.gz     (always: the plain folder, for people who do not want an AppImage)
The server build, with no window:  python3 build_linux.py --headless
    ->  build-out/Fridae-linux-<arch>-headless.tar.gz   (fridae-headless and the tools; needs no GTK or WebKit to run)

Needs Rust (cargo), the WebKitGTK and GTK development packages (Debian/Ubuntu: libwebkit2gtk-4.1-dev libgtk-3-dev
libsoup-3.0-dev libjavascriptcoregtk-4.1-dev libssl-dev pkg-config build-essential), and PyInstaller, numpy, pillow,
opencv-python-headless, and graphifyy 0.9 in the Python running this.

The AppImage carries WebKitGTK and GTK with it (linuxdeploy with its GTK plugin, as Tauri's AppImages do), so it runs on
a distribution that does not have them. The .tar.gz does not: it needs the system's webkit2gtk-4.1 (Debian/Ubuntu
package libwebkit2gtk-4.1-0, Fedora webkit2gtk4.1).
Never a .zip: the Windows app updates itself from the first .zip in the latest release (update.rs, `pick_asset`).

Tools for the AppImage, from the environment or PATH:
    LINUXDEPLOY       linuxdeploy (its x86_64/aarch64 AppImage)
    LINUXDEPLOY_GTK   linuxdeploy-plugin-gtk.sh (found by linuxdeploy beside it or on PATH when not set)
    APPIMAGETOOL      appimagetool
Build on the oldest distribution you support (the workflow uses Ubuntu 22.04): the bundled Python and libraries then
run on newer ones.
"""
import os, platform, shutil, stat, subprocess, sys, tarfile

HERE = os.path.dirname(os.path.abspath(__file__))  # <repo>/packaging
KIT = os.path.dirname(HERE)
sys.path[:0] = [HERE, os.path.join(KIT, "python")]
from rbxpaths import VERSION

OUT = os.environ.get("FRIDAE_BUILD_DIR") or os.path.join(KIT, "build-out")
APP_NAME = "Fridae"
# the folder PyInstaller makes (rbxkit.spec's COLLECT name); the window program goes inside it, as on Windows, so
# the app finds fridae-cli and _internal/ui beside itself (paths.rs, PATHS)
TOOLS_NAME = "Fridae"
ARCH = {"amd64": "x86_64", "arm64": "aarch64"}.get(platform.machine().lower(), platform.machine().lower())
# a desktop launcher's file and icon name; StartupWMClass is GTK's default WM class, the program's own name
DESKTOP = """[Desktop Entry]
Type=Application
Name=Fridae
Comment=AI agents for your projects
Exec=Fridae %U
Icon=fridae
Terminal=false
Categories=Development;
Keywords=ai;coding;roblox;assistant;
StartupWMClass=fridae
StartupNotify=true
X-AppImage-Version={version}
"""
# the AppImage's start: GTK's and WebKit's hooks from linuxdeploy's plugins, then the program. The working folder is
# the AppImage's usr folder, where the patched WebKitGTK finds its helper programs (`patch_webkit`); the program
# itself only uses full paths, and the AI tools it starts get their project's folder.
APPRUN = """#!/bin/sh
APPDIR="${APPDIR:-$(dirname "$(readlink -f "$0")")}"
export APPDIR
for hook in "$APPDIR"/apprun-hooks/*.sh; do
    [ -f "$hook" ] && . "$hook"
done
cd "$APPDIR/usr" || exit 1
exec "$APPDIR/usr/lib/fridae/Fridae" "$@"
"""

# the .tar.gz's folder: adds Fridae to the desktop's app list, pointing at the folder wherever it was unpacked
INSTALL_LAUNCHER = """#!/bin/sh
set -eu
# Adds Fridae to your desktop's list of apps (for this folder, wherever you unpacked it).
HERE="$(cd "$(dirname "$0")" && pwd)"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icon_root="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
icons="$icon_root/256x256/apps"
mkdir -p "$apps" "$icons"
cp "$HERE/fridae.png" "$icons/fridae.png"
# Escape Desktop Entry Exec quoting characters (\\, ", $, `) and %, then sed replacement chars (&, |, \\)
desk="$(printf '%s' "$HERE" | sed -e 's/\\\\/\\\\\\\\/g' -e 's/[\\"$`]/\\\\&/g' -e 's/%/%%/g')"
esc="$(printf '%s' "$desk" | sed 's/[&|\\\\]/\\\\&/g')"
sed "s|^Exec=.*|Exec=\\"$esc/Fridae\\" %U|" "$HERE/fridae.desktop" > "$apps/fridae.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$apps" 2>/dev/null || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$icon_root" 2>/dev/null || true
fi
echo "Fridae is in your apps now."
"""


def run(*cmd, **kw):
    print("+", " ".join(str(c) for c in cmd))
    subprocess.run([str(c) for c in cmd], check=True, **kw)


def tool(env_name, *names):
    """A build tool from the environment, else PATH; None when it is not there."""
    set_to = os.environ.get(env_name)
    if set_to:
        return set_to if os.path.exists(set_to) else None
    return next((shutil.which(n) for n in names if shutil.which(n)), None)


def png_icon(dest, size=256):
    """ui/fridae.ico -> a PNG for the launcher."""
    from PIL import Image
    Image.open(os.path.join(KIT, "ui", "fridae.ico")).convert("RGBA").resize((size, size), Image.LANCZOS).save(dest)


def executable(path):
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def asset_name(ext, headless=False):
    """The release file's name: Fridae-linux-x86_64.AppImage, Fridae-linux-x86_64.tar.gz (update.rs picks by these),
    and the server build Fridae-linux-x86_64-headless.tar.gz (which update.rs never picks for the app)."""
    assert ext in ("AppImage", "tar.gz"), ext
    assert not (headless and ext == "AppImage"), "the server build is a .tar.gz only"
    return "Fridae-linux-%s%s.%s" % (ARCH, "-headless" if headless else "", ext)


# the server build's program: the app with no window (app-rs's `window` feature off), always headless
HEADLESS_NAME = "fridae-headless"
SERVICE = os.path.join(KIT, "packaging", "linux", "fridae-headless.service")
HEADLESS_README = """Fridae for a server: no window, with a built-in local web UI and remote pairing (home network only).

  ./fridae-headless                      start it; prints the local web UI and pairing addresses
  ./fridae-headless --web-login FILE     save a single-use link in a new owner-only file
  ./fridae-headless --web-url            print the running server's local web UI link and access token
  ./fridae-headless --enqueue ...        queue a verified task for an always-on agent (--agent, --project, --verify)
  ./fridae-headless --web-host 0.0.0.0   also expose the web UI on your LAN/Tailscale interface (default: 127.0.0.1)
  ./fridae-headless --web-port 8080      use a specific port for the web UI (default: 47528)
  ./fridae-headless --web-allowed-hosts  comma-separated hostnames allowed behind a local TLS reverse proxy
  ./fridae-headless --no-web             disable the browser web UI (remote pairing only)
  ./fridae-headless --pair               a one-time pairing code from the running one (for a computer added by address)
  ./fridae-headless --unpair-all         forget every paired computer (while it is stopped)

Local website (browser):
  Its address opens the server's own page: status, restart, log, storage, AI sign-ins, Bots and routines, plugins, paired
  computers and who is signed in. The app itself is beside it, at /chat.
  By default, the web UI listens on 127.0.0.1:47528. For a remote server, first forward it over SSH:
    ssh -L 47528:127.0.0.1:47528 <user>@<server>
  Open the link saved by --web-login privately, then remove the file. Never send it through logs or chat.
  Links expire after five minutes (FRIDAE_WEB_LOGIN_MINUTES, 1 to 15), after one use, or on server restart.
  Up to five can be outstanding. For a TLS proxy, set FRIDAE_WEB_LOGIN_ORIGIN to the HTTPS origin
  and allow its hostname with --web-allowed-hosts. For a trusted LAN only, explicitly set an HTTP origin
  with the server's private IP and port. HTTP exposes credentials to anyone able to observe that traffic.
  Environment equivalents for systemd / Docker: FRIDAE_WEB_HOST, FRIDAE_WEB_PORT, FRIDAE_WEB_ALLOWED_HOSTS, FRIDAE_NO_WEB=1.

Pairing from Fridae on your Mac or laptop:
  Settings > Other computers, press Pair beside this computer. A server with nothing paired prints a one-time code when
  it starts, and the first computer must enter it; after that, a new computer asks and you press Allow on one that is
  already paired. Pick this computer with the computer chip when you start a chat.

Sign in to each AI here first, over SSH, with its own login (for example run `claude`, then /login).

To keep it running (systemd, for this user):
  mkdir -p ~/.config/systemd/user && cp fridae-headless.service ~/.config/systemd/user/
  systemctl --user daemon-reload && systemctl --user enable --now fridae-headless
  sudo loginctl enable-linger "$USER"     # so it runs while nobody is logged in
The service expects this folder at ~/.local/opt/fridae (edit ExecStart= otherwise).
"""


def strip_bundled_libs(folder):
    """Strip debug info and unneeded symbols from bundled shared libraries inside _internal/."""
    strip_exe = shutil.which("strip")
    internal = os.path.join(folder, "_internal")
    if not strip_exe or not os.path.isdir(internal):
        return
    before = after = count = 0
    for root, _dirs, files in os.walk(internal):
        for name in files:
            if not (name.endswith(".so") or ".so." in name):
                continue
            path = os.path.join(root, name)
            if os.path.islink(path):
                continue
            try:
                sz = os.path.getsize(path)
                r = subprocess.run([strip_exe, "--strip-unneeded", path], capture_output=True)
                if r.returncode == 0:
                    nsz = os.path.getsize(path)
                    before += sz
                    after += nsz
                    count += 1
            except OSError:
                pass
    if count:
        print("Stripped %d bundled libraries: %.1f MB -> %.1f MB (saved %.1f MB)"
              % (count, before / 1e6, after / 1e6, (before - after) / 1e6))


def build_folder(headless=False):
    """The UI bundle, the Rust program and the PyInstaller tools, as one folder. Returns its path. `headless`: the
    server build, with no window (no GTK or WebKit needed to run it)."""
    sys.path.insert(0, os.path.join(KIT, "ui"))
    import build as ui_build
    ui_build.bundle()
    print("Building the %s (Rust) ..." % ("server program" if headless else "window"))
    app_rs = os.path.join(KIT, "app-rs")
    run("cargo", "build", "--release", *(["--no-default-features"] if headless else []), cwd=app_rs)
    # cargo reads a relative CARGO_TARGET_DIR from where it runs (app_rs), so read it the same way here
    target = os.path.join(app_rs, os.environ.get("CARGO_TARGET_DIR") or "target")
    window = os.path.join(target, "release", "fridae")
    print("Building the tools (Python) ...")
    dist, work = os.path.join(OUT, "dist-headless" if headless else "dist"), os.path.join(OUT, "build")
    run(sys.executable, "-m", "PyInstaller", os.path.join(HERE, "rbxkit.spec"), "--noconfirm", "--distpath", dist, "--workpath", work, cwd=KIT)
    folder = os.path.join(dist, TOOLS_NAME)
    strip_bundled_libs(folder)
    if headless:
        shutil.copyfile(window, os.path.join(folder, HEADLESS_NAME))
        executable(os.path.join(folder, HEADLESS_NAME))
        shutil.copyfile(SERVICE, os.path.join(folder, os.path.basename(SERVICE)))
        with open(os.path.join(folder, "README-headless.txt"), "w", encoding="utf-8") as f:
            f.write(HEADLESS_README)
        return folder
    shutil.copyfile(window, os.path.join(folder, APP_NAME))
    executable(os.path.join(folder, APP_NAME))
    png_icon(os.path.join(folder, "fridae.png"))
    with open(os.path.join(folder, "fridae.desktop"), "w") as f:
        f.write(DESKTOP.format(version=VERSION))
    with open(os.path.join(folder, "install-launcher.sh"), "w") as f:
        f.write(INSTALL_LAUNCHER)
    executable(os.path.join(folder, "install-launcher.sh"))
    return folder


def make_tar(folder, headless=False):
    out = os.path.join(OUT, asset_name("tar.gz", headless))
    if os.path.exists(out):
        os.remove(out)
    with tarfile.open(out, "w:gz", compresslevel=9) as t:
        t.add(folder, arcname=HEADLESS_NAME if headless else APP_NAME)
    print("Built", out)
    return out


WEBKIT_TRIPLET = "%s-linux-gnu" % ARCH
WEBKIT_SYSTEM = "/usr/lib/%s/webkit2gtk-4.1" % WEBKIT_TRIPLET
INJECTED_BUNDLE = os.path.join("injected-bundle", "libwebkit2gtkinjectedbundle.so")


def webkit_programs():
    """WebKitGTK's helper programs and its injected bundle, as found on this computer. They are handed to linuxdeploy
    so the libraries they load are carried too (linuxdeploy copies each one itself: the programs into usr/bin, the
    bundle into usr/lib; those copies are removed again by copy_webkit_helpers). Returns (programs, bundle)."""
    if not os.path.isdir(WEBKIT_SYSTEM):
        sys.exit("WebKitGTK's helper folder %s is missing: install libwebkit2gtk-4.1-dev" % WEBKIT_SYSTEM)
    programs = [os.path.join(WEBKIT_SYSTEM, n) for n in sorted(os.listdir(WEBKIT_SYSTEM))
                if n.startswith("WebKit") and n.endswith("Process") and os.path.isfile(os.path.join(WEBKIT_SYSTEM, n))]
    bundle = os.path.join(WEBKIT_SYSTEM, INJECTED_BUNDLE)
    if not programs or not os.path.isfile(bundle):
        sys.exit("WebKitGTK's helper programs or %s are missing from %s" % (INJECTED_BUNDLE, WEBKIT_SYSTEM))
    return programs, bundle


def copy_webkit_helpers(appdir, programs):
    """Run after linuxdeploy. Puts WebKitGTK's helper folder into the AppDir at its real place, usr/lib/<triplet>/
    webkit2gtk-4.1 (where patch_webkit points the library), removes the extra copies linuxdeploy made of the programs
    and the bundle, and sets the real files' library search path to the AppDir's usr/lib, where linuxdeploy put the
    libraries they need."""
    patchelf = shutil.which("patchelf")
    if not patchelf:
        sys.exit("patchelf is needed to fix the WebKitGTK helper programs (linuxdeploy needs it too)")
    inside = os.path.join(appdir, "usr", "lib", WEBKIT_TRIPLET, "webkit2gtk-4.1")
    shutil.rmtree(inside, ignore_errors=True)
    shutil.copytree(WEBKIT_SYSTEM, inside, symlinks=True)
    for name in [os.path.basename(h) for h in programs]:
        extra = os.path.join(appdir, "usr", "bin", name)
        if os.path.lexists(extra):
            os.remove(extra)
        real = os.path.join(inside, name)
        run(patchelf, "--set-rpath", "$ORIGIN/../..", real)
    extra = os.path.join(appdir, "usr", "lib", os.path.basename(INJECTED_BUNDLE))
    if os.path.lexists(extra):
        os.remove(extra)
    run(patchelf, "--set-rpath", "$ORIGIN/../../..", os.path.join(inside, INJECTED_BUNDLE))


def patch_webkit(appdir):
    """WebKitGTK starts its helper programs (WebKitWebProcess, WebKitNetworkProcess) from a folder written into the
    library at build time (/usr/lib/<triplet>/webkit2gtk-4.1). The AppImage carries that folder (copy_webkit_helpers),
    and the path inside the library is made relative ("/usr" -> "././", the same length) so it is found from the
    AppImage's usr folder, where AppRun starts the program (the way Tauri's AppImages do it)."""
    triplet, system = WEBKIT_TRIPLET, WEBKIT_SYSTEM
    old, new = system.encode(), system.replace("/usr", "././", 1).encode()
    assert len(old) == len(new)
    for root, _dirs, files in os.walk(os.path.join(appdir, "usr", "lib")):
        for name in files:
            if name.startswith("libwebkit2gtk-4.1.so") or name.startswith("libjavascriptcoregtk-4.1.so"):
                path = os.path.join(root, name)
                if os.path.islink(path):
                    continue
                with open(path, "rb") as fh:
                    data = fh.read()
                if old in data:
                    with open(path, "wb") as fh:
                        fh.write(data.replace(old, new))
                    print("patched", path)


def make_appimage(folder):
    linuxdeploy, appimagetool = tool("LINUXDEPLOY", "linuxdeploy", "linuxdeploy-%s.AppImage" % ARCH), tool("APPIMAGETOOL", "appimagetool", "appimagetool-%s.AppImage" % ARCH)
    if not linuxdeploy or not appimagetool:
        print("No AppImage: linuxdeploy and appimagetool are needed (set LINUXDEPLOY and APPIMAGETOOL). The .tar.gz is built.")
        return None
    appdir = os.path.join(OUT, "AppDir")
    shutil.rmtree(appdir, ignore_errors=True)
    lib = os.path.join(appdir, "usr", "lib", "fridae")
    shutil.copytree(folder, lib, symlinks=True)
    os.makedirs(os.path.join(appdir, "usr", "bin"))
    os.symlink(os.path.join("..", "lib", "fridae", APP_NAME), os.path.join(appdir, "usr", "bin", APP_NAME))
    desktop, icon = os.path.join(OUT, "fridae.desktop"), os.path.join(OUT, "fridae.png")
    with open(desktop, "w") as f:
        f.write(DESKTOP.format(version=VERSION))
    png_icon(icon)
    env = dict(os.environ, ARCH=ARCH, DEPLOY_GTK_VERSION="3", NO_STRIP="1")
    gtk = os.environ.get("LINUXDEPLOY_GTK")
    if gtk:
        env["PATH"] = os.path.dirname(os.path.abspath(gtk)) + os.pathsep + env.get("PATH", "")
    # the libraries the window needs (GTK, WebKitGTK, libsoup, OpenSSL ...) go into usr/lib; the GTK plugin adds its
    # settings and the hook AppRun runs
    # the WebKitGTK helper programs and injected bundle are handed over too: they load libraries the window itself
    # does not. linuxdeploy copies them flat (usr/bin, usr/lib); copy_webkit_helpers then puts the real ones back
    programs, bundle = webkit_programs()
    extra = [a for h in programs for a in ("--executable", h)] + ["--library", bundle]
    run(linuxdeploy, "--appdir", appdir, "--executable", os.path.join(lib, APP_NAME), *extra, "--desktop-file", desktop, "--icon-file", icon, "--plugin", "gtk", env=env)
    copy_webkit_helpers(appdir, programs)
    patch_webkit(appdir)
    for old in ("AppRun", "AppRun.wrapped"):
        p = os.path.join(appdir, old)
        if os.path.lexists(p):
            os.remove(p)
    with open(os.path.join(appdir, "AppRun"), "w") as f:
        f.write(APPRUN)
    executable(os.path.join(appdir, "AppRun"))
    out = os.path.join(OUT, asset_name("AppImage"))
    if os.path.exists(out):
        os.remove(out)
    run(appimagetool, appdir, out, env=env)
    print("Built", out)
    return out


def main():
    if not sys.platform.startswith("linux"):
        sys.exit("build_linux.py builds on Linux only")
    os.makedirs(OUT, exist_ok=True)
    if "--headless" in sys.argv[1:]:
        make_tar(build_folder(headless=True), headless=True)
        return
    folder = build_folder()
    make_tar(folder)
    make_appimage(folder)


if __name__ == "__main__":
    main()
