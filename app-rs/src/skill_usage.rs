//! Skill usage tracking, outcome telemetry, and idle cleanup (`Knowledge/.fridae-learning/skills.json`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{MAIN_SEPARATOR_STR, Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::paths;

const STALE_AFTER: f64 = 14.0 * 86400.0;
const ARCHIVE_AFTER: f64 = 30.0 * 86400.0;
const IDLE_FOR: f64 = 2.0 * 3600.0;
const EVERY: f64 = 7.0 * 86400.0;
#[cfg_attr(test, allow(dead_code))]
const LOOK: Duration = Duration::from_secs(600);
#[cfg_attr(test, allow(dead_code))]
const SAMPLE: Duration = Duration::from_secs(30);
#[cfg_attr(test, allow(dead_code))]
const DEBOUNCE: Duration = Duration::from_secs(5);
const FILE: &str = "skills.json";
const LEARN_DIR: &str = ".fridae-learning";
#[cfg(test)]
const ARCHIVE: &str = ".archive";

crate::str_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SkillState {
        Stale => "stale",
        Archived => "archived",
        #[default]
        #[serde(other)]
        Active => "active",
    }
}

fn deser_outcome<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = Option::<String>::deserialize(d)?.unwrap_or_default();
    Ok(if matches!(s.as_str(), "ok" | "fail") { s } else { String::new() })
}

fn f64_is_zero(v: &f64) -> bool { *v == 0.0 }
fn u64_is_zero(v: &u64) -> bool { *v == 0 }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub made_by: String,
    pub made_at: f64,
    pub uses: u64,
    pub last_used: f64,
    pub state: SkillState,
    pub pinned: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub archived_to: String,
    #[serde(skip_serializing_if = "f64_is_zero")]
    pub archived_at: f64,
    #[serde(skip_serializing_if = "u64_is_zero")]
    pub successes: u64,
    #[serde(skip_serializing_if = "u64_is_zero")]
    pub failures: u64,
    #[serde(default, deserialize_with = "deser_outcome", skip_serializing_if = "String::is_empty")]
    pub last_outcome: String,
    #[serde(skip_serializing_if = "f64_is_zero")]
    pub last_failure_at: f64,
}

impl Item {
    fn fridaes(&self) -> bool { matches!(self.made_by.as_str(), "reviewer" | "ai") }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub key: String,
    pub from: SkillState,
    pub to: SkillState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub skills: BTreeMap<String, Item>,
    pub last_cleanup: Option<f64>,
}

#[derive(Serialize)]
struct DiskRecord<'a> {
    format: u32,
    last_cleanup: Option<f64>,
    skills: &'a BTreeMap<String, Item>,
}

impl Record {
    #[cfg(test)]
    fn from_json(v: &Value) -> Record { serde_json::from_value(v.clone()).unwrap_or_default() }

    pub fn use_at(&mut self, key: &str, now: f64) {
        let it = self.skills.entry(key.to_string()).or_default();
        it.uses += 1;
        it.last_used = now;
        if it.state == SkillState::Stale { it.state = SkillState::Active; }
    }

    pub fn outcome_at(&mut self, key: &str, ok: bool, now: f64) {
        let it = self.skills.entry(key.to_string()).or_default();
        if ok {
            it.successes = it.successes.saturating_add(1);
            it.last_outcome = "ok".to_string();
        } else {
            it.failures = it.failures.saturating_add(1);
            it.last_outcome = "fail".to_string();
            it.last_failure_at = now;
        }
    }

    pub fn is_due(&self, now: f64, idle: f64) -> bool {
        self.last_cleanup.is_some_and(|last| idle >= IDLE_FOR && (now - last >= EVERY || last > now))
    }

    #[cfg(test)]
    pub fn tick(&mut self, made: &HashMap<String, (String, f64)>, now: f64, idle: f64) -> Vec<Change> {
        self.tick_with_exempt(made, now, idle, &HashSet::new())
    }

    pub fn tick_with_exempt(&mut self, made: &HashMap<String, (String, f64)>, now: f64, idle: f64, exempt: &HashSet<String>) -> Vec<Change> {
        if self.last_cleanup.is_none() {
            self.last_cleanup = Some(now);
            return Vec::new();
        }
        if !self.is_due(now, idle) { return Vec::new(); }
        self.last_cleanup = Some(now);
        let exempt_lower: HashSet<String> = exempt.iter().map(|s| s.trim().to_ascii_lowercase()).collect();
        let is_exempt = |key: &str| {
            if exempt_lower.is_empty() { return false; }
            let kl = key.to_ascii_lowercase();
            let leaf = kl.rsplit('/').next().unwrap_or(&kl);
            let bare = kl.strip_prefix("app:").unwrap_or(leaf);
            exempt_lower.contains(&kl) || exempt_lower.contains(leaf) || exempt_lower.contains(bare)
        };
        let mut out = Vec::new();
        for (key, (by, at)) in made {
            let it = self.skills.entry(key.clone()).or_default();
            it.made_by = by.clone();
            if it.made_at == 0.0 { it.made_at = *at; }
            if !it.fridaes() || it.pinned || it.state == SkillState::Archived || is_exempt(key) { continue; }
            let unused = now - if it.last_used > 0.0 { it.last_used } else { it.made_at };
            let to = if unused >= ARCHIVE_AFTER { SkillState::Archived } else if unused >= STALE_AFTER { SkillState::Stale } else { it.state };
            if to != it.state {
                out.push(Change { key: key.clone(), from: it.state, to });
                it.state = to;
            }
        }
        out
    }

