//! The learning loop (docs/superpowers/specs/2026-12-02-learning-loop-design.md): what Fridae learns from the user's
//! chats, checked before it is kept.
//!
//! When a review is due (spec §4): per chat, the user's own messages (`from == "you"`) and tool steps since the last
//! review are counted; at 10 messages or 25 steps, after a turn (`Agent::after_turn`, right after its "done"), the
//! reviewer runs on a thread of its own. Both counts start again when a review runs and when the chat's AI itself saved
//! a note, rule, profile line or skill (its line in the change history). `/learn` makes a review due now.

pub mod review;
pub mod scan;
pub mod synthesis;
pub mod trajectory;
pub mod validate;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use serde_json::{json, Value};

use crate::agents::{sender_of, Agent, Sender};
use crate::paths;

/// A review is due after this many of the user's own messages...
pub const DUE_MESSAGES: usize = 10;
/// ...or this many tool steps.
pub const DUE_STEPS: usize = 25;
/// What a `/learn <folder or URL>` turn is told.
pub const LEARN_SOURCE: &str = include_str!("../text/learn_source.txt");

pub(crate) fn char_len(s: &str) -> usize {
    s.chars().count()
}

pub(crate) fn cut_end(s: &str, max_chars: usize) -> String {
    if char_len(s) <= max_chars {
        s.to_string()
    } else if max_chars == 0 {
        String::new()
    } else {
        format!("{}…", s.chars().take(max_chars.saturating_sub(1)).collect::<String>())
    }
}

pub(crate) fn cut_middle(s: &str, max_chars: usize, min_cut: usize, mark: &str) -> String {
    let len = char_len(s);
    if len <= max_chars {
        return s.to_string();
    }
    if max_chars < min_cut {
        return s.chars().take(max_chars).collect();
    }
    let keep = max_chars.saturating_sub(char_len(mark));
    let head_len = keep / 3;
    let tail_len = keep.saturating_sub(head_len);
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s.chars().skip(len.saturating_sub(tail_len)).collect();
    format!("{head}{mark}{tail}")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_section(out: &mut String, cap: usize, tail_len: usize, title: &str, body: &str, max_share: usize, min_cut: usize, mark: &str) {
    let body = body.trim();
    if body.is_empty() {
        return;
    }
    let room = cap.saturating_sub(char_len(out) + tail_len).min(max_share);
    let frame = format!("\n\n{title}:\n");
    let frame_len = char_len(&frame);
    if room <= frame_len + 20 {
        return;
    }
    out.push_str(&frame);
    out.push_str(&cut_middle(body, room - frame_len, min_cut, mark));
}

pub(crate) fn finish_prompt(mut out: String, tail: &str, cap: usize) -> String {
    out.push_str(tail);
    if char_len(&out) > cap {
        out = out.chars().take(cap).collect();
    }
    out
}

pub(crate) fn is_safe_dotted_id(id: &str, max_chars: usize) -> bool {
    !id.is_empty()
        && char_len(id) <= max_chars
        && !id.starts_with('.')
        && !id.contains("..")
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

pub(crate) fn parse_json_object(raw_json: &str, allow_fallback: bool, matches: impl Fn(&Value) -> bool) -> Option<Value> {
    let t = raw_json.trim();
    let mut fallback: Option<Value> = None;
    for at in t.match_indices('{').map(|(i, _)| i).take(24) {
        if let Some(Ok(v)) = serde_json::Deserializer::from_str(&t[at..]).into_iter::<Value>().next()
            && v.is_object()
        {
            if matches(&v) {
                return Some(v);
            }
            if allow_fallback && fallback.is_none() {
                fallback = Some(v);
            }
        }
    }
    fallback
}

pub(crate) fn read_tail_text(path: &Path, max_bytes: u64) -> Option<(String, bool)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some((String::from_utf8_lossy(&buf).into_owned(), from > 0))
}

/// How a turn ended, as the gate reads it.
#[derive(Clone, Copy, Debug, Default)]
pub struct End {
    pub stopped: bool,
    pub failed: bool,
    pub compaction: bool,
}

/// Chats a review is running for (one at a time per chat).
static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
/// Chats whose user asked for a review (`/learn`) while a turn ran: reviewed when it ends.
static ASKED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
/// Chats running a `/learn <source>` turn, and when it began: the skill it saves is shown on the chip after it.
static SOURCES: LazyLock<Mutex<HashMap<String, f64>>> = LazyLock::new(Default::default);
/// Per chat: the place in its log the counts start from after its AI saved something itself, and when the change
/// history was last looked at for it.
static RESETS: LazyLock<Mutex<HashMap<String, (usize, f64)>>> = LazyLock::new(Default::default);

/// Whether a turn's end may be followed by a review: not stopped, not failed, not a helper's (an expert, worker,
/// critic, researcher: `is_subagent` or a role), not a compaction, and learning on. A carry-on, overnight run or
/// Studio step waiting next does not stop it.
pub fn may_review(end: &End, helper: bool, on: bool) -> bool {
    !end.stopped && !end.failed && !end.compaction && !helper && on
}

/// The user's own messages and the tool steps in `log` from `since`: (messages, steps). Messages another chat or the
/// app sent never count.
pub fn counts(log: &[Value], since: usize) -> (usize, usize) {
    let tail = &log[since.min(log.len())..];
    let mine = tail.iter().filter(|e| e["kind"] == "user" && sender_of(e) == Sender::You).count();
    let steps = tail.iter().filter(|e| e["kind"] == "tool").count();
    (mine, steps)
}

/// Whether the counts make a review due.
pub fn due(messages: usize, steps: usize) -> bool {
    messages >= DUE_MESSAGES || steps >= DUE_STEPS
}

/// Why a review runs after this turn, if one does: asked for (`/learn`), or due by the counts from `since`.
pub fn decide(log: &[Value], since: usize, asked: bool) -> Option<review::Why> {
    if asked {
        return Some(review::Why::Asked);
    }
    let (m, s) = counts(log, since);
    due(m, s).then_some(review::Why::Due)
}

/// Takes the chat's place for a review: false when one runs for it already.
pub fn claim(chat: &str) -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).insert(chat.to_string())
}

