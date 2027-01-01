//! OpenMausBot (github.com/milind-soni/OpenMausBot, Apache-2.0) is the engine behind Bots. It runs on fridae's Linux server, on
//! this machine only, and nobody sees it: a project's Bot is one of its bots, the user talks to it in fridae (`talk.rs`), and its
//! Chief of Staff is the one above them all.
//!
//! The server fetches it once, by itself, when it first starts (it is as large as fridae many times over, so the package does not
//! carry it): Node.js, checked against the sums below, and one version of the program. That version is fixed. Fridae speaks to it over the interface of its own app, which changes from
//! one week to the next, so a newer one comes with a fridae that was tried with it.
use crate::bots::shelf;
use crate::prelude::*;
use std::net::{Ipv4Addr, TcpListener};

pub mod desk;
pub mod follow;
pub mod routines;
pub mod talk;

pub const VERSION: &str = "0.1.225";
const NODE: &str = "24.24.0";
/// From nodejs.org/dist/v24.24.0/SHASUMS256.txt.
const NODE_SUMS: [(&str, &str); 2] = [
    ("linux-x64", "dde10a3a9dc4b3a942ecd0aef322dd9ed3ad869eebe7988cfba8101efd6ea937"),
    ("linux-arm64", "b6f6681e3560e4d61ffbcd6686e25640624276f4b6b28015647bbeee0fb9a5a8"),
];
const PACKAGE: &str = "openmausbot";
const ROOM: u64 = 1500 << 20;
const STARTS_WITHIN: Duration = secs(90);
/// It comes back by itself this often when it ended by itself. After that fridae waits a while before it tries again.
const COMES_BACK: u32 = 3;

// ------------------------------------------------------------------------------------------------------ what is here

/// Whether this fridae is the kind that has it: the Linux server.
pub fn has() -> bool { cfg!(not(test)) && crate::web_ui::ENABLED_ON_THIS_BUILD && system().is_some() }

fn dir() -> PathBuf { crate::live::app_data_dir(&paths::home_dir(), env::var_os("XDG_DATA_HOME"), "openmausbot") }
fn system() -> Option<&'static str> { match (env::consts::OS, env::consts::ARCH) { ("linux", "x86_64") => Some("linux-x64"), ("linux", "aarch64") => Some("linux-arm64"), _ => None } }
/// Node and npm's own program, in the folder Node came in.
fn node_in(base: &Path) -> (PathBuf, PathBuf) { let b = base.join("node").join(NODE).join(format!("node-v{NODE}-{}", system().unwrap_or_default())); (b.join("bin/node"), b.join("lib/node_modules/npm/bin/npm-cli.js")) }
fn cli_in(base: &Path) -> PathBuf { base.join("app").join(VERSION).join("node_modules").join(PACKAGE).join("cli.js") }
/// Where it is, once it is there whole.
fn found() -> Option<(PathBuf, PathBuf)> { Some((node_in(&dir()).0, cli_in(&dir()))).filter(|(node, cli)| node.is_file() && cli.is_file()) }

// ----------------------------------------------------------------------------------------------------- what goes on

#[derive(Default)]
struct Now { /// what it is at while it is not on, in words for the user
    doing: &'static str, error: String, pid: u32, port: u16 }
static NOW: Mutex<Now> = Mutex::new(Now { doing: "", error: String::new(), pid: 0, port: 0 });

/// Its port, while it runs.
pub(super) fn port() -> Option<u16> {
    #[cfg(test)]
    if let Some(p) = PORT_FOR_TEST.get() { return Some(p); }
    Some(lock(&NOW).port).filter(|p| *p != 0)
}
#[cfg(test)]
thread_local! { /// a stand-in for the engine, for what this thread does
    static PORT_FOR_TEST: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) }; }
