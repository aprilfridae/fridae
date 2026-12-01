# Fridae on Linux, with a headless mode: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The full Fridae app builds, passes its tests and runs on Linux. The same code also runs headless, as the
full build with `--headless` or as a slim no-window build, driven from another Fridae over the home network.

**Architecture:** One codebase. A cargo feature `window` (default on) gates tao/wry/arboard and the window code. A new
`headless.rs` holds the no-window run: lock file, remote control forced on, pairing codes printed, `--pair`, and a
clean stop on SIGTERM. Linux packaging gains a headless tarball, a systemd unit and a Docker image. Everything is
built and tested on the Debian server (river@10.0.1.8, Debian 13, x86_64) over SSH.

**Tech Stack:** Rust (tao/wry/WebKitGTK 4.1, native-tls/OpenSSL), Python 3 + PyInstaller, systemd, Docker.

**Spec:** `docs/superpowers/specs/2026-11-30-linux-and-headless-design.md`

## Global Constraints

- Home network only. No public exposure, no browser access to a headless Fridae.
- One codebase. Windows and macOS builds and tests must stay green: `cargo test` and
  `.venv/bin/python -m unittest discover tests` on the Mac after every task that touches shared code.
- No test contacts github.com, installs Ollama or Qdrant, uses a real AI CLI, or touches the real
  `~/Documents/Fridae Studios`.
- Never print secrets. Pairing codes go to stdout only in headless mode (they are one-time, expire with `CODE_LIFE`,
  and lock after too many wrong tries).
- Remote server work happens under `~river/fridae-linux`, Rust under river's own rustup, Python in
  `~/fridae-linux/.venv`. No sudo.
- Main only, no branches, no commits or pushes without the user's word. The Docker image is never pushed.
- Roblox Studio features may say plainly that they are not on Linux.

## Review Focus

1. A headless Fridae started while the desktop Fridae (or a second headless one) runs for the same user: it must
   refuse with a plain message, not fight over ports or files. Covered by the Task 3 lock test.
2. A stale lock file left by a crash (its PID gone): it must not block the next start. Covered by the Task 3 test.
3. `--pair` with no Fridae running: it must say so plainly and exit non-zero, not hang. Covered by the Task 3 test.
4. SIGTERM mid-turn (systemd stop, `docker stop`): agents end as Stop does, with no orphaned AI processes. Covered by
   a Task 3 check on the server.
5. The slim build reaching code that touches the window, clipboard or a file dialog: it must say "not on a headless
   computer", never crash. Covered by the Task 2 feature-off build and test run.

---

### Task 1: Build and test on Linux; fix what fails

**Files:** whatever fails. Likely `app-rs/src/*.rs` cfg gates, `tests/*.py` path or tool assumptions, `build_linux.py`,
`rbxkit.spec`.

- [ ] Sync the working tree to `river@10.0.1.8:~/fridae-linux` with rsync. Exclude `.git`, `build-out`, `.venv`,
      `target`, `node_modules`, `mockups`, `.superpowers` and `.claude`.
- [ ] Install rustup for river (stable, minimal). Create `.venv`, then `pip install` what `build_linux.py`'s docstring
      lists and what the tests import.
- [ ] Run `cargo test` in `app-rs`. Expected: all pass. Fix failures at their cause, gated per OS. Skip a test that
      truly can't apply on Linux, with the reason in its `#[cfg]` or `#[ignore]` text.
- [ ] Run `python -m unittest discover tests`. Expected: OK. Fix as above.
- [ ] Run the Mac's `cargo test` and Python tests after the fixes. Expected: still green.

### Task 2: The `window` feature, so a slim build has no GTK/WebKit

**Files:** `app-rs/Cargo.toml`, `app-rs/src/main.rs`, and modules that use tao/wry/arboard (`splash.rs`,
`textures.rs`, clipboard users).

**Produces:** `cargo build --no-default-features` builds a program with no window code and no GTK/WebKit link. With the
feature off, `main()` always runs `headless::run()` (Task 3).

- [ ] Add `[features] default = ["window"]` and `window = ["dep:tao", "dep:wry", "dep:arboard"]`, making those deps
      optional.
- [ ] Gate the window parts behind `#[cfg(feature = "window")]`. A clipboard or dialog call without the feature
      returns an error reading "Not on a headless computer."
- [ ] On the server: `cargo build --release --no-default-features`, then `ldd` the binary. Expected: no
      `libwebkit2gtk`, `libgtk` or `libjavascriptcore` lines.
- [ ] `cargo test --no-default-features` on the server. Expected: pass.

### Task 3: Headless mode

**Files:** Create `app-rs/src/headless.rs`. Modify `main.rs` (route `--headless`, `--pair`, and the feature-off case)
and `remote_host.rs` (`force_on()`, and a way to get a fresh code without the page).

**Interfaces:**
- `headless::run() -> i32`: takes the lock, then runs the startup that `main()` does before the window
  (`server::start`, `remote_host::force_on`, `vault_sync::watch`, `rag::start_on_launch`). It prints the banner and a
  pairing code, then waits for SIGTERM/SIGINT and stops as quitting does (`agents::shut_down`). Returns the exit code.