pub fn release(chat: &str) {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).remove(chat);
}

fn ledger(know: &Path) -> std::path::PathBuf {
    know.join(".fridae-learning").join("ledger.jsonl")
}

fn ledger_tail(know: &Path) -> Vec<Value> {
    let Some((text, skipped)) = read_tail_text(&ledger(know), 512 * 1024) else {
        return Vec::new();
    };
    text.lines().skip(usize::from(skipped)).filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Whether the chat's own AI saved a note, rule, profile line or skill after `t` (its `ai:<chat>` line in the change
/// history at `know`).
pub fn ai_saved_since(know: &Path, chat: &str, t: f64) -> bool {
    let by = format!("ai:{chat}");
    ledger_tail(know).iter().any(|l| l["by"] == by.as_str() && l["at"].as_f64().unwrap_or(0.0) > t && l["action"] != "undo")
}

/// The skills the chat's AI made after `t`, as the chip's items.
pub fn skills_made_since(know: &Path, chat: &str, t: f64) -> Vec<Value> {
    let by = format!("ai:{chat}");
    ledger_tail(know)
        .iter()
        .filter(|l| l["by"] == by.as_str() && l["kind"] == "skill" && l["action"] == "create" && l["at"].as_f64().unwrap_or(0.0) >= t)
        .map(|l| {
            let path = l["path"].as_str().unwrap_or("");
            let name = Path::new(path).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            json!({"id": l["id"], "kind": "skill_new", "title": name, "summary": format!("New skill: {name}"), "status": "saved", "entry": l["id"], "path": path, "flag": l["flag"]})
        })
        .collect()
}

fn knowledge() -> std::path::PathBuf {
    crate::categories::knowledge(&paths::PATHS.home)
}

/// Where the counts start for `chat`: after the last review, or after its AI's own save (`RESETS`), whichever is later.
fn since_for(chat: &str, log: &[Value], know: &Path) -> usize {
    let mut resets = RESETS.lock().unwrap_or_else(|e| e.into_inner());
    let (mark, looked) = resets.get(chat).copied().unwrap_or((0, 0.0));
    let now = paths::now_secs();
    let mark = if ai_saved_since(know, chat, looked) { log.len() } else { mark };
    resets.insert(chat.to_string(), (mark, now));
    review::since_of(log).max(mark.min(log.len()))
}

/// Pre-compaction memory flush (Hermes-style): before older turns are summarized away by `compact.rs`,
/// trigger a non-blocking learning review on any unreviewed span so corrections & preferences are never lost.
pub fn flush_before_compaction(agent: &Arc<Agent>) {
    if !paths::learning_on() || agent.is_subagent() || agent.role().is_some() {
        return;
    }
    let log = agent.log_snapshot();
    let since = since_for(&agent.id, &log, &knowledge());
    let (msgs, steps) = counts(&log, since);
    if msgs > 0 || steps >= 5 {
        start(agent, review::Why::Due);
    }
}

/// After a turn (`Agent::after_turn`, right after its "done"): the review, on a thread of its own, when one is due or
/// was asked for. Never waits for it.
pub fn after_turn(agent: &Arc<Agent>, end: &End) {
    let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner()).remove(&agent.id);
    let source = SOURCES.lock().unwrap_or_else(|e| e.into_inner()).remove(&agent.id);
    let helper = agent.is_subagent() || agent.role().is_some();
    if !may_review(end, helper, paths::learning_on()) {
        return;
    }
    let know = knowledge();
    if let Some(t) = source {
        // a `/learn <source>` turn: the skill its AI saved goes on the chip
        let items = skills_made_since(&know, &agent.id, t);
        let upto = agent.log_snapshot().len();
        agent.put("learned", json!({"review": paths::random_hex(1)[..10].to_string(), "items": items, "upto": upto, "asked": true, "source": true, "nothing": items.is_empty()}));
        RESETS.lock().unwrap_or_else(|e| e.into_inner()).insert(agent.id.clone(), (upto, paths::now_secs()));
        return;
    }
    let log = agent.log_snapshot();
    let since = since_for(&agent.id, &log, &know);
    let Some(why) = decide(&log, since, asked) else { return };
    start(agent, why);
}

