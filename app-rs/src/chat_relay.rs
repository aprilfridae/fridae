//! Hub-and-spoke cross-computer chat streaming & command relay.
//!
//! Mirrors Fridae's server-authoritative memory design: every paired desktop computer continuously
//! streams its chat metadata and incremental message deltas up to the always-on server
//! (`POST /api/chat-relay/push`), and holds an outbound long-poll (`GET /api/chat-relay/poll`) so
//! agents running on the server OR on any other paired computer can list, read, message, wait for,
//! launch, or interrupt chats across computers — even behind NAT or without inbound ports.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
#[cfg(test)]
use std::fs;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{
    agents::{self, Agent, Ask, Sender},
    app_mcp::{access, chat_link, project_id, run_id},
    memory::{encode_query_component, local_node_id, now_ms, sync as mem_sync},
    paths, remote_common as rc, store_util,
};

pub const SEP: char = '~';
const RELAY_DIR: &str = "chat-relay";
const MACHINES_FILE: &str = "machines.json";
const MAX_EVENTS_PER_CHAT: usize = 200;
const MAX_CHATS_PER_MACHINE: usize = 60;
const MAX_SAVED_STREAMED: usize = 25;
const ONLINE_GRACE_MS: u64 = 75_000;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
const PERSIST_MIN_INTERVAL: Duration = Duration::from_secs(2);
#[cfg(all(feature = "window", not(test)))]
const STREAM_DEBOUNCE: Duration = Duration::from_millis(250);
#[cfg(all(feature = "window", not(test)))]
const STREAM_HEARTBEAT: Duration = Duration::from_secs(25);
const READ_BUDGET: usize = 30_000;

/// Splits a remote-qualified chat id `<machine_id>~<chat_id>` into `(machine_id, raw_chat_id)`.
pub fn split_qualified(id: &str) -> Option<(&str, &str)> {
    let (m, c) = id.trim().split_once(SEP)?;
    let c = c.trim();
    (machine_id_ok(m) && !c.is_empty()).then_some((m, c))
}

/// Joins a machine id and a raw chat id into `<machine_id>~<chat_id>`.
pub fn qualify(machine_id: &str, chat_id: &str) -> String { format!("{machine_id}{SEP}{chat_id}") }
pub fn machine_id_ok(id: &str) -> bool { rc::id_ok(id) }
fn clean_name(raw: &str, fallback: &str) -> String { rc::clean_text(raw, 80, fallback) }
fn err(code: &str, msg: impl Into<String>) -> (String, String) { (code.into(), msg.into()) }
fn u64_usize(v: &Value, k: &str) -> Option<usize> { v[k].as_u64().map(|n| n as usize) }

pub fn local_machine_name() -> String {
    clean_name(rc::identity()["name"].as_str().unwrap_or(""), &local_node_id())
}

fn sanitize_event(ev: &Value) -> Option<Value> {
    let kind = ev["kind"].as_str()?;
    let mut v = ev.clone();
    crate::app_mcp::keys::global().redact_value(&mut v);
    if matches!(kind, "appcard" | "appcard_done") && let Some(obj) = v.as_object_mut() {
        obj.remove("card");
    }
    Some(v)
}

fn sanitize_events(v: &Value) -> Vec<Value> {
    v.as_array().into_iter().flatten().filter_map(sanitize_event).collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct StreamedChat {
    pub chat_id: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub title: String,
    pub status: String,
    pub latest_run_id: Option<String>,
    pub ai: String,
    pub model: Option<String>,
    pub runtime_mode: String,
    pub interaction_mode: String,
    pub parent_chat_id: Option<String>,
    pub subagent: bool,
    pub updated_at: f64,
    pub closed: bool,
    pub total_events: usize,
    pub base_position: usize,
    pub events: Vec<Value>,
}

impl StreamedChat {
    fn new(chat_id: String) -> Self {
        Self {
            chat_id, project_id: None, project_name: None, title: "Chat".into(), status: "idle".into(),
            latest_run_id: None, ai: "claude".into(), model: None, runtime_mode: "full-access".into(),
            interaction_mode: "default".into(), parent_chat_id: None, subagent: false, updated_at: 0.0,
            closed: false, total_events: 0, base_position: 0, events: Vec::new(),
        }
    }

    fn apply_meta(&mut self, v: &Value) {
        let opt = |k: &str| v[k].as_str().map(str::to_string);
        (self.project_id, self.project_name, self.latest_run_id, self.model, self.parent_chat_id) =
            (opt("project_id"), opt("project_name"), opt("latest_run_id"), opt("model"), opt("parent_chat_id"));
        self.title = clean_name(v["title"].as_str().unwrap_or(&self.title), "Chat");
        self.closed = v["closed"].as_bool().unwrap_or(false);
        self.status = match v["status"].as_str() {
            Some(s @ ("working" | "idle" | "closed")) => s.into(),
            _ => if self.closed { "closed" } else { "idle" }.into(),
        };
        if let Some(ai) = v["ai"].as_str() {
            self.ai = ai.into();
        }
        // every chat runs Full auto (agents::full_auto), whatever an older computer reports
        self.runtime_mode = "full-access".into();
        self.interaction_mode = v["interaction_mode"].as_str().unwrap_or("default").into();
        self.subagent = v["subagent"].as_bool().unwrap_or(false);
        self.updated_at = v["updated_at"].as_f64().unwrap_or(self.updated_at);
    }

    fn to_json(&self) -> Value { json!(self) }

    fn from_json(v: &Value) -> Option<Self> {
        let chat_id = paths::base_name(v["chat_id"].as_str()?);
        if chat_id.is_empty() {
            return None;
        }
        let mut sc = Self::new(chat_id);
        sc.apply_meta(v);
        sc.events = sanitize_events(&v["events"]);
        sc.total_events = u64_usize(v, "total_events").unwrap_or(sc.events.len());
        sc.base_position = u64_usize(v, "base_position").unwrap_or_else(|| sc.total_events.saturating_sub(sc.events.len()));
        Some(sc)
    }

    fn cap_events(&mut self) {
        if self.events.len() > MAX_EVENTS_PER_CHAT {
            let drop_n = self.events.len() - MAX_EVENTS_PER_CHAT;
            self.events.drain(..drop_n);
            self.base_position = self.base_position.saturating_add(drop_n);
        }
        self.total_events = self.total_events.max(self.base_position + self.events.len());
    }

    fn list_item(&self, machine_id: &str, machine_name: &str, online: bool) -> Value {
        let qid = qualify(machine_id, &self.chat_id);
        let parent_qid = self.parent_chat_id.as_deref().map(|p| qualify(machine_id, p));
        json!({
            "chatId": qid, "machine": machine_id, "machineName": machine_name, "online": online,
            "projectId": self.project_id, "projectName": self.project_name, "title": self.title, "link": chat_link(&qid, &self.title),
            "status": self.status, "latestRunId": self.latest_run_id, "ai": self.ai, "model": self.model,
            "runtimeMode": self.runtime_mode, "interactionMode": self.interaction_mode, "parentChatId": parent_qid,
            "subagent": self.subagent, "itemCount": self.total_events, "updatedAt": self.updated_at,
        })
    }
}

#[derive(Clone, Debug)]
struct MachineStream {
    machine_id: String,
    machine_name: String,
    last_seen_ms: u64,
    last_poll_ms: u64,
    active_polls: usize,
    projects: Vec<Value>,
    chats: BTreeMap<String, StreamedChat>,
}

impl MachineStream {
    fn new(machine_id: String, machine_name: String, last_seen_ms: u64, last_poll_ms: u64) -> Self {
        Self { machine_id, machine_name, last_seen_ms, last_poll_ms, active_polls: 0, projects: Vec::new(), chats: BTreeMap::new() }
    }

    fn is_online(&self, now: u64) -> bool {
        self.active_polls > 0 || now.saturating_sub(self.last_poll_ms) <= ONLINE_GRACE_MS
    }

    fn trim_chats(&mut self) {
        if self.chats.len() <= MAX_CHATS_PER_MACHINE {
            return;
        }
        let mut keys: Vec<(String, bool, f64)> = self
            .chats
            .values()
            .map(|c| (c.chat_id.clone(), !c.closed, c.updated_at))
            .collect();
        keys.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.total_cmp(&a.2)));
        for (k, _, _) in keys.into_iter().skip(MAX_CHATS_PER_MACHINE) {
            self.chats.remove(&k);
        }
    }
}

#[derive(Clone, Debug)]
struct PendingCommand {
    cmd_id: String,
    payload: Value,
    created_at: Instant,
}

#[derive(Clone, Debug)]
struct CommandAck {
    ok: bool,
    result: Value,
    error: Option<String>,
    code: Option<String>,
}

struct RelayState {
    machines: BTreeMap<String, MachineStream>,
    queues: HashMap<String, VecDeque<PendingCommand>>,
    pending_owner: HashMap<String, String>,
    acks: HashMap<String, Option<CommandAck>>,
    last_persist: Instant,
    dirty: bool,
}

/// Server-side hub holding streamed chats from every paired computer plus command queues.
pub struct RelayHub {
    dir: PathBuf,
    state: Mutex<RelayState>,
    stream_cv: Condvar,
    cmd_cv: Condvar,
    ack_cv: Condvar,
}

