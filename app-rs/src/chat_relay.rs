//! Hub-and-spoke cross-computer chat streaming & command relay.
//!
//! Mirrors Fridae's server-authoritative memory design: every paired desktop computer continuously
//! streams its chat metadata and incremental message deltas up to the always-on server
//! (`POST /api/chat-relay/push`), and holds an outbound long-poll (`GET /api/chat-relay/poll`) so
//! agents running on the server OR on any other paired computer can list, read, message, wait for,
//! launch, or interrupt chats across computers — even behind NAT or without inbound ports.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Condvar, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

use crate::{
    agents::{self, Agent, Ask, Sender},
    app_mcp::{access, chat_link, project_id, run_id},
    memory::{encode_query_component, local_node_id, now_ms, sync as mem_sync},
    paths,
    remote_common,
};

pub const SEP: char = '~';
const RELAY_DIR: &str = "chat-relay";
const MACHINES_FILE: &str = "machines.json";
const MAX_EVENTS_PER_CHAT: usize = 400;
const MAX_CHATS_PER_MACHINE: usize = 120;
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
    if !machine_id_ok(m) || c.trim().is_empty() {
        return None;
    }
    Some((m, c.trim()))
}

/// Joins a machine id and a raw chat id into `<machine_id>~<chat_id>`.
pub fn qualify(machine_id: &str, chat_id: &str) -> String {
    format!("{machine_id}{SEP}{chat_id}")
}

pub fn machine_id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn clean_name(raw: &str, fallback: &str) -> String {
    let n: String = raw.chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_string();
    if n.is_empty() { fallback.to_string() } else { n }
}

pub fn local_machine_name() -> String {
    let id = remote_common::identity();
    clean_name(id["name"].as_str().unwrap_or(""), &local_node_id())
}

fn sanitize_event(ev: &Value) -> Option<Value> {
    let kind = ev["kind"].as_str()?;
    let mut v = ev.clone();
    crate::app_mcp::keys::global().redact_value(&mut v);
    if matches!(kind, "appcard" | "appcard_done")
        && let Some(obj) = v.as_object_mut()
    {
        obj.remove("card");
    }
    Some(v)
}

