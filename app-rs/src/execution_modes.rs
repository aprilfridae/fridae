//! Execution Modes Runtime & Unified Dynamic Island Overlay Coordinator.
//!
//! Manages:
//! - Autonomous Background Mode workers (`background-worker` role, inheriting parent project/AI/model/worktree,
//!   streaming live logs to the Dynamic Island, cleaning up on early failures, reporting back without ever
//!   emitting `done` on an actively busy parent chat).
//! - Interactive Computer Use sessions (immediately enabling Skydive `drive` + continuous screen stream,
//!   coordinating continuous voice listening, Pause->Resume `voice_listening = true` restoration,
//!   mid-execution steering, and polite exit / `Esc x 2` cleanup).
//! - Single unified overlay coordinator so Skydive's HUD fade/clear timers never clobber active Island states,
//!   with strict lock ordering (always drop `MODES` lock before querying `skydive`, emitting `BUS`, or syncing OS windows).

use crate::agents::{self, Agent, Ask, BUS, Sender};
use crate::intent_router::{self, ExecutionMode, IntentAction};
use crate::skydive;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::{Mutex, MutexGuard, OnceLock},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const BACKGROUND_WORKER_ROLE: &str = "background-worker";
const MAX_ISLAND_LOGS: usize = 40;
const ALERT_HOLD_MS: u64 = 4200;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IslandLogEntry {
    pub ts_ms: u64,
    pub kind: String, // step | tool | info | warn | error
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackgroundJob {
    pub id: String,
    pub worker_chat_id: String,
    pub parent_chat_id: String,
    pub task_label: String,
    pub status: String, // running | done | error | cancelled
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub current_step: String,
    pub logs: Vec<IslandLogEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct InteractiveSession {
    pub chat_id: String,
    pub task_label: String,
    pub started_at_ms: u64,
    pub paused: bool,
    pub voice_listening: bool,
    pub current_action: String,
    pub last_utterance: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IslandAlert {
    pub kind: String, // success | error | cancelled
    pub title: String,
    pub detail: String,
    pub chat_id: String,
    pub ts_ms: u64,
}

/// Complete serializable snapshot of the Dynamic Island / Execution Mode state.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct IslandSnapshot {
    /// Visual state: `idle` | `background` | `interactive` | `alert` | `skydive`
    pub visual_state: String,
    pub expanded: bool,
    pub chat_id: String,
    pub parent_chat_id: String,
    pub title: String,
    pub subtitle: String,
    pub started_at_ms: u64,
    pub paused: bool,
    pub voice_listening: bool,
    pub active_background_count: usize,
    pub background: Option<BackgroundJob>,
    pub interactive: Option<InteractiveSession>,
    pub alert: Option<IslandAlert>,
    pub logs: Vec<IslandLogEntry>,
}

struct ModeStore {
    backgrounds: Vec<BackgroundJob>,
    interactive: Option<InteractiveSession>,
    alert: Option<IslandAlert>,
    expanded: bool,
    alert_gen: u64,
    next_job_seq: u64,
}

impl Default for ModeStore {
    fn default() -> Self {
        Self {
            backgrounds: Vec::new(),
            interactive: None,
            alert: None,
            expanded: false,
            alert_gen: 0,
            next_job_seq: 1,
        }
    }
}

static MODES: OnceLock<Mutex<ModeStore>> = OnceLock::new();

fn store() -> MutexGuard<'static, ModeStore> {
    lock(MODES.get_or_init(|| Mutex::new(ModeStore::default())))
}

fn clamp_line(raw: &str, max_chars: usize) -> String {
    let single = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, ch) in single.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// Build an `IslandSnapshot` from `ModeStore` alone (never calls `skydive` while holding `MODES`).
fn snapshot_from_modes(st: &ModeStore) -> IslandSnapshot {
    let active_bg: Vec<&BackgroundJob> = st.backgrounds.iter().filter(|j| j.status == "running").collect();
    let active_bg_count = active_bg.len();
    let primary_bg = active_bg.last().copied().cloned();

    // Priority: Active Interactive > Active Background > Active Completion/Alert > Idle
    if let Some(inter) = &st.interactive {
        let subtitle = if inter.paused {
            "Paused".to_string()
        } else if !inter.current_action.is_empty() {
            inter.current_action.clone()
        } else if inter.voice_listening {
            "Listening…".to_string()
        } else {
            "Computer use active".to_string()
        };
        return IslandSnapshot {
            visual_state: "interactive".into(),
            expanded: st.expanded,
            chat_id: inter.chat_id.clone(),
            parent_chat_id: inter.chat_id.clone(),
            title: inter.task_label.clone(),
            subtitle,
            started_at_ms: inter.started_at_ms,
            paused: inter.paused,
            voice_listening: inter.voice_listening,
            active_background_count: active_bg_count,
            background: primary_bg,
            interactive: Some(inter.clone()),
            alert: st.alert.clone(),
            logs: st
                .backgrounds
                .last()
                .map(|b| b.logs.clone())
                .unwrap_or_default(),
        };
    }

    if let Some(bg) = primary_bg {
        return IslandSnapshot {
            visual_state: "background".into(),
            expanded: st.expanded,
            chat_id: bg.worker_chat_id.clone(),
            parent_chat_id: bg.parent_chat_id.clone(),
            title: bg.task_label.clone(),
            subtitle: if bg.current_step.is_empty() {
                "Working in background…".into()
            } else {
                bg.current_step.clone()
            },
            started_at_ms: bg.started_at_ms,
            paused: false,
            voice_listening: false,
            active_background_count: active_bg_count,
            logs: bg.logs.clone(),
            background: Some(bg),
            interactive: None,
            alert: st.alert.clone(),
        };
    }

    if let Some(al) = &st.alert {
        return IslandSnapshot {
            visual_state: "alert".into(),
            expanded: false,
            chat_id: al.chat_id.clone(),
            parent_chat_id: al.chat_id.clone(),
            title: al.title.clone(),
            subtitle: al.detail.clone(),
            started_at_ms: al.ts_ms,
            paused: false,
            voice_listening: false,
            active_background_count: 0,
            background: st.backgrounds.last().cloned(),
            interactive: None,
            alert: Some(al.clone()),
            logs: st
                .backgrounds
                .last()
                .map(|b| b.logs.clone())
                .unwrap_or_default(),
        };
    }

    IslandSnapshot {
        visual_state: "idle".into(),
        expanded: false,
        chat_id: String::new(),
        parent_chat_id: String::new(),
        title: String::new(),
        subtitle: String::new(),
        started_at_ms: 0,
        paused: false,
        voice_listening: false,
        active_background_count: 0,
        background: None,
        interactive: None,
        alert: None,
        logs: Vec::new(),
    }
}

/// Merge `execution_modes` snapshot with `skydive` HUD/Guide state WITHOUT ever nesting locks.
/// 1. Acquire `MODES`, clone snapshot, drop `MODES`.
/// 2. Query `skydive::overlay_snapshot()`, drop `skydive` lock.
/// 3. Decide unified overlay geometry + visibility.
pub fn island_snapshot() -> IslandSnapshot {
    let mut snap = {
        let st = store();
        snapshot_from_modes(&st)
    };
    if snap.visual_state == "idle" {
        let (hud, _guide_active) = skydive::overlay_snapshot();
        if matches!(hud.phase.as_str(), "acting" | "paused" | "listening" | "done") {
            snap.visual_state = if hud.phase == "done" { "alert".into() } else { "skydive".into() };
            snap.chat_id = hud.chat_id;
            snap.title = if hud.label.is_empty() { "Computer use".into() } else { hud.label };
            snap.subtitle = if hud.phase == "paused" {
                hud.paused_reason
            } else {
                hud.mode
            };
            snap.paused = hud.phase == "paused";
            snap.voice_listening = hud.phase == "listening";
            if snap.visual_state == "alert" {
                snap.alert = Some(IslandAlert {
                    kind: "success".into(),
                    title: snap.title.clone(),
                    detail: hud.took_ms.map(|ms| format!("{ms} ms")).unwrap_or_default(),
                    chat_id: snap.chat_id.clone(),
                    ts_ms: now_ms(),
                });
            }
        }
    }
    snap
}

/// Compute unified overlay window state cleanly (lock-order-safe).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedOverlayPlan {
    pub show_guide_fullscreen: bool,
    pub show_island: bool,
    pub island_interactive_mouse: bool,
    pub island_expanded: bool,
    pub island_visual_state: String,
}

