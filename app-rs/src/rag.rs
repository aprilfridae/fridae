//! Knowledge index (RAG) service lifecycle, Light/Heavy mode management, setup steps, and query API.

use crate::paths::{self, Start};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{agents::BUS, procs, promo::EngineLine};

pub const MODES: [&str; 3] = ["off", "light", "heavy"];
pub const SETUP_STEPS: [&str; 4] = ["models", "ollama-install", "ollama-pull", "qdrant-install"];
const SHELVES: [&str; 5] = ["vault", "guides", "team", "game", "yours"];
pub const RESTART_EVERY: Duration = Duration::from_secs(30);
const LISTEN_WAIT: Duration = Duration::from_secs(60);
const QDRANT_WAIT: Duration = Duration::from_secs(30);
const CHECK_FRESH: Duration = Duration::from_secs(5);
const IDLE_SLEEP: Duration = Duration::from_secs(10 * 60);
const GIVE_UP_AFTER: u32 = 5;
const PROBE_EVERY: Duration = Duration::from_secs(30);
const TEST_QUERY_MAX: usize = 500;
pub const HEAVY_HERE: bool = cfg!(target_os = "macos");

pub fn mode_of(v: &Value) -> &'static str {
    v.as_str().and_then(|m| MODES.iter().find(|x| **x == m)).copied().unwrap_or("off")
}

pub fn dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("rag");
    #[allow(unreachable_code)]
    crate::opencode::own_store().parent().map(Path::to_path_buf).unwrap_or_default().join("rag")
}

fn token_file() -> PathBuf { dir().join("token") }
fn qdrant_exe() -> PathBuf { dir().join("bin").join(if cfg!(windows) { "qdrant.exe" } else { "qdrant" }) }
pub fn endpoint_file() -> PathBuf { dir().join("endpoint.json") }
fn forget_endpoint() { let _ = fs::remove_file(endpoint_file()); }

pub fn set_mode(mode: &str) -> Result<(), String> {
    if !MODES.contains(&mode) { return Err("Pick Off, Light or Heavy.".into()); }
    if mode == "heavy" && !HEAVY_HERE { return Err("Heavy is Mac only for now.".into()); }
    paths::update_config(|cfg| { cfg.insert("rag_mode".into(), json!(mode)); });
    Ok(())
}

fn new_token() -> Option<String> {
    #[cfg(unix)]
    {
        let mut bytes = [0u8; 32];
        fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).ok()?;
        Some(paths::hex(&bytes))
    }
    #[cfg(not(unix))]
    Some(paths::random_hex(4))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    paths::write_atomic_file(path, bytes, true)
        .map_err(|e| format!("Fridae could not write {}: {e}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
}

fn scrubbed(text: &str, token: &str) -> String {
    if token.is_empty() { text.to_string() } else { text.replace(token, "[key]") }
}

fn serve_command(mode: &str, data: &Path, token_file: &Path, qdrant_url: Option<&str>) -> Command {
    let (data, token_file) = (data.display().to_string(), token_file.display().to_string());
    let mut args = vec!["rag", "serve", "--mode", mode, "--data", &data, "--port", "0", "--token-file", &token_file, "--exit-with-stdin"];
    if let Some(url) = qdrant_url { args.extend(["--qdrant-url", url, "--qdrant-key-file", &token_file]); }
    let mut c = paths::cli(&args);
    c.env("HF_HUB_OFFLINE", "1");
    paths::low_priority(&mut c);
    c
}

fn qdrant_command(exe: &Path, storage: &Path, http: u16, grpc: u16, token: &str) -> Command {
    let mut c = Command::new(exe);
    c.env("QDRANT__SERVICE__HOST", "127.0.0.1")
        .env("QDRANT__SERVICE__HTTP_PORT", http.to_string())
        .env("QDRANT__SERVICE__GRPC_PORT", grpc.to_string())
        .env("QDRANT__SERVICE__API_KEY", token)
        .env("QDRANT__STORAGE__STORAGE_PATH", storage)
        .env("QDRANT__TELEMETRY_DISABLED", "true");
    if let Some(d) = storage.parent() { c.current_dir(d); }
    paths::quiet(&mut c);
    c
}

fn setup_command(step: &str, mode: &str, data: &Path) -> Command {
    let data = data.display().to_string();
    let mut c = paths::cli(&["rag", "setup", step, "--mode", mode, "--data", &data, "--json-progress"]);
    paths::own_group(&mut c);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

fn read_all<R: Read + Send + 'static>(r: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = r { let _ = r.read_to_string(&mut s); }
        s
    })
}

fn run_json(mut cmd: Command, limit: Duration) -> Result<Value, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::own_group(&mut cmd);
    let mut child = cmd.start().map_err(|e| format!("Could not run the tools: {e}"))?;
    let (out, err) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
    let until = Instant::now() + limit;
    let code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(50)),
            _ => { paths::end_trees(&[child.id()]); let _ = child.wait(); return Err("The tools took too long to answer.".into()); }
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    match serde_json::from_str::<Value>(out.trim()) {
        Ok(v) if v.is_object() && code == Some(0) => Ok(v),
        _ => Err(match crate::promo::error_tail(&err) {
            why if !why.is_empty() => why,
            _ => format!("The tools' answer could not be read (exit {}).", code.map_or_else(|| "without a code".into(), |c| c.to_string())),
        }),
    }
}

fn setup_complete(mode: &str, check: &Value) -> bool {
    match mode {
        "light" => check["models"] == true,
        "heavy" => check["models"] == true && check["ollama"] == "running" && check["ollama_model"] == true && check["qdrant_binary"] == true,
        _ => false,
    }
}

fn check_now(mode: &str) -> Result<Value, String> {
    let data = dir().display().to_string();
    run_json(paths::cli(&["rag", "check", "--mode", mode, "--data", &data, "--json"]), Duration::from_secs(20))
}

#[derive(Default)]
struct Check {
    asked: Option<Instant>,
    value: Value,
    busy: bool,
}

static CHECKS: LazyLock<Mutex<HashMap<String, Check>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn run_check(mode: &str) -> Value {
    let asked = Instant::now();
    let v = check_now(mode).unwrap_or_else(|e| json!({"error": e}));
    *lock(&CHECKS).entry(mode.to_string()).or_default() = Check { asked: Some(asked), value: v.clone(), busy: false };
    v
}

fn check_cached(mode: &str) -> Value {
    {
        let mut c = lock(&CHECKS);
        let e = c.entry(mode.to_string()).or_default();
        if e.asked.is_some_and(|t| t.elapsed() < CHECK_FRESH) { return e.value.clone(); }
        if e.busy { return if e.asked.is_some() { e.value.clone() } else { json!({"checking": true}) }; }
        e.busy = true;
        if e.asked.is_some() {
            let (stale, mode) = (e.value.clone(), mode.to_string());
            thread::spawn(move || run_check(&mode));
            return stale;
        }
    }
    run_check(mode)
}