#[derive(Clone, Debug)]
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
    fn to_json(&self) -> Value {
        json!({
            "chat_id": self.chat_id,
            "project_id": self.project_id,
            "project_name": self.project_name,
            "title": self.title,
            "status": self.status,
            "latest_run_id": self.latest_run_id,
            "ai": self.ai,
            "model": self.model,
            "runtime_mode": self.runtime_mode,
            "interaction_mode": self.interaction_mode,
            "parent_chat_id": self.parent_chat_id,
            "subagent": self.subagent,
            "updated_at": self.updated_at,
            "closed": self.closed,
            "total_events": self.total_events,
            "base_position": self.base_position,
            "events": self.events,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let chat_id = paths::base_name(v["chat_id"].as_str()?);
        if chat_id.is_empty() {
            return None;
        }
        let events: Vec<Value> = v["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(sanitize_event)
            .collect();
        let total_events = v["total_events"].as_u64().map(|n| n as usize).unwrap_or(events.len());
        let base_position = v["base_position"]
            .as_u64()
            .map(|n| n as usize)
            .unwrap_or_else(|| total_events.saturating_sub(events.len()));
        Some(StreamedChat {
            chat_id,
            project_id: v["project_id"].as_str().map(str::to_string),
            project_name: v["project_name"].as_str().map(str::to_string),
            title: clean_name(v["title"].as_str().unwrap_or("Chat"), "Chat"),
            status: match v["status"].as_str() {
                Some("working" | "idle" | "closed") => v["status"].as_str().unwrap().to_string(),
                _ => if v["closed"].as_bool().unwrap_or(false) { "closed".into() } else { "idle".into() },
            },
            latest_run_id: v["latest_run_id"].as_str().map(str::to_string),
            ai: v["ai"].as_str().unwrap_or("claude").to_string(),
            model: v["model"].as_str().map(str::to_string),
            runtime_mode: match v["runtime_mode"].as_str() {
                Some("full-access") => "full-access".into(),
                _ => "approval-required".into(),
            },
            interaction_mode: v["interaction_mode"].as_str().unwrap_or("default").to_string(),
            parent_chat_id: v["parent_chat_id"].as_str().map(str::to_string),
            subagent: v["subagent"].as_bool().unwrap_or(false),
            updated_at: v["updated_at"].as_f64().unwrap_or(0.0),
            closed: v["closed"].as_bool().unwrap_or(false),
            total_events,
            base_position,
            events,
        })
    }

    fn cap_events(&mut self) {
        if self.events.len() > MAX_EVENTS_PER_CHAT {
            let drop_n = self.events.len() - MAX_EVENTS_PER_CHAT;
            self.events.drain(..drop_n);
            self.base_position = self.base_position.saturating_add(drop_n);
        }
        if self.total_events < self.base_position + self.events.len() {
            self.total_events = self.base_position + self.events.len();
        }
    }

    fn list_item(&self, machine_id: &str, machine_name: &str, online: bool) -> Value {
        let qid = qualify(machine_id, &self.chat_id);
        let parent_qid = self.parent_chat_id.as_deref().map(|p| qualify(machine_id, p));
        json!({
            "chatId": qid,
            "machine": machine_id,
            "machineName": machine_name,
            "online": online,
            "projectId": self.project_id,
            "projectName": self.project_name,
            "title": self.title,
            "link": chat_link(&qid, &self.title),
            "status": self.status,
            "latestRunId": self.latest_run_id,
            "ai": self.ai,
            "model": self.model,
            "runtimeMode": self.runtime_mode,
            "interactionMode": self.interaction_mode,
            "parentChatId": parent_qid,
            "subagent": self.subagent,
            "itemCount": self.total_events,
            "updatedAt": self.updated_at,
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
    pub fn shared() -> &'static Self {
        &SHARED
    }

    pub fn open(dir: &Path) -> Self {
        let mut machines = BTreeMap::new();
        let path = dir.join(MACHINES_FILE);
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(arr) = v["machines"].as_array()
        {
            for m in arr {
                let Some(mid) = m["machine_id"].as_str().filter(|s| machine_id_ok(s)) else { continue };
                let name = clean_name(m["machine_name"].as_str().unwrap_or(mid), mid);
                let mut chats = BTreeMap::new();
                if let Some(carr) = m["chats"].as_array() {
                    for c in carr {
                        if let Some(sc) = StreamedChat::from_json(c) {
                            chats.insert(sc.chat_id.clone(), sc);
                        }
                    }
                }
                machines.insert(
                    mid.to_string(),
                    MachineStream {
                        machine_id: mid.to_string(),
                        machine_name: name,
                        last_seen_ms: m["last_seen_ms"].as_u64().unwrap_or(0),
                        last_poll_ms: 0,
                        active_polls: 0,
                        projects: m["projects"].as_array().cloned().unwrap_or_default(),
                        chats,
                    },
                );
            }
        }
        RelayHub {
            dir: dir.to_path_buf(),
            state: Mutex::new(RelayState {
                machines,
                queues: HashMap::new(),
                pending_owner: HashMap::new(),
                acks: HashMap::new(),
                last_persist: Instant::now() - PERSIST_MIN_INTERVAL,
                dirty: false,
            }),
            stream_cv: Condvar::new(),
            cmd_cv: Condvar::new(),
            ack_cv: Condvar::new(),
        }
    }

    fn persist_locked(&self, st: &mut RelayState, force: bool) {
        if !st.dirty {
            return;
        }
        if !force && st.last_persist.elapsed() < PERSIST_MIN_INTERVAL {
            return;
        }
        let machines: Vec<Value> = st
            .machines
            .values()
            .map(|m| {
                json!({
                    "machine_id": m.machine_id,
                    "machine_name": m.machine_name,
                    "last_seen_ms": m.last_seen_ms,
                    "projects": m.projects,
                    "chats": m.chats.values().map(StreamedChat::to_json).collect::<Vec<_>>(),
                })
            })
            .collect();
        let payload = json!({
            "version": 1,
            "updated_at": now_ms(),
            "machines": machines,
        });
        if fs::create_dir_all(&self.dir).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
            }
            if let Ok(raw) = serde_json::to_string(&payload) {
                let _ = remote_common::write_private(&self.dir.join(MACHINES_FILE), raw.as_bytes());
            }
        }
        st.last_persist = Instant::now();
        st.dirty = false;
    }

    /// Ingests a snapshot or incremental delta of chats streamed from a paired computer.
    pub fn handle_push(&self, body: &Value, verified_device: Option<&str>) -> Value {
        let raw_id = verified_device
            .filter(|s| !s.is_empty())
            .or_else(|| body["machine_id"].as_str())
            .unwrap_or("")
            .trim();
        if !machine_id_ok(raw_id) {
            return json!({"ok": false, "error": "Invalid machine_id."});
        }
        let name = clean_name(body["machine_name"].as_str().unwrap_or(raw_id), raw_id);
        let full_sync = body["full_sync"].as_bool().unwrap_or(false);
        let now = now_ms();

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = st.machines.entry(raw_id.to_string()).or_insert_with(|| MachineStream {
            machine_id: raw_id.to_string(),
            machine_name: name.clone(),
            last_seen_ms: now,
            last_poll_ms: 0,
            active_polls: 0,
            projects: Vec::new(),
            chats: BTreeMap::new(),
        });
        entry.machine_name = name;
        entry.last_seen_ms = now;
        if let Some(projs) = body["projects"].as_array() {
            entry.projects = projs.iter().take(200).cloned().collect();
        }

        let mut seen_open = Vec::new();
        let mut updated = 0usize;
        if let Some(chats) = body["chats"].as_array() {
            for item in chats {
                let Some(cid) = item["chat_id"].as_str().map(paths::base_name).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if !item["closed"].as_bool().unwrap_or(false) {
                    seen_open.push(cid.clone());
                }
                let mode = item["events_mode"].as_str().unwrap_or("replace");
                let append_from = item["append_from"].as_u64().map(|n| n as usize);
                let incoming_events: Vec<Value> = item["events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(sanitize_event)
                    .collect();

                let chat = entry.chats.entry(cid.clone()).or_insert_with(|| StreamedChat {
                    chat_id: cid.clone(),
                    project_id: None,
                    project_name: None,
                    title: "Chat".into(),
                    status: "idle".into(),
                    latest_run_id: None,
                    ai: "claude".into(),
                    model: None,
                    runtime_mode: "approval-required".into(),
                    interaction_mode: "default".into(),
                    parent_chat_id: None,
                    subagent: false,
                    updated_at: 0.0,
                    closed: false,
                    total_events: 0,
                    base_position: 0,
                    events: Vec::new(),
                });

                chat.project_id = item["project_id"].as_str().map(str::to_string);
                chat.project_name = item["project_name"].as_str().map(str::to_string);
                chat.title = clean_name(item["title"].as_str().unwrap_or(&chat.title), "Chat");
                chat.closed = item["closed"].as_bool().unwrap_or(false);
                chat.status = match item["status"].as_str() {
                    Some("working" | "idle" | "closed") => item["status"].as_str().unwrap().to_string(),
                    _ => if chat.closed { "closed".into() } else { "idle".into() },
                };
                chat.latest_run_id = item["latest_run_id"].as_str().map(str::to_string);
                if let Some(ai) = item["ai"].as_str() {
                    chat.ai = ai.to_string();
                }
                chat.model = item["model"].as_str().map(str::to_string);
                chat.runtime_mode = match item["runtime_mode"].as_str() {
                    Some("full-access") => "full-access".into(),
                    _ => "approval-required".into(),
                };
                chat.interaction_mode = item["interaction_mode"].as_str().unwrap_or("default").to_string();
                chat.parent_chat_id = item["parent_chat_id"].as_str().map(str::to_string);
                chat.subagent = item["subagent"].as_bool().unwrap_or(false);
                chat.updated_at = item["updated_at"].as_f64().unwrap_or(chat.updated_at);

                match mode {
                    "append" if append_from == Some(chat.total_events) => {
                        chat.events.extend(incoming_events);
                        chat.total_events = item["total_events"]
                            .as_u64()
                            .map(|n| n as usize)
                            .unwrap_or(chat.base_position + chat.events.len());
                    }
                    "meta" => {
                        if let Some(te) = item["total_events"].as_u64() {
                            chat.total_events = te as usize;
                        }
                    }
                    _ => {
                        let te = item["total_events"].as_u64().map(|n| n as usize).unwrap_or(incoming_events.len());
                        let bp = item["base_position"]
                            .as_u64()
                            .map(|n| n as usize)
                            .unwrap_or_else(|| te.saturating_sub(incoming_events.len()));
                        chat.events = incoming_events;
                        chat.total_events = te;
                        chat.base_position = bp;
                    }
                }
                chat.cap_events();
                updated += 1;
            }
        }
        if let Some(removed) = body["removed"].as_array() {
            for r in removed {
                if let Some(cid) = r.as_str().map(paths::base_name) {
                    entry.chats.remove(&cid);
                }
            }
        }
        if full_sync {
            for c in entry.chats.values_mut() {
                if !c.closed && !seen_open.contains(&c.chat_id) {
                    c.closed = true;
                    c.status = "closed".into();
                }
            }
        }
        entry.trim_chats();
        st.dirty = true;
        self.persist_locked(&mut st, false);
        self.stream_cv.notify_all();
        json!({"ok": true, "machine": raw_id, "updated": updated})
    }

    /// Long-poll endpoint called by a paired desktop computer to receive agent commands immediately.
    pub fn handle_poll(&self, machine_id: &str, wait_secs: f64) -> Value {
        if !machine_id_ok(machine_id) {
            return json!({"ok": false, "error": "Invalid machine_id."});
        }
        let wait = Duration::from_secs_f64(wait_secs.clamp(0.0, 25.0));
        let deadline = Instant::now() + wait;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        let m = st.machines.entry(machine_id.to_string()).or_insert_with(|| MachineStream {
            machine_id: machine_id.to_string(),
            machine_name: machine_id.to_string(),
            last_seen_ms: now,
            last_poll_ms: now,
            active_polls: 0,
            projects: Vec::new(),
            chats: BTreeMap::new(),
        });
        m.last_poll_ms = now;
        m.active_polls += 1;

        let cmds = loop {
            let mut expired = Vec::new();
            let mut drained = Vec::new();
            if let Some(q) = st.queues.get_mut(machine_id) {
                let cutoff = Instant::now() - Duration::from_secs(60);
                while q.front().is_some_and(|c| c.created_at < cutoff) {
                    if let Some(old) = q.pop_front() {
                        expired.push(old.cmd_id);
                    }
                }
                if !q.is_empty() {
                    drained = q
                        .drain(..)
                        .map(|c| json!({"cmd_id": c.cmd_id, "payload": c.payload}))
                        .collect();
                }
            }
            for old_id in expired {
                st.pending_owner.remove(&old_id);
            }
            if !drained.is_empty() {
                break drained;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Vec::new();
            }
            let (guard, _) = self.cmd_cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner());
            st = guard;
        };

        if let Some(m) = st.machines.get_mut(machine_id) {
            m.active_polls = m.active_polls.saturating_sub(1);
            m.last_poll_ms = now_ms();
        }
        json!({"ok": true, "commands": cmds})
    }

    /// Receives a desktop computer's execution result for a previously polled command.
    pub fn handle_ack(&self, body: &Value, verified_device: Option<&str>) -> Value {
        let Some(cmd_id) = body["cmd_id"].as_str().filter(|s| !s.is_empty()) else {
            return json!({"ok": false, "error": "Missing cmd_id."});
        };
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dev) = verified_device.filter(|s| !s.is_empty())
            && st.pending_owner.get(cmd_id).map(String::as_str) != Some(dev)
        {
            return json!({"ok": false, "error": "Command does not belong to this computer."});
        }
        st.pending_owner.remove(cmd_id);
        let ack = CommandAck {
            ok: body["ok"].as_bool().unwrap_or(false),
            result: body["result"].clone(),
            error: body["error"].as_str().map(str::to_string),
        };
        if let Some(slot) = st.acks.get_mut(cmd_id) {
            *slot = Some(ack);
            self.ack_cv.notify_all();
            json!({"ok": true})
        } else {
            json!({"ok": false, "error": "Unknown or expired command."})
        }
    }

    /// Resolves a machine by exact id or case-insensitive display name.
    pub fn resolve_machine(&self, query: &str) -> Option<(String, String, bool)> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        let own_id = local_node_id();
        let own_name = local_machine_name();
        if q == own_id || q.eq_ignore_ascii_case(&own_name) {
            return Some((own_id, own_name, true));
        }
        let now = now_ms();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.machines
            .values()
            .find(|m| m.machine_id == q || m.machine_name.eq_ignore_ascii_case(q))
            .map(|m| (m.machine_id.clone(), m.machine_name.clone(), m.is_online(now)))
    }

    /// Lists all streamed chats across other paired computers plus (optionally) this server's own chats.
    pub fn list_chats(&self, exclude_machine: Option<&str>, machine_filter: Option<&str>, include_local_server: bool) -> Value {
        let local_open: std::collections::HashSet<String> = agents::agents().into_iter().map(|a| a.id.clone()).collect();
        let now = now_ms();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut machines_out = Vec::new();
        let mut chats_out = Vec::new();

        for m in st.machines.values() {
            if exclude_machine.is_some_and(|ex| ex == m.machine_id) {
                continue;
            }
            let online = m.is_online(now);
            machines_out.push(json!({
                "id": m.machine_id,
                "name": m.machine_name,
                "online": online,
                "last_seen_ms": m.last_seen_ms,
                "chat_count": m.chats.len(),
                "projects": m.projects,
            }));
            if let Some(mf) = machine_filter.filter(|s| !s.is_empty())
                && m.machine_id != mf
                && !m.machine_name.eq_ignore_ascii_case(mf)
            {
                continue;
            }
            for c in m.chats.values() {
                if c.closed && local_open.contains(&c.chat_id) {
                    continue;
                }
                chats_out.push(c.list_item(&m.machine_id, &m.machine_name, online));
            }
        }
        drop(st);

        // Also expose this server's own local chats to paired desktop callers (never duplicating back to itself).
        if include_local_server {
            let own_id = local_node_id();
            let own_name = local_machine_name();
            if exclude_machine != Some(own_id.as_str()) {
                machines_out.push(json!({
                    "id": own_id,
                    "name": own_name,
                    "online": true,
                    "last_seen_ms": now,
                    "server": true,
                }));
                let matches_filter = machine_filter
                    .filter(|s| !s.is_empty())
                    .is_none_or(|mf| mf == own_id || own_name.eq_ignore_ascii_case(mf));
                if matches_filter {
                    for sc in collect_local_chats(MAX_SAVED_STREAMED, false) {
                        chats_out.push(sc.list_item(&own_id, &own_name, true));
                    }
                }
            }
        }

        chats_out.sort_by(|a, b| b["updatedAt"].as_f64().unwrap_or(0.0).total_cmp(&a["updatedAt"].as_f64().unwrap_or(0.0)));
        json!({"ok": true, "machines": machines_out, "chats": chats_out})
    }

    /// Reads a streamed chat (or this server's own local chat) in exact `chat_read` output shape.
    pub fn read_chat(&self, machine_id: &str, raw_chat_id: &str, params: &Map<String, Value>) -> Result<Value, (String, String)> {
        let now = now_ms();
        let (chat_meta, events, base_position, machine_name, online) = if machine_id == local_node_id() {
            let own_name = local_machine_name();
            let sc = collect_local_chat_by_id(raw_chat_id)
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No chat \"{raw_chat_id}\" on {own_name}.")))?;
            let meta = sc.list_item(machine_id, &own_name, true);
            (meta, sc.events, sc.base_position, own_name, true)
        } else {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let m = st
                .machines
                .get(machine_id)
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No streamed chats from computer \"{machine_id}\".")))?;
            let sc = m
                .chats
                .get(&paths::base_name(raw_chat_id))
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No chat \"{raw_chat_id}\" on {}.", m.machine_name)))?;
            let online = m.is_online(now);
            let meta = sc.list_item(&m.machine_id, &m.machine_name, online);
            (meta, sc.events.clone(), sc.base_position, m.machine_name.clone(), online)
        };

        let mut chat = chat_meta;
        chat["closed"] = json!(chat["status"] == "closed");
        chat["activeRunId"] = if chat["status"] == "working" { chat["latestRunId"].clone() } else { Value::Null };
        chat["machineName"] = json!(machine_name);
        chat["online"] = json!(online);

        let view = params.get("view").and_then(Value::as_str).unwrap_or("messages");
        let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100) as usize;
        let max = params.get("maxCharsPerItem").and_then(Value::as_u64).unwrap_or(4_000).clamp(1, 20_000) as usize;
        let after = params.get("afterPosition").and_then(Value::as_i64);
        let before = params.get("beforePosition").and_then(Value::as_i64);
        let offset = params.get("textOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let around = params.get("around").and_then(Value::as_u64).map(|a| a as usize);
        let radius = params.get("radius").and_then(Value::as_u64).unwrap_or(6).clamp(1, 50) as usize;
        let item_id = params.get("itemId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());

        let viewed: Vec<(usize, &Value)> = events
            .iter()
            .enumerate()
            .map(|(idx, e)| (base_position + idx, e))
            .filter(|(_, e)| view == "activity" || matches!(e["kind"].as_str(), Some("user" | "text" | "error")))
            .collect();

        let (mut picked, mut has_more, newest_first): (Vec<(usize, &Value)>, bool, bool) = if let Some(iid) = item_id {
            let pos = iid.strip_prefix('i').and_then(|p| p.parse::<usize>().ok());
            let hit = viewed
                .iter()
                .find(|(p, _)| Some(*p) == pos)
                .copied()
                .ok_or_else(|| ("invalid_request".to_string(), "That item is not in this chat's view. Read the chat again for item ids.".to_string()))?;
            (vec![hit], false, false)
        } else if let Some(c) = around {
            let before_v: Vec<(usize, &Value)> = viewed.iter().filter(|(p, _)| *p < c).copied().collect();
            let skip = before_v.len().saturating_sub(radius);
            let mut window: Vec<(usize, &Value)> = before_v.into_iter().skip(skip).collect();
            let later: Vec<(usize, &Value)> = viewed.iter().filter(|(p, _)| *p >= c).copied().collect();
            let take = radius + usize::from(later.first().is_some_and(|(p, _)| *p == c));
            let more = later.len() > take;
            window.extend(later.into_iter().take(take));
            (window, more, false)
        } else if let Some(a) = after {
            let later: Vec<(usize, &Value)> = viewed.iter().filter(|(p, _)| *p as i64 > a).copied().collect();
            let more = later.len() > limit;
            (later.into_iter().take(limit).collect(), more, false)
        } else {
            let upto = before.map(|b| b as usize).unwrap_or(usize::MAX);
            let earlier: Vec<(usize, &Value)> = viewed.iter().filter(|(p, _)| *p < upto).copied().collect();
            let skip = earlier.len().saturating_sub(limit);
            (earlier.into_iter().skip(skip).collect(), false, true)
        };

        let item_offset = if item_id.is_some() { offset } else { 0 };
        let shape = |picked: &[(usize, &Value)], has_more: bool| -> Value {
            let items: Vec<Value> = picked.iter().map(|(p, e)| format_read_item(*p, e, item_offset, max)).collect();
            let earlier = picked
                .first()
                .filter(|(first, _)| viewed.iter().any(|(p, _)| p < first))
                .map(|(p, _)| json!(p))
                .unwrap_or(Value::Null);
            json!({
                "chat": chat,
                "items": items,
                "nextPosition": picked.last().map(|(p, _)| json!(p)).unwrap_or(Value::Null),
                "hasMore": has_more,
                "earlierPosition": earlier,
            })
        };

        let mut out = shape(&picked, has_more);
        while out.to_string().len() > READ_BUDGET && !picked.is_empty() {
            if let Some(c) = around {
                let (first, last) = (picked[0].0, picked[picked.len() - 1].0);
                if c.abs_diff(first) > c.abs_diff(last) {
                    picked.remove(0);
                } else {
                    picked.pop();
                }
            } else if newest_first {
                picked.remove(0);
            } else {
                picked.pop();
            }
            has_more = true;
            out = shape(&picked, has_more);
        }
        Ok(out)
    }

    /// Waits on the live streamed status of a remote chat until idle/closed or timeout.
    pub fn wait_chat(&self, machine_id: &str, raw_chat_id: &str, run_filter: Option<&str>, timeout: Duration) -> Result<Value, (String, String)> {
        let qid = qualify(machine_id, raw_chat_id);
        let deadline = Instant::now() + timeout;
        if machine_id == local_node_id() {
            // Waiting on this server's own local chat
            loop {
                let Some(a) = agents::get(raw_chat_id) else {
                    return Ok(json!({"chatId": qid, "runId": null, "status": "idle", "timedOut": false}));
                };
                let cur_run = run_id(a.turn_started());
                let working = a.is_working();
                if !working || (run_filter.is_some() && cur_run.as_deref() != run_filter) {
                    return Ok(json!({"chatId": qid, "runId": cur_run, "status": if working { "working" } else { "idle" }, "timedOut": false}));
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(json!({"chatId": qid, "runId": cur_run, "status": "working", "timedOut": true}));
                }
                std::thread::sleep(left.min(Duration::from_millis(200)));
            }
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let m = st
                .machines
                .get(machine_id)
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No streamed chats from computer \"{machine_id}\".")))?;
            let sc = m
                .chats
                .get(&paths::base_name(raw_chat_id))
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No chat \"{raw_chat_id}\" on {}.", m.machine_name)))?;
            let working = sc.status == "working";
            if !working || (run_filter.is_some() && sc.latest_run_id.as_deref() != run_filter) {
                return Ok(json!({
                    "chatId": qid,
                    "machine": machine_id,
                    "machineName": m.machine_name,
                    "runId": sc.latest_run_id,
                    "status": sc.status,
                    "timedOut": false,
                }));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(json!({
                    "chatId": qid,
                    "machine": machine_id,
                    "machineName": m.machine_name,
                    "runId": sc.latest_run_id,
                    "status": "working",
                    "timedOut": true,
                }));
            }
            let (guard, _) = self.stream_cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner());
            st = guard;
        }
    }

    /// Enqueues a command (`send` | `launch` | `interrupt`) to a target computer and awaits its ack.
    pub fn dispatch_command(&self, machine_id: &str, payload: Value, timeout: Duration) -> Result<Value, (String, String)> {
        if machine_id == local_node_id() {
            return execute_local_command(&payload).map(|mut r| {
                qualify_command_result(&mut r, machine_id, &local_machine_name());
                r
            });
        }
        let cmd_id = format!("cmd-{}", remote_common::random_hex(8));
        let machine_name;
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_ms();
            let Some(m) = st.machines.get(machine_id) else {
                return Err(("chat_not_found".into(), format!("Computer \"{machine_id}\" is not connected to the server.")));
            };
            machine_name = m.machine_name.clone();
            if !m.is_online(now) {
                return Err((
                    "capability_denied".into(),
                    format!("Computer \"{machine_name}\" is offline right now and cannot receive messages."),
                ));
            }
            st.queues.entry(machine_id.to_string()).or_default().push_back(PendingCommand {
                cmd_id: cmd_id.clone(),
                payload,
                created_at: Instant::now(),
            });
            st.pending_owner.insert(cmd_id.clone(), machine_id.to_string());
            st.acks.insert(cmd_id.clone(), None);
            self.cmd_cv.notify_all();
        }

        let deadline = Instant::now() + timeout;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
            let (guard, _) = self.ack_cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner());
            st = guard;
        };

        match ack {
            Some(a) if a.ok => {
                let mut res = a.result;
                qualify_command_result(&mut res, machine_id, &machine_name);
                Ok(res)
            }
            Some(a) => Err(("invalid_request".into(), a.error.unwrap_or_else(|| format!("Computer \"{machine_name}\" refused the command.")))),
            None => Err(("capability_denied".into(), format!("Timed out waiting for computer \"{machine_name}\" to accept the message."))),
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

fn runtime_allows(caller_mode: &str, target_mode: &str) -> bool {
    caller_mode == "full-access" || target_mode != "full-access"
}

/// Executes an incoming relayed agent command (`send` | `launch` | `interrupt`) on THIS computer,
/// enforcing runtime-mode ceilings and tagging `Sender::Chat(from_chat)`.
pub fn execute_local_command(payload: &Value) -> Result<Value, (String, String)> {
    let action = payload["action"].as_str().unwrap_or("").trim();
    let caller_runtime = payload["caller_runtime_mode"].as_str().unwrap_or("approval-required");
    let from_chat = payload["from_chat"].as_str().unwrap_or("remote").trim().to_string();
    match action {
        "send" => {
            let chat_id = payload["chat_id"].as_str().map(paths::base_name).filter(|s| !s.is_empty())
                .ok_or_else(|| ("invalid_request".to_string(), "Missing chat_id.".to_string()))?;
            let message = payload["message"].as_str().filter(|m| !m.trim().is_empty())
                .ok_or_else(|| ("invalid_request".to_string(), "Pass a message.".to_string()))?;
            if message.chars().count() > 120_000 {
                return Err(("invalid_request".into(), "Message exceeds maximum length.".into()));
            }
            let target = agents::get(&chat_id)
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No open chat \"{chat_id}\" on this computer.")))?;
            let target_mode = access::limits_of(&target).runtime.as_str();
            if !runtime_allows(caller_runtime, target_mode) {
                return Err(("runtime_mode_escalation_denied".into(), "Target chat runs with broader access than the calling chat.".into()));
            }
            if let Some(why) = target.refuses_messages() {
                return Err(("invalid_request".into(), why.to_string()));
            }
            let restart = payload["mode"].as_str() == Some("restart");
            let own = target.last_ask();
            let ask = Ask {
                full: own.full,
                studio: own.studio,
                model: own.model.clone(),
                effort: own.effort.clone(),
                from: Sender::Chat(from_chat),
                ..Default::default()
            };
            let mut restarted = false;
            if restart && target.is_working() {
                target.stop();
                crate::studio_undo::pause_if_lead(&target);
                let end = Instant::now() + Duration::from_secs(5);
                while target.is_working() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(50));
                }
                restarted = true;
            }
            let before = target.turn_started();
            let delivery = if target.is_working() {
                target.ask(message, &ask);
                "queued"
            } else {
                let (a, m) = (target.clone(), message.to_string());
                std::thread::spawn(move || a.ask(&m, &ask));
                if restarted { "restarted" } else { "started" }
            };
            let run = if delivery == "queued" {
                run_id(target.turn_started())
            } else {
                let end = Instant::now() + Duration::from_secs(1);
                while target.turn_started() <= before && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(20));
                }
                (target.turn_started() > before).then(|| run_id(target.turn_started())).flatten()
            };
            notify();
            Ok(json!({
                "chatId": target.id,
                "title": target.name(),
                "runId": run,
                "status": if target.is_working() { "working" } else { "idle" },
                "delivery": delivery,
            }))
        }
        "launch" => {
            let title = payload["title"].as_str().map(str::trim).filter(|s| !s.is_empty())
                .ok_or_else(|| ("invalid_request".to_string(), "Pass a title.".to_string()))?;
            let want_mode = payload["runtime_mode"].as_str().unwrap_or(caller_runtime);
            if !runtime_allows(caller_runtime, want_mode) {
                return Err(("runtime_mode_escalation_denied".into(), "Cannot launch a chat with broader access than the calling chat.".into()));
            }
            let full = want_mode == "full-access";
            let ai = payload["ai"].as_str().filter(|a| paths::AIS.contains(a));
            let model = payload["model"].as_str().map(str::trim).filter(|m| !m.is_empty());
            let effort = payload["effort"].as_str().filter(|e| agents::EFFORTS.contains(e));
            let message = payload["message"].as_str().filter(|m| !m.trim().is_empty());
            if let Some(m) = message
                && m.chars().count() > 120_000
            {
                return Err(("invalid_request".into(), "Message exceeds maximum length.".into()));
            }
            let project_path = payload["project_id"].as_str().and_then(|pid| {
                crate::projects::list()
                    .into_iter()
                    .filter_map(|p| p["path"].as_str().map(str::to_string))
                    .find(|path| project_id(path) == pid)
            });
            let chat = agents::new_agent(ai)
                .ok_or_else(|| ("capability_denied".to_string(), "Remote computer is at its chat limit.".to_string()))?;
            chat.rename(title);
            if let Some(p) = &project_path {
                chat.set_project(p);
            }
            chat.set_pick(model, effort);
            chat.set_mode_for_launch(full);
            let run = if let Some(m) = message {
                let (a, m, ask) = (
                    chat.clone(),
                    m.to_string(),
                    Ask {
                        full,
                        model: model.map(str::to_string),
                        effort: effort.map(str::to_string),
                        from: Sender::Chat(from_chat),
                        ..Default::default()
                    },
                );
                std::thread::spawn(move || a.ask(&m, &ask));
                let end = Instant::now() + Duration::from_secs(1);
                while chat.turn_started() <= 0.0 && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(20));
                }
                (chat.turn_started() > 0.0).then(|| run_id(chat.turn_started())).flatten()
            } else {
                None
            };
            notify();
            Ok(json!({
                "chatId": chat.id,
                "title": chat.name(),
                "projectId": project_path.as_deref().map(project_id),
                "runId": run,
                "status": if message.is_some() { "running" } else { "idle" },
            }))
        }
        "interrupt" => {
            let chat_id = payload["chat_id"].as_str().map(paths::base_name).filter(|s| !s.is_empty())
                .ok_or_else(|| ("invalid_request".to_string(), "Missing chat_id.".to_string()))?;
            let target = agents::get(&chat_id)
                .ok_or_else(|| ("chat_not_found".to_string(), format!("No open chat \"{chat_id}\" on this computer.")))?;
            let target_mode = access::limits_of(&target).runtime.as_str();
            if !runtime_allows(caller_runtime, target_mode) {
                return Err(("runtime_mode_escalation_denied".into(), "Target chat runs with broader access than the calling chat.".into()));
            }
            let current = run_id(target.turn_started());
            if !target.is_working() {
                return Ok(json!({"chatId": target.id, "title": target.name(), "runId": null, "status": "no_active_run"}));
            }
            target.stop_with_helpers();
            crate::studio_undo::pause_if_lead(&target);
            notify();
            Ok(json!({"chatId": target.id, "title": target.name(), "runId": current, "status": "interrupt_requested"}))
        }
        _ => Err(("invalid_request".into(), "Unknown chat relay command.".into())),
    }
}