struct ClaimGuard(String);

impl Drop for ClaimGuard {
    fn drop(&mut self) {
        release(&self.0);
    }
}

/// The review, started on its own thread unless one runs for the chat already (that one's counts stay).
fn start(agent: &Arc<Agent>, why: review::Why) -> bool {
    if !claim(&agent.id) {
        return false;
    }
    let guard = ClaimGuard(agent.id.clone());
    #[cfg(not(test))]
    std::thread::spawn(move || {
        let _guard = guard;
        let _ = review::run(&_guard.0, why);
    });
    #[cfg(test)]
    {
        let _ = why;
        drop(guard);
    }
    true
}

/// `/learn` (`POST /api/learning/run`): a review now when the chat is idle, else after the turn under way. Returns
/// `{ok, now}` or why not.
pub fn ask_now(agent: &Arc<Agent>) -> Value {
    if agent.is_subagent() || agent.role().is_some() {
        return json!({"ok": false, "error": "Fridae reviews the chats you talk to, not its helpers."});
    }
    if !paths::learning_on() {
        return json!({"ok": false, "error": "Learning is off. Turn it on in Settings › Knowledge › Learning."});
    }
    if agent.is_working() {
        ASKED.lock().unwrap_or_else(|e| e.into_inner()).insert(agent.id.clone());
        return json!({"ok": true, "now": false});
    }
    if !start(agent, review::Why::Asked) {
        return json!({"ok": true, "now": false, "running": true});
    }
    json!({"ok": true, "now": true})
}

