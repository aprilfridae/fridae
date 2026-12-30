//! Per-turn token and cost usage logged to `work/usage.jsonl` (Claude, Gemini, ChatGPT, Cursor).

use std::io::{BufRead, BufReader};

use crate::prelude::*;

static LOCK: Mutex<()> = Mutex::new(());
static SESSION_COST: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);
static CHAT_TOTALS: LazyLock<Mutex<Option<CachedChatTotals>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Default, Clone, Copy)]
struct Totals { turns: u64, input: u64, output: u64, cache_read: u64, cache_write: u64, cost: f64, costed: u64, unreported: u64 }

impl Totals {
    fn add_value(&mut self, v: &Value) {
        self.turns += 1;
        self.input += u64_at(v, "input");
        self.output += u64_at(v, "output");
        self.cache_read += u64_at(v, "cache_read");
        self.cache_write += u64_at(v, "cache_write");
        if let Some(c) = v["cost"].as_f64() { self.cost += c; self.costed += 1; }
        if v["unreported"] == true { self.unreported += 1; }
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

fn u64_at(v: &Value, k: &str) -> u64 { v.uint(k) }

struct CachedChatTotals { path: PathBuf, sig: (SystemTime, u64), per_chat: HashMap<String, Totals> }
const KEEP_SECS: f64 = 62.0 * 24.0 * 3600.0;

/// One turn's usage, as each AI reports it.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Turn {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost: Option<f64>,
    pub session_cost: Option<f64>,
    pub model: Option<String>,
}

fn claude_result_model(e: &Value) -> Option<String> {
    let map = e["modelUsage"].as_object()?;
    map.iter()
        .filter(|(k, _)| !crate::pricing::is_placeholder_model(k))
        .max_by_key(|(_, v)| {
            u64_at(v, "inputTokens")
                + u64_at(v, "outputTokens")
                + u64_at(v, "cacheReadInputTokens")
                + u64_at(v, "cacheCreationInputTokens")
        })
        .map(|(k, _)| k.clone())
}

impl Turn {
    pub fn total(&self) -> u64 { self.input + self.output + self.cache_read + self.cache_write }
    /// Nothing to log: no counts and no cost.
    pub fn is_empty(&self) -> bool { self.total() == 0 && self.cost.unwrap_or(0.0) == 0.0 }

    /// Attaches a real (non-placeholder) model id if this turn does not already carry one.
    pub fn with_model(mut self, model: Option<String>) -> Self {
        if self.model.is_none()
            && let Some(m) = model.filter(|m| !crate::pricing::is_placeholder_model(m))
        {
            self.model = Some(m);
        }
        self
    }

    /// From Claude Code's `result` event.
    pub fn from_claude(e: &Value) -> Turn {
        let u = &e["usage"];
        Turn {
            input: u64_at(u, "input_tokens"), output: u64_at(u, "output_tokens"),
            cache_read: u64_at(u, "cache_read_input_tokens"), cache_write: u64_at(u, "cache_creation_input_tokens"),
            cost: e["total_cost_usd"].as_f64(), session_cost: e["total_cost_usd"].as_f64(),
            model: claude_result_model(e),
        }
    }

    /// From Claude Code's `result` event, with per-turn cost derived from the session running total.
    pub fn from_claude_session(e: &Value) -> Turn {
        let mut t = Turn::from_claude(e);
        if let (Some(total), Some(session)) = (t.session_cost, e.str("session_id")) {
            t.cost = Some(session_cost_step(session, total));
        }
        t
    }

    /// From Antigravity's `result.usage`.
    pub fn from_antigravity(u: &Value) -> Turn {
        Turn { input: u64_at(u, "input_tokens"), output: u64_at(u, "output_tokens") + u64_at(u, "thinking_tokens"), cache_read: u64_at(u, "cache_read_tokens"), ..Default::default() }
    }

    /// From agy ACP prompt `usage`.
    pub fn from_agy_acp(u: &Value) -> Turn {
        Turn { input: u64_at(u, "inputTokens"), output: u64_at(u, "outputTokens") + u64_at(u, "thoughtTokens"), cache_read: u64_at(u, "cachedReadTokens"), cache_write: u64_at(u, "cachedWriteTokens"), ..Default::default() }
    }

