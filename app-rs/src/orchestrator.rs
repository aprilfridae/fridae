//! Core orchestration primitives shared across HTTP command handlers, chat turns, post-turn checkpointing,
//! and scheduled limit recovery (adapted from T3 Code's Orchestration V2 architecture):
//!
//! 1. [`CommandReceipts`]: idempotent request receipts keyed by `(client_request_id)` so retries and double-clicks
//!    return the original outcome while cross-chat / cross-action reuse fails loudly with a conflict error.
//! 2. [`EffectLane`]: per-chat ordered background worker queue so slow post-turn side effects (non-invasive git
//!    snapshots and diffs in `turns`) settle off the UI's `"done"` path while guaranteeing next-turn sends, rewinds,
//!    forks, and reverts await any in-flight capture (`awaitsCheckpointCapture`).
//! 3. [`LimitRecovery`]: scheduled Studio run auto-resume tracker capped at 24 hours and cancelled whenever the
//!    user manually stops, resumes, or ends the run.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Condvar, LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::projects;

// ------------------------------------------------------------------ command receipt idempotency

const MAX_RECEIPTS: usize = 1024;
const RECEIPT_TTL: Duration = Duration::from_secs(1800);
const INFLIGHT_WAIT: Duration = Duration::from_secs(30);
const MAX_RECEIPT_ID_LEN: usize = 128;

#[derive(Clone)]
enum ReceiptState {
    InFlight { chat_id: String, action: String, at: Instant },
    Done { chat_id: String, action: String, response: Value, at: Instant },
}

impl ReceiptState {
    fn chat_id(&self) -> &str {
        match self {
            Self::InFlight { chat_id, .. } | Self::Done { chat_id, .. } => chat_id,
        }
    }

    fn action(&self) -> &str {
        match self {
            Self::InFlight { action, .. } | Self::Done { action, .. } => action,
        }
    }

    fn at(&self) -> Instant {
        match self {
            Self::InFlight { at, .. } | Self::Done { at, .. } => *at,
        }
    }
}

/// Thread-safe bounded receipt store enforcing per-command idempotency across retries and double-clicks.
pub struct CommandReceipts {
    inner: Mutex<(HashMap<String, ReceiptState>, VecDeque<String>)>,
    cond: Condvar,
}

impl CommandReceipts {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new((HashMap::new(), VecDeque::new())),
            cond: Condvar::new(),
        }
    }

    /// Run `f` once for a given `client_request_id`, returning the cached JSON reply on duplicate requests and
    /// rejecting cross-chat or cross-action reuse of the same `client_request_id`.
    /// When `client_request_id` is `None` or blank, `f` runs directly for full backwards compatibility.
    pub fn check_or_record<F>(&self, client_request_id: Option<&str>, chat_id: &str, action: &str, f: F) -> Value
    where
        F: FnOnce() -> Value,
    {
        let Some(raw) = client_request_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return f();
        };
        if raw.len() > MAX_RECEIPT_ID_LEN {
            return json!({"ok": false, "error": "Invalid request id."});
        }
        let key = raw.to_string();
        let deadline = Instant::now() + INFLIGHT_WAIT;

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            purge_expired(&mut guard);

            loop {
                match guard.0.get(&key).cloned() {
                    Some(existing) if existing.chat_id() != chat_id || existing.action() != action => {
                        return json!({
                            "ok": false,
                            "error": "That request id was already used for a different chat or action.",
                            "conflict": true
                        });
                    }
                    Some(ReceiptState::Done { mut response, .. }) => {
                        if let Some(obj) = response.as_object_mut() {
                            obj.insert("deduplicated".into(), json!(true));
                        }
                        return response;
                    }
                    Some(ReceiptState::InFlight { .. }) => {
                        let rem = deadline.saturating_duration_since(Instant::now());
                        if rem.is_zero() {
                            return json!({"ok": false, "error": "Timed out waiting for matching in-flight request."});
                        }
                        let (g, _) = self.cond.wait_timeout(guard, rem).unwrap_or_else(|e| e.into_inner());
                        guard = g;
                        purge_expired(&mut guard);
                    }
                    None => {
                        guard.0.insert(
                            key.clone(),
                            ReceiptState::InFlight { chat_id: chat_id.to_string(), action: action.to_string(), at: Instant::now() },
                        );
                        guard.1.push_back(key.clone());
                        while guard.1.len() > MAX_RECEIPTS {
                            if let Some(oldest) = guard.1.pop_front()
                                && oldest != key
                            {
                                // Preserve InFlight entries even under pressure; only evict completed ones
                                if matches!(guard.0.get(&oldest), Some(ReceiptState::Done { .. })) {
                                    guard.0.remove(&oldest);
                                }
                            }
                        }
                        break;
                    }
                }
            }
        }

        struct AbortGuard<'a> {
            store: &'a CommandReceipts,
            key: Option<String>,
        }
        impl Drop for AbortGuard<'_> {
            fn drop(&mut self) {
                if let Some(k) = self.key.take() {
                    let mut guard = self.store.inner.lock().unwrap_or_else(|e| e.into_inner());
                    guard.0.remove(&k);
                    self.store.cond.notify_all();
                }
            }
        }

        let mut abort = AbortGuard { store: self, key: Some(key.clone()) };
        let response = f();
        abort.key = None;

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.0.insert(
            key,
            ReceiptState::Done { chat_id: chat_id.to_string(), action: action.to_string(), response: response.clone(), at: Instant::now() },
        );
        self.cond.notify_all();
        response
    }
}

