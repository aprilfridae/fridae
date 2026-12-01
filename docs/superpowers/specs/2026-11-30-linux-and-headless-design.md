# Fridae on Linux, with a headless mode

## Why

Fridae is meant to be the user's harness for everything, not only for Roblox games (Roblox Studio support is about 10%
of the app and can be left out on Linux). The user will have a Linux laptop soon. They also run two servers at home: a
powerful one running Unraid and a weaker one running Debian. They want Fridae to work fully on all three. The servers
run it with no window, and Fridae on the user's other computers drives them.

## Goals

1. **The full app on a Linux desktop.** Fridae with its window works on a Linux laptop as it does on a Mac: chats with
   every AI it supports, projects, Overview, Settings, Usage, the knowledge vault and RAG, code maps, remote control,
   self-update and alerts. The Linux code written on 2026-11-27 (commit c0d2758, "every piece works on Windows, macOS
   and Linux") is the starting point. It has never been built or run on real Linux, so this work is mostly building
   it, running it, and fixing what breaks.
2. **A headless mode.** The same Fridae runs with no window on a server:
   - Remote control is always on.
   - It is driven from Fridae on another computer on the home network, using the computer chip that already picks
     where a chat runs (remote control, `remote_host.rs` / `remote_client.rs`).
   - The user chooses headless or the full app: a switch at launch, plus a slim build that has no window at all.
3. **The slim headless build runs where desktop graphics libraries are missing.** That means a bare Debian server
   (no WebKitGTK or GTK installed), and a Docker container, which is how Unraid runs apps.

## Non-goals

- Access from outside the home network: no public internet exposure, port forwarding or relay. (A VPS is off the
  table.)
- Using a headless Fridae from a web browser. It is driven only from another Fridae (the user chose this over
  "also in a browser").
- Roblox Studio on Linux. Studio is Windows/Mac only. Everything Roblox-specific may say plainly that it isn't
  available on Linux, as the code already does for some parts.
- A separate server program with its own code. Headless is the same code.

## Anti-goals (a failure even if it works)

- A headless server reachable by computers that were never paired, or a pairing code shown anywhere but the
  server's own terminal and the existing Settings page.
- The Linux work breaking or degrading Windows or macOS builds.
- Two codebases that drift apart.
- Tests that contact github.com, install Ollama or Qdrant, use a real AI program, or touch the real
  `~/Documents/Fridae Studios` (the project's standing test rules).

## Constraints

- Rust app (`app-rs`: tao + wry for the window, WebKitGTK on Linux), Python tools packed with PyInstaller
  (`rbxkit.spec`), page in `ui/`. Linux build: `build_linux.py` (AppImage + `.tar.gz`) and the manual
  `.github/workflows/linux-build.yml` (Ubuntu 22.04).
- Remote control on Linux already shares the Mac's `cfg(unix)` code: openssl-made certificate, native-tls (OpenSSL on
  Linux), `getifaddrs`, and `poll`. Note: the Mac-only PKCS#12 change made today is `cfg(target_os = "macos")`, so
  Linux keeps `from_pkcs8`.
- Discovery is a UDP broadcast on 47529, TLS on 47530–47539. Pairing by typed address already exists.
- Main branch only, no new branches. Nothing is committed or pushed without the user's word.

## Approaches considered

1. **Same program, headless switch, and a slim no-window build (chosen).** One codebase. A cargo feature (`window`,
   on by default) gates tao/wry/arboard and the window code. The full build can also start headless with `--headless`.
   The slim build drops the feature and the GTK/WebKit libraries. Driven from another Fridae through remote control.
2. **Headless that also serves the page to any browser on the network**, behind a password. Handier, but it needs a
   sign-in page and more security. The user chose not to do this now.
3. **A separate small server program.** Two programs to keep in step. Rejected.

## The design

### Full app on Linux

- Build with `build_linux.py` on a real Linux machine. Get every Rust and Python test passing on Linux, as they do on
  the Mac and Windows; a test that truly can't apply on Linux is skipped with its reason.
- Run the app and walk through every screen and main flow:
  - first run and setup;
  - a chat with each AI that installs on Linux (Claude Code, Codex, OpenCode, Gemini CLI, Cursor's CLI where it
    exists);
  - projects and Overview (the 3D graph needs WebGL in WebKitGTK);
  - Settings, Usage and Promos;
  - the vault and RAG;
  - code maps;
  - remote control both ways with the Mac;
  - alerts, file dialogs (zenity/kdialog), and opening folders and links.
- Fix what breaks.
- Packages: keep the AppImage and `.tar.gz`. Add a `.deb` only if it comes cheap (builder's call).

### Headless

- **Starting it:** `Fridae --headless` (full build), or the slim build, which is always headless. It starts the local
  server and remote control, and no window. Remote control is on regardless of the saved setting (`setting_on`).
- **Pairing:**
  - On start, and whenever there are no paired computers, it prints the computer's name, its addresses and ports, and
    a fresh pairing code to the terminal (stdout, so `journalctl` and `docker logs` show it).
  - `Fridae --pair` asks the running instance for a new code and prints it.
  - The user pairs from Fridae on the Mac or laptop, through Settings › Other computers (found by broadcast, or by
    typing the address).
- **Signing in to the AIs on a server:** first version, the user signs in over SSH with each AI's own login (e.g.
  `claude` then `/login`). Headless Fridae finds those sign-ins as it does on a desktop. The Mac page shows a server's
  AI as "not signed in" with a line saying to sign in on that computer. A remote sign-in flow is a later step.
- **Staying up:**
  - A systemd user service file (`fridae-headless.service`) shipped with the Linux packages, with the commands to
    enable it written in DEVELOPING.md and the README.
  - It restarts on failure.
  - It stops cleanly on SIGTERM: it ends running agents as Stop does, and saves state.
- **Docker (Unraid):**
  - A `Dockerfile` that builds or copies the slim build onto a small Debian base, with `git` and the AI CLIs'
    prerequisites (Node for the npm-installed CLIs).
  - Mounts `/data` (Fridae's app data and the work folder) and `/home/fridae` (the AIs' sign-ins).
  - Runs with host networking, so broadcast discovery and 47530 work on the home network.
  - An Unraid template (XML) is a nice-to-have.
  - The image is built locally. It is never pushed to a registry without the user's word.
- **Where things live:** the same Linux paths as the desktop app (`$XDG_DATA_HOME`, `~/.local/share/Fridae Studios`,
  and the work folder as configured). Docker points HOME and XDG at the mounted volumes.

### Testing machine

The work needs a real Linux machine to build and run on. This Mac has none (no Docker, OrbStack or VM). See the open
question below.

### Decisions made on the user's behalf (after the builder check)

- **Builds.** One codebase builds two ways. The full build (`window` feature on) is what's in the AppImage and
  `.tar.gz` today, and it can also start with `--headless`. The slim build (`window` off) ships as its own
  `Fridae-linux-<arch>-headless.tar.gz`, containing a program named `fridae-headless` plus the Python tools. The
  systemd unit runs whichever is installed: `fridae-headless`, or `Fridae --headless`.
- **Pairing codes in logs.** Codes are already one-time, expire (`CODE_LIFE`), and stop after too many wrong tries.
  So printing them to stdout, which ends up in `journalctl` and `docker logs` (both readable only by the server's
  admin), counts as "the server's own terminal".
- **How `--pair` reaches the running copy.** A request file in remote control's own private folder (0700, this user
  only). The running copy makes a code and writes it back the same way. No new network port.
