//! One process of an AI's kept open for a chat between turns: the process and its pipes only, whatever it speaks.
//! Claude Code's line protocol (`claude_live`) and the Agent Client Protocol (`acp`: Gemini through `agy acp`, Cursor
//! through `cursor-agent acp`) are thin layers over it; what a turn's lines mean is theirs. Which AI works this way is `caps.live`; the rules for keeping
//! one (the launch key, idle closing, the fallback to a process per turn) are in `agents.rs`, the same for all.
//!
//! A thread reads the output for as long as the process lives and hands the lines over a channel, so nothing the tool
//! writes between two turns blocks it, and a turn starts by dropping what is left from before its message.
//!
//! A kept process can begin work nobody asked for (Claude Code: a turn of its own when a background task ends,
//! measured; an ACP agent: a tool call or a permission request outside a turn). The chat shows nothing of it and Stop
//! would not find it, so it is never left to run: the reading thread ends the process, tree and all, at the first such
//! line that comes while the app has no turn on it (`strayed`; each protocol says which lines those are). The next
//! message starts a process that resumes the conversation, as a process per turn always did.
//!
//! Unless the chat said it will take that work as a turn of its own (`adopt_strays`: a Claude Code turn that left a
//! task running in the background, whose end the AI said it would report): then the first such line hands the
//! process to the chat instead (`Agent::woke`), and the turn is shown, stoppable, as any other.