pub fn compute_overlay_plan(snap: &IslandSnapshot, guide_active: bool) -> UnifiedOverlayPlan {
    let show_island = snap.visual_state != "idle";
    let interactive_mouse = matches!(
        snap.visual_state.as_str(),
        "background" | "interactive" | "alert" | "skydive"
    );
    UnifiedOverlayPlan {
        show_guide_fullscreen: guide_active,
        show_island,
        island_interactive_mouse: interactive_mouse,
        island_expanded: snap.expanded || snap.visual_state == "interactive",
        island_visual_state: snap.visual_state.clone(),
    }
}

/// Single unified overlay sync entrypoint — safe to call from both `execution_modes` and `skydive`.
/// Always called with NO `MODES` or `skydive` locks held.
pub fn sync_unified_overlay() {
    let snap = island_snapshot();
    let (_hud, guide_active) = skydive::overlay_snapshot();
    let plan = compute_overlay_plan(&snap, guide_active);
    #[cfg(feature = "window")]
    {
        crate::window::sync_skydive_overlay(plan.show_guide_fullscreen, plan.show_guide_fullscreen);
        crate::window::sync_island_overlay(
            plan.show_island,
            plan.island_expanded,
            plan.island_interactive_mouse,
            snap.visual_state.clone(),
        );
    }
    #[cfg(not(feature = "window"))]
    let _ = plan;
}

