//! How much each turn used: tokens from every AI (Claude, Gemini, ChatGPT, Cursor), and Claude Code's own cost estimate.
//!
//! One line per turn is appended to `work/usage.jsonl` ({t, ai, chat, input, output, cache_read, cache_write, cost},
//! plus {session, session_cost} for Claude Code). Claude Code's `total_cost_usd` is the session's running total, so a
//! turn's `cost` is the difference from that session's previous total; its token counts are the turn's own.
//! The window adds them up for "today" in the user's own time zone, so nothing here needs a calendar.

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

use serde_json::{Value, json};

use crate::paths;

static LOCK: Mutex<()> = Mutex::new(());
/// Each Claude Code session's running cost total as last seen, to turn it into per-turn costs.
static SESSION_COST: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);
/// Cached per-chat totals keyed by `(path, mtime, len)` so repeated `/api/chat-usage` hovers are O(1).
static CHAT_TOTALS: LazyLock<Mutex<Option<CachedChatTotals>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Default, Clone, Copy)]
struct Totals {
    turns: u64,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    cost: f64,
    costed: u64,
    unreported: u64,
}

impl Totals {
    fn add_value(&mut self, v: &Value) {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        self.turns += 1;
        self.input += n("input");
        self.output += n("output");
        self.cache_read += n("cache_read");
        self.cache_write += n("cache_write");
        if let Some(c) = v["cost"].as_f64() {
            self.cost += c;
            self.costed += 1;
        }
        if v["unreported"] == true {
            self.unreported += 1;
        }
    }

    fn json(&self) -> Value {
        json!({
            "turns": self.turns, "input": self.input, "output": self.output,
            "cache_read": self.cache_read, "cache_write": self.cache_write,
            "total": self.input + self.output + self.cache_read + self.cache_write,
            "cost": self.cost, "costed": self.costed, "unreported": self.unreported
        })
    }
}

struct CachedChatTotals {
    path: PathBuf,
    sig: (SystemTime, u64),
    per_chat: HashMap<String, Totals>,
}
/// Lines older than this are dropped when the file is next tidied.
const KEEP_SECS: f64 = 62.0 * 24.0 * 3600.0;

/// One turn's usage, as each AI reports it.
#[derive(Default, Clone, Copy)]
pub struct Turn {
    /// Fresh input tokens (not read from the cache).
    pub input: u64,
    /// Output tokens, thinking included.
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// This turn's cost: Claude Code's estimate at API prices. The other AIs do not report one.
    pub cost: Option<f64>,
    /// Claude Code only: the session's running total that `cost` was worked out from.
    pub session_cost: Option<f64>,
    /// The AI ran the turn and reported nothing about it (Cursor on its kept connection: measured, no token counts
    /// anywhere over ACP). Logged as a turn with no numbers, so the page says "not reported" instead of zero.
    pub unreported: bool,
}

impl Turn {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    /// Nothing to log: no counts, no cost, and not a turn whose usage went unreported.
    pub fn is_empty(&self) -> bool {
        self.total() == 0 && self.cost.unwrap_or(0.0) == 0.0 && !self.unreported
    }

    /// A turn that ran and whose usage the AI did not report.
    pub fn not_reported() -> Turn {
        Turn { unreported: true, ..Default::default() }
    }

    /// From Claude Code's `result` event.
    pub fn from_claude(e: &Value) -> Turn {
        let u = &e["usage"];
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        Turn {
            input: n("input_tokens"),
            output: n("output_tokens"),
            cache_read: n("cache_read_input_tokens"),
            cache_write: n("cache_creation_input_tokens"),
            cost: e["total_cost_usd"].as_f64(),
            session_cost: e["total_cost_usd"].as_f64(),
            unreported: false,
        }
    }

    /// From Claude Code's `result` event, with the cost made per-turn from the session's running total.
    pub fn from_claude_session(e: &Value) -> Turn {
        let mut t = Turn::from_claude(e);
        if let (Some(total), Some(session)) = (t.session_cost, e["session_id"].as_str()) {
            t.cost = Some(session_cost_step(session, total));
        }
        t
    }

    /// From Antigravity's `result.usage`.
    pub fn from_antigravity(u: &Value) -> Turn {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        Turn { input: n("input_tokens"), output: n("output_tokens") + n("thinking_tokens"), cache_read: n("cache_read_tokens"), ..Default::default() }
    }