    #[cfg(test)]
    fn state(&self, key: &str) -> SkillState { self.skills.get(key).map(|i| i.state).unwrap_or_default() }
}

fn made_by_of(by: &str) -> String {
    if by.starts_with("ai:") || by == "ai" { "ai".into() } else { by.to_string() }
}

fn key_path(know: &Path, key: &str) -> PathBuf { know.join(key.replace('/', MAIN_SEPARATOR_STR)) }

fn key_of(know: &Path, path: &Path) -> Option<String> {
    let dir = if path.file_name().is_some_and(|n| n == "SKILL.md") { path.parent()? } else { path };
    let rel: PathBuf = match dir.strip_prefix(know) {
        Ok(r) => r.to_path_buf(),
        Err(_) => {
            let (k, d) = (know.canonicalize().ok()?, dir.parent()?.canonicalize().ok()?.join(dir.file_name()?));
            d.strip_prefix(&k).ok()?.to_path_buf()
        }
    };
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty() && parts.iter().all(|p| !p.is_empty() && p != "..")).then(|| parts.join("/"))
}

fn scan_ledger_creates(know: &Path, skill_only: bool, mut visit: impl FnMut(String, &Value)) {
    let text = std::fs::read_to_string(know.join(LEARN_DIR).join("ledger.jsonl")).unwrap_or_default();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["action"] != "create" || (skill_only && v["kind"] != "skill") { continue; }
        if let Some(path) = v["path"].as_str()
            && let Some(key) = key_of(know, Path::new(path))
        {
            visit(key, &v);
        }
    }
}

fn made_and_chats_from_ledger(know: &Path) -> (HashMap<String, (String, f64)>, HashMap<String, String>) {
    let (mut made, mut chats) = (HashMap::new(), HashMap::new());
    scan_ledger_creates(know, true, |key, v| {
        if let Some(by) = v["by"].as_str() {
            made.entry(key.clone()).or_insert_with(|| (made_by_of(by), v["at"].as_f64().unwrap_or(0.0)));
        }
        if let Some(chat) = v["chat"].as_str() {
            chats.entry(key).or_insert_with(|| chat.to_string());
        }
    });
    (made, chats)
}

pub(crate) fn learned_in(know: &Path) -> (HashMap<String, String>, BTreeMap<String, Item>) {
    let mut made = HashMap::new();
    scan_ledger_creates(know, false, |key, v| {
        if let Some(by) = v["by"].as_str() {
            made.entry(key).or_insert_with(|| made_by_of(by));
        }
    });
    (made, load_in(know).skills)
}

pub(crate) fn learned_key(know: &Path, path: &Path) -> Option<String> { key_of(know, path) }

pub(crate) fn learned_files(know: &Path) -> [PathBuf; 2] {
    [know.join(LEARN_DIR).join("ledger.jsonl"), file_in(know)]
}

fn knowledge() -> PathBuf { crate::categories::knowledge(&paths::PATHS.home) }
fn file_in(know: &Path) -> PathBuf { know.join(LEARN_DIR).join(FILE) }
fn load_in(know: &Path) -> Record { crate::store_util::read_json_or_default(&file_in(know)) }

fn save_in(know: &Path, rec: &Record) -> bool {
    crate::store_util::atomic_write_json_pretty(
        &file_in(know),
        &DiskRecord { format: 1, last_cleanup: rec.last_cleanup, skills: &rec.skills },
        false,
    )
    .is_ok()
}

static WRITING: Mutex<()> = Mutex::new(());

fn change<T>(know: &Path, f: impl FnOnce(&mut Record) -> T) -> T {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut rec = load_in(know);
    let out = f(&mut rec);
    save_in(know, &rec);
    out
}

fn change_if_dirty<T>(know: &Path, f: impl FnOnce(&mut Record) -> T) -> T {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut rec = load_in(know);
    let before = rec.clone();
    let out = f(&mut rec);
    if rec != before { save_in(know, &rec); }
    out
}