fn emit_island_and_sync(snap: IslandSnapshot) {
    BUS.put("island", json!(snap));
    sync_unified_overlay();
}

/// Lightweight audio level update (8 Hz from mic) -> emits `island_audio` BUS event ONLY,
/// never calling AppKit/window geometry sync!
pub fn emit_audio_level(level: f32) {
    let clamped = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
    BUS.put("island_audio", json!({ "level": clamped }));
}

fn schedule_alert_clear(alert_gen: u64) {
    #[cfg(not(test))]
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(ALERT_HOLD_MS));
        let next = {
            let mut st = store();
            if st.alert_gen == alert_gen {
                st.alert = None;
                Some(snapshot_from_modes(&st))
            } else {
                None
            }
        };
        if let Some(snap) = next {
            emit_island_and_sync(snap);
        }
    });
    #[cfg(test)]
    let _ = alert_gen;
}

pub fn is_interactive_for(chat_id: &str) -> bool {
    if chat_id.is_empty() {
        return false;
    }
    store()
        .interactive
        .as_ref()
        .is_some_and(|i| i.chat_id == chat_id)
}

pub fn has_active_interactive() -> bool {
    store().interactive.is_some()
}

/// Result of intercepting a user prompt on `/api/send`.
#[derive(Clone)]
pub enum SendIntercept {
    /// Proceed with standard `agent.ask`, optionally injecting a mode directive & steering flag.
    Proceed {
        text: String,
        ask: Ask,
        routed: Option<&'static str>,
    },
    /// Prompt was handled directly (spawned background worker OR exited interactive session).
    Handled {
        response: Value,
    },
}

/// Inspect a conversational user prompt on `/api/send` and route Autonomous Background /
/// Interactive Computer Use / polite exits seamlessly without requiring slash commands.
pub fn intercept_send(parent: &std::sync::Arc<Agent>, raw_text: &str, base_ask: &Ask) -> SendIntercept {
    let active_here = is_interactive_for(&parent.id);
    let cls = intent_router::classify(raw_text, active_here);

    match cls.action {
        IntentAction::Standard => SendIntercept::Proceed {
            text: raw_text.to_string(),
            ask: base_ask.clone(),
            routed: None,
        },
        IntentAction::ExitInteractive => {
            stop_interactive(Some(&parent.id), "Computer use ended", "success");
            // Post a quiet confirmation on the chat (without emitting `done` if busy).
            if !parent.busy() {
                parent.put("user", json!({"text": raw_text, "from": "you"}));
                parent.put("text", json!({"text": "Stopped interactive computer use and closed the screen stream."}));
                parent.put("done", json!({}));
            }
            SendIntercept::Handled {
                response: json!({
                    "ok": true,
                    "routed": "exit_interactive",
                    "mode": "standard",
                    "action": "exit_interactive",
                }),
            }
        }
        IntentAction::StartBackground => {
            let task = if cls.task.is_empty() { raw_text.to_string() } else { cls.task.clone() };
            let label = cls.task_label.clone();
            match start_background_worker(parent, &task, &label, base_ask) {
                Ok(worker_id) => SendIntercept::Handled {
                    response: json!({
                        "ok": true,
                        "routed": "background",
                        "mode": "autonomous_background",
                        "worker_chat_id": worker_id,
                        "task_label": label,
                    }),
                },
                Err(why) => {
                    // Fallback: run directly on parent if worker spawn fails (e.g. slot cap).
                    let directive = intent_router::mode_directive(ExecutionMode::AutonomousBackground).unwrap_or("");
                    let mut ask = base_ask.clone();
                    ask.autopilot = true;
                    ask.full = true;
                    let text = format!("{directive}\n\n{raw_text}\n\n(Note: {why})");
                    SendIntercept::Proceed {
                        text,
                        ask,
                        routed: Some("background_fallback"),
                    }
                }
            }
        }
        IntentAction::StartInteractive => {
            start_interactive(&parent.id, &cls.task_label, raw_text);
            let directive = intent_router::mode_directive(ExecutionMode::InteractiveComputerUse).unwrap_or("");
            let mut ask = base_ask.clone();
            ask.full = true;
            if parent.busy() {
                ask.steer = Some(true);
            }
            SendIntercept::Proceed {
                text: format!("{directive}\n\n{raw_text}"),
                ask,
                routed: Some("interactive"),
            }
        }
        IntentAction::SteerInteractive => {
            note_interactive_utterance(&parent.id, raw_text);
            let mut ask = base_ask.clone();
            ask.full = true;
            if parent.busy() {
                ask.steer = Some(true);
            }
            SendIntercept::Proceed {
                text: raw_text.to_string(),
                ask,
                routed: Some("interactive_steer"),
            }
        }
    }
}