use crate::paths::Start;
use std::{
    collections::VecDeque,
    io::{BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{paths, procs};

/// How long a process whose stdin was closed gets to exit by itself before its tree is ended.
pub const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// A user's chat or a Lead idle this long has its process closed (the next message starts one that resumes).
pub const IDLE: Duration = Duration::from_secs(30 * 60);
/// At most this many idle processes stay open; the longest idle goes first.
pub const KEEP: usize = 10;

/// A line of output (None: one over the line cap, dropped), as `paths::CappedLines` gives them.
pub type Line = Option<Vec<u8>>;

/// The most lines held for a turn to read. A process that writes more while nobody reads waits (its output pipe
/// fills) until a turn reads or drops them, so what it writes between turns never grows without end in the app.
const LINES_HELD: usize = 4096;

/// Ends the trees of `groups` unless the process has been reaped (`Live::ending`), holding that lock meanwhile.
/// The reading thread's side of `adopt_strays`: what takes the turn the process began by itself, if the chat said it
/// would. During a hand-over (`expect_adoption`, the turn that left the tasks still ending) it waits for the chat to
/// say, up to `HAND_OVER`; the lines wait in the pipe meanwhile.
fn take_waker(waker: &Mutex<Option<Waker>>, adopting: &Mutex<Option<Instant>>) -> Option<Waker> {
    loop {
        if let Some(w) = waker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            // (a wait past `ADOPT_FOR` is over: the turn is ended as a stray one)
            let since = adopting.lock().unwrap_or_else(|e| e.into_inner()).take();
            return since.is_some_and(|t| t.elapsed() < ADOPT_FOR).then_some(w);
        }
        let since = *adopting.lock().unwrap_or_else(|e| e.into_inner());
        match since {
            Some(t) if t.elapsed() < HAND_OVER => thread::sleep(Duration::from_millis(50)),
            _ => return None,
        }
    }
}

fn end_unless_reaped(ending: &Mutex<bool>, groups: impl FnOnce() -> Vec<u32>) {
    let reaped = ending.lock().unwrap_or_else(|e| e.into_inner());
    if !*reaped {
        paths::end_trees(&groups());
    }
}

type Stopper = Box<dyn Fn() -> bool + Send + Sync>;
/// What takes a turn the process began by itself (`adopt_strays`).
type Waker = Box<dyn FnOnce() + Send>;
/// How long a chat waits for a turn the process will begin by itself once its background tasks end: a hand-over
/// (`expect_adoption`) lasts while the turn that left them finishes, the wait itself (`adopt_strays`) as long as a
/// background job may sensibly run. Past either, such a turn is ended as any stray one is.
const HAND_OVER: Duration = Duration::from_secs(30);
pub const ADOPT_FOR: Duration = Duration::from_secs(2 * 60 * 60);
type State = Arc<dyn std::any::Any + Send + Sync>;

pub struct Live {
    pub pid: u32,
    /// What it was started with (see `Agent::send`): a message whose start arguments differ gets a new process.
    key: Mutex<String>,
    /// The AI it is ("claude", "gemini"), as the process ledger and the chat name it.
    pub owner: &'static str,
    child: Mutex<Option<Child>>,
    /// Held by whatever signals the process or reaps it, and true once it has been reaped: a signal is only ever sent
    /// while the pid is still this process's (once reaped, the system may give the number to another).
    ending: Arc<Mutex<bool>>,
    stdin: Mutex<Option<ChildStdin>>,
    lines: Mutex<mpsc::Receiver<Line>>,
    err_tail: Arc<Mutex<VecDeque<u8>>>,
    err_reader: Mutex<Option<thread::JoinHandle<()>>>,
    /// Claude Code: it has sent a `command_lifecycle` line, so it says which message each turn belongs to.
    pub marks_turns: AtomicBool,
    /// Turns sent to it so far.
    pub turns: AtomicU32,
    idle_since: Mutex<Instant>,
    requests: AtomicU32,
    /// The app has a turn on it (from just before its message is written until the turn's end is read).
    in_turn: Arc<AtomicBool>,
    /// It began work nobody asked for and was ended for it.
    strayed: Arc<AtomicBool>,
    /// The chat takes such work as a turn of its own (`adopt_strays`), and since when it has waited for it.
    waker: Arc<Mutex<Option<Waker>>>,
    adopting: Arc<Mutex<Option<Instant>>>,
    stopper: Mutex<Option<Stopper>>,
    state: Mutex<Option<State>>,
    /// It does not exit when its stdin is closed (`cursor-agent acp`: measured), so closing it ends its tree at once.
    stays: AtomicBool,
    tap: Tap,
}

/// FRIDAE_LIVE_RECORD=<folder> (testing only, debug builds only): everything a kept process is sent and writes is
/// also written there, one file per process, a line each: `> ` before what the app sent, `< ` before what it wrote.
/// This is how the recordings in `tests/fixtures/*/` of a kept process are made (DEVELOPING.md says how they are
/// scrubbed).
type Tap = Option<Arc<Mutex<std::fs::File>>>;

#[cfg(debug_assertions)]
fn tap_for(owner: &str, pid: u32) -> Tap {
    let dir = std::path::PathBuf::from(std::env::var_os("FRIDAE_LIVE_RECORD").filter(|d| !d.is_empty())?);
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::File::create(dir.join(format!("{owner}-{pid}.wire"))).ok().map(|f| Arc::new(Mutex::new(f)))
}

#[cfg(not(debug_assertions))]
fn tap_for(_owner: &str, _pid: u32) -> Tap {
    None
}

fn tapped(tap: &Tap, mark: &str, line: &[u8]) {
    if let Some(t) = tap {
        let mut f = t.lock().unwrap_or_else(|e| e.into_inner());
        let _ = f.write_all(mark.as_bytes()).and_then(|_| f.write_all(line)).and_then(|_| f.write_all(b"\n"));
    }
}

impl Live {
    /// Starts `cmd` (its arguments, folder, environment and process group already set) with all three pipes, and
    /// notes it in the process ledger under `owner` (the AI's id). `stray` says whether a line of its output is work
    /// it began by itself when the line comes with no turn of the app's on the process.
    pub fn start_as(mut cmd: Command, key: String, owner: &'static str, stray: fn(&[u8]) -> bool) -> std::io::Result<Arc<Live>> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = {
            cmd.start()?
        };
        let pid = child.id();
        procs::record(owner, pid); // ended at the next start if the app crashes meanwhile
        let (tx, rx) = mpsc::sync_channel(LINES_HELD);
        let (in_turn, strayed) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let ending = Arc::new(Mutex::new(false));
        let (waker, adopting): (Arc<Mutex<Option<Waker>>>, Arc<Mutex<Option<Instant>>>) = Default::default();
        let tap = tap_for(owner, pid);
        if let Some(out) = child.stdout.take() {
            let (in_turn, strayed, tap, ending) = (in_turn.clone(), strayed.clone(), tap.clone(), ending.clone());
            let (waker, adopting) = (waker.clone(), adopting.clone());
            thread::spawn(move || {
                for line in paths::CappedLines::new(BufReader::new(out), paths::LINE_CAP) {
                    if let Some(l) = &line {
                        tapped(&tap, "< ", l);
                    }
                    // work nobody asked for: taken by the chat as a turn of its own when it said it would, else ended
                    // where it begins (while it is unreaped, so the pid is still its own)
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
        // the error output is always read to its end (a full pipe would block it), and only its tail is kept
        let err_tail = Arc::new(Mutex::new(VecDeque::new()));
        let err_reader = child.stderr.take().map(|e| {
            let kept = err_tail.clone();
            thread::spawn(move || paths::drain_tail_into(e, paths::TAIL, &kept))
        });
        let stdin = child.stdin.take();
        Ok(Arc::new(Live {
            pid,
            key: Mutex::new(key),
            owner,
            child: Mutex::new(Some(child)),
            ending,
            stdin: Mutex::new(stdin),
            lines: Mutex::new(rx),
            err_tail,
            err_reader: Mutex::new(err_reader),
            marks_turns: AtomicBool::new(false),
            turns: AtomicU32::new(0),
            idle_since: Mutex::new(Instant::now()),
            requests: AtomicU32::new(0),
            in_turn,
            strayed,
            waker,
            adopting,
            stopper: Mutex::new(None),
            state: Mutex::new(None),
            stays: AtomicBool::new(false),
            tap,
        }))
    }

    /// Writes one JSON line to its stdin, whole and under one lock: two threads' lines never mix.
    pub fn write(&self, line: &serde_json::Value) -> std::io::Result<()> {
        let mut stdin = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pipe) = stdin.as_mut() else { return Err(std::io::ErrorKind::BrokenPipe.into()) };
        tapped(&self.tap, "> ", line.to_string().as_bytes());
        pipe.write_all(format!("{line}\n").as_bytes())?;
        pipe.flush()
    }

    /// The next number for a request the app sends it (1, 2, 3...).
    pub fn next_request(&self) -> u32 {
        self.requests.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// How Stop asks it to end the turn it is running, when its protocol has a way other than Claude Code's.
    pub fn set_stopper(&self, stop: Stopper) {
        *self.stopper.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop);
    }

    /// Asks it that way. None when its protocol set none.
    pub fn ask_stop(&self) -> Option<bool> {
        self.stopper.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|stop| stop())
    }

    /// Checks whether this process's launch key matches `k`.
    pub fn matches_key(&self, k: &str) -> bool {
        *self.key.lock().unwrap_or_else(|e| e.into_inner()) == k
    }

    /// Assigns a new launch key (used when claiming a pre-warmed standby process).
    #[cfg_attr(test, allow(dead_code))]
    pub fn set_key(&self, k: String) {
        *self.key.lock().unwrap_or_else(|e| e.into_inner()) = k;
    }

    /// What its protocol keeps between turns (an ACP session), once it has one.
    pub fn set_state(&self, state: State) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
    }

    pub fn state(&self) -> Option<State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// This program does not exit when its stdin is closed: `close` and `shut` end it with a signal (SIGTERM to
    /// each group of its tree, SIGKILL to what is left after the grace) instead of waiting for it to go by itself.
    pub fn ends_by_signal(&self) {
        self.stays.store(true, Ordering::SeqCst);
    }

    /// The app's turn on it begins (before its message is written) or has ended (the turn's end was read).
    pub fn set_in_turn(&self, on: bool) {
        self.in_turn.store(on, Ordering::SeqCst);
    }

    /// It began work nobody asked for and was ended for it (not a failure of keeping a process).
    pub fn strayed(&self) -> bool {
        self.strayed.load(Ordering::SeqCst)
    }

    /// The turn on it is ending with tasks left in the background, and the chat will say what takes the turn the
    /// process begins when they end (`adopt_strays`): such a turn waits for that (up to `HAND_OVER`) rather than
    /// being ended at once. Call while the app still has its turn on it.
    pub fn expect_adoption(&self) {
        *self.adopting.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// The next turn the process begins by itself is given to `wake` (once), not ended: for up to `ADOPT_FOR`.
    pub fn adopt_strays(&self, wake: impl FnOnce() + Send + 'static) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(wake));
        *self.adopting.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// No turn it begins by itself is wanted any more: the next is ended, as any stray one.
    pub fn stop_adopting(&self) {
        self.waker.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.adopting.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    /// Whether it is kept for a turn it will begin by itself (its tasks still running in the background), which the
    /// idle closing leaves alone until `ADOPT_FOR`.
    pub fn awaits_own_turn(&self) -> bool {
        self.adopting.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < ADOPT_FOR)
    }

    /// The turn it began by itself was not taken after all (the chat closed, or had no room): it is ended, as any
    /// stray turn is, and the next message starts a process that resumes the conversation.
    pub fn end_strayed(&self) {
        self.strayed.store(true, Ordering::SeqCst);
        self.in_turn.store(false, Ordering::SeqCst);
        let pid = self.pid;
        end_unless_reaped(&self.ending, || procs::tree_groups(pid));
    }

    /// Closes its stdin (it then exits by itself: measured, in about a second for Claude Code, under half a second for
    /// agy) and waits up to `wait` for its output to end, dropping what it still writes. True when the output ended.
    pub fn shut(&self, wait: Duration) -> bool {
        drop(self.stdin.lock().unwrap_or_else(|e| e.into_inner()).take());
        if self.stays.load(Ordering::SeqCst) {
            // it would not go by itself: ended beside the wait for its output's end
            let (groups, ending) = (procs::tree_groups(self.pid), self.ending.clone());
            thread::spawn(move || end_unless_reaped(&ending, || groups));
        }
        let until = Instant::now() + wait;
        // the output is read by a turn while it runs: the wait for it counts toward `wait` too, so a turn that holds
        // it never keeps this waiting for ever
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

    /// Drops what it wrote since its last turn (nothing a turn reads may come from before its message). False when
    /// its output has ended: it is gone.
    pub fn drain(&self) -> bool {
        let rx = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match rx.try_recv() {
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
    }

    /// Its output, for the turn that reads it (`recv` ends when the process's output does).
    pub fn lines(&self) -> MutexGuard<'_, mpsc::Receiver<Line>> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the process has exited (it is not reaped by asking).
    pub fn exited(&self) -> bool {
        paths::leader_exited(self.pid, Duration::ZERO)
    }

    /// A turn of its has just ended: the idle clock starts.
    pub fn touch(&self) {
        *self.idle_since.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    pub fn idle_for(&self) -> Duration {
        self.idle_since.lock().unwrap_or_else(|e| e.into_inner()).elapsed()
    }

    /// What it wrote to its error output (the tail), waited for only so long: a process outside its group that still
    /// holds the pipe never keeps a turn busy.
    pub fn err_text(&self, wait: Duration) -> String {
        let reader = self.err_reader.lock().unwrap_or_else(|e| e.into_inner()).take();
        let until = Instant::now() + wait;
        while reader.as_ref().is_some_and(|r| !r.is_finished()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        paths::tail_text(&self.err_tail)
    }

    /// Reaps the process once it has exited or been ended, and takes it off the ledger: (exited well, exit code).
    pub fn reap(&self) -> Option<(bool, i32)> {
        let mut reaped = self.ending.lock().unwrap_or_else(|e| e.into_inner());
        self.reap_holding(&mut reaped)
    }

    /// `reap`, by one that holds `ending` (so nothing signals the pid while it is being given up).
    fn reap_holding(&self, reaped: &mut bool) -> Option<(bool, i32)> {
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        let status = child.and_then(|mut c| c.wait().ok());
        *reaped = true;
        procs::forget(self.pid);
        status.map(|s| (s.success(), s.code().unwrap_or(-1)))
    }

    /// Whether it has been reaped: it is gone, and so is its hold on whatever it had open.
    pub fn reaped(&self) -> bool {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).is_none()
    }

    /// Closes it between turns: stdin is closed, it gets CLOSE_WAIT to exit by itself, and whatever it or its tools
    /// left running is ended. Blocks: call it off the page's thread.
    pub fn close(&self) {
        // held throughout: no other thread reaps it, and so frees its pid, while it is signalled here
        let mut reaped = self.ending.lock().unwrap_or_else(|e| e.into_inner());
        if *reaped || self.child.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return;
        }
        // the groups of its tree are read while it is alive: its tools' shells have new parents once it is gone
        let groups = procs::tree_groups(self.pid);
        drop(self.stdin.lock().unwrap_or_else(|e| e.into_inner()).take());
        if self.stays.load(Ordering::SeqCst) {
            paths::end_trees(&groups);
        } else if paths::leader_exited(self.pid, CLOSE_WAIT) {
            // unreaped, so its own group's ID is still reserved: what is left in it is ended, then the other groups
            paths::end_group_soon(self.pid);
            let others: Vec<u32> = groups.into_iter().filter(|&g| g != self.pid).collect();
            paths::end_trees(&others);
        } else {
            paths::end_trees(&groups);
        }
        self.reap_holding(&mut reaped);
    }

    /// Ends it now, with its whole tree (the app is quitting).
    pub fn kill(&self) {
        let mut reaped = self.ending.lock().unwrap_or_else(|e| e.into_inner());
        if *reaped || self.child.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return;
        }
        paths::end_trees(&procs::tree_groups(self.pid));
        self.reap_holding(&mut reaped);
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