/// `/learn <folder or URL>`: the message the chat's AI is sent (`text/learn_source.txt` with the source), or why the
/// source is refused.
pub fn source_message(source: &str) -> Result<String, String> {
    let s = source.trim();
    if s.is_empty() || s.chars().count() > 2000 || s.contains('\0') {
        return Err("Give a folder or a link after /learn.".into());
    }
    Ok(LEARN_SOURCE.trim().replace("{source}", s))
}

/// Notes that a `/learn <source>` turn starts for `chat` now.
pub fn source_started(chat: &str) {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner()).insert(chat.to_string(), paths::now_secs() - 1.0);
}

/// A chip item's new status (`learned_item`): Save or Skip of an "Ask me first" item, Undo or Redo.
pub fn item_event(review: &str, item: &str, status: &str, extra: Value) -> Value {
    let mut ev = json!({"review": review, "item": item, "status": status});
    if let (Some(o), Some(e)) = (ev.as_object_mut(), extra.as_object()) {
        o.extend(e.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
    }
    ev
}

#[cfg(test)]
mod tests {
    use super::*;

    fn you(t: &str) -> Value {
        json!({"kind": "user", "text": t, "from": "you"})
    }

    #[test]
    fn due_after_ten_of_your_messages_or_25_steps() {
        let mut log: Vec<Value> = (0..9).map(|i| you(&format!("m{i}"))).collect();
        assert_eq!(decide(&log, 0, false), None);
        log.push(you("m9"));
        assert_eq!(decide(&log, 0, false), Some(review::Why::Due));
        assert_eq!(decide(&log, 1, false), None, "counted from the last review");
        let steps: Vec<Value> = (0..24).map(|_| json!({"kind": "tool", "label": "Reading a file"})).collect();
        assert_eq!(decide(&steps, 0, false), None);
        let mut steps = steps;
        steps.push(json!({"kind": "tool", "label": "Reading a file"}));
        assert_eq!(decide(&steps, 0, false), Some(review::Why::Due));
    }

    #[test]
    fn messages_from_the_app_or_another_chat_do_not_count() {
        let mut log: Vec<Value> = (0..9).map(|i| you(&format!("m{i}"))).collect();
        log.push(json!({"kind": "user", "text": "carry on", "from": "app"}));
        log.push(json!({"kind": "user", "text": "hi from c9", "from": "chat:c9"}));
        log.push(json!({"kind": "user", "text": "carry on", "auto": true}));
        log.push(json!({"kind": "user", "text": "a wake", "app": true}));
        assert_eq!(counts(&log, 0), (9, 0));
        assert_eq!(decide(&log, 0, false), None);
        log.push(json!({"kind": "user", "text": "typed before from was logged"}));
        assert_eq!(decide(&log, 0, false), Some(review::Why::Due));
    }

    #[test]
    fn the_ai_saving_a_note_resets_the_count() {
        let know = paths::test_dir("learning-reset").join("Knowledge");
        std::fs::create_dir_all(know.join(".fridae-learning")).unwrap();
        let now = paths::now_secs();
        std::fs::write(ledger(&know), format!("{}\n{}\n", json!({"id": "1-a", "at": now - 100.0, "by": "ai:cOther", "kind": "note", "action": "create"}), json!({"id": "2-b", "at": now, "by": "ai:cReset", "kind": "note", "action": "create"}))).unwrap();
        assert!(ai_saved_since(&know, "cReset", now - 10.0));
        assert!(!ai_saved_since(&know, "cReset", now + 1.0));
        assert!(!ai_saved_since(&know, "cNobody", 0.0));
        let log: Vec<Value> = (0..12).map(|i| you(&format!("m{i}"))).collect();
        assert_eq!(since_for("cReset", &log, &know), 12, "counts start again after the AI's own save");
        assert_eq!(decide(&log, since_for("cReset", &log, &know), false), None);
        let mut log = log;
        log.extend((0..10).map(|i| you(&format!("n{i}"))));
        assert_eq!(since_for("cReset", &log, &know), 12, "the save is counted once");
        assert_eq!(decide(&log, 12, false), Some(review::Why::Due));
        // a skill the AI made for /learn <source> is the chip's item
        std::fs::write(ledger(&know), format!("{}\n", json!({"id": "3-c", "at": now, "by": "ai:cSrc", "kind": "skill", "action": "create", "path": "/k/UI and UX/Skills/menu-motion/SKILL.md"}))).unwrap();
        let items = skills_made_since(&know, "cSrc", now - 1.0);
        assert_eq!(items[0]["summary"], "New skill: menu-motion");
    }

    #[test]
    fn helpers_and_stopped_turns_are_never_reviewed() {
        let ok = End::default();
        assert!(may_review(&ok, false, true));
        assert!(!may_review(&ok, true, true), "a helper, expert, worker, critic or researcher");
        assert!(!may_review(&End { stopped: true, ..ok }, false, true));
        assert!(!may_review(&End { failed: true, ..ok }, false, true));
        assert!(!may_review(&End { compaction: true, ..ok }, false, true));
        assert!(!may_review(&ok, false, false), "learning off");
        // through the hook: an expert's chat never starts one
        let x = crate::agents::spawn_helper(None, "worker", "Helper: learn", None, None, None).unwrap();
        for i in 0..10 {
            x.put("user", you(&format!("m{i}")));
        }
        after_turn(&x, &ok);
        assert!(!x.log_snapshot().iter().any(|e| e["kind"] == "learned"));
        crate::agents::remove_agent(&x.id);
    }

    #[test]
    fn a_carry_on_does_not_block_a_due_review() {
        // a carry-on waiting next is not an input of the gate: the counts alone decide
        let mut log: Vec<Value> = (0..10).map(|i| you(&format!("m{i}"))).collect();
        log.push(json!({"kind": "user", "text": "Carry on.", "from": "app", "auto": true}));
        assert!(may_review(&End::default(), false, true));
        assert_eq!(decide(&log, 0, false), Some(review::Why::Due));
    }

    #[test]
    fn one_review_at_a_time_per_chat() {
        assert!(claim("cOne"));
        assert!(!claim("cOne"), "a second due review while one runs is skipped");
        assert!(claim("cTwo"), "another chat's is its own");
        release("cOne");
        assert!(claim("cOne"));
        release("cOne");
        release("cTwo");
        // Drop guard releases even on panic
        assert!(claim("cPanic"));
        let _ = std::panic::catch_unwind(|| {
            let _g = ClaimGuard("cPanic".into());
            panic!("boom");
        });
        assert!(claim("cPanic"), "ClaimGuard must release RUNNING on panic");
        release("cPanic");
    }

    #[test]
    fn learn_command_reviews_now() {
        assert_eq!(decide(&[], 0, true), Some(review::Why::Asked), "whatever the counts");
        let a = crate::agents::new_agent(Some("claude")).unwrap();
        if paths::learning_on() {
            assert_eq!(ask_now(&a), json!({"ok": true, "now": true}));
        }
        assert!(source_message("  ").is_err());
        let m = source_message("https://example.com/docs").unwrap();
        assert!(m.contains("https://example.com/docs") && m.contains("rbx_skill"));
        crate::agents::remove_agent(&a.id);
    }

    #[test]
    fn item_events_carry_only_what_is_known() {
        let ev = item_event("r1", "i1", "undone", json!({"undo_entry": "5-u", "why": null}));
        assert_eq!(ev, json!({"review": "r1", "item": "i1", "status": "undone", "undo_entry": "5-u"}));
    }
}