/// Spawn a non-blocking Autonomous Background Worker (`background-worker` role) inheriting
/// parent's project, AI, model, effort, and worktree, and launch it with `autopilot: true`.
pub fn start_background_worker(
    parent: &std::sync::Arc<Agent>,
    task: &str,
    task_label: &str,
    base_ask: &Ask,
) -> Result<String, String> {
    let model = base_ask.model.clone().or_else(|| parent.model());
    let worker = agents::spawn_background_worker(parent, task_label, model.clone())
        .ok_or_else(|| "Could not spawn background worker right now.".to_string())?;
    let worker_id = worker.id.clone();

    let started_at_ms = now_ms();
    let snap = {
        let mut st = store();
        let job_id = format!("bg-{}", st.next_job_seq);
        st.next_job_seq += 1;
        st.alert = None;
        let mut logs = Vec::new();
        logs.push(IslandLogEntry {
            ts_ms: started_at_ms,
            kind: "info".into(),
            text: format!("Started autonomously: {}", clamp_line(task_label, 64)),
        });
        st.backgrounds.push(BackgroundJob {
            id: job_id,
            worker_chat_id: worker_id.clone(),
            parent_chat_id: parent.id.clone(),
            task_label: clamp_line(task_label, 48),
            status: "running".into(),
            started_at_ms,
            finished_at_ms: None,
            current_step: "Starting background worker…".into(),
            logs,
        });
        // Keep last 12 background records total
        if st.backgrounds.len() > 12 {
            let drop_n = st.backgrounds.len() - 12;
            st.backgrounds.drain(0..drop_n);
        }
        snapshot_from_modes(&st)
    };
    emit_island_and_sync(snap);

    // Acknowledge on parent chat without blocking it and NEVER emitting `done` if parent is busy!
    parent.put("user", json!({"text": task, "from": "you"}));
    parent.put(
        "text",
        json!({
            "text": format!("Running **{}** autonomously in the background (`{}`). I'll report back here when it finishes — you can keep chatting.", clamp_line(task_label, 60), worker_id),
        }),
    );
    if !parent.busy() {
        parent.put("done", json!({}));
    }

    let directive = intent_router::mode_directive(ExecutionMode::AutonomousBackground).unwrap_or("");
    let worker_prompt = format!("{directive}\n\n{task}");
    let worker_ask = Ask {
        autopilot: true,
        full: true,
        model,
        effort: base_ask.effort.clone(),
        attachments: base_ask.attachments.clone(),
        from: Sender::You,
        ..Ask::default()
    };
    let w_clone = worker.clone();
    thread::spawn(move || {
        w_clone.ask(&worker_prompt, &worker_ask);
    });

    Ok(worker_id)
}