// ------------------------------------------------------------------------------------------------ local collectors

fn open_agent_to_streamed(a: &Agent, include_events: bool) -> StreamedChat {
    let limits = access::limits_of(a);
    let proj_path = a.project();
    let proj_name = proj_path.as_deref().map(|p| crate::projects::describe(p)["name"].as_str().unwrap_or("").to_string()).filter(|s| !s.is_empty());
    let snap = a.log_snapshot();
    let total = snap.len();
    let (base_position, events) = if include_events {
        let start = total.saturating_sub(MAX_EVENTS_PER_CHAT);
        let evs: Vec<Value> = snap.into_iter().skip(start).filter_map(|e| sanitize_event(&e)).collect();
        (start, evs)
    } else {
        (total, Vec::new())
    };
    StreamedChat {
        chat_id: a.id.clone(),
        project_id: proj_path.as_deref().map(project_id),
        project_name: proj_name,
        title: a.name(),
        status: if a.is_working() { "working".into() } else { "idle".into() },
        latest_run_id: run_id(a.turn_started()),
        ai: a.ai(),
        model: a.model(),
        runtime_mode: limits.runtime.as_str().to_string(),
        interaction_mode: "default".into(),
        parent_chat_id: a.parent_id(),
        subagent: a.is_subagent(),
        updated_at: a.last_activity(),
        closed: false,
        total_events: total,
        base_position,
        events,
    }
}

