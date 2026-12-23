//! The Python tools' children that run for a while: installs that report their steps, and workers that stay loaded
//! between requests.
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    paths::{self, Start},
    prelude::*,
    procs,
    promo::{EngineLine, kill_tree},
    store_util::read_all,
};

/// An install in the background: what was asked for, the step it is at, and how the last one ended.
pub(crate) struct Install {
    pub running: bool,
    pub stopping: bool,
    pub task: String,
    pub step: String,
    pub fraction: f64,
    pub error: String,
    pub child: Option<Child>,
}

impl Install {
    pub(crate) const NEW: Self = Self { running: false, stopping: false, task: String::new(), step: String::new(), fraction: 0.0, error: String::new(), child: None };

    /// Marks it as running, unless it is already.
    pub(crate) fn begin(&mut self, task: &str, step: &str) -> bool {
        if self.running {
            return false;
        }
        (self.running, self.stopping, self.fraction) = (true, false, 0.0);
        (self.task, self.step, self.error) = (task.into(), step.into(), String::new());
        true
    }

    /// Marks it as over: done, or `error`.
    pub(crate) fn end(&mut self, done: bool, error: &str) {
        (self.running, self.child, self.error) = (false, None, error.into());
        if done {
            self.fraction = 1.0;
        }
    }

    pub(crate) fn kill(&mut self) {
        if let Some(c) = self.child.as_mut() { kill_tree(c); }
    }
}

/// How an install ended: what its last line said (ready, what is missing, the error), its exit code and its stderr.
pub(crate) struct Ended {
    pub done: Option<(bool, Vec<String>, String)>,
    pub code: Option<i32>,
    pub stderr: String,
    pub stopping: bool,
}

impl Ended {
    /// Why it failed: its own words, else the end of its stderr, else `other`.
    pub(crate) fn why(&self, other: &str) -> String {
        match (&self.done, crate::promo::error_tail(&self.stderr)) {
            (Some((_, _, error)), _) if !error.trim().is_empty() => error.trim().into(),
            (_, tail) if !tail.is_empty() => tail,
            _ => other.into(),
        }
    }
}

/// Starts an install and follows it to its end. `tell` hears of each new step and of every hundredth part of one.
/// `owner` files the child where the next start of the app looks for ones left behind.
pub(crate) fn follow(state: &Mutex<Install>, mut cmd: Command, owner: Option<&str>, tell: impl Fn(&str, f64)) -> io::Result<Ended> {
    let mut child = cmd.start()?;
    let pid = child.id();
    if let Some(owner) = owner { procs::record(owner, pid); }
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    {
        let mut s = lock(state);
        if s.stopping { kill_tree(&mut child); }
        s.child = Some(child);
    }
    let errs = read_all(stderr);
    let (mut at, mut told, mut done) = (String::new(), -1.0, None);
    for line in stdout.map(BufReader::new).into_iter().flat_map(|r| r.lines()).map_while(Result::ok) {
        match crate::rag::setup_line(&line) {
            Some((EngineLine::Progress(step, f), _)) => {
                {
                    let mut s = lock(state);
                    (s.step, s.fraction) = (step.clone(), f);
                }
                if step != at || f >= 1.0 || f - told >= 0.01 {
                    tell(&step, f);
                    told = f;
                }
                at = step;
            }
            Some((EngineLine::Done(ready, missing), error)) => {
                done = Some((ready, missing, error));
                break;
            }
            None => {}
        }
    }
    let stderr = errs.join().unwrap_or_default();
    let child = lock(state).child.take();
    let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
    procs::forget(pid);
    Ok(Ended { done, code, stderr, stopping: lock(state).stopping })
}

/// A tool that stays loaded and answers each request with one line of JSON.
pub(crate) struct Worker {
    pub child: Child,
    input: mpsc::Sender<[Vec<u8>; 2]>,
    output: mpsc::Receiver<Value>,
    stderr: Arc<Mutex<String>>,
    err_reader: Option<thread::JoinHandle<()>>,
    pub last: Instant,
}

/// Why a worker gave no answer.
pub(crate) enum Silent {
    TooSlow,
    /// The last line of its stderr, and how it ended if it is known.
    Stopped(Option<String>, Option<ExitStatus>),
}