fn check_fresh(mode: &str) -> Value {
    let wanted = Instant::now();
    loop {
        {
            let mut c = lock(&CHECKS);
            let e = c.entry(mode.to_string()).or_default();
            if !e.busy {
                if e.asked.is_some_and(|t| t >= wanted) { return e.value.clone(); }
                e.busy = true;
                break;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    run_check(mode)
}

fn forget_checks() {
    for e in lock(&CHECKS).values_mut() {
        e.asked = e.asked.and_then(|_| Instant::now().checked_sub(CHECK_FRESH));
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

struct Proc {
    child: Child,
    tail: Arc<Mutex<String>>,
    _stdin: Option<ChildStdin>,
    reaped: bool,
    code: Option<i32>,
}

struct Launch {
    serve: Command,
    qdrant: Option<(Command, u16)>,
    token: String,
}

struct Running {
    mode: String,
    rag: Proc,
    qdrant: Option<Proc>,
    url: String,
    token: String,
    ready: bool,
}

struct State {
    running: Option<Running>,
    starting: Option<String>,
    starting_pids: Vec<u32>,
    last_start: Option<Instant>,
    error: String,
    restart: Option<String>,
    failures: u32,
    probed: Option<Instant>,
    asleep: bool,
    last_used: Option<Instant>,
    stopping: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    running: None, starting: None, starting_pids: Vec::new(), last_start: None, error: String::new(),
    restart: None, failures: 0, probed: None, asleep: false, last_used: None, stopping: false,
});
static WATCH_WAKE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
static APPLY: Mutex<()> = Mutex::new(());
static LAUNCHED: AtomicBool = AtomicBool::new(false);

fn wake_watch() {
    let mut g = lock(&WATCH_WAKE.0);
    *g = g.wrapping_add(1);
    WATCH_WAKE.1.notify_all();
}

pub fn wake() {
    if paths::rag_mode() == "off" { return; }
    let should_wake = {
        let mut s = lock(&STATE);
        s.last_used = Some(Instant::now());
        std::mem::take(&mut s.asleep)
    };
    if should_wake {
        wake_watch();
        if LAUNCHED.load(Ordering::SeqCst) { thread::spawn(apply_chosen); }
    }
}

fn running_endpoint() -> Option<(String, String)> {
    lock(&STATE).running.as_ref().map(|r| (r.url.clone(), r.token.clone()))
}

pub fn may_restart(last_start: Option<Instant>, now: Instant) -> bool {
    last_start.is_none_or(|t| now.saturating_duration_since(t) >= RESTART_EVERY)
}

fn listening_line(line: &str) -> Option<u16> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    v["listening"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0)
}

fn keep_tail(r: impl Read + Send + 'static, tail: Arc<Mutex<String>>) {
    thread::spawn(move || {
        for line in BufReader::new(r).lines().map_while(Result::ok) {
            let mut t = lock(&*tail);
            t.push_str(&line);
            t.push('\n');
            if t.len() > 2000 {
                let cut = (t.len() - 2000..t.len()).find(|&i| t.is_char_boundary(i)).unwrap_or(t.len());
                t.drain(..cut);
            }
        }
    });
}

fn spawn(mut cmd: Command, owner: &str, listen: bool) -> Result<(Proc, Option<mpsc::Receiver<u16>>), String> {
    cmd.stdin(if listen { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::own_group(&mut cmd);
    let mut child = {
        let mut s = lock(&STATE);
        if s.stopping { return Err("Fridae is closing.".into()); }
        let child = cmd.start().map_err(|e| format!("Could not start the knowledge index: {e}"))?;
        s.starting_pids.push(child.id());
        child
    };
    procs::record(owner, child.id());
    let tail: Arc<Mutex<String>> = Arc::default();
    if let Some(err) = child.stderr.take() { keep_tail(err, tail.clone()); }
    let mut port = None;
    if let Some(out) = child.stdout.take() {
        if listen {
            let (tx, rx) = mpsc::channel::<u16>();
            port = Some(rx);
            thread::spawn(move || {
                let mut told = false;
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if !told && let Some(p) = listening_line(&line) { told = true; let _ = tx.send(p); }
                }
            });
        } else {
            keep_tail(out, tail.clone());
        }
    }
    let stdin = child.stdin.take();
    Ok((Proc { child, tail, _stdin: stdin, reaped: false, code: None }, port))
}

fn exited(p: &mut Proc) -> Option<Option<i32>> {
    if p.reaped { return Some(p.code); }
    #[cfg(unix)]
    {
        if !paths::leader_exited(p.child.id(), Duration::ZERO) { return None; }
        paths::end_group_soon(p.child.id());
    }
    #[cfg(not(unix))]
    if matches!(p.child.try_wait(), Ok(None)) { return None; }
    p.reaped = true;
    p.code = p.child.wait().ok().and_then(|s| s.code());
    Some(p.code)
}

fn end(mut p: Proc) {
    let pid = p.child.id();
    if !p.reaped { paths::end_trees(&[pid]); let _ = p.child.wait(); }
    procs::forget(pid);
    lock(&STATE).starting_pids.retain(|x| *x != pid);
}

fn gone_why(what: &str, p: &mut Proc, token: &str) -> Option<String> {
    let code = exited(p)?;
    let raw = lock(&*p.tail).clone();
    let said = crate::promo::error_tail(&scrubbed(&raw, token));
    let exit = code.map_or_else(|| "it was ended".into(), |c| format!("exit {c}"));
    Some(if said.is_empty() { format!("{what} stopped ({exit}).") } else { format!("{what} stopped ({exit}): {said}") })
}

fn wait_qdrant(port: u16, p: &mut Proc, token: &str) -> Result<(), String> {
    let (until, url) = (Instant::now() + QDRANT_WAIT, format!("http://127.0.0.1:{port}"));
    loop {
        if let Some(why) = gone_why("Qdrant", p, token) { return Err(why); }
        if call(&url, "", "GET", "/readyz", None, Duration::from_secs(2)).is_ok_and(|(s, _)| s == 200) { return Ok(()); }
        if Instant::now() >= until { return Err("Qdrant did not start in time.".into()); }
        thread::sleep(Duration::from_millis(250));
    }
}

fn start(mode: &str, l: Launch) -> Result<Running, String> {
    let token = l.token;
    let qdrant = match l.qdrant {
        Some((cmd, port)) => {
            let (mut q, _) = spawn(cmd, "rag-qdrant", false)?;
            if let Err(e) = wait_qdrant(port, &mut q, &token) { end(q); return Err(e); }
            Some(q)
        }
        None => None,
    };
    let fail = |q: Option<Proc>, e: String| -> Result<Running, String> {
        if let Some(q) = q { end(q); }
        Err(e)
    };
    let (mut rag, rx) = match spawn(l.serve, "rag", true) { Ok(x) => x, Err(e) => return fail(qdrant, e) };
    let rx = rx.expect("listening");
    let until = Instant::now() + LISTEN_WAIT;
    let port = loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(p) => break p,
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < until => {
                if let Some(why) = gone_why("The knowledge index", &mut rag, &token) { end(rag); return fail(qdrant, why); }
            }
            _ => {
                let why = gone_why("The knowledge index", &mut rag, &token).unwrap_or_else(|| "The knowledge index did not start in time.".into());
                end(rag);
                return fail(qdrant, why);
            }
        }
    };
    lock(&STATE).starting_pids.retain(|p| *p != rag.child.id() && Some(*p) != qdrant.as_ref().map(|q| q.child.id()));
    Ok(Running { mode: mode.to_string(), rag, qdrant, url: format!("http://127.0.0.1:{port}"), token, ready: false })
}

fn stop_running(r: Running) {
    forget_endpoint();
    end(r.rag);
    if let Some(q) = r.qdrant { end(q); }
}

fn stop_service() {
    let taken = lock(&STATE).running.take();
    if let Some(r) = taken { stop_running(r); }
}

fn turned_ready(url: &str) {
    let mut s = lock(&STATE);
    let Some(r) = s.running.as_mut().filter(|r| r.url == url && !r.ready) else { return };
    let body = json!({"url": r.url, "token": r.token}).to_string();
    match write_private(&endpoint_file(), body.as_bytes()) {
        Ok(()) => { r.ready = true; s.failures = 0; }
        Err(e) => s.error = e,
    }
}

fn two_free_ports() -> Result<(u16, u16), String> {
    let why = |e: std::io::Error| format!("Fridae could not find a free port: {e}");
    let a = std::net::TcpListener::bind("127.0.0.1:0").map_err(why)?;
    let b = std::net::TcpListener::bind("127.0.0.1:0").map_err(why)?;
    Ok((a.local_addr().map_err(why)?.port(), b.local_addr().map_err(why)?.port()))
}

fn launch_for(mode: &str) -> Result<Option<Launch>, String> {
    if mode == "heavy" && !HEAVY_HERE { return Err("Heavy is Mac only for now.".into()); }
    let check = check_fresh(mode);
    if let Some(e) = check["error"].as_str() { return Err(e.to_string()); }
    if !setup_complete(mode, &check) { return Ok(None); }
    let token = new_token().ok_or("Fridae could not make a key for the knowledge index (the system's random source could not be read), so it did not start it.")?;
    let file = token_file();
    write_private(&file, token.as_bytes())?;
    let qdrant = if mode == "heavy" {
        let exe = qdrant_exe();
        if !exe.is_file() { return Ok(None); }
        let (http, grpc) = two_free_ports()?;
        let storage = dir().join("qdrant-storage");
        let _ = fs::create_dir_all(&storage);
        Some((qdrant_command(&exe, &storage, http, grpc, &token), http))
    } else {
        None
    };
    let url = qdrant.as_ref().map(|(_, http)| format!("http://127.0.0.1:{http}"));
    Ok(Some(Launch { serve: serve_command(mode, &dir(), &file, url.as_deref()), qdrant, token }))
}

fn record_failure(s: &mut State, why: String, restart_mode: Option<String>) {
    s.failures += 1;
    if s.failures >= GIVE_UP_AFTER {
        s.error = format!("{why} Fridae stopped trying after {GIVE_UP_AFTER} tries in a row: choose the mode again, press Build or run a setup step to try again.");
    } else {
        s.error = why;
        if let Some(m) = restart_mode { s.restart = Some(m); }
    }
}

#[cfg(test)]
fn apply_with(mode: &str, retry: bool, launch: impl FnOnce(&str) -> Result<Option<Launch>, String>) -> bool {
    let _one = lock(&APPLY);
    apply_locked(mode, retry, launch)
}

fn apply_locked(mode: &str, retry: bool, launch: impl FnOnce(&str) -> Result<Option<Launch>, String>) -> bool {
    forget_endpoint();
    stop_service();
    {
        let mut s = lock(&STATE);
        s.restart = None;
        s.asleep = false;
        s.last_used = Some(Instant::now());
        if !retry { s.error.clear(); }
        if s.stopping || !MODES[1..].contains(&mode) { return false; }
        s.starting = Some(mode.to_string());
        s.last_start = Some(Instant::now());
        s.probed = s.last_start;
    }
    let started = launch(mode).and_then(|l| l.map(|l| start(mode, l)).transpose());
    let mut s = lock(&STATE);
    s.starting = None;
    match started {
        Ok(Some(r)) if s.stopping => { drop(s); stop_running(r); false }
        Ok(Some(r)) => {
            s.running = Some(r);
            s.asleep = false;
            s.last_used = Some(Instant::now());
            s.error.clear();
            drop(s);
            wake_watch();
            true
        }
        Ok(None) => false,
        Err(e) => { record_failure(&mut s, e, retry.then(|| mode.to_string())); false }
    }
}

fn alive_for(mode: &str) -> bool {
    let mut s = lock(&STATE);
    s.running.as_mut().is_some_and(|r| r.mode == mode && exited(&mut r.rag).is_none() && r.qdrant.as_mut().is_none_or(|q| exited(q).is_none()))
}

fn apply_chosen_with(retry_of: Option<&str>, force: bool, launch: impl FnOnce(&str) -> Result<Option<Launch>, String>) -> bool {
    let _one = lock(&APPLY);
    let chosen = paths::rag_mode();
    if retry_of.is_some_and(|m| m != chosen) {
        lock(&STATE).restart = None;
        return false;
    }
    if !force && chosen != "off" && alive_for(&chosen) { return true; }
    apply_locked(&chosen, retry_of.is_some(), launch)
}

pub fn apply_mode(_mode: &str) {
    apply_chosen_with(None, false, launch_for);
    forget_checks();
}

fn apply_chosen() { apply_mode(&paths::rag_mode()); }

fn user_acted() {
    {
        let mut s = lock(&STATE);
        s.failures = 0;
        s.asleep = false;
        s.last_used = Some(Instant::now());
    }
    wake_watch();
}

pub fn mode_changed() {
    if LAUNCHED.load(Ordering::SeqCst) {
        user_acted();
        thread::spawn(apply_chosen);
    }
}

fn serving(mode: &str) -> bool {
    let s = lock(&STATE);
    s.running.as_ref().is_some_and(|r| r.mode == mode) || s.starting.as_deref() == Some(mode)
}

pub fn start_on_launch() {
    forget_endpoint();
    LAUNCHED.store(true, Ordering::SeqCst);
    thread::spawn(|| {
        apply_chosen();
        while !crate::agents::shutting() {
            let wake_gen = *lock(&WATCH_WAKE.0);
            let sleep_for = {
                let s = lock(&STATE);
                if s.stopping { break; }
                let chosen = paths::rag_mode();
                if (chosen == "off" || s.asleep) && s.running.is_none() && s.restart.is_none() { None }
                else if s.running.is_some() || s.restart.is_some() { Some(Duration::from_secs(2)) }
                else { Some(PROBE_EVERY) }
            };
            let g = lock(&WATCH_WAKE.0);
            if *g == wake_gen && !crate::agents::shutting() && !lock(&STATE).stopping {
                match sleep_for {
                    Some(d) => drop(WATCH_WAKE.1.wait_timeout(g, d)),
                    None => drop(WATCH_WAKE.1.wait(g)),
                }
            } else {
                drop(g);
            }
            if crate::agents::shutting() || lock(&STATE).stopping { break; }
            tick(Instant::now());
        }
    });
}

fn idle_since(s: &State, now: Instant) -> Option<Instant> {
    let at = s.last_used?;
    (!s.stopping && s.running.is_some() && !s.asleep
        && now.saturating_duration_since(at) >= IDLE_SLEEP
        && !crate::agents::agents().iter().any(|a| a.busy()))
        .then_some(at)
}

fn tick(now: Instant) {
    let maybe_idle = { idle_since(&lock(&STATE), now).is_some() };
    if maybe_idle {
        let _one = lock(&APPLY);
        let due_at = { idle_since(&lock(&STATE), now) };
        if let Some(at) = due_at {
            stop_service();
            let woke_meanwhile = {
                let mut s = lock(&STATE);
                if s.last_used == Some(at) && !s.stopping { s.asleep = true; false }
                else { s.asleep = false; !s.stopping && paths::rag_mode() != "off" }
            };
            if woke_meanwhile {
                let chosen = paths::rag_mode();
                apply_locked(&chosen, false, launch_for);
            }
            return;
        }
    }
    let died = {
        let mut s = lock(&STATE);
        if s.stopping { return; }
        let why = s.running.as_mut().and_then(|r| {
            let token = r.token.clone();
            gone_why("The knowledge index", &mut r.rag, &token).or_else(|| r.qdrant.as_mut().and_then(|q| gone_why("Qdrant", q, &token)))
        });
        why.map(|w| (w, s.running.take()))
    };
    if let Some((why, Some(r))) = died {
        let mode = r.mode.clone();
        stop_running(r);
        record_failure(&mut lock(&STATE), why, Some(mode));
    }
    let again = {
        let s = lock(&STATE);
        s.restart.clone().filter(|_| may_restart(s.last_start, now))
    };
    if let Some(mode) = again { apply_chosen_with(Some(&mode), false, launch_for); }
    probe(now);
    let unready = { lock(&STATE).running.as_ref().filter(|r| !r.ready).map(|r| (r.url.clone(), r.token.clone())) };
    if let Some((url, token)) = unready { let _ = service_status(&url, &token); }
}

fn probe(now: Instant) {
    let chosen = paths::rag_mode();
    if chosen == "off" || serving(&chosen) { return; }
    {
        let mut s = lock(&STATE);
        if s.stopping || s.asleep || s.restart.is_some() || s.failures >= GIVE_UP_AFTER || s.probed.is_some_and(|t| now.saturating_duration_since(t) < PROBE_EVERY) {
            return;
        }
        s.probed = Some(now);
    }
    if setup_complete(&chosen, &check_cached(&chosen)) { apply_mode(&chosen); }
}

fn agent_for(limit: Duration) -> ureq::Agent {
    static AGENTS: LazyLock<Mutex<HashMap<u64, ureq::Agent>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let ms = limit.as_millis().min(u64::MAX as u128) as u64;
    lock(&AGENTS)
        .entry(ms)
        .or_insert_with(|| ureq::Agent::config_builder().timeout_global(Some(limit)).http_status_as_error(false).proxy(None).build().into())
        .clone()
}

fn call(url: &str, token: &str, method: &str, path: &str, body: Option<&Value>, limit: Duration) -> Result<(u16, Value), String> {
    let (agent, address, bearer) = (agent_for(limit), format!("{url}{path}"), format!("Bearer {token}"));
    macro_rules! with_auth {
        ($r:expr) => {{ let mut r = $r; if !token.is_empty() { r = r.header("Authorization", bearer.as_str()); } r }};
    }
    let resp = if method == "POST" {
        with_auth!(agent.post(&address)).send_json(body.cloned().unwrap_or_else(|| json!({})))
    } else {
        with_auth!(agent.get(&address)).call()
    };
    let mut resp = resp.map_err(|e| scrubbed(&e.to_string(), token))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

#[cfg_attr(test, allow(dead_code))]
pub fn suggest(q: &str, kind: &str, k: usize, limit: Duration) -> Option<(String, Vec<(String, f64)>)> {
    let (ep, asleep) = {
        let mut s = lock(&STATE);
        s.last_used = Some(Instant::now());
        (s.running.as_ref().filter(|r| r.ready).map(|r| (r.url.clone(), r.token.clone())), s.asleep)
    };
    if asleep { wake(); return None; }
    let (url, token) = ep?;
    match call(&url, &token, "POST", "/suggest", Some(&json!({"q": q, "kind": kind, "k": k})), limit) {
        Ok((200, v)) => {
            let hits = v["hits"].as_array()?.iter().filter_map(|h| Some((h["id"].as_str()?.to_string(), h["score"].as_f64()?))).collect();
            Some((v["model"].as_str().unwrap_or("").to_string(), hits))
        }
        _ => None,
    }
}

fn service_status(url: &str, token: &str) -> Value {
    match call(url, token, "GET", "/status", None, Duration::from_secs(2)) {
        Ok((200, v)) if v.is_object() => { if v["ready"] == true { turned_ready(url); } v }
        _ => Value::Null,
    }
}

pub fn status(asked: Option<&str>) -> Value {
    let mode = paths::rag_mode();
    let check_mode = asked.filter(|m| MODES[1..].contains(m)).unwrap_or(mode.as_str());
    let check = if check_mode == "off" { Value::Null } else { check_cached(check_mode) };
    let service = running_endpoint().map_or(Value::Null, |(url, token)| service_status(&url, &token));
    let process = {
        let s = lock(&STATE);
        json!({"running": s.running.is_some(), "mode": s.running.as_ref().map(|r| r.mode.clone()), "starting": s.starting,
               "ready": s.running.as_ref().is_some_and(|r| r.ready), "sleeping": s.asleep, "error": s.error,
               "restarting": s.restart.is_some(), "gave_up": s.failures >= GIVE_UP_AFTER})
    };
    json!({"mode": mode, "check": check, "service": service, "setup": setup_state(), "windows": cfg!(windows), "heavy_supported": HEAVY_HERE, "process": process})
}

pub fn choose(body: &Value) -> Value {
    if let Err(e) = set_mode(body["mode"].as_str().unwrap_or("")) { return json!({"ok": false, "error": e}); }
    user_acted();
    thread::spawn(apply_chosen);
    json!({"ok": true, "mode": paths::rag_mode()})
}

pub fn test_query(body: &Value) -> Value {
    let q: String = body["q"].as_str().unwrap_or("").trim().chars().take(TEST_QUERY_MAX).collect();
    if q.is_empty() { return json!({"ok": false, "error": "Type something to look for."}); }
    let Some((url, token)) = running_endpoint() else { return json!({"ok": false, "error": "The knowledge index is not running."}) };
    match call(&url, &token, "POST", "/query", Some(&json!({"q": q, "shelves": SHELVES, "k": 3, "project": ""})), Duration::from_secs(15)) {
        Ok((200, v)) => {
            let hits: Vec<Value> = v["hits"].as_array().into_iter().flatten().take(3).map(|h| json!({"title": h["title"], "heading": h["heading"], "shelf": h["shelf"]})).collect();
            let titles: Vec<String> = hits.iter().map(|h| h["title"].as_str().unwrap_or("").to_string()).collect();
            json!({"ok": true, "titles": titles, "hits": hits})
        }
        Ok((503, _)) => json!({"ok": false, "error": "The index is still being built."}),
        Ok((code, v)) => json!({"ok": false, "error": v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("The knowledge index answered {code}."))}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

pub fn rebuild() -> Value {
    let mode = paths::rag_mode();
    if mode == "off" { return json!({"ok": false, "error": "The knowledge index is off."}); }
    user_acted();
    let (running, starting) = {
        let s = lock(&STATE);
        (s.running.as_ref().filter(|r| r.mode == mode).map(|r| (r.url.clone(), r.token.clone())), s.starting.as_deref() == Some(mode.as_str()))
    };
    if starting { return json!({"ok": true, "started": true}); }
    let Some((url, token)) = running else { thread::spawn(apply_chosen); return json!({"ok": true, "started": true}); };
    match call(&url, &token, "POST", "/rebuild", None, Duration::from_secs(10)) {
        Ok((200, v)) => {
            if v["started"] == true { withdraw_readiness_for_rebuild(&url); }
            json!({"ok": true, "started": v["started"] == true})
        }
        Ok((code, _)) => json!({"ok": false, "error": format!("The knowledge index answered {code}.")}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

/// A rebuild turns the service's own readiness off; stop advertising this run's endpoint until `turned_ready`
/// writes it again (and let `tick` poll `service_status` while it is not ready).
fn withdraw_readiness_for_rebuild(url: &str) {
    let current = {
        let mut s = lock(&STATE);
        match s.running.as_mut() {
            Some(r) if r.url == url => { r.ready = false; true }
            _ => false,
        }
    };
    if current {
        forget_endpoint();
        wake_watch();
    }
}

struct Setup {
    running: bool,
    step: String,
    detail: String,
    fraction: f64,
    error: String,
    child: Option<Child>,
    stopping: bool,
}

static SETUP: Mutex<Setup> = Mutex::new(Setup { running: false, step: String::new(), detail: String::new(), fraction: 0.0, error: String::new(), child: None, stopping: false });

fn setup_state() -> Value {
    let s = lock(&SETUP);
    json!({"running": s.running, "step": s.step, "detail": s.detail, "fraction": s.fraction, "error": s.error})
}

pub fn setup_line(line: &str) -> Option<(EngineLine, String)> {
    let parsed = crate::promo::engine_line(line)?;
    let error = match &parsed {
        EngineLine::Done(..) => serde_json::from_str::<Value>(line.trim()).ok().and_then(|v| v["error"].as_str().map(str::to_string)).unwrap_or_default(),
        EngineLine::Progress(..) => String::new(),
    };
    Some((parsed, error))
}

#[derive(Debug, PartialEq)]
enum SetupEnd {
    Ready,
    Stopped,
    Failed(String),
}

fn setup_end(stopping: bool, done: Option<(bool, Vec<String>, String)>, code: Option<i32>, stderr: &str) -> SetupEnd {
    match done {
        Some((true, _, _)) if code == Some(0) => SetupEnd::Ready,
        _ if stopping => SetupEnd::Stopped,
        Some((_, _, error)) if !error.trim().is_empty() => SetupEnd::Failed(error.trim().to_string()),
        Some((_, missing, _)) if !missing.is_empty() => SetupEnd::Failed(format!("The step finished, but these parts are still missing: {}.", missing.join(", "))),
        _ => match crate::promo::error_tail(stderr) {
            why if !why.is_empty() => SetupEnd::Failed(why),
            _ => SetupEnd::Failed(format!("The step stopped (exit {}).", code.map_or_else(|| "without a code".into(), |c| c.to_string()))),
        },
    }
}

fn run_setup(mut cmd: Command, step: String, ready: fn()) {
    let mut child = match cmd.start() {
        Ok(c) => c,
        Err(e) => return finish_setup(&step, SetupEnd::Failed(format!("Could not run the tools: {e}")), ready),
    };
    let pid = child.id();
    procs::record("rag-setup", pid);
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    {
        let mut s = lock(&SETUP);
        if s.stopping { crate::promo::kill_tree(&mut child); }
        s.child = Some(child);
    }
    let errs = read_all(stderr);
    let (mut detail, mut shown, mut done) = (String::new(), -1.0, None);
    for line in stdout.map(BufReader::new).into_iter().flat_map(|r| r.lines()).map_while(Result::ok) {
        match setup_line(&line) {
            Some((EngineLine::Progress(d, f), _)) => {
                { let mut s = lock(&SETUP); s.detail = d.clone(); s.fraction = f; }
                if d != detail || f >= 1.0 || f - shown >= 0.01 {
                    BUS.put("rag_setup", json!({"step": step, "detail": d, "fraction": f}));
                    shown = f;
                }
                detail = d;
            }
            Some((EngineLine::Done(r, missing), error)) => { done = Some((r, missing, error)); break; }
            None => {}
        }
    }
    let err_text = errs.join().unwrap_or_default();
    let child = lock(&SETUP).child.take();
    let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
    procs::forget(pid);
    let stopping = lock(&SETUP).stopping;
    finish_setup(&step, setup_end(stopping, done, code, &err_text), ready);
}

fn finish_setup(step: &str, end: SetupEnd, ready: fn()) {
    {
        let mut s = lock(&SETUP);
        s.running = false;
        s.child = None;
        s.error = match &end { SetupEnd::Failed(e) => e.clone(), _ => String::new() };
        if end == SetupEnd::Ready { s.fraction = 1.0; }
    }
    forget_checks();
    match end {
        SetupEnd::Ready => { BUS.put("rag_setup", json!({"done": true, "step": step})); ready(); }
        SetupEnd::Stopped => BUS.put("rag_setup", json!({"stopped": true, "step": step})),
        SetupEnd::Failed(error) => BUS.put("rag_setup", json!({"failed": true, "step": step, "error": error})),
    }
}

fn after_setup() {
    let mode = paths::rag_mode();
    if mode != "off" && !serving(&mode) { thread::spawn(apply_chosen); }
}

fn begin_setup(step: &str) -> bool {
    let mut s = lock(&SETUP);
    let start = !s.running && !s.stopping;
    if start {
        *s = Setup { running: true, step: step.to_string(), detail: String::new(), fraction: 0.0, error: String::new(), child: None, stopping: false };
    }
    start
}

pub fn setup(body: &Value) -> Value {
    let step = body["step"].as_str().unwrap_or("");
    if !SETUP_STEPS.contains(&step) { return json!({"ok": false, "error": "Unknown step."}); }
    let chosen = paths::rag_mode();
    let mode = match step {
        "models" => body["mode"].as_str().filter(|m| MODES[1..].contains(m)).unwrap_or(chosen.as_str()).to_string(),
        _ => "heavy".to_string(),
    };
    if mode == "off" { return json!({"ok": false, "error": "Pick Light or Heavy first."}); }
    if mode == "heavy" && !HEAVY_HERE { return json!({"ok": false, "error": "Heavy is Mac only for now."}); }
    user_acted();
    if begin_setup(step) {
        let (cmd, step) = (setup_command(step, &mode, &dir()), step.to_string());
        thread::spawn(move || run_setup(cmd, step, after_setup));
    }
    json!({"ok": true, "setup": setup_state()})
}

pub fn shut_down() {
    forget_endpoint();
    {
        let mut s = lock(&SETUP);
        s.stopping = true;
        if let Some(c) = s.child.as_mut() { crate::promo::kill_tree(c); }
    }
    let starting = {
        let mut s = lock(&STATE);
        s.stopping = true;
        s.asleep = false;
        s.restart = None;
        std::mem::take(&mut s.starting_pids)
    };
    wake_watch();
    stop_service();
    if !starting.is_empty() { paths::end_trees(&starting); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn mode_is_guarded_and_validated() {
        assert!(crate::paths::GUARDED.contains(&"rag_mode"));
        assert_eq!(MODES, ["off", "light", "heavy"]);
        assert!(set_mode("bogus").is_err(), "an unknown mode is refused before anything is written");
        assert_eq!(mode_of(&json!("bogus")), "off");
        assert_eq!(mode_of(&json!(null)), "off");
        assert_eq!(mode_of(&json!("heavy")), "heavy");
    }

    #[test]
    fn rag_folder_is_protected() {
        assert!(crate::paths::app_protected().contains(&(dir(), true)));
        assert!(!dir().starts_with(&crate::paths::PATHS.work), "machine-local caches stay out of the work folder");
        assert_eq!(dir().parent(), crate::accounts::base().parent(), "beside the second accounts' folder");
    }

    #[test]
    fn env_names_the_endpoint_file_never_the_address_or_key() {
        let guarded = crate::paths::guarded_settings();
        let print = crate::agents::guarded_print(&guarded);
        for no_studio in [true, false] {
            let env = crate::agents::test_servers(no_studio)["rbxkit"]["env"].clone();
            assert_eq!(env["FRIDAE_RAG_FILE"].as_str(), Some(endpoint_file().display().to_string().as_str()));
            assert!(env.get("FRIDAE_RAG_URL").is_none() && env.get("FRIDAE_RAG_TOKEN").is_none(), "{env}");
        }
        assert_eq!(endpoint_file(), dir().join("endpoint.json"));
        assert!(!print.is_empty() && crate::agents::guarded_print(&crate::paths::guarded_settings()) == print, "keyed on the guarded settings (the mode), never the key");
    }

    #[test]
    fn restart_backoff_30s() {
        let t0 = Instant::now();
        assert!(!may_restart(Some(t0), t0 + Duration::from_secs(29)));
        assert!(may_restart(Some(t0), t0 + Duration::from_secs(30)));
        assert!(may_restart(None, t0), "never started: at once");
    }

    #[test]
    fn setup_lines_parse() {
        use crate::promo::{EngineLine, engine_line};
        for line in [r#"{"step": "models", "fraction": 0.42}"#, r#"{"step": "pull", "fraction": 3}"#, r#"{"ready": true, "missing": []}"#, r#"{"ready": false, "missing": ["qdrant"], "error": "no disk"}"#, "Downloading", "[1]"] {
            assert_eq!(setup_line(line).map(|s| s.0), engine_line(line), "{line}");
        }
        assert_eq!(setup_line(r#"{"ready": false, "missing": ["qdrant"], "error": "no disk"}"#), Some((EngineLine::Done(false, vec!["qdrant".into()]), "no disk".into())));
    }

    #[test]
    fn setup_is_complete_per_mode() {
        let all = json!({"models": true, "ollama": "running", "ollama_model": true, "qdrant_binary": true});
        assert!(setup_complete("light", &json!({"models": true, "ollama": "missing"})));
        assert!(!setup_complete("light", &json!({"models": false})));
        assert!(setup_complete("heavy", &all));
        for (k, v) in [("models", json!(false)), ("ollama", json!("stopped")), ("ollama_model", json!(false)), ("qdrant_binary", json!(false))] {
            let mut c = all.clone();
            c[k] = v;
            assert!(!setup_complete("heavy", &c), "{k}");
        }
        assert!(!setup_complete("off", &all));
        assert!(!setup_complete("heavy", &json!({"error": "could not run"})));
    }

    #[test]
    fn the_token_goes_by_file_never_on_a_command_line() {
        let args = |c: &Command| c.get_args().map(|a| a.to_string_lossy().to_string()).collect::<Vec<_>>();
        let light = serve_command("light", Path::new("/w/rag"), Path::new("/w/rag/token"), None);
        let a = args(&light);
        let tail: Vec<&str> = a.iter().map(String::as_str).skip_while(|x| *x != "rag").collect();
        assert_eq!(tail, ["rag", "serve", "--mode", "light", "--data", "/w/rag", "--port", "0", "--token-file", "/w/rag/token", "--exit-with-stdin"]);
        assert!(light.get_envs().any(|(k, v)| k == "HF_HUB_OFFLINE" && v.is_some_and(|v| v == "1")));
        let heavy = serve_command("heavy", Path::new("/w/rag"), Path::new("/w/rag/token"), Some("http://127.0.0.1:7001"));
        let a = args(&heavy);
        assert!(a.windows(2).any(|w| w == ["--qdrant-url", "http://127.0.0.1:7001"]) && a.windows(2).any(|w| w == ["--qdrant-key-file", "/w/rag/token"]), "{a:?}");
        // Qdrant: its key in its environment (as Qdrant reads it), never in its arguments; never the default port
        let q = qdrant_command(Path::new("/w/rag/bin/qdrant"), Path::new("/w/rag/qdrant-storage"), 7001, 7002, "s3cret");
        assert!(args(&q).is_empty());
        let env: HashMap<String, String> = q.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().to_string(), v?.to_string_lossy().to_string()))).collect();
        assert_eq!(env["QDRANT__SERVICE__HOST"], "127.0.0.1");
        assert_eq!((env["QDRANT__SERVICE__HTTP_PORT"].as_str(), env["QDRANT__SERVICE__GRPC_PORT"].as_str()), ("7001", "7002"));
        assert_eq!(env["QDRANT__SERVICE__API_KEY"], "s3cret");
        assert_eq!(env["QDRANT__STORAGE__STORAGE_PATH"], "/w/rag/qdrant-storage");
        assert_eq!(env["QDRANT__TELEMETRY_DISABLED"], "true");
        let setup = setup_command("ollama-pull", "heavy", Path::new("/w/rag"));
        let a = args(&setup);
        let tail: Vec<&str> = a.iter().map(String::as_str).skip_while(|x| *x != "rag").collect();
        assert_eq!(tail, ["rag", "setup", "ollama-pull", "--mode", "heavy", "--data", "/w/rag", "--json-progress"]);
    }

    #[test]
    fn the_token_file_is_the_users_alone() {
        let t = new_token().unwrap();
        assert_eq!(t.len(), 64);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t, new_token().unwrap());
        let d = crate::paths::test_dir("rag-token");
        let _ = fs::remove_dir_all(&d);
        let file = d.join("token");
        write_private(&file, t.as_bytes()).unwrap();
        write_private(&file, b"second").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "second");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no temporary file is left");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn what_a_process_printed_never_shows_the_token() {
        assert_eq!(scrubbed("bad key abc123 for abc123", "abc123"), "bad key [key] for [key]");
        assert_eq!(scrubbed("plain", ""), "plain");
        assert_eq!(listening_line(r#"{"listening": 52345}"#), Some(52345));
        assert_eq!(listening_line(r#"{"listening": 0}"#), None);
        assert_eq!(listening_line("Loading models"), None);
    }

    /// Each request a stub was sent: (path, Authorization header).
    type Seen = Arc<Mutex<Vec<(String, String)>>>;

    /// A stub HTTP server: answers every request with `body`, and notes each one's path and Authorization header.
    fn stub(body: Value) -> (String, Seen) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
        let seen: Seen = Arc::default();
        let noted = seen.clone();
        thread::spawn(move || {
            while let Ok(req) = server.recv() {
                let auth = req.headers().iter().find(|h| h.field.equiv("Authorization")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
                lock(&noted).push((req.url().to_string(), auth));
                let _ = req.respond(tiny_http::Response::from_string(body.to_string()));
            }
        });
        (url, seen)
    }

    #[test]
    fn requests_carry_the_bearer_token() {
        let (url, seen) = stub(json!({"ready": true, "hits": [{"title": "DataStores"}]}));
        let (code, v) = call(&url, "t0k", "GET", "/status", None, Duration::from_secs(3)).unwrap();
        assert_eq!((code, v["ready"].as_bool()), (200, Some(true)));
        let (code, v) = call(&url, "t0k", "POST", "/query", Some(&json!({"q": "save"})), Duration::from_secs(3)).unwrap();
        assert_eq!((code, v["hits"][0]["title"].as_str()), (200, Some("DataStores")));
        assert_eq!(*lock(&seen), [("/status".to_string(), "Bearer t0k".to_string()), ("/query".to_string(), "Bearer t0k".to_string())]);
        // a service that does not answer is an error, not a hang
        let closed = format!("http://127.0.0.1:{}", two_free_ports().unwrap().0);
        assert!(call(&closed, "t0k", "GET", "/status", None, Duration::from_secs(3)).is_err());
    }

    /// Taken by the tests that start processes through `spawn`: each notes its children in the one `STATE`
    /// (`starting_pids`), so one running beside another would see the other's (CI, 2026-12-02).
    static SPAWNS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_service_is_given_a_pipe_it_ends_with() {
        let _one = SPAWNS.lock().unwrap_or_else(|e| e.into_inner());
        // the service ends when its stdin closes, which the OS does when the app ends however it ends: so the app
        // keeps the write end for as long as the service runs, and only the service (the listener) gets one
        let quick = || {
            let mut c = Command::new(if cfg!(windows) { "cmd" } else { "sh" });
            c.args(if cfg!(windows) { ["/C", "exit"] } else { ["-c", "exit"] });
            c
        };
        let (served, _) = spawn(quick(), "rag-pipe-test", true).unwrap();
        assert!(served._stdin.is_some(), "the service's stdin is a pipe the app holds");
        end(served);
        let (other, _) = spawn(quick(), "rag-pipe-test", false).unwrap();
        assert!(other._stdin.is_none(), "Qdrant and setup steps get no pipe");
        end(other);
    }

    #[cfg(unix)]
    #[test]
    fn a_rebuild_stops_advertising_readiness_until_the_service_is_ready_again() {
        let _one = SPAWNS.lock().unwrap_or_else(|e| e.into_inner());
        lock(&STATE).failures = 0;
        let mut c = Command::new("sh");
        c.args(["-c", "exec sleep 30"]);
        let (p, _) = spawn(c, "rag-rebuild-test", false).unwrap();
        let url = "http://127.0.0.1:9".to_string();
        {
            let mut s = lock(&STATE);
            s.running = Some(Running { mode: "light".into(), rag: p, qdrant: None, url: url.clone(), token: "t".into(), ready: true });
        }
        write_private(&endpoint_file(), json!({"url": url, "token": "t"}).to_string().as_bytes()).unwrap();
        assert!(endpoint_on_disk().is_some());

        withdraw_readiness_for_rebuild(&url);
        assert!(!lock(&STATE).running.as_ref().unwrap().ready, "the index reports it is building, not ready");
        assert!(endpoint_on_disk().is_none(), "the tools get no address while it rebuilds");

        // When the service says it is ready again, the endpoint is written once more.
        turned_ready(&url);
        assert!(lock(&STATE).running.as_ref().unwrap().ready);
        assert!(endpoint_on_disk().is_some(), "ready again: the tools get the endpoint back");
        // a stale address does not disturb the current run
        withdraw_readiness_for_rebuild("http://127.0.0.1:10");
        assert!(lock(&STATE).running.as_ref().unwrap().ready);
        assert!(endpoint_on_disk().is_some());
        stop_service();
        assert!(lock(&STATE).running.is_none());
    }

    fn alive(pid: u32) -> bool {
        Command::new("kill").args(["-0", &pid.to_string()]).stderr(Stdio::null()).run_status().is_ok_and(|s| s.success())
    }

    /// A stand-in for `rag serve`: says it listens on `port`, then waits.
    fn stand_in_serve(port: u16) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", &format!("echo '{{\"listening\": {port}}}'; exec sleep 30")]);
        c
    }

    fn pids() -> (Option<u32>, Option<u32>) {
        let s = lock(&STATE);
        (s.running.as_ref().map(|r| r.rag.child.id()), s.running.as_ref().and_then(|r| r.qdrant.as_ref().map(|q| q.child.id())))
    }

    /// The endpoint file's contents and mode, when it is there.
    #[cfg(unix)]
    fn endpoint_on_disk() -> Option<(Value, u32)> {
        use std::os::unix::fs::PermissionsExt;
        let text = fs::read_to_string(endpoint_file()).ok()?;
        Some((serde_json::from_str(&text).unwrap(), fs::metadata(endpoint_file()).unwrap().permissions().mode() & 0o777))
    }

    /// Everything that touches the one service state, in one test (tests run side by side).
    #[cfg(unix)]
    #[test]
    fn a_mode_switch_stops_the_old_processes_first() {
        let _one = SPAWNS.lock().unwrap_or_else(|e| e.into_inner());
        lock(&STATE).failures = 0;
        // one stub plays Qdrant's readiness and the service's /status (ready); the stand-ins say they listen on it
        let (url, seen) = stub(json!({"ready": true}));
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let heavy = || {
            let mut q = Command::new("sleep");
            q.arg("30");
            Ok(Some(Launch { serve: stand_in_serve(port), qdrant: Some((q, port)), token: "t".into() }))
        };
        assert!(apply_with("heavy", false, |_| heavy()));
        let (Some(rag1), Some(q1)) = pids() else { panic!("Heavy runs both") };
        assert!(alive(rag1) && alive(q1) && crate::procs::recorded(rag1) && crate::procs::recorded(q1));
        assert_eq!(running_endpoint(), Some((url.clone(), "t".to_string())));
        assert!(endpoint_on_disk().is_none(), "not ready yet: no endpoint file for the tools");
        assert!(alive_for("heavy") && !alive_for("light"));
        // it says it is ready: the file holds its address and key, for the user alone
        assert_eq!(service_status(&url, "t")["ready"], true);
        assert!(lock(&seen).iter().any(|(p, a)| p == "/status" && a == "Bearer t"));
        let (v, mode) = endpoint_on_disk().expect("written once ready");
        assert_eq!((v["url"].as_str(), v["token"].as_str(), mode), (Some(url.as_str()), Some("t"), 0o600));
        // a ready answer for a run that is no longer the current one writes nothing
        forget_endpoint();
        turned_ready("http://127.0.0.1:1");
        assert!(endpoint_on_disk().is_none());
        lock(&STATE).running.as_mut().unwrap().ready = false;
        turned_ready(&url);
        // to Light: the file goes, and both of Heavy's are gone, before Light's is asked for
        assert!(apply_with("light", false, |_| {
            assert!(endpoint_on_disk().is_none(), "the endpoint file goes first");
            assert!(!alive(rag1) && !alive(q1), "the old service and its Qdrant end first");
            Ok(Some(Launch { serve: stand_in_serve(port), qdrant: None, token: "t2".into() }))
        }));
        assert!(!crate::procs::recorded(rag1) && !crate::procs::recorded(q1));
        let (Some(rag2), None) = pids() else { panic!("Light runs the service alone") };
        service_status(&url, "t2");
        assert_eq!(endpoint_on_disk().map(|(v, _)| v["token"].clone()), Some(json!("t2")));
        // a mode whose setup is not complete starts nothing, after stopping what ran (and its file)
        assert!(!apply_with("light", false, |_| Ok(None)));
        assert!(!alive(rag2) && pids() == (None, None) && endpoint_on_disk().is_none());
        // a service that dies: noticed without being reaped first, its group then never signalled again
        assert!(apply_with("light", false, |_| Ok(Some(Launch { serve: stand_in_serve(port), qdrant: None, token: "t4".into() }))));
        let (Some(rag3), None) = pids() else { panic!("running") };
        Command::new("kill").args(["-KILL", &rag3.to_string()]).run_status().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while alive_for("light") && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(lock(&STATE).running.as_ref().is_some_and(|r| r.rag.reaped), "reaped once it was seen to have exited");
        stop_service();
        assert!(!crate::procs::recorded(rag3));
        // a service that does not start: its last words are kept, nothing is left running, and it is tried again
        let failing = |_: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", "echo 'no models found' >&2; exit 3"]);
            Ok(Some(Launch { serve: c, qdrant: None, token: "t3".into() }))
        };
        assert!(!apply_with("light", true, failing));
        {
            let s = lock(&STATE);
            assert!(s.error.contains("no models found") && s.error.contains("exit 3"), "{}", s.error);
            assert_eq!(s.restart.as_deref(), Some("light"), "a failed restart is tried again later");
            assert!(s.running.is_none() && s.starting_pids.is_empty());
        }
        // ...but not forever: after 5 in a row it waits for the user
        for _ in 1..GIVE_UP_AFTER {
            apply_with("light", true, failing);
        }
        {
            let s = lock(&STATE);
            assert!(s.restart.is_none() && s.error.contains("stopped trying"), "{}", s.error);
        }
        user_acted();
        assert_eq!(lock(&STATE).failures, 0);
        // a start that works clears the last error
        assert!(apply_with("light", true, |_| Ok(Some(Launch { serve: stand_in_serve(port), qdrant: None, token: "t5".into() }))));
        assert!(lock(&STATE).error.is_empty());
        assert!(!apply_with("off", false, |_| panic!("Off starts nothing")));
        assert!(lock(&STATE).error.is_empty() && lock(&STATE).restart.is_none() && pids() == (None, None));
        // once the app is closing nothing more starts
        lock(&STATE).stopping = true;
        assert!(spawn(stand_in_serve(port), "rag", true).is_err());
        assert!(!apply_with("light", false, |_| panic!("not asked once closing")));
        lock(&STATE).stopping = false;
    }

    #[test]
    fn two_ports_are_two() {
        for _ in 0..20 {
            let (a, b) = two_free_ports().unwrap();
            assert!(a != b && a != 6333 && b != 6333);
        }
    }

    #[test]
    fn one_check_at_a_time_and_an_older_answer_meanwhile() {
        // modes of this test's own, so no real `rag check` runs
        let put = |mode: &str, asked: Option<Instant>, value: Value, busy: bool| {
            lock(&CHECKS).insert(mode.into(), Check { asked, value, busy });
        };
        put("t-fresh", Some(Instant::now()), json!({"models": true}), false);
        assert_eq!(check_cached("t-fresh"), json!({"models": true}));
        put("t-first", None, Value::Null, true);
        assert_eq!(check_cached("t-first"), json!({"checking": true}), "one already asked: not asked twice");
        let old = Instant::now().checked_sub(Duration::from_secs(60));
        put("t-stale", old, json!({"models": false}), true);
        assert_eq!(check_cached("t-stale"), json!({"models": false}), "the older answer while the new one is asked");
        assert!(lock(&CHECKS)["t-stale"].busy);
        forget_checks();
        assert!(lock(&CHECKS)["t-fresh"].asked.is_none_or(|t| t.elapsed() >= CHECK_FRESH), "out of date after a setup step");
        for m in ["t-fresh", "t-first", "t-stale"] {
            lock(&CHECKS).remove(m);
        }
    }

    #[test]
    fn a_setup_step_ends_ready_stopped_or_failed() {
        assert_eq!(setup_end(false, Some((true, vec![], String::new())), Some(0), ""), SetupEnd::Ready);
        assert_eq!(setup_end(true, None, None, "BrokenPipeError"), SetupEnd::Stopped);
        assert_eq!(setup_end(true, Some((true, vec![], String::new())), Some(0), ""), SetupEnd::Ready);
        assert_eq!(setup_end(false, Some((false, vec!["ollama".into()], "Ollama did not answer.".into())), Some(0), ""), SetupEnd::Failed("Ollama did not answer.".into()));
        assert_eq!(setup_end(false, Some((false, vec!["qdrant".into()], String::new())), Some(0), ""), SetupEnd::Failed("The step finished, but these parts are still missing: qdrant.".into()));
        // the tools end a step that is not ready with exit 1: still said as what is missing
        assert_eq!(setup_end(false, Some((false, vec!["qdrant".into()], String::new())), Some(1), "Traceback"), SetupEnd::Failed("The step finished, but these parts are still missing: qdrant.".into()));
        assert_eq!(setup_end(false, None, Some(1), "pip failed\n"), SetupEnd::Failed("pip failed".into()));
        assert_eq!(setup_end(false, None, None, ""), SetupEnd::Failed("The step stopped (exit without a code).".into()));
    }

    #[cfg(unix)]
    #[test]
    fn a_setup_step_runs_one_at_a_time_and_reports_its_progress() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static READY: AtomicBool = AtomicBool::new(false);
        let stand_in = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            c
        };
        assert!(begin_setup("models"));
        assert!(!begin_setup("ollama-pull"), "one step at a time");
        run_setup(stand_in(r#"echo '{"step": "bge-small", "fraction": 0.5}'; echo '{"ready": true, "missing": [], "error": ""}'"#), "models".into(), || READY.store(true, Ordering::SeqCst));
        let s = setup_state();
        assert_eq!((s["running"].as_bool(), s["step"].as_str(), s["detail"].as_str(), s["error"].as_str()), (Some(false), Some("models"), Some("bge-small"), Some("")));
        assert!(READY.load(Ordering::SeqCst), "a step that ends ready starts the service if its setup is now complete");
        assert!(begin_setup("qdrant-install"));
        run_setup(stand_in(r#"echo '{"step": "download", "fraction": 0.1}'; echo '{"ready": false, "missing": ["qdrant"], "error": "The download failed."}'"#), "qdrant-install".into(), || panic!("not ready"));
        let s = setup_state();
        assert_eq!((s["step"].as_str(), s["error"].as_str()), (Some("qdrant-install"), Some("The download failed.")));
    }
}