    /// From the answer to an ACP prompt as agy gives it (`usage`: measured, `tests/fixtures/gemini/acp-*.wire`).
    pub fn from_agy_acp(u: &Value) -> Turn {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        Turn { input: n("inputTokens"), output: n("outputTokens") + n("thoughtTokens"), cache_read: n("cachedReadTokens"), cache_write: n("cachedWriteTokens"), ..Default::default() }
    }

    /// From Codex's `turn.completed.usage`, whose input count includes the cached part.
    pub fn from_codex(u: &Value) -> Turn {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let cached = n("cached_input_tokens");
        Turn { input: n("input_tokens").saturating_sub(cached), output: n("output_tokens") + n("reasoning_output_tokens"), cache_read: cached, ..Default::default() }
    }

    /// From Cursor's `result.usage`. Its input count leaves out the cached part (as Claude Code's does), and
    /// `reasoningTokens` is taken to be part of `outputTokens` (OpenAI's way), so it is not added again.
    pub fn from_cursor(u: &Value) -> Turn {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        Turn { input: n("inputTokens"), output: n("outputTokens"), cache_read: n("cacheReadTokens"), cache_write: n("cacheWriteTokens"), ..Default::default() }
    }

    pub fn json(&self) -> Value {
        let mut v = json!({"input": self.input, "output": self.output, "cache_read": self.cache_read, "cache_write": self.cache_write,
                           "total": self.total(), "cost": self.cost});
        if self.unreported {
            v["unreported"] = json!(true);
        }
        v
    }
}

/// A turn's cost from a session's running total and the previous total seen for it (None: none seen). A total lower
/// than before means a new session under the same id, so it counts in full.
pub fn cost_delta(previous: Option<f64>, total: f64) -> f64 {
    match previous {
        Some(p) if total >= p => total - p,
        _ => total,
    }
}

/// The last running total logged for a session (after an app restart the memory is empty).
fn logged_session_cost(session: &str) -> Option<f64> {
    fs::read_to_string(file())
        .unwrap_or_default()
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["session"].as_str() == Some(session))
        .and_then(|v| v["session_cost"].as_f64())
}

/// Remember a session's new running total and return this turn's part of it.
fn session_cost_step(session: &str, total: f64) -> f64 {
    let mut map = SESSION_COST.lock().unwrap();
    let map = map.get_or_insert_with(HashMap::new);
    let previous = match map.get(session) {
        Some(p) => Some(*p),
        None => {
            let _guard = LOCK.lock().unwrap();
            logged_session_cost(session)
        }
    };
    map.insert(session.to_string(), total);
    cost_delta(previous, total)
}

fn file() -> std::path::PathBuf {
    paths::work("usage.jsonl")
}

/// One line of the log: the turn's counts, when, which AI and chat, the game the chat belongs to (Review adds up a
/// game's cost from it), and the Claude Code session with its running total when there is one.
#[cfg_attr(not(test), allow(dead_code))]
fn line(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>, t: f64) -> Value {
    line_tagged(ai, account, chat, project, turn, session, None, t)
}

/// The same, with what the turn was for when it was not a chat's own (`"reviewer"`: the learning reviewer).
#[allow(clippy::too_many_arguments)]
fn line_tagged(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>, tag: Option<&str>, t: f64) -> Value {
    let mut line = turn.json();
    if let Some(tag) = tag.filter(|t| !t.is_empty()) {
        line["tag"] = json!(tag);
    }
    line["t"] = json!(t);
    line["ai"] = json!(ai);
    // which of the AI's accounts paid, when it was not the user's own (`accounts`)
    // (its place in Setup's list at the time, and its folder's name: the place of an account changes when one before
    // it is removed, the name never does, so a sum per account goes by the name)
    if let (place, Some(name)) = account {
        line["account"] = json!(place);
        line["account_name"] = json!(name);
    }
    line["chat"] = json!(chat);
    if let Some(p) = project.filter(|p| !p.is_empty()) {
        line["project"] = json!(p);
    }
    if let (Some(s), Some(total)) = (session, turn.session_cost) {
        line["session"] = json!(s);
        line["session_cost"] = json!(total);
    }
    line
}

/// Add a turn to the log.
/// With the Claude Code session it belongs to, when there is one.
pub fn record(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>) {
    record_tagged(ai, account, chat, project, turn, session, None)
}