impl Worker {
    pub(crate) fn spawn(mut cmd: Command, owner: &str) -> io::Result<Self> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        paths::own_group(&mut cmd);
        let mut child = cmd.start()?;
        procs::record(owner, child.id());
        let mut writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let err_reader = child.stderr.take().map(|mut err_pipe| {
            let tail = Arc::clone(&stderr_tail);
            thread::spawn(move || {
                let mut buf = [0u8; 512];
                while let Ok(n) = err_pipe.read(&mut buf) {
                    if n == 0 { break; }
                    let mut s = lock(&tail);
                    s.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if s.len() > 2048 {
                        let mut start = s.len() - 2048;
                        while start < s.len() && !s.is_char_boundary(start) { start += 1; }
                        s.drain(..start);
                    }
                }
            })
        });
        let (input, requests) = mpsc::channel::<[Vec<u8>; 2]>();
        let (answers, output) = mpsc::channel();
        // A full pipe can block as well as an empty one. Keep both operations
        // on this thread so the caller can time out and reap a stalled child.
        thread::spawn(move || {
            for [head, rest] in requests {
                // one that ended before it was asked may still have said why
                let cut_off = writer.write_all(&head).and_then(|_| writer.write_all(&rest)).and_then(|_| writer.flush()).is_err();
                drop((head, rest));
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() { break; }
                let Some(reply) = parse_json(&line) else { break };
                if !reply["ok"].is_boolean() || answers.send(reply).is_err() || cut_off { break; }
            }
        });
        Ok(Self { child, input, output, stderr: stderr_tail, err_reader, last: Instant::now() })
    }

    fn stopped(&mut self) -> Silent {
        let mut status = None;
        for _ in 0..6 {
            if let Ok(Some(st)) = self.child.try_wait() {
                status = Some(st);
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        // Let the stderr drain thread finish reading buffered bytes before checking `self.stderr`.
        if let Some(reader) = self.err_reader.take() {
            let until = Instant::now() + Duration::from_millis(250);
            while !reader.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
        let said = lock(&self.stderr).lines().rev().nonblank().next().map(|l| l.trim().to_string());
        Silent::Stopped(said, status)
    }

    /// Sends a request (its two parts one after the other) and waits for the answer.
    pub(crate) fn ask(&mut self, request: [Vec<u8>; 2], wait: Duration) -> Result<Value, Silent> {
        if self.input.send(request).is_err() {
            return Err(self.stopped());
        }
        let reply = match self.output.recv_timeout(wait) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(Silent::TooSlow),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(self.stopped()),
        };
        self.last = Instant::now();
        Ok(reply)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        kill_tree(&mut self.child);
        let _ = self.child.wait();
        procs::forget(self.child.id());
    }
}

/// Lets the worker go when it has been idle long enough; else how long until then. A failed worker can be replaced
/// while its timer is still asleep: `pid` says whose timer it is.
pub(crate) fn reap_after(slot: &mut Option<Worker>, pid: u32, now: Instant, idle: Duration) -> Option<Duration> {
    let worker = slot.as_ref().filter(|w| w.child.id() == pid)?;
    let delay = idle.saturating_sub(now.saturating_duration_since(worker.last));
    if delay.is_zero() {
        *slot = None;
        return None;
    }
    Some(delay)
}

/// The worker in `slot` (what `kept` holds), started by `start` when there is none that still runs.
pub(crate) fn ready<'a>(kept: &'static Mutex<Option<Worker>>, slot: &'a mut Option<Worker>, idle: Duration, start: impl FnOnce() -> Result<Worker, String>) -> Result<&'a mut Worker, String> {
    if slot.as_mut().is_some_and(|w| matches!(w.child.try_wait(), Ok(None))) {
        let worker = slot.as_mut().unwrap();
        worker.last = Instant::now();
        return Ok(worker);
    }
    let worker = start()?;
    let pid = worker.child.id();
    thread::spawn(move || {
        let mut delay = Some(idle);
        while let Some(wait) = delay {
            thread::sleep(wait);
            delay = reap_after(&mut lock(kept), pid, Instant::now(), idle);
        }
    });
    Ok(slot.insert(worker))
}
