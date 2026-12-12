//! Claude's own helpers, shown as chats. Claude Code can start helpers of its own mid-turn with its `Agent` tool
//! (`Task` in older versions), one at a time or several at once, in front or in the background. They run inside
//! Claude Code, so the app never starts them, and for one in the background nothing in Claude's output shows its
//! work: only the line of the call in the chat.
//!
//! Claude Code writes them down, though (read from Claude Code 2.1.x's own files, 2026-12-12). For a session `<s>`
//! of a working folder, in its config folder (`carry::claude_config`: the user's own, or an added account's):
//!   projects/<folder>/<s>/subagents/agent-<h>.meta.json   one per helper it started:
//!       {"agentType": "general-purpose", "description": "Critic review", "toolUseId": "toolu_…", "finished": true}
//!       (`finished` is added when its work is over)
//!   projects/<folder>/<s>/subagents/agent-<h>.jsonl        the helper's own conversation, one entry a line:
//!       {"type": "user", "message": {"content": "<its task>"}}                    what it was asked to do
//!       {"type": "user", "message": {"content": [{"type": "tool_result", …}]}}    a call's result
//!       {"type": "assistant", "message": {"stop_reason": "tool_use" | "end_turn" | null,
//!                                         "content": [{"type": "text" | "thinking" | "tool_use", …}]}}
//!       and entries of other types (attachment, api-request, …) that say nothing to show
//!
//! So from the first helper a Claude chat starts, this looks at its session's helpers once a second, as
//! `agy_helpers` does for Gemini's: each new one becomes an expert chat under the chat that started it (read only),
//! named for its description, filled from its conversation as it grows (its task, its words, a line per call), and
//! shown working until Claude Code says it is finished. Only reading: nothing here writes to Claude Code's folder
//! or talks to Claude Code.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime},
};

use serde_json::Value;

use crate::agents::{self, Agent};
use crate::agy_helpers::{Reading, Shown, new_steps};

/// One helper Claude Code started, as its files say.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub id: String,
    pub name: String,
    /// Claude Code says its work is over
    pub finished: bool,
    /// when its conversation (or its description) last changed
    pub modified: SystemTime,
}

/// The most helper files scanned in one session, the most kept (newest `MOST_HELPERS`), and the most of one
/// description file read.
const SCAN_HELPERS: usize = 4096;
const MOST_HELPERS: usize = 200;
const META_CAP: u64 = 64 * 1024;
const NAME_MAX: usize = 60;

/// How long a finished helper stays open, nothing more coming, before its chat closes: its last words are seen.
const SETTLE: Duration = Duration::from_secs(5);
/// A helper Claude Code never called finished that has not moved for this long while the chat that started it is
/// idle is taken to be over (Claude Code was stopped). Long: one in the background goes on after the chat's turn,
/// and a single call of its (a build, a test run) can take many minutes without a line.
const GONE: Duration = Duration::from_secs(30 * 60);
/// A helper of an earlier turn that the app never showed is shown only if it is not finished and moved this lately.
const LATELY: Duration = Duration::from_secs(10 * 60);

fn plain(name: &str) -> bool { !name.is_empty() && name.len() <= 128 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

fn plain_file(path: &Path) -> Option<fs::Metadata> { path.symlink_metadata().ok().filter(|m| m.is_file()) }

/// The folder a session's helpers are written in: `<config>/projects/<folder>/<session>/subagents`, whichever
/// working folder the session is of. Only plain folders: a link is not followed.
pub fn subagents_dir(config: &Path, session: &str) -> Option<PathBuf> {
    if !plain(session) {
        return None;
    }
    let plain_dir = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.is_dir());
    fs::read_dir(config.join("projects")).ok()?.flatten().take(SCAN_HELPERS).map(|e| e.path()).filter(|p| plain_dir(p)).find_map(|p| {
        let session_dir = p.join(session);
        let dir = session_dir.join("subagents");
        (plain_dir(&session_dir) && plain_dir(&dir)).then_some(dir)
    })
}