    /// From Codex's `turn.completed.usage` (its input count includes cached tokens).
    pub fn from_codex(u: &Value) -> Turn {
        let cached = u64_at(u, "cached_input_tokens");
        Turn { input: u64_at(u, "input_tokens").saturating_sub(cached), output: u64_at(u, "output_tokens") + u64_at(u, "reasoning_output_tokens"), cache_read: cached, ..Default::default() }
    }

    /// From Cursor's `result.usage` (`inputTokens` excludes cached; `reasoningTokens` is already in `outputTokens`).
    pub fn from_cursor(u: &Value) -> Turn {
        Turn { input: u64_at(u, "inputTokens"), output: u64_at(u, "outputTokens"), cache_read: u64_at(u, "cacheReadTokens"), cache_write: u64_at(u, "cacheWriteTokens"), ..Default::default() }
    }

    pub fn json(&self) -> Value {
        let mut out = json!({"input": self.input, "output": self.output, "cache_read": self.cache_read, "cache_write": self.cache_write, "total": self.total(), "cost": self.cost});
        if let Some(m) = self.model.as_deref().filter(|m| !crate::pricing::is_placeholder_model(m)) {
            out["model"] = json!(m);
        }
        out
    }

    /// JSON for a turn with its effective USD cost resolved via `CostMode::Auto`.
    pub fn resolved_json(&self, ai: &str) -> Value {
        let mut out = self.json();
        let (cost, estimated) = crate::pricing::resolve_turn(ai, self, crate::pricing::CostMode::Auto);
        out["cost"] = json!(cost);
        if estimated {
            out["cost_estimated"] = json!(true);
        }
        out
    }
}

/// Turn cost from session running total and previous total (lower total starts a new session).
pub fn cost_delta(previous: Option<f64>, total: f64) -> f64 {
    match previous { Some(p) if total >= p => total - p, _ => total }
}

fn logged_session_cost(session: &str) -> Option<f64> {
    fs::read_to_string(file()).unwrap_or_default().lines().rev()
        .filter_map(|l| parse_json(l))
        .find(|v| v.str("session") == Some(session))
        .and_then(|v| v["session_cost"].as_f64())
}

fn session_cost_step(session: &str, total: f64) -> f64 {
    let mut map = SESSION_COST.lock().unwrap();
    let map = map.get_or_insert_with(HashMap::new);
    let previous = map.get(session).copied().or_else(|| { let _guard = LOCK.lock().unwrap(); logged_session_cost(session) });
    map.insert(session.to_string(), total);
    cost_delta(previous, total)
}

fn file() -> PathBuf { paths::work("usage.jsonl") }

#[allow(clippy::too_many_arguments)]
fn line_tagged(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>, tag: Option<&str>, t: f64) -> Value {
    let mut line = turn.json();
    let (cost, estimated) = crate::pricing::resolve_turn(ai, turn, crate::pricing::CostMode::Auto);
    line["cost"] = json!(cost);
    if estimated { line["cost_estimated"] = json!(true); }
    if let Some(tag) = tag.nonempty() { line["tag"] = json!(tag); }
    line["t"] = json!(t);
    line["ai"] = json!(ai);
    if let (place, Some(name)) = account { (line["account"], line["account_name"]) = (json!(place), json!(name)); }
    line["chat"] = json!(chat);
    if let Some(p) = project.nonempty() { line["project"] = json!(p); }
    if let (Some(s), Some(total)) = (session, turn.session_cost) { (line["session"], line["session_cost"]) = (json!(s), json!(total)); }
    line
}

/// Fills in an offline cost estimate when a logged turn carries a known `model` but has no stored
/// `cost`. Old turns without a `model` id and turns that already have a `cost` stay as they are.
fn enrich_cost(mut v: Value) -> Value {
    if v["cost"].as_f64().is_none()
        && let Some(model) = v.str("model")
        && let Some(est) = crate::pricing::estimate_tokens(
            model,
            u64_at(&v, "input"),
            u64_at(&v, "output"),
            u64_at(&v, "cache_read"),
            u64_at(&v, "cache_write"),
        )
    {
        v["cost"] = json!(est);
        v["cost_estimated"] = json!(true);
    }
    v
}

/// Record one turn to the usage log.
pub fn record(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>) {
    record_tagged(ai, account, chat, project, turn, session, None)
}

fn meta_sig(m: &fs::Metadata) -> (SystemTime, u64) { (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()) }
fn file_sig(path: &Path) -> Option<(SystemTime, u64)> { fs::metadata(path).ok().map(|m| meta_sig(&m)) }

/// Record a turn with an optional tag (e.g. `Some("reviewer")` for the learning reviewer).
pub fn record_tagged(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>, tag: Option<&str>) {
    if turn.is_empty() { return; }
    let _guard = LOCK.lock().unwrap();
    let path = file();
    let pre_sig = file_sig(&path);
    let line = line_tagged(ai, account, chat, project, turn, session, tag, paths::now_secs());
    let wrote = fs::OpenOptions::new().create(true).append(true).open(&path).ok().is_some_and(|mut f| {
        writeln!(f, "{line}").is_ok() && f.metadata().ok().is_some_and(|m| {
            let mut cache = lock(&CHAT_TOTALS);
            if let Some(c) = cache.as_mut() && c.path == path && pre_sig == Some(c.sig) {
                if !chat.is_empty() && !is_reviewer(&line) { c.per_chat.entry(chat.to_string()).or_default().add_value(&line); }
                c.sig = meta_sig(&m);
                return true;
            }
            false
        })
    });
    if !wrote { *lock(&CHAT_TOTALS) = None; }
    drop(_guard);
    if tag.is_none() || tag == Some("critic") { crate::manager::cost::record(chat, &line); }
}

/// Every turn since `since` (seconds), oldest first.
pub fn since(since: f64) -> Vec<Value> {
    let _guard = LOCK.lock().unwrap();
    let Ok(f) = fs::File::open(file()) else { return Vec::new() };
    BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| parse_json(&l)).filter(|v| v.float("t") >= since).map(enrich_cost).collect()
}