fn resolve_in(know: &Path, name: &str) -> String {
    let name = name.trim().trim_start_matches('/');
    let bare = name.rsplit(':').next().unwrap_or(name).split('/').next().unwrap_or(name);
    if !bare.is_empty() && !bare.starts_with('.') && !bare.contains(['\\', '\0']) {
        let mut cats: Vec<PathBuf> = std::fs::read_dir(know).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.'))).collect();
        cats.sort();
        for cat in cats {
            let hit = std::fs::read_dir(cat.join(crate::categories::SKILLS)).into_iter().flatten().flatten()
                .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(bare) && e.path().join("SKILL.md").is_file());
            if let Some(k) = hit.and_then(|e| key_of(know, &e.path())) { return k; }
        }
    }
    format!("app:{}", name.to_lowercase())
}

static PENDING: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());
static PENDING_OUTCOMES: Mutex<Vec<(String, bool, f64)>> = Mutex::new(Vec::new());
#[cfg_attr(test, allow(dead_code))]
static FLUSHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn schedule_flush() {
    #[cfg(not(test))]
    if !FLUSHING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        std::thread::spawn(|| {
            std::thread::sleep(DEBOUNCE);
            FLUSHING.store(false, std::sync::atomic::Ordering::SeqCst);
            flush_in(&knowledge());
        });
    }
}

pub fn bump(name: &str) {
    if name.trim().is_empty() { return; }
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push((name.to_string(), paths::now_secs()));
    schedule_flush();
}

pub fn record_outcome(key: &str, ok: bool) {
    if key.trim().is_empty() { return; }
    PENDING_OUTCOMES.lock().unwrap_or_else(|e| e.into_inner()).push((key.to_string(), ok, paths::now_secs()));
    schedule_flush();
}

pub fn needs_refinement(item: &Item) -> bool {
    item.failures >= 2 || (item.failures >= 1 && item.last_outcome == "fail")
}

fn flush_in(know: &Path) {
    let waiting = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    let outcomes = std::mem::take(&mut *PENDING_OUTCOMES.lock().unwrap_or_else(|e| e.into_inner()));
    if waiting.is_empty() && outcomes.is_empty() { return; }
    let resolve_key = |n: String| {
        let t = n.trim();
        if !t.starts_with('/') && t.contains('/') && !t.starts_with("app:") { t.to_string() } else { resolve_in(know, t) }
    };
    let keyed_uses: Vec<_> = waiting.into_iter().map(|(n, at)| (resolve_key(n), at)).collect();
    let keyed_outcomes: Vec<_> = outcomes.into_iter().map(|(n, ok, at)| (resolve_key(n), ok, at)).collect();
    change(know, |rec| {
        for (k, at) in &keyed_uses { rec.use_at(k, *at); }
        for (k, ok, at) in &keyed_outcomes { rec.outcome_at(k, *ok, *at); }
    });
}

pub fn stale_keys() -> HashSet<String> {
    load_in(&knowledge()).skills.into_iter().filter(|(_, i)| i.state == SkillState::Stale).map(|(k, _)| k).collect()
}

pub fn key_for_dir(dir: &str) -> Option<String> { key_of(&knowledge(), Path::new(dir)) }

fn learn_cli(args: &[String]) -> Option<Value> {
    #[cfg(test)]
    if let Some(v) = MOVER.with(|m| m.borrow().as_ref().map(|f| f(args))) { return v; }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (out, _, ok) = crate::signin::run_limited(paths::cli(&args), Duration::from_secs(30))?;
    ok.then(|| serde_json::from_str(out.trim()).ok()).flatten()
}

fn learn_move(know: &Path, args: &[&str]) -> Option<String> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    learn_cli(&owned).filter(|v| v["ok"] == true)?.get("path")?.as_str().and_then(|p| key_of(know, Path::new(p)))
}

#[cfg(test)]
thread_local! {
    static MOVER: std::cell::RefCell<Option<Box<dyn Fn(&[String]) -> Option<Value>>>> = const { std::cell::RefCell::new(None) };
}

fn run_archives(know: &Path, changes: &[Change]) -> Vec<(String, SkillState, Option<String>)> {
    let going: Vec<&Change> = changes.iter().filter(|c| c.to == SkillState::Archived).collect();
    if going.is_empty() { return Vec::new(); }
    let why = format!("Cleaned up: {} skill{} archived", going.len(), if going.len() == 1 { "" } else { "s" });
    going.into_iter().map(|c| {
        let dir = key_path(know, &c.key).to_string_lossy().into_owned();
        let to = learn_move(know, &["learn", "archive", &dir, "--by", "cleanup", "--why", &why, "--json"]);
        (c.key.clone(), c.from, to)
    }).collect()
}

fn commit_archives(rec: &mut Record, results: &[(String, SkillState, Option<String>)], now: f64) -> usize {
    let mut moved = 0;
    for (key, from, to) in results {
        let Some(it) = rec.skills.get_mut(key) else { continue };
        match to {
            Some(to) => { it.state = SkillState::Archived; it.archived_to = to.clone(); it.archived_at = now; moved += 1; }
            None => it.state = *from,
        }
    }
    moved
}

#[cfg(test)]
fn apply_in(know: &Path, rec: &mut Record, changes: &[Change], now: f64) -> usize {
    commit_archives(rec, &run_archives(know, changes), now)
}

