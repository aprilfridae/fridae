//! Bounded in-memory event bus for SSE and `/api/events` streaming.
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use serde_json::{Map, Value, json};

use super::{Agent, agents, lock_or_recover, shutting};

// ------------------------------------------------------------------- events
/// Bounded event ring buffer the page long-polls, paired with live agent snapshot hydration when `after=0` arrives after eviction.
pub(super) const BUS_CAP: usize = 2_048;
const ERROR_RING_CAP: usize = 64;

/// A bus event, pre-serialized once so every SSE and `/api/events` client writes the same `Arc<str>` bytes
/// without per-client `serde_json` work or retaining duplicate `serde_json::Value` trees in the ring buffer.
#[derive(Clone)]
pub struct BusEvent {
    pub id: usize,
    pub is_terminal: bool,
    pub is_global: bool,
    pub json: Arc<str>,
}

pub(super) fn terminal_kind(kind: &str) -> bool {
    matches!(kind, "done" | "error" | "user" | "ask" | "appcard" | "question")
}

pub(super) struct BusState {
    pub(super) items: VecDeque<BusEvent>,
    pub(super) base_id: usize,
    pub(super) next_id: usize,
    errors: VecDeque<String>,
}

impl BusState {
    pub(super) const fn new() -> Self {
        Self { items: VecDeque::new(), base_id: 0, next_id: 1, errors: VecDeque::new() }
    }

    fn push_event(&mut self, kind: &str, data: Value) {
        let mut ev = match data {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let id = self.next_id;
        self.next_id += 1;
        if kind == "error" {
            if let Some(t) = ev.get("text").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                if self.errors.len() >= ERROR_RING_CAP {
                    self.errors.pop_front();
                }
                self.errors.push_back(t.to_string());
            }
        }
        let is_global = ev.get("agent").is_none_or(Value::is_null);
        ev.insert("kind".into(), Value::String(kind.to_string()));
        ev.insert("id".into(), Value::from(id));
        let json: Arc<str> = match serde_json::to_string(&Value::Object(ev)) { Ok(s) => Arc::from(s), Err(_) => Arc::from("{}") };
        self.items.push_back(BusEvent { id, is_terminal: terminal_kind(kind), is_global, json });
        while self.items.len() > BUS_CAP {
            self.items.pop_front();
            self.base_id += 1;
        }
    }
}

/// Every event for the window goes here with a sequential `id` up to `BUS_CAP` items; `events_after(0, ...)` reconstructs
/// live chats from `AGENTS` + `st.log` when older events have rolled off the ring, plus a `ERROR_RING_CAP` ring of recent error lines.
pub struct Bus {
    pub(super) state: Mutex<BusState>,
    pub(super) cond: Condvar,
}

pub static BUS: Bus = Bus { state: Mutex::new(BusState::new()), cond: Condvar::new() };

impl Bus {
    pub fn put(&self, kind: &str, data: Value) { let _ = self.put_id(kind, data); }

    /// Push a single event onto the bus and return its assigned monotonic sequence id.
    pub fn put_id(&self, kind: &str, data: Value) -> usize {
        let mut state = self.state.lock().unwrap();
        state.push_event(kind, data);
        let id = state.next_id.saturating_sub(1);
        self.cond.notify_all();
        id
    }

    pub fn put_batch(&self, events: Vec<(String, Value)>) {
        if events.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        for (kind, data) in events {
            state.push_event(&kind, data);
        }
        self.cond.notify_all();
    }

    pub fn wake_all(&self) {
        let _state = lock_or_recover(&self.state);
        self.cond.notify_all();
    }

    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.state.lock().unwrap().next_id.saturating_sub(1)
    }

    /// Events after `n`, with their pre-serialized JSON and terminal flag, cloning only `Arc`s.
    pub fn after_events(&self, n: usize, wait: f64) -> Vec<BusEvent> {
        let mut state = self.state.lock().unwrap();
        if !shutting() && state.next_id.saturating_sub(1) <= n && wait > 0.0 {
            state = self.cond.wait_timeout(state, Duration::from_secs_f64(wait.min(60.0))).unwrap().0;
        }
        let start = n.saturating_sub(state.base_id);
        state.items.iter().skip(start).cloned().collect()
    }

    pub fn after(&self, n: usize, wait: f64) -> Vec<Value> {
        self.after_events(n, wait)
            .into_iter()
            .filter_map(|e| serde_json::from_str::<Value>(&e.json).ok())
            .collect()
    }

    pub fn recent_errors(&self) -> Vec<String> { self.state.lock().unwrap().errors.iter().cloned().collect() }
}

/// Long-poll endpoint helper: serves from `BUS` when no required events were evicted, or builds a lossless snapshot
/// from live `AGENTS` + sanitized `st.log` + non-agent ring events so reloads and phones stay in sync indefinitely.
#[cfg(test)]
pub fn events_after(after: usize, wait: f64) -> Vec<Value> {
    events_after_sse(after, wait)
        .into_iter()
        .filter_map(|e| serde_json::from_str::<Value>(&e.json).ok())
        .collect()
}