/// Summed usage for one chat (`/api/chat-usage`), cached by log file `(mtime, len)`.
pub fn chat_total(chat: &str) -> Value {
    if chat.is_empty() { return Totals::default().json(); }
    let _guard = LOCK.lock().unwrap();
    let path = file();
    #[cfg(not(test))]
    let sig = file_sig(&path);
    #[cfg(test)]
    let sig: Option<(SystemTime, u64)> = None;
    if let Some(s) = sig {
        let mut cache = lock(&CHAT_TOTALS);
        if let Some(c) = cache.as_ref().filter(|c| c.path == path && c.sig == s) {
            return c.per_chat.get(chat).cloned().unwrap_or_default().json();
        }
        let mut per_chat: HashMap<String, Totals> = HashMap::new();
        if let Ok(f) = fs::File::open(&path) {
            for v in BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| parse_json(&l)).map(enrich_cost) {
                if let Some(c) = v.str("chat").filter(|c| !c.is_empty() && !is_reviewer(&v)) {
                    per_chat.entry(c.to_string()).or_default().add_value(&v);
                }
            }
        }
        let out = per_chat.get(chat).cloned().unwrap_or_default().json();
        *cache = Some(CachedChatTotals { path, sig: s, per_chat });
        return out;
    }
    let Ok(f) = fs::File::open(&path) else { return Totals::default().json() };
    total_of(BufReader::new(f).lines().map_while(Result::ok).filter_map(|l| parse_json(&l)), chat)
}

#[cfg_attr(not(test), allow(dead_code))]
fn total_of(lines: impl Iterator<Item = Value>, chat: &str) -> Value {
    let mut totals = Totals::default();
    for v in lines.filter(|v| !chat.is_empty() && v.str("chat") == Some(chat) && !is_reviewer(v)).map(enrich_cost) { totals.add_value(&v); }
    totals.json()
}

fn is_reviewer(v: &Value) -> bool { v["tag"] == "reviewer" }