fn purge_expired(guard: &mut (HashMap<String, ReceiptState>, VecDeque<String>)) {
    let now = Instant::now();
    guard.0.retain(|_, v| now.saturating_duration_since(v.at()) < RECEIPT_TTL);
    guard.1.retain(|k| guard.0.contains_key(k));
}

pub static RECEIPTS: LazyLock<CommandReceipts> = LazyLock::new(CommandReceipts::new);

// ------------------------------------------------------------------ per-chat post-turn effect lane

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct ChatLane {
    queue: VecDeque<Job>,
    pending: usize,
    active: bool,
}

/// Ordered per-chat background effect runner that decouples slow post-turn checkpointing (`turns::end`) from
/// the UI's `"done"` transition while preserving the `awaitsCheckpointCapture` barrier for subsequent actions.
pub struct EffectLane {
    lanes: Mutex<HashMap<String, ChatLane>>,
    cond: Condvar,
}

impl EffectLane {
    pub fn new() -> Self {
        Self { lanes: Mutex::new(HashMap::new()), cond: Condvar::new() }
    }

    /// Schedule `work` onto `chat_id`'s ordered background lane. Jobs for the same `chat_id` execute strictly FIFO;
    /// jobs for different chats run concurrently.
    pub fn enqueue_capture(&'static self, chat_id: &str, work: impl FnOnce() + Send + 'static) {
        self.enqueue(chat_id.to_string(), Box::new(work));
    }

    fn enqueue(&'static self, chat_id: String, work: Job) {
        let should_spawn = {
            let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
            let lane = map.entry(chat_id.clone()).or_default();
            lane.pending += 1;
            lane.queue.push_back(work);
            if lane.active {
                false
            } else {
                lane.active = true;
                true
            }
        };
        if should_spawn {
            thread::spawn(move || self.drain(chat_id));
        }
    }