pub fn on() -> bool { port().is_some() }
/// What is the matter with it, for somebody who wants to talk to a Bot now.
pub fn why_not() -> String {
    let n = lock(&NOW);
    if !n.doing.is_empty() { format!("{} This takes a minute the first time. Try again shortly.", n.doing) } else if n.error.is_empty() { "The Bots' engine is not running.".into() } else { n.error.clone() }
}
/// What the page shows. `has`: false on a computer that has no Bots of its own.
pub fn state() -> Value { let computers = desk::place(); let n = lock(&NOW); json!({"has": has(), "on": n.port != 0, "doing": n.doing, "error": n.error, "version": VERSION, "computers": computers}) }
pub(super) fn tell() { agents::BUS.put("openmausbot", state()); }
fn say(doing: &'static str, error: &str) { { let mut n = lock(&NOW); (n.doing, n.error) = (doing, error.into()); } tell(); }

// --------------------------------------------------------------------------------------------------------- set up

/// What a program of its own gets to know of fridae's surroundings: where things are, and none of the keys that fridae was
/// started with.
fn clean(cmd: &mut Command) {
    const KEEP: [&str; 20] = ["HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TZ", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "DBUS_SESSION_BUS_ADDRESS",
        "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS"];
    cmd.env_clear().envs(env::vars_os().filter(|(k, _)| k.to_str().is_some_and(|k| KEEP.contains(&k.to_ascii_uppercase().as_str()) || k.starts_with("LC_"))));
    // its bots run on the AIs the user has: their programs are found where fridae finds them
    let mut path: Vec<PathBuf> = opencode().into_iter().collect();
    path.extend(found().and_then(|(node, _)| node.parent().map(Path::to_path_buf)));
    path.extend(["claude", "codex", "opencode"].iter().filter_map(|n| paths::which(n)?.parent().map(Path::to_path_buf)));
    path.extend(env::var_os("PATH").iter().flat_map(env::split_paths));
    let mut seen = HashSet::new();
    path.retain(|p| seen.insert(p.clone()));
    if let Ok(p) = env::join_paths(path) { cmd.env("PATH", p); }
}

/// The folder with an `opencode` that is signed in as fridae's is: fridae keeps that sign-in in a place of its own, and the one the
/// engine would find knows nothing of it.
#[cfg(unix)]
fn opencode() -> Option<PathBuf> {
    let (real, at) = (paths::which("opencode")?, dir().join("bin"));
    let mut env = Command::new(&real);
    crate::opencode::profile_env(&mut env, &crate::opencode::store());
    fs::create_dir_all(&at).ok()?;
    let file = at.join("opencode");
    paths::write_atomic_file(&file, wrapper(&real, &env).as_bytes(), true).ok()?;
    paths::set_mode(&file, 0o700);
    Some(at)
}
#[cfg(not(unix))]
fn opencode() -> Option<PathBuf> { None }
/// Only where its data is goes into it: never a key, and not fridae's settings for it either, which allow no tools but fridae's.
#[cfg(unix)]
fn wrapper(real: &Path, env: &Command) -> String {
    let quoted = |t: &str| format!("'{}'", t.replace('\'', "'\\''"));
    let set = env.get_envs().filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?))).filter(|(k, _)| k.starts_with("XDG_")).map(|(k, v)| format!("export {k}={}\n", quoted(v))).collect::<String>();
    format!("#!/bin/sh\n{set}exec {} \"$@\"\n", quoted(&real.to_string_lossy()))
}

/// A program of ours to its end. Its last words, when it did not go well.
fn run(cmd: &mut Command, limit: Duration) -> Result {
    clean(cmd);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    paths::quiet(cmd);
    paths::own_group(cmd);
    let mut child = cmd.start().str_err()?;
    let (pid, said) = (child.id(), Arc::new(Mutex::new(VecDeque::new())));
    crate::procs::record("openmausbot", pid);
    let (err, to) = (child.stderr.take(), said.clone());
    let reader = thread::spawn(move || if let Some(e) = err { paths::drain_tail_into(e, 4000, &to); });
    let end = paths::wait_by(&mut child, Instant::now() + limit, agents::shutting);
    crate::procs::forget(pid);
    let _ = reader.join();
    match end {
        Some(s) if s.success() => Ok(()),
        Some(_) => Err(clamp_chars(paths::tail_text(&said).lines().rfind(|l| !l.trim().is_empty() && !l.contains("complete log")).unwrap_or("It ended without a word."), 200)),
        None => Err("It took too long.".into()),
    }
}

/// Node and the program, both only once they are whole.
fn fetch() -> Result {
    let system = system().ok_or("There is no version of it for this kind of computer.")?;
    fs::create_dir_all(dir()).context("Its folder could not be made")?;
    if room(&dir()).is_some_and(|free| free < ROOM) { bail!("There is too little room on this server for the Bots' engine, which takes about 1 GB."); }
    let (node, npm) = node_in(&dir());
    if !node.is_file() || !npm.is_file() {
        let sum = NODE_SUMS.iter().find(|(s, _)| *s == system).map(|(_, sum)| *sum).unwrap_or_default();
        let at = dir().join("node").join(NODE);
        shelf::unpacked(&json!({"cmd": node.strip_prefix(&at).str_err()?.shown(), "archive": format!("https://nodejs.org/dist/v{NODE}/node-v{NODE}-{system}.tar.gz"), "sha256": sum}), &at)?;
    }
    if !cli_in(&dir()).is_file() {
        let (part, cache) = (dir().join("app").join(format!("{VERSION}.part")), dir().join("npm-cache"));
        let _ = fs::remove_dir_all(&part);
        fs::create_dir_all(&part).context("Its folder could not be made")?;
        let mut cmd = Command::new(&node);
        // (none of its parts needs a script of its own to run while it is installed, so none may)
        cmd.arg(&npm).args(["install", "--ignore-scripts", "--no-audit", "--no-fund", "--loglevel=error", "--libc=glibc", "--registry=https://registry.npmjs.org/", "--cache"]).arg(&cache).arg("--prefix").arg(&part).arg(format!("{PACKAGE}@{VERSION}")).current_dir(&part);
        let done = run(&mut cmd, secs(900)).and_then(|()| {
            if !part.join("node_modules").join(PACKAGE).join("cli.js").is_file() { bail!("It did not arrive whole."); }
            let to = dir().join("app").join(VERSION);
            let _ = fs::remove_dir_all(&to);
            fs::rename(&part, to).context("It could not be put in its place")
        });
        for d in [part, cache] { let _ = fs::remove_dir_all(d); }
        done?;
    }
    // (those of earlier versions of fridae)
    for (kind, keep) in [("app", VERSION), ("node", NODE)] { for e in fs::read_dir(dir().join(kind)).into_iter().flatten().flatten().filter(|e| e.file_name() != keep) { let _ = fs::remove_dir_all(e.path()); } }
    Ok(())
}
#[cfg(unix)]
fn room(at: &Path) -> Option<u64> {
    let path = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut st) } == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}