- **One copy per user.** A second Fridae for the same user and data folder (headless next to the desktop app, or two
  headless) is refused with a plain message, using a lock file in the app-data folder.
- **Docker.**
  - The image is built locally on the Linux test machine and copies in the prebuilt slim build. It never builds
    Rust inside.
  - It runs as a user set by `PUID`/`PGID` (Unraid's usual 99:100 by default). That user owns the mounted `/data`
    and `/home/fridae`.
  - It is never pushed to a registry without the user's word.
- **Which Linux versions.** WebKitGTK 4.1, which wry 0.57 uses: Ubuntu 22.04+, Debian 12+, Fedora 38+ and their
  relatives. The AppImage carries its own copy for others. The slim build needs no WebKit/GTK at all.

## Left to the builder

- How the `window` feature is split in `main.rs`, and which modules (e.g. `splash.rs`, `textures.rs`, clipboard) fall
  under it.
- How `--pair` reaches the running instance: a local request to its own server, or a small file in the remote control
  folder.
- How the order of fixes is chosen while walking through the app on Linux.
- Whether to add a `.deb`.
- The Docker base image and the exact AI CLI installs.

## Open question for the user

- Which Linux machine to build and test on: the Debian server over SSH, or a Linux virtual machine on this Mac (e.g.
  OrbStack, which would need installing)? The full app's window also needs a screen: a VM with a desktop, or a virtual
  display (Xvfb) for automated checks only.