pub(crate) fn mark_archived_in(know: &Path, key: &str, archived_path: &Path, now: f64) {
    let Some(to) = key_of(know, archived_path) else { return };
    let (made, _) = made_and_chats_from_ledger(know);
    change(know, |rec| {
        let it = rec.skills.entry(key.to_string()).or_default();
        if let Some((by, at)) = made.get(key) {
            if it.made_by.is_empty() { it.made_by = by.clone(); }
            if it.made_at == 0.0 { it.made_at = *at; }
        }
        it.state = SkillState::Archived;
        it.archived_to = to;
        it.archived_at = now;
    });
}

#[cfg(test)]
fn check_in(know: &Path, now: f64, idle: f64) -> Vec<Change> {
    check_in_with(know, now, idle, &HashSet::new())
}

fn check_in_with(know: &Path, now: f64, idle: f64, exempt: &HashSet<String>) -> Vec<Change> {
    let (made, _) = made_and_chats_from_ledger(know);
    let (due, changes) = change_if_dirty(know, |rec| {
        let due = rec.is_due(now, idle);
        let changes = rec.tick_with_exempt(&made, now, idle, exempt);
        for c in &changes {
            if c.to == SkillState::Archived && let Some(it) = rec.skills.get_mut(&c.key) {
                it.state = c.from;
            }
        }
        (due, changes)
    });
    let archive_results = run_archives(know, &changes);
    if !archive_results.is_empty() {
        change_if_dirty(know, |rec| { commit_archives(rec, &archive_results, now); });
    }
    if due { merge_pass(); }
    changes
}

fn merge_pass() {
    #[cfg(test)]
    MERGE_CALLS.with(|c| c.set(c.get() + 1));
    if !paths::skills_merge_on() { return; }
    #[cfg(not(test))]
    crate::learning::review::merge();
}

#[cfg(test)]
thread_local! {
    static MERGE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg_attr(test, allow(dead_code))]
pub fn watch() {
    let mut last_busy = paths::now_secs();
    let mut next_look = Instant::now() + LOOK;
    loop {
        std::thread::sleep(SAMPLE);
        if crate::agents::shutting() { return; }
        let now = paths::now_secs();
        if crate::agents::agents().iter().any(|a| a.busy()) { last_busy = now; }
        if Instant::now() < next_look { continue; }
        next_look = Instant::now() + LOOK;
        flush_in(&knowledge());
        if paths::skills_cleanup_on() {
            let mut exempt = crate::routines::referenced_skills();
            exempt.extend(crate::server_agents::referenced_skills());
            check_in_with(&knowledge(), now, now - last_busy, &exempt);
        }
    }
}

pub fn keep(key: &str) -> Value { keep_in(&knowledge(), key) }

fn keep_in(know: &Path, key: &str) -> Value {
    change(know, |rec| match rec.skills.get_mut(key) {
        Some(it) => {
            it.pinned = true;
            if it.state == SkillState::Stale { it.state = SkillState::Active; }
            json!({"ok": true})
        }
        None => json!({"ok": false, "error": "That skill is not in the record."}),
    })
}

pub fn restore(key: &str) -> Value { restore_in(&knowledge(), key, paths::now_secs()) }

fn restore_in(know: &Path, key: &str, now: f64) -> Value {
    let it = {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(it) = load_in(know).skills.get(key)
            .filter(|i| i.state == SkillState::Archived && !i.archived_to.is_empty()).cloned()
        else { return json!({"ok": false, "error": "That skill is not put away."}); };
        it
    };
    let away = key_path(know, &it.archived_to).to_string_lossy().into_owned();
    let Some(back) = learn_move(know, &["learn", "restore", &away, "--by", "user", "--json"]) else {
        return json!({"ok": false, "error": "The skill could not be put back."});
    };
    change(know, |rec| {
        rec.skills.remove(key);
        rec.skills.insert(back.clone(), Item { state: SkillState::Active, pinned: true, last_used: now, archived_to: String::new(), archived_at: 0.0, ..it });
    });
    json!({"ok": true, "key": back, "path": key_path(know, &back)})
}

pub fn summary() -> Value {
    let mut v = summary_in(&knowledge());
    v["on"] = json!(paths::skills_cleanup_on());
    for it in v["items"].as_array_mut().into_iter().flatten() {
        let name = it["chat"].as_str().filter(|c| !c.is_empty()).and_then(crate::agents::get).map(|a| a.name());
        it["chat_name"] = json!(name.unwrap_or_default());
    }
    v
}