/// The helpers written in `dir` (a session's `subagents` folder), newest last. Only plain files.
pub fn helpers_in(dir: &Path) -> Vec<Helper> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten().take(SCAN_HELPERS) {
        let file = entry.file_name().to_string_lossy().to_string();
        let Some(id) = file.strip_prefix("agent-").and_then(|f| f.strip_suffix(".meta.json")).filter(|id| plain(id)) else { continue };
        let path = entry.path();
        let Some(meta) = plain_file(&path) else { continue };
        let mut text = String::new();
        if fs::File::open(&path).ok().and_then(|f| f.take(META_CAP).read_to_string(&mut text).ok()).is_none() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        let told = |k: &str| v[k].as_str().map(str::trim).filter(|t| !t.is_empty());
        let name = crate::store_util::clamp_chars(told("description").or(told("agentType")).unwrap_or("Helper"), NAME_MAX).trim_end().to_string();
        let own = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let modified = plain_file(&transcript_of(dir, id)).and_then(|m| m.modified().ok()).map_or(own, |t| t.max(own));
        out.push(Helper { id: id.to_string(), name, finished: v["finished"] == true, modified });
    }
    out.sort_by_key(|h| h.modified);
    let extra = out.len().saturating_sub(MOST_HELPERS);
    out.drain(..extra);
    out
}

/// A helper's own conversation, beside its description.
pub fn transcript_of(dir: &Path, helper: &str) -> PathBuf { dir.join(format!("agent-{helper}.jsonl")) }

/// What one entry of a helper's conversation shows in its chat: its task, its words, a line per call. Its
/// thinking, the results of its calls and Claude Code's own bookkeeping entries show nothing.
pub fn shown(entry: &Value) -> Vec<Shown> {
    let content = &entry["message"]["content"];
    match entry["type"].as_str() {
        Some("user") => content.as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| vec![Shown::Task(t.to_string())]).unwrap_or_default(),
        Some("assistant") => content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| match b["type"].as_str() {
                Some("text") => b["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| Shown::Text(t.to_string())),
                Some("tool_use") => b["name"].as_str().filter(|n| !n.is_empty()).map(|n| Shown::Tool(n.to_string())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether an entry is the helper's or to the helper: one of those says it is at work again (a helper given more to
/// do after it finished).
fn moves(entry: &Value) -> bool { matches!(entry["type"].as_str(), Some("user" | "assistant")) }

/// One helper being shown: its chat (`None` once it is closed, its work done), how far its conversation has been
/// read, and when it last moved.
struct Mirror {
    chat: Option<Arc<Agent>>,
    id: String,
    read: Reading,
    working: bool,
    moved: Instant,
}

/// The sessions being looked at now (one look per session however many calls ask).
static WATCHED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// The helpers shown so far, by session and helper (oldest first, at most `MOST_SHOWN`): the chat each is shown in
/// and how far its conversation was read, so a later look neither shows one twice nor misses its lines.
static SHOWN: Mutex<VecDeque<(String, String, Reading)>> = Mutex::new(VecDeque::new());
const MOST_SHOWN: usize = 500;

fn shown_as(key: &str) -> Option<(String, Reading)> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _, _)| k == key).map(|(_, id, r)| (id.clone(), *r))
}

fn note_shown(key: &str, chat: &str, read: Reading) {
    let mut all = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(k, _, _)| k == key) {
        Some(e) => (e.1, e.2) = (chat.to_string(), read),
        None => {
            all.push_back((key.to_string(), chat.to_string(), read));
            while all.len() > MOST_SHOWN {
                all.pop_front();
            }
        }
    }
}

/// The session is taken off `WATCHED` however its look ends, a panic included.
struct Watching(String);

impl Drop for Watching {
    fn drop(&mut self) {
        WATCHED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).remove(&self.0);
    }
}