    fn drain(&'static self, chat_id: String) {
        loop {
            let job = {
                let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
                let Some(lane) = map.get_mut(&chat_id) else {
                    self.cond.notify_all();
                    return;
                };
                match lane.queue.pop_front() {
                    Some(j) => j,
                    None => {
                        lane.active = false;
                        if lane.pending == 0 {
                            map.remove(&chat_id);
                        }
                        self.cond.notify_all();
                        return;
                    }
                }
            };
            // Guard ensures `pending` always decrements and notifies even if a job panics.
            struct Finish<'a>(&'a EffectLane, String);
            impl Drop for Finish<'_> {
                fn drop(&mut self) {
                    let mut map = self.0.lanes.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(lane) = map.get_mut(&self.1) {
                        lane.pending = lane.pending.saturating_sub(1);
                        if lane.pending == 0 && lane.queue.is_empty() && !lane.active {
                            map.remove(&self.1);
                        }
                    }
                    self.0.cond.notify_all();
                }
            }
            let _finish = Finish(self, chat_id.clone());
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        }
    }

    /// Block until every queued or running post-turn capture for `chat_id` has completed.
    pub fn await_pending(&self, chat_id: &str) {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        while map.get(chat_id).is_some_and(|l| l.pending > 0 || l.active) {
            map = self.cond.wait(map).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Block until all post-turn captures across all chats have completed (used on shutdown).
    pub fn await_all_pending(&self) {
        let mut map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        while map.values().any(|l| l.pending > 0 || l.active) {
            map = self.cond.wait(map).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Whether `chat_id` currently has queued or running capture work.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn has_pending(&self, chat_id: &str) -> bool {
        let map = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        map.get(chat_id).is_some_and(|l| l.pending > 0 || l.active)
    }
}

pub static EFFECTS: LazyLock<EffectLane> = LazyLock::new(EffectLane::new);

// ------------------------------------------------------------------ scheduled usage-limit recovery

/// Maximum horizon (24h) for auto-resuming a Studio run paused on a provider usage limit (mirrors T3 Code).
pub const MAX_OVERDUE_ARM_SECS: f64 = 86_400.0;
/// Small buffer past reported reset timestamp to avoid immediate clock-skew re-limit on wake.
pub const RECOVERY_GRACE_SECS: f64 = 15.0;

#[derive(Clone, Debug)]
struct RecoveryArm {
    project: String,
    lead_id: String,
    resume_at: f64,
}

/// Tracks Studio runs paused on a usage limit that reported a concrete reset timestamp, so `limits::watch`
/// wakes and resumes them automatically when the window resets (unless stopped, resumed, or ended manually).
pub struct LimitRecovery {
    armed: Mutex<Vec<RecoveryArm>>,
}

impl LimitRecovery {
    pub const fn new() -> Self {
        Self { armed: Mutex::new(Vec::new()) }
    }

    /// Schedule auto-resume for `project` led by `lead_id` when `reset_at` is in `(now, now + MAX_OVERDUE_ARM_SECS]`.
    pub fn arm(&self, project: &str, lead_id: &str, reset_at: f64, now: f64) -> bool {
        if project.trim().is_empty() || lead_id.trim().is_empty() || !reset_at.is_finite() || !now.is_finite() {
            return false;
        }
        let delta = reset_at - now;
        if delta <= 0.0 || delta > MAX_OVERDUE_ARM_SECS {
            return false;
        }
        let resume_at = reset_at + RECOVERY_GRACE_SECS;
        let mut list = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|e| !projects::same(&e.project, project) && e.lead_id != lead_id);
        list.push(RecoveryArm { project: project.to_string(), lead_id: lead_id.to_string(), resume_at });
        true
    }

    /// Cancel any scheduled auto-resume for `project`.
    pub fn cancel(&self, project: &str) -> bool {
        let mut list = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        let before = list.len();
        list.retain(|e| !projects::same(&e.project, project));
        list.len() < before
    }

    /// Cancel any scheduled auto-resume owned by `lead_id`.
    pub fn cancel_for_lead(&self, lead_id: &str) -> bool {
        let mut list = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        let before = list.len();
        list.retain(|e| e.lead_id != lead_id);
        list.len() < before
    }

    /// Pop all due recoveries (`now >= resume_at`) as `(project, lead_id)` pairs.
    pub fn take_due(&self, now: f64) -> Vec<(String, String)> {
        let mut list = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        let mut due = Vec::new();
        let mut keep = Vec::with_capacity(list.len());
        for entry in list.drain(..) {
            if now >= entry.resume_at {
                due.push((entry.project, entry.lead_id));
            } else {
                keep.push(entry);
            }
        }
        *list = keep;
        due
    }

    /// Time until the earliest scheduled auto-resume, or `None` when none are armed.
    pub fn next_delay(&self, now: f64) -> Option<Duration> {
        let list = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        let min_at = list.iter().map(|e| e.resume_at).reduce(f64::min)?;
        Some(Duration::from_secs_f64((min_at - now).max(0.0)))
    }

    /// Scheduled `resume_at` timestamp for `project`, if armed.
    #[allow(dead_code)]
    pub fn armed_for(&self, project: &str) -> Option<f64> {
        let list = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        list.iter().find(|e| projects::same(&e.project, project)).map(|e| e.resume_at)
    }
}

pub static LIMIT_RECOVERY: LimitRecovery = LimitRecovery::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[test]
    fn receipts_deduplicate_coalesce_and_detect_conflicts() {
        let store = Arc::new(CommandReceipts::new());
        let calls = Arc::new(AtomicUsize::new(0));

        // 1. Blank / None ids bypass receipt tracking cleanly.
        let r0 = store.check_or_record(None, "c1", "send", || {
            calls.fetch_add(1, Ordering::SeqCst);
            json!({"ok": true, "n": 1})
        });
        assert_eq!(r0["n"], 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // 2. Concurrent duplicate clicks share the single execution and return deduplicated result.
        let (s1, c1) = (store.clone(), calls.clone());
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let g1 = gate.clone();
        let h1 = thread::spawn(move || {
            s1.check_or_record(Some("req-abc"), "c1", "send", || {
                c1.fetch_add(1, Ordering::SeqCst);
                let mut ready = g1.0.lock().unwrap();
                *ready = true;
                g1.1.notify_all();
                thread::sleep(Duration::from_millis(40));
                json!({"ok": true, "agent": "c1", "tag": "first"})
            })
        });
        {
            let mut ready = gate.0.lock().unwrap();
            while !*ready {
                ready = gate.1.wait(ready).unwrap();
            }
        }
        let r_concurrent = store.check_or_record(Some("req-abc"), "c1", "send", || {
            calls.fetch_add(1, Ordering::SeqCst);
            json!({"ok": true, "tag": "should-not-run"})
        });
        let r_first = h1.join().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "concurrent duplicate must not execute twice");
        assert_eq!(r_first["tag"], "first");
        assert_eq!(r_concurrent["tag"], "first");
        assert_eq!(r_concurrent["deduplicated"], true);

        // 3. Reusing the same id on another chat or action fails with a conflict error.
        let wrong_chat = store.check_or_record(Some("req-abc"), "c2", "send", || json!({"ok": true}));
        assert_eq!(wrong_chat["ok"], false);
        assert_eq!(wrong_chat["conflict"], true);

        let wrong_action = store.check_or_record(Some("req-abc"), "c1", "fork", || json!({"ok": true}));
        assert_eq!(wrong_action["ok"], false);
        assert_eq!(wrong_action["conflict"], true);

        // 4. Panic cleans up InFlight so the next retry runs cleanly instead of deadlocking.
        let (s2, c2) = (store.clone(), calls.clone());
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s2.check_or_record(Some("req-panic"), "c1", "send", || panic!("boom"));
        }));
        assert!(panicked.is_err());
        let recovered = store.check_or_record(Some("req-panic"), "c1", "send", || {
            c2.fetch_add(1, Ordering::SeqCst);
            json!({"ok": true, "recovered": true})
        });
        assert_eq!(recovered["recovered"], true);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn effect_lane_orders_per_chat_and_blocks_await_pending() {
        static TEST_LANE: LazyLock<EffectLane> = LazyLock::new(EffectLane::new);
        let order = Arc::new(Mutex::new(Vec::new()));
        let first_done = Arc::new(AtomicBool::new(false));

        let (o1, f1) = (order.clone(), first_done.clone());
        TEST_LANE.enqueue_capture("chat-a", move || {
            thread::sleep(Duration::from_millis(35));
            o1.lock().unwrap().push(1);
            f1.store(true, Ordering::SeqCst);
        });
        let o2 = order.clone();
        TEST_LANE.enqueue_capture("chat-a", move || {
            o2.lock().unwrap().push(2);
        });
        // Different chat executes independently without holding up on chat-a.
        let other_done = Arc::new(AtomicBool::new(false));
        let od = other_done.clone();
        TEST_LANE.enqueue_capture("chat-b", move || {
            od.store(true, Ordering::SeqCst);
        });
        TEST_LANE.await_pending("chat-b");
        assert!(other_done.load(Ordering::SeqCst));
        assert!(!first_done.load(Ordering::SeqCst), "chat-b must not wait on chat-a");

        TEST_LANE.await_pending("chat-a");
        assert_eq!(*order.lock().unwrap(), vec![1, 2]);
        assert!(!TEST_LANE.has_pending("chat-a"));
    }

    #[test]
    fn limit_recovery_arms_takes_due_and_cancels() {
        let rec = LimitRecovery::new();
        let now = 1_000.0;

        assert!(!rec.arm("/proj/a", "lead-1", now - 10.0, now), "past reset ignored");
        assert!(!rec.arm("/proj/a", "lead-1", now + MAX_OVERDUE_ARM_SECS + 1.0, now), "over 24h ignored");
        assert!(rec.arm("/proj/a", "lead-1", now + 60.0, now));
        assert!(rec.arm("/proj/b", "lead-2", now + 300.0, now));

        let delay = rec.next_delay(now).unwrap();
        assert!((delay.as_secs_f64() - (60.0 + RECOVERY_GRACE_SECS)).abs() < 0.01);

        // Before grace period elapses: nothing due.
        assert!(rec.take_due(now + 65.0).is_empty());
        // After grace period elapses: /proj/a pops while /proj/b stays armed.
        let due = rec.take_due(now + 60.0 + RECOVERY_GRACE_SECS + 0.1);
        assert_eq!(due, vec![("/proj/a".to_string(), "lead-1".to_string())]);
        assert!(rec.armed_for("/proj/a").is_none());
        assert!(rec.armed_for("/proj/b").is_some());

        assert!(rec.cancel_for_lead("lead-2"));
        assert!(rec.next_delay(now).is_none());
    }
}