/// Add a turn to the log with a tag saying what it was for (`Some("reviewer")`: the learning reviewer's turn, summed
/// apart on the Usage page's Learning tile and left out of the chat's own total).
pub fn record_tagged(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>, tag: Option<&str>) {
    if turn.is_empty() {
        return;
    }
    let _guard = LOCK.lock().unwrap();
    let path = file();
    let pre_sig = fs::metadata(&path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
    let line = line_tagged(ai, account, chat, project, turn, session, tag, paths::now_secs());
    let wrote = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()
        .is_some_and(|mut f| writeln!(f, "{line}").is_ok() && f.metadata().ok().is_some_and(|m| {
            let mut cache = CHAT_TOTALS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = cache.as_mut() {
                if c.path == path && pre_sig == Some(c.sig) {
                    if !chat.is_empty() && !is_reviewer(&line) {
                        c.per_chat.entry(chat.to_string()).or_default().add_value(&line);
                    }
                    c.sig = (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len());
                    return true;
                }
            }
            false
        }));
    if !wrote {
        *CHAT_TOTALS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Every turn since `since` (seconds), oldest first.
pub fn since(since: f64) -> Vec<Value> {
    let _guard = LOCK.lock().unwrap();
    let Ok(f) = fs::File::open(file()) else { return Vec::new() };
    BufReader::new(f)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str::<Value>(&l).ok())
        .filter(|v| v["t"].as_f64().unwrap_or(0.0) >= since)
        .collect()
}

/// One chat's turns added up, for the hover on its context meter (`/api/chat-usage`): `{turns, input, output,
/// cache_read, cache_write, total, cost, costed, unreported}`. `cost` is the sum of the turns that reported one (only
/// Claude Code does), with `costed` saying how many did; `unreported` counts turns that ran and reported nothing. The
/// log keeps two months, so an older chat counts from then.
pub fn chat_total(chat: &str) -> Value {
    if chat.is_empty() {
        return Totals::default().json();
    }
    let _guard = LOCK.lock().unwrap();
    let path = file();
    #[cfg(not(test))]
    let sig = fs::metadata(&path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
    #[cfg(test)]
    let sig: Option<(SystemTime, u64)> = None;

    if let Some(s) = sig {
        let mut cache = CHAT_TOTALS.lock().unwrap_or_else(|e| e.into_inner());
        let hit = cache.as_ref().is_some_and(|c| c.path == path && c.sig == s);
        if hit {
            return cache.as_ref().unwrap().per_chat.get(chat).cloned().unwrap_or_default().json();
        }
        let mut per_chat: HashMap<String, Totals> = HashMap::new();
        if let Ok(f) = fs::File::open(&path) {
            for l in BufReader::new(f).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&l) {
                    if let Some(c) = v["chat"].as_str().filter(|c| !c.is_empty() && !is_reviewer(&v)) {
                        per_chat.entry(c.to_string()).or_default().add_value(&v);
                    }
                }
            }
        }
        let out = per_chat.get(chat).cloned().unwrap_or_default().json();
        *cache = Some(CachedChatTotals { path, sig: s, per_chat });
        return out;
    }

    let Ok(f) = fs::File::open(&path) else { return Totals::default().json() };
    total_of(BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok()), chat)
}

#[cfg_attr(not(test), allow(dead_code))]
fn total_of(lines: impl Iterator<Item = Value>, chat: &str) -> Value {
    let mut totals = Totals::default();
    for v in lines.filter(|v| !chat.is_empty() && v["chat"].as_str() == Some(chat) && !is_reviewer(v)) {
        totals.add_value(&v);
    }
    totals.json()
}

/// A line the learning reviewer's turn wrote (not a turn of the chat it read).
fn is_reviewer(v: &Value) -> bool {
    v["tag"] == "reviewer"
}

/// The learning reviewer's turns among `lines`, added up: `{reviews, input, output, cache_read, cache_write, total,
/// new_tokens, cost, by_ai: {ai: {reviews, total, new_tokens}}}` (new_tokens leaves out what was read from the cache).
pub fn reviewer_stats(lines: &[Value]) -> Value {
    let mut all = Totals::default();
    let mut by_ai: std::collections::BTreeMap<String, Totals> = Default::default();
    for v in lines.iter().filter(|v| is_reviewer(v)) {
        all.add_value(v);
        by_ai.entry(v["ai"].as_str().unwrap_or("").to_string()).or_default().add_value(v);
    }
    let new = |t: &Totals| t.input + t.output + t.cache_write;
    let by: serde_json::Map<String, Value> = by_ai
        .iter()
        .map(|(ai, t)| (ai.clone(), json!({"reviews": t.turns, "total": t.json()["total"], "new_tokens": new(t)})))
        .collect();
    let mut out = all.json();
    out["reviews"] = json!(all.turns);
    out["new_tokens"] = json!(new(&all));
    out["by_ai"] = Value::Object(by);
    out
}