/// Start Interactive Computer Use Mode on `chat_id`: enables Skydive `drive` + continuous stream
/// and activates the Dynamic Island listening state.
pub fn start_interactive(chat_id: &str, task_label: &str, utterance: &str) {
    // 1. Update MODES state first, drop lock before calling `skydive`!
    let snap = {
        let mut st = store();
        st.alert = None;
        st.interactive = Some(InteractiveSession {
            chat_id: chat_id.to_string(),
            task_label: clamp_line(task_label, 48),
            started_at_ms: now_ms(),
            paused: false,
            voice_listening: true,
            current_action: clamp_line(task_label, 64),
            last_utterance: clamp_line(utterance, 120),
        });
        snapshot_from_modes(&st)
    };
    // 2. Enable Skydive in `drive` mode + start continuous change-gated screen stream (lock-free from MODES!)
    let _ = skydive::api_config(&json!({
        "chat": chat_id,
        "enabled": true,
        "mode": "drive",
    }));
    skydive::ensure_stream_for(chat_id);
    // 3. Broadcast unified Island state + sync OS overlay
    emit_island_and_sync(snap);
}

pub fn note_interactive_utterance(chat_id: &str, utterance: &str) {
    let snap = {
        let mut st = store();
        let Some(inter) = st.interactive.as_mut().filter(|i| i.chat_id == chat_id) else {
            return;
        };
        inter.last_utterance = clamp_line(utterance, 120);
        inter.current_action = clamp_line(utterance, 64);
        inter.paused = false;
        inter.voice_listening = true;
        snapshot_from_modes(&st)
    };
    emit_island_and_sync(snap);
}

/// Pause interactive computer use (pauses Skydive + stops active voice listening without ending the session).
pub fn pause_interactive(reason: &str) {
    let chat_id = {
        let mut st = store();
        let Some(inter) = st.interactive.as_mut() else {
            return;
        };
        inter.paused = true;
        inter.voice_listening = false;
        if !reason.is_empty() {
            inter.current_action = clamp_line(reason, 64);
        }
        let cid = inter.chat_id.clone();
        (cid, snapshot_from_modes(&st))
    };
    // Drop MODES lock before touching skydive or agents!
    skydive::pause_now(if reason.is_empty() { "Paused by user" } else { reason });
    if let Some(a) = agents::get(&chat_id.0)
        && a.busy()
    {
        a.stop();
    }
    emit_island_and_sync(chat_id.1);
}

/// Resume interactive computer use: explicitly restores `paused = false` AND `voice_listening = true`.
pub fn resume_interactive() {
    let res = {
        let mut st = store();
        let Some(inter) = st.interactive.as_mut() else {
            return;
        };
        inter.paused = false;
        inter.voice_listening = true;
        inter.current_action = "Listening…".into();
        (inter.chat_id.clone(), snapshot_from_modes(&st))
    };
    // Drop MODES lock before calling skydive!
    skydive::resume_now();
    skydive::ensure_stream_for(&res.0);
    emit_island_and_sync(res.1);
}

/// Stop Interactive Computer Use cleanly: disables Skydive + stops the 1 fps stream +
/// transitions Island to brief completion/cancelled alert before collapsing into the notch.
pub fn stop_interactive(chat_filter: Option<&str>, title: &str, alert_kind: &str) {
    let ended = {
        let mut st = store();
        let matches = st
            .interactive
            .as_ref()
            .is_some_and(|i| chat_filter.is_none_or(|c| c.is_empty() || i.chat_id == c));
        if !matches {
            return;
        }
        let old = st.interactive.take().unwrap();
        st.expanded = false;
        st.alert_gen = st.alert_gen.wrapping_add(1);
        let gen_id = st.alert_gen;
        st.alert = Some(IslandAlert {
            kind: alert_kind.into(),
            title: title.into(),
            detail: old.task_label.clone(),
            chat_id: old.chat_id.clone(),
            ts_ms: now_ms(),
        });
        (old.chat_id, gen_id, snapshot_from_modes(&st))
    };

    // Drop MODES lock before disabling Skydive & stopping stream!
    let _ = skydive::api_config(&json!({
        "chat": ended.0,
        "enabled": false,
        "live_video": false,
    }));
    skydive::stop_stream_if_chat(&ended.0);
    skydive::clear_guide();
    if let Some(a) = agents::get(&ended.0)
        && a.busy()
    {
        a.stop();
    }
    emit_island_and_sync(ended.2);
    schedule_alert_clear(ended.1);
}

