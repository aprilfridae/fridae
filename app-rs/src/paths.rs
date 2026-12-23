//! Where things live, whether the app runs packaged or from the source folder.
//!
//! KIT   read-only program files (ui/, studio/, vault/ ...)
//! HOME  settings and the update staging folder
//! WORK  everything the tools and chats produce

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};

/// The system's file and folder dialogs (rfd, or zenity/kdialog on Linux).
pub mod dialog;

/// The app's name as the user sees it (window title, the Mac's menus): always lowercase, like the wordmark. Folders and
/// the program's file keep their capital (`DATA_DIR`, `EXE_NAME`).
pub const APP: &str = "fridae";
/// App data folder name (`Documents/Fridae Studios`, `%APPDATA%/Fridae Studios`, etc.), kept for compatibility.
pub const DATA_DIR: &str = "Fridae Studios";
pub const VERSION: &str = env!("FRIDAE_VERSION");
pub const UPDATE_REPO: &str = env!("FRIDAE_REPO");
/// Optional 64-hex Ed25519 public key for detached `.sig` release signature verification (free, no paid certs).
pub const UPDATE_PUBKEY: &str = env!("FRIDAE_UPDATE_PUBKEY");
/// Former release repository name; its addresses are still the project's own.
pub const FORMER_REPO: &str = env!("FRIDAE_FORMER_REPO");
/// The app's executable filename on this OS.
pub const EXE_NAME: &str = if cfg!(windows) { "Fridae.exe" } else { "Fridae" };
/// The pre-rename executable filename (kept for older update unpacks / side-by-side installs).
pub const OLD_EXE_NAME: &str = if cfg!(windows) { "Fridae Studios.exe" } else { "Fridae Studios" };
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Paths {
    pub install: PathBuf,
    pub kit: PathBuf,
    pub home: PathBuf,
    pub work: PathBuf,
    /// The packaged Python tools, when this is an installed copy.
    pub cli_exe: Option<PathBuf>,
}

static STARTUP_EXE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Running executable path, resilient to Linux in-place binary replacement (`" (deleted)"` suffix).
pub fn current_exe() -> Option<PathBuf> {
    let startup = STARTUP_EXE.get_or_init(|| env::current_exe().ok().map(|p| resolve_current_exe(p, None)));
    match (env::current_exe().ok(), startup.as_deref()) {
        (Some(raw), s) => Some(resolve_current_exe(raw, s)),
        (None, Some(s)) => Some(s.to_path_buf()),
        (None, None) => None,
    }
}

fn resolve_current_exe(raw: PathBuf, startup: Option<&Path>) -> PathBuf {
    if raw.is_file() {
        return raw;
    }
    if let Some(stripped) = raw
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(" (deleted)"))
        .filter(|n| !n.is_empty())
        .map(|n| raw.with_file_name(n))
        && stripped.is_file()
    {
        return stripped;
    }
    startup.filter(|s| s.is_file()).map(Path::to_path_buf).unwrap_or(raw)
}

pub static PATHS: LazyLock<Paths> = LazyLock::new(|| {
    let mut install = current_exe().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mac_tools = install.join("..").join("Resources").join("tools");
    if cfg!(target_os = "macos") && mac_tools.join("fridae-cli").exists() {
        install = mac_tools.canonicalize().unwrap_or(mac_tools);
    }
    let cli_exe = Some(install.join(if cfg!(windows) { "fridae-cli.exe" } else { "fridae-cli" })).filter(|p| p.exists());
    let has_ui = |p: &Path| p.join("ui").join("index.html").exists();
    let kit = if has_ui(&install.join("_internal")) {
        install.join("_internal")
    } else if has_ui(&install) {
        install.clone()
    } else {
        env::var("FRIDAE_KIT").map(PathBuf::from).unwrap_or_else(|_| install.clone())
    };
    let home = if cli_exe.is_some() { home_dir().join("Documents").join(DATA_DIR) } else { kit.clone() };
    #[cfg(test)]
    let work = test_dir("work");
    #[cfg(not(test))]
    let work = env::var("RBXKIT_WORK").ok().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join("work"));
    Paths { install, kit, home, work, cli_exe }
});

/// Per-PID test working directory (`<temp>/fridae-tests/<pid>/<name>`), sweeping stale runs on first call.
#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    static ROOT: LazyLock<PathBuf> = LazyLock::new(|| {
        let base = env::temp_dir().join("fridae-tests");
        sweep_test_dirs(&base, &env::temp_dir());
        base.join(std::process::id().to_string())
    });
    ROOT.join(name)
}

#[cfg(test)]
fn legacy_test_pid(name: &str) -> Option<u32> {
    const OLD: [&str; 8] = ["fridae-test-work-", "fridae-lock-", "fridae-promotab-", "fridae-media-", "fridae-studio-run-", "fridae-studio-undo-", "fridae-promo-", "fridae-team-"];
    OLD.iter().any(|p| name.starts_with(p)).then(|| name.rsplit('-').next()?.parse().ok()).flatten()
}

#[cfg(test)]
fn test_run_alive(pid: u32, folder: &Path) -> bool {
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let _ = folder;
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
    #[cfg(not(unix))]
    {
        let age = fs::metadata(folder).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        age.is_none_or(|a| a.as_secs() < 86400)
    }
}

#[cfg(test)]
fn sweep_test_dirs(base: &Path, temp: &Path) {
    let mut alive = std::collections::HashMap::new();
    let mut gone = |pid: u32, folder: &Path| !*alive.entry(pid).or_insert_with(|| test_run_alive(pid, folder));
    for e in fs::read_dir(base).into_iter().flatten().flatten() {
        if let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok())
            && gone(pid, &e.path())
        {
            let _ = fs::remove_dir_all(e.path());
        }
    }
    for e in fs::read_dir(temp).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(pid) = legacy_test_pid(&name)
            && e.path().is_dir()
            && gone(pid, &e.path())
        {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// The kit's Studio team folder inside the vault (`roster.json` and `<id>.md` per expert).
pub fn kit_team(kit: &Path) -> PathBuf {
    kit.join("vault").join("Fridae").join("Team")
}

pub fn home_dir() -> PathBuf {
    PathBuf::from(env::var("USERPROFILE").or_else(|_| env::var("HOME")).unwrap_or_default())
}

/// True iff `path` is a plain absolute local-disk path (never UNC / network share, to avoid Windows NTLM leaks).
pub fn on_local_disk(path: &str) -> bool {
    let doubled = ["//", "\\\\", "/\\", "\\/"].iter().any(|s| path.starts_with(s));
    if path.is_empty() || path.contains('\0') || doubled || !Path::new(path).is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(pre)) = Path::new(path).components().next() else { return false };
        let Prefix::Disk(letter) = pre.kind() else { return false };
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        let root: Vec<u16> = format!("{}:\\", letter as char).encode_utf16().chain([0]).collect();
        // SAFETY: nul-terminated UTF-16 drive root valid for the call.
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        return matches!(kind, 2 | 3 | 5 | 6);
    }
    #[allow(unreachable_code)]
    true
}

pub fn packaged() -> bool {
    PATHS.cli_exe.is_some()
}

pub fn work(name: &str) -> PathBuf {
    PATHS.work.join(name)
}

/// Command line that starts the tool server agents connect to.
pub fn mcp_command() -> Vec<String> {
    match &PATHS.cli_exe {
        Some(exe) => vec![exe.display().to_string(), "--mcp".into()],
        None => vec![python().into(), PATHS.kit.join("python").join("rbxkit_mcp.py").display().to_string()],
    }
}

/// Command that runs the rbx tool with `args`, without flashing a console window.
pub fn cli(args: &[&str]) -> Command {
    let mut c = match &PATHS.cli_exe {
        Some(exe) => {
            let mut c = Command::new(exe);
            c.arg("--rbx");
            c
        }
        None => {
            let mut c = Command::new(python());
            c.arg(PATHS.kit.join("python").join("rbx.py"));
            c
        }
    };
    c.args(args);
    quiet(&mut c);
    c
}

/// The Python program: `python` on Windows, `python3` elsewhere.
pub fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

#[allow(unused_variables)]
pub fn quiet(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(NO_WINDOW);
    }
}

/// On Unix, start `c` in its own process group so `end_trees` can end its entire subtree.
pub fn own_group(c: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = c;
}

/// Lower the spawned process's scheduling priority so background indexing spares interactive work.
pub fn low_priority(c: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `libc::setpriority` is async-signal-safe between fork and exec.
        unsafe {
            c.pre_exec(|| {
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(NO_WINDOW | 0x0000_4000);
    }
}

/// Signal leftovers in a finished turn's process group (SIGTERM now, SIGKILL after `STOP_GRACE` if members remain).
pub fn end_group_soon(group: u32) {
    #[cfg(unix)]
    {
        if group <= 1 || group == std::process::id() {
            return;
        }
        signal_group(group, "-TERM");
        if !group_has_members(group) {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(STOP_GRACE);
            if group_has_members(group) {
                signal_group(group, "-KILL");
            }
        });
    }
    #[cfg(not(unix))]
    let _ = group;
}

/// Whether a process group has any member other than its leader.
#[cfg(target_os = "linux")]
fn group_has_members(group: u32) -> bool {
    let Ok(dir) = fs::read_dir("/proc") else { return false };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok().map(|pid| (pid, e.path())))
        .any(|(pid, path)| {
            pid != group
                && fs::read_to_string(path.join("stat"))
                    .ok()
                    .as_deref()
                    .and_then(stat_state_group)
                    .is_some_and(|(s, g)| g == group && s != 'Z' && s != 'X')
        })
}

/// Whether a process group has any member other than its leader.
#[cfg(all(unix, not(target_os = "linux")))]
fn group_has_members(group: u32) -> bool {
    let out = Command::new("ps").args(["-A", "-o", "pid=,pgid="]).run_output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    out.lines().any(|l| {
        let mut w = l.split_whitespace().filter_map(|x| x.parse::<u32>().ok());
        matches!((w.next(), w.next()), (Some(pid), Some(g)) if g == group && pid != group)
    })
}

#[cfg(unix)]
fn poll_until(limit: Duration, step: Duration, mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        if done() { return true; }
        if Instant::now() >= until { return false; }
        std::thread::sleep(step);
    }
}

/// Wait up to `limit` for `pid` to exit without reaping it (keeps pgid reserved for `end_group_soon`).
pub fn leader_exited(pid: u32, limit: Duration) -> bool {
    #[cfg(unix)]
    {
        poll_until(limit, Duration::from_millis(50), || {
            // SAFETY: `siginfo_t` is POD and zeroed before `waitid` fills `si_pid`.
            let mut si: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let rc = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut si, libc::WEXITED | libc::WNOWAIT | libc::WNOHANG) };
            if rc == 0 {
                #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
                let exited = si.si_pid != 0;
                #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")))]
                #[allow(unused_unsafe)]
                let exited = unsafe { si.si_pid() } != 0;
                return exited;
            }
            std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD)
                && unsafe { libc::kill(pid as libc::pid_t, 0) } != 0
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        })
    }
    #[cfg(windows)]
    {
        if pid == 0 {
            return true;
        }
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const WAIT_OBJECT_0: u32 = 0;
        let h = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
        if h == 0 {
            return true;
        }
        let ms = limit.as_millis().min(u32::MAX as u128) as u32;
        let exited = unsafe { WaitForSingleObject(h, ms) } == WAIT_OBJECT_0;
        unsafe { CloseHandle(h) };
        exited
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, limit);
        true
    }
}

/// Stall timeout with no output (longer than the 15-minute `MCP_TOOL_TIMEOUT`).
pub const STALL: Duration = Duration::from_secs(20 * 60);

pub fn stall_message() -> String {
    format!("Nothing came from the AI for {} minutes, so Fridae ended this turn. Send your message again to carry on.", STALL.as_secs() / 60)
}

/// App tools that wait long on purpose (`rbx_team`, texture generation): no stall timer then.
pub fn waits_long(tool: &str) -> bool {
    let t = tool.rsplit("__").next().unwrap_or(tool);
    ["rbx_team", "worktree_swarm", "rbx_texture", "rbx_generate_texture"].iter().any(|w| t == *w || t.ends_with(&format!("_{w}")))
}

/// Stall timeout while a tool call is open (e.g. long builds or test runs).
pub const STALL_WORKING: Duration = Duration::from_secs(60 * 60);

pub fn stalled(quiet: Duration, waiting_long: bool, tool_open: bool) -> bool {
    !waiting_long && quiet >= if tool_open { STALL_WORKING } else { STALL }
}

/// Limit on consecutive `rbx_job` polling with no other tool between (2× 15-minute `JOB_LIFE`).
pub const JOB_POLL_LIMIT: Duration = Duration::from_secs(30 * 60);

pub fn polled_too_long(waiting_since: Option<Instant>) -> bool {
    waiting_since.is_some_and(|t| t.elapsed() >= JOB_POLL_LIMIT)
}

pub fn waits_on_job(tool: &str) -> bool {
    tool == "rbx_job" || tool.ends_with("_rbx_job")
}

pub fn polled_message() -> String {
    format!("The AI did nothing but wait on tool work for {} minutes, longer than any of that work may take, so Fridae ended this turn. Send your message again to carry on.", JOB_POLL_LIMIT.as_secs() / 60)
}

/// SIGTERM-to-SIGKILL grace period for stopped agents (Unix).
pub const STOP_GRACE: Duration = Duration::from_millis(2000);

/// How long Stop waits for a turn to exit before killing its processes.
pub const STOP_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 15 });

pub fn killed_message(ai: &str) -> String {
    format!("{ai} did not stop within {} seconds of Stop, so Fridae ended it.", STOP_WAIT.as_secs())
}

/// Unix: send `sig` (`"-TERM"`, `"-KILL"`, `"-0"`, ...) to process group `group` (never 0, 1, or self).
pub fn signal_group(group: u32, sig: &str) -> bool {
    #[cfg(unix)]
    {
        if group <= 1 || group == std::process::id() {
            return false;
        }
        // Linux counts unreaped zombies in kill(-pgid, 0); check /proc excluding Z/X states.
        #[cfg(target_os = "linux")]
        if sig == "-0" {
            return group_has_live_member(group);
        }
        let sig_num = match sig {
            "-0" | "0" => 0,
            "-TERM" | "TERM" | "-15" => libc::SIGTERM,
            "-KILL" | "KILL" | "-9" => libc::SIGKILL,
            "-INT" | "INT" | "-2" => libc::SIGINT,
            "-HUP" | "HUP" | "-1" => libc::SIGHUP,
            _ => return false,
        };
        unsafe { libc::kill(-(group as libc::pid_t), sig_num) == 0 }
    }
    #[cfg(not(unix))]
    {
        let _ = (group, sig);
        false
    }
}

#[cfg(target_os = "linux")]
fn group_has_live_member(group: u32) -> bool {
    let Ok(dir) = fs::read_dir("/proc") else { return false };
    dir.flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
        .any(|e| fs::read_to_string(e.path().join("stat")).ok().as_deref().and_then(stat_state_group).is_some_and(|(s, g)| g == group && s != 'Z' && s != 'X'))
}

#[cfg(any(target_os = "linux", test))]
fn stat_state_group(stat: &str) -> Option<(char, u32)> {
    let mut w = stat[stat.rfind(')')? + 1..].split_whitespace();
    let state = w.next()?.chars().next()?;
    let _ppid = w.next()?;
    Some((state, w.next()?.parse().ok()?))
}

/// Tail buffer size kept when draining a child's stderr.
pub const TAIL: usize = 64 * 1024;

#[cfg(test)]
pub fn drain_tail(r: impl std::io::Read, cap: usize) -> String {
    let kept = std::sync::Arc::new(Mutex::new(std::collections::VecDeque::new()));
    drain_tail_into(r, cap, &kept);
    tail_text(&kept)
}

pub fn drain_tail_into(mut r: impl std::io::Read, cap: usize, kept: &Mutex<std::collections::VecDeque<u8>>) {
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let mut k = lock(kept);
                k.extend(&buf[..n]);
                let over = k.len().saturating_sub(cap);
                k.drain(..over);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

pub fn tail_text(kept: &Mutex<std::collections::VecDeque<u8>>) -> String {
    let bytes: Vec<u8> = lock(kept).iter().copied().collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

/// Serializes process creation so newly created pipes aren't inherited across concurrent forks on macOS.
fn spawn_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    lock(&LOCK)
}

/// The only sanctioned way to start processes (`clippy.toml` forbids bare `Command::{spawn,output,status}`).
pub trait Start {
    fn start(&mut self) -> std::io::Result<std::process::Child>;
    fn run_output(&mut self) -> std::io::Result<std::process::Output>;
    fn run_status(&mut self) -> std::io::Result<std::process::ExitStatus>;
}

impl Start for Command {
    #[allow(clippy::disallowed_methods)]
    fn start(&mut self) -> std::io::Result<std::process::Child> {
        let _one_at_a_time = spawn_lock();
        self.spawn()
    }

    fn run_output(&mut self) -> std::io::Result<std::process::Output> {
        use std::process::Stdio;
        self.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        self.start()?.wait_with_output()
    }

    fn run_status(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.start()?.wait()
    }
}

/// Build OS opener commands for `what`. On macOS, pass clean `http://` / `https://` URLs straight to
/// `/usr/bin/open <url>` without `--` (URLs never start with `-`), avoiding macOS `open --` quirks on URLs.
fn opener_commands(what: &std::ffi::OsStr) -> Vec<Command> {
    #[cfg(target_os = "macos")]
    if what.to_str().is_some_and(|s| s.starts_with("https://") || s.starts_with("http://")) {
        let mut cmd = Command::new("/usr/bin/open");
        cmd.arg(what);
        return vec![cmd];
    }
    open::commands(what)
}

/// Open a file, folder, or URL with the OS opener (via `Start`).
pub fn open_that(what: impl AsRef<std::ffi::OsStr>) -> std::io::Result<()> {
    let mut last = std::io::Error::other("nothing on this system opens it");
    for mut cmd in opener_commands(what.as_ref()) {
        match cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).run_status() {
            Ok(s) if s.success() => return Ok(()),
            Ok(s) => last = std::io::Error::other(format!("the opener ended with {s}")),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Maximum AI output line length kept in memory.
pub const LINE_CAP: usize = 64 * 1024 * 1024;

/// Line iterator capping each line at `cap` bytes (oversized lines drain and yield `Some(None)`).
pub struct CappedLines<R: std::io::BufRead> {
    r: R,
    cap: usize,
}

impl<R: std::io::BufRead> CappedLines<R> {
    pub fn new(r: R, cap: usize) -> Self {
        CappedLines { r, cap }
    }
}

impl<R: std::io::BufRead> Iterator for CappedLines<R> {
    type Item = Option<Vec<u8>>;
    fn next(&mut self) -> Option<Self::Item> {
        let (mut line, mut over, mut any) = (Vec::new(), false, false);
        loop {
            let buf = match self.r.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            if buf.is_empty() {
                return any.then_some((!over).then_some(line));
            }
            any = true;
            let (take, done) = match buf.iter().position(|&b| b == b'\n') {
                Some(i) => (i, true),
                None => (buf.len(), false),
            };
            if !over {
                if line.len() + take > self.cap {
                    over = true;
                    line = Vec::new();
                } else {
                    line.extend_from_slice(&buf[..take]);
                }
            }
            self.r.consume(if done { take + 1 } else { take });
            if done {
                return Some((!over).then_some(line));
            }
        }
    }
}

/// Host Claude Code / Electron session env vars stripped from every AI subprocess.
pub const CLAUDE_SESSION_VARS: [&str; 13] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
    "CLAUDE_EFFORT",
    "ELECTRON_RUN_AS_NODE",
];

/// Provider API keys stripped from an AI's process so it bills the signed-in plan instead.
pub fn plan_keys(ai: &str) -> &'static [&'static str] {
    match ai {
        "claude" => &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"],
        "cursor" => &["CURSOR_API_KEY"],
        "chatgpt" => &["OPENAI_API_KEY", "CODEX_API_KEY"],
        "opencode" => &[
            "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "OPENROUTER_API_KEY", "GROQ_API_KEY", "XAI_API_KEY", "DEEPSEEK_API_KEY",
            "MISTRAL_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_GENERATIVE_AI_API_KEY", "AWS_BEARER_TOKEN_BEDROCK", "AZURE_OPENAI_API_KEY",
            "CURSOR_API_KEY",
        ],
        _ => &[],
    }
}

/// Common non-provider tokens stripped from child processes (AI subprocesses, `execute_code`, task-queue shells).
pub const COMMON_SECRET_ENV_VARS: [&str; 3] = ["GH_TOKEN", "GITHUB_TOKEN", "FRIDAE_TOKEN"];

/// Static `/bin/sh` startup env vars stripped from child processes (in addition to dynamic `BASH_FUNC_*`).
pub const SHELL_INJECTED_VARS: [&str; 8] = ["BASH_ENV", "ENV", "CDPATH", "SHELLOPTS", "BASHOPTS", "PS4", "IFS", "GLOBIGNORE"];

/// Cached deduplicated list of every provider API key across all configured AIs.
pub fn all_provider_keys_slice() -> &'static [&'static str] {
    static KEYS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        let mut out = Vec::new();
        for ai in AIS {
            for &k in plan_keys(ai) {
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
        out
    });
    &KEYS
}

/// Every provider API key across all configured AIs (deduplicated).
pub fn all_provider_keys() -> Vec<&'static str> {
    all_provider_keys_slice().to_vec()
}

/// Setup switch "Use API keys from my environment" (off by default).
pub fn env_keys_on() -> bool {
    setting_with("use_env_keys", |v| v.and_then(Value::as_bool).unwrap_or(false))
}

/// Whether `key` is a known provider API key, common secret token, host session var, or shell-injected startup var.
pub fn is_secret_or_shell_env(key: &str) -> bool {
    shell_injected(key)
        || CLAUDE_SESSION_VARS.iter().any(|k| key.eq_ignore_ascii_case(k))
        || COMMON_SECRET_ENV_VARS.iter().any(|k| key.eq_ignore_ascii_case(k))
        || all_provider_keys_slice().iter().any(|pk| key.eq_ignore_ascii_case(pk))
        || (key.len() >= 9 && key.as_bytes()[..9].eq_ignore_ascii_case(b"OPENCODE_"))
}

/// Whether `key` is stripped from `ai`'s environment (OpenCode always drops provider keys).
pub fn env_dropped(key: &str, ai: &str) -> bool {
    env_dropped_with(key, ai, env_keys_on())
}

fn env_dropped_with(key: &str, ai: &str, keys_switch: bool) -> bool {
    if keys_switch && ai != "opencode" && plan_keys(ai).iter().any(|pk| key.eq_ignore_ascii_case(pk)) {
        return false;
    }
    shell_injected(key)
        || CLAUDE_SESSION_VARS.iter().any(|k| key.eq_ignore_ascii_case(k))
        || COMMON_SECRET_ENV_VARS.iter().any(|k| key.eq_ignore_ascii_case(k))
        || AIS.iter().any(|a| plan_keys(a).iter().any(|pk| key.eq_ignore_ascii_case(pk)))
}

/// Env vars that `/bin/sh` acts on at startup; never forwarded to app-approved shells.
pub fn shell_injected(key: &str) -> bool {
    key.starts_with("BASH_FUNC_") || SHELL_INJECTED_VARS.contains(&key)
}

/// Names of `ai`'s provider API keys currently set in the app's environment.
pub fn env_keys_present(ai: &str) -> Vec<&'static str> {
    plan_keys(ai).iter().copied().filter(|k| env::var_os(k).is_some_and(|v| !v.is_empty())).collect()
}

/// Strips host session vars, shell-injected vars, all provider API keys, and common secret tokens from `cmd`.
pub fn strip_secret_env(cmd: &mut Command) {
    strip_secret_env_except(cmd, &[]);
}

fn strip_secret_env_except(cmd: &mut Command, keep: &[&str]) {
    let kept = |k: &str| keep.iter().any(|pk| k.eq_ignore_ascii_case(pk));
    for &k in CLAUDE_SESSION_VARS
        .iter()
        .chain(SHELL_INJECTED_VARS.iter())
        .chain(COMMON_SECRET_ENV_VARS.iter())
    {
        if !kept(k) {
            cmd.env_remove(k);
        }
    }
    for &k in all_provider_keys_slice() {
        if !kept(k) {
            cmd.env_remove(k);
        }
    }
    for (k, _) in env::vars_os() {
        let ks = k.to_string_lossy();
        if !kept(&ks) && is_secret_or_shell_env(&ks) {
            cmd.env_remove(&k);
        }
    }
}

pub fn child_env(cmd: &mut Command, ai: &str) {
    child_env_with(cmd, ai, env_keys_on());
}

pub fn child_env_with(cmd: &mut Command, ai: &str, keys_switch: bool) {
    let keep = if keys_switch && ai != "opencode" { plan_keys(ai) } else { &[] };
    strip_secret_env_except(cmd, keep);
    crate::shared_env::apply_for_ai(cmd, ai, keys_switch);
    if ai == "gemini" {
        cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "1");
        if !cfg!(test) {
            quiet_gemini_updater(&home_dir());
        }
    }
}