/// What Fridae learned since `since` (seconds), from the change history at `know`: the reviewer's or an AI's
/// creates, edits and patches that were not undone, counted by kind, with each one as `{at, kind, action, by, path}`
/// (the page counts them again for the period it shows); and the reviewer's turns among `lines` since then.
pub fn learning_summary_in(lines: &[Value], know: &std::path::Path, since: f64) -> Value {
    let text = fs::read_to_string(know.join(".fridae-learning").join("ledger.jsonl")).unwrap_or_default();
    let entries: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
    let undone: std::collections::HashSet<&str> = entries.iter().filter_map(|v| v["undoes"].as_str()).collect();
    let (mut notes, mut rules, mut skills, mut profile) = (0u64, 0u64, 0u64, 0u64);
    let mut events = Vec::new();
    for v in &entries {
        let by = v["by"].as_str().unwrap_or("");
        let fridaes = by == "reviewer" || by == "ai" || by.starts_with("ai:");
        let learned = matches!(v["action"].as_str(), Some("create" | "edit" | "patch"));
        if !fridaes || !learned || v["at"].as_f64().unwrap_or(0.0) < since || v["id"].as_str().is_some_and(|id| undone.contains(id)) {
            continue;
        }
        match v["kind"].as_str() {
            Some("note") => notes += 1,
            Some("rule") => rules += 1,
            Some("skill") => skills += 1,
            Some("profile") => profile += 1,
            _ => continue,
        }
        events.push(json!({"at": v["at"], "kind": v["kind"], "action": v["action"], "by": if by == "reviewer" { "reviewer" } else { "ai" }, "path": v["path"]}));
    }
    let recent: Vec<Value> = lines.iter().filter(|v| v["t"].as_f64().unwrap_or(0.0) >= since).cloned().collect();
    let mut out = reviewer_stats(&recent);
    out["learned"] = json!({"notes": notes, "rules": rules, "skills": skills, "profile": profile,
                            "total": notes + rules + skills + profile, "events": events});
    out
}

/// The Usage page's Learning tile, since `since`: `learning_summary_in` over the log and `<home>/Knowledge`.
pub fn learning_summary(since: f64) -> Value {
    learning_summary_in(&self::since(since), &crate::categories::knowledge(&paths::PATHS.home), since)
}

