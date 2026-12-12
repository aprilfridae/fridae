//! Gemini's own helpers, shown as chats. agy (Antigravity) can start helpers of its own mid-turn, with its
//! `invoke_subagent` tool, and check on them with `manage_subagents` ("Checking on its helper" in the chat). They run
//! inside agy, so the app never starts them and nothing in agy's output shows their work: only a line in the chat.
//!
//! agy writes them down, though (read from agy 1.5.x's own files, 2026-12-01). For a conversation `<c>`, in its
//! data folder (`antigravity::data_dir`, or an added account's):
//!   brain/<c>/.system_generated/subagents/<h>.json   one per helper it started:
//!       {"conversationId": "<h>", "subagentDescriptor": {"typeName": "research", "role": "Frontend UI Auditor"},
//!        "state": "SUBAGENT_STATE_…", "spawnStepIndex": 40, …}
//!   brain/<h>/.system_generated/logs/transcript.jsonl   the helper's own conversation, one step a line:
//!       {"step_index", "source": SYSTEM | MODEL | USER, "type": SYSTEM_MESSAGE (its task, from the chat that started
//!        it) | PLANNER_RESPONSE (its words in `content`, its calls in `tool_calls`: [{name, args}]) | GENERIC (a
//!        call's result) | CHECKPOINT (its own compaction), "status", "content", "tool_calls"}
//!
//! So while a Gemini chat works, this looks at its conversation's helpers once a second: each new one becomes an
//! expert chat under the chat that started it (`agents::spawn_helper`, as Fridae's own experts are, read only),
//! named for its role, filled from its transcript as it grows (its task, its words, a line per call), and shown
//! working until agy says it stopped. Its image helper is not one of these: that is shown as the picture it makes
//! (`antigravity::Turn`). Only reading: nothing here writes to agy's folder or talks to agy.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime},
};

use serde_json::{Value, json};

use crate::agents::{self, Agent};

/// One helper agy started, as its file says.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub conversation: String,
    pub role: String,
    pub kind: String,
    /// still working: agy says so (agy 1.5 writes ALIVE for a helper from its start until it is stopped, finished or
    /// not, so this is seldom true; whether a helper is done is read from its transcript: `ends_turn`)
    pub working: bool,
    /// agy stopped it (KILLED): it does nothing more
    pub stopped: bool,
    pub modified: SystemTime,
}

/// What one step of a helper's transcript shows in its chat.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    /// what it was asked to do (the message from the chat that started it)
    Task(String),
    Text(String),
    Tool(String),
}

/// The most helper files scanned in one conversation, the most kept (newest `MOST_HELPERS`), and max size read.
const SCAN_HELPERS: usize = 4096;
const MOST_HELPERS: usize = 200;
const HELPER_FILE_CAP: u64 = 256 * 1024;

/// The helpers of conversation `dir` (`brain/<c>`), but the image helper: newest last. Only plain files in plain
/// folders: a link in agy's folder is not followed (an agent may write in a conversation's folder).
pub fn helpers_in(dir: &Path) -> Vec<Helper> {
    let subs = dir.join(".system_generated").join("subagents");
    let subs_ok = plain_below(&subs, dir.parent().unwrap_or(dir));
    let mut files: Vec<(PathBuf, SystemTime)> = subs_ok
        .then(|| fs::read_dir(&subs).ok())
        .flatten()
        .into_iter()
        .flatten()
        .flatten()
        .take(SCAN_HELPERS)
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                return None;
            }
            // (the entry's own data, never what a link points at)
            let meta = e.metadata().ok().filter(|m| m.is_file() && m.len() <= HELPER_FILE_CAP)?;
            Some((p, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
        })
        .collect();
    files.sort_by(|a, b| b.1.cmp(&a.1));
    files.truncate(MOST_HELPERS);
    let mut out: Vec<Helper> = files
        .into_iter()
        .filter_map(|(p, modified)| {
            let mut text = String::new();
            fs::File::open(&p).ok()?.take(HELPER_FILE_CAP).read_to_string(&mut text).ok()?;
            let v: Value = serde_json::from_str(&text).ok()?;
            helper_of(&v, modified)
        })
        .filter(|h| h.kind != "image-generator")
        .collect();
    for m in swarm_members(dir) {
        if !out.iter().any(|h| h.conversation == m.conversation) {
            out.push(m);
        }
    }
    out.sort_by_key(|h| h.modified);
    out
}

/// The most bytes read of a swarm's `members.json`, and of its `board.jsonl` (its newest posts).
const SWARM_FILE_CAP: u64 = 1024 * 1024;
const BOARD_SHOWN: usize = 300;

/// agy's own swarm (`/swarm <task>`, agy 1.6+): the chat that ran it is the coordinator, and its conversation keeps
///   brain/<c>/.system_generated/swarm/members.json  {"title", "members": {name: {"conversation_id", "role",
///                                                    "killed", "model", ...}}}
///   brain/<c>/.system_generated/swarm/board.jsonl   one post a line ({"seq", "from", "to", "text", ...})
/// Each worker runs in a conversation of its own, read like a helper's.
fn swarm_dir(dir: &Path) -> PathBuf { dir.join(".system_generated").join("swarm") }