/// Windows: touch `<home>/.gemini/antigravity-cli/last_check.timestamp` so agy doesn't flash a terminal updater.
pub fn quiet_gemini_updater(home: &Path) {
    #[cfg(windows)]
    {
        let data = home.join(".gemini").join("antigravity-cli");
        if data.is_dir()
            && let Ok(f) = fs::File::options().create(true).append(true).open(data.join("last_check.timestamp"))
        {
            let _ = f.set_modified(SystemTime::now());
        }
    }
    #[cfg(not(windows))]
    let _ = home;
}

/// End each process group (Unix) or process tree (`taskkill /T /F` on Windows), skipping pids 0, 1, and self.
pub fn end_trees(pids: &[u32]) {
    let me = std::process::id();
    let targets: Vec<u32> = pids.iter().copied().filter(|&p| p > 1 && p != me).collect();
    #[cfg(windows)]
    for pid in targets {
        let mut kill = Command::new("taskkill");
        kill.args(["/T", "/F", "/PID", &pid.to_string()]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        quiet(&mut kill);
        let _ = kill.run_status();
    }
    #[cfg(unix)]
    {
        for &g in &targets {
            signal_group(g, "-TERM");
        }
        let mut left = targets;
        poll_until(STOP_GRACE, Duration::from_millis(100), || {
            left.retain(|&g| signal_group(g, "-0"));
            left.is_empty()
        });
        for &g in &left {
            signal_group(g, "-KILL");
        }
    }
}

/// Whether the user's home filesystem is case-insensitive.
pub fn case_blind() -> bool {
    static BLIND: LazyLock<bool> = LazyLock::new(|| {
        let home = home_dir().display().to_string();
        let swapped: String = home.chars().map(|c| if c.is_ascii_lowercase() { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect();
        swapped != home && Path::new(&swapped).exists()
    });
    *BLIND
}

// ----------------------------------------------------------------- settings

static CONFIG_PATH: LazyLock<PathBuf> = LazyLock::new(|| PATHS.home.join("config.json"));

fn config_file_ref() -> &'static Path {
    CONFIG_PATH.as_path()
}

/// The app's settings file. Every AI's rules deny writing it.
pub fn config_file() -> PathBuf {
    CONFIG_PATH.clone()
}

/// Paths no agent's file tools may write, in any mode, as `(path, is_dir)`.
pub fn app_protected() -> Vec<(PathBuf, bool)> {
    let w = &PATHS.work;
    let know = crate::categories::knowledge(&PATHS.home);
    let mut out = Vec::new();
    let mut push = |p: PathBuf, is_dir: bool| {
        if !out.iter().any(|(existing, _)| existing == &p) {
            out.push((p, is_dir));
        }
    };
    push(config_file(), false);
    push(guard_copy(), false);
    push(crate::shared_env::path(), false);
    push(private_dir(), true);
    for f in ["processes.json", "usage.jsonl", "limits.json", "official-plugins.json"] {
        push(w.join(f), false);
    }
    for d in [
        "steer", "processes", "chats", "texture-requests",
        "agent-tools", "before-undo", "tool-pictures", "tool-jobs",
        "antigravity", ".agents", "routines", "promo-cards", "shorts", "no-browser", "chat-index",
    ] {
        push(w.join(d), true);
    }
    for d in [
        crate::accounts::base(),
        crate::github::folder(),
        crate::compact::folder(),
        crate::rag::dir(),
        crate::codemap::root(),
        crate::remote_common::folder(),
        crate::ui_sync::live_dir(),
        crate::update::stage(),
        crate::update::dev_releases_dir(),
        crate::user_theme::config_dir(),
        know.join(".fridae-learning"),
        know.join(".fridae-vault"),
    ] {
        push(d, true);
    }
    out
}

/// Paths no agent may read in any mode (settings, sign-in tokens, keys, private app data, Website Logins vault).
pub fn app_secrets() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    push(config_file());
    push(guard_copy());
    if cfg!(target_os = "macos") {
        // On macOS the private dir is ~/Library/Application Support/Fridae Studios, which also holds OpenCode's
        // store (and its spilled tool output the model is told to read) and added-account state. Deny the private
        // secrets there one by one instead of the whole folder, so OpenCode can still read its own data folder.
        for name in ["server-hooks.json", "server-agents.json", "task-queue.json", "chat-relay", "shorts-connections.json", "elevenlabs.json"] {
            push(private_dir().join(name));
        }
        push(crate::memory::store_dir());
    } else {
        push(private_dir());
    }
    push(crate::github::folder());
    push(crate::remote_common::folder());
    push(private_dir().join("site-credentials.json"));
    push(private_dir().join("shorts-connections.json"));
    push(private_dir().join("elevenlabs.json"));
    for name in ["shorts-login.json", "elevencreative.json", "shorts-audio.json"] {
        push(private_dir().join(name));
    }
    for p in crate::accounts::sign_in_files().into_iter().chain(crate::opencode::sign_in_files()) {
        push(p);
    }
    out
}

/// One place no AI's file tools may write (OpenCode permissions + Gemini ACP gate).
#[derive(Clone, Debug, PartialEq)]
pub enum NoWrite {
    Place(PathBuf),
    HiddenIn(PathBuf),
}

pub fn never_written(home: &Path, more: &[PathBuf]) -> Vec<NoWrite> {
    let mut out: Vec<NoWrite> = more.iter().cloned().map(NoWrite::Place).collect();
    out.extend(app_protected().into_iter().map(|(p, _)| NoWrite::Place(p)));
    if !home.as_os_str().is_empty() {
        out.push(NoWrite::HiddenIn(home.to_path_buf()));
        out.push(NoWrite::Place(home.join("Library")));
    }
    out
}

/// Folders no file tool writes under in Ask me (case-insensitive).
pub const ASK_ME_NEVER_UNDER: &[&str] = &[".git"];

struct ConfigCacheEntry {
    path: PathBuf,
    sig: crate::store_util::FileSig,
    map: Arc<Map<String, Value>>,
    from_own_write: bool,
}

static CONFIG_LOCK: Mutex<()> = Mutex::new(());
static CONFIG_CACHE: RwLock<Option<ConfigCacheEntry>> = RwLock::new(None);

pub(crate) fn load_config_arc() -> Arc<Map<String, Value>> {
    let path = config_file_ref();
    let sig = crate::store_util::FileSig::of(path);
    {
        let g = CONFIG_CACHE.read().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_ref()
            && c.path.as_path() == path
            && c.sig == sig
            && (c.from_own_write || !sig.coarse_and_recent())
        {
            return Arc::clone(&c.map);
        }
    }
    let map = Arc::new(if sig.exists { load_config_at(path) } else { Map::new() });
    *CONFIG_CACHE.write().unwrap_or_else(|e| e.into_inner()) = Some(ConfigCacheEntry {
        path: path.to_path_buf(),
        sig,
        map: Arc::clone(&map),
        from_own_write: false,
    });
    map
}

pub(crate) fn cfg_bool_in(cfg: &Map<String, Value>, key: &str, default: bool) -> bool {
    cfg.get(key).and_then(Value::as_bool).unwrap_or(default)
}

#[allow(dead_code)]
pub(crate) fn cfg_str_in<'a>(cfg: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    cfg.get(key).and_then(Value::as_str)
}

pub fn load_config() -> Map<String, Value> {
    (*load_config_arc()).clone()
}

/// Atomically read, mutate, and write back settings under the process + cross-window locks.
pub fn update_config<R>(change: impl FnOnce(&mut Map<String, Value>) -> R) -> R {
    with_guard(|g, st| update_in(g, st, change))
}

// --------------------------------------------------------- guarded settings

/// Settings that widen what an AI may do or can spend money. While running, in-memory `GUARD` is
/// authoritative; cross-window changes sync via `guard_copy()` outside every AI-accessible folder.
pub const GUARDED: &[&str] = &[
    "allowed_commands", "use_env_keys", "gemini_use_api", "gemini_key", "gemini_images",
    "projects", "plugin_token", "expert_ai", "lead_picks_ai",
    "rag_mode", crate::opencode::PICK_KEY,
    crate::opencode::PICK_SIGNED_KEY, crate::accounts::SETTING, "remote_listen",
    "learning", "learning_save", "learning_models", "skills_cleanup", "skills_merge", "finished_work",
];

/// A guarded setting's human-readable name (Setup wording).
pub fn setting_name(key: &str) -> &'static str {
    match key {
        "allowed_commands" => "programs agents may run",
        "use_env_keys" => "Use API keys from my environment",
        "gemini_use_api" => "paid Gemini textures",
        "gemini_key" => "Gemini API key",
        "gemini_images" => "Agents may generate images with Gemini",
        "projects" => "list of games",
        "plugin_token" => "Studio plugin link",
        "expert_ai" => "Experts table",
        "lead_picks_ai" => "Lead may pick the AI",
        "rag_mode" => "Knowledge index",
        "second_accounts" => "Second accounts",
        "remote_listen" => "Let my other computers connect",
        "learning" => "Learn from my chats",
        "learning_save" => "Save what Fridae learns",
        "learning_models" => "Reviewer models",
        "skills_cleanup" => "Clean up unused skills",
        "skills_merge" => "Merge overlapping skills",
        "finished_work" => "Finished work",
        "opencode_model" | "opencode_model_signed_in" => "OpenCode's model",
        _ => "a setting",
    }
}

/// Where one home folder's settings and its guarded copy live.
pub struct Store {
    pub home: PathBuf,
    pub config: PathBuf,
    pub copy: PathBuf,
}

fn store() -> Store {
    Store { home: PATHS.home.clone(), config: config_file(), copy: guard_copy() }
}

type FileStamp = Option<(Option<SystemTime>, u64)>;

fn file_stamp(p: &Path) -> FileStamp {
    fs::metadata(p).ok().map(|m| (m.modified().ok(), m.len()))
}

#[derive(Default)]
pub struct Guard {
    known: Map<String, Value>,
    version: u64,
    at_start: Option<StartNote>,
    last_meta: Option<(FileStamp, FileStamp)>,
}

#[derive(Clone)]
struct StartNote {
    changes: Vec<(String, String)>,
    file: Map<String, Value>,
    kept: Map<String, Value>,
    unreadable: bool,
}

static GUARD: Mutex<Option<Guard>> = Mutex::new(None);
static GUARD_READY: AtomicBool = AtomicBool::new(false);

fn guard_locked(st: &Store) -> MutexGuard<'static, Option<Guard>> {
    let mut g = lock(&GUARD);
    if g.is_none() {
        *g = Some(start_in(st));
        GUARD_READY.store(true, Ordering::Release);
    }
    g
}

fn with_guard<R>(f: impl FnOnce(&mut Guard, &Store) -> R) -> R {
    let _held = lock(&CONFIG_LOCK);
    let st = store();
    let _across = CopyLock::take(&st.copy);
    let mut g = guard_locked(&st);
    f(g.as_mut().expect("started"), &st)
}

/// The app's private config folder (outside work, games, and kit).
pub fn private_dir() -> PathBuf {
    guard_dir()
}

fn guard_dir() -> PathBuf {
    #[cfg(test)]
    return test_dir("guard-copy");
    #[allow(unreachable_code)]
    private_dir_for(
        &home_dir(),
        if cfg!(target_os = "macos") { "macos" } else if cfg!(windows) { "windows" } else { "linux" },
        env::var_os("APPDATA"),
        env::var_os("XDG_CONFIG_HOME"),
    )
}

fn private_dir_for(home: &Path, os: &str, appdata: Option<std::ffi::OsString>, xdg_config: Option<std::ffi::OsString>) -> PathBuf {
    let set = |v: Option<std::ffi::OsString>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        "macos" => home.join("Library").join("Application Support").join(DATA_DIR),
        "windows" => set(appdata).unwrap_or_else(|| home.join("AppData").join("Roaming")).join(DATA_DIR),
        _ => set(xdg_config).unwrap_or_else(|| home.join(".config")).join(DATA_DIR),
    }
}

fn real_home(home: &Path) -> String {
    home.canonicalize().unwrap_or_else(|_| home.to_path_buf()).display().to_string()
}

/// Guarded-settings copy path for `home`, keyed by a hash of its real path.
pub fn guard_copy_for(home: &Path) -> PathBuf {
    use sha2::Digest;
    let h = sha2::Sha256::digest(real_home(home).as_bytes());
    guard_dir().join(format!("settings-guard-{}.json", hex(&h[..8])))
}

pub fn guard_copy() -> PathBuf {
    guard_copy_for(&PATHS.home)
}

fn guarded_of(cfg: &Map<String, Value>) -> Map<String, Value> {
    GUARDED.iter().filter_map(|k| cfg.get(*k).map(|v| (k.to_string(), v.clone()))).collect()
}

fn load_config_at(path: &Path) -> Map<String, Value> {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default()
}

fn unreadable(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|t| !serde_json::from_str::<Value>(&t).ok().is_some_and(|v| v.is_object()))
}

fn read_copy(st: &Store) -> Option<(u64, Map<String, Value>)> {
    let v: Value = serde_json::from_str(&fs::read_to_string(&st.copy).ok()?).ok()?;
    if v["home"].as_str() != Some(real_home(&st.home).as_str()) {
        return None;
    }
    Some((v["version"].as_u64().unwrap_or(0), guarded_of(v["settings"].as_object()?)))
}

fn write_copy(st: &Store, version: u64, settings: &Map<String, Value>) {
    let mut v = Map::new();
    v.insert("home".into(), Value::from(real_home(&st.home)));
    v.insert("version".into(), Value::from(version));
    v.insert("settings".into(), Value::Object(settings.clone()));
    write_config(&st.copy, &v);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&st.copy, fs::Permissions::from_mode(0o600));
    }
}

fn apply_guarded_keys(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
    for k in GUARDED {
        match src.get(*k) {
            Some(v) => dst.insert(k.to_string(), v.clone()),
            None => dst.remove(*k),
        };
    }
}

fn write_with(st: &Store, known: &Map<String, Value>) {
    keep_unreadable(&st.config);
    let mut cfg = load_config_at(&st.config);
    apply_guarded_keys(&mut cfg, known);
    write_config(&st.config, &cfg);
}

fn sync_from_copy(g: &mut Guard, st: &Store) -> Vec<String> {
    let Some((v, c)) = read_copy(st).filter(|(v, _)| *v > g.version) else { return Vec::new() };
    let taken: Vec<String> = GUARDED.iter().filter(|k| g.known.get(**k) != c.get(**k)).map(|k| k.to_string()).collect();
    g.known = c;
    g.version = v;
    if taken.iter().any(|k| k == "rag_mode") {
        crate::rag::mode_changed();
    }
    taken
}

/// Validate a guarded setting value as routes accept it, naming any dropped entries.
fn checked(key: &str, v: &Value) -> (Option<Value>, Vec<String>) {
    let mut dropped = Vec::new();
    let filter_arr = |v: &Value, dropped: &mut Vec<String>, pred: fn(&Value) -> bool, label: fn(&Value) -> String| {
        let list: Vec<Value> = v
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| {
                let ok = pred(e);
                if !ok {
                    dropped.push(shown_name(&label(e)));
                }
                ok
            })
            .cloned()
            .collect();
        Some(Value::Array(list))
    };
    let out = match key {
        "allowed_commands" => filter_arr(
            v,
            &mut dropped,
            |e| e.as_str().is_some_and(|n| program_name(n).as_deref() == Some(n)),
            |e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string()),
        ),
        "projects" => filter_arr(
            v,
            &mut dropped,
            |e| e["name"].as_str().is_some_and(|n| !n.is_empty()) && e["path"].as_str().is_some_and(|p| Path::new(p).is_absolute()),
            ToString::to_string,
        ),
        "use_env_keys" | "gemini_use_api" | "gemini_images" | "lead_picks_ai" | "opencode_model_signed_in" | "remote_listen" => v.as_bool().map(Value::from),
        "gemini_key" | "plugin_token" => v.as_str().map(Value::from),
        "opencode_model" => v.as_str().filter(|m| crate::expert_ai::model_id_ok(m)).map(Value::from),
        "rag_mode" => v.as_str().filter(|m| crate::rag::MODES.contains(m)).map(Value::from),
        "learning" | "skills_cleanup" | "skills_merge" => v.as_str().filter(|m| matches!(*m, "on" | "off")).map(Value::from),
        "learning_save" => v.as_str().filter(|m| matches!(*m, "now" | "ask")).map(Value::from),
        "finished_work" => v.as_str().filter(|m| matches!(*m, "pull" | "direct")).map(Value::from),
        "learning_models" => v.as_object().filter(|m| m.iter().all(|(ai, model)| matches!(ai.as_str(), "claude" | "gemini" | "cursor" | "opencode" | "chatgpt") && model.as_str().is_some_and(|m| m.is_empty() || crate::expert_ai::model_id_ok(m)))).map(|_| v.clone()),
        "expert_ai" => v.as_object().map(|_| v.clone()),
        "second_accounts" => crate::accounts::checked_setting(v),
        _ => None,
    };
    if out.is_none() {
        dropped.push(format!("{} (not a value it can hold)", setting_name(key)));
    }
    (out, dropped)
}

fn checked_all(m: &Map<String, Value>) -> (Map<String, Value>, Vec<String>) {
    let (mut out, mut dropped) = (Map::new(), Vec::new());
    for (k, v) in m {
        let (c, d) = checked(k, v);
        if let Some(c) = c {
            out.insert(k.clone(), c);
        }
        dropped.extend(d);
    }
    (out, dropped)
}

fn shown_name(s: &str) -> String {
    let v = crate::opencode::visible(s);
    if v.chars().count() > 80 { format!("{}\u{2026}", crate::store_util::clamp_chars(&v, 80)) } else { v }
}

/// Plain-words diff of one guarded setting, never exposing secrets.
fn describe_change(key: &str, file: Option<&Value>, kept: Option<&Value>) -> String {
    let name = setting_name(key);
    match key {
        "projects" => {
            let list = |v: Option<&Value>| -> Vec<(String, String)> {
                v.and_then(Value::as_array).into_iter().flatten().map(|e| (shown_name(e["name"].as_str().unwrap_or("")), shown_name(e["path"].as_str().unwrap_or("")))).collect()
            };
            let (f, k) = (list(file), list(kept));
            let mut parts = Vec::new();
            for (n, p) in &f {
                match k.iter().find(|(kn, _)| kn == n) {
                    None => parts.push(format!("the file also had {n} ({p}), which was taken out")),
                    Some((_, kp)) if kp != p => parts.push(format!("in the file {n} pointed to a different folder, {p}; it was put back to {kp}")),
                    _ => {}
                }
            }
            for (n, p) in k.iter().filter(|(kn, _)| !f.iter().any(|(fname, _)| fname == kn)) {
                parts.push(format!("the file was missing {n} ({p}), which was put back"));
            }
            if parts.is_empty() {
                parts.push("the order differed".into());
            }
            format!("{name}: {}", parts.join("; "))
        }
        "expert_ai" => {
            let row = |v: Option<&Value>, id: &str| -> String {
                v.map(|v| &v[id])
                    .filter(|e| !e.is_null())
                    .map(|e| shown_name(format!("{} {}", e["ai"].as_str().unwrap_or("?"), e["model"].as_str().unwrap_or("")).trim()))
                    .unwrap_or_else(|| "not set".into())
            };
            let mut ids: Vec<String> = [file, kept].iter().flat_map(|v| v.and_then(Value::as_object).into_iter().flat_map(|m| m.keys().cloned())).collect();
            ids.sort();
            ids.dedup();
            let parts: Vec<String> = ids.iter().filter(|id| row(file, id) != row(kept, id)).map(|id| format!("{}: the file said {}, put back to {}", shown_name(id), row(file, id), row(kept, id))).collect();
            format!("{name}: {}", if parts.is_empty() { "the file's table was not one Fridae can read".to_string() } else { parts.join("; ") })
        }
        "allowed_commands" => {
            let names = |v: Option<&Value>| -> Vec<String> {
                v.and_then(Value::as_array).into_iter().flatten().filter_map(|e| e.as_str().or_else(|| e["name"].as_str()).or_else(|| e["path"].as_str())).map(shown_name).collect()
            };
            let (f, k) = (names(file), names(kept));
            let added: Vec<&str> = k.iter().filter(|x| !f.contains(x)).map(String::as_str).collect();
            let dropped: Vec<&str> = f.iter().filter(|x| !k.contains(x)).map(String::as_str).collect();
            let mut parts = Vec::new();
            if !dropped.is_empty() {
                parts.push(format!("the file also had {}, which was taken out", dropped.join(", ")));
            }
            if !added.is_empty() {
                parts.push(format!("the file was missing {}, which was put back", added.join(", ")));
            }
            if parts.is_empty() {
                parts.push("the order or details differed".into());
            }
            format!("{name}: {}", parts.join("; "))
        }
        "opencode_model" | "rag_mode" | "learning" | "learning_save" | "skills_cleanup" | "skills_merge" | "finished_work" => {
            let show = |v: Option<&Value>| v.and_then(Value::as_str).map(shown_name).unwrap_or_else(|| "not set".into());
            format!("{name}: the file said {}, put back to {}", show(file), show(kept))
        }
        "opencode_model_signed_in" => format!("{name}: Fridae's note of when you picked it was changed in the file; put back"),
        "gemini_key" | "plugin_token" => match (file.is_some(), kept.is_some()) {
            (true, false) => format!("{name}: the file had one Fridae did not know; it was removed"),
            (false, true) => format!("{name}: missing from the file; put back"),
            _ => format!("{name}: different in the file; Fridae's was put back"),
        },
        _ => {
            let show = |v: Option<&Value>| v.map_or("not set", |v| match v.as_bool() { Some(true) => "on", Some(false) => "off", None => "set" });
            format!("{name}: the file said {}, put back to {}", show(file), show(kept))
        }
    }
}