#[cfg(not(unix))]
fn room(_: &Path) -> Option<u64> { None }

// ------------------------------------------------------------------------------------------------------------- run

/// A port for it, with the next one free too: that is where it takes webhooks.
fn free_port() -> Result<u16> {
    let free = |p: u16| TcpListener::bind((Ipv4Addr::LOCALHOST, p)).is_ok();
    (0..40).filter_map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok()).map(|a| a.port()).find(|p| *p < u16::MAX && free(*p) && free(p + 1)).ok_or_else(|| "There is no free port for the Bots' engine.".into())
}

fn launch(port: u16) -> Result<Child> {
    let (node, cli) = found().ok_or("The Bots' engine is not there.")?;
    let data = dir().join("data");
    fs::create_dir_all(&data).context("Its folder could not be made")?;
    #[cfg(unix)]
    paths::set_mode(&data, 0o700);
    let log = fs::File::create(dir().join("log.txt")).str_err()?;
    let mut cmd = Command::new(node);
    clean(&mut cmd);
    cmd.arg(cli).args(["serve", "--no-pair", "--port", &port.to_string(), "--label", "fridae", "--data-dir"]).arg(&data);
    cmd.env("OMB_WEBHOOK_PORT", (port + 1).to_string()).current_dir(paths::home_dir());
    cmd.stdin(Stdio::null()).stdout(log.try_clone().str_err()?).stderr(log);
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let child = cmd.start().context("The Bots' engine could not be started")?;
    crate::procs::record("openmausbot", child.id());
    Ok(child)
}
fn last_words() -> String {
    let text = fs::read(dir().join("log.txt")).map(|b| String::from_utf8_lossy(&b[b.len().saturating_sub(4000)..]).into_owned()).unwrap_or_default();
    text.lines().rfind(|l| !l.trim().is_empty()).map(|l| format!("It said: {}", clamp_chars(l.trim(), 200))).unwrap_or_default()
}

/// Once around: it starts, answers, and runs until it ends. How long it ran.
fn round() -> Result<Duration> {
    let port = free_port()?;
    let mut child = launch(port)?;
    let (pid, began) = (child.id(), Instant::now());
    loop {
        if talk::healthy(port) { break; }
        if let Ok(Some(_)) = child.try_wait() { end_it(pid); bail!("The Bots' engine did not start. {}", last_words()); }
        if agents::shutting() || began.elapsed() > STARTS_WITHIN { end_it(pid); let _ = child.wait(); bail!("The Bots' engine took too long to start. {}", last_words()); }
        sleep(millis(250));
    }
    { let mut n = lock(&NOW); *n = Now { pid, port, ..Default::default() }; }
    if agents::shutting() { end_it(pid); }
    talk::came_on(port);
    tell();
    let _ = child.wait();
    { let mut n = lock(&NOW); (n.pid, n.port) = (0, 0); }
    // (it is two programs: the one that goes on alone would hold its data, and no new one could start)
    end_it(pid);
    talk::went_off();
    Ok(began.elapsed())
}

fn end_it(pid: u32) {
    paths::signal_group(pid, "-TERM");
    let end = Instant::now() + secs(10);
    while Instant::now() < end && paths::signal_group(pid, "-0") { sleep(millis(100)); }
    paths::end_trees(&[pid]);
    crate::procs::forget(pid);
}

/// With the server, and for as long as it runs.
pub fn start_up() {
    if !has() { return; }
    thread::spawn(|| {
        let mut times = 0;
        while !agents::shutting() {
            if found().is_none() {
                say("The Bots' engine is being set up.", "");
                if let Err(e) = fetch() {
                    eprintln!("[openmausbot] {e}");
                    say("", &format!("The Bots' engine could not be set up: {e}"));
                    wait(secs(300));
                    continue;
                }
            }
            say("The Bots' engine is starting.", "");
            let end = round();
            if agents::shutting() { return; }
            times = if end.as_ref().is_ok_and(|ran| *ran > secs(600)) { 1 } else { times + 1 };
            let why = end.err().unwrap_or_else(|| format!("The Bots' engine ended by itself. {}", last_words()));
            eprintln!("[openmausbot] {why}");
            say("", &why);
            wait(secs(if times > COMES_BACK { 300 } else { times as u64 * 2 }));
        }
    });
}
fn wait(most: Duration) { let end = Instant::now() + most; while Instant::now() < end && !agents::shutting() { sleep(millis(250)); } }
pub fn shut_down() { let pid = mem::take(&mut lock(&NOW).pid); if pid != 0 { end_it(pid); } }

#[cfg(test)]
mod tests;