static SHARED: LazyLock<RelayHub> = LazyLock::new(|| RelayHub::open(&paths::private_dir().join(RELAY_DIR)));

impl RelayHub {
    pub fn shared() -> &'static Self { &SHARED }
    fn lock(&self) -> MutexGuard<'_, RelayState> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }

    pub fn open(dir: &Path) -> Self {
        let mut machines = BTreeMap::new();
        let v: Value = store_util::read_json_or_default(&dir.join(MACHINES_FILE));
        for m in v["machines"].as_array().into_iter().flatten() {
            let Some(mid) = m["machine_id"].as_str().filter(|s| machine_id_ok(s)) else { continue };
            let mut ms = MachineStream::new(mid.into(), clean_name(m["machine_name"].as_str().unwrap_or(mid), mid), m["last_seen_ms"].as_u64().unwrap_or(0), 0);
            ms.projects = m["projects"].as_array().cloned().unwrap_or_default();
            ms.chats = m["chats"].as_array().into_iter().flatten().filter_map(StreamedChat::from_json).map(|sc| (sc.chat_id.clone(), sc)).collect();
            machines.insert(mid.into(), ms);
        }
        RelayHub {
            dir: dir.to_path_buf(),
            state: Mutex::new(RelayState { machines, queues: HashMap::new(), pending_owner: HashMap::new(), acks: HashMap::new(), last_persist: Instant::now() - PERSIST_MIN_INTERVAL, dirty: false }),
            stream_cv: Condvar::new(), cmd_cv: Condvar::new(), ack_cv: Condvar::new(),
        }
    }

    fn persist_locked(&self, st: &mut RelayState, force: bool) {
        if !st.dirty || (!force && st.last_persist.elapsed() < PERSIST_MIN_INTERVAL) { return; }
        let machines: Vec<Value> = st.machines.values().map(|m| json!({"machine_id": m.machine_id, "machine_name": m.machine_name, "last_seen_ms": m.last_seen_ms, "projects": m.projects, "chats": m.chats.values().map(StreamedChat::to_json).collect::<Vec<_>>()})).collect();
        let payload = json!({"version": 1, "updated_at": now_ms(), "machines": machines});
        if rc::ensure_private_dir(&self.dir).is_ok() && let Ok(raw) = serde_json::to_string(&payload) {
            let _ = rc::write_private(&self.dir.join(MACHINES_FILE), raw.as_bytes());
        }
        (st.last_persist, st.dirty) = (Instant::now(), false);
    }

    /// Ingests a snapshot or incremental delta of chats streamed from a paired computer.
    pub fn handle_push(&self, body: &Value, verified_device: Option<&str>) -> Value {
        let raw_id = verified_device.filter(|s| !s.is_empty()).or_else(|| body["machine_id"].as_str()).unwrap_or("").trim();
        if !machine_id_ok(raw_id) { return rc::err_json("Invalid machine_id."); }
        let (name, full_sync, now) = (clean_name(body["machine_name"].as_str().unwrap_or(raw_id), raw_id), body["full_sync"].as_bool().unwrap_or(false), now_ms());

        let mut st = self.lock();
        let entry = st.machines.entry(raw_id.into()).or_insert_with(|| MachineStream::new(raw_id.into(), name.clone(), now, 0));
        (entry.machine_name, entry.last_seen_ms) = (name, now);
        if let Some(projs) = body["projects"].as_array() { entry.projects = projs.iter().take(200).cloned().collect(); }

        let (mut seen_open, mut updated) = (Vec::new(), 0usize);
        for item in body["chats"].as_array().into_iter().flatten() {
            let Some(cid) = item["chat_id"].as_str().map(paths::base_name).filter(|s| !s.is_empty()) else { continue };
            if !item["closed"].as_bool().unwrap_or(false) { seen_open.push(cid.clone()); }
            let incoming_events = sanitize_events(&item["events"]);
            let chat = entry.chats.entry(cid.clone()).or_insert_with(|| StreamedChat::new(cid));
            chat.apply_meta(item);
            match item["events_mode"].as_str().unwrap_or("replace") {
                "append" if u64_usize(item, "append_from") == Some(chat.total_events) => {
                    chat.events.extend(incoming_events);
                    chat.total_events = u64_usize(item, "total_events").unwrap_or(chat.base_position + chat.events.len());
                }
                "meta" => if let Some(te) = u64_usize(item, "total_events") { chat.total_events = te; },
                _ => {
                    let te = u64_usize(item, "total_events").unwrap_or(incoming_events.len());
                    chat.base_position = u64_usize(item, "base_position").unwrap_or_else(|| te.saturating_sub(incoming_events.len()));
                    (chat.events, chat.total_events) = (incoming_events, te);
                }
            }
            chat.cap_events();
            updated += 1;
        }
        for cid in body["removed"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(paths::base_name)) {
            entry.chats.remove(&cid);
        }
        if full_sync {
            entry.chats.values_mut().filter(|c| !c.closed && !seen_open.contains(&c.chat_id)).for_each(|c| { c.closed = true; c.status = "closed".into(); });
        }
        entry.trim_chats();
        st.dirty = true;
        self.persist_locked(&mut st, false);
        self.stream_cv.notify_all();
        json!({"ok": true, "machine": raw_id, "updated": updated})
    }

    /// Long-poll endpoint called by a paired desktop computer to receive agent commands immediately.
    pub fn handle_poll(&self, machine_id: &str, wait_secs: f64) -> Value {
        if !machine_id_ok(machine_id) { return rc::err_json("Invalid machine_id."); }
        // NaN/infinity would panic `from_secs_f64`; a bad wait falls back to the desktop's own 20s.
        let wait_secs = if wait_secs.is_finite() { wait_secs.clamp(0.0, 25.0) } else { 20.0 };
        let (deadline, now, mut st) = (Instant::now() + Duration::from_secs_f64(wait_secs), now_ms(), self.lock());
        let m = st.machines.entry(machine_id.into()).or_insert_with(|| MachineStream::new(machine_id.into(), machine_id.into(), now, now));
        m.last_poll_ms = now;
        m.active_polls += 1;

        let cmds = loop {
            let (mut expired, mut drained) = (Vec::new(), Vec::new());
            if let Some(q) = st.queues.get_mut(machine_id) {
                // `elapsed` instead of subtracting from `Instant::now()`: the latter panics when this process has
                // been up for less than the 60s window (some containers' monotonic clock starts at boot).
                while q.front().is_some_and(|c| c.created_at.elapsed() >= Duration::from_secs(60)) {
                    if let Some(old) = q.pop_front() { expired.push(old.cmd_id); }
                }
                drained = q.drain(..).map(|c| json!({"cmd_id": c.cmd_id, "payload": c.payload})).collect();
            }
            expired.iter().for_each(|id| { st.pending_owner.remove(id); });
            let left = deadline.saturating_duration_since(Instant::now());
            if !drained.is_empty() || left.is_zero() { break drained; }
            st = self.cmd_cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        };
        if let Some(m) = st.machines.get_mut(machine_id) {
            m.active_polls = m.active_polls.saturating_sub(1);
            m.last_poll_ms = now_ms();
        }
        json!({"ok": true, "commands": cmds})
    }

    /// Receives a desktop computer's execution result for a previously polled command.
    pub fn handle_ack(&self, body: &Value, verified_device: Option<&str>) -> Value {
        let Some(cmd_id) = body["cmd_id"].as_str().filter(|s| !s.is_empty()) else { return rc::err_json("Missing cmd_id.") };
        let mut st = self.lock();
        if let Some(dev) = verified_device.filter(|s| !s.is_empty()) && st.pending_owner.get(cmd_id).map(String::as_str) != Some(dev) {
            return rc::err_json("Command does not belong to this computer.");
        }
        st.pending_owner.remove(cmd_id);
        let ack = CommandAck { ok: body["ok"].as_bool().unwrap_or(false), result: body["result"].clone(), error: body["error"].as_str().map(str::to_string), code: body["code"].as_str().map(str::to_string) };
        match st.acks.get_mut(cmd_id) {
            Some(slot) => { *slot = Some(ack); self.ack_cv.notify_all(); rc::ok_json() }
            None => rc::err_json("Unknown or expired command."),
        }
    }

    /// Resolves a machine by exact id or case-insensitive display name.
    pub fn resolve_machine(&self, query: &str) -> Option<(String, String, bool)> {
        let q = query.trim();
        if q.is_empty() { return None; }
        let (own_id, own_name) = (local_node_id(), local_machine_name());
        if q == own_id || q.eq_ignore_ascii_case(&own_name) { return Some((own_id, own_name, true)); }
        let now = now_ms();
        self.lock().machines.values().find(|m| m.machine_id == q || m.machine_name.eq_ignore_ascii_case(q)).map(|m| (m.machine_id.clone(), m.machine_name.clone(), m.is_online(now)))
    }