/// A Claude chat's turn, in session `session` of the config folder `config`, started a helper: show the helpers of
/// that session, from `since` on (one of an earlier turn is shown only if the app had not shown it and it is still
/// at work).
pub fn watch(chat: &Arc<Agent>, config: PathBuf, session: &str, since: SystemTime) {
    watch_with(chat, config, session, since, Duration::from_secs(1), SETTLE, GONE, 60);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn watch_with(chat: &Arc<Agent>, config: PathBuf, session: &str, since: SystemTime, poll: Duration, settle: Duration, gone_after: Duration, quiet_limit: u32) {
    if !plain(session) {
        return;
    }
    let watched = format!("{}|{session}", config.display());
    {
        let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if !w.get_or_insert_with(HashSet::new).insert(watched.clone()) {
            return;
        }
    }
    let (chat, session) = (chat.clone(), session.to_string());
    thread::spawn(move || {
        let _watching = Watching(watched);
        let mut dir: Option<PathBuf> = None;
        let mut mirrors: HashMap<String, Mirror> = HashMap::new();
        let mut quiet = 0u32;
        loop {
            let mut changed = false;
            let busy = chat.busy();
            // the folder is made when the first helper starts, a moment after the call that starts it is seen
            if dir.is_none() {
                dir = subagents_dir(&config, &session);
            }
            let mut seen = HashSet::new();
            for h in dir.as_deref().map(helpers_in).unwrap_or_default() {
                let (dir, key) = (dir.as_deref().unwrap_or(Path::new("")), format!("{session}/{}", h.id));
                seen.insert(h.id.clone());
                if !mirrors.contains_key(&h.id) {
                    let fresh = h.modified >= since.checked_sub(Duration::from_secs(5)).unwrap_or(since);
                    let lately = !h.finished && h.modified.elapsed().is_ok_and(|d| d < LATELY);
                    let mirror = match shown_as(&key) {
                        // shown by an earlier look: carried on from where that one stopped reading, open or closed (a
                        // closed one opens again only if it gets more to do, never as a second copy)
                        Some((id, read)) => Mirror { chat: agents::get(&id), id, read, working: false, moved: Instant::now() },
                        None if fresh || lately => match agents::claude_helper(&chat, &h.name) {
                            Some(c) => Mirror { id: c.id.clone(), chat: Some(c), read: Reading::default(), working: false, moved: Instant::now() },
                            None => continue,
                        },
                        None => continue,
                    };
                    note_shown(&key, &mirror.id, mirror.read);
                    mirrors.insert(h.id.clone(), mirror);
                }
                let m = mirrors.get_mut(&h.id).unwrap();
                let transcript = transcript_of(dir, &h.id);
                let (entries, read) = if plain_file(&transcript).is_some() { new_steps(&transcript, m.read) } else { (Vec::new(), m.read) };
                let moved = entries.iter().any(moves);
                if read != m.read {
                    m.read = read;
                    note_shown(&key, &m.id, read);
                }
                if moved {
                    m.moved = Instant::now();
                }
                // a closed helper given more to do opens again as a fresh chat
                if moved && m.chat.is_none() && let Some(c) = agents::claude_helper(&chat, &h.name) {
                    m.id = c.id.clone();
                    note_shown(&key, &m.id, m.read);
                    m.chat = Some(c);
                    m.working = false;
                }
                // working until Claude Code says it is finished (and its last words have been up for `settle`), or it
                // has not moved for a long while since the chat that started it went idle
                let gone = !busy && m.moved.elapsed() >= gone_after;
                let working = !((h.finished && m.moved.elapsed() >= settle) || gone);
                // at work (again): its turn opens before its new steps show, so they land in it and its row says what it
                // is doing, not the label a turn opens with
                if working && !m.working && let Some(c) = &m.chat {
                    m.working = true;
                    changed = true;
                    c.mirror_working(true);
                }
                if let Some(c) = &m.chat {
                    for s in entries.iter().flat_map(shown) {
                        changed = true;
                        match s {
                            Shown::Task(t) => c.mirror_task(&t),
                            Shown::Text(t) => c.mirror_text(&t),
                            Shown::Tool(t) => c.mirror_tool(&t),
                        }
                    }
                }
                if let Some(c) = m.chat.clone() {
                    if !working && m.working {
                        m.working = false;
                        changed = true;
                        c.mirror_working(false);
                    }
                    // done: its chat goes, as a finished helper's does, and is not kept on disk
                    if !working {
                        agents::purge_helper(&c.id);
                        m.chat = None;
                    }
                }
            }
            // a helper whose files were taken away never says it is finished
            for (_, m) in mirrors.iter_mut().filter(|(id, m)| !seen.contains(*id) && m.moved.elapsed() >= settle) {
                if let Some(c) = m.chat.take() {
                    if m.working {
                        c.mirror_working(false);
                    }
                    agents::purge_helper(&c.id);
                    changed = true;
                }
                m.working = false;
            }
            // the look ends a minute after the chat's turn and all its helpers are over and nothing has moved, and at
            // once when the chat is closed or the app is closing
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn until(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn add(path: &Path, line: &str) { fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(format!("{line}\n").as_bytes()).unwrap(); }

    #[test]
    fn the_helpers_of_a_session_are_read_from_its_files_and_only_plain_ones() {
        let config = crate::paths::test_dir("claude-helpers-read");
        let _ = fs::remove_dir_all(&config);
        assert_eq!(subagents_dir(&config, "s-1"), None, "nothing written yet");
        let dir = config.join("projects").join("-home-me-game").join("s-1").join("subagents");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(config.join("projects").join("-home-me-other").join("s-2")).unwrap();
        assert_eq!(subagents_dir(&config, "s-1"), Some(dir.clone()));
        assert_eq!(subagents_dir(&config, "s-2"), None, "a session that started no helper");
        assert_eq!(subagents_dir(&config, "../s-1"), None);
        fs::write(dir.join("agent-a1.meta.json"), r#"{"agentType":"general-purpose","description":"  Critic review of the shop  ","toolUseId":"toolu_1"}"#).unwrap();
        fs::write(dir.join("agent-a1.jsonl"), "").unwrap();
        thread::sleep(Duration::from_millis(20));
        fs::write(dir.join("agent-b2.meta.json"), r#"{"agentType":"Explore","finished":true}"#).unwrap();
        fs::write(dir.join("agent-bad name.meta.json"), r#"{"description":"x"}"#).unwrap();
        fs::write(dir.join("agent-c3.meta.json"), "not json").unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("agent-a1.meta.json"), dir.join("agent-link.meta.json")).unwrap();
        let got = helpers_in(&dir);
        assert_eq!(got.iter().map(|h| (h.id.as_str(), h.name.as_str(), h.finished)).collect::<Vec<_>>(), [("a1", "Critic review of the shop", false), ("b2", "Explore", true)]);
        // what an entry shows: the task, the words and a line per call; not thinking, results or bookkeeping
        let entry = |t: &str| serde_json::from_str::<Value>(t).unwrap();
        assert_eq!(shown(&entry(r#"{"type":"user","message":{"content":"Review the shop."}}"#)), [Shown::Task("Review the shop.".into())]);
        assert!(shown(&entry(r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#)).is_empty());
        assert_eq!(
            shown(&entry(r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"hm"},{"type":"text","text":"Reading it."},{"type":"tool_use","name":"Read","input":{}}]}}"#)),
            [Shown::Text("Reading it.".into()), Shown::Tool("Read".into())]
        );
        assert!(shown(&entry(r#"{"type":"attachment","message":{"content":"x"}}"#)).is_empty());
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn a_helper_claude_starts_is_shown_as_it_works_and_goes_when_it_is_finished() {
        let config = crate::paths::test_dir("claude-helpers-watch");
        let _ = fs::remove_dir_all(&config);
        let session = "sess-watch-1";
        let lead = agents::new_background_chat("Claude Lead Watch", None).unwrap();
        // the look starts at the call, before Claude Code has written anything
        watch_with(&lead, config.clone(), session, SystemTime::now(), Duration::from_millis(20), Duration::from_millis(80), Duration::from_secs(30), 100);
        thread::sleep(Duration::from_millis(60));
        assert!(agents::helpers_of(&lead.id).is_empty());
        // what the page is told, gathered as it goes from here (the bus is a ring the other tests fill too, and a read
        // from 0 after it has wrapped is a snapshot without the bus-only events)
        let told = Arc::new(Mutex::new(Vec::<Value>::new()));
        let ear = {
            let (told, lead_id, mut at) = (told.clone(), lead.id.clone(), agents::BUS.cursor());
            thread::spawn(move || {
                while agents::get(&lead_id).is_some() {
                    for e in agents::BUS.after(at, 0.05) {
                        let id = e["id"].as_u64().unwrap_or(0) as usize;
                        if id > at {
                            at = id;
                            told.lock().unwrap().push(e);
                        }
                    }
                }
            })
        };
        let dir = config.join("projects").join("-home-me-game").join(session).join("subagents");
        fs::create_dir_all(&dir).unwrap();
        let (meta, transcript) = (dir.join("agent-h1.meta.json"), transcript_of(&dir, "h1"));
        fs::write(&meta, r#"{"agentType":"general-purpose","description":"Backend worker","toolUseId":"toolu_1"}"#).unwrap();
        add(&transcript, r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"Build the backend."}}"#);
        add(&transcript, r#"{"type":"attachment"}"#);
        add(&transcript, r#"{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"text","text":"Looking at the routes."},{"type":"tool_use","id":"t1","name":"Grep","input":{}}]}}"#);
        until("the helper is shown at work with its task, words and call", || {
            agents::helpers_of(&lead.id).first().is_some_and(|h| {
                let log = h.log_snapshot();
                h.busy()
                    && h.name() == "Backend worker"
                    && log.iter().any(|e| e["kind"] == "user" && e["text"] == "Build the backend.")
                    && log.iter().any(|e| e["kind"] == "text" && e["text"] == "Looking at the routes.")
                    && log.iter().any(|e| e["kind"] == "tool")
            })
        });
        let helper = agents::helpers_of(&lead.id)[0].clone();
        // its turn opens (already started, so no "Starting Claude") before its steps show, so its row says what it does
        let heard = || -> Vec<Value> { told.lock().unwrap().iter().filter(|e| e["agent"] == helper.id.as_str()).cloned().collect() };
        until("the listener has heard its call", || heard().iter().any(|e| e["kind"] == "tool"));
        let told = heard();
        let kinds: Vec<&str> = told.iter().filter_map(|e| e["kind"].as_str()).collect();
        let at = |k: &str| kinds.iter().position(|x| *x == k).unwrap_or_else(|| panic!("no {k} in {kinds:?}"));
        assert!(at("busy") < at("starting") && at("starting") < at("user") && at("user") < at("tool"), "{kinds:?}");
        assert!(told.iter().any(|e| e["kind"] == "starting" && e["phase"].is_null()));
        assert_eq!(helper.refuses_messages(), Some(agents::MIRROR_ONLY), "nothing can be sent to it");
        // a long silence (a call that takes a while) is still work
        thread::sleep(Duration::from_millis(250));
        assert!(agents::get(&helper.id).is_some_and(|h| h.busy()));
        // finished: its last words are shown, then its chat goes and is not kept
        add(&transcript, r#"{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"All done."}]}}"#);
        fs::write(&meta, r#"{"agentType":"general-purpose","description":"Backend worker","toolUseId":"toolu_1","finished":true}"#).unwrap();
        until("the finished helper's chat goes", || agents::helpers_of(&lead.id).is_empty());
        assert!(agents::get(&helper.id).is_none());
        assert!(!crate::chat_db::ChatDb::shared().exists_active(&helper.id));
        assert!(!crate::paths::work("chats").join(format!("{}.json", helper.id)).exists());
        // given more to do (a message sent to it): it is shown again, once, from the new lines on
        fs::write(&meta, r#"{"agentType":"general-purpose","description":"Backend worker","toolUseId":"toolu_1"}"#).unwrap();
        add(&transcript, r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"One more thing."}}"#);
        until("it is shown again", || agents::helpers_of(&lead.id).first().is_some_and(|h| h.busy() && h.log_snapshot().iter().any(|e| e["kind"] == "user" && e["text"] == "One more thing.")));
        let again = agents::helpers_of(&lead.id);
        assert_eq!(again.len(), 1);
        assert!(!again[0].log_snapshot().iter().any(|e| e["text"] == "Build the backend."), "only what is new");
        // the chat that started it is closed: the look ends and its helpers go
        agents::purge_helper(&again[0].id);
        agents::remove_agent(&lead.id);
        let _ = ear.join();
        let _ = fs::remove_dir_all(&config);
    }
}