fn collect_local_chat_by_id(raw_chat_id: &str) -> Option<StreamedChat> {
    let clean = paths::base_name(raw_chat_id);
    if let Some(a) = agents::get(&clean) {
        return Some(open_agent_to_streamed(&a, true));
    }
    let path = paths::work("chats").join(format!("{clean}.json"));
    let d: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    if d["id"].as_str() != Some(clean.as_str()) {
        return None;
    }
    let all: Vec<Value> = d["events"].as_array().cloned().unwrap_or_default().into_iter().filter_map(|e| sanitize_event(&e)).collect();
    let total = all.len();
    let start = total.saturating_sub(MAX_EVENTS_PER_CHAT);
    let proj_path = d["project"].as_str();
    let proj_name = proj_path.map(|p| crate::projects::describe(p)["name"].as_str().unwrap_or("").to_string()).filter(|s| !s.is_empty());
    Some(StreamedChat {
        chat_id: clean,
        project_id: proj_path.map(project_id),
        project_name: proj_name,
        title: clean_name(d["name"].as_str().unwrap_or("Chat"), "Chat"),
        status: "closed".into(),
        latest_run_id: None,
        ai: d["ai"].as_str().unwrap_or("claude").to_string(),
        model: d["model"].as_str().map(str::to_string),
        runtime_mode: "approval-required".into(),
        interaction_mode: "default".into(),
        parent_chat_id: d["parent"].as_str().map(str::to_string),
        subagent: !d["parent"].is_null() || !d["role"].is_null() || !d["team"].is_null(),
        updated_at: d["updated"].as_f64().unwrap_or(0.0),
        closed: true,
        total_events: total,
        base_position: start,
        events: all.into_iter().skip(start).collect(),
    })
}