fn read_capped(path: &Path, base: &Path, tail: bool) -> Option<String> {
    if !plain_below(path, base) {
        return None;
    }
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok().filter(|m| m.is_file())?.len();
    if tail && len > SWARM_FILE_CAP {
        f.seek(SeekFrom::Start(len - SWARM_FILE_CAP)).ok()?;
    }
    let mut buf = Vec::new();
    f.take(SWARM_FILE_CAP).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn roster(dir: &Path) -> Option<(Value, SystemTime)> {
    let file = swarm_dir(dir).join("members.json");
    let base = dir.parent().unwrap_or(dir);
    let modified = file.symlink_metadata().ok()?.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let v: Value = serde_json::from_str(&read_capped(&file, base, false)?).ok()?;
    v.is_object().then_some((v, modified))
}

/// The workers of agy's swarm in conversation `dir`, as helpers (none when it ran no swarm).
pub fn swarm_members(dir: &Path) -> Vec<Helper> {
    let Some((v, modified)) = roster(dir) else { return Vec::new() };
    let Some(members) = v["members"].as_object() else { return Vec::new() };
    members
        .iter()
        .take(MOST_HELPERS)
        .filter_map(|(name, m)| {
            let conversation = m["conversation_id"].as_str().filter(|c| plain(c))?.to_string();
            let role = m["role"].as_str().map(str::trim).filter(|r| !r.is_empty());
            let role = match role {
                Some(r) if !r.eq_ignore_ascii_case(name) => format!("{name} ({r})"),
                _ => name.to_string(),
            };
            let state = m["state"].as_str().unwrap_or("").to_ascii_lowercase();
            let stopped = m["killed"] == true || matches!(state.as_str(), "killed" | "stopped" | "done" | "finished");
            Some(Helper { conversation, role, kind: "swarm".into(), working: !stopped && state == "working", stopped, modified })
        })
        .collect()
}

/// The (size, time) of the swarm's roster and board, to see that either moved.
fn swarm_sig(dir: &Path) -> [(u64, Option<SystemTime>); 2] {
    let d = swarm_dir(dir);
    let of = |f: &str| d.join(f).symlink_metadata().map(|m| (m.len(), m.modified().ok())).unwrap_or((0, None));
    [of("members.json"), of("board.jsonl")]
}

/// Which conversation folder each Gemini chat last worked in (newest kept), for `swarm_api`.
static CHAT_DIRS: Mutex<VecDeque<(String, PathBuf)>> = Mutex::new(VecDeque::new());
const MOST_CHAT_DIRS: usize = 256;

fn note_chat_dir(chat: &str, dir: &Path) {
    let mut all = CHAT_DIRS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(c, _)| c != chat);
    all.push_back((chat.to_string(), dir.to_path_buf()));
    while all.len() > MOST_CHAT_DIRS {
        all.pop_front();
    }
}

/// `GET /api/agy-swarm?chat=<id>`: agy's own swarm run by this chat, read only: its title, its workers (each with the
/// app chat that shows its work, once shown) and its board's newest posts. `{"swarm": null}` when it ran none.
pub fn swarm_api(chat: &str) -> Value {
    let dir = CHAT_DIRS.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|(c, _)| c == chat).map(|(_, d)| d.clone());
    let Some(dir) = dir else { return json!({"ok": true, "swarm": null}) };
    swarm_of(&dir)
}

