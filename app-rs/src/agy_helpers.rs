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
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime},
};

use serde_json::Value;

use crate::agents::{self, Agent};

/// One helper agy started, as its file says.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub conversation: String,
    pub role: String,
    pub kind: String,
    /// still working: agy says so, or has not said it stopped
    pub working: bool,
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

/// The helpers of conversation `dir` (`brain/<c>`), but the image helper: newest last.
pub fn helpers_in(dir: &Path) -> Vec<Helper> {
    let mut out: Vec<Helper> = fs::read_dir(dir.join(".system_generated").join("subagents"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                return None;
            }
            let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            let v: Value = serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()?;
            helper_of(&v, modified)
        })
        .filter(|h| h.kind != "image-generator")
        .collect();
    out.sort_by_key(|h| h.modified);
    out
}

fn helper_of(v: &Value, modified: SystemTime) -> Option<Helper> {
    let conversation = v["conversationId"].as_str().filter(|c| plain(c))?.to_string();
    let d = &v["subagentDescriptor"];
    let kind = d["typeName"].as_str().unwrap_or("").to_string();
    let role = d["role"].as_str().map(str::trim).filter(|r| !r.is_empty()).map(str::to_string).unwrap_or_else(|| "Gemini's helper".to_string());
    let state = v["state"].as_str().unwrap_or("").to_ascii_uppercase();
    let stopped = ["KILLED", "DONE", "COMPLETED", "FINISHED", "FAILED", "ERROR", "IDLE", "CANCELLED", "STOPPED"].iter().any(|s| state.ends_with(s));
    Some(Helper { conversation, role, kind, working: !stopped, modified })
}

/// A conversation id as agy writes them: nothing that could lead out of its folder.
fn plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The helper's transcript, next to its conversation's in agy's `brain` folder.
pub fn transcript_of(brain: &Path, helper: &str) -> PathBuf {
    brain.join(helper).join(".system_generated").join("logs").join("transcript.jsonl")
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

/// One helper being shown: its chat, and how far its transcript has been read.
struct Mirror {
    chat: Arc<Agent>,
    read: u64,
    working: bool,
}

/// The conversations being looked at now (one look per conversation however many turns ask).
static WATCHED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// Every helper shown so far, by its conversation: a later turn of the same chat does not show it twice.
static SHOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// A Gemini chat's turn is in conversation `dir` (`brain/<c>`): show the helpers it starts, from `since` on (a
/// helper started by an earlier turn is shown again only if the app had not shown it, and it is still working).
pub fn watch(chat: &Arc<Agent>, dir: PathBuf, since: SystemTime) {
    {
        let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if !w.get_or_insert_with(HashSet::new).insert(dir.clone()) {
            return;
        }
    }
    let chat = chat.clone();
    thread::spawn(move || {
        let brain = dir.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut mirrors: HashMap<String, Mirror> = HashMap::new();
        let mut quiet = 0u32;
        loop {
            let mut changed = false;
            for h in helpers_in(&dir) {
                if !mirrors.contains_key(&h.conversation) {
                    let known = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&h.conversation).cloned();
                    let fresh = h.modified >= since.checked_sub(Duration::from_secs(5)).unwrap_or(since);
                    let helper_chat = match known.and_then(|id| agents::get(&id)) {
                        Some(c) => c,
                        None if fresh || h.working => match agents::gemini_helper(&chat, &h.role) {
                            Some(c) => c,
                            None => continue,
                        },
                        None => continue,
                    };
                    SHOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(h.conversation.clone(), helper_chat.id.clone());
                    let read = if known_read(&helper_chat) { u64::MAX } else { 0 };
                    mirrors.insert(h.conversation.clone(), Mirror { chat: helper_chat, read, working: false });
                }
                let m = mirrors.get_mut(&h.conversation).unwrap();
                if m.read == u64::MAX {
                    // shown already, by an earlier look: carry on from the transcript's end
                    m.read = fs::metadata(transcript_of(&brain, &h.conversation)).map(|x| x.len()).unwrap_or(0);
                }
                let (steps, read) = new_steps(&transcript_of(&brain, &h.conversation), m.read);
                m.read = read;
                for step in &steps {
                    for s in shown(step) {
                        changed = true;
                        match s {
                            Shown::Task(t) => m.chat.mirror_task(&t),
                            Shown::Text(t) => m.chat.mirror_text(&t),
                            Shown::Tool(t) => m.chat.mirror_tool(&t),
                        }
                    }
                }
                // working while agy says so, or while its transcript grows
                let working = h.working || !steps.is_empty();
                if working != m.working {
                    m.working = working;
                    changed = true;
                    m.chat.mirror_working(working);
                }
            }
            // the look ends a minute after the chat's turn and all its helpers are over and nothing has moved
            let anyone = chat.busy() || mirrors.values().any(|m| m.working);
            quiet = if changed || anyone { 0 } else { quiet + 1 };
            if quiet >= 60 || agents::get(&chat.id).is_none() {
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
        for m in mirrors.values().filter(|m| m.working) {
            m.chat.mirror_working(false);
        }
        WATCHED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).remove(&dir);
    });
}

/// A helper's chat the app made in an earlier look has its transcript shown already.
fn known_read(chat: &Agent) -> bool {
    chat.events_count() > 2
}

/// The whole lines added to a transcript after byte `from`: the steps in them, and how far is read now (a line still
/// being written waits for the next look).
pub fn new_steps(path: &Path, from: u64) -> (Vec<Value>, u64) {
    let Ok(mut f) = fs::File::open(path) else { return (Vec::new(), from) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // a file that got shorter was written anew: read it from the start
    let from = if len < from { 0 } else { from };
    if len == from || f.seek(SeekFrom::Start(from)).is_err() {
        return (Vec::new(), from);
    }
    let mut buf = Vec::new();
    // a step can be long (a whole file read); a look reads at most 8 MB and leaves the rest for the next
    if f.take(8 * 1024 * 1024).read_to_end(&mut buf).is_err() {
        return (Vec::new(), from);
    }
    let Some(end) = buf.iter().rposition(|b| *b == b'\n') else { return (Vec::new(), from) };
    let steps = buf[..end].split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Value>(l).ok()).collect();
    (steps, from + end as u64 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut got: Vec<(String, String, bool)> = helpers_in(&dir).into_iter().map(|h| (h.conversation, h.role, h.working)).collect();
        got.sort();
        assert_eq!(got, [("17bb2bc5-067a-49d3-a971-c5a6fb354841".to_string(), "Rust AI Runners Auditor".to_string(), false), ("fc73f97c-d13a".to_string(), "Frontend UI Auditor".to_string(), true)]);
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
    fn a_transcript_is_read_a_whole_line_at_a_time() {
        let dir = crate::paths::test_dir("agy-helpers-read");
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("transcript.jsonl");
        fs::write(&p, "{\"step_index\":0}\n{\"step_index\":1}\n{\"step_in").unwrap();
        let (steps, at) = new_steps(&p, 0);
        assert_eq!(steps.len(), 2);
        assert_eq!(new_steps(&p, at).0.len(), 0, "the half-written line waits");
        fs::write(&p, "{\"step_index\":0}\n{\"step_index\":1}\n{\"step_index\":2}\n").unwrap();
        let (steps, at2) = new_steps(&p, at);
        assert_eq!((steps.len(), steps[0]["step_index"].as_i64()), (1, Some(2)));
        assert_eq!(new_steps(&p, at2 + 100).0.len(), 3, "a file written anew is read from its start");
        assert_eq!(new_steps(&dir.join("none"), 0).0.len(), 0);
    }
}
