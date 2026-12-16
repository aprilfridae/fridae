//! Running CLI turn process handle (`TurnProc`): PID/process group, lifecycle flags, and reap gate.
use std::{
    collections::HashSet,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{live::Live, paths};

use super::{Agent, TurnPhase, lock_or_recover, working_helpers_of};

/// Running turn process (CLI AIs): PID/process group, lifecycle flags, and reap gate.
#[derive(Default)]
pub struct TurnProc {
    pub(super) pid: u32,
    pub(super) reaped: Mutex<bool>,
    pub(super) done: AtomicBool,
    pub(super) killed: AtomicBool,
    pub(super) stalled: AtomicBool,
    pub(super) overpolled: AtomicBool,
    pub(super) live: Option<Arc<Live>>,
    pub(super) acked: AtomicBool,
    pub(super) heard: AtomicBool,
    pub(super) silent: AtomicBool,
    pub(super) requeued: AtomicBool,
    pub(super) tool_open: AtomicBool,
    pub(super) discard: AtomicBool,
    pub(super) standing: Mutex<Vec<u32>>,
    pub(super) wake: (Mutex<()>, Condvar),
}

pub(super) const START_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 90 });

impl TurnProc {
    pub(super) fn with_live(pid: u32, live: Option<Arc<Live>>) -> Arc<TurnProc> {
        Arc::new(TurnProc { pid, live, ..Default::default() })
    }
    pub(super) fn new(pid: u32) -> Arc<TurnProc> { Self::with_live(pid, None) }
    pub(super) fn on(live: &Arc<Live>) -> Arc<TurnProc> { Self::with_live(live.pid, Some(live.clone())) }

    pub(super) fn left_running(&self) -> bool {
        if !self.acked.load(Ordering::SeqCst) {
            return false;
        }
        let standing = self.standing.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let more = || crate::procs::tree_groups(self.pid).iter().any(|g| !standing.contains(g));
        more() && {
            thread::sleep(Duration::from_millis(200));
            more()
        }
    }

    pub(super) fn notify(&self) {
        let _g = lock_or_recover(&self.wake.0);
        self.wake.1.notify_all();
    }

    pub(super) fn wait_slice(&self, max_wait: Duration, mut pred: impl FnMut() -> bool) {
        if max_wait.is_zero() {
            return;
        }
        let g = lock_or_recover(&self.wake.0);
        if pred() {
            return;
        }
        let _ = self.wake.1.wait_timeout(g, max_wait);
    }

    pub(super) fn taken(&self) {
        self.heard.store(true, Ordering::SeqCst);
        if !self.acked.load(Ordering::SeqCst) {
            *self.standing.lock().unwrap_or_else(|e| e.into_inner()) = crate::procs::tree_groups(self.pid);
            self.acked.store(true, Ordering::SeqCst);
        }
        self.notify();
    }

    fn stop_live(&self, live: &Live) {
        let done = || self.done.load(Ordering::SeqCst);
        if done() {
            return;
        }
        if !self.acked.load(Ordering::SeqCst) {
            self.end();
            return;
        }
        if self.tool_open.load(Ordering::SeqCst) {
            self.discard.store(true, Ordering::SeqCst);
        }
        if live.ask_stop().is_none() {
            live.interrupt();
        }
        let until = Instant::now() + paths::STOP_WAIT;
        let unstopped = || self.requeued.load(Ordering::SeqCst);
        while !done() && !unstopped() {
            let rem = until.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            self.wait_slice(Duration::from_millis(25).min(rem), || done() || unstopped());
        }
        if !done() {
            if !unstopped() {
                self.killed.store(true, Ordering::SeqCst);
            }
            self.end();
            return;
        }
        if self.discard.load(Ordering::SeqCst) {
            return;
        }
        let standing = self.standing.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let left: Vec<u32> = self.groups(*self.reaped.lock().unwrap_or_else(|e| e.into_inner())).into_iter().filter(|g| *g != self.pid && !standing.contains(g)).collect();
        if left.iter().any(|&g| paths::signal_group(g, "-0")) {
            paths::end_trees(&left);
        }
    }

    pub(super) fn groups(&self, reaped: bool) -> Vec<u32> { if reaped { Vec::new() } else { crate::procs::tree_groups(self.pid) } }