fn summary_in(know: &Path) -> Value {
    let rec = load_in(know);
    let (made, chats) = made_and_chats_from_ledger(know);
    let mut items = Vec::new();
    let (mut active, mut stale, mut archived) = (0, 0, 0);
    let mut keys: Vec<&String> = made.keys().filter(|k| matches!(made[*k].0.as_str(), "reviewer" | "ai")).collect();
    keys.extend(rec.skills.iter().filter(|(k, i)| i.fridaes() && !made.contains_key(*k)).map(|(k, _)| k));
    keys.sort();
    keys.dedup();
    for key in keys {
        let it = rec.skills.get(key).cloned().unwrap_or_default();
        let (by, at) = made.get(key).cloned().unwrap_or((it.made_by.clone(), it.made_at));
        let here = if it.state == SkillState::Archived && !it.archived_to.is_empty() { &it.archived_to } else { key };
        let dir = key_path(know, here);
        if it.state != SkillState::Archived && !dir.join("SKILL.md").is_file() { continue; }
        match it.state {
            SkillState::Active => active += 1,
            SkillState::Stale => stale += 1,
            SkillState::Archived => archived += 1,
        }
        let parts: Vec<&str> = key.split('/').collect();
        let category = if parts.len() >= 3 && parts[parts.len() - 2] == crate::categories::SKILLS { parts[0] } else { "" };
        items.push(json!({
            "key": key, "name": parts.last().copied().unwrap_or(""), "category": category,
            "state": it.state.as_str(), "made_by": by, "made_at": at, "uses": it.uses,
            "last_used": it.last_used, "archived_at": it.archived_at, "pinned": it.pinned,
            "path": dir.join("SKILL.md"), "chat": chats.get(key).cloned().unwrap_or_default(),
            "successes": it.successes, "failures": it.failures, "last_outcome": it.last_outcome,
            "last_failure_at": it.last_failure_at, "needs_refinement": needs_refinement(&it),
        }));
    }
    items.sort_by_key(|v| match v["state"].as_str() { Some("stale") => 0, Some("archived") => 1, _ => 2 });
    json!({"active": active, "stale": stale, "archived": archived, "items": items})
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: f64 = 86400.0;
    const IDLE: f64 = 3.0 * 3600.0;

    fn made(list: &[(&str, &str)]) -> HashMap<String, (String, f64)> {
        list.iter().map(|(k, by)| (k.to_string(), (by.to_string(), 0.0))).collect()
    }

    fn started() -> Record {
        let mut r = Record::default();
        assert!(r.tick(&HashMap::new(), 0.0, IDLE).is_empty());
        r
    }

    #[test]
    fn only_ai_made_unpinned_skills_go_stale_then_archived() {
        let m = made(&[("UI/Skills/mine", "user"), ("UI/Skills/ai-one", "ai"), ("UI/Skills/kept", "reviewer"), ("UI/Skills/rev", "reviewer")]);
        let mut r = started();
        r.skills.entry("UI/Skills/kept".into()).or_default().pinned = true;
        let ch = r.tick(&m, 15.0 * DAY, IDLE);
        let mut keys: Vec<&str> = ch.iter().map(|c| c.key.as_str()).collect();
        keys.sort();
        assert_eq!(keys, ["UI/Skills/ai-one", "UI/Skills/rev"]);
        assert!(ch.iter().all(|c| c.to == SkillState::Stale));
        assert_eq!(r.state("UI/Skills/ai-one"), SkillState::Stale);
        let ch = r.tick(&m, 31.0 * DAY, IDLE);
        assert_eq!(ch.len(), 2);
        assert!(ch.iter().all(|c| c.from == SkillState::Stale && c.to == SkillState::Archived));
        let ch = r.tick(&m, 40.0 * DAY, IDLE);
        assert!(ch.is_empty());
        assert_eq!(r.state("UI/Skills/mine"), SkillState::Active, "the user's own skill unused 40 days is untouched");
        assert_eq!(r.state("UI/Skills/kept"), SkillState::Active, "a pinned one too");
        assert_eq!(r.skills["UI/Skills/mine"].made_by, "user");
    }

    #[test]
    fn a_stale_skill_used_again_is_active() {
        let m = made(&[("UI/Skills/ai-one", "ai")]);
        let mut r = started();
        r.tick(&m, 15.0 * DAY, IDLE);
        assert_eq!(r.state("UI/Skills/ai-one"), SkillState::Stale);
        r.use_at("UI/Skills/ai-one", 16.0 * DAY);
        assert_eq!(r.state("UI/Skills/ai-one"), SkillState::Active);
        assert_eq!(r.skills["UI/Skills/ai-one"].uses, 1);
        let ch = r.tick(&m, 31.0 * DAY, IDLE);
        assert_eq!(ch, vec![Change { key: "UI/Skills/ai-one".into(), from: SkillState::Active, to: SkillState::Stale }],
                   "used on day 16: on day 31 it is 15 days unused (stale again), not 30 (archived)");
    }

    #[test]
    fn first_check_only_sets_the_clock() {
        let m = made(&[("UI/Skills/ai-one", "ai")]);
        let mut r = Record::default();
        assert!(r.tick(&m, 100.0 * DAY, IDLE).is_empty(), "a skill unused 100 days is left on the first look");
        assert_eq!(r.last_cleanup, Some(100.0 * DAY));
        assert_eq!(r.state("UI/Skills/ai-one"), SkillState::Active);
        assert!(r.tick(&m, 101.0 * DAY, IDLE).is_empty(), "a day later: not yet a week");
        assert_eq!(r.tick(&m, 107.0 * DAY, IDLE).len(), 1);
    }

    #[test]
    fn runs_only_after_two_idle_hours_and_seven_days() {
        let m = made(&[("UI/Skills/ai-one", "ai")]);
        let mut r = started();
        assert!(r.tick(&m, 20.0 * DAY, 3600.0).is_empty(), "a turn ran an hour ago");
        assert_eq!(r.last_cleanup, Some(0.0), "a look that does not run leaves the clock");
        assert_eq!(r.tick(&m, 20.0 * DAY, IDLE).len(), 1);
        assert_eq!(r.last_cleanup, Some(20.0 * DAY));
        assert!(r.tick(&m, 26.9 * DAY, IDLE).is_empty(), "under 7 days since the last run");
        assert_eq!(r.tick(&m, 31.0 * DAY, IDLE).len(), 1, "archived after 7 days more");
        let mut set_back = Record { last_cleanup: Some(500.0 * DAY), ..Default::default() };
        set_back.tick(&HashMap::new(), 40.0 * DAY, IDLE);
        assert_eq!(set_back.last_cleanup, Some(40.0 * DAY), "a clock set back does not stop it for good");
    }

    /// Serialises tests that inspect `WRITING` or `PENDING` directly so parallel test threads cannot race on them.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn archive_is_recorded_and_restore_puts_it_back() {
        let _held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("skill usage é {}", paths::random_hex(4)));
        let know = tmp.join("Knowledge");
        let skill = know.join("UI and UX").join("Skills").join("menu-fades");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: menu-fades\n---\nFade.\n").unwrap();
        std::fs::create_dir_all(know.join(LEARN_DIR)).unwrap();
        let line = json!({"id": "1-a", "at": 0.0, "by": "ai:c42", "chat": "c42", "kind": "skill", "action": "create",
                          "path": skill.join("SKILL.md")});
        std::fs::write(know.join(LEARN_DIR).join("ledger.jsonl"), format!("{line}\n")).unwrap();
        let calls: std::rc::Rc<std::cell::RefCell<Vec<Vec<String>>>> = Default::default();
        let seen = calls.clone();
        MOVER.with(|m| {
            *m.borrow_mut() = Some(Box::new(move |args: &[String]| {
                seen.borrow_mut().push(args.to_vec());
                let from = PathBuf::from(&args[2]);
                let to = if args[1] == "archive" {
                    from.parent().unwrap().join(ARCHIVE).join(from.file_name().unwrap())
                } else {
                    from.parent().unwrap().parent().unwrap().join(from.file_name().unwrap())
                };
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::rename(&from, &to).unwrap();
                Some(json!({"ok": true, "path": to}))
            }));
        });
        let key = "UI and UX/Skills/menu-fades";
        assert!(check_in(&know, 0.0, IDLE).is_empty(), "the first look sets the clock");
        assert!(check_in(&know, 15.0 * DAY, IDLE).iter().all(|c| c.to == SkillState::Stale));
        let s = summary_in(&know);
        assert_eq!((s["active"].as_u64(), s["stale"].as_u64(), s["archived"].as_u64()), (Some(0), Some(1), Some(0)));
        assert_eq!(s["items"][0]["chat"], "c42");
        let ch = check_in(&know, 31.0 * DAY, IDLE);
        assert_eq!(ch, vec![Change { key: key.into(), from: SkillState::Stale, to: SkillState::Archived }]);
        let archive = calls.borrow()[0].clone();
        assert_eq!(&archive[..2], ["learn", "archive"]);
        assert!(archive.windows(2).any(|w| w == ["--by", "cleanup"]), "recorded by the cleanup: {archive:?}");
        assert!(archive.windows(2).any(|w| w[0] == "--why" && w[1] == "Cleaned up: 1 skill archived"));
        assert!(!skill.exists());
        let away = know.join("UI and UX").join("Skills").join(ARCHIVE).join("menu-fades");
        assert!(away.join("SKILL.md").is_file());
        let rec = load_in(&know);
        assert_eq!(rec.skills[key].archived_to, "UI and UX/Skills/.archive/menu-fades");
        assert_eq!(rec.skills[key].archived_at, 31.0 * DAY);
        let s = summary_in(&know);
        assert_eq!(s["archived"], 1);
        assert_eq!(s["items"][0]["path"], json!(away.join("SKILL.md")));
        // Restore
        let out = restore_in(&know, key, 32.0 * DAY);
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(calls.borrow()[1][..2], ["learn", "restore"]);
        assert!(skill.join("SKILL.md").is_file());
        let it = &load_in(&know).skills[key];
        assert_eq!((it.state, it.pinned, it.archived_to.as_str()), (SkillState::Active, true, ""));
        assert_eq!(restore_in(&know, key, 33.0 * DAY)["ok"], false, "not put away any more");
        // a failed move leaves it where it was, and its state as it was
        MOVER.with(|m| *m.borrow_mut() = Some(Box::new(|_: &[String]| None)));
        let mut rec = load_in(&know);
        rec.skills.get_mut(key).unwrap().state = SkillState::Archived;
        apply_in(&know, &mut rec, &[Change { key: key.into(), from: SkillState::Stale, to: SkillState::Archived }], 40.0 * DAY);
        assert_eq!(rec.skills[key].state, SkillState::Stale);
        MOVER.with(|m| *m.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn loads_are_counted_by_folder_and_keep_pins() {
        let _held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("skill usage é {}", paths::random_hex(4)));
        let know = tmp.join("Knowledge");
        std::fs::create_dir_all(know.join("Design").join("Skills").join("Menu-Fades")).unwrap();
        std::fs::write(know.join("Design").join("Skills").join("Menu-Fades").join("SKILL.md"), "x").unwrap();
        assert_eq!(resolve_in(&know, "menu-fades"), "Design/Skills/Menu-Fades");
        assert_eq!(resolve_in(&know, "workflow"), "app:workflow");
        PENDING.lock().unwrap().clear();
        bump("menu-fades");
        bump("menu-fades");
        flush_in(&know);
        let rec = load_in(&know);
        assert_eq!(rec.skills["Design/Skills/Menu-Fades"].uses, 2);
        assert_eq!(keep_in(&know, "Design/Skills/Menu-Fades")["ok"], true);
        assert!(load_in(&know).skills["Design/Skills/Menu-Fades"].pinned);
        assert_eq!(keep_in(&know, "nope")["ok"], false);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn merge_pass_follows_idle_and_weekly_cadence_and_writing_lock_is_released_for_cli() {
        let _held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("skill usage merge {}", paths::random_hex(4)));
        let know = tmp.join("Knowledge");
        let skill = know.join("UI and UX").join("Skills").join("menu-fades");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: menu-fades\n---\nFade.\n").unwrap();
        std::fs::create_dir_all(know.join(LEARN_DIR)).unwrap();
        let line = json!({"id": "1-a", "at": 0.0, "by": "ai:c42", "chat": "c42", "kind": "skill", "action": "create",
                          "path": skill.join("SKILL.md")});
        std::fs::write(know.join(LEARN_DIR).join("ledger.jsonl"), format!("{line}\n")).unwrap();
        let lock_was_free = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = lock_was_free.clone();
        MOVER.with(|m| {
            *m.borrow_mut() = Some(Box::new(move |args: &[String]| {
                // WRITING must not be held while spawning external `rbx learn` subprocesses
                flag.set(WRITING.try_lock().is_ok());
                let from = PathBuf::from(&args[2]);
                let to = from.parent().unwrap().join(ARCHIVE).join(from.file_name().unwrap());
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::rename(&from, &to).unwrap();
                Some(json!({"ok": true, "path": to}))
            }));
        });
        MERGE_CALLS.with(|c| c.set(0));
        // First look only sets the clock: merge_pass must not run
        assert!(check_in(&know, 0.0, IDLE).is_empty());
        assert_eq!(MERGE_CALLS.with(|c| c.get()), 0, "first look must not run merge_pass");
        // Active user (idle < 2h): merge_pass must not run
        assert!(check_in(&know, 10.0 * DAY, 600.0).is_empty());
        assert_eq!(MERGE_CALLS.with(|c| c.get()), 0, "active user must not run merge_pass");
        // Idle >= 2h, < 7 days: merge_pass must not run
        assert!(check_in(&know, 5.0 * DAY, IDLE).is_empty());
        assert_eq!(MERGE_CALLS.with(|c| c.get()), 0, "under 7 days must not run merge_pass");
        // Idle >= 2h and >= 7 days: due -> runs once
        assert!(!check_in(&know, 31.0 * DAY, IDLE).is_empty());
        assert_eq!(MERGE_CALLS.with(|c| c.get()), 1, "due cadence runs merge_pass once");
        assert!(lock_was_free.get(), "WRITING lock must be released before invoking learn_cli");
        // Immediately again (under 7 days): must not run
        assert!(check_in(&know, 31.5 * DAY, IDLE).is_empty());
        assert_eq!(MERGE_CALLS.with(|c| c.get()), 1);
        // mark_archived_in updates skills.json for external archivals (e.g. merge pass)
        let other = know.join("UI and UX").join("Skills").join(ARCHIVE).join("other");
        mark_archived_in(&know, "UI and UX/Skills/other", &other, 35.0 * DAY);
        let rec = load_in(&know);
        assert_eq!(rec.skills["UI and UX/Skills/other"].state, SkillState::Archived);
        assert_eq!(rec.skills["UI and UX/Skills/other"].archived_to, "UI and UX/Skills/.archive/other");
        MOVER.with(|m| *m.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn tick_with_exempt_preserves_routine_referenced_skills() {
        let mut rec = Record::default();
        rec.last_cleanup = Some(0.0);
        let mut made = HashMap::new();
        made.insert("Dev/Skills/routine-helper".to_string(), ("ai".to_string(), 0.0));
        made.insert("Dev/Skills/orphan-skill".to_string(), ("ai".to_string(), 0.0));
        let mut exempt = HashSet::new();
        exempt.insert("routine-helper".to_string());
        let changes = rec.tick_with_exempt(&made, 40.0 * DAY, IDLE, &exempt);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].key, "Dev/Skills/orphan-skill");
        assert_eq!(rec.state("Dev/Skills/routine-helper"), SkillState::Active);
    }

    #[test]
    fn legacy_skills_json_deserializes_with_default_outcomes() {
        let legacy = json!({
            "format": 1,
            "last_cleanup": 1234.0,
            "skills": {
                "UI and UX/Skills/menu-fades": {
                    "made_by": "ai",
                    "made_at": 100.0,
                    "uses": 5,
                    "last_used": 200.0,
                    "state": "active",
                    "pinned": false
                }
            }
        });
        let rec = Record::from_json(&legacy);
        let it = &rec.skills["UI and UX/Skills/menu-fades"];
        assert_eq!(it.uses, 5);
        assert_eq!(it.successes, 0);
        assert_eq!(it.failures, 0);
        assert_eq!(it.last_outcome, "");
        assert_eq!(it.last_failure_at, 0.0);
        assert!(!needs_refinement(it));
    }

    #[test]
    fn record_outcome_tracks_successes_failures_and_persists() {
        let _held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("skill usage outcome {}", paths::random_hex(4)));
        let know = tmp.join("Knowledge");
        std::fs::create_dir_all(know.join("Design").join("Skills").join("Menu-Fades")).unwrap();
        std::fs::write(know.join("Design").join("Skills").join("Menu-Fades").join("SKILL.md"), "x").unwrap();
        PENDING.lock().unwrap().clear();
        PENDING_OUTCOMES.lock().unwrap().clear();

        record_outcome("menu-fades", true);
        record_outcome("menu-fades", false);
        record_outcome("   ", false); // ignored
        flush_in(&know);

        let rec = load_in(&know);
        let it = &rec.skills["Design/Skills/Menu-Fades"];
        assert_eq!(it.successes, 1);
        assert_eq!(it.failures, 1);
        assert_eq!(it.last_outcome, "fail");
        assert!(it.last_failure_at > 0.0);
        assert!(needs_refinement(it));

        record_outcome("Design/Skills/Menu-Fades", true);
        flush_in(&know);
        let rec2 = load_in(&know);
        let it2 = &rec2.skills["Design/Skills/Menu-Fades"];
        assert_eq!(it2.successes, 2);
        assert_eq!(it2.failures, 1);
        assert_eq!(it2.last_outcome, "ok");
        assert!(!needs_refinement(it2), "1 past failure recovered by ok does not need refinement");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn needs_refinement_flags_repeated_or_latest_failure() {
        let mut it = Item::default();
        assert!(!needs_refinement(&it));

        it.successes = 3;
        it.last_outcome = "ok".into();
        assert!(!needs_refinement(&it));

        it.failures = 1;
        it.last_outcome = "fail".into();
        assert!(needs_refinement(&it), "1 failure + latest fail needs refinement");

        it.last_outcome = "ok".into();
        assert!(!needs_refinement(&it), "1 failure + latest ok does not need refinement");

        it.failures = 2;
        it.last_outcome = "ok".into();
        assert!(needs_refinement(&it), "2+ failures always needs refinement");

        it.last_outcome = "fail".into();
        assert!(needs_refinement(&it));
    }

    #[test]
    fn leading_slash_skill_name_resolves_in_flush() {
        let _held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("skill usage slash {}", paths::random_hex(4)));
        let know = tmp.join("Knowledge");
        let skill_dir = know.join("Coding workflow").join("Skills").join("rust-build");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(skill_dir.join("SKILL.md"), "# rust-build\n").unwrap();

        PENDING.lock().unwrap().clear();
        PENDING_OUTCOMES.lock().unwrap().clear();

        bump("/rust-build");
        record_outcome("/rust-build", true);
        bump("/nonexistent-builtin");
        flush_in(&know);

        let rec = load_in(&know);
        assert!(
            !rec.skills.contains_key("/rust-build"),
            "leading-slash skill name must not be stored literally: {:?}",
            rec.skills.keys().collect::<Vec<_>>()
        );
        let it = rec.skills.get("Coding workflow/Skills/rust-build").expect("resolved to Knowledge key");
        assert_eq!(it.uses, 1);
        assert_eq!(it.successes, 1);
        assert_eq!(it.last_outcome, "ok");

        assert!(!rec.skills.contains_key("/nonexistent-builtin"));
        assert_eq!(rec.skills.get("app:nonexistent-builtin").map(|i| i.uses), Some(1));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
