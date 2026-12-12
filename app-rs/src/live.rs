//! Persistent child process wrapper (`Live`) shared by kept-open AI providers (`claude_live`, `acp`).
//!
//! Reads stdout on a background thread over a bounded channel, drains stderr into a tail buffer,
//! guards PID signalling/reaping under `ending`, and ends or hands over (`adopt_strays`) stray turns.

use crate::paths::Start;
use std::{
    collections::VecDeque, ffi::OsString, io::{BufReader, Write}, path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, AtomicU32, Ordering}, mpsc},
    thread, time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{antigravity::Out, paths, procs, store_util::clamp_chars};

pub const CLOSE_WAIT: Duration = Duration::from_secs(5);
pub const IDLE: Duration = Duration::from_secs(30 * 60);
pub const KEEP: usize = 10;
pub const ADOPT_FOR: Duration = Duration::from_secs(2 * 60 * 60);
const HAND_OVER: Duration = Duration::from_secs(30);
const LINES_HELD: usize = 4096;

/// One line of output (`None` when dropped for exceeding `paths::LINE_CAP`).
pub type Line = Option<Vec<u8>>;
type Stopper = Box<dyn Fn() -> bool + Send + Sync>;
type Waker = Box<dyn FnOnce() + Send>;
type State = Arc<dyn std::any::Any + Send + Sync>;
type Tap = Option<Arc<Mutex<std::fs::File>>>;
/// Sees every stdout line as it arrives, also between turns (Claude sends `prompt_suggestion` after a turn's result).
type Aside = Box<dyn Fn(&[u8]) + Send>;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn debug_env(key: &str) -> Option<OsString> {
    #[cfg(debug_assertions)]
    { std::env::var_os(key).filter(|v| !v.is_empty()) }
    #[cfg(not(debug_assertions))]
    { let _ = key; None }
}

pub(crate) fn debug_path(key: &str) -> Option<PathBuf> {
    debug_env(key).map(PathBuf::from)
}

pub(crate) fn app_data_dir(home: &Path, xdg_data: Option<OsString>, sub: &str) -> PathBuf {
    let base = if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else {
        xdg_data.filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".local").join("share"))
    };
    base.join(paths::DATA_DIR).join(sub)
}

pub(crate) fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

pub(crate) fn is_http_server(server: &Value) -> bool {
    server["type"].as_str() == Some("http") || (server["url"].is_string() && server["command"].is_null())
}

pub(crate) fn is_picture_tool(tool: &str) -> bool {
    tool.starts_with("rbx_") || tool.starts_with("screen_capture")
}

pub(crate) fn flush_thought(buf: &mut String, out: &mut Vec<Out>) {
    let th = std::mem::take(buf);
    if !th.trim().is_empty() {
        out.push(Out::Thinking(th.trim_end().to_string()));
    }
}

pub(crate) fn backoff_secs(fails: u32) -> u64 {
    60u64.saturating_mul(1u64 << fails.min(5))
}

pub(crate) fn push_unique<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

pub(crate) fn under_key(p: &str, q: &str) -> bool {
    !q.is_empty() && (p == q || p.starts_with(&format!("{}/", q.trim_end_matches('/'))))
}

pub(crate) fn read_json_obj(path: &Path) -> Value {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

pub(crate) fn push_blocked(list: &mut Vec<Value>, name: &str, command: &str) {
    if !list.iter().any(|b| b["name"] == name) {
        list.push(json!({"name": name, "command": clamp_chars(command, 200)}));
    }
}

pub(crate) fn push_tool_out(out: &mut Vec<Out>, name: String, args: Option<Value>) {
    out.push(match args {
        Some(a) => Out::ToolArgs(name, a),
        None => Out::Tool(name),
    });
}

pub(crate) fn run_captured(cmd: &mut Command, limit: Duration, with_app: bool) -> Option<(String, bool)> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    paths::quiet(cmd);
    paths::own_group(cmd);
    let child = if with_app { paths::end_with_app(cmd).ok()? } else { cmd.start().ok()? };
    crate::opencode::output_within(child, limit)
}