    pub(super) fn signal(&self, sig: &str, groups: &[u32]) -> bool {
        let reaped = self.reaped.lock().unwrap_or_else(|e| e.into_inner());
        groups.iter().filter(|&&g| g != self.pid || !*reaped).fold(false, |any, &g| any | paths::signal_group(g, sig))
    }

    pub(super) fn end(&self) {
        let reaped = self.reaped.lock().unwrap_or_else(|e| e.into_inner());
        if cfg!(windows) {
            if !*reaped {
                paths::end_trees(&[self.pid]);
            }
            return;
        }
        paths::end_trees(&self.groups(*reaped));
    }

    pub(super) fn stop(&self) {
        if let Some(live) = &self.live {
            return self.stop_live(live);
        }
        if cfg!(windows) {
            return self.end();
        }
        let groups = self.groups(*self.reaped.lock().unwrap_or_else(|e| e.into_inner()));
        self.signal("-TERM", &groups);
        let until = Instant::now() + paths::STOP_WAIT;
        while !self.done.load(Ordering::SeqCst) {
            let rem = until.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            self.wait_slice(Duration::from_millis(100).min(rem), || self.done.load(Ordering::SeqCst));
        }
        if !self.done.load(Ordering::SeqCst) {
            if self.signal("-0", &groups) {
                self.killed.store(true, Ordering::SeqCst);
                self.signal("-KILL", &groups);
            }
            return;
        }
        let until = Instant::now() + paths::STOP_GRACE;
        while self.signal("-0", &groups) && Instant::now() < until {
            thread::sleep(Duration::from_millis(100));
        }
        self.signal("-KILL", &groups);
    }

    pub(super) fn reaping(&self) { *lock_or_recover(&self.reaped) = true; }

    pub(super) fn trip_guard(&self, flag: &AtomicBool, skip: impl FnOnce() -> bool) {
        let gate = self.reaped.lock().unwrap_or_else(|e| e.into_inner());
        if self.done.load(Ordering::SeqCst) || skip() {
            return;
        }
        flag.store(true, Ordering::SeqCst);
        drop(gate);
        self.end();
    }
}

pub(super) fn watch_stall(me: Arc<Agent>, tp: Arc<TurnProc>, last: Arc<Mutex<(Instant, bool, bool)>>) {
    let step = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
    while !tp.done.load(Ordering::SeqCst) {
        tp.wait_slice(step, || tp.done.load(Ordering::SeqCst));
        if tp.done.load(Ordering::SeqCst) {
            break;
        }
        if paths::polled_too_long(me.lock().job_polls) {
            return tp.trip_guard(&tp.overpolled, || false);
        }
        let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
        let waiting = l.1 || me.lock().phase == TurnPhase::Making || !working_helpers_of(&me.id).is_empty();
        if waiting {
            l.0 = Instant::now();
            continue;
        }
        let (quiet, tool_open) = (l.0.elapsed(), l.2);
        drop(l);
        // Claude can acknowledge the prompt and repeat "requesting" indefinitely.
        // Only the first request counts. Content or a tool ends this deadline.
        let connecting = || {
            let st = me.lock();
            st.start_phase == Some("connecting") && st.claude_requested.is_some_and(|at| at.elapsed() >= START_WAIT)
        };
        if !tool_open && connecting() {
            return tp.trip_guard(&tp.stalled, || !connecting());
        }
        if paths::stalled(quiet, false, tool_open) {
            return tp.trip_guard(&tp.stalled, || false);
        }
    }
}

pub(super) fn watch_start(tp: Arc<TurnProc>) {
    let until = Instant::now() + START_WAIT;
    while !tp.done.load(Ordering::SeqCst) && !tp.heard.load(Ordering::SeqCst) {
        let rem = until.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return tp.trip_guard(&tp.silent, || tp.heard.load(Ordering::SeqCst));
        }
        tp.wait_slice(Duration::from_millis(100).min(rem), || {
            tp.done.load(Ordering::SeqCst) || tp.heard.load(Ordering::SeqCst)
        });
    }
}

pub(super) fn claude_open_tools(e: &Value, open: &mut HashSet<String>) {
    for b in e["message"]["content"].as_array().into_iter().flatten() {
        match (e["type"].as_str(), b["type"].as_str()) {
            (Some("assistant"), Some("tool_use")) => {
                open.insert(b["id"].as_str().unwrap_or_default().to_string());
            }
            (Some("user"), Some("tool_result")) => {
                open.remove(b["tool_use_id"].as_str().unwrap_or_default());
            }
            _ => {}
        }
    }
}