/// Drop lines older than two months. Called once at start.
pub fn tidy() {
    let _guard = LOCK.lock().unwrap();
    let path = file();
    let Ok(text) = fs::read_to_string(&path) else { return };
    let cutoff = paths::now_secs() - KEEP_SECS;
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| serde_json::from_str::<Value>(l).ok().and_then(|v| v["t"].as_f64()).is_some_and(|t| t >= cutoff))
        .collect();
    if kept.len() < text.lines().count() {
        // whole or not at all: a write cut short never loses the months kept
        let _ = crate::promo::write_atomic(&path, (kept.join("\n") + if kept.is_empty() { "" } else { "\n" }).as_bytes());
        *CHAT_TOTALS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_totals_become_per_turn_costs() {
        // a session's results report 0.50, 1.20, 1.25 in total: the turns cost 0.50, 0.70, 0.05
        let totals = [0.50, 1.20, 1.25];
        let mut prev = None;
        let turns: Vec<f64> = totals.iter().map(|&t| { let c = cost_delta(prev, t); prev = Some(t); c }).collect();
        let sum: f64 = turns.iter().sum();
        assert!((sum - 1.25).abs() < 1e-9, "the turns add up to the session's total, not {sum}");
        assert!((turns[1] - 0.70).abs() < 1e-9);
        // a lower total is a new session: counted in full
        assert!((cost_delta(Some(1.25), 0.10) - 0.10).abs() < 1e-9);
    }

    #[test]
    fn a_chats_turns_add_up_and_others_are_left_out() {
        let t = |chat: &str, turn: Turn| line("claude", (1, None), chat, None, &turn, None, 1.0);
        let lines = vec![
            t("c1", Turn { input: 100, output: 20, cache_read: 1000, cost: Some(0.5), ..Default::default() }),
            t("c2", Turn { input: 7, cost: Some(9.0), ..Default::default() }),
            t("c1", Turn { input: 50, output: 5, cache_write: 10, ..Default::default() }),
            t("c1", Turn::not_reported()),
        ];
        let v = total_of(lines.clone().into_iter(), "c1");
        assert_eq!((v["turns"].as_u64(), v["input"].as_u64(), v["output"].as_u64(), v["total"].as_u64()), (Some(3), Some(150), Some(25), Some(1185)));
        assert_eq!((v["costed"].as_u64(), v["unreported"].as_u64()), (Some(1), Some(1)), "only the turn with a cost counts as costed");
        assert!((v["cost"].as_f64().unwrap() - 0.5).abs() < 1e-9, "another chat's cost is not added");
        assert_eq!(total_of(lines.into_iter(), "")["turns"], 0, "no chat, no turns");
    }

    #[test]
    fn sessions_are_kept_apart() {
        let a = format!("test-a-{}", std::process::id());
        let b = format!("test-b-{}", std::process::id());
        assert!((session_cost_step(&a, 0.4) - 0.4).abs() < 1e-9);
        assert!((session_cost_step(&b, 1.0) - 1.0).abs() < 1e-9);
        assert!((session_cost_step(&a, 0.9) - 0.5).abs() < 1e-9);
        assert!((session_cost_step(&b, 1.5) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_line_names_the_game_of_the_chat() {
        let turn = Turn { input: 10, output: 5, cost: Some(0.25), ..Default::default() };
        let l = line("claude", (1, None), "c1-1", Some("/games/Odd One In é"), &turn, None, 100.0);
        assert!(l.get("account").is_none(), "the user's own account is not noted");
        let added = line("claude", (3, Some("claude-2-abcdef")), "c1-1", None, &turn, None, 100.0);
        assert_eq!((added["account"].clone(), added["account_name"].clone()), (json!(3), json!("claude-2-abcdef")), "a turn an added account paid for says which: its place then, and its name for good");
        assert_eq!(l["project"], "/games/Odd One In é");
        assert_eq!((l["chat"].as_str(), l["ai"].as_str(), l["t"].as_f64()), (Some("c1-1"), Some("claude"), Some(100.0)));
        assert_eq!(l["cost"], 0.25);
        assert!(l.get("session").is_none(), "no session without a running total");
        // a chat with no game: no project key at all, so older and newer lines read the same way
        assert!(line("gemini", (1, None), "c2", None, &turn, None, 1.0).get("project").is_none());
        assert!(line("gemini", (1, None), "c2", Some(""), &turn, None, 1.0).get("project").is_none());
    }

    #[test]
    fn cursor_turns_are_logged_under_cursor() {
        // a real `result.usage` from cursor-agent 2026.11.22
        let u = json!({"inputTokens": 13200, "outputTokens": 428, "cacheReadTokens": 51840, "cacheWriteTokens": 0, "reasoningTokens": 199});
        let t = Turn::from_cursor(&u);
        assert_eq!((t.input, t.output, t.cache_read, t.cache_write, t.cost), (13200, 428, 51840, 0, None));
        let l = line("cursor", (1, None), "c3", Some("/games/g"), &t, None, 5.0);
        assert_eq!((l["ai"].as_str(), l["total"].as_u64()), (Some("cursor"), Some(13200 + 428 + 51840)));
        assert!(l.get("session").is_none(), "Cursor reports no cost, so no running total");
        assert!(Turn::from_cursor(&json!({})).is_empty());
    }

    #[test]
    fn a_turn_whose_usage_was_not_reported_is_logged_as_such_and_not_as_zero() {
        // Cursor over ACP: the prompt's answer is `{"stopReason": "end_turn"}` and nothing else (recorded)
        let t = Turn::not_reported();
        assert!(!t.is_empty(), "it is logged: the turn did run");
        let l = line("cursor", (1, None), "c4", None, &t, None, 7.0);
        assert_eq!((l["unreported"].as_bool(), l["total"].as_u64(), l["ai"].as_str()), (Some(true), Some(0), Some("cursor")));
        // a turn with numbers says nothing of the kind, and one with nothing at all is still not logged
        assert!(Turn::from_cursor(&json!({"inputTokens": 5})).json().get("unreported").is_none());
        assert!(Turn::default().is_empty());
    }

    #[test]
    fn claude_result_turns_carry_the_turn_cost() {
        let sid = format!("test-c-{}", std::process::id());
        let e = |total: f64| json!({"type": "result", "session_id": sid, "total_cost_usd": total, "usage": {"input_tokens": 10, "output_tokens": 5}});
        let first = Turn::from_claude_session(&e(2.0));
        let second = Turn::from_claude_session(&e(3.5));
        assert_eq!(first.cost, Some(2.0));
        assert_eq!(second.cost, Some(1.5));
        assert_eq!(second.session_cost, Some(3.5));
        assert_eq!((second.input, second.output), (10, 5), "token counts are the turn's own");
    }

    #[test]
    fn reviewer_tokens_are_summed_separately() {
        let regular = Turn { input: 1000, output: 150, cache_read: 2000, cost: Some(0.50), ..Default::default() };
        let rev1 = Turn { input: 3000, output: 400, cache_read: 500, cost: Some(0.08), ..Default::default() };
        let rev2 = Turn { input: 2000, output: 300, cache_write: 100, ..Default::default() };

        let mut l_reg = line("claude", (1, None), "c1", None, &regular, None, 100.0);
        let l_r1 = line_tagged("claude", (1, None), "c1", None, &rev1, None, Some("reviewer"), 110.0);
        let l_r2 = line_tagged("gemini", (1, None), "c2", None, &rev2, None, Some("reviewer"), 120.0);
        assert!(l_reg.get("tag").is_none());
        assert_eq!(l_r1["tag"], "reviewer");
        assert_eq!(l_r2["tag"], "reviewer");

        // chat_total leaves reviewer turns out (they are not chat turns)
        let lines = vec![l_reg.clone(), l_r1.clone(), l_r2.clone()];
        let chat = total_of(lines.clone().into_iter(), "c1");
        assert_eq!(chat["turns"], 1);
        assert_eq!(chat["input"], 1000);

        // reviewer_stats sums only tagged reviewer lines
        let rev = reviewer_stats(&lines);
        assert_eq!(rev["reviews"], 2);
        assert_eq!(rev["input"], 5000);
        assert_eq!(rev["output"], 700);
        assert_eq!(rev["cache_read"], 500);
        assert_eq!(rev["cache_write"], 100);
        assert_eq!(rev["total"], 6300);
        assert_eq!(rev["new_tokens"], 5800);
        assert!((rev["cost"].as_f64().unwrap() - 0.08).abs() < 1e-9);
        assert_eq!(rev["by_ai"]["claude"]["reviews"], 1);
        assert_eq!(rev["by_ai"]["gemini"]["reviews"], 1);

        // record_tagged delegates properly (record passes None)
        l_reg["t"] = json!(100.0);
        let tmp = paths::test_dir("usage-learned");
        let know = tmp.join("Knowledge");
        let learn = know.join(".fridae-learning");
        fs::create_dir_all(&learn).unwrap();
        let ledger = [
            json!({"id": "1-a", "at": 50.0, "by": "reviewer", "kind": "note", "action": "create", "path": "a.md"}),
            json!({"id": "2-b", "at": 110.0, "by": "reviewer", "kind": "note", "action": "create", "path": "b.md"}),
            json!({"id": "3-c", "at": 120.0, "by": "ai:c1", "kind": "rule", "action": "create", "path": "r.md"}),
            json!({"id": "4-d", "at": 130.0, "by": "reviewer", "kind": "skill", "action": "patch", "path": "s/SKILL.md"}),
            json!({"id": "5-e", "at": 135.0, "by": "reviewer", "kind": "profile", "action": "edit", "path": "About you.md"}),
            json!({"id": "6-f", "at": 140.0, "by": "user", "kind": "profile", "action": "edit", "path": "About you.md"}),
            json!({"id": "7-g", "at": 145.0, "by": "reviewer", "kind": "note", "action": "create", "path": "undone.md"}),
            json!({"id": "8-h", "at": 150.0, "by": "user", "kind": "note", "action": "undo", "path": "undone.md", "undoes": "7-g"}),
        ];
        fs::write(learn.join("ledger.jsonl"), ledger.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n") + "\n").unwrap();
        let summary = learning_summary_in(&lines, &know, 100.0);
        assert_eq!(summary["reviews"], 2);
        assert_eq!(summary["total"], 6300);
        assert_eq!(summary["learned"]["notes"], 1);
        assert_eq!(summary["learned"]["rules"], 1);
        assert_eq!(summary["learned"]["skills"], 1);
        assert_eq!(summary["learned"]["profile"], 1);
        assert_eq!(summary["learned"]["total"], 4);
        assert_eq!(summary["learned"]["events"].as_array().unwrap().len(), 4);
        let _ = fs::remove_dir_all(&tmp);
    }
}