pub(crate) fn swarm_of(dir: &Path) -> Value {
    let Some((v, _)) = roster(dir) else { return json!({"ok": true, "swarm": null}) };
    let members: Vec<Value> = swarm_members(dir)
        .into_iter()
        .map(|h| {
            let chat = shown_as(&h.conversation).map(|(id, _)| id);
            let busy = chat.as_deref().and_then(agents::get).is_some_and(|a| a.busy());
            let state = if h.stopped { "stopped" } else if busy || h.working { "working" } else { "waiting" };
            json!({"name": h.role, "chat": chat, "state": state})
        })
        .collect();
    let base = dir.parent().unwrap_or(dir);
    let board = read_capped(&swarm_dir(dir).join("board.jsonl"), base, true).unwrap_or_default();
    let mut posts: Vec<Value> = board
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|p| p.is_object())
        .map(|p| {
            let text = p["text"].as_str().or_else(|| p["content"].as_str()).unwrap_or("");
            let from = p["from"].as_str().or_else(|| p["sender"].as_str()).unwrap_or("");
            let to: Vec<&str> = match &p["to"] {
                Value::String(t) => vec![t.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            let t = ["ts", "time", "t", "created_at"].iter().find_map(|k| p[*k].as_f64());
            json!({"seq": p["seq"], "t": t, "from": from, "to": to, "text": crate::store_util::clamp_chars(text, 4000)})
        })
        .collect();
    let skip = posts.len().saturating_sub(BOARD_SHOWN);
    posts.drain(..skip);
    let title = v["title"].as_str().unwrap_or("").to_string();
    json!({"ok": true, "swarm": {"title": title, "members": members, "posts": posts}})
}

/// Whether `path` and every folder between it and `base` exist and none of them is a link.
fn plain_below(path: &Path, base: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(base) else { return false };
    let mut at = base.to_path_buf();
    for c in rest.components() {
        at.push(c);
        match at.symlink_metadata() {
            Ok(m) if !m.file_type().is_symlink() => {}
            _ => return false,
        }
    }
    true
}

fn helper_of(v: &Value, modified: SystemTime) -> Option<Helper> {
    let conversation = v["conversationId"].as_str().filter(|c| plain(c))?.to_string();
    let d = &v["subagentDescriptor"];
    let kind = d["typeName"].as_str().unwrap_or("").to_string();
    let role = d["role"].as_str().map(str::trim).filter(|r| !r.is_empty()).map(str::to_string).unwrap_or_else(|| "Gemini's helper".to_string());
    // working only while agy says so in words it is known to use; any other state (none, or one not seen yet) is not
    // taken for work, so a watch never waits on it for good (a helper whose transcript still grows is shown working)
    let state = v["state"].as_str().unwrap_or("").to_ascii_uppercase();
    let working = ["RUNNING", "ACTIVE", "WORKING", "STARTING", "PENDING", "IN_PROGRESS", "QUEUED"].iter().any(|s| state.ends_with(s));
    let stopped = ["KILLED", "STOPPED", "CANCELLED", "CANCELED", "FAILED", "ERROR", "DONE", "COMPLETED", "FINISHED"].iter().any(|s| state.ends_with(s));
    Some(Helper { conversation, role, kind, working, stopped, modified })
}

/// A conversation id as agy writes them: nothing that could lead out of its folder.
fn plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The helper's transcript, next to its conversation's in agy's `brain` folder.
pub fn transcript_of(brain: &Path, helper: &str) -> PathBuf {
    brain.join(helper).join(".system_generated").join("logs").join("transcript.jsonl")
}

/// Whether a step of a helper's transcript ends its work: its own reply with no call left to make (one with calls
/// waits for their results, which come back as more steps). Any other step means it is still at it.
pub fn ends_turn(step: &Value) -> bool {
    step["source"] == "MODEL" && step["type"] == "PLANNER_RESPONSE" && step["tool_calls"].as_array().is_none_or(|c| c.is_empty())
}

/// What a step of a helper's transcript shows.
pub fn shown(step: &Value) -> Vec<Shown> {
    let mut out = Vec::new();
    let content = step["content"].as_str().unwrap_or("").trim();
    match (step["source"].as_str().unwrap_or(""), step["type"].as_str().unwrap_or("")) {
        (_, "SYSTEM_MESSAGE") => {
            // its task arrives as a message: "<SYSTEM_MESSAGE> [Message] timestamp=… sender=<the chat> priority=… content=<the task>"
            if let Some(task) = content.split_once("content=").map(|(_, t)| t.trim().trim_end_matches("</SYSTEM_MESSAGE>").trim()) {
                if !task.is_empty() && !task.starts_with("[Notice]") {
                    out.push(Shown::Task(task.to_string()));
                }
            }
        }
        ("USER", _) if !content.is_empty() => out.push(Shown::Task(content.to_string())),
        (_, "PLANNER_RESPONSE") => {
            if !content.is_empty() {
                out.push(Shown::Text(content.to_string()));
            }
            for call in step["tool_calls"].as_array().into_iter().flatten() {
                if let Some(name) = call["name"].as_str().filter(|n| !n.is_empty()) {
                    // a server's tool is named in the call's arguments (`call_mcp_tool`), as in the chat itself
                    let real = (name == "call_mcp_tool").then(|| call["args"]["ToolName"].as_str().map(|t| t.trim_matches('"').to_string())).flatten();
                    out.push(Shown::Tool(real.unwrap_or_else(|| name.to_string())));
                }
            }
        }
        _ => {}
    }
    out
}

/// How far a helper's transcript has been read: the byte after the last whole line taken, and whether that is in the
/// middle of a line too long to take (`STEP_CAP`), which is skipped to its end.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub at: u64,
    pub skipping: bool,
}

/// One helper being shown: its chat (`None` while it is closed, its work done), how far its transcript has been read,
/// whether its last step ended its work, and when it last moved.
struct Mirror {
    chat: Option<Arc<Agent>>,
    id: String,
    read: Reading,
    working: bool,
    ended: bool,
    moved: Instant,
}

/// The conversations being looked at now (one look per conversation however many turns ask).
static WATCHED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// The helpers shown so far, by their conversation (oldest first, at most `MOST_SHOWN`): the chat each is shown in and
/// how far its transcript was read, so a later turn of the same chat neither shows one twice nor misses its steps.
static SHOWN: Mutex<VecDeque<(String, String, Reading)>> = Mutex::new(VecDeque::new());
const MOST_SHOWN: usize = 500;

/// A helper still at work (its last step did not end it) that has not moved for this long while the chat that started
/// it is idle is taken to be over: its helpers run inside that chat's agy, which has finished.
const GONE: Duration = Duration::from_secs(120);
/// How long a helper whose last step ended its work stays open, nothing more coming, before its chat closes: its last
/// words are seen, and a reply that was not its last after all never closes it.
const SETTLE: Duration = Duration::from_secs(5);

fn shown_as(conversation: &str) -> Option<(String, Reading)> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(c, _, _)| c == conversation).map(|(_, id, r)| (id.clone(), *r))
}

fn note_shown(conversation: &str, chat: &str, read: Reading) {
    let mut all = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(c, _, _)| c == conversation) {
        Some(e) => (e.1, e.2) = (chat.to_string(), read),
        None => {
            all.push_back((conversation.to_string(), chat.to_string(), read));
            while all.len() > MOST_SHOWN {
                all.pop_front();
            }
        }
    }
}