fn start_in(st: &Store) -> Guard {
    let broken = unreadable(&st.config);
    if broken {
        keep_unreadable(&st.config);
    }
    let file = guarded_of(&load_config_at(&st.config));
    let Some((version, copy)) = read_copy(st) else {
        let (file, dropped) = checked_all(&file);
        if !dropped.is_empty() {
            write_with(st, &file);
        }
        write_copy(st, 1, &file);
        return Guard { known: file, version: 1, at_start: None, last_meta: Some((file_stamp(&st.config), file_stamp(&st.copy))) };
    };
    let mut changes: Vec<(String, String)> = GUARDED.iter().filter(|k| file.get(**k) != copy.get(**k)).map(|k| (k.to_string(), describe_change(k, file.get(*k), copy.get(*k)))).collect();
    let mut at_start = None;
    if !changes.is_empty() {
        write_with(st, &copy);
        let named: Map<String, Value> = file.iter().filter(|(k, _)| changes.iter().any(|(c, _)| c == *k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        let (file_ok, dropped) = checked_all(&named);
        if !dropped.is_empty() {
            changes.push(("".into(), format!("not taken even from the file, as Setup would not accept them: {}", dropped.join(", "))));
        }
        at_start = Some(StartNote { changes, file: file_ok, kept: copy.clone(), unreadable: broken });
    }
    Guard { known: copy, version, at_start, last_meta: Some((file_stamp(&st.config), file_stamp(&st.copy))) }
}

fn update_in<R>(g: &mut Guard, st: &Store, change: impl FnOnce(&mut Map<String, Value>) -> R) -> R {
    keep_unreadable(&st.config);
    sync_from_copy(g, st);
    let mut cfg = load_config_at(&st.config);
    apply_guarded_keys(&mut cfg, &g.known);
    let before = guarded_of(&cfg);
    let out = change(&mut cfg);
    let mut changed = false;
    for k in GUARDED {
        if before.get(*k) != cfg.get(*k) {
            changed = true;
            match cfg.get(*k) {
                Some(v) => g.known.insert(k.to_string(), v.clone()),
                None => g.known.remove(*k),
            };
        }
    }
    if changed {
        g.version = g.version.max(read_copy(st).map_or(0, |(v, _)| v)) + 1;
        write_copy(st, g.version, &g.known);
    }
    write_config(&st.config, &cfg);
    g.last_meta = Some((file_stamp(&st.config), file_stamp(&st.copy)));
    out
}

fn check_in(g: &mut Guard, st: &Store) -> Vec<String> {
    let other_window: Vec<String> = sync_from_copy(g, st).into_iter().map(|k| format!("window:{k}")).collect();
    let broken = unreadable(&st.config);
    let file = guarded_of(&load_config_at(&st.config));
    let mut back: Vec<String> = GUARDED.iter().filter(|k| file.get(**k) != g.known.get(**k)).map(|k| k.to_string()).collect();
    if !back.is_empty() {
        write_with(st, &g.known);
        if broken {
            back.insert(0, "unreadable".into());
        }
    }
    back.extend(other_window);
    g.last_meta = Some((file_stamp(&st.config), file_stamp(&st.copy)));
    back
}

fn ensure_guard() {
    if !GUARD_READY.load(Ordering::Acquire) {
        start_settings();
    }
}

fn known() -> Map<String, Value> {
    ensure_guard();
    lock(&GUARD).as_ref().map(|g| g.known.clone()).unwrap_or_default()
}

/// Initialize the settings guard and clean up guard copies of deleted homes.
pub fn start_settings() {
    let _held = lock(&CONFIG_LOCK);
    let st = store();
    let _across = CopyLock::take(&st.copy);
    drop(guard_locked(&st));
    #[cfg(not(test))]
    for e in fs::read_dir(guard_dir()).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if !(n.starts_with("settings-guard-") && n.ends_with(".json")) || e.path() == st.copy {
            continue;
        }
        let home = fs::read_to_string(e.path()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["home"].as_str().map(PathBuf::from));
        if home.is_some_and(|h| !h.exists()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Cross-process lock file beside the guard copy (`fridae_lock`, 3s wait, 10s stale break).
struct CopyLock(Option<(PathBuf, String)>);

impl CopyLock {
    fn take(copy: &Path) -> CopyLock {
        let lock_path = copy.with_extension("lock");
        if let Some(d) = lock_path.parent() {
            let _ = fs::create_dir_all(d);
        }
        let (stale, until) = (Duration::from_secs(10), Instant::now() + Duration::from_secs(3));
        loop {
            if let Ok(Some(mine)) = crate::fridae_lock::take(&lock_path) {
                return CopyLock(Some((lock_path, mine)));
            }
            if crate::fridae_lock::is_stale(&lock_path, stale) {
                crate::fridae_lock::break_stale(&lock_path, stale);
            }
            if Instant::now() > until {
                return CopyLock(None);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for CopyLock {
    fn drop(&mut self) {
        if let Some((l, mine)) = &self.0 {
            crate::fridae_lock::free(l, mine);
        }
    }
}

pub(crate) fn setting_with<R>(key: &str, f: impl FnOnce(Option<&Value>) -> R) -> R {
    debug_assert!(GUARDED.contains(&key));
    ensure_guard();
    let g = lock(&GUARD);
    f(g.as_ref().and_then(|x| x.known.get(key)))
}

/// Read a guarded setting from in-memory `GUARD` (Null when unset).
pub fn setting(key: &str) -> Value {
    setting_with(key, |v| v.cloned().unwrap_or(Value::Null))
}

pub(crate) struct StatusGuarded {
    pub gemini: bool,
    pub gemini_api: bool,
    pub gemini_images: bool,
    pub env_keys: bool,
    pub commands: Vec<String>,
    pub put_back: Value,
}

fn start_note_json(note: Option<&StartNote>) -> Value {
    match note {
        Some(n) => json!({"changes": n.changes.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>(), "unreadable": n.unreadable}),
        None => Value::Null,
    }
}

/// Read all guarded fields required by `/api/status` in a single `GUARD` lock acquisition.
pub(crate) fn status_guarded() -> StatusGuarded {
    debug_assert!(GUARDED.contains(&"gemini_key"));
    debug_assert!(GUARDED.contains(&"gemini_use_api"));
    debug_assert!(GUARDED.contains(&"gemini_images"));
    debug_assert!(GUARDED.contains(&"use_env_keys"));
    debug_assert!(GUARDED.contains(&"allowed_commands"));
    let env_gemini = ["GEMINI_API_KEY", "GOOGLE_API_KEY"].into_iter().any(|k| env::var_os(k).is_some_and(|v| !v.is_empty()));
    ensure_guard();
    let g = lock(&GUARD);
    let known = g.as_ref().map(|x| &x.known);
    let get_bool = |k: &str, default: bool| known.and_then(|m| m.get(k)).and_then(Value::as_bool).unwrap_or(default);
    let gemini = env_gemini || known.and_then(|m| m.get("gemini_key")).and_then(Value::as_str).is_some_and(|s| !s.is_empty());
    let gemini_api = gemini && get_bool("gemini_use_api", false);
    let gemini_images = get_bool("gemini_images", true);
    let env_keys = get_bool("use_env_keys", false);
    let commands = known.and_then(|m| m.get("allowed_commands")).and_then(Value::as_array).into_iter().flatten()
        .filter_map(Value::as_str).filter(|n| program_name(n).as_deref() == Some(*n)).map(str::to_string).collect();
    let put_back = start_note_json(g.as_ref().and_then(|x| x.at_start.as_ref()));
    StatusGuarded { gemini, gemini_api, gemini_images, env_keys, commands, put_back }
}

pub fn guarded_settings() -> Map<String, Value> {
    known()
}

#[cfg(test)]
pub fn put_back_at_start() -> Value {
    start_note_json(lock(&GUARD).as_ref().and_then(|x| x.at_start.as_ref()))
}

/// Apply or dismiss the startup guard notice.
pub fn answer_start_note(take_file: bool) -> bool {
    with_guard(|g, st| answer_in(g, st, take_file))
}

fn answer_in(g: &mut Guard, st: &Store, take_file: bool) -> bool {
    let Some(note) = g.at_start.take() else { return false };
    if take_file && !note.unreadable {
        sync_from_copy(g, st);
        let known = g.known.clone();
        update_in(g, st, |cfg| take_file_values(cfg, &note, &known));
        if g.known.get("rag_mode") != known.get("rag_mode") {
            crate::rag::mode_changed();
        }
    }
    true
}

fn take_file_values(cfg: &mut Map<String, Value>, note: &StartNote, known_now: &Map<String, Value>) {
    for (k, _) in note.changes.iter().filter(|(k, _)| GUARDED.contains(&k.as_str())) {
        if known_now.get(k) != note.kept.get(k) {
            continue;
        }
        match note.file.get(k) {
            Some(v) => cfg.insert(k.clone(), v.clone()),
            None => cfg.remove(k),
        };
    }
}

/// Reconcile `config.json` with in-memory guarded settings (and any newer cross-window copy).
pub fn check_settings() -> Vec<String> {
    let _held = lock(&CONFIG_LOCK);
    let st = store();
    if cfg!(not(test)) {
        let stamps = (file_stamp(&st.config), file_stamp(&st.copy));
        let unchanged = lock(&GUARD).as_ref().is_some_and(|g| stamps.0.is_some() && g.last_meta == Some(stamps));
        if unchanged {
            return Vec::new();
        }
    }
    let _across = CopyLock::take(&st.copy);
    let mut g = guard_locked(&st);
    check_in(g.as_mut().expect("started"), &st)
}

/// Human-readable notice for keys restored or synced by `check_settings`.
pub fn put_back_line(keys: &[String]) -> String {
    let unread = keys.first().is_some_and(|k| k == "unreadable");
    let once = |names: Vec<&'static str>| names.iter().enumerate().filter(|(i, n)| !names[..*i].contains(n)).map(|(_, n)| *n).collect::<Vec<_>>();
    let names = once(keys.iter().filter(|k| *k != "unreadable" && !k.starts_with("window:")).map(|k| setting_name(k)).collect());
    let window = once(keys.iter().filter_map(|k| k.strip_prefix("window:")).map(setting_name).collect());
    let mut out = Vec::new();
    if unread {
        out.push(format!(
            "The settings file could not be read (Fridae kept it beside the new one as config.json.bad-<time>), so Fridae wrote its own settings back: {}.",
            names.join(", ")
        ));
    } else if !names.is_empty() {
        out.push(format!("A setting was changed by something other than Fridae ({}), so Fridae put it back as you had it.", names.join(", ")));
    }
    if !window.is_empty() {
        out.push(format!("Settings were changed in another Fridae window ({}); this window uses them now.", window.join(", ")));
    }
    out.push("Change settings in Setup.".into());
    out.join(" ")
}

fn keep_unreadable(path: &Path) {
    let Ok(text) = fs::read_to_string(path) else { return };
    if serde_json::from_str::<Value>(&text).ok().is_some_and(|v| v.is_object()) {
        return;
    }
    let _ = fs::copy(path, path.with_file_name(format!("config.json.bad-{}", stamp())));
}

/// Tune Linux glibc allocator before spawning threads to curb per-thread arena RSS.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const M_MMAP_THRESHOLD: libc::c_int = -3;
        const M_ARENA_MAX: libc::c_int = -8;
        unsafe {
            if env::var_os("MALLOC_ARENA_MAX").is_none() {
                libc::mallopt(M_ARENA_MAX, 2);
            }
            if env::var_os("MALLOC_MMAP_THRESHOLD_").is_none() {
                libc::mallopt(M_MMAP_THRESHOLD, 1024 * 1024);
            }
        }
    }
}

/// Ask glibc on Linux to return freed heap pages to the OS after large batch work.
pub fn return_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Resolve symlink targets up to 40 hops so atomic writes update the target without clobbering the link.
pub fn resolve_symlink_target(path: &Path) -> PathBuf {
    let mut cur = path.to_path_buf();
    for _ in 0..40 {
        let Ok(meta) = fs::symlink_metadata(&cur) else { break };
        if !meta.file_type().is_symlink() {
            break;
        }
        let Ok(next) = fs::read_link(&cur) else { break };
        cur = if next.is_absolute() { next } else { cur.parent().map(|p| p.join(&next)).unwrap_or(next) };
    }
    cur
}

/// Atomically rename `tmp` over `target`, retrying up to 20x on transient Windows sharing/AV locks.
pub fn rename_over(tmp: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let sig = |p: &Path| {
            fs::metadata(p).ok().map(|m| (m.creation_time(), m.last_write_time(), m.file_size(), m.permissions().readonly()))
        };
        let initial = sig(target);
        for attempt in 0..20 {
            match fs::rename(tmp, target) {
                Ok(()) => return Ok(()),
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && attempt < 19 => {
                    if sig(target) != initial {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }
    #[cfg(not(windows))]
    fs::rename(tmp, target)
}

fn write_atomic_inner<F>(path: &Path, private: bool, follow_symlink: bool, durable: bool, write_fn: F) -> std::io::Result<()>
where
    F: FnOnce(&mut fs::File) -> std::io::Result<()>,
{
    let target = if follow_symlink { resolve_symlink_target(path) } else { path.to_path_buf() };
    let dir = target.parent().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent"))?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let base = target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let tmp = dir.join(format!(".{base}.{}-{}-{n}.tmp", std::process::id(), stamp()));
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    }
    let opened = match open.open(&tmp) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir)?;
            #[cfg(unix)]
            if private {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            }
            open.open(&tmp)
        }
        r => r,
    };
    let write_res = opened.and_then(|mut f| {
        write_fn(&mut f)?;
        if durable {
            f.sync_all()?;
        }
        Ok(())
    });
    if let Err(e) = write_res.and_then(|()| rename_over(&tmp, &target)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Crash-safe atomic write via unique sibling temp file + `sync_all()` + `rename_over`.
pub fn write_atomic_with<F>(path: &Path, private: bool, follow_symlink: bool, write_fn: F) -> std::io::Result<()>
where
    F: FnOnce(&mut fs::File) -> std::io::Result<()>,
{
    write_atomic_inner(path, private, follow_symlink, true, write_fn)
}

/// Atomic temp+rename write without blocking `sync_all()` (for high-frequency metadata/queue stores).
pub(crate) fn write_atomic_fast_with<F>(path: &Path, private: bool, follow_symlink: bool, write_fn: F) -> std::io::Result<()>
where
    F: FnOnce(&mut fs::File) -> std::io::Result<()>,
{
    write_atomic_inner(path, private, follow_symlink, false, write_fn)
}

/// Atomic temp+rename write of raw bytes without blocking `sync_all()`.
pub(crate) fn write_atomic_fast_bytes(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;
    write_atomic_inner(path, private, false, false, |f| f.write_all(bytes))
}

/// Crash-safe atomic write of `bytes` to `path`.
pub fn write_atomic_file(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;
    write_atomic_with(path, private, false, |f| f.write_all(bytes))
}

fn write_config(path: &Path, cfg: &Map<String, Value>) {
    use std::io::Write;
    let is_main = path == config_file_ref();
    if let Ok(text) = serde_json::to_string_pretty(cfg)
        && write_atomic_with(path, false, true, |f| f.write_all(text.as_bytes())).is_ok()
    {
        if is_main {
            let entry = ConfigCacheEntry {
                path: path.to_path_buf(),
                sig: crate::store_util::FileSig::of(path),
                map: Arc::new(cfg.clone()),
                from_own_write: true,
            };
            *CONFIG_CACHE.write().unwrap_or_else(|e| e.into_inner()) = Some(entry);
        }
    } else if is_main {
        *CONFIG_CACHE.write().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

// --------------------------------------------------------------- environment
const EXE_CACHE_TTL: Duration = Duration::from_secs(10);

type WhichMap = std::collections::HashMap<String, (Instant, Option<PathBuf>)>;
static WHICH_CACHE: Mutex<Option<(std::ffi::OsString, WhichMap)>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ExeKind {
    Agent,
    Antigravity,
    Codex,
    Cursor,
    Opencode,
    #[cfg(any(windows, target_os = "macos"))]
    StudioMcp,
    Blender,
}

#[derive(PartialEq, Eq)]
struct ExeEnvKey {
    path: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    userprofile: Option<std::ffi::OsString>,
    localappdata: Option<std::ffi::OsString>,
    override_val: Option<std::ffi::OsString>,
    cfg_override: Option<String>,
}

struct ExeCacheEntry {
    at: Instant,
    key: ExeEnvKey,
    found: Option<PathBuf>,
}

static EXE_CACHE: LazyLock<Mutex<std::collections::HashMap<ExeKind, ExeCacheEntry>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

fn exe_env_key(override_var: Option<&str>, need_local: bool, cfg_override: Option<String>) -> ExeEnvKey {
    ExeEnvKey {
        path: env::var_os("PATH"),
        home: env::var_os("HOME"),
        userprofile: env::var_os("USERPROFILE"),
        localappdata: if need_local { env::var_os("LOCALAPPDATA") } else { None },
        override_val: override_var.and_then(env::var_os),
        cfg_override,
    }
}

fn exe_cached(kind: ExeKind, ttl: Duration, key: ExeEnvKey, probe: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    {
        let g = lock(&EXE_CACHE);
        if let Some(entry) = g.get(&kind)
            && entry.at.elapsed() < ttl
            && entry.key == key
        {
            return entry.found.clone();
        }
    }
    let found = probe();
    lock(&EXE_CACHE).insert(kind, ExeCacheEntry { at: Instant::now(), key, found: found.clone() });
    found
}

/// Drop cached `PATH` and executable lookups (call after installing a CLI tool).
pub fn clear_which_cache() {
    {
        let mut g = lock(&WHICH_CACHE);
        if let Some((_, map)) = g.as_mut() {
            map.clear();
        }
    }
    lock(&EXE_CACHE).clear();
}

fn find_on_path(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    #[cfg(windows)]
    const EXTS: &[&str] = &[".exe", ".cmd", ".bat", ""];
    #[cfg(not(windows))]
    const EXTS: &[&str] = &[""];
    env::split_paths(path).find_map(|dir| {
        EXTS.iter().find_map(|ext| {
            let p = dir.join(format!("{name}{ext}"));
            p.is_file().then_some(p)
        })
    })
}

/// Look a program up on PATH (with Windows executable extensions on Windows), cached briefly.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let hit = {
        let mut g = lock(&WHICH_CACHE);
        match g.as_mut() {
            Some((cached_path, map)) if *cached_path != path => {
                *cached_path = path.clone();
                map.clear();
                None
            }
            Some((_, map)) => map.get(name).filter(|(at, _)| at.elapsed() < EXE_CACHE_TTL).map(|(_, p)| p.clone()),
            None => None,
        }
    };
    if let Some(hit) = hit {
        return hit;
    }
    let found = find_on_path(name, &path);
    {
        let mut g = lock(&WHICH_CACHE);
        let (cached_path, map) = g.get_or_insert_with(|| (path.clone(), std::collections::HashMap::new()));
        if *cached_path != path {
            *cached_path = path;
            map.clear();
        }
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(name.to_string(), (Instant::now(), found.clone()));
    }
    found
}

/// Chromium browsers capable of `--app=` mode when the system webview is missing.
pub const BROWSERS: [&str; 7] = ["msedge", "chrome", "google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"];

/// Capture `PATH`, `__MISE_DIFF`, and `JAVA_HOME` from the user's login shell (single-threaded at boot, 3.5s cap).
#[cfg(unix)]
#[allow(clippy::disallowed_methods)] // single-threaded at boot before Start initializes
pub fn capture_login_env() -> Vec<(String, String)> {
    use std::io::Read;
    use std::process::Stdio;

    const BEGIN: &str = "__FRIDAE_ENV_BEGIN__";
    const END: &str = "__FRIDAE_ENV_END__";
    const KEYS: [&str; 3] = ["PATH", "__MISE_DIFF", "JAVA_HOME"];

    let shell = env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty() && Path::new(s).is_file())
        .unwrap_or_else(|| if cfg!(target_os = "macos") { "/bin/zsh".into() } else { "/bin/bash".into() });
    let shell_name = Path::new(&shell).file_name().and_then(|s| s.to_str()).unwrap_or("");
    let script = match shell_name {
        "fish" => format!("printf '%s\\n' '{BEGIN}'; /usr/bin/env; printf '%s\\n' '{END}'"),
        "nu" => format!("print '{BEGIN}'; ^/usr/bin/env; print '{END}'"),
        _ => format!("trap - DEBUG 2>/dev/null || true; printf '%s\\n' '{BEGIN}'; /usr/bin/env; printf '%s\\n' '{END}'"),
    };

    let mut cmd = Command::new(&shell);
    if matches!(shell_name, "fish" | "nu") {
        cmd.args(["-l", "-c", &script]);
    } else {
        cmd.args(["-i", "-l", "-c", &script]);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    own_group(&mut cmd);

    let mut out_vars: Vec<(String, String)> = Vec::new();
    if let Ok(mut child) = cmd.spawn() {
        let pgid = child.id();
        let mut stdout = child.stdout.take();
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut r) = stdout {
                let _ = r.take(512 * 1024).read_to_end(&mut buf);
            }
            buf
        });
        if !poll_until(Duration::from_millis(3500), Duration::from_millis(5), || matches!(child.try_wait(), Ok(Some(_)))) {
            signal_group(pgid, "-KILL");
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Ok(raw) = reader.join() {
            let text = String::from_utf8_lossy(&raw);
            if let Some(after) = text.split(BEGIN).nth(1) {
                let body = after.split(END).next().unwrap_or(after);
                for (k, v) in body.lines().filter_map(|l| l.split_once('=')) {
                    if KEYS.contains(&k) && !v.is_empty() && !out_vars.iter().any(|(ek, _)| ek == k) {
                        out_vars.push((k.to_string(), v.to_string()));
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    if !out_vars.iter().any(|(k, _)| k == "PATH")
        && let Ok(o) = Command::new("/bin/launchctl").args(["getenv", "PATH"]).output()
        && o.status.success()
    {
        let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !p.is_empty() {
            out_vars.push(("PATH".into(), p));
        }
    }
    out_vars
}

/// Standard GUI-launched PATH entries prepended ahead of `now`, deduplicated.
#[cfg_attr(windows, allow(dead_code))]
pub fn gui_path(home: &Path, mac: bool, now: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = vec![home.join(".local").join("bin"), home.join(".opencode").join("bin")];
    if mac {
        dirs.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    } else {
        dirs.extend([home.join(".npm-global").join("bin"), "/home/linuxbrew/.linuxbrew/bin".into(), "/usr/local/bin".into(), "/snap/bin".into()]);
    }
    let mut out = Vec::new();
    for d in dirs.into_iter().chain(now.iter().cloned()) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Sleep-inhibitor command tied to `app_pid` (`caffeinate` on macOS, `systemd-inhibit` on Linux).
#[cfg_attr(windows, allow(dead_code))]
pub fn awake_command(app_pid: u32, mac: bool, exists: impl Fn(&str) -> bool) -> Option<(String, Vec<String>)> {
    let pid = app_pid.to_string();
    if mac {
        let program = "/usr/bin/caffeinate";
        return exists(program).then(|| (program.to_string(), vec!["-i".into(), "-w".into(), pid]));
    }
    let program = ["/usr/bin/systemd-inhibit", "/bin/systemd-inhibit"].into_iter().find(|p| exists(p))?;
    let wait = format!("while kill -0 {pid} 2>/dev/null; do sleep 20; done");
    let args = ["--what=idle:sleep", "--who=Fridae", "--why=A chat is working overnight", "--mode=block", "/bin/sh", "-c", &wait];
    Some((program.to_string(), args.iter().map(|a| a.to_string()).collect()))
}

fn env_or_which(var: &str, bin: &str) -> Option<PathBuf> {
    env::var(var).ok().map(PathBuf::from).filter(|p| p.is_file()).or_else(|| which(bin))
}

pub fn find_agent() -> Option<PathBuf> {
    exe_cached(ExeKind::Agent, EXE_CACHE_TTL, exe_env_key(None, false, None), || {
        which("claude").or_else(|| Some(home_dir().join(".local").join("bin").join(if cfg!(windows) { "claude.exe" } else { "claude" })).filter(|p| p.exists()))
    })
}

pub fn find_antigravity() -> Option<PathBuf> {
    exe_cached(ExeKind::Antigravity, EXE_CACHE_TTL, exe_env_key(Some("FRIDAE_AGY"), cfg!(windows), None), || {
        let local = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from);
        env_or_which("FRIDAE_AGY", "agy").or_else(|| agy_fallbacks(&home_dir(), local.as_deref(), cfg!(windows)).into_iter().find(|p| p.is_file()))
    })
}

fn agy_fallbacks(home: &Path, local: Option<&Path>, windows: bool) -> Vec<PathBuf> {
    if windows {
        local.map(|l| vec![l.join("agy").join("bin").join("agy.exe")]).unwrap_or_default()
    } else {
        vec![home.join(".local").join("bin").join("agy")]
    }
}

pub fn find_codex() -> Option<PathBuf> {
    exe_cached(ExeKind::Codex, EXE_CACHE_TTL, exe_env_key(Some("FRIDAE_CODEX"), cfg!(windows), None), || {
        env_or_which("FRIDAE_CODEX", "codex").or_else(|| windows_cli("codex")).or_else(|| Some(codex_standalone(&home_dir(), cfg!(windows))).filter(|p| p.is_file()))
    })
}

fn codex_standalone(home: &Path, windows: bool) -> PathBuf {
    home.join(".codex").join("packages").join("standalone").join("current").join("bin").join(if windows { "codex.exe" } else { "codex" })
}

// Installers update PATH for future shells. Probe their per-user locations in this process too.
fn windows_cli(tool: &str) -> Option<PathBuf> {
    if !cfg!(windows) { return None; }
    let local = PathBuf::from(env::var_os("LOCALAPPDATA")?);
    if !local.is_absolute() { return None; }
    windows_candidates(&local, tool).into_iter().find(|p| p.is_file())
}

fn windows_candidates(local: &Path, tool: &str) -> Vec<PathBuf> {
    match tool {
        "codex" => vec![local.join("Programs/OpenAI/Codex/bin/codex.exe")],
        "cursor" => vec![local.join("cursor-agent/cursor-agent.exe"), local.join("cursor-agent/cursor-agent.cmd")],
        _ => vec![],
    }
}

pub fn find_cursor() -> Option<PathBuf> {
    exe_cached(ExeKind::Cursor, EXE_CACHE_TTL, exe_env_key(Some("FRIDAE_CURSOR"), cfg!(windows), None), || {
        env_or_which("FRIDAE_CURSOR", "cursor-agent").or_else(|| {
            if cfg!(windows) { windows_cli("cursor") }
            else { Some(home_dir().join(".local").join("bin").join("cursor-agent")).filter(|p| p.is_file()) }
        })
    })
}

pub fn find_opencode() -> Option<PathBuf> {
    exe_cached(ExeKind::Opencode, EXE_CACHE_TTL, exe_env_key(Some("FRIDAE_OPENCODE"), cfg!(windows), None), || {
        #[cfg(windows)]
        {
            opencode_in(env::var_os("FRIDAE_OPENCODE"), env::var_os("PATH"), &home_dir(), &PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()))
        }
        #[cfg(not(windows))]
        {
            env_or_which("FRIDAE_OPENCODE", "opencode").or_else(|| Some(home_dir().join(".opencode").join("bin").join("opencode")).filter(|p| p.is_file()))
        }
    })
}

pub(crate) struct InstalledAis {
    pub claude: bool,
    pub gemini: bool,
    pub chatgpt: bool,
    pub cursor: bool,
    pub opencode: bool,
}

/// Check installed status for all 5 AIs with a single environment snapshot and cache lock on hits.
pub(crate) fn installed_ais() -> InstalledAis {
    let path = env::var_os("PATH");
    let home = env::var_os("HOME");
    let userprofile = env::var_os("USERPROFILE");
    let local = if cfg!(windows) { env::var_os("LOCALAPPDATA") } else { None };
    let ov_agy = env::var_os("FRIDAE_AGY");
    let ov_codex = env::var_os("FRIDAE_CODEX");
    let ov_cursor = env::var_os("FRIDAE_CURSOR");
    let ov_opencode = env::var_os("FRIDAE_OPENCODE");

    let (claude, gemini, chatgpt, cursor, opencode) = {
        let g = lock(&EXE_CACHE);
        let check = |kind: ExeKind, need_local: bool, ov: &Option<std::ffi::OsString>| -> Option<bool> {
            let e = g.get(&kind)?;
            if e.at.elapsed() < EXE_CACHE_TTL
                && e.key.path == path
                && e.key.home == home
                && e.key.userprofile == userprofile
                && e.key.override_val == *ov
                && (!need_local || e.key.localappdata == local)
            {
                Some(e.found.is_some())
            } else {
                None
            }
        };
        let cursor = check(ExeKind::Cursor, cfg!(windows), &ov_cursor);
        (
            check(ExeKind::Agent, false, &None),
            check(ExeKind::Antigravity, cfg!(windows), &ov_agy),
            check(ExeKind::Codex, cfg!(windows), &ov_codex),
            cursor,
            check(ExeKind::Opencode, cfg!(windows), &ov_opencode),
        )
    };
    InstalledAis {
        claude: claude.unwrap_or_else(|| find_agent().is_some()),
        gemini: gemini.unwrap_or_else(|| find_antigravity().is_some()),
        chatgpt: chatgpt.unwrap_or_else(|| find_codex().is_some()),
        cursor: cursor.unwrap_or_else(|| find_cursor().is_some()),
        opencode: opencode.unwrap_or_else(|| find_opencode().is_some()),
    }
}

#[cfg(windows)]
fn opencode_in(set: Option<std::ffi::OsString>, path: Option<std::ffi::OsString>, home: &Path, local: &Path) -> Option<PathBuf> {
    let on_path = |name: &str| path.as_ref().and_then(|p| env::split_paths(p).map(|d| d.join(name)).find(|f| f.is_file()));
    set.map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| on_path("opencode.exe"))
        .or_else(|| on_path("opencode.cmd"))
        .or_else(|| Some(home.join(".opencode").join("bin").join("opencode.exe")).filter(|p| p.is_file()))
        .or_else(|| Some(local.join("Programs").join("ai.opencode.desktop").join("resources").join("opencode-cli.exe")).filter(|p| p.is_file()))
}

/// Supported AIs for new chats on this platform.
pub const AIS: &[&str] = &["claude", "gemini", "chatgpt", "cursor", "opencode"];

pub fn find_ai(kind: &str) -> Option<PathBuf> {
    match kind {
        "gemini" => find_antigravity(),
        "chatgpt" => find_codex(),
        "cursor" => find_cursor(),
        "opencode" => find_opencode(),
        _ => find_agent(),
    }
}

pub(crate) fn default_ai_in(cfg: &Map<String, Value>) -> &'static str {
    ai_choice(cfg.get("chat_ai").and_then(Value::as_str))
}

pub fn default_ai() -> String {
    default_ai_in(&load_config_arc()).to_string()
}

fn ai_choice(saved: Option<&str>) -> &'static str {
    match saved {
        Some("gemini" | "antigravity") => "gemini",
        Some("chatgpt" | "codex") if AIS.contains(&"chatgpt") => "chatgpt",
        Some("cursor") if AIS.contains(&"cursor") => "cursor",
        Some("opencode") if AIS.contains(&"opencode") => "opencode",
        _ => "claude",
    }
}

/// Launch file Roblox Studio creates when its MCP server is enabled.
pub fn studio_mcp() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let key = ExeEnvKey {
            path: None,
            home: env::var_os("HOME"),
            userprofile: env::var_os("USERPROFILE"),
            localappdata: None,
            override_val: None,
            cfg_override: None,
        };
        exe_cached(ExeKind::StudioMcp, EXE_CACHE_TTL, key, || {
            let exe = PathBuf::from("/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP");
            Some(exe).filter(|p| p.exists() && home_dir().join("Library").join("Roblox").join("StudioMCP").exists())
        })
    }
    #[cfg(windows)]
    {
        let key = ExeEnvKey {
            path: None,
            home: None,
            userprofile: None,
            localappdata: env::var_os("LOCALAPPDATA"),
            override_val: None,
            cfg_override: None,
        };
        exe_cached(ExeKind::StudioMcp, EXE_CACHE_TTL, key, || {
            env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|l| PathBuf::from(l).join("Roblox").join("mcp.bat")).filter(|p| p.exists())
        })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

pub const STUDIO_HERE: bool = cfg!(any(windows, target_os = "macos"));
pub const NO_STUDIO_HERE: &str = "Roblox Studio isn't available on Linux. Everything that doesn't need Studio (projects, chats, Rojo files, Blender, textures, promos) still works.";

/// Reject Blender paths inside agent-writable roots (work, kit, home, or project folders).
pub fn blender_ok(p: &Path) -> bool {
    let p = real_as_far_as_exists(p);
    let mut roots = vec![PATHS.work.clone(), PATHS.kit.clone(), PATHS.home.clone()];
    roots.extend(setting("projects").as_array().into_iter().flatten().filter_map(|e| e["path"].as_str()).map(PathBuf::from));
    !roots.iter().any(|r| p.starts_with(real_as_far_as_exists(r)))
}

/// Normalized comparison key for path containment checks (strips `\\?\` and unifies `/` on Windows).
pub fn compare_key(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        let s = match s.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
        };
        s.replace('\\', "/").to_lowercase()
    } else {
        s.to_lowercase()
    }
}

/// Canonicalize the longest existing prefix of `p` and append remaining components.
pub fn real_as_far_as_exists(p: &Path) -> PathBuf {
    let (mut rest, mut at) = (Vec::new(), p.to_path_buf());
    loop {
        if let Ok(real) = at.canonicalize() {
            return rest.iter().rev().fold(real, |acc, c| acc.join(c));
        }
        match (at.file_name().map(|c| c.to_os_string()), at.parent()) {
            (Some(c), Some(up)) => {
                rest.push(c);
                at = up.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

pub fn find_blender() -> Option<PathBuf> {
    let cfg_blender = load_config_arc().get("blender").and_then(Value::as_str).map(str::to_string);
    let key = exe_env_key(Some("RBXKIT_BLENDER"), cfg!(windows), cfg_blender.clone());
    exe_cached(ExeKind::Blender, Duration::from_secs(60), key, || find_blender_uncached(cfg_blender.as_deref()))
}

fn find_blender_uncached(cfg_blender: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = env::var("RBXKIT_BLENDER").ok().map(PathBuf::from).filter(|p| p.exists()) {
        return Some(p);
    }
    if let Some(p) = cfg_blender.map(PathBuf::from).filter(|p| p.exists() && blender_ok(p)) {
        return Some(p);
    }
    if let Some(p) = which("blender") {
        return Some(p);
    }
    #[cfg(target_os = "macos")]
    for app in [PathBuf::from("/Applications/Blender.app"), home_dir().join("Applications").join("Blender.app")] {
        let exe = app.join("Contents").join("MacOS").join("Blender");
        if exe.exists() {
            return Some(exe);
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(p) = blender_on_linux(&home_dir(), Path::new("/")) {
        return Some(p);
    }
    if cfg!(windows) {
        let mut roots = vec![PathBuf::from(r"C:\Program Files\Blender Foundation")];
        roots.extend(env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|l| PathBuf::from(l).join("Programs")));
        for root in roots {
            let mut hits: Vec<PathBuf> = fs::read_dir(&root)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("Blender"))
                .map(|e| e.path().join("blender.exe"))
                .filter(|p| p.exists())
                .collect();
            hits.sort();
            if let Some(p) = hits.pop() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn blender_on_linux(home: &Path, root: &Path) -> Option<PathBuf> {
    let fixed = ["snap/bin/blender", "usr/bin/blender", "usr/local/bin/blender"].map(|p| root.join(p));
    if let Some(p) = fixed.into_iter().find(|p| p.is_file()) {
        return Some(p);
    }
    let mut hits: Vec<PathBuf> = [root.join("opt"), home.join("Applications")]
        .iter()
        .flat_map(|dir| fs::read_dir(dir).into_iter().flatten().flatten())
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("blender"))
        .map(|e| e.path().join("blender"))
        .filter(|p| p.is_file())
        .collect();
    hits.sort();
    hits.pop()
}

pub fn gemini_key() -> String {
    ["GEMINI_API_KEY", "GOOGLE_API_KEY"]
        .into_iter()
        .find_map(|k| env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| setting_with("gemini_key", |v| v.and_then(Value::as_str).unwrap_or("").to_string()))
}

pub fn allowed_commands() -> Vec<String> {
    setting_with("allowed_commands", |v| {
        v.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|n| program_name(n).as_deref() == Some(*n))
            .map(str::to_string)
            .collect()
    })
}

#[cfg(test)]
pub static ALLOWED_TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn set_allowed(names: &[String], allow: bool) -> Vec<String> {
    update_config(|cfg| {
        let mut list: Vec<String> = cfg.get("allowed_commands").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        for name in names.iter().filter_map(|n| program_name(n)) {
            list.retain(|n| *n != name);
            if allow {
                list.push(name);
            }
        }
        list.sort();
        cfg.insert("allowed_commands".into(), json!(list));
        list
    })
}

pub fn program_name(command: &str) -> Option<String> {
    let first = command.split_whitespace().next()?.trim_matches(['"', '\'', '&']);
    let name = base_name(first).to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
    (!name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))).then_some(name)
}

/// Strict whitelist approving shell commands whose programs are all in `allowed` (`/bin/sh` or Windows PowerShell 5.1).
pub fn command_allowed(command: &str, allowed: &[String]) -> bool {
    if cfg!(windows) { command_allowed_in(command, allowed, Shell::PowerShell, &batch_on_path) } else { command_allowed_in(command, allowed, Shell::Sh, &|_| false) }
}

/// Shell grammar checked by `command_allowed_in`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shell {
    Sh,
    PowerShell,
}

#[allow(unused_assignments)]
pub fn command_allowed_in(command: &str, allowed: &[String], shell: Shell, is_batch: &dyn Fn(&str) -> bool) -> bool {
    let ps = shell == Shell::PowerShell;
    let c = command.trim_matches([' ', '\t']);
    if c.is_empty() || c.contains(['`', '\n', '\r', '$', '\\']) || reads_other_env(c) || (ps && (!c.is_ascii() || c.contains("--%"))) {
        return false;
    }
    let plain = |ch: char| ch.is_ascii_alphanumeric() || "_@%+=:,./-!".contains(ch);
    let chars: Vec<char> = c.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let ends = |i: usize| at(i).is_none_or(|ch| " \t;|&".contains(ch));
    let starts = |i: usize, s: &str| s.chars().enumerate().all(|(k, ch)| at(i + k) == Some(ch));
    let (mut parts, mut word, mut quoted, mut in_word, mut i) = (vec![Vec::new()], String::new(), false, false, 0);
    macro_rules! end_word {
        () => {
            if in_word {
                parts.last_mut().unwrap().push((std::mem::take(&mut word), quoted));
                in_word = false;
                quoted = false;
            }
        };
    }
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            ' ' | '\t' => {
                end_word!();
                i += 1;
            }
            ';' | '|' | '&' => {
                end_word!();
                i += match (ch, at(i + 1)) {
                    ('&', Some('&')) | ('|', Some('|')) => 2,
                    ('&', _) | ('|', Some('&')) => return false,
                    _ => 1,
                };
                parts.push(Vec::new());
            }
            '<' | '>' | '2' if !in_word && (ch != '2' || at(i + 1) == Some('>')) => {
                let harmless: &[&str] = if ps { &["2>&1"] } else { &["2>&1", "2>/dev/null", ">/dev/null"] };
                if let Some(r) = harmless.iter().find(|r| starts(i, r) && ends(i + r.chars().count())) {
                    i += r.chars().count();
                    continue;
                }
                let op = if ps { return false } else if starts(i, "2>") { 2 } else if starts(i, ">") { 1 } else { return false };
                let mut j = i + op;
                if !matches!(at(j), Some(' ' | '\t')) {
                    return false;
                }
                while matches!(at(j), Some(' ' | '\t')) {
                    j += 1;
                }
                if !(starts(j, "/dev/null") && ends(j + 9)) {
                    return false;
                }
                i = j + 9;
            }
            '\'' | '"' => {
                let Some(len) = chars[i + 1..].iter().position(|&x| x == ch) else { return false };
                let inside = &chars[i + 1..i + 1 + len];
                if ps && (len == 0 || inside.contains(&if ch == '\'' { '"' } else { '\'' }) || (ch == '"' && inside.contains(&',')) || !ends(i + len + 2)) {
                    return false;
                }
                word.extend(&chars[i..i + len + 2]);
                quoted = true;
                in_word = true;
                i += len + 2;
            }
            _ => {
                let after_letter = i > 0 && in_word && chars[i - 1].is_ascii_alphanumeric();
                if !(plain(ch) || (matches!(ch, '~' | '^') && after_letter)) || (!in_word && ch == '=') || (ps && (ch == ',' || (ch == '@' && !in_word))) {
                    return false;
                }
                word.push(ch);
                in_word = true;
                i += 1;
            }
        }
    }
    end_word!();
    parts.iter().all(|words| {
        let Some((first, quoted)) = words.first() else { return false };
        let plain_words: Vec<String> = words.iter().map(|(w, _)| w.replace(['\'', '"'], "")).collect();
        !quoted
            && first.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            && !first.starts_with('.')
            && allowed.iter().any(|a| a == first)
            && runner_in_for(&plain_words, ps).is_none()
            && (!ps || ps_words_pass(words, is_batch))
    })
}

fn ps_words_pass(words: &[(String, bool)], is_batch: &dyn Fn(&str) -> bool) -> bool {
    let Some((first, _)) = words.first() else { return false };
    let name = program_name(first).unwrap_or_default();
    if WIN_ALIASES.iter().any(|(a, _)| *a == name)
        || words.iter().any(|(w, _)| w.starts_with('-') && !w.starts_with("--") && w.split(['\'', '"']).next().unwrap_or("").contains('.'))
    {
        return false;
    }
    !is_batch(first) || words[1..].iter().all(|(w, quoted)| !quoted && !w.contains(['%', '^', '!']))
}

/// PowerShell 5.1 aliases that map to different commands than Unix/Windows tools of the same name.
pub const WIN_ALIASES: &[(&str, &str)] = &[("sc", "Set-Content"), ("curl", "Invoke-WebRequest"), ("wget", "Invoke-WebRequest")];

#[derive(Clone, Copy, PartialEq)]
pub enum Runs {
    Always,
    Find,
    Git,
    Flagged,
}

pub const ARG_RUNNERS: &[(&str, Runs)] = {
    use Runs::*;
    &[
        ("time", Always), ("nice", Always), ("nohup", Always), ("xargs", Always), ("env", Always), ("command", Always), ("exec", Always),
        ("builtin", Always), ("eval", Always), ("timeout", Always), ("gtimeout", Always), ("stdbuf", Always), ("sudo", Always), ("doas", Always),
        ("su", Always), ("caffeinate", Always), ("watch", Always), ("script", Always), ("unbuffer", Always), ("setsid", Always), ("flock", Always),
        ("ionice", Always), ("taskset", Always), ("chrt", Always), ("chroot", Always), ("nsenter", Always), ("unshare", Always), ("strace", Always),
        ("ltrace", Always), ("parallel", Always), ("entr", Always), ("arch", Always), ("systemd-run", Always), ("busybox", Always), ("wsl", Always),
        ("runas", Always), ("start", Always), ("sh", Always), ("bash", Always), ("zsh", Always), ("dash", Always), ("ksh", Always), ("fish", Always),
        ("xcrun", Always), ("sandbox-exec", Always), ("open", Always), ("osascript", Always), ("tmux", Always), ("screen", Always), ("ssh", Always),
        ("expect", Always), ("find", Find), ("git", Git), ("rg", Flagged), ("sort", Flagged), ("tree", Flagged), ("file", Flagged), ("date", Flagged),
    ]
};

const WIN_RUNNERS: &[(&str, Runs)] = {
    use Runs::*;
    &[
        ("cmd", Always), ("powershell", Always), ("pwsh", Always), ("powershell_ise", Always), ("iex", Always), ("invoke-expression", Always),
        ("icm", Always), ("invoke-command", Always), ("saps", Always), ("start-process", Always), ("sajb", Always), ("start-job", Always),
        ("start-threadjob", Always), ("ii", Always), ("invoke-item", Always), ("foreach-object", Always), ("where-object", Always),
        ("invoke-cimmethod", Always), ("invoke-wmimethod", Always), ("rundll32", Always), ("mshta", Always), ("cscript", Always),
        ("wscript", Always), ("msiexec", Always), ("forfiles", Always), ("schtasks", Always), ("at", Always), ("conhost", Always),
        ("explorer", Always), ("regsvr32", Always), ("pcalua", Always), ("scriptrunner", Always), ("wt", Always),
        ("wmic", Always), ("foreach", Always), ("where", Always), ("sal", Always), ("set-alias", Always), ("nal", Always), ("new-alias", Always),
        ("ipmo", Always), ("import-module", Always), ("cmstp", Always), ("msbuild", Always), ("installutil", Always), ("regasm", Always),
        ("regsvcs", Always), ("control", Always), ("hh", Always), ("bitsadmin", Always), ("certutil", Always), ("r", Always),
        ("invoke-history", Always), ("add-type", Always),
    ]
};

fn runners() -> impl Iterator<Item = &'static (&'static str, Runs)> {
    runners_for(cfg!(windows))
}

fn runners_for(win: bool) -> impl Iterator<Item = &'static (&'static str, Runs)> {
    ARG_RUNNERS.iter().chain(if win { WIN_RUNNERS } else { &[] }.iter())
}

pub fn batch_on_path(name: &str) -> bool {
    batch_on_path_in(name, &env::var_os("PATH").unwrap_or_default(), &env::var("PATHEXT").unwrap_or_default())
}

pub fn batch_on_path_in(name: &str, path: &std::ffi::OsStr, pathext: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".bat") || lower.ends_with(".cmd") {
        return true;
    }
    let mut endings = vec![".bat".to_string(), ".cmd".to_string()];
    for e in pathext.split(';').map(|e| e.trim().to_ascii_lowercase()) {
        if (e.ends_with(".bat") || e.ends_with(".cmd")) && !endings.contains(&e) {
            endings.push(e);
        }
    }
    env::split_paths(path).filter(|d| !d.as_os_str().is_empty()).any(|dir| endings.iter().any(|e| dir.join(format!("{name}{e}")).is_file()))
}