/// Claims the adoption waker if registered within `ADOPT_FOR`, waiting up to `HAND_OVER` during hand-over.
fn take_waker(waker: &Mutex<Option<Waker>>, adopting: &Mutex<Option<Instant>>) -> Option<Waker> {
    loop {
        let w = lock(waker).take();
        if let Some(w) = w {
            let since = lock(adopting).take();
            return since.is_some_and(|t| t.elapsed() < ADOPT_FOR).then_some(w);
        }
        let since = *lock(adopting);
        match since {
            Some(t) if t.elapsed() < HAND_OVER => thread::sleep(Duration::from_millis(50)),
            _ => return None,
        }
    }
}

/// Ends `groups` unless the child has already been reaped under `ending`.
fn end_unless_reaped(ending: &Mutex<bool>, groups: impl FnOnce() -> Vec<u32>) {
    let reaped = lock(ending);
    if !*reaped {
        paths::end_trees(&groups());
    }
}

fn tap_for(owner: &str, pid: u32) -> Tap {
    let dir = debug_path("FRIDAE_LIVE_RECORD")?;
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::File::create(dir.join(format!("{owner}-{pid}.wire"))).ok().map(|f| Arc::new(Mutex::new(f)))
}

fn tapped(tap: &Tap, mark: &str, line: &[u8]) {
    if let Some(t) = tap {
        let mut f = lock(t);
        let _ = f.write_all(mark.as_bytes()).and_then(|_| f.write_all(line)).and_then(|_| f.write_all(b"\n"));
    }
}

pub struct Live {
    pub pid: u32,
    key: Mutex<String>,
    pub owner: &'static str,
    child: Mutex<Option<Child>>,
    ending: Arc<Mutex<bool>>,
    stdin: Mutex<Option<ChildStdin>>,
    lines: Mutex<mpsc::Receiver<Line>>,
    err_tail: Arc<Mutex<VecDeque<u8>>>,
    err_reader: Mutex<Option<thread::JoinHandle<()>>>,
    /// Claude Code: saw `command_lifecycle`, so turns carry explicit message ids.
    pub marks_turns: AtomicBool,
    /// Turns sent to this process so far.
    pub turns: AtomicU32,
    idle_since: Mutex<Instant>,
    requests: AtomicU32,
    in_turn: Arc<AtomicBool>,
    strayed: Arc<AtomicBool>,
    waker: Arc<Mutex<Option<Waker>>>,
    adopting: Arc<Mutex<Option<Instant>>>,
    stopper: Mutex<Option<Stopper>>,
    state: Mutex<Option<State>>,
    stays: AtomicBool,
    tap: Tap,
    aside: Arc<Mutex<Option<Aside>>>,
}