/// Hook called by `skydive::stop_now` (e.g. `Esc × 2` killswitch or Skydive Stop button)
/// AFTER `skydive` drops its own mutex. Ends any active Interactive Computer Use session cleanly.
pub fn on_skydive_stopped(reason: &str) {
    let ended = {
        let mut st = store();
        let Some(old) = st.interactive.take() else {
            return;
        };
        st.expanded = false;
        st.alert_gen = st.alert_gen.wrapping_add(1);
        let gen_id = st.alert_gen;
        st.alert = Some(IslandAlert {
            kind: "cancelled".into(),
            title: if reason.is_empty() { "Computer use stopped".into() } else { clamp_line(reason, 48) },
            detail: old.task_label.clone(),
            chat_id: old.chat_id.clone(),
            ts_ms: now_ms(),
        });
        (old.chat_id, gen_id, snapshot_from_modes(&st))
    };

    // Disable Skydive on that chat and stop the 1 fps stream cleanly (no recursion into stop_now).
    let _ = skydive::api_config(&json!({
        "chat": ended.0,
        "enabled": false,
        "live_video": false,
    }));
    skydive::stop_stream_if_chat(&ended.0);
    emit_island_and_sync(ended.2);
    schedule_alert_clear(ended.1);
}

/// Stream live tool/step activity from an active background worker or interactive chat into the Island.
pub fn on_agent_activity(agent_id: &str, kind: &str, label: &str) {
    let clean = clamp_line(label, 96);
    if clean.is_empty() {
        return;
    }
    let snap = {
        let mut st = store();
        let mut touched = false;
        if let Some(job) = st
            .backgrounds
            .iter_mut()
            .rev()
            .find(|j| j.worker_chat_id == agent_id && j.status == "running")
        {
            job.current_step = clean.clone();
            job.logs.push(IslandLogEntry {
                ts_ms: now_ms(),
                kind: kind.into(),
                text: clean.clone(),
            });
            if job.logs.len() > MAX_ISLAND_LOGS {
                let drop_n = job.logs.len() - MAX_ISLAND_LOGS;
                job.logs.drain(0..drop_n);
            }
            touched = true;
        }
        if let Some(inter) = st.interactive.as_mut().filter(|i| i.chat_id == agent_id && !i.paused) {
            inter.current_action = clean;
            touched = true;
        }
        if !touched {
            return;
        }
        snapshot_from_modes(&st)
    };
    emit_island_and_sync(snap);
}

/// Called from `Agent::after_turn` when a background worker completes a turn.
/// Only finalizes the background job when `has_more_turns == false` (no queued/autopilot carry-on).
pub fn on_worker_turn_ended(agent_id: &str, stopped: bool, failed: bool, reply: &str, has_more_turns: bool) {
    if has_more_turns {
        return;
    }
    finalize_background_job(agent_id, stopped, failed, reply);
}

/// Called from `Agent::stopped_before_start` and `Agent::ended_early` so early startup failures
/// ALWAYS clean up the background worker state and notify the parent chat cleanly.
pub fn on_worker_ended_early(agent_id: &str, reason: &str, stopped: bool) {
    finalize_background_job(agent_id, stopped, !stopped, reason);
}