/// SSE & `/api/events` fetch: the hot in-window path clones only `BusEvent` `Arc<str>` handles (zero JSON
/// serialization); the rare eviction fallback builds the hydration snapshot and serializes each replay event once.
pub fn events_after_sse(after: usize, wait: f64) -> Vec<BusEvent> {
    events_for_page(after, wait, false)
}

/// A page that has just loaded gets the start of a turn that may be minutes old: `busy` says how long it has run.
fn with_elapsed(mut events: Vec<BusEvent>, busy_for: impl Fn(&str) -> Option<f64>) -> Vec<BusEvent> {
    for e in events.iter_mut().filter(|e| e.json.contains(r#""kind":"busy""#)) {
        let Ok(mut val) = serde_json::from_str::<Value>(&e.json) else { continue };
        if let Some(secs) = val["agent"].as_str().and_then(&busy_for) {
            val["elapsed"] = json!(secs);
            e.json = Arc::from(val.to_string());
        }
    }
    events
}

pub fn events_for_page(after: usize, wait: f64, recent: bool) -> Vec<BusEvent> {
    let live = {
        let state = BUS.state.lock().unwrap();
        let last_id = state.next_id.saturating_sub(1);
        let in_window = (state.base_id == 0 || after >= state.base_id) && after <= last_id;
        if in_window && !(recent && after == 0 && state.items.len() > super::history_window::PAGE) {
            drop(state);
            let events = BUS.after_events(after, wait);
            return if after == 0 { with_elapsed(events, |id| super::get(id)?.busy_for()) } else { events };
        }
        drop(state);
        agents()
    };
    replay_after(&BUS, &live, after, wait, recent)
        .into_iter()
        .map(|val| {
            let id = val["id"].as_u64().unwrap_or(0) as usize;
            let is_terminal = val["kind"].as_str().is_some_and(terminal_kind);
            let is_global = val.get("agent").is_none_or(Value::is_null);
            let json: Arc<str> = match serde_json::to_string(&val) { Ok(s) => Arc::from(s), Err(_) => Arc::from("{}") };
            BusEvent { id, is_terminal, is_global, json }
        })
        .collect()
}

#[cfg(test)]
pub(super) fn events_after_with(bus: &Bus, live_agents: &[Arc<Agent>], after: usize, wait: f64) -> Vec<Value> {
    replay_after(bus, live_agents, after, wait, false)
}

fn replay_after(bus: &Bus, live_agents: &[Arc<Agent>], after: usize, wait: f64, recent: bool) -> Vec<Value> {
    let (last_id, globals) = {
        let state = bus.state.lock().unwrap();
        let last_id = state.next_id.saturating_sub(1);
        let in_window = (state.base_id == 0 || after >= state.base_id) && after <= last_id;
        if in_window && !(recent && after == 0 && state.items.len() > super::history_window::PAGE) {
            drop(state);
            return bus.after(after, wait);
        }
        let globals: Vec<Value> = state
            .items
            .iter()
            .filter(|e| e.is_global)
            .filter_map(|e| serde_json::from_str::<Value>(&e.json).ok())
            .collect();
        (last_id, globals)
    };
    let mut ceiling = last_id;
    let mut out: Vec<Value> = Vec::new();
    for agent in live_agents {
        let (events, agent_bus_id) = agent.replay_for_page(recent);
        ceiling = ceiling.max(agent_bus_id);
        out.extend(events);
    }
    out.extend(globals);
    if out.is_empty() {
        return bus.after(last_id, wait);
    }
    let total = out.len();
    let cap = ceiling.max(1);
    let base = cap.saturating_sub(total);
    for (idx, ev) in out.iter_mut().enumerate() {
        let id = if total <= cap { base + idx + 1 } else { ((idx + 1) * cap / total).max(1) };
        if let Some(o) = ev.as_object_mut() {
            o.insert("id".into(), json!(id));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_loads_inside_a_turn_is_told_how_long_it_has_run() {
        let bus = Bus { state: Mutex::new(BusState::new()), cond: Condvar::new() };
        bus.put("busy", json!({"agent": "a", "value": true}));
        bus.put("busy", json!({"agent": "idle", "value": true}));
        bus.put("text", json!({"agent": "a", "text": "\"kind\":\"busy\""}));
        let shown: Vec<Value> = with_elapsed(bus.after_events(0, 0.0), |id| (id == "a").then_some(90.5))
            .iter()
            .map(|e| serde_json::from_str(&e.json).unwrap())
            .collect();
        assert_eq!(shown[0], json!({"agent": "a", "value": true, "kind": "busy", "id": 1, "elapsed": 90.5}));
        assert!(shown[1].get("elapsed").is_none());
        assert!(shown[2].get("elapsed").is_none());
        assert!(bus.after(0, 0.0)[0].get("elapsed").is_none(), "what the ring keeps is not changed");
    }
}