/// The conversation is taken off `WATCHED` however its look ends, a panic included.
struct Watching(PathBuf);

impl Drop for Watching {
    fn drop(&mut self) {
        WATCHED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).remove(&self.0);
    }
}

/// A Gemini chat's turn is in conversation `dir` (`brain/<c>`): show the helpers it starts, from `since` on (a
/// helper started by an earlier turn is shown again only if the app had not shown it, and it is still working).
pub fn watch(chat: &Arc<Agent>, dir: PathBuf, since: SystemTime) {
    note_chat_dir(&chat.id, &dir);
    watch_with(chat, dir, since, Duration::from_secs(1), SETTLE, GONE, 60);
}

pub(crate) fn watch_with(
    chat: &Arc<Agent>,
    dir: PathBuf,
    since: SystemTime,
    poll: Duration,
    settle: Duration,
    gone_after: Duration,
    quiet_limit: u32,
) {
    {
        let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if !w.get_or_insert_with(HashSet::new).insert(dir.clone()) {
            return;
        }
    }
    let chat = chat.clone();
    thread::spawn(move || {
        let _watching = Watching(dir.clone());
        let brain = dir.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut mirrors: HashMap<String, Mirror> = HashMap::new();
        let mut quiet = 0u32;
        let mut swarm_seen = swarm_sig(&dir);
        loop {
            let mut changed = false;
            let busy = chat.busy();
            let mut seen = HashSet::new();
            for h in helpers_in(&dir) {
                seen.insert(h.conversation.clone());
                if !mirrors.contains_key(&h.conversation) {
                    let known = shown_as(&h.conversation);
                    let fresh = h.modified >= since.checked_sub(Duration::from_secs(5)).unwrap_or(since);
                    let mirror = match known {
                        // shown by an earlier look: carried on from where that one stopped reading, open or purged (a
                        // purged one opens again as a fresh mirror only if it gets more to do, never as duplicate)
                        Some((id, read)) => {
                            let chat = agents::get(&id);
                            let open = chat.is_some();
                            Mirror { chat, id, read, working: false, ended: !open, moved: Instant::now() }
                        }
                        None if fresh || h.working => match agents::gemini_helper(&chat, &h.role) {
                            Some(c) => Mirror { id: c.id.clone(), chat: Some(c), read: Reading::default(), working: false, ended: false, moved: Instant::now() },
                            None => continue,
                        },
                        None => continue,
                    };
                    note_shown(&h.conversation, &mirror.id, mirror.read);
                    mirrors.insert(h.conversation.clone(), mirror);
                }
                let m = mirrors.get_mut(&h.conversation).unwrap();
                let transcript = transcript_of(&brain, &h.conversation);
                let (steps, read) = if plain_below(&transcript, &brain) { new_steps(&transcript, m.read) } else { (Vec::new(), m.read) };
                if read != m.read {
                    m.read = read;
                    m.moved = Instant::now();
                    note_shown(&h.conversation, &m.id, read);
                }
                if let Some(last) = steps.last() {
                    m.ended = ends_turn(last);
                }
                // a closed/purged helper given more to do opens again as a fresh mirror
                if !steps.is_empty() && m.chat.is_none() {
                    if let Some(c) = agents::get(&m.id).or_else(|| agents::gemini_helper(&chat, &h.role)) {
                        m.id = c.id.clone();
                        note_shown(&h.conversation, &m.id, m.read);
                        m.chat = Some(c);
                        m.working = false;
                    }
                }
                // working until it is really done: its last step (settle ago) was its reply with no call left to make,
                // agy stopped it, or it has not moved for a while since the chat that started it finished. A pause while it
                // thinks or waits on a long call is still work.
                let gone = !busy && m.moved.elapsed() >= gone_after;
                let working = !(h.stopped || (m.ended && m.moved.elapsed() >= settle) || gone);
                // at work (again): its turn opens before its new steps show, so they land in it and its row says what it
                // is doing, not the label a turn opens with
                if working && !m.working && let Some(c) = &m.chat {
                    m.working = true;
                    changed = true;
                    c.mirror_working(true);
                }
                if let Some(c) = &m.chat {
                    for step in &steps {
                        for s in shown(step) {
                            changed = true;
                            match s {
                                Shown::Task(t) => c.mirror_task(&t),
                                Shown::Text(t) => c.mirror_text(&t),
                                Shown::Tool(t) => c.mirror_tool(&t),
                            }
                        }
                    }
                }
                if let Some(c) = m.chat.clone() {
                    if !working && m.working {
                        m.working = false;
                        changed = true;
                        c.mirror_working(false);
                    }
                    // done: purge permanently instead of saving to disk forever
                    if !working {
                        agents::purge_helper(&c.id);
                        m.chat = None;
                    }
                }
            }
            // a helper whose file agy took away never says it is done (from Neon): once it has been missing and still for
            // gone_after it is over and its chat is permanently removed.
            for (_, m) in mirrors.iter_mut().filter(|(conv, m)| !seen.contains(*conv) && m.moved.elapsed() >= gone_after) {
                if let Some(c) = m.chat.take() {
                    if m.working {
                        c.mirror_working(false);
                    }
                    agents::purge_helper(&c.id);
                }
                if m.working {
                    m.working = false;
                    changed = true;
                }
            }
            // the look ends a minute after the chat's turn and all its helpers are over and nothing has moved, and at
            // once when the chat is closed or the app is closing
            // agy's own swarm board or roster moved: the window reads it again (`swarm_api`)
            let sig = swarm_sig(&dir);
            if sig != swarm_seen {
                swarm_seen = sig;
                changed = true;
                agents::BUS.put("swarm", json!({"lead": chat.id}));
            }
            let anyone = busy || mirrors.values().any(|m| m.working);
            quiet = if changed || anyone { 0 } else { quiet + 1 };
            if quiet >= quiet_limit || agents::get(&chat.id).is_none() || agents::shutting() {
                break;
            }
            thread::sleep(poll);
        }
        for (_, m) in mirrors {
            let Some(c) = m.chat else { continue };
            if m.working {
                c.mirror_working(false);
            }
            agents::purge_helper(&c.id);
        }
    });
}