/// Summed learning-reviewer turns in `lines` (overall and `by_ai`).
pub fn reviewer_stats(lines: &[Value]) -> Value {
    let mut all = Totals::default();
    let mut by_ai: BTreeMap<String, Totals> = Default::default();
    for v in lines.iter().filter(|v| is_reviewer(v)) {
        all.add_value(v);
        by_ai.entry(v.text("ai").to_string()).or_default().add_value(v);
    }
    let new = |t: &Totals| t.input + t.output + t.cache_write;
    let by: Object = by_ai.iter().map(|(ai, t)| (ai.clone(), json!({"reviews": t.turns, "total": t.json()["total"], "new_tokens": new(t)}))).collect();
    let mut out = all.json();
    (out["reviews"], out["new_tokens"], out["by_ai"]) = (json!(all.turns), json!(new(&all)), Value::Object(by));
    out
}

/// Summary of what Fridae learned from `know/.fridae-learning/ledger.jsonl` and reviewer turns since `since`.
pub fn learning_summary_in(lines: &[Value], know: &Path, since: f64) -> Value {
    let text = fs::read_to_string(know.join(".fridae-learning").join("ledger.jsonl")).unwrap_or_default();
    let entries: Vec<Value> = text.lines().filter_map(|l| parse_json(l)).collect();
    let undone: HashSet<&str> = entries.iter().filter_map(|v| v.str("undoes")).collect();
    let (mut notes, mut rules, mut skills, mut profile) = (0u64, 0u64, 0u64, 0u64);
    let mut events = Vec::new();
    for v in &entries {
        let by = v.text("by");
        let fridaes = by == "reviewer" || by == "ai" || by.starts_with("ai:");
        let learned = matches!(v.str("action"), Some("create" | "edit" | "patch"));
        if !fridaes || !learned || v.float("at") < since || v.str("id").is_some_and(|id| undone.contains(id)) { continue; }
        match v.str("kind") {
            Some("note") => notes += 1, Some("rule") => rules += 1, Some("skill") => skills += 1, Some("profile") => profile += 1, _ => continue,
        }
        events.push(json!({"at": v["at"], "kind": v["kind"], "action": v["action"], "by": if by == "reviewer" { "reviewer" } else { "ai" }, "path": v["path"]}));
    }
    let recent: Vec<Value> = lines.iter().filter(|v| v.float("t") >= since).cloned().collect();
    let mut out = reviewer_stats(&recent);
    out["learned"] = json!({"notes": notes, "rules": rules, "skills": skills, "profile": profile, "total": notes + rules + skills + profile, "events": events});
    out
}

/// Learning tile summary over the usage log and `<home>/Knowledge` since `since`.
pub fn learning_summary(since: f64) -> Value {
    learning_summary_in(&self::since(since), &crate::categories::knowledge(&paths::PATHS.home), since)
}