fn finalize_background_job(agent_id: &str, stopped: bool, failed: bool, summary_raw: &str) {
    let done_info = {
        let mut st = store();
        let Some(job) = st
            .backgrounds
            .iter_mut()
            .rev()
            .find(|j| j.worker_chat_id == agent_id && j.status == "running")
        else {
            return;
        };
        let status = if stopped {
            "cancelled"
        } else if failed {
            "error"
        } else {
            "done"
        };
        job.status = status.into();
        job.finished_at_ms = Some(now_ms());
        let short_summary = clamp_line(
            if summary_raw.trim().is_empty() {
                match status {
                    "cancelled" => "Cancelled before finishing.",
                    "error" => "Stopped with an error.",
                    _ => "Completed.",
                }
            } else {
                summary_raw
            },
            140,
        );
        job.current_step = short_summary.clone();
        job.logs.push(IslandLogEntry {
            ts_ms: now_ms(),
            kind: if failed { "error" } else { "info" }.into(),
            text: short_summary.clone(),
        });
        if job.logs.len() > MAX_ISLAND_LOGS {
            let drop_n = job.logs.len() - MAX_ISLAND_LOGS;
            job.logs.drain(0..drop_n);
        }
        let parent_id = job.parent_chat_id.clone();
        let task_label = job.task_label.clone();
        let worker_id = job.worker_chat_id.clone();
        st.expanded = false;
        st.alert_gen = st.alert_gen.wrapping_add(1);
        let gen_id = st.alert_gen;
        st.alert = Some(IslandAlert {
            kind: match status {
                "cancelled" => "cancelled",
                "error" => "error",
                _ => "success",
            }
            .into(),
            title: match status {
                "cancelled" => format!("Cancelled: {task_label}"),
                "error" => format!("Failed: {task_label}"),
                _ => format!("Done: {task_label}"),
            },
            detail: short_summary.clone(),
            chat_id: parent_id.clone(),
            ts_ms: now_ms(),
        });
        (parent_id, worker_id, task_label, status.to_string(), gen_id, snapshot_from_modes(&st))
    };

    let (parent_id, worker_id, task_label, status, gen_id, snap) = done_info;
    emit_island_and_sync(snap);
    schedule_alert_clear(gen_id);

    // Report concise summary back to parent chat — NEVER emit `done` on parent while parent is actively mid-turn!
    if let Some(parent) = agents::get(&parent_id) {
        let clean_reply = summary_raw.trim();
        let body = if clean_reply.is_empty() {
            match status.as_str() {
                "cancelled" => format!("**Background task cancelled:** {task_label} (`{worker_id}`)."),
                "error" => format!("**Background task failed:** {task_label} (`{worker_id}`)."),
                _ => format!("**Background task complete:** {task_label} (`{worker_id}`)."),
            }
        } else {
            let trimmed: String = clean_reply.chars().take(1600).collect();
            match status.as_str() {
                "cancelled" => format!("**Background task cancelled ({task_label}):**\n\n{trimmed}"),
                "error" => format!("**Background task failed ({task_label}):**\n\n{trimmed}"),
                _ => format!("**Background task complete ({task_label}):**\n\n{trimmed}"),
            }
        };
        parent.put("text", json!({ "text": body, "from": "app" }));
        // Crucial invariant: never emit `done` on parent chat while parent is actively mid-turn!
        if !parent.busy() {
            parent.put("done", json!({}));
        }
    }
}

/// Cancel an active background worker (from Dynamic Island Cancel button or API).
pub fn cancel_background(worker_chat_id: Option<&str>) {
    let target_worker = {
        let st = store();
        st.backgrounds
            .iter()
            .rev()
            .find(|j| {
                j.status == "running"
                    && worker_chat_id.is_none_or(|id| id.is_empty() || j.worker_chat_id == id)
            })
            .map(|j| j.worker_chat_id.clone())
    };
    let Some(wid) = target_worker else { return };
    if let Some(worker) = agents::get(&wid) {
        worker.stop_with_helpers();
    }
    finalize_background_job(&wid, true, false, "Cancelled from Dynamic Island.");
}

/// Set Dynamic Island expanded state (hover/click drawer toggle).
pub fn set_expanded(expanded: bool) {
    let snap = {
        let mut st = store();
        if st.expanded == expanded {
            return;
        }
        st.expanded = expanded;
        snapshot_from_modes(&st)
    };
    emit_island_and_sync(snap);
}

/// Dismiss completion/alert banner early.
pub fn dismiss_alert() {
    let snap = {
        let mut st = store();
        st.alert = None;
        st.expanded = false;
        snapshot_from_modes(&st)
    };
    emit_island_and_sync(snap);
}

/// `GET /api/execution-mode` handler.
pub fn api_get() -> Value {
    let snap = island_snapshot();
    #[cfg(all(feature = "window", target_os = "macos"))]
    let notch = crate::macos_island::notch_geometry_json();
    #[cfg(not(all(feature = "window", target_os = "macos")))]
    let notch = json!({ "has_notch": false, "notch_w": 0.0, "notch_h": 0.0 });
    json!({
        "ok": true,
        "island": snap,
        "notch": notch,
    })
}