fn collect_local_chats(max_saved: usize, include_events: bool) -> Vec<StreamedChat> {
    let mut out: Vec<StreamedChat> = agents::agents()
        .iter()
        .map(|a| open_agent_to_streamed(a, include_events))
        .collect();
    let open_ids: std::collections::HashSet<String> = out.iter().map(|c| c.chat_id.clone()).collect();
    let mut saved = agents::history();
    saved.sort_by(|a, b| b["updated"].as_f64().unwrap_or(0.0).total_cmp(&a["updated"].as_f64().unwrap_or(0.0)));
    for c in saved.into_iter().take(max_saved) {
        let Some(id) = c["id"].as_str().map(paths::base_name).filter(|s| !s.is_empty() && !open_ids.contains(s)) else {
            continue;
        };
        if include_events {
            if let Some(sc) = collect_local_chat_by_id(&id) {
                out.push(sc);
            }
        } else {
            let proj_path = c["project"].as_str();
            let proj_name = proj_path.map(|p| crate::projects::describe(p)["name"].as_str().unwrap_or("").to_string()).filter(|s| !s.is_empty());
            out.push(StreamedChat {
                chat_id: id,
                project_id: proj_path.map(project_id),
                project_name: proj_name,
                title: clean_name(c["name"].as_str().unwrap_or("Chat"), "Chat"),
                status: "closed".into(),
                latest_run_id: None,
                ai: c["ai"].as_str().unwrap_or("claude").to_string(),
                model: c["model"].as_str().map(str::to_string),
                runtime_mode: "approval-required".into(),
                interaction_mode: "default".into(),
                parent_chat_id: c["parent"].as_str().map(str::to_string),
                subagent: !c["parent"].is_null() || !c["role"].is_null() || !c["team"].is_null(),
                updated_at: c["updated"].as_f64().unwrap_or(0.0),
                closed: true,
                total_events: c["messages"].as_u64().unwrap_or(0) as usize,
                base_position: 0,
                events: Vec::new(),
            });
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
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                REMOTE_CHATS_REFRESHING.store(false, Ordering::Release);
            }
        }
        let _reset = Reset;
        let own = local_node_id();
        if let Some(peer) = mem_sync::primary_server_peer() {
            let path = format!("/api/chat-relay/chats?exclude_machine={}", encode_query_component(&own));
            if let Some(v) = mem_sync::remote_get(&peer.id, &path)
                && v["ok"].as_bool() == Some(true)
            {
                let items = v["chats"].as_array().cloned().unwrap_or_default();
                let mut g = REMOTE_CHATS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                *g = (Some(Instant::now()), items);
            }
        } else {
            let mut g = REMOTE_CHATS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            *g = (Some(Instant::now()), Vec::new());
        }
    });
}