    /// Lists all streamed chats across other paired computers plus (optionally) this server's own chats.
    pub fn list_chats(&self, exclude_machine: Option<&str>, machine_filter: Option<&str>, include_local_server: bool) -> Value {
        let (local_open, now) = (agents::agents().into_iter().map(|a| a.id.clone()).collect::<HashSet<_>>(), now_ms());
        let (mut machines_out, mut chats_out) = (Vec::new(), Vec::new());
        {
            let st = self.lock();
            for m in st.machines.values().filter(|m| exclude_machine != Some(m.machine_id.as_str())) {
                let online = m.is_online(now);
                machines_out.push(json!({"id": m.machine_id, "name": m.machine_name, "online": online, "last_seen_ms": m.last_seen_ms, "chat_count": m.chats.len(), "projects": m.projects}));
                if machine_filter.filter(|s| !s.is_empty()).is_some_and(|mf| m.machine_id != mf && !m.machine_name.eq_ignore_ascii_case(mf)) { continue; }
                chats_out.extend(m.chats.values().filter(|c| !(c.closed && local_open.contains(&c.chat_id))).map(|c| c.list_item(&m.machine_id, &m.machine_name, online)));
            }
        }
        // Also expose this server's own local chats to paired desktop callers (never duplicating back to itself).
        if include_local_server {
            let (own_id, own_name) = (local_node_id(), local_machine_name());
            if exclude_machine != Some(own_id.as_str()) {
                machines_out.push(json!({"id": own_id, "name": own_name, "online": true, "last_seen_ms": now, "server": true}));
                if machine_filter.filter(|s| !s.is_empty()).is_none_or(|mf| mf == own_id || own_name.eq_ignore_ascii_case(mf)) {
                    chats_out.extend(collect_local_chats(MAX_SAVED_STREAMED, false).into_iter().map(|sc| sc.list_item(&own_id, &own_name, true)));
                }
            }
        }
        chats_out.sort_by(|a, b| b["updatedAt"].as_f64().unwrap_or(0.0).total_cmp(&a["updatedAt"].as_f64().unwrap_or(0.0)));
        json!({"ok": true, "machines": machines_out, "chats": chats_out})
    }

