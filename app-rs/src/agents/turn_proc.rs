//! Running CLI turn process handle (`TurnProc`): PID/process group, lifecycle flags, and reap gate.

use crate::prelude::*;
use crate::live::Live;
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

pub(super) const START_WAIT: Duration = secs(if cfg!(test) { 2 } else { 90 });

impl TurnProc {
    pub(super) fn with_live(pid: u32, live: Option<Arc<Live>>) -> Arc<TurnProc> {
        Arc::new(TurnProc { pid, live, ..Default::default() })
    }
    pub(super) fn new(pid: u32) -> Arc<TurnProc> { Self::with_live(pid, None) }
    pub(super) fn on(live: &Arc<Live>) -> Arc<TurnProc> { Self::with_live(live.pid, Some(live.clone())) }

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
        self.heard.set(true);
        if !self.acked.get() {
            *lock(&self.standing) = crate::procs::tree_groups(self.pid);
            self.acked.set(true);
        }
        self.notify();
    }

    fn stop_live(&self, live: &Live) {
        let done = || self.done.get();
        if done() {
            return;
        }
        if !self.acked.get() {
            self.end();
            return;
        }
        if self.tool_open.get() {
            self.discard.set(true);
        }
        if live.ask_stop().is_none() {
            live.interrupt();
        }
        let until = Instant::now() + paths::STOP_WAIT;
        let unstopped = || self.requeued.get();
        while !done() && !unstopped() {
            let rem = until.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            self.wait_slice(millis(25).min(rem), || done() || unstopped());
        }
        if !done() {
            if !unstopped() {
                self.killed.set(true);
            }
            self.end();
            return;
        }
        if self.discard.get() {
            return;
        }
        let standing = lock(&self.standing).clone();
        let left: Vec<u32> = self.groups(*lock(&self.reaped)).into_iter().filter(|g| *g != self.pid && !standing.contains(g)).collect();
        if left.iter().any(|&g| paths::signal_group(g, "-0")) {
            paths::end_trees(&left);
        }
    }

    pub(super) fn groups(&self, reaped: bool) -> Vec<u32> { if reaped { Vec::new() } else { crate::procs::tree_groups(self.pid) } }

    pub(super) fn signal(&self, sig: &str, groups: &[u32]) -> bool {
        let reaped = lock(&self.reaped);
        groups.iter().filter(|&&g| g != self.pid || !*reaped).fold(false, |any, &g| any | paths::signal_group(g, sig))
    }

    pub(super) fn end(&self) {
        let reaped = lock(&self.reaped);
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
        let groups = self.groups(*lock(&self.reaped));
        self.signal("-TERM", &groups);
        let until = Instant::now() + paths::STOP_WAIT;
        while !self.done.get() {
            let rem = until.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            self.wait_slice(millis(100).min(rem), || self.done.get());
        }
        if !self.done.get() {
            if self.signal("-0", &groups) {
                self.killed.set(true);
                self.signal("-KILL", &groups);
            }
            return;
        }
        let until = Instant::now() + paths::STOP_GRACE;
        while self.signal("-0", &groups) && Instant::now() < until {
            sleep(millis(100));
        }
        self.signal("-KILL", &groups);
    }

    pub(super) fn reaping(&self) { *lock_or_recover(&self.reaped) = true; }

    pub(super) fn trip_guard(&self, flag: &AtomicBool, skip: impl FnOnce() -> bool) {
        let gate = lock(&self.reaped);
        if self.done.get() || skip() {
            return;
        }
        flag.set(true);
        drop(gate);
        self.end();
    }
}

pub(super) fn watch_stall(me: Arc<Agent>, tp: Arc<TurnProc>, last: Arc<Mutex<(Instant, bool, bool)>>) {
    let guarded = crate::cli_bot::native(&me.id, &me.ai());
    watch_stall_on(me, tp, last, guarded);
}

pub(super) fn watch_stall_on(me: Arc<Agent>, tp: Arc<TurnProc>, last: Arc<Mutex<(Instant, bool, bool)>>, guarded: bool) {
    let mut children = crate::cli_bot::progress::Children::default();
    let step = secs(if cfg!(test) { 1 } else { 5 });
    while !tp.done.get() {
        tp.wait_slice(step, || tp.done.get());
        if tp.done.get() {
            break;
        }
        if guarded && crate::cli_bot::progress::waiting(&me.id) {
            let now = Instant::now();
            lock(&last).0 = now;
            let mut st = me.lock();
            if st.job_polls.is_some() { st.job_polls = Some(now); }
            if st.claude_requested.is_some() { st.claude_requested = Some(now); }
            continue;
        }
        if paths::polled_too_long(me.lock().job_polls) {
            return tp.trip_guard(&tp.overpolled, || false);
        }
        let mut l = lock(&last);
        let waiting = l.1 || me.lock().phase == TurnPhase::Making || !working_helpers_of(&me.id).is_empty();
        if waiting {
            l.0 = Instant::now();
            continue;
        }
        let (quiet, tool_open) = (l.0.elapsed(), l.2);
        drop(l);
        if guarded && tool_open && quiet >= paths::STALL_WORKING / 2 && children.active(tp.pid) {
            lock(&last).0 = Instant::now();
            continue;
        }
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
            tp.trip_guard(&tp.stalled, || {
                if !guarded { return false; }
                let (at, long, open) = *lock(&last);
                !paths::stalled(at.elapsed(), long, open)
            });
            if tp.stalled.get() { return; }
        }
    }
}

pub(super) fn watch_start(tp: Arc<TurnProc>) {
    let until = Instant::now() + START_WAIT;
    while !tp.done.get() && !tp.heard.get() {
        let rem = until.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return tp.trip_guard(&tp.silent, || tp.heard.get());
        }
        tp.wait_slice(millis(100).min(rem), || {
            tp.done.get() || tp.heard.get()
        });
    }
}

pub(super) fn claude_open_tools(e: &Value, open: &mut HashSet<String>) {
    for b in e["message"].items("content") {
        match (e.str("type"), b.str("type")) {
            (Some("assistant"), Some("tool_use")) => {
                open.insert(b.text("id").to_string());
            }
            (Some("user"), Some("tool_result")) => {
                open.remove(b.text("tool_use_id"));
            }
            _ => {}
        }
    }
}