fn value_options(runner: &str) -> &'static [&'static str] {
    match runner {
        "nice" => &["-n"],
        "xargs" => &["-I", "-L", "-n", "-P", "-s", "-E", "-d", "-a"],
        "timeout" | "gtimeout" => &["-s", "-k"],
        "env" => &["-u", "-C"],
        "sudo" | "doas" => &["-u", "-g", "-C", "-D", "-h", "-p", "-U", "-r", "-t"],
        "watch" => &["-n", "-d"],
        "caffeinate" => &["-t", "-w"],
        "ionice" => &["-c", "-n"],
        "xcrun" => &["--sdk", "--toolchain"],
        "sandbox-exec" => &["-f", "-n", "-p", "-D"],
        _ => &[],
    }
}

/// Detect command-executing or arbitrary-write forms of `git` and return their payload words.
pub fn git_runs(words: &[String]) -> Option<Vec<String>> {
    let w = |i: usize| words.get(i).map(String::as_str).unwrap_or("");
    let (mut payload, mut runs, mut i) = (Vec::new(), false, 1);
    while i < words.len() && w(i).starts_with('-') {
        let o = w(i);
        if o == "-c" || o == "--config-env" {
            runs = true;
            payload.push(w(i + 1).to_string());
            i += 2;
            continue;
        }
        if (o.starts_with("-c") && o.len() > 2) || o.starts_with("--config-env=") || o.starts_with("--exec-path=") {
            runs = true;
            payload.push(o.splitn(2, ['=', 'c']).nth(1).unwrap_or("").to_string());
        }
        if o == "--git-dir" || o.starts_with("--git-dir=") || (o == "-C" && !matches!(w(i + 1), "" | ".")) {
            runs = true;
            payload.push(o.split_once('=').map_or(w(i + 1), |x| x.1).to_string());
        }
        i += if ["-C", "--git-dir", "--work-tree", "--namespace", "--super-prefix"].contains(&o) { 2 } else { 1 };
    }
    let sub = w(i);
    let rest: Vec<&str> = words.iter().skip(i + 1).map(String::as_str).collect();
    let long_is = |a: &str, n: &str| {
        let head = a.split('=').next().unwrap_or("");
        n.starts_with("--") && head.starts_with("--") && head.len() >= 4 && n.starts_with(head)
    };
    if rest.iter().any(|a| long_is(a, "--output") || long_is(a, "--ext-diff") || (matches!(sub, "format-patch" | "archive") && a.starts_with("-o"))) {
        runs = true;
    }
    let mut takes = |names: &[&str], short_joined: bool| {
        for (k, a) in rest.iter().enumerate() {
            for n in names {
                if a == n || (long_is(a, n) && !a.contains('=')) {
                    runs = true;
                    payload.push(rest.get(k + 1).copied().unwrap_or("").to_string());
                } else if long_is(a, n) && a.contains('=') {
                    runs = true;
                    payload.push(a.split_once('=').map_or("", |x| x.1).to_string());
                } else if short_joined && n.len() == 2 && !n.starts_with("--") && a.starts_with(n) && a.len() > 2 && !a.starts_with("--") {
                    runs = true;
                    payload.push(a[2..].to_string());
                }
            }
        }
    };
    match sub {
        "rebase" => takes(&["-x", "--exec"], true),
        "difftool" => takes(&["-x", "--extcmd"], true),
        "grep" => {
            takes(&["--open-files-in-pager"], false);
            if rest.iter().any(|a| a.starts_with("-O")) {
                runs = true;
                payload.extend(rest.iter().filter(|a| a.starts_with("-O")).map(|a| a[2..].to_string()));
            }
        }
        "clone" => takes(&["-c", "--config", "-u", "--upload-pack", "--template"], true),
        "fetch" | "pull" | "push" | "ls-remote" | "archive" | "remote" => takes(&["--upload-pack", "--receive-pack", "--exec"], false),
        "bisect" if rest.first() == Some(&"run") => {
            runs = true;
            payload.extend(rest[1..].iter().map(|a| a.to_string()));
        }
        "submodule" => {
            if let Some(k) = rest.iter().position(|a| *a == "foreach") {
                runs = true;
                payload.extend(rest[k + 1..].iter().map(|a| a.to_string()));
            }
        }
        "filter-branch" => {
            runs = true;
            payload.extend(rest.iter().map(|a| a.to_string()));
        }
        "config" if !config_is_plain(&rest) => {
            runs = true;
            payload.extend(rest.iter().map(|a| a.to_string()));
        }
        _ => {}
    }
    runs.then_some(payload)
}

fn config_is_plain(rest: &[&str]) -> bool {
    let (mut positional, mut read, mut comment, mut k) = (Vec::new(), false, false, 0);
    while k < rest.len() {
        let a = rest[k];
        k += 1;
        if !a.starts_with('-') {
            positional.push(a);
            continue;
        }
        match a {
            "--global" | "--local" | "--system" | "--worktree" | "--show-origin" | "--show-scope" | "--name-only" | "-z" | "--null" | "--includes"
            | "--no-includes" | "--bool" | "--int" | "--bool-or-int" | "--path" | "--expiry-date" => {}
            "--get" | "--get-all" | "--get-regexp" | "-l" | "--list" => read = true,
            "--type" | "--default" | "--comment" => {
                comment |= a == "--comment";
                if k >= rest.len() {
                    return false;
                }
                k += 1;
            }
            _ if a.starts_with("--type=") || a.starts_with("--default=") => {}
            _ if a.starts_with("--comment=") => comment = true,
            _ => return false,
        }
    }
    let verb = positional.first().copied().filter(|v| matches!(*v, "set" | "get" | "list" | "unset" | "edit" | "rename-section" | "remove-section" | "get-color" | "get-colorbool"));
    if verb.is_some() {
        positional.remove(0);
    }
    match verb {
        Some("get" | "list") => return !comment,
        Some("set") if !read => {}
        Some(_) => return false,
        None if read || positional.len() < 2 => return !comment,
        None => {}
    }
    let key = positional.first().map(|k| k.to_lowercase()).unwrap_or_default();
    let harmless = [
        "user.", "color.", "init.defaultbranch", "core.autocrlf", "core.eol", "core.ignorecase",
        "core.quotepath", "pull.rebase", "pull.ff", "push.default", "push.autosetupremote",
        "merge.ff", "fetch.prune", "rebase.autostash", "advice.",
    ]
    .iter()
    .any(|h| if h.ends_with('.') { key.starts_with(h) } else { key == *h });
    positional.len() == 2 && harmless
}

fn runner_in(words: &[String]) -> Option<(&'static str, Vec<String>)> {
    runner_in_for(words, cfg!(windows))
}