/// Drop usage lines older than two months (called once at startup).
pub fn tidy() {
    let _guard = LOCK.lock().unwrap();
    let path = file();
    let Ok(text) = fs::read_to_string(&path) else { return };
    let cutoff = paths::now_secs() - KEEP_SECS;
    let kept: Vec<&str> = text.lines().filter(|l| parse_json(l).and_then(|v| v["t"].as_f64()).is_some_and(|t| t >= cutoff)).collect();
    if kept.len() < text.lines().count() {
        let _ = crate::promo::write_atomic(&path, (kept.join("\n") + if kept.is_empty() { "" } else { "\n" }).as_bytes());
        *lock(&CHAT_TOTALS) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ai: &str, account: (u8, Option<&str>), chat: &str, project: Option<&str>, turn: &Turn, session: Option<&str>, t: f64) -> Value {
        line_tagged(ai, account, chat, project, turn, session, None, t)
    }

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
            // (as a turn whose usage Cursor did not report was once logged)
            json!({"ai": "cursor", "chat": "c1", "unreported": true}),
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
        assert!(Turn::from_cursor(&json!({})).is_empty() && Turn::default().is_empty());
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

    #[test]
    fn stores_model_id_and_estimates_costs_for_every_ai() {
        // Codex / ChatGPT: estimated from gpt-5.3-codex rates ($1.75 in, $14 out, $0.175 cache read per 1M)
        let codex = Turn { input: 100_000, output: 10_000, cache_read: 200_000, model: Some("gpt-5.3-codex".into()), ..Default::default() };
        let l_codex = line("chatgpt", (1, None), "c1", None, &codex, None, 10.0);
        assert_eq!(l_codex["model"], "gpt-5.3-codex");
        assert_eq!(l_codex["cost_estimated"], true);
        assert!((l_codex["cost"].as_f64().unwrap() - (0.175 + 0.14 + 0.035)).abs() < 1e-9);

        // Gemini / Antigravity: estimated from gemini-4-neon-high ($3 in, $15 out, $0.15 cache read per 1M)
        let gemini = Turn { input: 50_000, output: 10_000, cache_read: 100_000, model: Some("gemini-4-neon-high".into()), ..Default::default() };
        let l_gemini = line("gemini", (1, None), "c1", None, &gemini, None, 20.0);
        assert_eq!(l_gemini["model"], "gemini-4-neon-high");
        assert!((l_gemini["cost"].as_f64().unwrap() - (0.15 + 0.15 + 0.015)).abs() < 1e-9);

        // Cursor: estimated when model is known
        let cursor = Turn { input: 100_000, output: 20_000, model: Some("grok-4.7-fast".into()), ..Default::default() };
        let l_cursor = line("cursor", (1, None), "c1", None, &cursor, None, 30.0);
        assert_eq!(l_cursor["model"], "grok-4.7-fast");
        assert!((l_cursor["cost"].as_f64().unwrap() - (0.40 + 0.24)).abs() < 1e-9);

        // OpenCode: estimated when provider reports no cost (e.g. OpenCode Go)
        let oc = Turn { input: 200_000, output: 50_000, model: Some("opencode-go/deepseek-v4.1-flash".into()), ..Default::default() };
        let l_oc = line("opencode", (1, None), "c1", None, &oc, None, 40.0);
        assert_eq!(l_oc["model"], "opencode-go/deepseek-v4.1-flash");
        assert!((l_oc["cost"].as_f64().unwrap() - (0.06 + 0.06)).abs() < 1e-9);

        // Claude: keeps Claude's own reported cost even when model is also present
        let claude = Turn { input: 100_000, output: 10_000, cost: Some(0.42), model: Some("claude-opus-4-6".into()), ..Default::default() };
        let l_claude = line("claude", (1, None), "c1", None, &claude, None, 50.0);
        assert_eq!(l_claude["model"], "claude-opus-4-6");
        assert_eq!(l_claude["cost"], 0.42);
        assert!(l_claude.get("cost_estimated").is_none());

        // Unknown model: stores model id, leaves cost null rather than guessing
        let unknown = Turn { input: 50_000, output: 10_000, model: Some("vendor/custom-unlisted-model".into()), ..Default::default() };
        let l_unknown = line("cursor", (1, None), "c1", None, &unknown, None, 60.0);
        assert_eq!(l_unknown["model"], "vendor/custom-unlisted-model");
        assert!(l_unknown["cost"].is_null());
        assert!(l_unknown.get("cost_estimated").is_none());

        // Old turns without a model id stay as they are; turns with a known model and null cost get enriched on read
        let old_without_model = json!({"t": 1.0, "ai": "chatgpt", "chat": "c1", "input": 100_000, "output": 10_000, "cache_read": 0, "cache_write": 0, "total": 110_000, "cost": null});
        let enriched_old = enrich_cost(old_without_model.clone());
        assert!(enriched_old["cost"].is_null(), "old turns without model id stay unestimated");

        let future_priced = json!({"t": 2.0, "ai": "chatgpt", "chat": "c1", "model": "gpt-5.4", "input": 100_000, "output": 10_000, "cache_read": 0, "cache_write": 0, "total": 110_000, "cost": null});
        let enriched_new = enrich_cost(future_priced);
        assert!((enriched_new["cost"].as_f64().unwrap() - (0.25 + 0.15)).abs() < 1e-9);
        assert_eq!(enriched_new["cost_estimated"], true);
    }

    #[test]
    fn claude_result_extracts_model_from_model_usage() {
        let e = json!({
            "type": "result",
            "total_cost_usd": 0.15,
            "usage": {"input_tokens": 1000, "output_tokens": 200},
            "modelUsage": {
                "claude-haiku-4-5-20251001": {"inputTokens": 50, "outputTokens": 10},
                "claude-opus-5-6": {"inputTokens": 950, "outputTokens": 190}
            }
        });
        let t = Turn::from_claude(&e);
        assert_eq!(t.model.as_deref(), Some("claude-opus-5-6"));
        assert_eq!(t.cost, Some(0.15));
    }
}