- `headless::pair_main() -> i32`: implements `--pair`.
- `remote_host::force_on() -> Result<(), String>`: turns on whatever the saved setting says.
- `remote_host::fresh_code() -> Option<String>`: `PAIRING.new_code(now())`, available once remote control is on.
- `headless::Lock`: `fn take(dir: &Path) -> Result<Lock, String>`. The lock file is `fridae.lock`, holding the PID.
  A dead PID's lock is taken over. Dropping the Lock removes the file.
- The pair request lives in the remote control folder (`rc::dir()`): `pair-request`, answered by `pair-answer`, both
  written with `rc::write_private`. The running copy checks for a request about once a second. `--pair` waits up to
  5 s, then reports "Fridae isn't running here (start it with --headless)." with exit code 1.

- [ ] Tests in `headless.rs`:
  - `a_second_copy_is_refused_while_the_first_holds_the_lock`: the second `take` errors, and its message names the
    running PID.
  - `a_lock_left_by_a_dead_process_is_taken_over`: write a lock with PID 999999 (not running); `take` succeeds.
  - `pair_without_a_running_copy_says_so`: `ask_code(dir, Duration::from_millis(200))` returns
    `Err("Fridae isn't running here (start it with --headless).")`.
  - `a_pair_request_is_answered_with_a_fresh_code`: a responder thread answers; `ask_code` returns the code. The
    request and answer files are 0600 and removed afterwards.
- [ ] Implement until they pass. Banner format (stdout):
      `Fridae <version> is running headless on <name>.\n  Pair from another Fridae: Settings › Other computers, address <ip>:<port>\n  Pairing code: <code> (works once, for <n> minutes)\n`.
      It shows every non-loopback IPv4 address. A new code is printed when no computer is paired, and on `--pair`.
- [ ] On the server: start `fridae --headless` from the debug build in the background. Check:
  - the banner;
  - a second start is refused;
  - `--pair` prints a code;
  - `kill -TERM` exits 0 within 10 s, and the lock is gone.

### Task 4: Run the full app on Linux and check it

- [ ] `python build_linux.py` on the server. Expected: `build-out/Fridae-linux-x86_64.tar.gz`. (AppImage only if
      linuxdeploy is present; not required.)
- [ ] Run the unpacked app under `xvfb-run` with a test HOME. Take screenshots of the window with Pillow's
      `ImageGrab` on the Xvfb display, and check:
  - the page loads, with no console errors (read through the app's own log);
  - Overview's 3D graph renders (WebGL);
  - Settings, Usage and Promos open;
  - the file dialog helper finds zenity/kdialog or says it can't.
- [ ] Fix what breaks. Re-run the Linux tests and the Mac tests.

### Task 5: Remote control between the Mac and headless Debian

- [ ] Run the headless build on the server (as in Task 3).
- [ ] From the Mac's own build, use the Mac page in the demo with real remote endpoints, or the unit-level client
      (`remote_client::pair_with`) from a Mac test binary pointed at `10.0.1.8:47530` with the printed code.
      Expected: paired, the fingerprint matches, and a `/m/<machine>/api/...` call returns the server's projects.
- [ ] Discovery: the Mac's broadcast finds the server (UDP 47529). If the server has a firewall, note it in the docs
      rather than changing it.

### Task 6: Packaging: headless tarball, systemd unit, Docker image

**Files:** `build_linux.py` (a `--headless` mode that writes `Fridae-linux-<arch>-headless.tar.gz` with
`fridae-headless` plus the Python tools), create `packaging/linux/fridae-headless.service`, create
`packaging/docker/Dockerfile`, `packaging/docker/entrypoint.sh` and `packaging/docker/unraid-template.xml`.

- [ ] The systemd user unit: `ExecStart=%h/.local/opt/fridae/fridae-headless`, `Restart=on-failure`,
      `KillSignal=SIGTERM`, `TimeoutStopSec=20`. Install it on the server under river's user systemd and check that it
      starts and stops. `loginctl enable-linger` needs sudo; document it, don't run it.
- [ ] The Dockerfile: `debian:13-slim`, with `git`, `ca-certificates`, `python3`, `nodejs` and `npm`. It copies the
      headless tarball and runs as `PUID`/`PGID` (default 99:100) through `entrypoint.sh`, with volumes `/data` and
      `/home/fridae`. Start it with `--network host`.
- [ ] Build and run the image on the server. This needs river in the docker group; ask the user before that change.
      Expected: `docker logs` shows the banner.
- [ ] Unraid template: XML with the image name (local tag), host network, the two paths and PUID/PGID.

### Task 7: Docs, and a final pass

- [ ] DEVELOPING.md:
  - a "Linux and headless" section: building, `--headless`, `--pair`, the systemd unit, Docker/Unraid, and what is
    not on Linux;
  - fix the stale "Only on Windows and Mac for now" line near the remote control table.
- [ ] README: a short "Run it on a Linux server" section.
- [ ] Final: Mac `cargo test` plus Python tests; Linux `cargo test` (both feature sets) plus Python tests.
- [ ] Ask a fresh reviewer to review the whole change.