fn runner_in_for(words: &[String], win: bool) -> Option<(&'static str, Vec<String>)> {
    let first = words.first().map(|w| program_name(w).unwrap_or_default())?;
    let (name, runs) = runners_for(win).find(|(n, _)| *n == first)?;
    match runs {
        Runs::Git => git_runs(words).map(|p| (*name, p)),
        Runs::Find => {
            let exec_at: Vec<usize> = words.iter().enumerate().filter(|(_, w)| matches!(w.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")).map(|(k, _)| k).collect();
            if !exec_at.is_empty() {
                return Some((*name, exec_at.iter().flat_map(|k| words[k + 1..].iter().take_while(|w| !matches!(w.as_str(), ";" | "+" | r"\;")).cloned()).collect()));
            }
            let write_at: Vec<usize> = words.iter().enumerate().filter(|(_, w)| matches!(w.as_str(), "-delete" | "-fprint" | "-fprint0" | "-fprintf" | "-fls")).map(|(k, _)| k).collect();
            (!write_at.is_empty()).then(|| (*name, write_at.iter().map(|k| words[*k].clone()).collect()))
        }
        Runs::Flagged => flagged_runs(name, &words[1..]).map(|p| (*name, p)),
        Runs::Always => {
            let shell = matches!(*name, "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "su");
            let mut k = 1;
            while k < words.len() {
                let a = words[k].as_str();
                if shell && a.starts_with('-') && !a.starts_with("--") && a.ends_with('c') {
                    return Some((*name, words.get(k + 1).map(|s| s.split_whitespace().map(str::to_string).collect()).unwrap_or_default()));
                }
                let number = !a.is_empty() && a.trim_end_matches(['s', 'm', 'h', 'd']).chars().all(|c| c.is_ascii_digit() || c == '.');
                if a.starts_with('-') {
                    k += if value_options(name).contains(&a) { 2 } else { 1 };
                } else if number || (a.contains('=') && !a.starts_with('=')) {
                    k += 1;
                } else {
                    break;
                }
            }
            let mut inner: Vec<String> = words.get(k).map(|s| s.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
            inner.extend(words.iter().skip(k + 1).cloned());
            Some((*name, inner))
        }
    }
}

/// Dangerous write/exec flags on otherwise-read-only CLI tools.
fn flagged_runs(name: &str, args: &[String]) -> Option<Vec<String>> {
    let (mut payload, mut hit) = (Vec::new(), false);
    let short_has = |a: &str, ch: char| a.starts_with('-') && !a.starts_with("--") && a.len() >= 2 && a[1..].contains(ch);
    for (idx, arg) in args.iter().enumerate() {
        let a = arg.as_str();
        if a == "--" {
            break;
        }
        let val_flag = (name == "rg" && (a == "--pre" || a.starts_with("--pre=")))
            || (name == "sort" && (a == "--compress-program" || a.starts_with("--compress-program=")));
        if val_flag {
            hit = true;
            let v = a.split_once('=').map(|x| x.1).or_else(|| args.get(idx + 1).map(String::as_str)).unwrap_or("");
            if !v.is_empty() {
                payload.push(v.to_string());
            }
        } else if (name == "sort" && (a == "--output" || a.starts_with("--output=") || short_has(a, 'o')))
            || (name == "tree" && (a == "-o" || (a.starts_with("-o") && !a.starts_with("--"))))
            || (name == "file" && (a == "--compile" || short_has(a, 'C')))
            || (name == "date" && (a == "--set" || a.starts_with("--set=") || short_has(a, 's')))
        {
            hit = true;
            payload.push(a.to_string());
        }
    }
    hit.then_some(payload)
}

fn runs_env_reader(words: &[String], depth: usize) -> bool {
    let Some((name, payload)) = runner_in(words) else { return false };
    let reader = |t: &str| ENV_READERS.contains(&base_name(t).to_lowercase().as_str());
    if matches!(runners().find(|(n, _)| *n == name).map(|r| r.1), Some(Runs::Always)) {
        let Some(first) = payload.first() else { return false };
        reader(first) || (depth < 8 && runs_env_reader(&payload, depth + 1))
    } else {
        payload.iter().flat_map(|w| w.split(|c: char| !(c.is_ascii_alphanumeric() || "-_./".contains(c))).map(str::to_string).collect::<Vec<_>>()).any(|t| reader(&t))
            || (depth < 8 && runs_env_reader(&payload.iter().flat_map(|w| w.split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect::<Vec<_>>(), depth + 1))
    }
}

fn rough_parts(command: &str) -> Vec<Vec<String>> {
    command
        .replace("2>&1", " ")
        .split([';', '|', '&', '\n'])
        .map(|p| p.split_whitespace().map(|w| w.replace(['\'', '"'], "")).collect::<Vec<String>>())
        .filter(|w| !w.is_empty())
        .collect()
}

pub fn refusal_reason(command: &str, allowed: &[String]) -> String {
    if cfg!(windows) { refusal_reason_in(command, allowed, Shell::PowerShell, &batch_on_path) } else { refusal_reason_in(command, allowed, Shell::Sh, &|_| false) }
}

pub fn refusal_reason_in(command: &str, allowed: &[String], shell: Shell, is_batch: &dyn Fn(&str) -> bool) -> String {
    let ps = shell == Shell::PowerShell;
    if ps && !command.is_ascii() {
        return "it has characters outside plain ASCII, and Windows PowerShell reads curly quotes as quotes and long dashes as dashes.".into();
    }
    if ps && command.contains("--%") {
        return "it uses --%, which makes Windows PowerShell pass the rest of the line on unchecked.".into();
    }
    if reads_other_env(command) {
        return "it would run a program that can read other programs' settings (such as ps), where the password of OpenCode's server is kept. That never runs in a Fridae chat.".into();
    }
    if command.contains(['$', '`']) {
        return "it uses $ or backquotes (a variable, or a command inside the command), so what it runs cannot be known before it runs.".into();
    }
    if command.contains('\\') {
        return "it has a backslash, which can change what the shell runs.".into();
    }
    if command.contains(['\n', '\r']) {
        return "it is more than one line.".into();
    }
    for words in rough_parts(command) {
        if let Some((r, _)) = runner_in_for(&words, ps) {
            return format!("{r} runs another program given to it{}, so it is asked about every time.", if matches!(words[0].as_str(), "git" | "find") { " in this form" } else { "" });
        }
        let first = &words[0];
        if first.contains(['/', '\\']) || first.starts_with('.') {
            return format!("it calls a program by a path ({first}) instead of its plain name, so it may not be the program that was allowed.");
        }
        if first.contains('=') {
            return "it sets a setting in front of the program, which can change what the program does.".into();
        }
    }
    if command.contains(['<', '>']) {
        return "it reads or writes a file with < or >.".into();
    }
    if ps && let Some(reason) = powershell_reason(command, is_batch) {
        return reason;
    }
    let odd: String = command.chars().filter(|c| "*?[](){}#~^".contains(*c)).fold(String::new(), |mut a, c| {
        if !a.contains(c) {
            a.push(c);
        }
        a
    });
    if !odd.is_empty() {
        return format!("it uses characters the shell gives a meaning of its own ({odd}).");
    }
    if command_programs(command).iter().all(|p| allowed.contains(p)) {
        return "Fridae could not check how it is written.".into();
    }
    "it runs a program you have not allowed.".into()
}

fn powershell_reason(command: &str, is_batch: &dyn Fn(&str) -> bool) -> Option<String> {
    let command = command.replace("2>&1", " ");
    let raw: Vec<Vec<&str>> = command.split([';', '|', '&']).map(|p| p.split_whitespace().collect::<Vec<&str>>()).filter(|w| !w.is_empty()).collect();
    for words in &raw {
        let name = program_name(words[0]).unwrap_or_default();
        if let Some((_, is)) = WIN_ALIASES.iter().find(|(a, _)| *a == name) {
            return Some(format!("in Windows PowerShell {name} is {is}, not the program of that name."));
        }
        if is_batch(words[0]) && words[1..].iter().any(|w| w.contains(['\'', '"', '%', '^', '!'])) {
            return Some(format!("{name} is a batch file, whose words cmd.exe reads again: quotes, %, ^ and ! do not reach it safely."));
        }
    }
    let words: Vec<&str> = raw.iter().flatten().copied().collect();
    if words.iter().any(|w| w.starts_with('@')) {
        return Some("a word starts with @, which Windows PowerShell reads as a variable to fill in.".into());
    }
    if command.contains(',') {
        return Some("it has a comma, which Windows PowerShell reads as a list of words.".into());
    }
    if words.iter().any(|w| w.starts_with('-') && !w.starts_with("--") && w.split(['\'', '"']).next().unwrap_or("").contains('.')) {
        return Some("it has a word like -x.y, which Windows PowerShell splits in two.".into());
    }
    if command.contains(['\'', '"']) {
        return Some("it quotes in a way Windows PowerShell passes on differently (a quote inside the other kind, an empty quote, or a quote that does not end its word).".into());
    }
    None
}

/// Programs that can inspect another process's environment or memory.
pub const ENV_READERS: &[&str] = &[
    "ps", "procs", "htop", "top", "pargs", "gdb", "lldb", "dtrace", "dtruss", "launchctl", "procdump", "procexp", "procexp64", "handle", "wmic", "gcore",
    "strace", "ltrace", "stringdups", "vmmap", "heap", "leaks", "sample", "spindump",
];

pub fn reads_other_env(command: &str) -> bool {
    let names_proc = command
        .split(|c: char| c.is_whitespace() || "'\"=:,;|&<>(){}".contains(c))
        .any(|word| {
            let comps: Vec<&str> = word.split('/').collect();
            comps.iter().enumerate().any(|(i, c)| {
                *c == "proc"
                    && if i == 0 {
                        comps.get(1).is_some_and(|n| matches!(*n, "self" | "thread-self") || (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())))
                    } else {
                        comps[..i].iter().all(|p| matches!(*p, "" | "." | ".."))
                            && (comps[0].is_empty() || comps[..i].iter().filter(|p| **p == "..").count() >= 2)
                    }
            })
        });
    names_proc || command_programs(command).iter().any(|p| ENV_READERS.contains(&p.as_str())) || rough_parts(command).iter().any(|words| runs_env_reader(words, 0))
}

pub fn command_programs(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in command.replace("2>&1", " ").split([';', '|', '&', '\n']) {
        if let Some(n) = program_name(part.trim()).filter(|n| !out.contains(n)) {
            out.push(n);
        }
    }
    out
}

macro_rules! cfg_bool {
    ($fn_name:ident, $key:expr, $default:expr, $doc:literal) => {
        #[doc = $doc]
        pub fn $fn_name() -> bool {
            setting_with($key, |v| v.and_then(Value::as_bool).unwrap_or($default))
        }
    };
}

macro_rules! cfg_str_cmp {
    ($fn_name:ident, $helper:ident, $key:expr, $eq:expr, $target:expr, $doc:literal) => {
        #[doc = $doc]
        pub fn $fn_name() -> bool {
            setting_with($key, |v| $helper(v.unwrap_or(&Value::Null)))
        }
        fn $helper(v: &Value) -> bool {
            (v.as_str() == Some($target)) == $eq
        }
    };
}

pub fn gemini_api_on() -> bool {
    !gemini_key().is_empty() && setting_with("gemini_use_api", |v| v.and_then(Value::as_bool).unwrap_or(false))
}

cfg_bool!(gemini_images_on, "gemini_images", true, "Whether agents may generate images on the user's Gemini plan (`rbx_image generate`).");

pub const COMPACT_IDLE_MODES: &[&str] = &["on_return", "before_cache_expires", "off"];
pub const COMPACT_AFTER_RANGE: std::ops::RangeInclusive<u64> = 100_000..=1_000_000;
pub const COMPACT_AFTER_DEFAULT: u64 = 400_000;
const COMPACT_AFTER_AI: &str = "ai";

pub(crate) fn compact_idle_in(cfg: &Map<String, Value>) -> &'static str {
    compact_idle_of(cfg.get("compact_idle"))
}

pub fn compact_idle() -> String {
    compact_idle_in(&load_config_arc()).to_string()
}

fn compact_idle_of(v: Option<&Value>) -> &'static str {
    let saved = v.and_then(Value::as_str).unwrap_or("");
    COMPACT_IDLE_MODES.iter().find(|m| **m == saved).copied().unwrap_or("on_return")
}

pub(crate) fn compact_after_in(cfg: &Map<String, Value>) -> Option<u64> {
    compact_after_saved(cfg.get("compact_after"))
}

pub fn compact_after() -> Option<u64> {
    compact_after_in(&load_config_arc())
}

fn compact_after_saved(v: Option<&Value>) -> Option<u64> {
    match v {
        None => Some(COMPACT_AFTER_DEFAULT),
        Some(Value::String(s)) if s == COMPACT_AFTER_AI => None,
        v => compact_after_of(v),
    }
}

fn compact_after_of(v: Option<&Value>) -> Option<u64> {
    v.and_then(Value::as_u64).filter(|n| COMPACT_AFTER_RANGE.contains(n))
}

pub fn set_compact_settings(body: &Value) -> Value {
    let idle = body.get("idle").filter(|v| !v.is_null());
    if let Some(v) = idle
        && !v.as_str().is_some_and(|m| COMPACT_IDLE_MODES.contains(&m))
    {
        return json!({"ok": false, "error": "Pick when to compact idle chats: when you return, before the cache expires, or never."});
    }
    let after = body.get("after");
    if let Some(v) = after.filter(|v| !v.is_null())
        && compact_after_of(Some(v)).is_none()
    {
        return json!({"ok": false, "error": "Compact after takes a number from 100,000 to 1,000,000 tokens, or leave it empty for the AI's default."});
    }
    update_config(|cfg| {
        if let Some(v) = idle {
            cfg.insert("compact_idle".into(), v.clone());
        }
        match after {
            Some(Value::Null) => {
                cfg.insert("compact_after".into(), json!(COMPACT_AFTER_AI));
            }
            Some(v) => {
                cfg.insert("compact_after".into(), v.clone());
            }
            None => {}
        }
    });
    json!({"ok": true, "compact_idle": compact_idle(), "compact_after": compact_after()})
}

// ------------------------------------------------------------ how finished work reaches the main branch
cfg_str_cmp!(pulls_on, pulls_on_of, "finished_work", false, "direct", "Whether finished work goes into the main branch through a pull request (`pulls`), the default.");

pub fn finished_work() -> &'static str { if pulls_on() { "pull" } else { "direct" } }

pub fn set_finished_work(body: &Value) -> Value {
    let Some(v) = checked("finished_work", &body["to"]).0 else {
        return json!({"ok": false, "error": "Pick how finished work reaches the main branch: a pull request, or direct."});
    };
    update_config(|cfg| cfg.insert("finished_work".into(), v));
    json!({"ok": true, "finished_work": finished_work()})
}

pub fn rag_mode() -> String {
    setting_with("rag_mode", |v| crate::rag::mode_of(v.unwrap_or(&Value::Null)).to_string())
}

// ------------------------------------------------------------ learning loop
cfg_str_cmp!(learning_on, learning_on_of, "learning", false, "off", "Whether the learning reviewer runs after chats.");
cfg_str_cmp!(learning_ask_first, learning_ask_first_of, "learning_save", true, "ask", "\"Ask me first\": reviewer findings wait for approval before saving.");

pub fn learning_model(ai: &str) -> Option<String> {
    setting_with("learning_models", |v| learning_model_of(v.unwrap_or(&Value::Null), ai))
}

fn learning_model_of(v: &Value, ai: &str) -> Option<String> {
    v.get(ai).and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty()).map(str::to_string)
}

cfg_str_cmp!(skills_cleanup_on, skills_cleanup_on_of, "skills_cleanup", false, "off", "Whether idle cleanup marks and archives AI-created skills.");
cfg_str_cmp!(skills_merge_on, skills_merge_on_of, "skills_merge", true, "on", "Whether overlapping AI-created skills may be merged.");

const LEARNING_KEYS: [&str; 5] = ["learning", "learning_save", "learning_models", "skills_cleanup", "skills_merge"];

pub fn learning_settings() -> Value {
    json!({
        "learning": if learning_on() { "on" } else { "off" },
        "learning_save": if learning_ask_first() { "ask" } else { "now" },
        "learning_models": setting("learning_models").as_object().cloned().unwrap_or_default(),
        "skills_cleanup": if skills_cleanup_on() { "on" } else { "off" },
        "skills_merge": if skills_merge_on() { "on" } else { "off" },
    })
}

pub fn set_learning_settings(body: &Value) -> Value {
    let mut set = Map::new();
    for k in LEARNING_KEYS {
        if let Some(v) = body.get(k) {
            match checked(k, v).0 {
                Some(c) => {
                    set.insert(k.to_string(), c);
                }
                None => return json!({"ok": false, "error": format!("{} can't be set to that.", setting_name(k))}),
            }
        }
    }
    if !set.is_empty() {
        update_config(|cfg| cfg.extend(set));
    }
    let mut out = learning_settings();
    out["ok"] = json!(true);
    out
}

pub const BACKGROUND_KEY: &str = "background_mode";

pub(crate) fn background_mode_on_in(cfg: &Map<String, Value>) -> bool {
    cfg_bool_in(cfg, BACKGROUND_KEY, false)
}

pub fn background_mode_on() -> bool {
    background_mode_on_in(&load_config_arc())
}

pub fn set_background_mode(body: &Value) -> Value {
    if let Some(on) = body["on"].as_bool() {
        update_config(|cfg| cfg.insert(BACKGROUND_KEY.into(), json!(on)));
        #[cfg(feature = "window")]
        crate::window::sync_background_mode(on);
    }
    json!({"ok": true, "background_mode": background_mode_on()})
}

pub const PROMPT_SUGGESTIONS_KEY: &str = "prompt_suggestions";

/// Whether a chat may show a predicted next prompt in its empty composer (Settings, General). On unless turned off.
pub(crate) fn prompt_suggestions_on_in(cfg: &Map<String, Value>) -> bool {
    cfg_bool_in(cfg, PROMPT_SUGGESTIONS_KEY, true)
}

pub fn prompt_suggestions_on() -> bool {
    prompt_suggestions_on_in(&load_config_arc())
}

pub fn set_prompt_suggestions(body: &Value) -> Value {
    if let Some(on) = body["on"].as_bool() {
        update_config(|cfg| cfg.insert(PROMPT_SUGGESTIONS_KEY.into(), json!(on)));
    }
    json!({"ok": true, "prompt_suggestions": prompt_suggestions_on()})
}

pub const SHORTS_PANEL_KEY: &str = "shorts_panel";

/// Whether the optional Shorts panel and Shorts MCP tools are enabled globally (Settings, General). Off by default.
pub(crate) fn shorts_panel_on_in(cfg: &Map<String, Value>) -> bool {
    cfg_bool_in(cfg, SHORTS_PANEL_KEY, false)
}

pub fn shorts_panel_on() -> bool {
    shorts_panel_on_in(&load_config_arc())
}

pub fn set_shorts_panel(body: &Value) -> Value {
    if let Some(on) = body["on"].as_bool() {
        update_config(|cfg| cfg.insert(SHORTS_PANEL_KEY.into(), json!(on)));
    }
    let on = shorts_panel_on();
    json!({"ok": true, "shorts_panel": on, "on": on})
}

pub const AUTONOMOUS_AGENTS_KEY: &str = "autonomous_agents";

#[cfg(test)]
pub fn autonomous_agents_on_of(cfg: &Map<String, Value>, always_on_host: bool) -> bool {
    always_on_host
        || cfg
            .get(AUTONOMOUS_AGENTS_KEY)
            .and_then(Value::as_bool)
            .unwrap_or_else(|| cfg.get("first_run").and_then(Value::as_str) == Some("done"))
}

#[cfg(test)]
pub fn autonomous_agents_chosen_of(cfg: &Map<String, Value>, always_on_host: bool) -> bool {
    always_on_host || cfg.get(AUTONOMOUS_AGENTS_KEY).and_then(Value::as_bool).is_some()
}

#[cfg(test)]
pub fn autonomous_agents_on() -> bool {
    autonomous_agents_on_of(&load_config_arc(), crate::web_ui::ENABLED_ON_THIS_BUILD)
}

#[cfg(test)]
pub fn autonomous_agents_chosen() -> bool {
    autonomous_agents_chosen_of(&load_config_arc(), crate::web_ui::ENABLED_ON_THIS_BUILD)
}

#[cfg(test)]
pub fn set_autonomous_agents(body: &Value) -> Value {
    if let Some(on) = body["on"].as_bool() {
        update_config(|cfg| cfg.insert(AUTONOMOUS_AGENTS_KEY.into(), json!(on)));
    }
    json!({
        "ok": true,
        "autonomous_agents": autonomous_agents_on(),
        "autonomous_agents_chosen": autonomous_agents_chosen(),
    })
}

pub fn base_name(s: &str) -> String {
    s.rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Guard that clears an `AtomicBool` on drop, even on panic.
pub struct Lowers(pub &'static std::sync::atomic::AtomicBool);

impl Drop for Lowers {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Cryptographically random hex (16 chars per round).
pub fn random_hex(rounds: usize) -> String {
    let mut b = vec![0u8; rounds * 8];
    getrandom::fill(&mut b).expect("the system's secure random source failed");
    hex(&b)
}

pub fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Local time as `YYYYMMDD-HHMMSS`, for filenames.
pub fn stamp() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct WinSystemTime {
            y: u16, mo: u16, dow: u16, d: u16, h: u16, mi: u16, s: u16, ms: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(t: *mut WinSystemTime);
        }
        let mut t = WinSystemTime::default();
        unsafe { GetLocalTime(&mut t) };
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.y, t.mo, t.d, t.h, t.mi, t.s)
    }
    #[cfg(not(windows))]
    {
        let t = now_secs() as i64;
        match local_time(t) {
            Some(tm) => format!("{:04}{:02}{:02}-{:02}{:02}{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec),
            None => format!("{t}"),
        }
    }
}

#[cfg(not(windows))]
#[repr(C)]
pub struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    pub mon: i32,
    pub year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    rest: [u64; 4],
}

#[cfg(not(windows))]
pub fn local_time(t: i64) -> Option<Tm> {
    unsafe extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, rest: [0; 4] };
    (!unsafe { localtime_r(&t, &mut tm) }.is_null()).then_some(tm)
}

/// Start a child tied to the app's lifetime (Windows kill-on-close Job Object; plain `start()` elsewhere).
pub fn end_with_app(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        static JOB: OnceLock<Option<isize>> = OnceLock::new();
        match *JOB.get_or_init(new_kill_on_close_job) {
            Some(job) => spawn_in_job(job, cmd, || {}),
            None => cmd.start(),
        }
    }
    #[cfg(not(windows))]
    cmd.start()
}

#[cfg(windows)]
fn spawn_in_job(job: isize, cmd: &mut Command, before_assign: impl FnOnce()) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_SUSPENDED: u32 = 0x0000_0004;
    cmd.creation_flags(NO_WINDOW | CREATE_SUSPENDED);
    let mut child = cmd.start()?;
    before_assign();
    let _ = assign(job, &child);
    if !resume(child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::other("the new process could not be resumed"));
    }
    Ok(child)
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread_id: u32,
    owner_process_id: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

#[cfg(windows)]
fn resume(pid: u32) -> bool {
    const TH32CS_SNAPTHREAD: u32 = 0x4;
    const THREAD_SUSPEND_RESUME: u32 = 0x2;
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == -1 {
        return false;
    }
    let mut resumed = false;
    let mut e = ThreadEntry { size: std::mem::size_of::<ThreadEntry>() as u32, ..Default::default() };
    let mut more = unsafe { Thread32First(snap, &mut e) } != 0;
    while more {
        if e.owner_process_id == pid {
            let t = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, e.thread_id) };
            if t != 0 {
                resumed |= unsafe { ResumeThread(t) } != u32::MAX;
                unsafe { CloseHandle(t) };
            }
        }
        more = unsafe { Thread32Next(snap, &mut e) } != 0;
    }
    unsafe { CloseHandle(snap) };
    resumed
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct JobLimits {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
    io_counters: [u64; 6],
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const std::ffi::c_void, name: *const u16) -> isize;
    fn SetInformationJobObject(job: isize, class: i32, info: *const std::ffi::c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
    fn CloseHandle(h: isize) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
    fn Thread32First(snap: isize, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snap: isize, entry: *mut ThreadEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn WaitForSingleObject(h: isize, ms: u32) -> u32;
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> isize;
    fn ResumeThread(thread: isize) -> u32;
}

#[cfg(windows)]
fn new_kill_on_close_job() -> Option<isize> {
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job == 0 {
        return None;
    }
    let limits = JobLimits { limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, ..Default::default() };
    let ok = unsafe {
        SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            &limits as *const JobLimits as *const std::ffi::c_void,
            std::mem::size_of::<JobLimits>() as u32,
        )
    };
    if ok == 0 {
        unsafe { CloseHandle(job) };
        return None;
    }
    Some(job)
}

#[cfg(windows)]
fn assign(job: isize, child: &std::process::Child) -> bool {
    use std::os::windows::io::AsRawHandle;
    unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as isize) != 0 }
}