/// Non-blocking remote chat listing for per-turn prompt construction (`app_mcp::now_for`): uses the local
/// `RelayHub` on headless servers, or a 20s stale-while-revalidate cache on paired desktop clients.
pub fn list_remote_chats_cached(machine_filter: Option<&str>) -> Vec<Value> {
    #[cfg(not(all(feature = "window", not(test))))]
    {
        return list_remote_chats(machine_filter);
    }
    #[cfg(all(feature = "window", not(test)))]
    {
        if let Some(peer) = mem_sync::cached_server_peer() {
            let _ = peer;
            let (stale, items) = {
                let g = REMOTE_CHATS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                let stale = g.0.is_none_or(|at| at.elapsed() >= REMOTE_CHATS_TTL);
                (stale, g.1.clone())
            };
            if stale {
                refresh_remote_chats_async();
            }
            return match machine_filter.filter(|s| !s.is_empty()) {
                Some(mf) => items.into_iter().filter(|c| c["machineId"].as_str() == Some(mf)).collect(),
                None => items,
            };
        }
        // Trigger background peer check / populate without blocking turn send.
        if REMOTE_CHATS_CACHE.lock().unwrap_or_else(|e| e.into_inner()).0.is_none_or(|at| at.elapsed() >= REMOTE_CHATS_TTL) {
            refresh_remote_chats_async();
        }
        RelayHub::shared()
            .list_chats(Some(&local_node_id()), machine_filter, false)["chats"]
            .as_array()
            .cloned()
            .unwrap_or_default()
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
        if let Some(v) = mem_sync::remote_get(&peer.id, &path)
            && v["ok"].as_bool() == Some(true)
        {
            return v["chats"].as_array().cloned().unwrap_or_default();
        }
        return Vec::new();
    }
    RelayHub::shared()
        .list_chats(Some(&own), machine_filter, false)["chats"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Reads a remote `<machine_id>~<chat_id>` chat from the server's live stream.
pub fn read_remote_chat(machine_id: &str, raw_chat_id: &str, args: &Map<String, Value>) -> Result<Value, (String, String)> {
    if let Some(peer) = mem_sync::primary_server_peer() {
        let mut qs = vec![
            format!("machine={}", encode_query_component(machine_id)),
            format!("chat={}", encode_query_component(raw_chat_id)),
        ];
        for key in ["view", "limit", "maxCharsPerItem", "afterPosition", "beforePosition", "textOffset", "around", "radius", "itemId"] {
            if let Some(v) = args.get(key) {
                let s = match v {
                    Value::String(st) => st.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                qs.push(format!("{key}={}", encode_query_component(&s)));
            }
        }
        let path = format!("/api/chat-relay/read?{}", qs.join("&"));
        let Some(v) = mem_sync::remote_get(&peer.id, &path) else {
            return Err(("capability_denied".into(), format!("Could not reach server \"{}\" to read remote chat.", peer.name)));
        };
        if v["ok"].as_bool() == Some(false) {
            return Err((
                v["code"].as_str().unwrap_or("chat_not_found").to_string(),
                v["error"].as_str().unwrap_or("Could not read remote chat.").to_string(),
            ));
        }
        return Ok(v);
    }
    RelayHub::shared().read_chat(machine_id, raw_chat_id, args)
}

/// Sends a message to a remote `<machine_id>~<chat_id>` chat through the server relay.
pub fn send_remote_chat(
    machine_id: &str,
    raw_chat_id: &str,
    message: &str,
    mode: &str,
    from_chat: &str,
    caller_runtime: &str,
) -> Result<Value, (String, String)> {
    let payload = json!({
        "action": "send",
        "chat_id": raw_chat_id,
        "message": message,
        "mode": mode,
        "from_chat": qualify(&local_node_id(), from_chat),
        "caller_runtime_mode": caller_runtime,
    });
    relay_command(machine_id, payload)
}

/// Launches a new chat on another paired computer (by machine id or name) through the server relay.
#[allow(clippy::too_many_arguments)]
pub fn launch_remote_chat(
    machine_query: &str,
    title: &str,
    project_id_opt: Option<&str>,
    ai: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    runtime_mode: &str,
    message: Option<&str>,
    from_chat: &str,
    caller_runtime: &str,
) -> Result<Value, (String, String)> {
    let payload = json!({
        "action": "launch",
        "title": title,
        "project_id": project_id_opt,
        "ai": ai,
        "model": model,
        "effort": effort,
        "runtime_mode": runtime_mode,
        "message": message,
        "from_chat": qualify(&local_node_id(), from_chat),
        "caller_runtime_mode": caller_runtime,
    });
    relay_command(machine_query, payload)
}

/// Interrupts a running turn on a remote `<machine_id>~<chat_id>` chat through the server relay.
pub fn interrupt_remote_chat(machine_id: &str, raw_chat_id: &str, from_chat: &str, caller_runtime: &str) -> Result<Value, (String, String)> {
    let payload = json!({
        "action": "interrupt",
        "chat_id": raw_chat_id,
        "from_chat": qualify(&local_node_id(), from_chat),
        "caller_runtime_mode": caller_runtime,
    });
    relay_command(machine_id, payload)
}

/// Waits for a remote `<machine_id>~<chat_id>` chat's streamed run to finish.
pub fn wait_remote_chat(machine_id: &str, raw_chat_id: &str, run_filter: Option<&str>, timeout: Duration) -> Result<Value, (String, String)> {
    if let Some(peer) = mem_sync::primary_server_peer() {
        let body = json!({
            "action": "wait",
            "machine": machine_id,
            "chat_id": raw_chat_id,
            "run_id": run_filter,
            "timeout_ms": timeout.as_millis() as u64,
        });
        let raw = body.to_string().into_bytes();
        let ans = crate::remote_client::forward_within(
            crate::remote_client::book(),
            &peer.id,
            "POST",
            "/api/chat-relay/command",
            &[("Content-Type".into(), "application/json".into())],
            &raw,
            timeout + Duration::from_secs(10),
        );
        if ans.status != 200 {
            return Err(("capability_denied".into(), format!("Could not reach server \"{}\" while waiting on remote chat.", peer.name)));
        }
        let v: Value = serde_json::from_reader(ans.body).map_err(|_| ("invalid_request".to_string(), "Invalid response from server.".to_string()))?;
        if v["ok"].as_bool() == Some(false) {
            return Err((
                v["code"].as_str().unwrap_or("chat_not_found").to_string(),
                v["error"].as_str().unwrap_or("Could not wait on remote chat.").to_string(),
            ));
        }
        return Ok(v);
    }
    RelayHub::shared().wait_chat(machine_id, raw_chat_id, run_filter, timeout)
}

fn relay_command(machine_query: &str, payload: Value) -> Result<Value, (String, String)> {
    if let Some(peer) = mem_sync::primary_server_peer() {
        let body = json!({
            "machine": machine_query,
            "payload": payload,
        });
        let Some(v) = mem_sync::remote_post(&peer.id, "/api/chat-relay/command", &body) else {
            return Err(("capability_denied".into(), format!("Could not reach server \"{}\" to deliver remote chat command.", peer.name)));
        };
        if v["ok"].as_bool() == Some(false) {
            return Err((
                v["code"].as_str().unwrap_or("invalid_request").to_string(),
                v["error"].as_str().unwrap_or("Remote computer rejected the command.").to_string(),
            ));
        }
        return Ok(v);
    }
    let resolved_id = RelayHub::shared()
        .resolve_machine(machine_query)
        .map(|(id, _, _)| id)
        .unwrap_or_else(|| machine_query.to_string());
    RelayHub::shared().dispatch_command(&resolved_id, payload, COMMAND_TIMEOUT)
}

// ------------------------------------------------------------------------------------------------ HTTP handlers (server.rs)

pub fn api_get(path: &str, url: &str, remote_device: Option<&str>) -> Value {
    let q = |k: &str| {
        url.split_once('?')
            .and_then(|(_, qs)| qs.split('&').find_map(|p| p.split_once('=').filter(|(a, _)| *a == k).map(|(_, v)| v)))
            .map(unescape)
    };
    match path {
        "/api/chat-relay/chats" => {
            let exclude = q("exclude_machine");
            let machine = q("machine");
            RelayHub::shared().list_chats(exclude.as_deref(), machine.as_deref(), true)
        }
        "/api/chat-relay/poll" => {
            let machine = remote_device
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| q("machine"))
                .unwrap_or_default();
            let wait = q("wait").and_then(|v| v.parse::<f64>().ok()).unwrap_or(20.0);
            RelayHub::shared().handle_poll(&machine, wait)
        }
        "/api/chat-relay/read" => {
            let machine = q("machine").unwrap_or_default();
            let chat = q("chat").unwrap_or_default();
            let mut params = Map::new();
            for key in ["view", "itemId"] {
                if let Some(v) = q(key) {
                    params.insert(key.into(), json!(v));
                }
            }
            for key in ["limit", "maxCharsPerItem", "afterPosition", "beforePosition", "textOffset", "around", "radius"] {
                if let Some(n) = q(key).and_then(|v| v.parse::<i64>().ok()) {
                    params.insert(key.into(), json!(n));
                }
            }
            match RelayHub::shared().read_chat(&machine, &chat, &params) {
                Ok(v) => v,
                Err((code, msg)) => json!({"ok": false, "code": code, "error": msg}),
            }
        }
        _ => json!({"ok": false, "error": "Unknown chat relay route."}),
    }
}

pub fn api_post(path: &str, body: &Value, remote_device: Option<&str>) -> Value {
    match path {
        "/api/chat-relay/push" => RelayHub::shared().handle_push(body, remote_device),
        "/api/chat-relay/ack" => RelayHub::shared().handle_ack(body, remote_device),
        "/api/chat-relay/command" => {
            if body["action"].as_str() == Some("wait") {
                let machine = body["machine"].as_str().unwrap_or("");
                let chat_id = body["chat_id"].as_str().unwrap_or("");
                let run_filter = body["run_id"].as_str();
                let ms = body["timeout_ms"].as_u64().unwrap_or(30_000).min(45_000);
                return match RelayHub::shared().wait_chat(machine, chat_id, run_filter, Duration::from_millis(ms)) {
                    Ok(v) => v,
                    Err((code, msg)) => json!({"ok": false, "code": code, "error": msg}),
                };
            }
            let machine_query = body["machine"].as_str().unwrap_or("");
            let resolved = RelayHub::shared()
                .resolve_machine(machine_query)
                .map(|(id, _, _)| id)
                .unwrap_or_else(|| machine_query.to_string());
            match RelayHub::shared().dispatch_command(&resolved, body["payload"].clone(), COMMAND_TIMEOUT) {
                Ok(v) => v,
                Err((code, msg)) => json!({"ok": false, "code": code, "error": msg}),
            }
        }
        _ => json!({"ok": false, "error": "Unknown chat relay route."}),
    }
}

fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ------------------------------------------------------------------------------------------------ desktop streaming & poll worker

#[cfg(all(feature = "window", not(test)))]
use std::hash::{Hash, Hasher};

#[cfg(all(feature = "window", not(test)))]
static WAKE: LazyLock<(Mutex<bool>, Condvar)> = LazyLock::new(|| (Mutex::new(false), Condvar::new()));

/// Nudges the desktop chat-relay streamer after any local chat event or lifecycle change.
pub fn notify() {
    #[cfg(all(feature = "window", not(test)))]
    {
        let (lock, cv) = &*WAKE;
        if let Ok(mut pending) = lock.lock() {
            *pending = true;
            cv.notify_all();
        }
    }
}

#[cfg(all(feature = "window", not(test)))]
fn chat_meta_hash(c: &StreamedChat) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    c.chat_id.hash(&mut h);
    c.project_id.hash(&mut h);
    c.title.hash(&mut h);
    c.status.hash(&mut h);
    c.latest_run_id.hash(&mut h);
    c.ai.hash(&mut h);
    c.model.hash(&mut h);
    c.runtime_mode.hash(&mut h);
    c.closed.hash(&mut h);
    c.total_events.hash(&mut h);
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
    let mut last_peer = String::new();
    let mut sent_state: HashMap<String, (usize, u64)> = HashMap::new();
    let (lock, cv) = &*WAKE;

    loop {
        if let Some(peer) = mem_sync::primary_server_peer() {
            let full_sync = peer.id != last_peer;
            if full_sync {
                sent_state.clear();
            }
            let local = collect_local_chats(MAX_SAVED_STREAMED, true);
            let mut batch = Vec::new();
            let mut seen = std::collections::HashSet::new();

            for c in local {
                seen.insert(c.chat_id.clone());
                let mhash = chat_meta_hash(&c);
                let prev = sent_state.get(&c.chat_id).copied();
                if !full_sync && prev == Some((c.total_events, mhash)) {
                    continue;
                }
                let (events_mode, append_from, evs) = match prev {
                    Some((prev_total, _)) if !full_sync && c.total_events == prev_total => ("meta", None, Vec::new()),
                    Some((prev_total, _)) if !full_sync && c.total_events > prev_total && prev_total >= c.base_position => {
                        let skip = prev_total - c.base_position;
                        ("append", Some(prev_total), c.events.iter().skip(skip).cloned().collect())
                    }
                    _ => ("replace", None, c.events.clone()),
                };
                batch.push(json!({
                    "chat_id": c.chat_id,
                    "project_id": c.project_id,
                    "project_name": c.project_name,
                    "title": c.title,
                    "status": c.status,
                    "latest_run_id": c.latest_run_id,
                    "ai": c.ai,
                    "model": c.model,
                    "runtime_mode": c.runtime_mode,
                    "interaction_mode": c.interaction_mode,
                    "parent_chat_id": c.parent_chat_id,
                    "subagent": c.subagent,
                    "updated_at": c.updated_at,
                    "closed": c.closed,
                    "total_events": c.total_events,
                    "base_position": c.base_position,
                    "events_mode": events_mode,
                    "append_from": append_from,
                    "events": evs,
                }));
                sent_state.insert(c.chat_id.clone(), (c.total_events, mhash));
            }

            let removed: Vec<String> = sent_state
                .keys()
                .filter(|k| !seen.contains(*k))
                .cloned()
                .collect();
            for r in &removed {
                sent_state.remove(r);
            }

            if full_sync || !batch.is_empty() || !removed.is_empty() {
                let projs: Vec<Value> = crate::projects::list()
                    .into_iter()
                    .filter_map(|p| {
                        let path = p["path"].as_str()?;
                        Some(json!({"projectId": project_id(path), "name": p["name"].as_str().unwrap_or("")}))
                    })
                    .collect();
                let payload = json!({
                    "machine_id": local_node_id(),
                    "machine_name": local_machine_name(),
                    "full_sync": full_sync,
                    "projects": projs,
                    "chats": batch,
                    "removed": removed,
                });
                if mem_sync::remote_post(&peer.id, "/api/chat-relay/push", &payload)
                    .and_then(|v| v["ok"].as_bool())
                    == Some(true)
                {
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

        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !*g {
            let (guard, _) = cv.wait_timeout(g, STREAM_HEARTBEAT).unwrap_or_else(|e| e.into_inner());
            g = guard;
        }
        let woken = *g;
        *g = false;
        drop(g);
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
        let Some(peer) = mem_sync::primary_server_peer() else {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        };
        let path = format!("/api/chat-relay/poll?machine={}&wait=20", encode_query_component(&local_node_id()));
        let ans = crate::remote_client::forward_within(book, &peer.id, "GET", &path, &[], &[], Duration::from_secs(35));
        if ans.status != 200 {
            if ans.status == 0 || ans.status >= 500 {
                mem_sync::invalidate_server_peer();
            }
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        let Ok(v) = serde_json::from_reader::<_, Value>(ans.body) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        if let Some(cmds) = v["commands"].as_array() {
            for cmd in cmds {
                let Some(cmd_id) = cmd["cmd_id"].as_str().map(str::to_string) else { continue };
                let payload = cmd["payload"].clone();
                let peer_id = peer.id.clone();
                std::thread::spawn(move || {
                    let ack_body = match execute_local_command(&payload) {
                        Ok(result) => json!({"cmd_id": cmd_id, "ok": true, "result": result}),
                        Err((_code, err)) => json!({"cmd_id": cmd_id, "ok": false, "error": err}),
                    };
                    let _ = mem_sync::remote_post(&peer_id, "/api/chat-relay/ack", &ack_body);
                });
            }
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
    fn runtime_escalation_is_blocked_on_relayed_commands() {
        assert!(!runtime_allows("approval-required", "full-access"));
        assert!(runtime_allows("approval-required", "approval-required"));
        assert!(runtime_allows("full-access", "full-access"));
        assert!(runtime_allows("full-access", "approval-required"));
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
}