/// The most of a transcript one look reads; a line longer than this (one step) is skipped.
const STEP_CAP: u64 = 8 * 1024 * 1024;

/// The whole lines added to a transcript after `from`: the steps in them, and how far is read now (a line still
/// being written waits for the next look). A line longer than STEP_CAP is skipped to its end, never waited on.
pub fn new_steps(path: &Path, from: Reading) -> (Vec<Value>, Reading) {
    new_steps_capped(path, from, STEP_CAP)
}

fn new_steps_capped(path: &Path, from: Reading, cap: u64) -> (Vec<Value>, Reading) {
    let Ok(mut f) = fs::File::open(path) else { return (Vec::new(), from) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // a file that got shorter was written anew: read it from the start
    let from = if len < from.at { Reading::default() } else { from };
    if len == from.at || f.seek(SeekFrom::Start(from.at)).is_err() {
        return (Vec::new(), from);
    }
    let mut buf = Vec::new();
    // a step can be long (a whole file read); a look reads at most `cap` and leaves the rest for the next
    if f.take(cap).read_to_end(&mut buf).is_err() {
        return (Vec::new(), from);
    }
    let full = buf.len() as u64 >= cap;
    // the end of a line too long to take is looked for first
    let start = if from.skipping {
        match buf.iter().position(|b| *b == b'\n') {
            Some(i) => i + 1,
            // still inside it: what was read is passed over
            None => return (Vec::new(), Reading { at: from.at + buf.len() as u64, skipping: true }),
        }
    } else {
        0
    };
    let Some(end) = buf[start..].iter().rposition(|b| *b == b'\n').map(|e| start + e) else {
        // no whole line: one longer than a look reads is skipped, a shorter one waits to be finished
        return if full && start == 0 { (Vec::new(), Reading { at: from.at + buf.len() as u64, skipping: true }) } else { (Vec::new(), Reading { at: from.at + start as u64, skipping: false }) };
    };
    let steps = buf[start..end].split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Value>(l).ok()).collect();
    (steps, Reading { at: from.at + end as u64 + 1, skipping: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agys_own_swarm_shows_its_workers_and_its_board() {
        let root = crate::paths::test_dir("agy-swarm").join("brain");
        let _ = fs::remove_dir_all(&root);
        let conv = root.join("coord-1");
        let swarm = conv.join(".system_generated").join("swarm");
        fs::create_dir_all(&swarm).unwrap();
        assert!(swarm_members(&conv).is_empty(), "no roster yet: no workers");
        fs::write(swarm.join("members.json"), r#"{"title": "Shop redo", "members": {
            "ui": {"conversation_id": "w-ui-1", "role": "Shop UI"},
            "data": {"conversation_id": "w-data-2", "role": "data", "killed": true},
            "bad": {"conversation_id": "../../etc", "role": "x"}}}"#).unwrap();
        fs::write(swarm.join("board.jsonl"), "{\"seq\": 1, \"from\": \"queen\", \"to\": [\"ui\"], \"text\": \"build the shop\", \"ts\": 1700000000}\nnot json\n{\"seq\": 2, \"sender\": \"ui\", \"content\": \"done\"}\n").unwrap();
        let mut m = swarm_members(&conv);
        m.sort_by(|a, b| a.conversation.cmp(&b.conversation));
        assert_eq!(m.len(), 2, "a worker whose id could leave agy's folder is left out: {m:?}");
        assert_eq!((m[0].conversation.as_str(), m[0].stopped), ("w-data-2", true));
        assert_eq!((m[1].conversation.as_str(), m[1].role.as_str(), m[1].kind.as_str()), ("w-ui-1", "ui (Shop UI)", "swarm"));
        assert!(helpers_in(&conv).iter().any(|h| h.conversation == "w-ui-1"), "its workers are shown like helpers");
        let v = swarm_of(&conv);
        assert_eq!(v["swarm"]["title"], "Shop redo");
        assert_eq!(v["swarm"]["members"].as_array().unwrap().len(), 2);
        let posts = v["swarm"]["posts"].as_array().unwrap();
        assert_eq!(posts.len(), 2, "a line that is not JSON is skipped");
        assert_eq!((posts[0]["from"].as_str(), posts[0]["text"].as_str(), posts[0]["t"].as_f64()), (Some("queen"), Some("build the shop"), Some(1700000000.0)));
        assert_eq!((posts[1]["from"].as_str(), posts[1]["text"].as_str()), (Some("ui"), Some("done")), "agy's other field names");
        let before = swarm_sig(&conv);
        fs::write(swarm.join("board.jsonl"), "{\"seq\": 3, \"from\": \"queen\", \"text\": \"next\"}\n").unwrap();
        assert_ne!(before, swarm_sig(&conv), "a board that moved is seen");
        // a chat that ran no swarm: none
        assert_eq!(swarm_of(&root.join("plain"))["swarm"], Value::Null);
        assert_eq!(swarm_api("never-ran-one")["swarm"], Value::Null);
    }
    use serde_json::json;

    #[test]
    fn a_helper_file_says_its_role_and_whether_it_works_and_the_image_helper_is_left_out() {
        let dir = crate::paths::test_dir("agy-helpers").join("brain").join("parent-1");
        let subs = dir.join(".system_generated").join("subagents");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&subs).unwrap();
        // as agy 1.5 wrote them (2026-12-01)
        fs::write(subs.join("a.json"), r#"{"conversationId":"17bb2bc5-067a-49d3-a971-c5a6fb354841", "subagentDescriptor":{"typeName":"research", "role":"Rust AI Runners Auditor"}, "state":"SUBAGENT_STATE_KILLED", "spawnStepIndex":40}"#).unwrap();
        fs::write(subs.join("b.json"), r#"{"conversationId":"fc73f97c-d13a", "subagentDescriptor":{"typeName":"research", "role":"Frontend UI Auditor"}, "state":"SUBAGENT_STATE_RUNNING"}"#).unwrap();
        fs::write(subs.join("c.json"), r#"{"conversationId":"img-1", "subagentDescriptor":{"typeName":"image-generator", "role":"Image Generator"}, "state":"SUBAGENT_STATE_RUNNING"}"#).unwrap();
        fs::write(subs.join("d.json"), r#"{"conversationId":"../../etc", "subagentDescriptor":{"typeName":"research", "role":"x"}}"#).unwrap();
        fs::write(subs.join("e.txt"), "not one").unwrap();
        let mut got: Vec<(String, String, bool, bool)> = helpers_in(&dir).into_iter().map(|h| (h.conversation, h.role, h.working, h.stopped)).collect();
        got.sort();
        assert_eq!(got, [("17bb2bc5-067a-49d3-a971-c5a6fb354841".to_string(), "Rust AI Runners Auditor".to_string(), false, true), ("fc73f97c-d13a".to_string(), "Frontend UI Auditor".to_string(), true, false)]);
        // ALIVE is what agy writes for every helper it has not stopped, finished or not: neither work nor stopped
        fs::write(subs.join("b.json"), r#"{"conversationId":"fc73f97c-d13a", "subagentDescriptor":{"typeName":"research", "role":"Frontend UI Auditor"}, "state":"SUBAGENT_STATE_ALIVE"}"#).unwrap();
        let alive = helpers_in(&dir).into_iter().find(|h| h.conversation == "fc73f97c-d13a").unwrap();
        assert_eq!((alive.working, alive.stopped), (false, false));
        assert!(helpers_in(&dir.join("nowhere")).is_empty());
    }

    #[test]
    fn a_helpers_steps_show_its_task_its_words_and_its_calls() {
        let task = json!({"step_index": 0, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "content": "The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-01T18:56:39Z sender=d0d30b1b priority=MESSAGE_PRIORITY_HIGH content=You are auditing the Fridae repository.\nYour scope is Area 1.\n</SYSTEM_MESSAGE>"});
        assert_eq!(shown(&task), [Shown::Task("You are auditing the Fridae repository.\nYour scope is Area 1.".into())]);
        let notice = json!({"source": "SYSTEM", "type": "SYSTEM_MESSAGE", "content": "<SYSTEM_MESSAGE>\n[Message] sender=system content=[Notice] All your subagents and background tasks have been stopped due to server restart."});
        assert!(shown(&notice).is_empty());
        let plan = json!({"source": "MODEL", "type": "PLANNER_RESPONSE", "content": "Area 1 audit complete.", "tool_calls": [{"name": "run_command", "args": {}}, {"name": "call_mcp_tool", "args": {"ToolName": "\"rbx_texture\""}}]});
        assert_eq!(shown(&plan), [Shown::Text("Area 1 audit complete.".into()), Shown::Tool("run_command".into()), Shown::Tool("rbx_texture".into())]);
        let result = json!({"source": "MODEL", "type": "GENERIC", "content": "Created At: …"});
        assert!(shown(&result).is_empty());
    }

    #[test]
    fn a_helper_is_done_only_when_its_last_step_is_a_reply_with_no_call_left() {
        // as agy 1.5 writes them (2026-12-02): a finished helper's last line, and the steps of one still at work
        let last = json!({"step_index": 5, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Area 1 audit complete."});
        assert!(ends_turn(&last));
        assert!(ends_turn(&json!({"source": "MODEL", "type": "PLANNER_RESPONSE", "content": "Done.", "tool_calls": []})));
        let calling = json!({"source": "MODEL", "type": "PLANNER_RESPONSE", "content": "Reading the file.", "tool_calls": [{"name": "view_file", "args": {}}]});
        assert!(!ends_turn(&calling), "a reply that makes a call waits for its result");
        assert!(!ends_turn(&json!({"source": "MODEL", "type": "GENERIC", "status": "DONE", "content": "Created At: …"})), "a call's result: it thinks on");
        assert!(!ends_turn(&json!({"source": "SYSTEM", "type": "SYSTEM_MESSAGE", "content": "<SYSTEM_MESSAGE> content=Do this"})), "its task: it starts");
        assert!(!ends_turn(&json!({"source": "MODEL", "type": "CHECKPOINT"})));
    }

    #[test]
    fn a_transcript_is_read_a_whole_line_at_a_time() {
        let dir = crate::paths::test_dir("agy-helpers-read");
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("transcript.jsonl");
        fs::write(&p, "{\"step_index\":0}\n{\"step_index\":1}\n{\"step_in").unwrap();
        let (steps, at) = new_steps(&p, Reading::default());
        assert_eq!(steps.len(), 2);
        assert_eq!(new_steps(&p, at).0.len(), 0, "the half-written line waits");
        fs::write(&p, "{\"step_index\":0}\n{\"step_index\":1}\n{\"step_index\":2}\n").unwrap();
        let (steps, at2) = new_steps(&p, at);
        assert_eq!((steps.len(), steps[0]["step_index"].as_i64()), (1, Some(2)));
        assert_eq!(new_steps(&p, Reading { at: at2.at + 100, skipping: false }).0.len(), 3, "a file written anew is read from its start");
        assert_eq!(new_steps(&dir.join("none"), Reading::default()).0.len(), 0);
    }

    #[test]
    fn a_line_longer_than_a_look_reads_is_skipped_not_waited_on() {
        let dir = crate::paths::test_dir("agy-helpers-long");
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("transcript.jsonl");
        // a step of 26 bytes against a look of 20: skipped, then the next step (17 bytes) is read
        let long = format!("{{\"content\":\"{}\"}}", "x".repeat(12));
        fs::write(&p, format!("{long}\n{{\"step_index\":7}}\n")).unwrap();
        let mut read = Reading::default();
        let mut got = Vec::new();
        for _ in 0..8 {
            let (steps, next) = new_steps_capped(&p, read, 20);
            got.extend(steps);
            read = next;
        }
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0]["step_index"], 7);
        assert_eq!(read, Reading { at: fs::metadata(&p).unwrap().len(), skipping: false }, "read to the end");
        // still being written past the cap: passed over, not read again and again
        fs::write(&p, "y".repeat(30)).unwrap();
        let (_, r1) = new_steps_capped(&p, Reading::default(), 10);
        assert_eq!(r1, Reading { at: 10, skipping: true });
    }

    #[test]
    fn a_state_agy_is_not_known_to_use_is_not_work_and_links_are_not_followed() {
        let root = crate::paths::test_dir("agy-helpers-states");
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("brain").join("parent-2");
        let subs = dir.join(".system_generated").join("subagents");
        fs::create_dir_all(&subs).unwrap();
        fs::write(subs.join("a.json"), r#"{"conversationId":"h-none", "subagentDescriptor":{"typeName":"research", "role":"A"}}"#).unwrap();
        fs::write(subs.join("b.json"), r#"{"conversationId":"h-odd", "subagentDescriptor":{"typeName":"research", "role":"B"}, "state":"SUBAGENT_STATE_SOMETHING_NEW"}"#).unwrap();
        fs::write(subs.join("c.json"), r#"{"conversationId":"h-run", "subagentDescriptor":{"typeName":"research", "role":"C"}, "state":"SUBAGENT_STATE_RUNNING"}"#).unwrap();
        let mut got: Vec<(String, bool)> = helpers_in(&dir).into_iter().map(|h| (h.conversation, h.working)).collect();
        got.sort();
        assert_eq!(got, [("h-none".to_string(), false), ("h-odd".to_string(), false), ("h-run".to_string(), true)]);
        // a helper file that is a link, and a conversation folder whose helper list is a link: neither is read
        #[cfg(unix)]
        {
            let elsewhere = root.join("elsewhere");
            fs::create_dir_all(&elsewhere).unwrap();
            fs::write(elsewhere.join("x.json"), r#"{"conversationId":"h-link", "subagentDescriptor":{"role":"L"}, "state":"RUNNING"}"#).unwrap();
            std::os::unix::fs::symlink(elsewhere.join("x.json"), subs.join("d.json")).unwrap();
            assert!(!helpers_in(&dir).iter().any(|h| h.conversation == "h-link"));
            let other = root.join("brain").join("parent-3").join(".system_generated");
            fs::create_dir_all(&other).unwrap();
            std::os::unix::fs::symlink(&elsewhere, other.join("subagents")).unwrap();
            assert!(helpers_in(&root.join("brain").join("parent-3")).is_empty());
            assert!(!plain_below(&root.join("brain").join("parent-3").join(".system_generated").join("subagents").join("x.json"), &root.join("brain")));
        }
    }

    #[test]
    fn what_was_shown_is_bounded_and_remembers_how_far_it_was_read() {
        note_shown("conv-keep", "c-keep", Reading { at: 42, skipping: false });
        assert_eq!(shown_as("conv-keep"), Some(("c-keep".to_string(), Reading { at: 42, skipping: false })), "a later look carries on from there");
        for n in 0..(MOST_SHOWN + 10) {
            note_shown(&format!("conv-fill-{n}"), "c-x", Reading::default());
        }
        assert!(SHOWN.lock().unwrap().len() <= MOST_SHOWN);
        assert_eq!(shown_as("conv-keep"), None, "the oldest went first");
    }

    #[test]
    fn a_look_is_let_go_of_even_when_it_panics() {
        let dir = PathBuf::from("/nowhere/brain/panicking");
        WATCHED.lock().unwrap().get_or_insert_with(HashSet::new).insert(dir.clone());
        let d = dir.clone();
        let _ = thread::spawn(move || {
            let _w = Watching(d);
            panic!("a look that fails");
        })
        .join();
        assert!(!WATCHED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap().contains(&dir));
    }

    #[test]
    fn helpers_in_keeps_newest_when_past_cap() {
        let dir = crate::paths::test_dir("agy-helpers-cap").join("brain").join("parent-cap");
        let subs = dir.join(".system_generated").join("subagents");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&subs).unwrap();
        // Write 205 subagent files where the newest 5 get strictly newer mtimes than the older 200.
        for i in 0..200 {
            fs::write(
                subs.join(format!("old-{i:03}.json")),
                format!(r#"{{"conversationId":"old-{i:03}","subagentDescriptor":{{"typeName":"research","role":"Old {i}"}},"state":"SUBAGENT_STATE_ALIVE"}}"#),
            )
            .unwrap();
        }
        thread::sleep(Duration::from_millis(30));
        for i in 0..5 {
            fs::write(
                subs.join(format!("new-{i}.json")),
                format!(r#"{{"conversationId":"new-{i}","subagentDescriptor":{{"typeName":"research","role":"New {i}"}},"state":"SUBAGENT_STATE_ALIVE"}}"#),
            )
            .unwrap();
        }
        let got = helpers_in(&dir);
        assert_eq!(got.len(), MOST_HELPERS);
        for i in 0..5 {
            assert!(got.iter().any(|h| h.conversation == format!("new-{i}")), "newest helper new-{i} must be retained");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_mirrors_live_purges_on_done_and_remirrors_if_reawoken() {
        let root = crate::paths::test_dir("agy-helpers-watch-lifecycle");
        let _ = fs::remove_dir_all(&root);
        let brain = root.join("brain");
        let parent_conv = brain.join("conv-lead-watch");
        let subs = parent_conv.join(".system_generated").join("subagents");
        let hid_conv = "sub-live-1";
        let transcript = transcript_of(&brain, hid_conv);
        fs::create_dir_all(&subs).unwrap();
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();

        let lead = agents::new_background_chat("Gemini Lead Watch", None).unwrap();
        let since = SystemTime::now();
        let sub_file = subs.join("h1.json");
        fs::write(
            &sub_file,
            r#"{"conversationId":"sub-live-1","subagentDescriptor":{"typeName":"research","role":"Live Auditor"},"state":"SUBAGENT_STATE_ALIVE"}"#,
        )
        .unwrap();
        fs::write(
            &transcript,
            concat!(
                r#"{"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","content":"<SYSTEM_MESSAGE> content=Inspect live helpers</SYSTEM_MESSAGE>"}"#, "\n",
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","content":"","tool_calls":[{"name":"run_command","args":{}}]}"#, "\n"
            ),
        )
        .unwrap();

        watch_with(&lead, parent_conv.clone(), since, Duration::from_millis(20), Duration::from_millis(60), Duration::from_millis(300), 15);

        let deadline = Instant::now() + Duration::from_secs(3);
        let first_helper_id = loop {
            let hs = agents::helpers_of(&lead.id);
            if let Some(h) = hs.first() {
                if h.busy() && h.log_snapshot().iter().any(|e| e["kind"] == "tool") {
                    break h.id.clone();
                }
            }
            assert!(Instant::now() < deadline, "live helper never mirrored task/tool while active");
            thread::sleep(Duration::from_millis(15));
        };

        // Append final reply without tool_calls -> helper finishes -> purged permanently after settle
        use std::io::Write;
        fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap()
            .write_all(b"{\"step_index\":2,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"content\":\"All checked.\",\"tool_calls\":[]}\n")
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while !agents::helpers_of(&lead.id).is_empty() {
            assert!(Instant::now() < deadline, "finished Gemini helper was not purged");
            thread::sleep(Duration::from_millis(15));
        }
        assert!(agents::get(&first_helper_id).is_none());
        assert!(!crate::chat_db::ChatDb::shared().exists_active(&first_helper_id));
        assert!(!crate::chat_db::ChatDb::shared().exists_in_state(&first_helper_id, "deleted"));
        assert!(!crate::paths::work("chats").join(format!("{first_helper_id}.json")).exists());
        assert!(!crate::paths::work("chats").join("deleted").join(format!("{first_helper_id}.json")).exists());

        // Reviving the same subagent conversation with new steps spawns a fresh live mirror
        fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap()
            .write_all(b"{\"step_index\":3,\"source\":\"USER\",\"type\":\"USER_INPUT\",\"content\":\"Second pass\"}\n")
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while agents::helpers_of(&lead.id).is_empty() {
            assert!(Instant::now() < deadline, "revived subagent did not re-open a live mirror");
            thread::sleep(Duration::from_millis(15));
        }

        agents::remove_agent(&lead.id);
        let _ = fs::remove_dir_all(&root);
    }
}