impl Live {
    /// Starts `cmd` with piped stdio, records it in `procs`, and monitors stdout for stray turns.
    pub fn start_as(mut cmd: Command, key: String, owner: &'static str, stray: fn(&[u8]) -> bool) -> std::io::Result<Arc<Live>> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.start()?;
        let pid = child.id();
        procs::record(owner, pid);
        let (tx, rx) = mpsc::sync_channel(LINES_HELD);
        let (in_turn, strayed) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let ending = Arc::new(Mutex::new(false));
        let (waker, adopting): (Arc<Mutex<Option<Waker>>>, Arc<Mutex<Option<Instant>>>) = Default::default();
        let tap = tap_for(owner, pid);
        let aside: Arc<Mutex<Option<Aside>>> = Default::default();
        if let Some(out) = child.stdout.take() {
            let (in_turn, strayed, tap, ending) = (in_turn.clone(), strayed.clone(), tap.clone(), ending.clone());
            let aside = aside.clone();
            let (waker, adopting) = (waker.clone(), adopting.clone());
            thread::spawn(move || {
                for line in paths::CappedLines::new(BufReader::new(out), paths::LINE_CAP) {
                    if let Some(l) = &line {
                        tapped(&tap, "< ", l);
                        if let Some(see) = lock(&aside).as_ref() {
                            see(l);
                        }
                    }
                    if !in_turn.load(Ordering::SeqCst) && !strayed.load(Ordering::SeqCst) && line.as_deref().is_some_and(stray) {
                        match take_waker(&waker, &adopting) {
                            Some(wake) => {
                                in_turn.store(true, Ordering::SeqCst);
                                thread::spawn(wake);
                            }
                            None => {
                                strayed.store(true, Ordering::SeqCst);
                                let ending = ending.clone();
                                thread::spawn(move || end_unless_reaped(&ending, || procs::tree_groups(pid)));
                            }
                        }
                    }
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        let err_tail = Arc::new(Mutex::new(VecDeque::new()));
        let err_reader = child.stderr.take().map(|e| {
            let kept = err_tail.clone();
            thread::spawn(move || paths::drain_tail_into(e, paths::TAIL, &kept))
        });
        let stdin = child.stdin.take();
        Ok(Arc::new(Live {
            pid, owner, ending, err_tail, in_turn, strayed, waker, adopting, tap, aside,
            key: Mutex::new(key), child: Mutex::new(Some(child)), stdin: Mutex::new(stdin),
            lines: Mutex::new(rx), err_reader: Mutex::new(err_reader),
            marks_turns: AtomicBool::new(false), turns: AtomicU32::new(0),
            idle_since: Mutex::new(Instant::now()), requests: AtomicU32::new(0),
            stopper: Mutex::new(None), state: Mutex::new(None), stays: AtomicBool::new(false),
        }))
    }

    /// Writes one serialized JSON line to stdin under the stdin lock.
    pub fn write(&self, line: &Value) -> std::io::Result<()> {
        let mut stdin = lock(&self.stdin);
        let Some(pipe) = stdin.as_mut() else { return Err(std::io::ErrorKind::BrokenPipe.into()) };
        let encoded = line.to_string();
        tapped(&self.tap, "> ", encoded.as_bytes());
        pipe.write_all(encoded.as_bytes())?;
        pipe.write_all(b"\n")?;
        pipe.flush()
    }

    pub fn next_request(&self) -> u32 { self.requests.fetch_add(1, Ordering::SeqCst) + 1 }
    pub fn set_stopper(&self, stop: Stopper) { *lock(&self.stopper) = Some(stop); }
    /// `see` is handed every stdout line on the reader thread, in or out of a turn. It must be quick.
    pub fn set_aside(&self, see: impl Fn(&[u8]) + Send + 'static) { *lock(&self.aside) = Some(Box::new(see)); }
    pub fn ask_stop(&self) -> Option<bool> { lock(&self.stopper).as_ref().map(|stop| stop()) }
    pub fn matches_key(&self, k: &str) -> bool { *lock(&self.key) == k }
    #[cfg_attr(test, allow(dead_code))]
    pub fn set_key(&self, k: String) { *lock(&self.key) = k; }
    pub fn set_state(&self, state: State) { *lock(&self.state) = Some(state); }
    pub fn state(&self) -> Option<State> { lock(&self.state).clone() }
    pub fn ends_by_signal(&self) { self.stays.store(true, Ordering::SeqCst); }
    pub fn set_in_turn(&self, on: bool) { self.in_turn.store(on, Ordering::SeqCst); }
    pub fn strayed(&self) -> bool { self.strayed.load(Ordering::SeqCst) }
    pub fn expect_adoption(&self) { *lock(&self.adopting) = Some(Instant::now()); }
    pub fn adopt_strays(&self, wake: impl FnOnce() + Send + 'static) {
        *lock(&self.waker) = Some(Box::new(wake));
        *lock(&self.adopting) = Some(Instant::now());
    }
    pub fn stop_adopting(&self) {
        lock(&self.waker).take();
        lock(&self.adopting).take();
    }
    pub fn awaits_own_turn(&self) -> bool { lock(&self.adopting).is_some_and(|t| t.elapsed() < ADOPT_FOR) }

    /// Ends an unadopted self-initiated turn as stray.
    pub fn end_strayed(&self) {
        self.strayed.store(true, Ordering::SeqCst);
        self.in_turn.store(false, Ordering::SeqCst);
        let pid = self.pid;
        end_unless_reaped(&self.ending, || procs::tree_groups(pid));
    }

    /// Closes stdin (signalling immediately if `stays`) and waits up to `wait` for stdout EOF.
    pub fn shut(&self, wait: Duration) -> bool {
        drop(lock(&self.stdin).take());
        if self.stays.load(Ordering::SeqCst) {
            let (groups, ending) = (procs::tree_groups(self.pid), self.ending.clone());
            thread::spawn(move || end_unless_reaped(&ending, || groups));
        }
        let until = Instant::now() + wait;
        let rx = loop {
            match self.lines.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) if Instant::now() >= until => return false,
                Err(std::sync::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
            }
        };
        loop {
            match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
            }
        }
    }

    /// Drains queued stdout lines before a new turn; returns false if stdout has closed.
    pub fn drain(&self) -> bool {
        let rx = lock(&self.lines);
        loop {
            match rx.try_recv() {
                Ok(_) => {}
                Err(e) => return e == mpsc::TryRecvError::Empty,
            }
        }
    }

    pub fn lines(&self) -> MutexGuard<'_, mpsc::Receiver<Line>> { lock(&self.lines) }
    pub fn exited(&self) -> bool { paths::leader_exited(self.pid, Duration::ZERO) }
    pub fn touch(&self) { *lock(&self.idle_since) = Instant::now(); }
    pub fn idle_for(&self) -> Duration { lock(&self.idle_since).elapsed() }

    /// Returns the buffered stderr tail, waiting up to `wait` for the stderr reader thread.
    pub fn err_text(&self, wait: Duration) -> String {
        let reader = lock(&self.err_reader).take();
        let until = Instant::now() + wait;
        while reader.as_ref().is_some_and(|r| !r.is_finished()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        paths::tail_text(&self.err_tail)
    }

    /// Reaps the exited process and removes it from `procs`: `(success, exit_code)`.
    pub fn reap(&self) -> Option<(bool, i32)> {
        let mut reaped = lock(&self.ending);
        self.reap_holding(&mut reaped)
    }

    fn reap_holding(&self, reaped: &mut bool) -> Option<(bool, i32)> {
        let child = lock(&self.child).take();
        let status = child.and_then(|mut c| c.wait().ok());
        *reaped = true;
        procs::forget(self.pid);
        status.map(|s| (s.success(), s.code().unwrap_or(-1)))
    }

    /// True once the child has been reaped.
    pub fn reaped(&self) -> bool {
        lock(&self.child).is_none()
    }

    fn stop_and_reap(&self, graceful: bool) {
        let mut reaped = lock(&self.ending);
        let alive = lock(&self.child).is_some();
        if *reaped || !alive {
            return;
        }
        let groups = procs::tree_groups(self.pid);
        if graceful {
            drop(lock(&self.stdin).take());
        }
        if graceful && !self.stays.load(Ordering::SeqCst) && paths::leader_exited(self.pid, CLOSE_WAIT) {
            paths::end_group_soon(self.pid);
            let others: Vec<u32> = groups.into_iter().filter(|&g| g != self.pid).collect();
            paths::end_trees(&others);
        } else {
            paths::end_trees(&groups);
        }
        self.reap_holding(&mut reaped);
    }

    /// Gracefully closes stdin (giving `CLOSE_WAIT` unless `stays`), ends remaining trees, and reaps.
    pub fn close(&self) {
        self.stop_and_reap(true);
    }

    /// Immediately ends the process tree and reaps it.
    pub fn kill(&self) {
        self.stop_and_reap(false);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sleeper() -> Arc<Live> {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "cat >/dev/null; sleep 30"]);
        paths::own_group(&mut cmd);
        Live::start_as(cmd, "k".into(), "claude", |_| false).unwrap()
    }

    #[test]
    fn shut_keeps_to_its_wait_while_a_turn_holds_the_output() {
        let live = sleeper();
        let held = live.clone();
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || {
            let lines = held.lines();
            tx.send(()).unwrap();
            thread::sleep(Duration::from_secs(3));
            drop(lines);
        });
        rx.recv().unwrap();
        let t = Instant::now();
        assert!(!live.shut(Duration::from_millis(300)));
        assert!(t.elapsed() < Duration::from_secs(2), "it waited {:?}", t.elapsed());
        live.kill();
        reader.join().unwrap();
    }

    #[test]
    fn once_reaped_it_is_never_signalled_again() {
        let live = sleeper();
        live.kill();
        assert!(live.reaped() && *live.ending.lock().unwrap());
        // a second close or kill finds it reaped and sends nothing to a number that may be another's by now
        let t = Instant::now();
        live.close();
        live.kill();
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