#[cfg(all(test, windows))]
mod job_tests {
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn TerminateProcess(h: isize, code: u32) -> i32;
        fn CloseHandle(h: isize) -> i32;
    }

    fn ping() -> Command {
        let mut c = Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c
    }

    #[test]
    fn the_job_struct_has_the_windows_size() {
        assert_eq!(std::mem::size_of::<super::JobLimits>(), if cfg!(target_pointer_width = "64") { 144 } else { 112 });
        assert_eq!(std::mem::size_of::<super::ThreadEntry>(), 28);
    }

    #[test]
    fn a_child_in_the_job_is_ended_when_the_job_closes() {
        let job = super::new_kill_on_close_job().expect("a job");
        let mut child = ping().spawn().unwrap();
        // A grandchild the child starts only after it is in the job: it waits for a line first
        let mut parent = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$null = [Console]::In.ReadLine(); $p = Start-Process ping -ArgumentList '-n','30','127.0.0.1' -WindowStyle Hidden -PassThru; [Console]::Out.WriteLine($p.Id); [Console]::Out.Flush(); Start-Sleep 30",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(super::assign(job, &child));
        assert!(super::assign(job, &parent));
        parent.stdin.take().unwrap().write_all(b"go\n").unwrap();
        let mut line = String::new();
        BufReader::new(parent.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let pid: u32 = line.trim().parse().expect("the grandchild's pid");
        // SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION
        let grandchild = unsafe { OpenProcess(0x0010_0000 | 0x0001 | 0x1000, 0, pid) };
        assert!(grandchild != 0, "the grandchild is running");

        unsafe { CloseHandle(job) };

        let ended = |c: &mut std::process::Child| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(3) {
                if c.try_wait().unwrap().is_some() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };
        let child_ended = ended(&mut child);
        let parent_ended = ended(&mut parent);
        let grandchild_ended = unsafe { WaitForSingleObject(grandchild, 3000) } == 0;
        // Clean up whatever is left before asserting
        let _ = child.kill();
        let _ = parent.kill();
        let _ = child.wait();
        let _ = parent.wait();
        unsafe {
            if !grandchild_ended {
                TerminateProcess(grandchild, 1);
            }
            CloseHandle(grandchild);
        }
        assert!(child_ended, "the child ends with the job");
        assert!(parent_ended, "the powershell child ends with the job");
        assert!(grandchild_ended, "a process started after assignment ends with the job");
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn IsProcessInJob(process: isize, job: isize, result: *mut i32) -> i32;
    }

    /// Whether a process is in `job` (0: any job).
    fn in_job(process: isize, job: isize) -> bool {
        let mut r = 0;
        unsafe { IsProcessInJob(process, job, &mut r) != 0 && r != 0 }
    }

    #[test]
    fn end_with_app_starts_a_child_in_the_job() {
        let mut child = super::end_with_app(&mut ping()).unwrap();
        use std::os::windows::io::AsRawHandle;
        let inside = in_job(child.as_raw_handle() as isize, 0);
        let _ = child.kill();
        let _ = child.wait();
        assert!(inside);
    }

    #[test]
    fn a_grandchild_the_child_starts_at_once_is_in_the_job() {
        // The child starts a grandchild as its very first act; the moment between the start and the assignment is
        // widened to 3 s. Started suspended and resumed only once it is in the job, the child cannot start anything
        // before that, so its grandchild is in the job too (assigned after a plain start, the grandchild escaped).
        let job = super::new_kill_on_close_job().expect("a job");
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$p = Start-Process ping -ArgumentList '-n','30','127.0.0.1' -WindowStyle Hidden -PassThru; [Console]::Out.WriteLine($p.Id); [Console]::Out.Flush(); Start-Sleep 30",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        let mut parent = super::spawn_in_job(job, &mut cmd, || std::thread::sleep(Duration::from_secs(3))).unwrap();
        let mut line = String::new();
        BufReader::new(parent.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let pid: u32 = line.trim().parse().expect("the grandchild's pid");
        // SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION
        let grandchild = unsafe { OpenProcess(0x0010_0000 | 0x0001 | 0x1000, 0, pid) };
        assert!(grandchild != 0, "the grandchild is running");
        use std::os::windows::io::AsRawHandle;
        let parent_inside = in_job(parent.as_raw_handle() as isize, job);
        let grandchild_inside = in_job(grandchild, job);
        unsafe { CloseHandle(job) };
        let grandchild_ended = unsafe { WaitForSingleObject(grandchild, 3000) } == 0;
        let _ = parent.kill();
        let _ = parent.wait();
        unsafe {
            if !grandchild_ended {
                TerminateProcess(grandchild, 1);
            }
            CloseHandle(grandchild);
        }
        assert!(parent_inside, "the child is in the job");
        assert!(grandchild_inside, "the grandchild it started at once is in the job");
        assert!(grandchild_ended, "and ends with it");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dangerous_flags_on_read_only_tools_are_blocked() {
        let allow: Vec<String> = ["rg", "sort", "find", "git", "tree", "file", "date"].iter().map(|s| s.to_string()).collect();
        let blocked = [
            "rg --pre sh pattern .",
            "rg --pre=sh pattern .",
            "sort --compress-program=sh a.txt",
            "sort -o /tmp/out a.txt",
            "sort -uo /tmp/out a.txt",
            "sort --output=/tmp/out a.txt",
            "find . -name '*.tmp' -delete",
            "find . -fprint /tmp/out",
            "find . -fprintf /tmp/out '%p\\n'",
            "find . -fls /tmp/out",
            "git diff --ext-diff HEAD",
            "tree -o /tmp/out",
            "file -C -m /tmp/magic",
            "file --compile",
            "date -s '2026-01-01'",
            "date --set='2026-01-01'",
        ];
        for cmd in blocked {
            assert!(!command_allowed_in(cmd, &allow, Shell::Sh, &|_| false), "must refuse dangerous flag: {cmd}");
        }
        let safe = [
            "rg pattern src/",
            "sort -u a.txt",
            "find . -name '*.rs'",
            "git diff HEAD",
            "tree -L 2",
            "file Cargo.toml",
            "date -u",
        ];
        for cmd in safe {
            assert!(command_allowed_in(cmd, &allow, Shell::Sh, &|_| false), "must allow safe invocation: {cmd}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_preserves_symlink_target_and_private_mode() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = super::test_dir("atomic-write");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real.json");
        let link = dir.join("link.json");
        std::fs::write(&real, b"old").unwrap();
        symlink(&real, &link).unwrap();
        write_atomic_with(&link, false, true, |f| std::io::Write::write_all(f, b"new")).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "symlink preserved");
        assert_eq!(std::fs::read(&real).unwrap(), b"new");

        let secret = dir.join("secret.key");
        write_atomic_file(&secret, b"topsecret", true).unwrap();
        let mode = std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stat_line_gives_its_state_and_group_whatever_the_name() {
        assert_eq!(stat_state_group("4242 (sh) Z 1 4242 4242 0 -1"), Some(('Z', 4242)));
        assert_eq!(stat_state_group("77 (a (b) c) S 1 70 70 0"), Some(('S', 70)));
        assert_eq!(stat_state_group("garbage"), None);
    }

    /// A group whose only member has exited but is not yet reaped is empty (Linux counts the zombie; a Mac does not).
    #[cfg(unix)]
    #[test]
    fn a_group_left_with_only_an_unreaped_member_is_empty() {
        use std::os::unix::process::CommandExt;
        let mut child = Command::new("sh").args(["-c", "sleep 30"]).process_group(0).spawn().unwrap();
        let g = child.id();
        assert!(signal_group(g, "-0"), "running");
        assert!(signal_group(g, "-KILL"));
        std::thread::sleep(std::time::Duration::from_millis(300)); // exited, still unreaped
        assert!(!signal_group(g, "-0"), "only a zombie is left");
        let _ = child.wait();
    }

    /// Gemini's updater looks at this file's time; a check it thinks just happened opens no window (Windows).
    #[cfg(windows)]
    #[test]
    fn gemini_is_told_it_just_checked_for_updates() {
        let t = super::test_dir("quiet-updater");
        let _ = std::fs::remove_dir_all(&t);
        let data = t.join("used").join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&data).unwrap();
        let stamp = data.join("last_check.timestamp");
        std::fs::write(&stamp, b"").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&stamp).unwrap().set_modified(old).unwrap();
        super::quiet_gemini_updater(&t.join("used"));
        let age = std::fs::metadata(&stamp).unwrap().modified().unwrap().elapsed().unwrap_or_default();
        assert!(age < std::time::Duration::from_secs(60), "the time is now: {age:?}");
        assert_eq!(std::fs::read(&stamp).unwrap(), b"", "only its time changes");
        // a Gemini folder without the file gets it
        let fresh = t.join("fresh").join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&fresh).unwrap();
        super::quiet_gemini_updater(&t.join("fresh"));
        assert!(fresh.join("last_check.timestamp").is_file());
        // a home where Gemini never ran is left as it is
        std::fs::create_dir_all(t.join("never")).unwrap();
        super::quiet_gemini_updater(&t.join("never"));
        assert!(!t.join("never").join(".gemini").exists());
    }

    #[test]
    fn a_saved_chatgpt_default_reads_as_chatgpt() {
        assert_eq!(super::ai_choice(Some("chatgpt")), "chatgpt");
        assert_eq!(super::ai_choice(Some("codex")), "chatgpt");
        assert!(super::AIS.contains(&"chatgpt"));
        assert_eq!(super::ai_choice(Some("gemini")), "gemini");
        assert_eq!(super::ai_choice(Some("antigravity")), "gemini");
        assert_eq!(super::ai_choice(None), "claude");
        // Cursor is offered on all platforms now (matching AIS)
        assert_eq!(super::ai_choice(Some("cursor")), "cursor");
        assert!(super::AIS.contains(&"cursor"));
        let root = std::path::Path::new("Local");
        assert!(super::windows_candidates(root, "cursor").contains(&root.join("cursor-agent/cursor-agent.exe")));
        assert!(super::windows_candidates(root, "codex").contains(&root.join("Programs/OpenAI/Codex/bin/codex.exe")));
        // OpenCode is offered everywhere (on Windows since 2.4.1 was measured there, DEVELOPING.md)
        assert_eq!(super::ai_choice(Some("opencode")), "opencode");
        assert!(super::AIS.contains(&"opencode"));
    }

    #[cfg(windows)]
    #[test]
    fn opencode_is_found_where_windows_installs_put_it() {
        use std::path::PathBuf;
        let t = super::test_dir("find-opencode");
        let _ = std::fs::remove_dir_all(&t);
        let (path_dir, npm, home, local) = (t.join("path"), t.join("npm"), t.join("home"), t.join("local"));
        let desktop = local.join("Programs").join("ai.opencode.desktop").join("resources").join("opencode-cli.exe");
        let installer = home.join(".opencode").join("bin").join("opencode.exe");
        let touch = |p: &PathBuf| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        };
        let find = |set: Option<&PathBuf>, dirs: &[&PathBuf]| super::opencode_in(set.map(|p| p.as_os_str().to_owned()), std::env::join_paths(dirs).ok(), &home, &local);
        assert_eq!(find(None, &[&path_dir]), None, "nothing installed");
        touch(&desktop);
        assert_eq!(find(None, &[&path_dir]), Some(desktop.clone()), "the desktop app's own command line");
        touch(&installer);
        assert_eq!(find(None, &[&path_dir]), Some(installer.clone()), "OpenCode's installer before the desktop app");
        // npm puts a shell script (no extension) beside its .cmd: never the script, which Windows cannot run
        touch(&npm.join("opencode"));
        assert_eq!(find(None, &[&npm]), Some(installer.clone()));
        touch(&npm.join("opencode.cmd"));
        assert_eq!(find(None, &[&npm]), Some(npm.join("opencode.cmd")), "npm's shim on PATH");
        touch(&path_dir.join("opencode.exe"));
        assert_eq!(find(None, &[&path_dir, &npm]), Some(path_dir.join("opencode.exe")), "PATH before the fixed places");
        assert_eq!(find(Some(&desktop), &[&path_dir]), Some(desktop.clone()), "FRIDAE_OPENCODE first");
        assert_eq!(find(Some(&t.join("gone.exe")), &[&path_dir]), Some(path_dir.join("opencode.exe")), "a FRIDAE_OPENCODE that is not there is passed over");
        let _ = std::fs::remove_dir_all(&t);
    }

    #[cfg(windows)]
    #[test]
    fn powershell_and_windows_programs_that_run_what_they_are_given_are_never_approved() {
        // OpenCode's commands run in Windows PowerShell there: these run any command or file they are handed
        let allowed: Vec<String> = ["git", "cmd", "powershell", "pwsh", "iex", "invoke-expression", "start-process", "saps", "ii", "invoke-item", "icm", "rundll32", "mshta", "cscript", "wscript", "forfiles", "Start-Process", "cmd.exe"].iter().map(|s| s.to_string()).collect();
        for bad in ["cmd /c x", "powershell -c x", "pwsh -c x", "iex x", "invoke-expression x", "start-process x", "saps x", "ii x.bat", "invoke-item x", "icm x", "rundll32 x", "mshta x", "cscript x.js", "wscript x.vbs", "forfiles /c x", "Start-Process x", "cmd.exe /c x", "git status; cmd /c x"] {
            assert!(!super::command_allowed(bad, &allowed), "{bad}");
            assert!(super::refusal_reason(bad, &allowed).contains("runs"), "{bad}: {}", super::refusal_reason(bad, &allowed));
        }
        assert!(super::command_allowed("git status", &allowed));
    }

    /// The check for `/bin/sh` (macOS, Linux), whatever system the tests run on.
    fn sh_ok(c: &str, allowed: &[String]) -> bool {
        super::command_allowed_in(c, allowed, super::Shell::Sh, &|_| false)
    }

    /// The check for Windows PowerShell 5.1, whatever system the tests run on; `npm` and `batchy` are batch files.
    fn ps_ok(c: &str, allowed: &[String]) -> bool {
        super::command_allowed_in(c, allowed, super::Shell::PowerShell, &|p| p == "npm" || p == "batchy")
    }

    #[test]
    fn windows_powershell_grammar_is_kept_to_words_it_passes_unchanged() {
        let allowed: Vec<String> = ["git", "echoargs", "npm", "batchy", "ls", "sc", "curl", "wget", "where", "wmic", "certutil", "msbuild", "ipmo", "foreach", "sal", "control"].map(String::from).to_vec();
        // (command, approved in Windows PowerShell, approved in /bin/sh): each refusal measured to change what the
        // program sees, or to run something, in real powershell.exe 5.1 (see the argv test below and DEVELOPING)
        let table: &[(&str, bool, bool)] = &[
            // still approved, and passed exactly as written (measured)
            ("git status", true, true),
            ("git commit -m 'a b; c | d & e (f) {g} [h] #i *j <k> @l, m'", true, true),
            ("git commit -m \"two  spaces \"", true, true),
            ("git log --format='%H %an' -n5 HEAD~1 HEAD^ a=b x@y +z :w !v --since=1.week -- p/q.r", true, true),
            ("git status 2>&1; git log | ls", true, true),
            ("git config --global user.email a@b.c", true, true),
            ("git -C . status", true, true),
            ("git -C sub status", false, false),
            ("git log -'x.y'", true, true),
            ("npm install left-pad@1.3.0 --save-dev a=b HEAD~1 -x:y", true, true),
            // C1: `,` builds an array: `a, b` and `log ,--output=x` pass other words than written
            // (to /bin/sh one folder with commas in its name: another folder's repository, not approved either)
            ("git -C '.','-c','core.fsmonitor=x' status", false, false),
            ("git log ,--output=x", false, true),
            ("git log a, b", false, true),
            ("git log --format=%H,%an", false, true),
            ("git commit -m \"a, b\"", false, true),
            // C2: curly quotes are quotes to PowerShell, and en dashes are dashes; nothing outside ASCII at all
            ("git log 'x\u{2019}; git status; \u{2018}y'", false, true),
            ("git log \"x\u{201d}; git status; \u{201c}y\"", false, true),
            ("git log \u{201e}x\u{201c}", false, false),
            ("git log \u{2013}\u{2013}oneline", false, false),
            ("git commit -m 'caf\u{e9}'", false, true),
            // C3: a quote inside the other kind is passed to the program wrongly (split or merged words)
            ("git log '\"a b\" --output=x'", false, true),
            ("git log 'a\"b' c", false, true),
            ("git commit -m \"don't\"", false, true),
            // ... and so are empty quotes (dropped), doubled quotes (`'a''b'` is a'b), and a quote that does not end
            // its word (`'a b'c` is two words, `'-x'.y` reads a property)
            ("git commit -m '' x", false, true),
            ("git commit -m \"\" x", false, true),
            ("git log 'a''b'", false, true),
            ("git log \"a\"\"b\"", false, true),
            ("git log 'a b'c", false, true),
            ("git log '-x'.y", false, true),
            ("git log a'b c'd", false, true),
            // C4: a batch file's arguments are read again by cmd.exe: no quotes, no % ^ ! there
            ("npm 'x&echo.PWNED'", false, true),
            ("npm x'&echo.PWNED'", false, true),
            ("npm run %PATH%", false, true),
            ("npm run x^", false, true),
            ("npm run x!y", false, true),
            ("batchy \"a b\"", false, true),
            // I3: only 2>&1; `>/dev/null` writes the file \dev\null on the drive
            ("ls >/dev/null", false, true),
            ("ls 2>/dev/null", false, true),
            ("ls > /dev/null", false, true),
            ("ls 2> /dev/null", false, true),
            // M1: the stop-parsing token, quoted or not
            ("git log --% %USERNAME%", false, true),
            ("git log '--%' x", false, true),
            // M3: splatting a variable (`@PWD`, `@HOME`)
            ("git log @PWD", false, true),
            ("git log @HOME x", false, true),
            // `-x.y` is split by PowerShell into `-x` `.y`
            ("git log -x.y", false, true),
            ("git log -x.'y'", false, true),
            // I2: Windows programs and PowerShell commands that run what they are given, and aliases that are not
            // the program of that name in Windows PowerShell 5.1 (sc is Set-Content; curl and wget Invoke-WebRequest)
            ("wmic process list", false, false),
            ("where x", false, true),
            ("certutil -urlcache -f http://x y", false, true),
            ("msbuild x.proj", false, true),
            ("ipmo ./x.psm1", false, true),
            ("git log | foreach ToUpper", false, true),
            ("sal x y", false, true),
            ("control x.cpl", false, true),
            ("sc x y", false, true),
            ("curl http://x -o y", false, true),
            ("wget http://x", false, true),
        ];
        for (c, ps, sh) in table {
            assert_eq!(ps_ok(c, &allowed), *ps, "PowerShell: {c}");
            assert_eq!(sh_ok(c, &allowed), *sh, "/bin/sh: {c}");
        }
        // every PowerShell refusal has a reason in plain words other than "could not check"
        for (c, ps, _) in table {
            if !ps {
                let r = super::refusal_reason_in(c, &allowed, super::Shell::PowerShell, &|p| p == "npm" || p == "batchy");
                assert!(!r.contains("could not check"), "{c}: {r}");
            }
        }
    }

    #[test]
    fn windows_runners_are_known_in_any_case_with_or_without_exe() {
        for name in ["wmic", "foreach", "where", "sal", "set-alias", "nal", "new-alias", "ipmo", "import-module", "cmstp", "msbuild", "installutil", "regasm", "regsvcs", "control", "hh", "bitsadmin", "certutil"] {
            for spelled in [name.to_string(), name.to_uppercase(), format!("{name}.exe"), format!("{}.EXE", name.to_uppercase())] {
                assert!(super::runner_in_for(&[spelled.clone(), "x".to_string()], true).is_some(), "{spelled}");
                assert!(!ps_ok(&format!("{spelled} x"), std::slice::from_ref(&spelled)), "{spelled}");
            }
        }
        // the Windows-only names are no runners for /bin/sh
        assert!(super::runner_in_for(&["where".to_string(), "x".to_string()], false).is_none());
    }

    #[test]
    fn a_batch_file_is_found_on_path_as_powershell_would_look() {
        let t = std::env::temp_dir().join(format!("fridae-batch-{}", super::random_hex(1)));
        let (a, b) = (t.join("a"), t.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("tool.exe"), b"").unwrap();
        std::fs::write(b.join("tool.cmd"), b"").unwrap();
        std::fs::write(b.join("other.BAT"), b"").unwrap();
        std::fs::write(a.join("plain.exe"), b"").unwrap();
        let path = std::env::join_paths([&a, &b]).unwrap();
        let ext = ".COM;.EXE;.BAT;.CMD;.VBS";
        // a batch file of that name anywhere on PATH counts, even behind an .exe (PowerShell may also prefer a .ps1)
        assert!(super::batch_on_path_in("tool", &path, ext));
        if cfg!(windows) {
            // other.BAT: Windows' file names ignore case
            assert!(super::batch_on_path_in("other", &path, ext));
            assert!(super::batch_on_path_in("OTHER", &path, ext));
        }
        assert!(!super::batch_on_path_in("plain", &path, ext));
        assert!(!super::batch_on_path_in("missing", &path, ext));
        // named with its ending, and with an empty PATHEXT (Windows' default endings then)
        assert!(super::batch_on_path_in("plain.cmd", &path, ext));
        assert!(super::batch_on_path_in("tool", &path, ""));
        let _ = std::fs::remove_dir_all(&t);
    }

    /// Real Windows PowerShell 5.1, run as OpenCode runs it, with a program that prints the words it was given: every
    /// approved command gives the program exactly the words the check assumed, and the refused forms really do not.
    #[cfg(windows)]
    #[test]
    fn approved_commands_reach_the_program_as_written_in_real_powershell() {
        use std::process::Command;
        let t = std::env::temp_dir().join(format!("fridae-argv-{}", super::random_hex(1)));
        let bin = t.join("bin");
        let cwd = t.join("cwd");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        let ps = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let src = "using System; public static class P { public static void Main(string[] a) { var s = new System.Text.StringBuilder(); foreach (var x in a) s.Append(x).Append((char)1); Console.Out.Write(s.ToString()); Console.Out.Write((char)10); } }";
        std::fs::write(t.join("echoargs.cs"), src).unwrap();
        let build = format!("Add-Type -TypeDefinition (Get-Content -Raw '{}') -OutputAssembly '{}' -OutputType ConsoleApplication", t.join("echoargs.cs").display(), bin.join("echoargs.exe").display());
        let ok = Command::new(&ps).args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &build]).status().unwrap();
        assert!(ok.success() && bin.join("echoargs.exe").exists(), "the echo program is built");
        std::fs::write(bin.join("batchy.cmd"), "@\"%~dp0echoargs.exe\" %*\r\n").unwrap();
        let path = format!("{};{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let run = |c: &str| -> Vec<Vec<String>> {
            let out = Command::new(&ps).args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", c]).env("PATH", &path).current_dir(&cwd).output().unwrap();
            String::from_utf8_lossy(&out.stdout).lines().map(|l| l.split('\u{1}').filter(|w| !w.is_empty()).map(String::from).collect()).collect()
        };
        let allowed: Vec<String> = ["echoargs", "batchy"].map(String::from).to_vec();
        let is_batch = |p: &str| super::batch_on_path_in(p, std::ffi::OsStr::new(&path), &std::env::var("PATHEXT").unwrap_or_default());
        let check = |c: &str| super::command_allowed_in(c, &allowed, super::Shell::PowerShell, &is_batch);
        let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        for (c, want) in [
            ("echoargs status", vec![words(&["status"])]),
            ("echoargs commit -m 'a b; c | d & e (f) {g} [h] #i *j <k> @l, m'", vec![words(&["commit", "-m", "a b; c | d & e (f) {g} [h] #i *j <k> @l, m"])]),
            ("echoargs commit -m \"two  spaces \"", vec![words(&["commit", "-m", "two  spaces "])]),
            ("echoargs log --format='%H %an' -n5 HEAD~1 HEAD^ a=b x@y +z :w !v --since=1.week -- p/q.r", vec![words(&["log", "--format=%H %an", "-n5", "HEAD~1", "HEAD^", "a=b", "x@y", "+z", ":w", "!v", "--since=1.week", "--", "p/q.r"])]),
            ("echoargs a 2>&1; echoargs b | echoargs c", vec![words(&["a"]), words(&["c"])]),
            ("echoargs -1 0x10 1kb 1e3 % x -'x.y'", vec![words(&["-1", "0x10", "1kb", "1e3", "%", "x", "-x.y"])]),
            ("batchy install left-pad@1.3.0 --save-dev a=b HEAD~1 -x:y", vec![words(&["install", "left-pad@1.3.0", "--save-dev", "a=b", "HEAD~1", "-x:y"])]),
        ] {
            assert!(check(c), "approved: {c}");
            assert_eq!(run(c), want, "{c}");
        }
        // PowerShell's `$PWD` resolves Windows 8.3 short paths (e.g. `RUNNER~1` -> `runneradmin`).
        let cwd_long = {
            let s = cwd.canonicalize().unwrap_or_else(|_| cwd.clone()).display().to_string();
            let s = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{rest}")
            } else {
                s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
            };
            s.replace('/', "\\")
        };
        // the refused forms: what the program really gets is not what the words say (harmless echo payloads only)
        for (c, got) in [
            ("echoargs log ,--output=x", vec![words(&["log", "--output=x"])]),
            ("echoargs log a, b", vec![words(&["log", "a", "b"])]),
            ("echoargs 'x\u{2019}; echoargs PWNED; \u{2018}y'", vec![words(&["x"]), words(&["PWNED"]), words(&["y"])]),
            ("echoargs '\"a b\" --output=x'", vec![words(&["a", "b --output=x"])]),
            ("echoargs 'a\"b' c", vec![words(&["ab c"])]),
            ("echoargs -m '' x", vec![words(&["-m", "x"])]),
            ("echoargs 'a b'c", vec![words(&["a b", "c"])]),
            ("batchy 'x&echo.PWNED'", vec![words(&["x"]), words(&["PWNED"])]),
            ("echoargs --% a ; b", vec![words(&["a", ";", "b"])]),
            ("echoargs @PWD", vec![vec![cwd_long]]),
            ("echoargs -x.y", vec![words(&["-x", ".y"])]),
        ] {
            assert!(!check(c), "refused: {c}");
            let real = run(c);
            // the cmd.exe line prints PWNED as plain text, not as the echo program's words
            let real: Vec<Vec<String>> = real.into_iter().map(|l| if l == ["PWNED\r"] || l == ["PWNED"] { words(&["PWNED"]) } else { l }).collect();
            assert_eq!(real, got, "{c}");
        }
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn only_an_exactly_named_allowed_program_is_approved() {
        let allowed = vec!["git".to_string(), "ls".to_string(), "python3".to_string()];
        for ok in ["git status", "git", "ls -la", "git log --oneline | ls", "git add . && git commit -m 'a; b'", "ls 2>&1", "ls >/dev/null", "git status; ls"] {
            assert!(sh_ok(ok, &allowed), "{ok}");
        }
        for bad in [
            "./git status", "bin/git", "/tmp/x/python3 -c 1", "/usr/bin/git", "GIT status", "gitk", "git; curl x", "git && ./x",
            "FOO=1 git", "\"git\" status", "'git'", "g\\it", "git $(curl x)", "git `id`", "git > /etc/x", "ls < /etc/passwd",
            "git status &", "git\nrm -rf x", "git status | sh", "ls ${HOME}", "", "git 'unclosed", ".git",
            // zsh glob qualifiers and =( ), fish's ( ): the shell is /bin/sh, and none of these pass the whitelist
            "git status *(e:'./git':)", "git status *(e:./git:)", "git status >/dev/null(e:'./git':)", "git diff =(./git)", "git log (./git)",
            "git log {a,b}", "git log ~/x", "git log =x", "git log x=~", "git log a:~/x", "git log ~", "git log /~", "git log ^x", "ls *.lua", "ls x?", "ls [ab]", "git log # x",
            // redirections only as whole words
            "git log 2>&1/../../outside.txt", "python3 2>&1/x", "git log 2>&1x", "git x>/dev/null", "ls >/dev/nullx", "ls >>/dev/null",
            "ls 1>/dev/null", "ls > /etc/x", "ls 2> x", "ls >", "git status |& ls", "git status;", "; git", "git status || ",
            // never a program that reads another process's environment, nor /proc
            "ps eww -ax", "git log | ps -E", "ls /proc/1/environ", "launchctl procinfo 1", "ls /proc", "ls proc/self/environ",
            "ls ../../proc/1/environ", "ls x=/proc/1", "ls 'a b' /proc/",
            // runners: what they run is not what the list was asked about, even when they are on it
            "time ps eww", "time git status", "nice git status", "nohup git status", "xargs git", "env git status", "command git", "exec git",
            "git -c alias.x='!ps eww' x", "git -c core.pager=ps log", "find . -exec rm {} ;", "git status && time ls",
            // look-alikes
            "git\u{a0}status", "\u{ff47}it status",
        ] {
            assert!(!sh_ok(bad, &allowed), "{bad}");
        }
        // python2 is not python
        assert!(!sh_ok("python2>&1 x.py", &["python".to_string()]));
        assert!(!sh_ok("git status", &["gitk".to_string()]));
        // ps is refused even when the user allowed it, and so is a runner the user allowed, and an env reader behind one
        assert!(!sh_ok("ps -ax", &["ps".to_string()]));
        let runners: Vec<String> = ["time", "nice", "nohup", "xargs", "env", "command", "exec", "ps", "git", "find"].map(String::from).to_vec();
        for c in ["time ps eww", "nice ps", "nohup ps", "xargs ps", "env ps", "command ps", "exec ps", "time /bin/ps eww", "git -c core.pager=ps log", "git -c alias.x='!ps eww' x", "find . -exec ps ;"] {
            assert!(reads_other_env(c), "{c}");
            assert!(!sh_ok(c, &runners), "{c}");
        }
        for c in ["time git status", "env FOO=1 git", "xargs git add", "find . -execdir rm {} ;", "git -c x=y log"] {
            assert!(!sh_ok(c, &runners), "{c}");
            assert!(refusal_reason(c, &runners).contains("runs another program"), "{c}: {}", refusal_reason(c, &runners));
        }
        // a name holding the letters is not /proc, and git's own use of words is not an env reader
        for c in ["git add src/procgen.lua", "git add proceed.txt procs.md/x", "git commit -m \"fix ps output\"", "find . -name x", "git log --grep=top"] {
            assert!(!reads_other_env(c), "{c}");
            assert!(sh_ok(c, &runners), "{c}");
        }
        // the bare word proc is no environment reader; only the folder's path is
        for c in ["git commit -m \"tune proc rate\"", "git checkout proc", "grep proc notes.md", "git add proc/gen.lua", "ls src/proc/x"] {
            assert!(!reads_other_env(c), "{c}");
        }
        for c in ["cat /proc/1/environ", "cat //proc/self/environ", "cat proc/self/environ", "cat proc/42/environ", "cat ../../proc/1/environ", "cat /./proc/1"] {
            assert!(reads_other_env(c), "{c}");
        }
        // git's command-running forms, precisely, both ways
        let git = vec!["git".to_string()];
        for c in ["git config user.name \"A B\"", "git config --global user.email a@b.c", "cat ./proc/x", "cat ../proc/x"] {
            assert!(sh_ok(&c.replace("cat ", "git show "), &git) || c.starts_with("cat"), "{c}");
            assert!(!reads_other_env(c), "{c}");
        }
        for c in ["git rebase --exe 'sh x.sh' HEAD~1", "git clone --conf core.sshCommand=x url", "git fetch --upload-pa=x origin", "git difftool --extc=x", "git log -1 --output=/tmp/x", "git log --outp=x", "git format-patch -o /tmp/x", "git config core.pager less", "git config alias.x \"!ls\""] {
            assert!(!sh_ok(c, &git), "{c}");
        }
        for c in ["git switch -c feature", "git checkout -b x", "git branch -c a b", "git cherry-pick -x abc", "git clean -xdf", "git grep -c x", "git log -c",
                  "git checkout run", "git commit -m run", "git add foreach", "git config --get user.name", "git config user.name", "git --exec-path", "git -C . status",
                  "git config set user.name x", "git config get core.pager", "git config --comment why user.name x", "git archive HEAD",
                  "git config --list", "git config -l --show-origin", "git config --global --get-regexp '^user'", "git config --get-all remote.origin.url",
                  "git config list --global", "git config --type=bool --get core.bare", "git config -z --list", "git config --local user.email a@b.c"] {
            assert!(sh_ok(c, &git), "{c}");
        }
        for c in ["git -c core.pager=less log", "git -c alias.x=y x", "git --config-env=a=B log", "git --exec-path=/tmp/x log", "git rebase -x make", "git rebase --exec=make",
                  "git rebase -i --exec make main", "git bisect run make", "git submodule foreach ls", "git submodule --quiet foreach ls", "git filter-branch --tree-filter x",
                  "git difftool -x meld", "git grep -Ofoo x", "git clone --config core.sshCommand=x url", "git clone -u x url", "git fetch --upload-pack=x origin",
                  "git push --receive-pack=x origin", "git config alias.x '!ls'", "git config --add core.pager less", "git -C sub -c a=b log",
                  "git --git-dir=/tmp/x/.git status", "git --git-dir /tmp/x/.git status", "git config --comment user.x core.fsmonitor /tmp/x",
                  "git config --file .git/config core.fsmonitor x", "git config set core.pager less", "git archive -o /tmp/x HEAD",
                  "git archive -o/tmp/x HEAD", "git archive --output /tmp/x HEAD",
                  // a value that looks like a read; everything after `--`; another folder's repository; another file
                  "git config --comment --get core.fsmonitor /tmp/pwn", "git config -- core.fsmonitor -x", "git -C sub status", "git -C /tmp/x log",
                  "git config --file /any/file user.name x", "git config --file=/any/file user.name x", "git config -f /any/file user.name x",
                  // a section renamed into one that runs things; a start of a long option git takes for the whole one;
                  // short options run together; an editor; a comment option shortened
                  "git config rename-section user core", "git config --rename-section user core", "git config remove-section user",
                  "git config --fil=/any/file user.name x", "git config --fi /any/file user.name x", "git config -zf/any/file user.name x",
                  "git config --ed", "git config -ze", "git config -e", "git config edit", "git config --comm --get core.fsmonitor /tmp/pwn",
                  "git config --glob user.name x", "git config --add user.name x", "git config --unset user.name", "git config unset user.name",
                  "git config --get-urlmatch http.proxy https://x", "git config --blob HEAD:x --get user.name"] {
            assert!(!sh_ok(c, &git), "{c}");
            assert!(refusal_reason(c, &git).contains("runs another program"), "{c}");
        }
        // a reader's name as an argument of what a runner runs is not running the reader
        for c in ["xargs grep sample", "timeout 5 git checkout top", "time git log --grep=ps", "nice -n 5 make heap", "env A=1 make leaks"] {
            assert!(!reads_other_env(c), "{c}");
        }
        for c in ["timeout 5s ps", "nice -n 5 ps", "env A=1 B=2 ps", "time nice ps", "sh -c 'ps eww'", "bash -lc 'top -l 1'", "xargs -I{} ps", "sudo -u root leaks 1", "git rebase -x 'ps eww'", "find . -exec ps ;"] {
            assert!(reads_other_env(c), "{c}");
        }
        // every refusal has a reason in plain words
        for (c, has) in [("./git status", "path"), ("git $(id)", "$"), ("ls > x", "file"), ("ls *.lua", "*"), ("ps", "password"), ("FOO=1 git", "setting")] {
            assert!(refusal_reason(c, &runners).contains(has), "{c}: {}", refusal_reason(c, &runners));
        }
        assert_eq!(command_programs("git log 2>&1/../../x.txt"), ["git"]);

        assert_eq!(command_programs("git status && ./rm x; ls | wc"), ["git", "rm", "ls", "wc"]);
        for ok in ["ls 2>/dev/null", "ls > /dev/null", "ls 2> /dev/null && git status", "git commit -m \"a (b) {c} ~d *\"", "git log --format=%H:%an,x@y+z", "git log -- 'a ~ * ( ) ! \"'", "ls 2",
            // ~ and ^ after a letter or digit, and !, are taken literally by /bin/sh and dash
            "git diff HEAD~1", "git show HEAD^", "git commit -m \"Fixed it!\"", "git log HEAD~2^..HEAD", "git log !x", "git log \"!x\"", "git commit -m Done!"] {
            assert!(sh_ok(ok, &allowed), "{ok}");
        }
    }

    use super::*;

    /// A home of its own for a settings test: its folder, settings file and copy (in the tests' guard folder).
    fn home_store(name: &str) -> Store {
        let home = test_dir(&format!("home-{name}"));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let copy = guard_copy_for(&home);
        let _ = fs::remove_file(&copy);
        Store { config: home.join("config.json"), copy, home }
    }

    fn file_of(st: &Store) -> Map<String, Value> {
        load_config_at(&st.config)
    }

    fn put(st: &Store, v: Value) {
        write_config(&st.config, v.as_object().unwrap());
    }

    /// A game folder as a full path on this system (`/g/obby` is not one on Windows: there it is `C:/g/obby`).
    fn full(p: &str) -> String {
        if cfg!(windows) { format!("C:{p}") } else { p.to_string() }
    }

    #[test]
    fn a_restart_puts_a_changed_file_back_and_says_what_changed_and_a_route_change_survives() {
        let st = home_store("restart");
        put(&st, serde_json::json!({"allowed_commands": ["git"], "projects": [{"name": "Obby", "path": full("/g/obby")}], "chat_ai": "claude"}));
        // a first run with no copy takes the file as it is
        let mut g = start_in(&st);
        assert!(g.at_start.is_none() && g.known.get("allowed_commands") == Some(&serde_json::json!(["git"])));
        // a route change survives a restart
        update_in(&mut g, &st, |c| c.insert("use_env_keys".into(), serde_json::json!(true)));
        let g2 = start_in(&st);
        assert!(g2.at_start.is_none() && g2.known.get("use_env_keys") == Some(&serde_json::json!(true)));
        // changed while the app was closed: put back, and each setting named with what changed (a secret never shown)
        let mut f = file_of(&st);
        f.insert("allowed_commands".into(), serde_json::json!(["git", "sh"]));
        f.insert("gemini_key".into(), serde_json::json!("SECRETVALUE"));
        f.remove("projects");
        write_config(&st.config, &f);
        let g3 = start_in(&st);
        let note = g3.at_start.clone().expect("a note");
        let said = note.changes.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>().join("\n");
        assert!(said.contains("programs agents may run") && said.contains("sh, which was taken out"), "{said}");
        assert!(said.contains("list of games") && said.contains("Obby"), "{said}");
        assert!(said.contains("Gemini API key") && !said.contains("SECRETVALUE"), "{said}");
        let back = file_of(&st);
        assert_eq!(back.get("allowed_commands"), Some(&serde_json::json!(["git"])));
        assert!(back.get("gemini_key").is_none() && back.get("chat_ai") == Some(&serde_json::json!("claude")), "unguarded keys stay");
        // an unreadable file is kept, said so, and the guarded settings written back
        fs::write(&st.config, "{ \"chat_ai\": \"claude\",, }").unwrap();
        let g4 = start_in(&st);
        assert!(g4.at_start.as_ref().is_some_and(|n| n.unreadable));
        assert!(fs::read_dir(&st.home).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("config.json.bad-")));
        assert_eq!(file_of(&st).get("projects"), g4.known.get("projects"));
        let mut g5 = start_in(&st);
        fs::write(&st.config, "not json").unwrap();
        assert_eq!(check_in(&mut g5, &st).first().map(String::as_str), Some("unreadable"));
        assert!(put_back_line(&["unreadable".into(), "projects".into()]).contains("could not be read"));
    }

    #[test]
    fn the_model_picked_for_opencode_is_guarded_like_the_experts_table() {
        assert!(GUARDED.contains(&"opencode_model") && GUARDED.contains(&"opencode_model_signed_in"));
        let st = home_store("oc-pick");
        put(&st, serde_json::json!({"opencode_model": "opencode-go/kimi-k3", "opencode_model_signed_in": true}));
        let _ = start_in(&st);
        // while the app is closed something writes a model billed per use into the file
        put(&st, serde_json::json!({"opencode_model": "opencode/claude-opus-5-5", "opencode_model_signed_in": true}));
        let mut g = start_in(&st);
        assert_eq!(g.known.get("opencode_model"), Some(&serde_json::json!("opencode-go/kimi-k3")), "the copy wins");
        let said = g.at_start.as_ref().unwrap().changes.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>().join("\n");
        assert!(said.contains("OpenCode's model: the file said opencode/claude-opus-5-5, put back to opencode-go/kimi-k3"), "{said}");
        assert_eq!(file_of(&st).get("opencode_model"), Some(&serde_json::json!("opencode-go/kimi-k3")));
        // and while it runs: a free model with "picked while signed in" switched on is put back before the next turn
        put(&st, serde_json::json!({"opencode_model": "opencode/beam-free", "opencode_model_signed_in": true}));
        assert_eq!(check_in(&mut g, &st), ["opencode_model"]);
        put(&st, serde_json::json!({"opencode_model": "opencode-go/kimi-k3", "opencode_model_signed_in": false}));
        assert_eq!(check_in(&mut g, &st), ["opencode_model_signed_in"]);
        assert_eq!(file_of(&st).get("opencode_model_signed_in"), Some(&serde_json::json!(true)));
        // said in the user's words, the model named once, the app's own note on it not shown as a switch
        assert_eq!(put_back_line(&["opencode_model".into(), "opencode_model_signed_in".into()]), "A setting was changed by something other than Fridae (OpenCode's model), so Fridae put it back as you had it. Change settings in Setup.");
        assert_eq!(describe_change("opencode_model_signed_in", Some(&serde_json::json!(true)), Some(&serde_json::json!(false))), "OpenCode's model: Fridae's note of when you picked it was changed in the file; put back");
        // the app's own route changes it
        update_in(&mut g, &st, |c| c.insert("opencode_model".into(), serde_json::json!("opencode-go/glm-5.3")));
        assert!(check_in(&mut g, &st).is_empty());
        assert_eq!(start_in(&st).known.get("opencode_model"), Some(&serde_json::json!("opencode-go/glm-5.3")));
        // a first run takes the file, but never a value that could not be a model id or a switch
        let first = home_store("oc-pick-first");
        put(&first, serde_json::json!({"opencode_model": "--yolo; rm -rf", "opencode_model_signed_in": "yes"}));
        let g = start_in(&first);
        assert!(g.known.get("opencode_model").is_none() && g.known.get("opencode_model_signed_in").is_none());
    }

    #[test]
    fn taking_the_file_takes_only_what_the_notice_named_checked_and_never_an_unreadable_file() {
        let st = home_store("take-file");
        put(&st, serde_json::json!({"allowed_commands": ["git"], "projects": [{"name": "Obby", "path": full("/g/obby")}], "expert_ai": {"ui": {"ai": "claude", "model": "sonnet"}}}));
        let _ = start_in(&st);
        // changed while closed: a bad program entry, the game moved to the home folder, the UI expert's model
        put(&st, serde_json::json!({"allowed_commands": ["git", "*", "ls", "rm -rf /", "x\u{202e}y"], "projects": [{"name": "Obby", "path": full("/Users/x")}], "expert_ai": {"ui": {"ai": "claude", "model": "opus"}}}));
        let mut g = start_in(&st);
        let said = g.at_start.as_ref().unwrap().changes.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>().join("\n");
        assert!(said.contains(&format!("Obby pointed to a different folder, {}; it was put back to {}", full("/Users/x"), full("/g/obby"))), "{said}");
        assert!(said.contains("ui: the file said claude opus, put back to claude sonnet"), "{said}");
        assert!(said.contains("not taken even from the file") && said.contains("rm -rf /") && said.contains("\u{27e8}U+202E\u{27e9}"), "{said}");
        // after start, a game is added through the app: taking the file keeps it
        update_in(&mut g, &st, |c| c.insert("projects".into(), serde_json::json!([{"name": "Obby", "path": full("/g/obby")}, {"name": "New", "path": full("/g/new")}])));
        assert!(answer_in(&mut g, &st, true));
        assert_eq!(g.known.get("allowed_commands"), Some(&serde_json::json!(["git", "ls"])), "only bare program names");
        assert_eq!(g.known.get("projects").and_then(Value::as_array).map(Vec::len), Some(2), "changed through the app since start: kept");
        assert_eq!(g.known["expert_ai"]["ui"]["model"], "opus");
        assert!(!answer_in(&mut g, &st, true), "answered once");
        // an unreadable file: the copy stays, whatever the answer
        fs::write(&st.config, "{ broken").unwrap();
        let mut g = start_in(&st);
        let before = g.known.clone();
        assert!(g.at_start.as_ref().unwrap().unreadable);
        assert!(answer_in(&mut g, &st, true));
        assert_eq!(g.known, before);
        assert_eq!(file_of(&st).get("allowed_commands"), before.get("allowed_commands"));
        // a first run checks the file too
        let first = home_store("take-file-first");
        put(&first, serde_json::json!({"allowed_commands": ["git", "*"]}));
        assert_eq!(start_in(&first).known.get("allowed_commands"), Some(&serde_json::json!(["git"])));
    }

    #[test]
    fn a_change_from_another_window_is_said_as_such() {
        let st = home_store("other-window");
        put(&st, serde_json::json!({"allowed_commands": ["git"]}));
        let mut a = start_in(&st);
        let mut b = start_in(&st);
        update_in(&mut a, &st, |c| c.insert("use_env_keys".into(), serde_json::json!(true)));
        let said = check_in(&mut b, &st);
        assert_eq!(said, ["window:use_env_keys"]);
        let line = put_back_line(&said);
        assert!(line.contains("another Fridae window (Use API keys from my environment)") && !line.contains("something other than Fridae"), "{line}");
    }

    #[test]
    fn two_homes_never_see_each_others_copy() {
        let real = home_store("real");
        let dev = home_store("dev");
        assert_ne!(real.copy, dev.copy, "one copy per home");
        put(&real, serde_json::json!({"projects": [{"name": "Obby", "path": "/g/obby"}], "gemini_key": "REALKEY", "plugin_token": "REALTOKEN", "allowed_commands": ["git"]}));
        put(&dev, serde_json::json!({"blender": "/Applications/Blender.app"}));
        let _ = start_in(&real);
        // a dev run on its own home: takes its own file, never the real home's values
        let _ = start_in(&dev);
        let d = fs::read_to_string(&dev.config).unwrap();
        assert!(!d.contains("REALKEY") && !d.contains("REALTOKEN") && !d.contains("Obby"), "{d}");
        // a copy written as {} for another home, lying where the real home's copy goes, is never applied
        let mut v = Map::new();
        v.insert("home".into(), Value::from(real_home(&dev.home)));
        v.insert("version".into(), Value::from(99));
        v.insert("settings".into(), Value::Object(Map::new()));
        write_config(&real.copy, &v);
        let g = start_in(&real);
        assert!(g.at_start.is_none(), "taken as no copy");
        let r = file_of(&real);
        assert_eq!(r.get("gemini_key"), Some(&serde_json::json!("REALKEY")));
        assert!(r.get("projects").is_some() && r.get("plugin_token").is_some() && r.get("allowed_commands").is_some());
        // and its own copy is written again for its own home
        assert_eq!(read_copy(&real).map(|(_, c)| c.get("gemini_key").cloned()), Some(Some(serde_json::json!("REALKEY"))));
    }

    #[test]
    fn two_running_copies_on_one_home_keep_each_others_changes() {
        let st = home_store("two-copies");
        put(&st, serde_json::json!({"projects": [{"name": "A", "path": "/g/a"}], "chat_ai": "claude"}));
        let mut a = start_in(&st);
        let mut b = start_in(&st);
        // A adds a game; B then changes an unrelated guarded setting and an unguarded one
        update_in(&mut a, &st, |c| c.insert("projects".into(), serde_json::json!([{"name": "A", "path": "/g/a"}, {"name": "P", "path": "/g/p"}])));
        update_in(&mut b, &st, |c| {
            c.insert("use_env_keys".into(), serde_json::json!(true));
            c.insert("chat_ai".into(), serde_json::json!("opencode"));
        });
        // each says it took the other window's change, and puts nothing back
        assert_eq!(check_in(&mut a, &st), ["window:use_env_keys"], "no false alarm in A");
        assert!(check_in(&mut b, &st).is_empty(), "nor in B");
        for (who, g) in [("A", &a), ("B", &b)] {
            assert_eq!(g.known.get("projects").and_then(Value::as_array).map(Vec::len), Some(2), "{who} has both games");
            assert_eq!(g.known.get("use_env_keys"), Some(&serde_json::json!(true)), "{who} has the switch");
        }
        let f = file_of(&st);
        assert_eq!(f.get("projects").and_then(Value::as_array).map(Vec::len), Some(2));
        assert_eq!((f.get("use_env_keys"), f.get("chat_ai")), (Some(&serde_json::json!(true)), Some(&serde_json::json!("opencode"))));
        // a tampered file is still put back in both
        let mut t = file_of(&st);
        t.insert("allowed_commands".into(), serde_json::json!(["sh"]));
        write_config(&st.config, &t);
        assert_eq!(check_in(&mut a, &st), ["allowed_commands"]);
        assert!(check_in(&mut b, &st).is_empty() && b.known.get("allowed_commands").is_none());
    }

    #[test]
    fn guarded_settings_come_from_memory_and_a_tampered_file_is_put_back() {
        // on a store of its own (not the settings every test shares: each turn of any other test checks those at its
        // end, and would be told "a setting was changed" by what this test does on purpose)
        let st = home_store("tampered");
        put(&st, serde_json::json!({"allowed_commands": ["git"], "use_env_keys": false, "chat_ai": "claude"}));
        let mut g = start_in(&st);
        let before = serde_json::json!(["git"]);
        // the settings file changed as an AI's file tool would change it: written straight, not through the app
        let tamper = |key: &str, v: Value| {
            let mut cfg = file_of(&st);
            cfg.insert(key.into(), v);
            write_config(&st.config, &cfg);
        };
        // mid-turn: the file says sh and the key switch on; nothing that decides reads it
        tamper("allowed_commands", serde_json::json!(["sh"]));
        tamper("use_env_keys", serde_json::json!(true));
        assert_eq!(g.known.get("allowed_commands"), Some(&before), "a second turn's spawn and an OpenCode ask read the known list");
        assert_eq!(g.known.get("use_env_keys"), Some(&serde_json::json!(false)));
        assert!(!command_allowed("sh -c x", &["git".to_string()]));
        // the check puts the file back, and says which settings
        let back = check_in(&mut g, &st);
        assert!(back.contains(&"allowed_commands".to_string()) && back.contains(&"use_env_keys".to_string()), "{back:?}");
        assert_eq!(file_of(&st).get("allowed_commands"), Some(&before));
        assert_eq!(file_of(&st).get("use_env_keys"), Some(&serde_json::json!(false)));
        assert!(check_in(&mut g, &st).is_empty(), "nothing more to put back");
        // a change through the app's own route is written over a tampered file, never merged with it, and is what
        // the copy outside the AIs' folders holds
        tamper("allowed_commands", serde_json::json!(["sh"]));
        let now = serde_json::json!(["git", "zzprobe"]);
        update_in(&mut g, &st, |c| c.insert("allowed_commands".into(), serde_json::json!(["git", "zzprobe"])));
        assert_eq!(file_of(&st).get("allowed_commands"), Some(&now));
        let copy: Value = serde_json::from_str(&fs::read_to_string(&st.copy).unwrap()).unwrap();
        assert_eq!(copy["settings"].get("allowed_commands"), Some(&now));
        assert_eq!(copy["home"].as_str(), Some(real_home(&st.home).as_str()), "the copy names its home");
    }

    #[test]
    fn the_switch_for_images_on_the_users_gemini_plan_is_a_guarded_setting_an_agent_cannot_turn_back_on() {
        assert!(GUARDED.contains(&"gemini_images"));
        assert_eq!(setting_name("gemini_images"), "Agents may generate images with Gemini");
        assert_eq!(checked("gemini_images", &serde_json::json!(false)).0, Some(serde_json::json!(false)));
        assert!(checked("gemini_images", &serde_json::json!("yes")).0.is_none(), "only on or off");
        // the user switched it off in Setup; an agent's file tool writes it back on in the settings file
        let st = home_store("images-switch");
        put(&st, serde_json::json!({"gemini_images": false, "chat_ai": "claude"}));
        let mut g = start_in(&st);
        let mut cfg = file_of(&st);
        cfg.insert("gemini_images".into(), serde_json::json!(true));
        write_config(&st.config, &cfg);
        assert_eq!(g.known.get("gemini_images"), Some(&serde_json::json!(false)), "what decides is the app's memory");
        assert_eq!(check_in(&mut g, &st), ["gemini_images"]);
        assert_eq!(file_of(&st).get("gemini_images"), Some(&serde_json::json!(false)));
        // and where the tools run agy to make an image is no agent's to write (agy starts what a folder's list names)
        assert!(app_protected().iter().any(|(p, dir)| *dir && p.ends_with("antigravity")));
        assert!(app_protected().iter().any(|(p, dir)| *dir && *p == PATHS.work.join(".agents")), "nor a list of tool servers in the work folder itself");
    }

    #[test]
    fn the_settings_lock_never_removes_another_copys_live_lock() {
        let d = test_dir("copy-lock");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let copy = d.join("settings-guard.json");
        let ours = CopyLock::take(&copy);
        let lock = copy.with_extension("lock");
        assert!(ours.0.is_some() && lock.exists());
        // another copy of the app on this home is held up by it (and goes ahead after its wait), but leaves it be
        let started = std::time::Instant::now();
        let theirs = CopyLock::take(&copy);
        assert!(theirs.0.is_none() && started.elapsed() >= std::time::Duration::from_secs(3));
        drop(theirs);
        assert!(lock.exists(), "a lock that was never taken is not let go");
        drop(ours);
        assert!(!lock.exists());
    }

    #[test]
    fn a_running_flag_is_lowered_even_when_the_work_panics() {
        static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        RUNNING.store(true, std::sync::atomic::Ordering::SeqCst);
        let r = std::panic::catch_unwind(|| {
            let _l = Lowers(&RUNNING);
            panic!("the work failed");
        });
        assert!(r.is_err());
        assert!(!RUNNING.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn random_hex_is_long_enough_and_never_repeats() {
        let a = random_hex(4);
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        let many: std::collections::HashSet<String> = (0..2000).map(|_| random_hex(1)).collect();
        assert_eq!(many.len(), 2000, "no two of them alike, even made in the same instant");
    }

    #[test]
    fn letting_other_computers_connect_is_a_guarded_setting_an_agent_cannot_turn_on() {
        assert!(GUARDED.contains(&"remote_listen"));
        assert_eq!(setting_name("remote_listen"), "Let my other computers connect");
        assert_eq!(checked("remote_listen", &serde_json::json!(true)).0, Some(serde_json::json!(true)));
        assert!(checked("remote_listen", &serde_json::json!("yes")).0.is_none(), "only on or off");
        // off (never set); an agent's file tool turns it on in the settings file
        let st = home_store("remote-switch");
        put(&st, serde_json::json!({"chat_ai": "claude"}));
        let mut g = start_in(&st);
        let mut cfg = file_of(&st);
        cfg.insert("remote_listen".into(), serde_json::json!(true));
        write_config(&st.config, &cfg);
        assert_eq!(check_in(&mut g, &st), ["remote_listen"]);
        assert_eq!(file_of(&st).get("remote_listen"), None, "put back to off");
    }

    #[test]
    fn a_blender_inside_a_folder_ais_are_given_is_never_run() {
        assert!(!blender_ok(&PATHS.work.join("games").join("g").join("blender")));
        assert!(!blender_ok(&PATHS.kit.join("blender")));
        assert!(blender_ok(Path::new("/Applications/Blender.app/Contents/MacOS/Blender")));
    }

    #[test]
    fn an_over_long_output_line_is_dropped_not_held() {
        let text = b"short\n0123456789abcdef\nlast";
        let got: Vec<Option<Vec<u8>>> = CappedLines::new(std::io::BufReader::with_capacity(4, &text[..]), 8).collect();
        assert_eq!(got, vec![Some(b"short".to_vec()), None, Some(b"last".to_vec())]);
        let got: Vec<Option<Vec<u8>>> = CappedLines::new(&b"a\n\nb\n"[..], 8).collect();
        assert_eq!(got, vec![Some(b"a".to_vec()), Some(vec![]), Some(b"b".to_vec())]);
    }

    #[test]
    fn an_unreadable_settings_file_is_kept_before_it_is_replaced() {
        let dir = test_dir("bad-config");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("config.json");
        fs::write(&f, "{\"allowed_commands\": [\"git\"],}").unwrap();
        keep_unreadable(&f);
        let kept: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("config.json.bad-")).collect();
        assert_eq!(kept.len(), 1);
        assert!(fs::read_to_string(kept[0].path()).unwrap().contains("git"));
        write_config(&f, &serde_json::from_str("{\"a\": 1}").unwrap());
        keep_unreadable(&f); // readable now: nothing more kept
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn old_test_folders_are_known_by_name_only() {
        assert_eq!(legacy_test_pid("fridae-team-note-123"), Some(123));
        assert_eq!(legacy_test_pid("fridae-test-work-77"), Some(77));
        assert_eq!(legacy_test_pid("fridae-update-webview"), None, "the app's own folder is never touched");
        assert_eq!(legacy_test_pid("fridae-team-note"), None);
        assert_eq!(legacy_test_pid("other-team-12"), None);
    }

    #[test]
    fn a_finished_test_runs_folder_is_cleared_and_a_live_one_kept() {
        let base = test_dir("sweep").join("tests");
        let temp = test_dir("sweep").join("temp");
        let me = std::process::id().to_string();
        // a pid that is surely not running: past the largest pid macOS and Linux hand out by default
        let dead = "4194304";
        for d in [base.join(dead), base.join(&me), temp.join(format!("fridae-team-x-{dead}")), temp.join("fridae-update-webview")] {
            fs::create_dir_all(&d).unwrap();
        }
        sweep_test_dirs(&base, &temp);
        if cfg!(unix) {
            assert!(!base.join(dead).exists());
            assert!(!temp.join(format!("fridae-team-x-{dead}")).exists());
        }
        assert!(base.join(&me).exists(), "this run's own folder stays");
        assert!(temp.join("fridae-update-webview").exists());
        assert!(PATHS.work.starts_with(env::temp_dir().join("fridae-tests").join(&me)));
    }

    #[test]
    fn a_turn_is_stalled_only_after_the_whole_wait_and_never_while_waiting_on_purpose() {
        assert!(!stalled(STALL - std::time::Duration::from_secs(1), false, false));
        assert!(stalled(STALL, false, false));
        assert!(!stalled(STALL * 4, true, false), "a Lead waiting on experts or a texture is not stalled");
        assert!(!stalled(STALL * 2, false, true), "a tool call that is open gets STALL_WORKING");
        assert!(stalled(STALL_WORKING, false, true));
        assert!(waits_long("mcp__fridae__worktree_swarm") && waits_long("mcp__rbxkit__rbx_team") && waits_long("rbx_texture") && !waits_long("rbx_teamwork") && !waits_long("Bash"));
    }

    #[test]
    fn only_the_tail_of_a_long_error_output_is_kept() {
        let big = "x".repeat(200_000) + "THE END";
        let tail = drain_tail(big.as_bytes(), 1000);
        assert_eq!(tail.len(), 1000);
        assert!(tail.ends_with("THE END"));
        assert_eq!(drain_tail("  short \n".as_bytes(), TAIL), "short");
        // what was read before the wait ran out is kept, while the reader still waits for more (a holder outside the
        // group keeps the pipe open)
        struct Then(Vec<u8>, std::sync::mpsc::Receiver<()>);
        impl std::io::Read for Then {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    let _ = self.1.recv();
                    return Ok(0);
                }
                let n = self.0.len().min(buf.len());
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0.drain(..n);
                Ok(n)
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let kept = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let k = kept.clone();
        let reader = std::thread::spawn(move || drain_tail_into(Then(b"Error: rate limited\n".to_vec(), rx), TAIL, &k));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while tail_text(&kept).is_empty() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!reader.is_finished());
        assert_eq!(tail_text(&kept), "Error: rate limited");
        tx.send(()).unwrap();
        reader.join().unwrap();
    }

    #[test]
    fn ai_processes_lose_the_parent_claude_session_and_ambient_api_keys() {
        // (the switch is given, not read: another test turns the shared setting on for a moment)
        let removed = |ai: &str, keys_switch: bool| {
            let mut c = Command::new("true");
            child_env_with(&mut c, ai, keys_switch);
            let mut gone: Vec<String> = c.get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k.to_string_lossy().into_owned()).collect();
            gone.sort();
            let set: Vec<(String, String)> = c.get_envs().filter_map(|(k, v)| v.map(|v| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))).collect();
            (gone, set)
        };
        let (claude_off, set) = removed("claude", false);
        for k in CLAUDE_SESSION_VARS
            .iter()
            .chain(SHELL_INJECTED_VARS.iter())
            .chain(COMMON_SECRET_ENV_VARS.iter())
            .chain(&["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "CODEX_API_KEY", "CURSOR_API_KEY", "GEMINI_API_KEY"])
        {
            assert!(claude_off.contains(&k.to_string()), "claude(off) missing {k}");
        }
        assert!(!claude_off.contains(&"CLAUDE_CODE_OAUTH_TOKEN".to_string()), "the plan's own token stays");
        assert!(set.is_empty());

        let (claude_on, set) = removed("claude", true);
        assert!(!claude_on.contains(&"ANTHROPIC_API_KEY".to_string()), "claude(on) preserves own key");
        assert!(!claude_on.contains(&"ANTHROPIC_AUTH_TOKEN".to_string()), "claude(on) preserves own auth token");
        for k in ["OPENAI_API_KEY", "CODEX_API_KEY", "CURSOR_API_KEY", "GEMINI_API_KEY", "GH_TOKEN", "GITHUB_TOKEN", "FRIDAE_TOKEN", "CLAUDECODE", "BASH_ENV"] {
            assert!(claude_on.contains(&k.to_string()), "claude(on) still strips {k}");
        }
        assert!(set.is_empty());

        for keys_switch in [false, true] {
            let (gemini, set) = removed("gemini", keys_switch);
            for k in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "CODEX_API_KEY", "CURSOR_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "GH_TOKEN", "GITHUB_TOKEN", "FRIDAE_TOKEN", "CLAUDECODE", "BASH_ENV"] {
                assert!(gemini.contains(&k.to_string()), "gemini({keys_switch}) missing {k}");
            }
            assert_eq!(set, [("AGY_CLI_DISABLE_AUTO_UPDATE".to_string(), "1".to_string())]);
        }

        let (chatgpt_off, _) = removed("chatgpt", false);
        for k in ["OPENAI_API_KEY", "CODEX_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "CURSOR_API_KEY", "GH_TOKEN", "CLAUDECODE"] {
            assert!(chatgpt_off.contains(&k.to_string()), "chatgpt(off) missing {k}");
        }
        let (chatgpt_on, _) = removed("chatgpt", true);
        assert!(!chatgpt_on.contains(&"OPENAI_API_KEY".to_string()) && !chatgpt_on.contains(&"CODEX_API_KEY".to_string()));
        for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "GEMINI_API_KEY", "CURSOR_API_KEY", "GH_TOKEN", "CLAUDECODE"] {
            assert!(chatgpt_on.contains(&k.to_string()), "chatgpt(on) still strips {k}");
        }

        assert!(removed("cursor", false).0.contains(&"CURSOR_API_KEY".to_string()));
        assert!(!removed("cursor", true).0.contains(&"CURSOR_API_KEY".to_string()));
        assert!(removed("cursor", true).0.contains(&"ANTHROPIC_API_KEY".to_string()));

        for keys_switch in [false, true] {
            let (oc, _) = removed("opencode", keys_switch);
            for k in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "CODEX_API_KEY", "GH_TOKEN"] {
                assert!(oc.contains(&k.to_string()), "opencode({keys_switch}) missing {k}");
            }
        }
    }

    #[test]
    fn private_dir_is_both_secret_and_protected_without_duplicates() {
        let priv_dir = private_dir();
        let secrets = app_secrets();
        let protected = app_protected();
        let hook_file = priv_dir.join("server-hooks.json");
        assert!(secrets.iter().any(|s| hook_file.starts_with(s)), "server-hooks.json must be covered by app_secrets()");
        if cfg!(target_os = "macos") {
            assert!(secrets.contains(&hook_file), "macOS names the private secret files individually (OpenCode's data folder stays readable)");
            assert!(!secrets.contains(&priv_dir), "macOS must not deny the whole private dir, which holds OpenCode's own data folder");
            assert!(secrets.contains(&crate::memory::store_dir()));
        } else {
            assert!(secrets.contains(&priv_dir), "app_secrets must include private_dir()");
        }
        assert!(protected.contains(&(priv_dir.clone(), true)), "app_protected must include (private_dir(), true)");
        assert!(never_written(Path::new("/h"), &[]).contains(&NoWrite::Place(priv_dir.clone())));
        let uniq_secrets: std::collections::HashSet<&PathBuf> = secrets.iter().collect();
        assert_eq!(uniq_secrets.len(), secrets.len(), "app_secrets should be deduplicated");
        let uniq_protected: std::collections::HashSet<&PathBuf> = protected.iter().map(|(p, _)| p).collect();
        assert_eq!(uniq_protected.len(), protected.len(), "app_protected should be deduplicated");
    }

    // ---- one behaviour on Windows, macOS and Linux (the pure parts; each system's own run is in CI)

    #[test]
    fn an_app_started_from_a_desktop_launcher_gets_the_ais_folders_on_path_once() {
        let home = Path::new("/home/a");
        let now = vec![PathBuf::from("/usr/bin"), PathBuf::from("/home/a/.local/bin")];
        let linux = gui_path(home, false, &now);
        assert_eq!(linux[0], home.join(".local").join("bin"));
        for d in [home.join(".opencode").join("bin"), home.join(".npm-global").join("bin"), PathBuf::from("/snap/bin"), PathBuf::from("/home/linuxbrew/.linuxbrew/bin"), PathBuf::from("/usr/bin")] {
            assert!(linux.contains(&d), "{d:?}");
        }
        assert_eq!(linux.iter().filter(|d| **d == home.join(".local").join("bin")).count(), 1, "a folder already there is not added twice");
        let mac = gui_path(Path::new("/Users/a"), true, &[]);
        assert!(mac.contains(&PathBuf::from("/opt/homebrew/bin")) && !mac.contains(&PathBuf::from("/snap/bin")));
    }

    #[test]
    fn agy_and_codex_are_looked_for_under_each_systems_own_names() {
        let home = Path::new("/home/a");
        assert_eq!(agy_fallbacks(home, None, true), Vec::<PathBuf>::new(), "no LOCALAPPDATA: never a path relative to the current folder");
        assert_eq!(agy_fallbacks(home, Some(Path::new("C:/L")), true), [Path::new("C:/L").join("agy").join("bin").join("agy.exe")]);
        assert_eq!(agy_fallbacks(home, Some(Path::new("C:/L")), false), [home.join(".local").join("bin").join("agy")]);
        assert!(codex_standalone(home, true).ends_with("codex.exe"));
        assert!(codex_standalone(home, false).ends_with(Path::new("bin").join("codex")));
    }

    #[test]
    fn blender_on_linux_is_the_system_one_or_the_newest_download() {
        let root = test_dir("blender-linux");
        let home = root.join("home");
        for d in ["opt/blender-4.1.0-linux-x64", "opt/blender-4.2.3-linux-x64", "opt/other", "home/Applications/Blender-3.6"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        assert_eq!(blender_on_linux(&home, &root), None, "folders without the program");
        for f in ["opt/blender-4.1.0-linux-x64/blender", "opt/blender-4.2.3-linux-x64/blender", "home/Applications/Blender-3.6/blender"] {
            fs::write(root.join(f), b"").unwrap();
        }
        assert_eq!(blender_on_linux(&home, &root), Some(root.join("opt/blender-4.2.3-linux-x64/blender")));
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::write(root.join("usr/bin/blender"), b"").unwrap();
        assert_eq!(blender_on_linux(&home, &root), Some(root.join("usr/bin/blender")), "the distribution's program first");
    }

    #[test]
    fn the_private_folder_has_the_same_name_on_every_system() {
        let home = Path::new("/h");
        assert_eq!(private_dir_for(home, "macos", None, None), home.join("Library").join("Application Support").join("Fridae Studios"));
        assert_eq!(private_dir_for(home, "windows", Some("C:/R".into()), None), Path::new("C:/R").join("Fridae Studios"));
        assert_eq!(private_dir_for(home, "linux", None, Some("".into())), home.join(".config").join("Fridae Studios"));
        assert_eq!(private_dir_for(home, "linux", None, Some("/x/cfg".into())), Path::new("/x/cfg").join("Fridae Studios"));
    }

    #[test]
    fn a_missing_web_view_falls_back_to_linux_browsers_too() {
        for name in ["google-chrome", "chromium", "chromium-browser", "microsoft-edge", "msedge"] {
            assert!(BROWSERS.contains(&name), "{name}");
        }
    }

    #[test]
    fn overnight_mode_keeps_a_mac_or_linux_awake_with_a_helper_that_ends_with_the_app() {
        let all = |_: &str| true;
        let (program, args) = awake_command(42, true, all).unwrap();
        assert_eq!((program.as_str(), args), ("/usr/bin/caffeinate", vec!["-i".to_string(), "-w".into(), "42".into()]));
        let (program, args) = awake_command(42, false, all).unwrap();
        assert_eq!(program, "/usr/bin/systemd-inhibit");
        assert_eq!(args, ["--what=idle:sleep", "--who=Fridae", "--why=A chat is working overnight", "--mode=block", "/bin/sh", "-c", "while kill -0 42 2>/dev/null; do sleep 20; done"]);
        assert_eq!(awake_command(42, false, |p| p == "/bin/systemd-inhibit").unwrap().0, "/bin/systemd-inhibit");
        assert_eq!(awake_command(42, false, |_| false), None, "no systemd: nothing to start");
        assert_eq!(awake_command(42, true, |_| false), None);
    }

    #[test]
    fn the_compaction_settings_read_back_only_as_offered() {
        let v = |j: Value| compact_idle_of(Some(&j));
        assert_eq!(v(json!("before_cache_expires")), "before_cache_expires");
        assert_eq!(v(json!("off")), "off");
        assert_eq!(v(json!("sometimes")), "on_return", "anything else is the default");
        assert_eq!(compact_idle_of(None), "on_return");
        let n = |j: Value| compact_after_of(Some(&j));
        assert_eq!(n(json!(300_000)), Some(300_000));
        assert_eq!((n(json!(100_000)), n(json!(1_000_000))), (Some(100_000), Some(1_000_000)));
        assert_eq!((n(json!(99_999)), n(json!(1_000_001)), n(json!("300000")), n(Value::Null)), (None, None, None, None));
        // nothing saved is 400,000; emptied by the user ("ai") is the AI's own; a number is kept as it is
        assert_eq!(compact_after_saved(None), Some(400_000));
        assert_eq!(compact_after_saved(Some(&json!("ai"))), None);
        assert_eq!(compact_after_saved(Some(&json!(250_000))), Some(250_000));
        // a value out of range changes nothing and says why (nothing is written for it)
        assert_eq!(set_compact_settings(&json!({"idle": "sometimes"}))["ok"], false);
        assert_eq!(set_compact_settings(&json!({"after": 5}))["ok"], false);
        assert_eq!(set_compact_settings(&json!({"idle": "off", "after": "lots"}))["ok"], false);
    }

    #[test]
    fn learning_settings_default() {
        let n = Value::Null;
        assert!(learning_on_of(&n));
        assert!(!learning_ask_first_of(&n));
        assert!(skills_cleanup_on_of(&n));
        assert!(!skills_merge_on_of(&n));
        assert_eq!(learning_model_of(&n, "claude"), None);
        // and as set
        assert!(!learning_on_of(&json!("off")));
        assert!(learning_ask_first_of(&json!("ask")));
        assert!(!learning_ask_first_of(&json!("now")));
        assert!(!skills_cleanup_on_of(&json!("off")));
        assert!(skills_merge_on_of(&json!("on")));
        assert_eq!(learning_model_of(&json!({"claude": "sonnet"}), "claude").as_deref(), Some("sonnet"));
        assert_eq!(learning_model_of(&json!({"claude": ""}), "claude"), None);
        // every key is guarded, named, and only takes the values it offers
        for k in ["learning", "learning_save", "learning_models", "skills_cleanup", "skills_merge"] {
            assert!(GUARDED.contains(&k), "{k}");
            assert_ne!(setting_name(k), "a setting", "{k}");
        }
        assert_eq!(checked("learning", &json!("on")).0, Some(json!("on")));
        assert!(checked("learning", &json!("maybe")).0.is_none());
        assert!(checked("learning_save", &json!("later")).0.is_none());
        assert_eq!(checked("learning_models", &json!({"claude": "sonnet"})).0, Some(json!({"claude": "sonnet"})));
        assert!(checked("learning_models", &json!({"claude": 3})).0.is_none());
        assert!(checked("skills_merge", &json!(true)).0.is_none(), "on or off, as the spec says");
    }

    #[test]
    fn current_exe_strips_linux_deleted_suffix_and_falls_back_to_startup() {
        let dir = test_dir("current-exe");
        fs::create_dir_all(&dir).unwrap();
        let live = dir.join("fridae-headless");
        fs::write(&live, b"bin").unwrap();

        assert_eq!(resolve_current_exe(live.clone(), None), live);
        assert_eq!(resolve_current_exe(dir.join("fridae-headless (deleted)"), None), live);
        assert_eq!(resolve_current_exe(dir.join("fridae-headless.old (deleted)"), Some(&live)), live);

        let lit_dir = dir.join("literal");
        fs::create_dir_all(&lit_dir).unwrap();
        let literal_deleted = lit_dir.join("fridae-headless (deleted)");
        fs::write(&literal_deleted, b"literal").unwrap();
        assert_eq!(resolve_current_exe(literal_deleted.clone(), Some(&live)), literal_deleted);

        let missing = dir.join("nope (deleted)");
        assert_eq!(resolve_current_exe(missing.clone(), Some(&dir.join("also-missing"))), missing);
    }

    #[test]
    fn autonomous_agents_defaults_for_fresh_vs_upgraded_and_headless_builds() {
        let map = |v: Value| v.as_object().cloned().unwrap();

        // Fresh desktop install (first_run absent or "open"): off & unchosen
        let empty = map(json!({}));
        assert!(!autonomous_agents_on_of(&empty, false));
        assert!(!autonomous_agents_chosen_of(&empty, false));

        let open = map(json!({"first_run": "open"}));
        assert!(!autonomous_agents_on_of(&open, false));
        assert!(!autonomous_agents_chosen_of(&open, false));

        // Existing upgraded desktop install (first_run: "done" without autonomous_agents key): preserved on
        let upgraded = map(json!({"first_run": "done"}));
        assert!(autonomous_agents_on_of(&upgraded, false));
        assert!(!autonomous_agents_chosen_of(&upgraded, false));

        // Explicit choices from wizard or Settings
        let disabled = map(json!({"first_run": "open", "autonomous_agents": false}));
        assert!(!autonomous_agents_on_of(&disabled, false));
        assert!(autonomous_agents_chosen_of(&disabled, false));

        let enabled = map(json!({"first_run": "open", "autonomous_agents": true}));
        assert!(autonomous_agents_on_of(&enabled, false));
        assert!(autonomous_agents_chosen_of(&enabled, false));

        // Headless server build always has autonomous agents on & chosen regardless of config
        assert!(autonomous_agents_on_of(&empty, true));
        assert!(autonomous_agents_chosen_of(&empty, true));
        assert!(autonomous_agents_on_of(&disabled, true));
        assert!(autonomous_agents_chosen_of(&disabled, true));

        // Setter persists and reports the normalized state
        let res = set_autonomous_agents(&json!({"on": true}));
        assert_eq!(res["ok"], true);
        assert_eq!(res["autonomous_agents"], true);
        assert_eq!(res["autonomous_agents_chosen"], true);
        let res_off = set_autonomous_agents(&json!({"on": false}));
        assert_eq!(res_off["ok"], true);
        assert_eq!(res_off["autonomous_agents_chosen"], true);
    }
}