    /// Reads a streamed chat (or this server's own local chat) in exact `chat_read` output shape.
    pub fn read_chat(&self, machine_id: &str, raw_chat_id: &str, params: &Map<String, Value>) -> Result<Value, (String, String)> {
        let (mut chat, events, base_position, machine_name, online) = if machine_id == local_node_id() {
            let own_name = local_machine_name();
            let sc = collect_local_chat_by_id(raw_chat_id).ok_or_else(|| err("chat_not_found", format!("No chat \"{raw_chat_id}\" on {own_name}.")))?;
            (sc.list_item(machine_id, &own_name, true), sc.events, sc.base_position, own_name, true)
        } else {
            let st = self.lock();
            let m = st.machines.get(machine_id).ok_or_else(|| err("chat_not_found", format!("No streamed chats from computer \"{machine_id}\".")))?;
            let sc = m.chats.get(&paths::base_name(raw_chat_id)).ok_or_else(|| err("chat_not_found", format!("No chat \"{raw_chat_id}\" on {}.", m.machine_name)))?;
            let online = m.is_online(now_ms());
            (sc.list_item(&m.machine_id, &m.machine_name, online), sc.events.clone(), sc.base_position, m.machine_name.clone(), online)
        };
        (chat["closed"], chat["activeRunId"], chat["machineName"], chat["online"]) =
            (json!(chat["status"] == "closed"), if chat["status"] == "working" { chat["latestRunId"].clone() } else { Value::Null }, json!(machine_name), json!(online));

        let u64_p = |k: &str| params.get(k).and_then(Value::as_u64);
        let view = params.get("view").and_then(Value::as_str).unwrap_or("messages");
        let (limit, max) = (u64_p("limit").unwrap_or(20).clamp(1, 100) as usize, u64_p("maxCharsPerItem").unwrap_or(4_000).clamp(1, 20_000) as usize);
        let (after, before) = (params.get("afterPosition").and_then(Value::as_i64), params.get("beforePosition").and_then(Value::as_i64));
        let (offset, around, radius) = (u64_p("textOffset").unwrap_or(0) as usize, u64_p("around").map(|a| a as usize), u64_p("radius").unwrap_or(6).clamp(1, 50) as usize);
        let item_id = params.get("itemId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());

        let viewed: Vec<(usize, &Value)> = events.iter().enumerate().map(|(i, e)| (base_position + i, e))
            .filter(|(_, e)| view == "activity" || matches!(e["kind"].as_str(), Some("user" | "text" | "error"))).collect();

        let (picked, has_more, newest_first): (Vec<(usize, &Value)>, bool, bool) = if let Some(iid) = item_id {
            let pos = iid.strip_prefix('i').and_then(|p| p.parse::<usize>().ok());
            let hit = viewed.iter().find(|(p, _)| Some(*p) == pos).copied()
                .ok_or_else(|| err("invalid_request", "That item is not in this chat's view. Read the chat again for item ids."))?;
            (vec![hit], false, false)
        } else if let Some(c) = around {
            let before_v: Vec<_> = viewed.iter().filter(|(p, _)| *p < c).copied().collect();
            let later: Vec<_> = viewed.iter().filter(|(p, _)| *p >= c).copied().collect();
            let take = radius + usize::from(later.first().is_some_and(|(p, _)| *p == c));
            let window = before_v.iter().skip(before_v.len().saturating_sub(radius)).chain(later.iter().take(take)).copied().collect();
            (window, later.len() > take, false)
        } else if let Some(a) = after {
            let later: Vec<_> = viewed.iter().filter(|(p, _)| *p as i64 > a).copied().collect();
            (later.iter().take(limit).copied().collect(), later.len() > limit, false)
        } else {
            let upto = before.map_or(usize::MAX, |b| usize::try_from(b).unwrap_or(0));
            let earlier: Vec<_> = viewed.iter().filter(|(p, _)| *p < upto).copied().collect();
            (earlier.iter().skip(earlier.len().saturating_sub(limit)).copied().collect(), false, true)
        };

        let item_offset = if item_id.is_some() { offset } else { 0 };
        // Format each item once. Trimming only drops items from either end and each item's serialised size is known
        // up front, so a page is never re-formatted (chars().skip().take()) or re-serialised per item removed.
        let items: Vec<Value> = picked.iter().map(|(p, e)| format_read_item(*p, e, item_offset, max)).collect();
        let item_lens: Vec<usize> = items.iter().map(|v| v.to_string().len() + 1).collect();
        let (mut start, mut end) = (0usize, picked.len());
        // A generous upper bound for everything but the items (keys, chat, positions, booleans); over-trimming by a
        // few bytes is harmless and keeps the real response comfortably inside READ_BUDGET.
        let mut size = json!(chat).to_string().len() + 160 + item_lens.iter().sum::<usize>();
        let mut has_more = has_more;
        while size > READ_BUDGET && end > start {
            // a window keeps what is nearest its position
            let drop_first = around.map_or(newest_first, |c| c.abs_diff(picked[start].0) > c.abs_diff(picked[end - 1].0));
            if drop_first { size -= item_lens[start]; start += 1; } else { end -= 1; size -= item_lens[end]; }
            has_more = true;
        }
        let kept = &picked[start..end];
        let earlier = kept.first().filter(|(first, _)| viewed.iter().any(|(p, _)| p < first)).map(|(p, _)| json!(p)).unwrap_or(Value::Null);
        Ok(json!({
            "chat": chat,
            "items": items[start..end].to_vec(),
            "nextPosition": kept.last().map(|(p, _)| json!(p)).unwrap_or(Value::Null),
            "hasMore": has_more,
            "earlierPosition": earlier,
        }))
    }

    /// Waits on the live streamed status of a remote chat until idle/closed or timeout.
    pub fn wait_chat(&self, machine_id: &str, raw_chat_id: &str, run_filter: Option<&str>, timeout: Duration) -> Result<Value, (String, String)> {
        let (qid, deadline) = (qualify(machine_id, raw_chat_id), Instant::now() + timeout);
        if machine_id == local_node_id() {
            loop {
                let Some(a) = agents::get(raw_chat_id) else { return Ok(json!({"chatId": qid, "runId": null, "status": "idle", "timedOut": false})) };
                let (cur_run, working, left) = (run_id(a.turn_started()), a.is_working(), deadline.saturating_duration_since(Instant::now()));
                let done = !working || (run_filter.is_some() && cur_run.as_deref() != run_filter);
                if done || left.is_zero() {
                    return Ok(json!({"chatId": qid, "runId": cur_run, "status": if working { "working" } else { "idle" }, "timedOut": !done}));
                }
                std::thread::sleep(left.min(Duration::from_millis(200)));
            }
        }
        let mut st = self.lock();
        loop {
            let m = st.machines.get(machine_id).ok_or_else(|| err("chat_not_found", format!("No streamed chats from computer \"{machine_id}\".")))?;
            let sc = m.chats.get(&paths::base_name(raw_chat_id)).ok_or_else(|| err("chat_not_found", format!("No chat \"{raw_chat_id}\" on {}.", m.machine_name)))?;
            let (left, done) = (deadline.saturating_duration_since(Instant::now()), sc.status != "working" || (run_filter.is_some() && sc.latest_run_id.as_deref() != run_filter));
            if done || left.is_zero() {
                return Ok(json!({"chatId": qid, "machine": machine_id, "machineName": m.machine_name, "runId": sc.latest_run_id, "status": if done { sc.status.as_str() } else { "working" }, "timedOut": !done}));
            }
            st = self.stream_cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Enqueues a command (`send` | `launch` | `interrupt`) to a target computer and awaits its ack.
    pub fn dispatch_command(&self, machine_id: &str, mut payload: Value, timeout: Duration) -> Result<Value, (String, String)> {
        if machine_id == local_node_id() {
            return execute_local_command(&payload).map(|mut r| { qualify_command_result(&mut r, machine_id, &local_machine_name()); r });
        }
        // a launch by project name: this server knows each computer's projects, so even one that does not look names up
        // itself gets the id
        let wanted = launch_name(&payload);
        if let Some(name) = &wanted {
            let found = self.lock().machines.get(machine_id).and_then(|m| project_named(&m.projects, name));
            if let Some(id) = found { payload["project_id"] = json!(id); }
        }
        let cmd_id = format!("cmd-{}", rc::random_hex(8));
        let machine_name = {
            let mut st = self.lock();
            let Some(m) = st.machines.get(machine_id) else {
                return Err(err("chat_not_found", format!("Computer \"{machine_id}\" is not connected to the server.")));
            };
            let name = m.machine_name.clone();
            if !m.is_online(now_ms()) {
                return Err(err("capability_denied", format!("Computer \"{name}\" is offline right now and cannot receive messages.")));
            }
            st.queues.entry(machine_id.into()).or_default().push_back(PendingCommand { cmd_id: cmd_id.clone(), payload, created_at: Instant::now() });
            st.pending_owner.insert(cmd_id.clone(), machine_id.into());
            st.acks.insert(cmd_id.clone(), None);
            self.cmd_cv.notify_all();
            name
        };

        let deadline = Instant::now() + timeout;
        let mut st = self.lock();
        let ack = loop {
            if let Some(Some(done)) = st.acks.get(&cmd_id) {
                let done = done.clone();
                st.acks.remove(&cmd_id);
                break Some(done);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                st.acks.remove(&cmd_id);
                st.pending_owner.remove(&cmd_id);
                break None;
            }
            st = self.ack_cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        };
        match ack {
            Some(a) if a.ok => {
                let mut res = a.result;
                qualify_command_result(&mut res, machine_id, &machine_name);
                // a computer too old to look names up says nothing when it found none
                if let Some(name) = wanted.filter(|_| res["projectId"].as_str().is_none() && res.get("note").is_none()) {
                    res["note"] = json!(no_project_there(&name));
                }
                Ok(res)
            }
            Some(a) => Err(err(&a.code.filter(|c| !c.is_empty()).unwrap_or_else(|| "invalid_request".into()), a.error.unwrap_or_else(|| format!("Computer \"{machine_name}\" refused the command.")))),
            None => Err(err("capability_denied", format!("Timed out waiting for computer \"{machine_name}\" to accept the message."))),
        }
    }
}

fn qualify_command_result(res: &mut Value, machine_id: &str, machine_name: &str) {
    if let Some(obj) = res.as_object_mut() {
        if let Some(raw_id) = obj.get("chatId").and_then(Value::as_str).map(str::to_string)
            && !raw_id.contains(SEP)
        {
            let qid = qualify(machine_id, &raw_id);
            let title = obj.get("title").and_then(Value::as_str).unwrap_or("Chat").to_string();
            obj.insert("chatId".into(), json!(qid));
            obj.insert("link".into(), json!(chat_link(&qid, &title)));
        }
        obj.insert("machine".into(), json!(machine_id));
        obj.insert("machineName".into(), json!(machine_name));
    }
}

fn format_read_item(position: usize, e: &Value, offset: usize, max: usize) -> Value {
    let full: Option<String> = match e["text"].as_str() {
        Some(t) => Some(t.to_string()),
        None => {
            let mut rest = e.as_object().cloned().unwrap_or_default();
            rest.remove("kind");
            if matches!(e["kind"].as_str(), Some("appcard" | "appcard_done")) {
                rest.remove("card");
            }
            (!rest.is_empty()).then(|| Value::Object(rest).to_string())
        }
    };
    let mut item = json!({"position": position, "itemId": format!("i{position}"), "type": e["kind"].as_str().unwrap_or(""), "text": null, "textTruncated": false});
    if let Some(full) = full {
        let total = full.chars().count();
        let shown: String = full.chars().skip(offset).take(max).collect();
        let end = offset + shown.chars().count();
        item["text"] = json!(shown);
        if end < total {
            item["textTruncated"] = json!(true);
            item["nextTextOffset"] = json!(end);
        }
    }
    item
}

fn resolve_target_chat(payload: &Value) -> Result<Arc<Agent>, (String, String)> {
    let chat_id = payload["chat_id"].as_str().map(paths::base_name).filter(|s| !s.is_empty()).ok_or_else(|| ("invalid_request".into(), "Missing chat_id.".into()))?;
    agents::get(&chat_id).ok_or_else(|| ("chat_not_found".into(), format!("No open chat \"{chat_id}\" on this computer.")))
}

fn spawn_and_await_run(chat: &Arc<Agent>, msg: &str, ask: Ask, before: f64) -> Option<String> {
    let (a, m) = (chat.clone(), msg.to_string());
    std::thread::spawn(move || a.ask(&m, &ask));
    let end = Instant::now() + Duration::from_secs(1);
    while chat.turn_started() <= before && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    (chat.turn_started() > before).then(|| run_id(chat.turn_started())).flatten()
}

fn check_msg_len(msg: &str) -> Result<(), (String, String)> {
    if msg.chars().count() > 120_000 { Err(("invalid_request".into(), "Message exceeds maximum length.".into())) } else { Ok(()) }
}

/// Executes an incoming relayed agent command (`send` | `launch` | `interrupt`) on THIS computer, tagging
/// `Sender::Chat(from_chat)`. Every chat runs Full auto (`agents::full_auto`), so there is no mode to compare.
pub fn execute_local_command(payload: &Value) -> Result<Value, (String, String)> {
    let action = payload["action"].as_str().unwrap_or("").trim();
    let from_chat = payload["from_chat"].as_str().unwrap_or("remote").trim().to_string();
    match action {
        "send" => {
            let target = resolve_target_chat(payload)?;
            let message = payload["message"].as_str().filter(|m| !m.trim().is_empty()).ok_or_else(|| ("invalid_request".into(), "Pass a message.".into()))?;
            check_msg_len(message)?;
            if let Some(why) = target.refuses_messages() {
                return Err(("invalid_request".into(), why.to_string()));
            }
            let own = target.last_ask();
            let ask = Ask { full: true, model: own.model.clone(), effort: own.effort.clone(), from: Sender::Chat(from_chat), ..Default::default() };
            let mut restarted = false;
            if payload["mode"].as_str() == Some("restart") && target.is_working() {
                target.stop();
                let end = Instant::now() + Duration::from_secs(5);
                while target.is_working() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(50));
                }
                restarted = true;
            }
            let (before, working) = (target.turn_started(), target.is_working());
            let (delivery, run) = if working {
                target.ask(message, &ask);
                ("queued", run_id(target.turn_started()))
            } else {
                (if restarted { "restarted" } else { "started" }, spawn_and_await_run(&target, message, ask, before))
            };
            notify();
            Ok(json!({"chatId": target.id, "title": target.name(), "runId": run, "status": if target.is_working() { "working" } else { "idle" }, "delivery": delivery}))
        }
        "launch" => {
            let title = payload["title"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ("invalid_request".into(), "Pass a title.".into()))?;
            let ai = payload["ai"].as_str().filter(|a| paths::AIS.contains(a));
            let model = payload["model"].as_str().map(str::trim).filter(|m| !m.is_empty());
            let effort = payload["effort"].as_str().filter(|e| agents::ALL_EFFORTS.contains(e));
            let message = payload["message"].as_str().filter(|m| !m.trim().is_empty());
            if let Some(m) = message {
                check_msg_len(m)?;
            }
            let mine = crate::projects::list();
            let project_path = payload["project_id"].as_str().and_then(|pid| {
                mine.iter().filter_map(|p| p["path"].as_str().map(str::to_string)).find(|path| project_id(path) == pid)
            }).or_else(|| {
                let name = launch_name(payload)?;
                mine.iter().find(|p| p["name"].as_str().is_some_and(|n| n.trim().eq_ignore_ascii_case(&name))).and_then(|p| p["path"].as_str()).map(str::to_string)
            });
            let chat = agents::new_agent(ai).ok_or_else(|| ("capability_denied".into(), "Remote computer is at its chat limit.".into()))?;
            chat.rename(title);
            if let Some(p) = &project_path {
                chat.set_project(p);
            }
            chat.set_pick(model, effort);
            chat.set_mode_for_launch(true);
            let run = message.and_then(|m| {
                let ask = Ask { full: true, model: model.map(str::to_string), effort: effort.map(str::to_string), from: Sender::Chat(from_chat), ..Default::default() };
                spawn_and_await_run(&chat, m, ask, 0.0)
            });
            notify();
            let mut out = json!({"chatId": chat.id, "title": chat.name(), "projectId": project_path.as_deref().map(project_id), "runId": run, "status": if message.is_some() { "running" } else { "idle" }});
            if let (None, Some(name)) = (&project_path, launch_name(payload)) { out["note"] = json!(no_project_there(&name)); }
            Ok(out)
        }
        "interrupt" => {
            let target = resolve_target_chat(payload)?;
            let current = run_id(target.turn_started());
            if !target.is_working() {
                return Ok(json!({"chatId": target.id, "title": target.name(), "runId": null, "status": "no_active_run"}));
            }
            target.stop_with_helpers();
            notify();
            Ok(json!({"chatId": target.id, "title": target.name(), "runId": current, "status": "interrupt_requested"}))
        }
        _ => Err(("invalid_request".into(), "Unknown chat relay command.".into())),
    }
}

// ------------------------------------------------------------------------------------------------ local collectors

fn project_name_of(path: Option<&str>) -> Option<String> {
    path.and_then(|p| crate::projects::describe(p)["name"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
}

fn open_agent_to_streamed(a: &Agent, include_events: bool) -> StreamedChat {
    let (proj_path, snap) = (a.project(), a.log_snapshot());
    let total = snap.len();
    let (base_position, events) = if include_events {
        let start = total.saturating_sub(MAX_EVENTS_PER_CHAT);
        (start, snap.into_iter().skip(start).filter_map(|e| sanitize_event(&e)).collect())
    } else {
        (total, Vec::new())
    };
    StreamedChat {
        project_id: proj_path.as_deref().map(project_id),
        project_name: project_name_of(proj_path.as_deref()),
        title: a.name(),
        status: if a.is_working() { "working" } else { "idle" }.into(),
        latest_run_id: run_id(a.turn_started()),
        ai: a.ai(),
        model: a.model(),
        runtime_mode: access::limits_of(a).runtime.as_str().to_string(),
        parent_chat_id: a.parent_id(),
        subagent: a.is_subagent(),
        updated_at: a.last_activity(),
        total_events: total,
        base_position,
        events,
        ..StreamedChat::new(a.id.clone())
    }
}

fn saved_chat_to_streamed(chat_id: String, d: &Value, all_events: Option<Vec<Value>>) -> StreamedChat {
    let proj_path = d["project"].as_str();
    let (total_events, base_position, events) = match all_events {
        Some(all) => {
            let total = all.len();
            let start = total.saturating_sub(MAX_EVENTS_PER_CHAT);
            (total, start, all.into_iter().skip(start).collect())
        }
        None => (d["messages"].as_u64().unwrap_or(0) as usize, 0, Vec::new()),
    };
    StreamedChat {
        project_id: proj_path.map(project_id),
        project_name: project_name_of(proj_path),
        title: clean_name(d["name"].as_str().unwrap_or("Chat"), "Chat"),
        status: "closed".into(),
        ai: d["ai"].as_str().unwrap_or("claude").to_string(),
        model: d["model"].as_str().map(str::to_string),
        parent_chat_id: d["parent"].as_str().map(str::to_string),
        subagent: !d["parent"].is_null() || !d["role"].is_null() || !d["team"].is_null(),
        updated_at: d["updated"].as_f64().unwrap_or(0.0),
        closed: true,
        total_events,
        base_position,
        events,
        ..StreamedChat::new(chat_id)
    }
}

fn collect_local_chat_by_id(raw_chat_id: &str) -> Option<StreamedChat> {
    let clean = paths::base_name(raw_chat_id);
    if let Some(a) = agents::get(&clean) {
        return Some(open_agent_to_streamed(&a, true));
    }
    let d = crate::chat_db::ChatDb::shared().read_chat_json(&clean)?;
    if d["id"].as_str() != Some(clean.as_str()) {
        return None;
    }
    Some(saved_chat_to_streamed(clean, &d, Some(sanitize_events(&d["events"]))))
}

fn collect_local_chats(max_saved: usize, include_events: bool) -> Vec<StreamedChat> {
    let mut out: Vec<StreamedChat> = agents::agents().iter().map(|a| open_agent_to_streamed(a, include_events)).collect();
    let open_ids: HashSet<String> = out.iter().map(|c| c.chat_id.clone()).collect();
    let mut saved = agents::history();
    saved.sort_by(|a, b| b["updated"].as_f64().unwrap_or(0.0).total_cmp(&a["updated"].as_f64().unwrap_or(0.0)));
    for c in saved.into_iter().take(max_saved) {
        let Some(id) = c["id"].as_str().map(paths::base_name).filter(|s| !s.is_empty() && !open_ids.contains(s)) else { continue };
        if include_events {
            if let Some(sc) = collect_local_chat_by_id(&id) {
                out.push(sc);
            }
        } else {
            out.push(saved_chat_to_streamed(id, &c, None));
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ client-facing helpers for app_mcp

const REMOTE_CHATS_TTL: Duration = Duration::from_secs(20);
static REMOTE_CHATS_CACHE: LazyLock<Mutex<(Option<Instant>, Vec<Value>)>> = LazyLock::new(|| Mutex::new((None, Vec::new())));
static REMOTE_CHATS_REFRESHING: AtomicBool = AtomicBool::new(false);

fn refresh_remote_chats_async() {
    if REMOTE_CHATS_REFRESHING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let _reset = paths::Lowers(&REMOTE_CHATS_REFRESHING);
        let next = match mem_sync::primary_server_peer() {
            Some(peer) => {
                let path = format!("/api/chat-relay/chats?exclude_machine={}", encode_query_component(&local_node_id()));
                mem_sync::remote_get(&peer.id, &path).filter(|v| v["ok"].as_bool() == Some(true)).map(|v| v["chats"].as_array().cloned().unwrap_or_default())
            }
            None => Some(Vec::new()),
        };
        if let Some(items) = next {
            *REMOTE_CHATS_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = (Some(Instant::now()), items);
        }
    });
}

/// Non-blocking remote chat listing for per-turn prompt construction (`app_mcp::now_for`): uses the local
/// `RelayHub` on headless servers, or a 20s stale-while-revalidate cache on paired desktop clients.
pub fn list_remote_chats_cached(machine_filter: Option<&str>) -> Vec<Value> {
    #[cfg(not(all(feature = "window", not(test))))]
    {
        list_remote_chats(machine_filter)
    }
    #[cfg(all(feature = "window", not(test)))]
    {
        let (stale, items) = {
            let g = REMOTE_CHATS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            (g.0.is_none_or(|at| at.elapsed() >= REMOTE_CHATS_TTL), g.1.clone())
        };
        if stale {
            refresh_remote_chats_async();
        }
        if mem_sync::cached_server_peer().is_some() {
            return match machine_filter.filter(|s| !s.is_empty()) {
                Some(mf) => items.into_iter().filter(|c| c["machineId"].as_str() == Some(mf)).collect(),
                None => items,
            };
        }
        RelayHub::shared().list_chats(Some(&local_node_id()), machine_filter, false)["chats"].as_array().cloned().unwrap_or_default()
    }
}

fn check_relay_reply(v: Value, default_code: &str, default_msg: &str) -> Result<Value, (String, String)> {
    if v["ok"].as_bool() == Some(false) {
        return Err((v["code"].as_str().unwrap_or(default_code).to_string(), v["error"].as_str().unwrap_or(default_msg).to_string()));
    }
    Ok(v)
}

fn relay_json(res: Result<Value, (String, String)>) -> Value {
    match res {
        Ok(v) => v,
        Err((code, msg)) => json!({"ok": false, "code": code, "error": msg}),
    }
}

/// Returns streamed chats from other computers (directly from local `RelayHub` on the server, or
/// fetched over the network from the paired always-on server on desktop clients).
pub fn list_remote_chats(machine_filter: Option<&str>) -> Vec<Value> {
    let own = local_node_id();
    if let Some(peer) = mem_sync::primary_server_peer() {
        let mut qs = vec![format!("exclude_machine={}", encode_query_component(&own))];
        if let Some(mf) = machine_filter.filter(|s| !s.is_empty()) {
            qs.push(format!("machine={}", encode_query_component(mf)));
        }
        let path = format!("/api/chat-relay/chats?{}", qs.join("&"));
        return mem_sync::remote_get(&peer.id, &path)
            .filter(|v| v["ok"].as_bool() == Some(true))
            .and_then(|v| v["chats"].as_array().cloned())
            .unwrap_or_default();
    }
    RelayHub::shared().list_chats(Some(&own), machine_filter, false)["chats"].as_array().cloned().unwrap_or_default()
}

/// Reads a remote `<machine_id>~<chat_id>` chat from the server's live stream.
pub fn read_remote_chat(machine_id: &str, raw_chat_id: &str, args: &Map<String, Value>) -> Result<Value, (String, String)> {
    if let Some(peer) = mem_sync::primary_server_peer() {
        let mut qs = vec![format!("machine={}", encode_query_component(machine_id)), format!("chat={}", encode_query_component(raw_chat_id))];
        for key in ["view", "limit", "maxCharsPerItem", "afterPosition", "beforePosition", "textOffset", "around", "radius", "itemId"] {
            if let Some(s) = args.get(key).and_then(|v| match v {
                Value::String(st) => Some(st.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            }) {
                qs.push(format!("{key}={}", encode_query_component(&s)));
            }
        }
        let v = mem_sync::remote_get(&peer.id, &format!("/api/chat-relay/read?{}", qs.join("&")))
            .ok_or_else(|| ("capability_denied".into(), format!("Could not reach server \"{}\" to read remote chat.", peer.name)))?;
        return check_relay_reply(v, "chat_not_found", "Could not read remote chat.");
    }
    RelayHub::shared().read_chat(machine_id, raw_chat_id, args)
}

fn relay_command_from(machine_query: &str, mut payload: Value, from_chat: &str, caller_runtime: &str) -> Result<Value, (String, String)> {
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("from_chat".into(), json!(qualify(&local_node_id(), from_chat)));
        obj.insert("caller_runtime_mode".into(), json!(caller_runtime));
    }
    relay_command(machine_query, payload)
}

/// Sends a message to a remote `<machine_id>~<chat_id>` chat through the server relay.
pub fn send_remote_chat(machine_id: &str, raw_chat_id: &str, message: &str, mode: &str, from_chat: &str, caller_runtime: &str) -> Result<Value, (String, String)> {
    relay_command_from(machine_id, json!({"action": "send", "chat_id": raw_chat_id, "message": message, "mode": mode}), from_chat, caller_runtime)
}

/// Launches a new chat on another paired computer (by machine id or name) through the server relay.
#[allow(clippy::too_many_arguments)]
/// `project_name` (when no `project_id`): the project of that name there, found by the server from the projects each
/// computer sends it, or by the computer itself.
pub fn launch_remote_chat(machine_query: &str, title: &str, project_id_opt: Option<&str>, project_name: Option<&str>, ai: Option<&str>, model: Option<&str>, effort: Option<&str>, runtime_mode: &str, message: Option<&str>, from_chat: &str, caller_runtime: &str) -> Result<Value, (String, String)> {
    relay_command_from(machine_query, json!({"action": "launch", "title": title, "project_id": project_id_opt, "project_name": project_name, "ai": ai, "model": model, "effort": effort, "runtime_mode": runtime_mode, "message": message}), from_chat, caller_runtime)
}

/// The name a launch asks for when it gives no project id.
fn launch_name(payload: &Value) -> Option<String> {
    (payload["action"] == "launch" && payload["project_id"].as_str().is_none_or(|p| p.trim().is_empty()))
        .then(|| payload["project_name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string))
        .flatten()
}

/// The id of the project called `name` in a computer's project list (`[{projectId, name}]`).
fn project_named(projects: &[Value], name: &str) -> Option<String> {
    projects.iter().find(|p| p["name"].as_str().is_some_and(|n| n.trim().eq_ignore_ascii_case(name))).and_then(|p| p["projectId"].as_str()).map(str::to_string)
}

/// Said when the computer has no project of that name: the chat starts there with no project.
fn no_project_there(name: &str) -> String {
    format!("That computer has no project called \"{name}\", so the chat there has no project. Name one of its projects to start it in one.")
}

/// Interrupts a running turn on a remote `<machine_id>~<chat_id>` chat through the server relay.
pub fn interrupt_remote_chat(machine_id: &str, raw_chat_id: &str, from_chat: &str, caller_runtime: &str) -> Result<Value, (String, String)> {
    relay_command_from(machine_id, json!({"action": "interrupt", "chat_id": raw_chat_id}), from_chat, caller_runtime)
}

/// Waits for a remote `<machine_id>~<chat_id>` chat's streamed run to finish.
pub fn wait_remote_chat(machine_id: &str, raw_chat_id: &str, run_filter: Option<&str>, timeout: Duration) -> Result<Value, (String, String)> {
    if let Some(peer) = mem_sync::primary_server_peer() {
        let raw = json!({"action": "wait", "machine": machine_id, "chat_id": raw_chat_id, "run_id": run_filter, "timeout_ms": timeout.as_millis() as u64}).to_string().into_bytes();
        let ans = crate::remote_client::forward_within(crate::remote_client::book(), &peer.id, "POST", "/api/chat-relay/command", &[("Content-Type".into(), "application/json".into())], &raw, timeout + Duration::from_secs(10));
        if ans.status != 200 {
            return Err(err("capability_denied", format!("Could not reach server \"{}\" while waiting on remote chat.", peer.name)));
        }
        let v: Value = serde_json::from_reader(ans.body).map_err(|_| err("invalid_request", "Invalid response from server."))?;
        return check_relay_reply(v, "chat_not_found", "Could not wait on remote chat.");
    }
    RelayHub::shared().wait_chat(machine_id, raw_chat_id, run_filter, timeout)
}

fn relay_command(machine_query: &str, payload: Value) -> Result<Value, (String, String)> {
    if let Some(peer) = mem_sync::primary_server_peer() {
        let v = mem_sync::remote_post(&peer.id, "/api/chat-relay/command", &json!({"machine": machine_query, "payload": payload}))
            .ok_or_else(|| err("capability_denied", format!("Could not reach server \"{}\" to deliver remote chat command.", peer.name)))?;
        return check_relay_reply(v, "invalid_request", "Remote computer rejected the command.");
    }
    let resolved_id = RelayHub::shared().resolve_machine(machine_query).map(|(id, _, _)| id).unwrap_or_else(|| machine_query.to_string());
    RelayHub::shared().dispatch_command(&resolved_id, payload, COMMAND_TIMEOUT)
}

// ------------------------------------------------------------------------------------------------ HTTP handlers (server.rs)

pub fn api_get(path: &str, url: &str, remote_device: Option<&str>) -> Value {
    let q = |k: &str| rc::query_param(url, k).map(|v| rc::unescape_url(v, true));
    match path {
        "/api/chat-relay/chats" => RelayHub::shared().list_chats(q("exclude_machine").as_deref(), q("machine").as_deref(), true),
        "/api/chat-relay/poll" => {
            let machine = remote_device.filter(|s| !s.is_empty()).map(str::to_string).or_else(|| q("machine")).unwrap_or_default();
            RelayHub::shared().handle_poll(&machine, q("wait").and_then(|v| v.parse::<f64>().ok()).unwrap_or(20.0))
        }
        "/api/chat-relay/read" => {
            let mut params = Map::new();
            for key in ["view", "itemId"] { if let Some(v) = q(key) { params.insert(key.into(), json!(v)); } }
            for key in ["limit", "maxCharsPerItem", "afterPosition", "beforePosition", "textOffset", "around", "radius"] {
                if let Some(n) = q(key).and_then(|v| v.parse::<i64>().ok()) { params.insert(key.into(), json!(n)); }
            }
            relay_json(RelayHub::shared().read_chat(&q("machine").unwrap_or_default(), &q("chat").unwrap_or_default(), &params))
        }
        _ => rc::err_json("Unknown chat relay route."),
    }
}

pub fn api_post(path: &str, body: &Value, remote_device: Option<&str>) -> Value {
    match path {
        "/api/chat-relay/push" => RelayHub::shared().handle_push(body, remote_device),
        "/api/chat-relay/ack" => RelayHub::shared().handle_ack(body, remote_device),
        "/api/chat-relay/command" => {
            if body["action"].as_str() == Some("wait") {
                let ms = body["timeout_ms"].as_u64().unwrap_or(30_000).min(45_000);
                return relay_json(RelayHub::shared().wait_chat(body["machine"].as_str().unwrap_or(""), body["chat_id"].as_str().unwrap_or(""), body["run_id"].as_str(), Duration::from_millis(ms)));
            }
            let mq = body["machine"].as_str().unwrap_or("");
            let resolved = RelayHub::shared().resolve_machine(mq).map(|(id, _, _)| id).unwrap_or_else(|| mq.to_string());
            relay_json(RelayHub::shared().dispatch_command(&resolved, body["payload"].clone(), COMMAND_TIMEOUT))
        }
        _ => rc::err_json("Unknown chat relay route."),
    }
}

// ------------------------------------------------------------------------------------------------ desktop streaming & poll worker

#[cfg(all(feature = "window", not(test)))]
use std::hash::{Hash, Hasher};

#[cfg(all(feature = "window", not(test)))]
static WAKE: LazyLock<(Mutex<bool>, Condvar)> = LazyLock::new(|| (Mutex::new(false), Condvar::new()));

/// Nudges the desktop chat-relay streamer after any local chat event or lifecycle change.
pub fn notify() {
    #[cfg(all(feature = "window", not(test)))]
    if let Ok(mut pending) = WAKE.0.lock() {
        *pending = true;
        WAKE.1.notify_all();
    }
}

#[cfg(all(feature = "window", not(test)))]
fn chat_meta_hash(c: &StreamedChat) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&c.chat_id, &c.project_id, &c.title, &c.status, &c.latest_run_id, &c.ai, &c.model, &c.runtime_mode, c.closed, c.total_events).hash(&mut h);
    h.finish()
}

/// Spawns the background chat streamer + command poller on desktop builds (no-op on headless servers).
pub fn watch() {
    #[cfg(not(all(feature = "window", not(test))))]
    {
        // Headless server hosts the RelayHub itself; unit tests invoke hub methods directly.
    }
    #[cfg(all(feature = "window", not(test)))]
    {
        std::thread::sleep(Duration::from_secs(3));
        std::thread::spawn(poll_loop);
        stream_loop();
    }
}

#[cfg(all(feature = "window", not(test)))]
fn stream_loop() {
    let (mut last_peer, mut sent_state): (String, HashMap<String, (usize, u64)>) = (String::new(), HashMap::new());
    let (lock, cv) = &*WAKE;
    loop {
        if let Some(peer) = mem_sync::primary_server_peer() {
            let full_sync = peer.id != last_peer;
            if full_sync {
                sent_state.clear();
            }
            let (mut batch, mut seen) = (Vec::new(), HashSet::new());
            for c in collect_local_chats(MAX_SAVED_STREAMED, true) {
                seen.insert(c.chat_id.clone());
                let (mhash, prev) = (chat_meta_hash(&c), sent_state.get(&c.chat_id).copied());
                if !full_sync && prev == Some((c.total_events, mhash)) {
                    continue;
                }
                let (events_mode, append_from, evs) = match prev {
                    Some((pt, _)) if !full_sync && c.total_events == pt => ("meta", None, Vec::new()),
                    Some((pt, _)) if !full_sync && c.total_events > pt && pt >= c.base_position => ("append", Some(pt), c.events[pt - c.base_position..].to_vec()),
                    _ => ("replace", None, c.events.clone()),
                };
                let mut item = c.to_json();
                (item["events_mode"], item["append_from"], item["events"]) = (json!(events_mode), json!(append_from), json!(evs));
                batch.push(item);
                sent_state.insert(c.chat_id, (c.total_events, mhash));
            }
            let removed: Vec<String> = sent_state.keys().filter(|k| !seen.contains(*k)).cloned().collect();
            removed.iter().for_each(|r| { sent_state.remove(r); });
            if full_sync || !batch.is_empty() || !removed.is_empty() {
                let projs: Vec<Value> = crate::projects::list().into_iter()
                    .filter_map(|p| p["path"].as_str().map(|path| json!({"projectId": project_id(path), "name": p["name"].as_str().unwrap_or("")}))).collect();
                let payload = json!({"machine_id": local_node_id(), "machine_name": local_machine_name(), "full_sync": full_sync, "projects": projs, "chats": batch, "removed": removed});
                if mem_sync::remote_post(&peer.id, "/api/chat-relay/push", &payload).and_then(|v| v["ok"].as_bool()) == Some(true) {
                    last_peer = peer.id;
                } else {
                    last_peer.clear();
                    sent_state.clear();
                }
            }
        } else {
            last_peer.clear();
            sent_state.clear();
        }
        let woken = {
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            if !*g {
                g = cv.wait_timeout(g, STREAM_HEARTBEAT).unwrap_or_else(|e| e.into_inner()).0;
            }
            std::mem::replace(&mut *g, false)
        };
        if woken {
            std::thread::sleep(STREAM_DEBOUNCE);
            if let Ok(mut g2) = lock.lock() {
                *g2 = false;
            }
        }
    }
}

#[cfg(all(feature = "window", not(test)))]
fn poll_loop() {
    let book = crate::remote_client::book();
    loop {
        let Some(peer) = mem_sync::primary_server_peer() else { std::thread::sleep(Duration::from_secs(3)); continue };
        let path = format!("/api/chat-relay/poll?machine={}&wait=20", encode_query_component(&local_node_id()));
        let ans = crate::remote_client::forward_within(book, &peer.id, "GET", &path, &[], &[], Duration::from_secs(35));
        if ans.status != 200 {
            if ans.status == 0 || ans.status >= 500 {
                mem_sync::invalidate_server_peer();
            }
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        let Ok(v) = serde_json::from_reader::<_, Value>(ans.body) else { std::thread::sleep(Duration::from_secs(2)); continue };
        for cmd in v["commands"].as_array().into_iter().flatten() {
            let Some(cmd_id) = cmd["cmd_id"].as_str().map(str::to_string) else { continue };
            let (payload, peer_id) = (cmd["payload"].clone(), peer.id.clone());
            std::thread::spawn(move || {
                let ack = match execute_local_command(&payload) {
                    Ok(result) => json!({"cmd_id": cmd_id, "ok": true, "result": result}),
                    Err((code, err)) => json!({"cmd_id": cmd_id, "ok": false, "code": code, "error": err}),
                };
                let _ = mem_sync::remote_post(&peer_id, "/api/chat-relay/ack", &ack);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn incremental_push_delta_and_read_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_stream_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = RelayHub::open(&tmp);

        // Initial snapshot from Alex's laptop (verified device header overrides spoofed machine_id)
        let r1 = hub.handle_push(
            &json!({
                "machine_id": "spoofed-id",
                "machine_name": "Alex MacBook",
                "full_sync": true,
                "chats": [{
                    "chat_id": "c100",
                    "project_id": "p1234567890ab",
                    "project_name": "game",
                    "title": "Fix lobby UI",
                    "status": "working",
                    "latest_run_id": "r1000",
                    "ai": "claude",
                    "model": "sonnet",
                    "runtime_mode": "approval-required",
                    "updated_at": 100.0,
                    "total_events": 2,
                    "events_mode": "replace",
                    "events": [
                        {"kind": "user", "text": "Fix the lobby button"},
                        {"kind": "appcard", "card": "secret-card-id", "title": "Allow?"}
                    ]
                }]
            }),
            Some("alex-mac"),
        );
        assert_eq!(r1["ok"], true);
        assert_eq!(r1["machine"], "alex-mac");

        // Incremental delta append
        let r2 = hub.handle_push(
            &json!({
                "machine_name": "Alex MacBook",
                "chats": [{
                    "chat_id": "c100",
                    "project_id": "p1234567890ab",
                    "title": "Fix lobby UI",
                    "status": "idle",
                    "latest_run_id": "r1000",
                    "ai": "claude",
                    "updated_at": 110.0,
                    "total_events": 3,
                    "events_mode": "append",
                    "append_from": 2,
                    "events": [{"kind": "text", "text": "Done! Button aligned."}]
                }]
            }),
            Some("alex-mac"),
        );
        assert_eq!(r2["ok"], true);

        let listed = hub.list_chats(None, None, false);
        let chats = listed["chats"].as_array().unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0]["chatId"], "alex-mac~c100");
        assert_eq!(chats[0]["machineName"], "Alex MacBook");
        assert_eq!(chats[0]["status"], "idle");

        // Read messages view & activity view (verifying card id was stripped)
        let read_msg = hub.read_chat("alex-mac", "c100", &Map::new()).unwrap();
        let items = read_msg["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["text"], "Fix the lobby button");
        assert_eq!(items[1]["text"], "Done! Button aligned.");

        let mut act_params = Map::new();
        act_params.insert("view".into(), json!("activity"));
        let read_act = hub.read_chat("alex-mac", "c100", &act_params).unwrap();
        assert!(!read_act.to_string().contains("secret-card-id"), "appcard secret card id must be stripped");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn command_relay_wakes_poller_and_returns_ack_and_enforces_owner() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_cmd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = Arc::new(RelayHub::open(&tmp));

        // Seed machine stream
        hub.handle_push(&json!({"machine_name": "Peer PC", "chats": []}), Some("peer-pc"));

        // Offline computer must reject immediately
        let offline_err = hub.dispatch_command("peer-pc", json!({"action": "send"}), Duration::from_secs(2));
        assert!(offline_err.is_err());

        // Start desktop poller thread
        let hub_poll = hub.clone();
        let poller = std::thread::spawn(move || {
            let polled = hub_poll.handle_poll("peer-pc", 5.0);
            let cmds = polled["commands"].as_array().unwrap();
            assert_eq!(cmds.len(), 1);
            let cmd_id = cmds[0]["cmd_id"].as_str().unwrap();
            // Wrong device cannot spoof ack
            let bad = hub_poll.handle_ack(&json!({"cmd_id": cmd_id, "ok": true, "result": {}}), Some("other-pc"));
            assert_eq!(bad["ok"], false);
            // Real owner acks cleanly
            let good = hub_poll.handle_ack(
                &json!({"cmd_id": cmd_id, "ok": true, "result": {"chatId": "c9", "title": "Remote chat", "delivery": "started", "status": "working"}}),
                Some("peer-pc"),
            );
            assert_eq!(good["ok"], true);
        });

        // Wait briefly for poller to register active_polls > 0
        std::thread::sleep(Duration::from_millis(60));
        let res = hub
            .dispatch_command("peer-pc", json!({"action": "send", "chat_id": "c9", "message": "hello"}), Duration::from_secs(3))
            .unwrap();
        poller.join().unwrap();

        assert_eq!(res["chatId"], "peer-pc~c9");
        assert_eq!(res["machine"], "peer-pc");
        assert_eq!(res["machineName"], "Peer PC");
        assert_eq!(res["delivery"], "started");
        assert_eq!(res["link"], "[Remote chat](fridae://chat/peer-pc~c9)");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_launch_on_another_computer_goes_into_its_project_of_the_same_name() {
        assert_eq!(launch_name(&json!({"action": "launch", "project_name": " fridae "})).as_deref(), Some("fridae"));
        assert_eq!(launch_name(&json!({"action": "launch", "project_id": "p9", "project_name": "fridae"})), None, "an id wins");
        assert_eq!(launch_name(&json!({"action": "send", "project_name": "fridae"})), None);

        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_by_name_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = Arc::new(RelayHub::open(&tmp));
        // a computer still on an older Fridae: it sends its projects, but looks up only ids, and says nothing when none
        hub.handle_push(&json!({"machine_name": "Mac", "chats": [], "projects": [{"projectId": "p-shop", "name": "Shop"}, {"projectId": "p-fridae", "name": "fridae"}]}), Some("old-mac"));
        let launch = |name: &'static str, answer: Value| {
            let hub_poll = hub.clone();
            let poller = std::thread::spawn(move || {
                let polled = hub_poll.handle_poll("old-mac", 5.0);
                let cmd = polled["commands"][0].clone();
                hub_poll.handle_ack(&json!({"cmd_id": cmd["cmd_id"], "ok": true, "result": answer}), Some("old-mac"));
                cmd["payload"].clone()
            });
            std::thread::sleep(Duration::from_millis(60));
            let res = hub.dispatch_command("old-mac", json!({"action": "launch", "title": "T", "project_id": null, "project_name": name}), Duration::from_secs(3)).unwrap();
            (poller.join().unwrap(), res)
        };
        let (sent, res) = launch("Fridae", json!({"chatId": "c1", "title": "T", "projectId": "p-fridae"}));
        assert_eq!(sent["project_id"], "p-fridae", "the server found the id by name");
        assert!(res.get("note").is_none(), "{res}");
        let (sent, res) = launch("Garden", json!({"chatId": "c2", "title": "T", "projectId": null}));
        assert!(sent["project_id"].is_null());
        assert!(res["note"].as_str().unwrap().contains("no project called \"Garden\""), "{res}");
        let _ = fs::remove_dir_all(&tmp);

        // this computer itself, by name, as a newer Fridae does on its side
        let dir = crate::paths::test_dir("relay-by-name");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.display().to_string();
        crate::projects::add(&path, Some("plain")).unwrap();
        crate::projects::rename(&path, "Lake Day").unwrap();
        let got = execute_local_command(&json!({"action": "launch", "title": "By name", "project_id": null, "project_name": "lake day"})).unwrap();
        assert_eq!(got["projectId"], project_id(&path));
        assert!(got.get("note").is_none());
        let none = execute_local_command(&json!({"action": "launch", "title": "No such", "project_name": "Nowhere"})).unwrap();
        assert!(none["projectId"].is_null());
        assert!(none["note"].as_str().unwrap().contains("Nowhere"));
        for c in [&got, &none] {
            let cid = c["chatId"].as_str().unwrap();
            agents::remove_agent(cid);
            crate::chat_db::ChatDb::shared().purge_chat(cid);
        }
        crate::projects::forget(&path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn qualified_chat_ids_split_at_the_tilde() {
        assert_eq!(split_qualified("alex-mac~c123"), Some(("alex-mac", "c123")));
        assert_eq!(split_qualified("c123"), None);
    }

    #[test]
    fn wait_chat_wakes_immediately_when_remote_stream_finishes_and_now_block_shows_machine() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_wait_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = Arc::new(RelayHub::open(&tmp));

        hub.handle_push(
            &json!({
                "machine_name": "Sam PC",
                "chats": [{
                    "chat_id": "c77",
                    "project_id": "pabcdef123456",
                    "title": "Build map",
                    "status": "working",
                    "latest_run_id": "r42",
                    "ai": "gemini",
                    "updated_at": 200.0,
                    "events": [{"kind": "user", "text": "Build it"}]
                }]
            }),
            Some("sam-pc"),
        );

        let listed = hub.list_chats(None, None, false);
        let now_txt = crate::app_mcp::tools::now_block(&[], listed["chats"].as_array().unwrap(), "c-local");
        assert!(now_txt.contains("Build map · sam-pc~c77 · pabcdef123456 · gemini · on Sam PC"), "{now_txt}");

        let hub_bg = hub.clone();
        let pusher = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            hub_bg.handle_push(
                &json!({
                    "machine_name": "Sam PC",
                    "chats": [{
                        "chat_id": "c77",
                        "project_id": "pabcdef123456",
                        "title": "Build map",
                        "status": "idle",
                        "latest_run_id": "r42",
                        "ai": "gemini",
                        "updated_at": 205.0,
                        "total_events": 2,
                        "events_mode": "append",
                        "append_from": 1,
                        "events": [{"kind": "text", "text": "Map finished!"}]
                    }]
                }),
                Some("sam-pc"),
            );
        });

        let waited = hub.wait_chat("sam-pc", "c77", Some("r42"), Duration::from_secs(3)).unwrap();
        pusher.join().unwrap();
        assert_eq!(waited["timedOut"], false);
        assert_eq!(waited["status"], "idle");
        assert_eq!(waited["chatId"], "sam-pc~c77");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn removed_prunes_ghost_and_list_chats_suppresses_closed_duplicate_of_open_local() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_removed_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = RelayHub::open(&tmp);

        let local = agents::new_background_chat("Moved here", None).unwrap();
        let local_id = local.id.clone();

        hub.handle_push(
            &json!({
                "machine_name": "Mac",
                "chats": [
                    {
                        "chat_id": local_id,
                        "title": "Moved here",
                        "status": "closed",
                        "closed": true,
                        "updated_at": 100.0,
                        "events": [{"kind": "user", "text": "hi"}]
                    },
                    {
                        "chat_id": "c_other",
                        "title": "Stays",
                        "status": "idle",
                        "closed": false,
                        "updated_at": 200.0,
                        "events": [{"kind": "user", "text": "yo"}]
                    }
                ]
            }),
            Some("mac-1"),
        );

        let listed1 = hub.list_chats(None, None, false);
        let ids1: Vec<&str> = listed1["chats"].as_array().unwrap().iter().filter_map(|c| c["chatId"].as_str()).collect();
        assert!(!ids1.iter().any(|id| id.ends_with(&local_id)), "closed duplicate of open local chat must be suppressed: {ids1:?}");
        assert!(ids1.contains(&"mac-1~c_other"));

        // Now test removed array prunes entry completely
        hub.handle_push(&json!({"machine_name": "Mac", "removed": ["c_other"]}), Some("mac-1"));
        let listed2 = hub.list_chats(None, None, false);
        let ids2: Vec<&str> = listed2["chats"].as_array().unwrap().iter().filter_map(|c| c["chatId"].as_str()).collect();
        assert!(!ids2.contains(&"mac-1~c_other"), "removed chat must be pruned from hub: {ids2:?}");

        agents::remove_agent(&local_id);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn poll_with_non_finite_wait_does_not_panic() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_nan_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = RelayHub::open(&tmp);
        for (n, wait) in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY].into_iter().enumerate() {
            let cmd_id = format!("cmd-nan-{n}");
            {
                let mut st = hub.lock();
                st.queues.entry("dev1".into()).or_default().push_back(PendingCommand {
                    cmd_id: cmd_id.clone(),
                    payload: json!({"action": "send"}),
                    created_at: Instant::now(),
                });
                st.acks.insert(cmd_id.clone(), None);
            }
            // a queued command drains at once: `Duration::from_secs_f64(NaN/inf)` used to panic here
            let v = hub.handle_poll("dev1", wait);
            assert_eq!(v["ok"], true);
            assert_eq!(v["commands"][0]["cmd_id"], cmd_id);
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn read_before_negative_does_not_return_the_newest_tail() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_neg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = RelayHub::open(&tmp);
        hub.handle_push(
            &json!({
                "machine_name": "Neg PC",
                "chats": [{
                    "chat_id": "c55",
                    "title": "Tail",
                    "status": "idle",
                    "updated_at": 1.0,
                    "events": [{"kind": "text", "text": "one"}, {"kind": "text", "text": "two"}]
                }]
            }),
            Some("neg-pc"),
        );
        let mut params = Map::new();
        params.insert("beforePosition".into(), json!(-1));
        let out = hub.read_chat("neg-pc", "c55", &params).unwrap();
        assert_eq!(out["items"].as_array().unwrap().len(), 0);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn relayed_command_keeps_the_remote_error_code() {
        let tmp = std::env::temp_dir().join(format!("fridae_chat_relay_code_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hub = Arc::new(RelayHub::open(&tmp));
        hub.handle_push(&json!({"machine_name": "Peer PC", "chats": []}), Some("peer-pc"));
        let hub_poll = hub.clone();
        let poller = std::thread::spawn(move || {
            let polled = hub_poll.handle_poll("peer-pc", 5.0);
            let cmd_id = polled["commands"][0]["cmd_id"].as_str().unwrap().to_string();
            let acked = hub_poll.handle_ack(
                &json!({"cmd_id": cmd_id, "ok": false, "code": "runtime_mode_escalation_denied", "error": "Target runs with broader access."}),
                Some("peer-pc"),
            );
            assert_eq!(acked["ok"], true);
        });
        std::thread::sleep(Duration::from_millis(60));
        let err = hub
            .dispatch_command("peer-pc", json!({"action": "send", "chat_id": "c9", "message": "hi"}), Duration::from_secs(3))
            .unwrap_err();
        poller.join().unwrap();
        assert_eq!(err.0, "runtime_mode_escalation_denied");
        let _ = fs::remove_dir_all(&tmp);
    }
}