/// `POST /api/execution-mode/control` handler.
pub fn api_control(body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("");
    let chat = body["chat"].as_str().filter(|s| !s.is_empty());
    let reason = body["reason"].as_str().unwrap_or("");
    match action {
        "pause" => {
            pause_interactive(reason);
            json!({ "ok": true, "island": island_snapshot() })
        }
        "resume" => {
            resume_interactive();
            json!({ "ok": true, "island": island_snapshot() })
        }
        "stop" => {
            stop_interactive(chat, if reason.is_empty() { "Computer use stopped" } else { reason }, "cancelled");
            json!({ "ok": true, "island": island_snapshot() })
        }
        "cancel_background" => {
            cancel_background(chat);
            json!({ "ok": true, "island": island_snapshot() })
        }
        "expand" | "hover" => {
            let expanded = body["expanded"].as_bool().unwrap_or(false);
            set_expanded(expanded);
            json!({ "ok": true, "island": island_snapshot() })
        }
        "dismiss" => {
            dismiss_alert();
            json!({ "ok": true, "island": island_snapshot() })
        }
        "open_chat" => {
            if let Some(cid) = chat {
                BUS.put("alert_open", json!({ "chat": cid }));
                #[cfg(feature = "window")]
                crate::window::focus_main_window();
            }
            json!({ "ok": true })
        }
        "start_interactive" => {
            let cid = chat.unwrap_or("");
            if cid.is_empty() {
                return json!({ "ok": false, "error": "Missing chat id." });
            }
            let label = body["label"].as_str().unwrap_or("Interactive computer use");
            start_interactive(cid, label, label);
            json!({ "ok": true, "island": island_snapshot() })
        }
        _ => json!({ "ok": false, "error": "Unknown execution-mode control action." }),
    }
}

/// `POST /api/island/audio` handler (lightweight BUS-only audio level for waveform).
pub fn api_audio(body: &Value) -> Value {
    let level = body["level"].as_f64().unwrap_or(0.0) as f32;
    emit_audio_level(level);
    json!({ "ok": true })
}

#[cfg(test)]
pub fn reset_for_test() {
    let mut st = store();
    *st = ModeStore::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_GUARD: Mutex<()> = Mutex::new(());

    #[test]
    fn pause_and_resume_restores_voice_listening() {
        let _g = lock(&TEST_GUARD);
        reset_for_test();

        start_interactive("chat-inter-1", "Book flight", "use my computer to book a flight");
        let s1 = island_snapshot();
        assert_eq!(s1.visual_state, "interactive");
        assert!(!s1.paused);
        assert!(s1.voice_listening);

        pause_interactive("User said stop");
        let s2 = island_snapshot();
        assert_eq!(s2.visual_state, "interactive");
        assert!(s2.paused);
        assert!(!s2.voice_listening);

        resume_interactive();
        let s3 = island_snapshot();
        assert_eq!(s3.visual_state, "interactive");
        assert!(!s3.paused);
        assert!(s3.voice_listening, "Resume must restore voice_listening = true");

        stop_interactive(Some("chat-inter-1"), "Computer use ended", "success");
        let s4 = island_snapshot();
        assert_eq!(s4.visual_state, "alert");
        assert!(!has_active_interactive());
        reset_for_test();
    }

    #[test]
    fn skydive_hud_clear_never_clobbers_active_island() {
        let _g = lock(&TEST_GUARD);
        reset_for_test();

        {
            let mut st = store();
            st.backgrounds.push(BackgroundJob {
                id: "bg-1".into(),
                worker_chat_id: "worker-1".into(),
                parent_chat_id: "parent-1".into(),
                task_label: "Clean up tests".into(),
                status: "running".into(),
                started_at_ms: now_ms(),
                finished_at_ms: None,
                current_step: "Running cargo test".into(),
                logs: Vec::new(),
            });
        }
        // Simulate Skydive clearing its HUD
        skydive::clear_hud_for_chat("other-chat");
        let snap = island_snapshot();
        assert_eq!(snap.visual_state, "background");
        let plan = compute_overlay_plan(&snap, false);
        assert!(plan.show_island, "Active background Island must stay visible when Skydive HUD is idle");
        assert!(!plan.show_guide_fullscreen);

        // Simulate early failure cleanup
        on_worker_ended_early("worker-1", "CLI failed to start", false);
        let snap2 = island_snapshot();
        assert_eq!(snap2.visual_state, "alert");
        assert_eq!(snap2.active_background_count, 0);
        assert_eq!(snap2.alert.as_ref().map(|a| a.kind.as_str()), Some("error"));

        reset_for_test();
    }

    #[test]
    fn skydive_stop_also_ends_interactive_session() {
        let _g = lock(&TEST_GUARD);
        reset_for_test();

        start_interactive("chat-esc-1", "Edit deck", "use my computer to edit slides");
        assert!(is_interactive_for("chat-esc-1"));
        skydive::stop_now("Stopped (Esc × 2)");
        assert!(!is_interactive_for("chat-esc-1"), "Esc x 2 / skydive stop must end active Interactive session");
        let snap = island_snapshot();
        assert_eq!(snap.visual_state, "alert");
        assert_eq!(snap.alert.as_ref().map(|a| a.kind.as_str()), Some("cancelled"));

        reset_for_test();
    }
}
