//! Skill usage and cleanup (docs/superpowers/specs/2026-12-02-learning-loop-design.md section 10).
//!
//! `Knowledge/.fridae-learning/skills.json` is this module's alone (Python never writes it). It maps each skill's
//! folder, relative to Knowledge with `/` (`UI and UX/Skills/menu-fades`), or `app:<id>` for a skill outside
//! Knowledge, to `{made_by, made_at, uses, last_used, state, pinned, archived_to}`:
//!
//! - `made_by` comes from the change history: the skill's first `create` line (`reviewer`, `ai`, `user`, `import`...).
//!   A skill with no such line is the user's own.
//! - `uses` and `last_used` grow each time a chat loads the skill (`bump`, from `agents::note_loaded`), written a few
//!   seconds later (debounced).
//!
//! The cleanup only ever touches skills the learning reviewer or an AI made, and not ones the user pinned (Keep):
//! unused 14 days they are `stale` (still loadable, suggested last), unused 30 days `archived` (the folder moves to
//! `<Category>/Skills/.archive/<name>/` through `rbx learn archive`, recorded in the change history by `cleanup`;
//! never deleted). A stale skill used again is active again. The check looks every 10 minutes; it runs when no chat
//! has had a turn running for 2 hours and the last cleanup is 7 days old, and its very first look only sets the clock.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::paths;

/// Unused this long, an AI-made skill is stale.
const STALE_AFTER: f64 = 14.0 * 86400.0;
/// Unused this long, it is put away.
const ARCHIVE_AFTER: f64 = 30.0 * 86400.0;
/// The cleanup runs only when no chat has had a turn running for this long...
const IDLE_FOR: f64 = 2.0 * 3600.0;
/// ...and the last cleanup is at least this old.
const EVERY: f64 = 7.0 * 86400.0;
/// How often the watch looks whether a cleanup is due.
#[cfg_attr(test, allow(dead_code))]
const LOOK: std::time::Duration = std::time::Duration::from_secs(600);
/// How often the watch looks whether a chat is working (to know how long the app has been idle).
#[cfg_attr(test, allow(dead_code))]
const SAMPLE: std::time::Duration = std::time::Duration::from_secs(30);
/// Loads are written this long after the first one of a burst.
#[cfg_attr(test, allow(dead_code))]
const DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(5);
const FILE: &str = "skills.json";
const LEARN_DIR: &str = ".fridae-learning";
/// Where `rbx learn archive` puts a skill away, inside its Skills folder.
#[cfg(test)]
const ARCHIVE: &str = ".archive";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SkillState {
    #[default]
    Active,
    Stale,
    Archived,
}

impl SkillState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            SkillState::Active => "active",
            SkillState::Stale => "stale",
            SkillState::Archived => "archived",
        }
    }
    fn from(s: &str) -> SkillState {
        match s {
            "stale" => SkillState::Stale,
            "archived" => SkillState::Archived,
            _ => SkillState::Active,
        }
    }
}

/// One skill's line in skills.json.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub made_by: String,
    pub made_at: f64,
    pub uses: u64,
    pub last_used: f64,
    pub state: SkillState,
    pub pinned: bool,
    /// Where an archived skill is now (relative to Knowledge, with `/`), and when it went.
    pub archived_to: String,
    pub archived_at: f64,
    /// Outcome counters for outcome-weighted skill self-refinement.
    pub successes: u64,
    pub failures: u64,
    /// Last recorded verification outcome: `""`, `"ok"`, or `"fail"`.
    pub last_outcome: String,
    pub last_failure_at: f64,
}

impl Item {
    fn from_json(v: &Value) -> Item {
        let last_outcome = match v["last_outcome"].as_str().unwrap_or("") {
            "ok" => "ok".to_string(),
            "fail" => "fail".to_string(),
            _ => String::new(),
        };
        Item {
            made_by: v["made_by"].as_str().unwrap_or("").to_string(),
            made_at: v["made_at"].as_f64().unwrap_or(0.0),
            uses: v["uses"].as_u64().unwrap_or(0),
            last_used: v["last_used"].as_f64().unwrap_or(0.0),
            state: SkillState::from(v["state"].as_str().unwrap_or("")),
            pinned: v["pinned"] == true,
            archived_to: v["archived_to"].as_str().unwrap_or("").to_string(),
            archived_at: v["archived_at"].as_f64().unwrap_or(0.0),
            successes: v["successes"].as_u64().unwrap_or(0),
            failures: v["failures"].as_u64().unwrap_or(0),
            last_outcome,
            last_failure_at: v["last_failure_at"].as_f64().unwrap_or(0.0),
        }
    }
    fn to_json(&self) -> Value {
        let mut v = json!({"made_by": self.made_by, "made_at": self.made_at, "uses": self.uses, "last_used": self.last_used,
                           "state": self.state.as_str(), "pinned": self.pinned});
        if !self.archived_to.is_empty() {
            v["archived_to"] = json!(self.archived_to);
            v["archived_at"] = json!(self.archived_at);
        }
        if self.successes > 0 || self.failures > 0 || !self.last_outcome.is_empty() || self.last_failure_at > 0.0 {
            v["successes"] = json!(self.successes);
            v["failures"] = json!(self.failures);
            v["last_outcome"] = json!(self.last_outcome);
            v["last_failure_at"] = json!(self.last_failure_at);
        }
        v
    }
    /// Made by the learning reviewer or an AI: the only skills the cleanup may touch.
    fn fridaes(&self) -> bool {
        matches!(self.made_by.as_str(), "reviewer" | "ai")
    }
}

/// A move the cleanup made.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub key: String,
    pub from: SkillState,
    pub to: SkillState,
}

/// What skills.json holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub skills: BTreeMap<String, Item>,
    /// When the cleanup last ran (its first look sets it without running).
    pub last_cleanup: Option<f64>,
}

impl Record {
    fn from_json(v: &Value) -> Record {
        let skills = v["skills"].as_object().map(|m| m.iter().map(|(k, x)| (k.clone(), Item::from_json(x))).collect()).unwrap_or_default();
        Record { skills, last_cleanup: v["last_cleanup"].as_f64() }
    }
    fn to_json(&self) -> Value {
        let skills: Map<String, Value> = self.skills.iter().map(|(k, i)| (k.clone(), i.to_json())).collect();
        json!({"format": 1, "last_cleanup": self.last_cleanup, "skills": skills})
    }

    /// A chat loaded the skill `key`: one more use, and a stale skill is active again.
    pub fn use_at(&mut self, key: &str, now: f64) {
        let it = self.skills.entry(key.to_string()).or_default();
        it.uses += 1;
        it.last_used = now;
        if it.state == SkillState::Stale {
            it.state = SkillState::Active;
        }
    }

    /// Records a verified pass (`ok == true`) or failure (`ok == false`) for skill `key`.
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

    /// Whether the periodic cleanup (and optional merge pass) is due now: not on the very first look (which only sets
    /// the clock), and otherwise only when idle for at least `IDLE_FOR` and at least `EVERY` since the last run.
    pub fn is_due(&self, now: f64, idle: f64) -> bool {
        let Some(last) = self.last_cleanup else {
            return false;
        };
        let clock_ok = now - last >= EVERY || last > now; // a clock set back never stops it for good
        idle >= IDLE_FOR && clock_ok
    }

    /// The cleanup's decision, with no files touched: `made` is each skill's first `create` in the change history
    /// (`{key: (made_by, made_at)}`), `idle` how long no chat has had a turn running. The first look only sets the
    /// clock; after that it runs when idle for 2 hours and 7 days after the last run. Skills the reviewer or an AI
    /// made, not pinned, unused 14 days go stale, unused 30 days are archived (the state set here; the caller moves
    /// the folder and puts the state back if that fails).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn tick(&mut self, made: &HashMap<String, (String, f64)>, now: f64, idle: f64) -> Vec<Change> {
        self.tick_with_exempt(made, now, idle, &HashSet::new())
    }

    /// Like `tick`, additionally skipping skills referenced by any scheduled routine (`exempt` names or keys).
    pub fn tick_with_exempt(&mut self, made: &HashMap<String, (String, f64)>, now: f64, idle: f64, exempt: &HashSet<String>) -> Vec<Change> {
        if self.last_cleanup.is_none() {
            self.last_cleanup = Some(now);
            return Vec::new();
        }
        if !self.is_due(now, idle) {
            return Vec::new();
        }
        self.last_cleanup = Some(now);
        let exempt_lower: HashSet<String> = exempt.iter().map(|s| s.trim().to_ascii_lowercase()).collect();
        let is_exempt = |key: &str| {
            if exempt_lower.is_empty() {
                return false;
            }
            let kl = key.to_ascii_lowercase();
            let leaf = kl.rsplit('/').next().unwrap_or(&kl);
            let bare = kl.strip_prefix("app:").unwrap_or(leaf);
            exempt_lower.contains(&kl) || exempt_lower.contains(leaf) || exempt_lower.contains(bare)
        };
        let mut out = Vec::new();
        for (key, (by, at)) in made {
            let it = self.skills.entry(key.clone()).or_default();
            it.made_by = by.clone();
            if it.made_at == 0.0 {
                it.made_at = *at;
            }
            if !it.fridaes() || it.pinned || it.state == SkillState::Archived || is_exempt(key) {
                continue;
            }
            let since = if it.last_used > 0.0 { it.last_used } else { it.made_at };
            let unused = now - since;
            let to = if unused >= ARCHIVE_AFTER {
                SkillState::Archived
            } else if unused >= STALE_AFTER {
                SkillState::Stale
            } else {
                it.state
            };
            if to != it.state {
                out.push(Change { key: key.clone(), from: it.state, to });
                it.state = to;
            }
        }
        out
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn state(&self, key: &str) -> SkillState {
        self.skills.get(key).map(|i| i.state).unwrap_or_default()
    }
}

/// How the made_by of a ledger line's `by` reads.
fn made_by_of(by: &str) -> String {
    if by.starts_with("ai:") || by == "ai" {
        "ai".into()
    } else {
        by.to_string()
    }
}

/// `path` (a SKILL.md or a skill folder) as a key: its folder relative to `know`, with `/`.
fn key_of(know: &Path, path: &Path) -> Option<String> {
    let dir = if path.file_name().is_some_and(|n| n == "SKILL.md") { path.parent()? } else { path };
    let rel: PathBuf = match dir.strip_prefix(know) {
        Ok(r) => r.to_path_buf(),
        Err(_) => {
            // the same folder through a link (/tmp and /private/tmp): compared as the disk has them
            let (k, d) = (know.canonicalize().ok()?, dir.parent()?.canonicalize().ok()?.join(dir.file_name()?));
            d.strip_prefix(&k).ok()?.to_path_buf()
        }
    };
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty() && parts.iter().all(|p| !p.is_empty() && p != "..")).then(|| parts.join("/"))
}

/// Each skill's first `create` line in the change history at `know`: `{key: (made_by, at)}`.
fn made_from_ledger(know: &Path) -> HashMap<String, (String, f64)> {
    let text = std::fs::read_to_string(know.join(LEARN_DIR).join("ledger.jsonl")).unwrap_or_default();
    let mut out = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["kind"] != "skill" || v["action"] != "create" {
            continue;
        }
        let (Some(path), Some(by)) = (v["path"].as_str(), v["by"].as_str()) else { continue };
        if let Some(key) = key_of(know, Path::new(path)) {
            out.entry(key).or_insert_with(|| (made_by_of(by), v["at"].as_f64().unwrap_or(0.0)));
        }
    }
    out
}

/// For the Knowledge map (knowledge_graph.rs): every note's and skill's first `create` line in the change history at
/// `know` as `{key: made_by}` (a note's key is its path below `know`, a skill's its folder's), and skills.json's
/// skills.
pub(crate) fn learned_in(know: &Path) -> (HashMap<String, String>, BTreeMap<String, Item>) {
    let text = std::fs::read_to_string(know.join(LEARN_DIR).join("ledger.jsonl")).unwrap_or_default();
    let mut made = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["action"] != "create" {
            continue;
        }
        let (Some(path), Some(by)) = (v["path"].as_str(), v["by"].as_str()) else { continue };
        if let Some(key) = key_of(know, Path::new(path)) {
            made.entry(key).or_insert_with(|| made_by_of(by));
        }
    }
    (made, load_in(know).skills)
}

/// A note's or skill's key below `know`, as `learned_in` has them.
pub(crate) fn learned_key(know: &Path, path: &Path) -> Option<String> {
    key_of(know, path)
}

/// The files `learned_in` reads, for the Knowledge map's signature.
pub(crate) fn learned_files(know: &Path) -> [PathBuf; 2] {
    [know.join(LEARN_DIR).join("ledger.jsonl"), file_in(know)]
}

/// `<home>/Knowledge`.
fn knowledge() -> PathBuf {
    crate::categories::knowledge(&paths::PATHS.home)
}

fn file_in(know: &Path) -> PathBuf {
    know.join(LEARN_DIR).join(FILE)
}

fn load_in(know: &Path) -> Record {
    std::fs::read(file_in(know)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| Record::from_json(&v)).unwrap_or_default()
}

/// Written through a temporary file and a rename, so a reader never sees half of it.
fn save_in(know: &Path, rec: &Record) -> bool {
    let path = file_in(know);
    let Some(dir) = path.parent() else { return false };
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let tmp = dir.join(format!("{FILE}.{}.tmp", paths::random_hex(3)));
    let body = serde_json::to_vec_pretty(&rec.to_json()).unwrap_or_default();
    let ok = std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &path)).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
    }
    ok
}

/// One read-change-write of skills.json at a time (the debounced loads, the watch and Settings' buttons).
static WRITING: Mutex<()> = Mutex::new(());

fn change<T>(know: &Path, f: impl FnOnce(&mut Record) -> T) -> T {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut rec = load_in(know);
    let out = f(&mut rec);
    save_in(know, &rec);
    out
}

/// The key of a skill a chat loaded by name: its folder in Knowledge (`<Category>/Skills/<name>`, the name matched
/// without case), or `app:<name>` for one elsewhere (the app's own, a project's).
fn resolve_in(know: &Path, name: &str) -> String {
    let name = name.trim().trim_start_matches('/');
    let bare = name.rsplit(':').next().unwrap_or(name).split('/').next().unwrap_or(name);
    if !bare.is_empty() && !bare.starts_with('.') && !bare.contains(['\\', '\0']) {
        let mut cats: Vec<PathBuf> = std::fs::read_dir(know).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.'))).collect();
        cats.sort();
        for cat in cats {
            let skills = cat.join(crate::categories::SKILLS);
            let hit = std::fs::read_dir(&skills).into_iter().flatten().flatten()
                .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(bare) && e.path().join("SKILL.md").is_file());
            if let Some(e) = hit {
                if let Some(k) = key_of(know, &e.path()) {
                    return k;
                }
            }
        }
    }
    format!("app:{}", name.to_lowercase())
}

/// Loads waiting to be written: the skill names, in order.
static PENDING: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());
/// Outcomes waiting to be written: `(skill_key_or_name, ok, timestamp)`.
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

/// A chat loaded the skill `name` (as `rbx_skill load` names it, or a key): counted a few seconds later, with the
/// other loads of the same moment, in one write. Never blocks the chat.
pub fn bump(name: &str) {
    if name.trim().is_empty() {
        return;
    }
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push((name.to_string(), paths::now_secs()));
    schedule_flush();
}

/// Records an execution outcome (`ok == true` for verified pass, `false` for failure) for a skill key or name.
/// Queues in memory and debounces disk writes just like `bump`, never blocking the chat.
#[cfg_attr(not(test), allow(dead_code))]
pub fn record_outcome(key: &str, ok: bool) {
    if key.trim().is_empty() {
        return;
    }
    PENDING_OUTCOMES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((key.to_string(), ok, paths::now_secs()));
    schedule_flush();
}

/// Returns true when a skill's failure history indicates it should be prioritized for refinement:
/// at least 2 recorded failures, or at least 1 failure where the latest outcome was `"fail"`.
pub fn needs_refinement(item: &Item) -> bool {
    item.failures >= 2 || (item.failures >= 1 && item.last_outcome == "fail")
}

/// Writes the waiting loads and outcome updates.
fn flush_in(know: &Path) {
    let waiting: Vec<(String, f64)> = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    let outcomes: Vec<(String, bool, f64)> = std::mem::take(&mut *PENDING_OUTCOMES.lock().unwrap_or_else(|e| e.into_inner()));
    if waiting.is_empty() && outcomes.is_empty() {
        return;
    }
    let resolve_key = |n: String| {
        let t = n.trim();
        if !t.starts_with('/') && t.contains('/') && !t.starts_with("app:") {
            t.to_string()
        } else {
            resolve_in(know, t)
        }
    };
    let keyed_uses: Vec<(String, f64)> = waiting.into_iter().map(|(n, at)| (resolve_key(n), at)).collect();
    let keyed_outcomes: Vec<(String, bool, f64)> = outcomes.into_iter().map(|(n, ok, at)| (resolve_key(n), ok, at)).collect();
    change(know, |rec| {
        for (k, at) in &keyed_uses {
            rec.use_at(k, *at);
        }
        for (k, ok, at) in &keyed_outcomes {
            rec.outcome_at(k, *ok, *at);
        }
    });
}

/// A skill's state (active when it has no line). For the knowledge galaxy and the Usage page (Task 24).
#[allow(dead_code)]
pub fn state(key: &str) -> SkillState {
    load_in(&knowledge()).state(key)
}

/// The keys of the stale skills, for the suggestions to put last.
pub fn stale_keys() -> HashSet<String> {
    load_in(&knowledge()).skills.into_iter().filter(|(_, i)| i.state == SkillState::Stale).map(|(k, _)| k).collect()
}

/// `key` of a skill folder (`dir` as the index gives it), for the suggestions.
pub fn key_for_dir(dir: &str) -> Option<String> {
    key_of(&knowledge(), Path::new(dir))
}

/// Runs `rbx learn <args>` (archive or restore) and gives what it printed. Tests set their own (`MOVER`).
fn learn_cli(args: &[String]) -> Option<Value> {
    #[cfg(test)]
    if let Some(v) = MOVER.with(|m| m.borrow().as_ref().map(|f| f(args))) {
        return v;
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (out, _, ok) = crate::signin::run_limited(paths::cli(&args), std::time::Duration::from_secs(30))?;
    if !ok {
        return None;
    }
    serde_json::from_str(out.trim()).ok()
}

#[cfg(test)]
thread_local! {
    /// Tests: stands in for `rbx learn` (gets its arguments, gives what it would print).
    static MOVER: std::cell::RefCell<Option<Box<dyn Fn(&[String]) -> Option<Value>>>> = const { std::cell::RefCell::new(None) };
}

/// Runs `rbx learn archive` for each skill scheduled to be archived, without holding `WRITING`.
/// Returns `(key, previous_state, archived_to_key_if_ok)`.
fn run_archives(know: &Path, changes: &[Change]) -> Vec<(String, SkillState, Option<String>)> {
    let going: Vec<&Change> = changes.iter().filter(|c| c.to == SkillState::Archived).collect();
    if going.is_empty() {
        return Vec::new();
    }
    let why = format!("Cleaned up: {} skill{} archived", going.len(), if going.len() == 1 { "" } else { "s" });
    let mut results = Vec::with_capacity(going.len());
    for c in going {
        let dir = know.join(c.key.replace('/', std::path::MAIN_SEPARATOR_STR));
        let args: Vec<String> = ["learn", "archive", &dir.to_string_lossy(), "--by", "cleanup", "--why", &why, "--json"].iter().map(|s| s.to_string()).collect();
        let out = learn_cli(&args).filter(|v| v["ok"] == true);
        let to = out.as_ref().and_then(|v| v["path"].as_str()).and_then(|p| key_of(know, Path::new(p)));
        results.push((c.key.clone(), c.from, to));
    }
    results
}

/// Applies completed archive results to `rec`: successful moves record `Archived` + `archived_to`/`archived_at`,
/// failed moves restore the previous state. Returns how many went.
fn commit_archives(rec: &mut Record, results: &[(String, SkillState, Option<String>)], now: f64) -> usize {
    let mut moved = 0;
    for (key, from, to) in results {
        let Some(it) = rec.skills.get_mut(key) else { continue };
        match to {
            Some(to) => {
                it.state = SkillState::Archived;
                it.archived_to = to.clone();
                it.archived_at = now;
                moved += 1;
            }
            None => it.state = *from,
        }
    }
    moved
}

/// Moves each skill the cleanup archived into its `.archive` folder (`rbx learn archive`, recorded by `cleanup`); a
/// move that fails puts the skill's state back. Returns how many went.
#[cfg_attr(not(test), allow(dead_code))]
fn apply_in(know: &Path, rec: &mut Record, changes: &[Change], now: f64) -> usize {
    let results = run_archives(know, changes);
    commit_archives(rec, &results, now)
}

/// Records a skill archived outside the periodic cleanup (such as the merge pass) in `skills.json`.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn mark_archived_in(know: &Path, key: &str, archived_path: &Path, now: f64) {
    let Some(to) = key_of(know, archived_path) else {
        return;
    };
    let made = made_from_ledger(know);
    change(know, |rec| {
        let it = rec.skills.entry(key.to_string()).or_default();
        if let Some((by, at)) = made.get(key) {
            if it.made_by.is_empty() {
                it.made_by = by.clone();
            }
            if it.made_at == 0.0 {
                it.made_at = *at;
            }
        }
        it.state = SkillState::Archived;
        it.archived_to = to;
        it.archived_at = now;
    });
}

/// One look of the watch, on the files at `know`: the cleanup when it is due (`Record::tick`), the moves, and the
/// record written. Releases `WRITING` before spawning subprocesses or LLM merge calls, and gates `merge_pass()` on
/// the same idle + 7-day cadence as `tick()`. Returns the changes made.
#[cfg_attr(not(test), allow(dead_code))]
fn check_in(know: &Path, now: f64, idle: f64) -> Vec<Change> {
    check_in_with(know, now, idle, &HashSet::new())
}

fn check_in_with(know: &Path, now: f64, idle: f64, exempt: &HashSet<String>) -> Vec<Change> {
    let made = made_from_ledger(know);
    let (due, changes) = {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut rec = load_in(know);
        let before = rec.clone();
        let due = rec.is_due(now, idle);
        let changes = rec.tick_with_exempt(&made, now, idle, exempt);
        // Keep skills pending archive at their pre-archive state on disk until the external move succeeds.
        for c in &changes {
            if c.to == SkillState::Archived {
                if let Some(it) = rec.skills.get_mut(&c.key) {
                    it.state = c.from;
                }
            }
        }
        if rec != before {
            save_in(know, &rec);
        }
        (due, changes)
    };
    let archive_results = run_archives(know, &changes);
    if !archive_results.is_empty() {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut rec = load_in(know);
        let before = rec.clone();
        commit_archives(&mut rec, &archive_results, now);
        if rec != before {
            save_in(know, &rec);
        }
    }
    if due {
        merge_pass();
    }
    changes
}

/// The optional merge of overlapping AI-made skills (`skills_merge`, off by default).
fn merge_pass() {
    #[cfg(test)]
    MERGE_CALLS.with(|c| c.set(c.get() + 1));
    if !paths::skills_merge_on() {
        return;
    }
    // merge pass: Task 17 (the reviewer runner proposes one umbrella skill and archives the ones it covers)
    #[cfg(not(test))]
    crate::learning::review::merge();
}

#[cfg(test)]
thread_local! {
    /// Tests: counts how many times `merge_pass()` was reached by `check_in()`.
    static MERGE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The cleanup's watch, on a thread of its own for as long as the app runs (started beside `skills::upkeep_watch`):
/// it notes when a chat last had a turn running, and every 10 minutes runs `check_in` when cleanup is on.
#[cfg_attr(test, allow(dead_code))]
pub fn watch() {
    let mut last_busy = paths::now_secs();
    let mut next_look = std::time::Instant::now() + LOOK;
    loop {
        std::thread::sleep(SAMPLE);
        if crate::agents::shutting() {
            return;
        }
        let now = paths::now_secs();
        if crate::agents::agents().iter().any(|a| a.busy()) {
            last_busy = now;
        }
        if std::time::Instant::now() < next_look {
            continue;
        }
        next_look = std::time::Instant::now() + LOOK;
        flush_in(&knowledge());
        if paths::skills_cleanup_on() {
            let mut exempt = crate::routines::referenced_skills();
            exempt.extend(crate::server_agents::referenced_skills());
            check_in_with(&knowledge(), now, now - last_busy, &exempt);
        }
    }
}

/// Keep (pin): the cleanup never touches this skill again, and a stale one is active.
pub fn keep(key: &str) -> Value {
    keep_in(&knowledge(), key)
}

fn keep_in(know: &Path, key: &str) -> Value {
    change(know, |rec| match rec.skills.get_mut(key) {
        Some(it) => {
            it.pinned = true;
            if it.state == SkillState::Stale {
                it.state = SkillState::Active;
            }
            json!({"ok": true})
        }
        None => json!({"ok": false, "error": "That skill is not in the record."}),
    })
}

/// Restore: an archived skill goes back into the library (`rbx learn restore`, recorded as the user's), pinned so
/// the cleanup does not put it away again, and counted as used now.
pub fn restore(key: &str) -> Value {
    restore_in(&knowledge(), key, paths::now_secs())
}

fn restore_in(know: &Path, key: &str, now: f64) -> Value {
    let it = {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let rec = load_in(know);
        let Some(it) = rec.skills.get(key).filter(|i| i.state == SkillState::Archived && !i.archived_to.is_empty()).cloned() else {
            return json!({"ok": false, "error": "That skill is not put away."});
        };
        it
    };
    let away = know.join(it.archived_to.replace('/', std::path::MAIN_SEPARATOR_STR));
    let args: Vec<String> = ["learn", "restore", &away.to_string_lossy(), "--by", "user", "--json"].iter().map(|s| s.to_string()).collect();
    let Some(back) = learn_cli(&args).filter(|v| v["ok"] == true).and_then(|v| v["path"].as_str().and_then(|p| key_of(know, Path::new(p)))) else {
        return json!({"ok": false, "error": "The skill could not be put back."});
    };
    {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut rec = load_in(know);
        rec.skills.remove(key);
        rec.skills.insert(back.clone(), Item { state: SkillState::Active, pinned: true, last_used: now, archived_to: String::new(), archived_at: 0.0, ..it });
        save_in(know, &rec);
    }
    json!({"ok": true, "key": back, "path": know.join(back.replace('/', std::path::MAIN_SEPARATOR_STR))})
}

/// Settings › Knowledge › Skills cleanup: `{on, active, stale, archived, items}` for the skills Fridae made (the
/// reviewer or an AI), each item `{key, name, category, state, made_by, made_at, uses, last_used, pinned, path,
/// chat}`, the stale and archived first.
pub fn summary() -> Value {
    let mut v = summary_in(&knowledge());
    v["on"] = json!(paths::skills_cleanup_on());
    // the chat each was made in, by its name while the chat is still there
    for it in v["items"].as_array_mut().into_iter().flatten() {
        let name = it["chat"].as_str().filter(|c| !c.is_empty()).and_then(crate::agents::get).map(|a| a.name());
        it["chat_name"] = json!(name.unwrap_or_default());
    }
    v
}

fn summary_in(know: &Path) -> Value {
    let rec = load_in(know);
    let made = made_from_ledger(know);
    let chats = chats_from_ledger(know);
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
        let dir = know.join(here.replace('/', std::path::MAIN_SEPARATOR_STR));
        if it.state != SkillState::Archived && !dir.join("SKILL.md").is_file() {
            continue; // gone (undone, moved by hand): nothing to show or count
        }
        match it.state {
            SkillState::Active => active += 1,
            SkillState::Stale => stale += 1,
            SkillState::Archived => archived += 1,
        }
        let parts: Vec<&str> = key.split('/').collect();
        let category = if parts.len() >= 3 && parts[parts.len() - 2] == crate::categories::SKILLS { parts[0] } else { "" };
        items.push(json!({"key": key, "name": parts.last().copied().unwrap_or(""), "category": category,
                          "state": it.state.as_str(), "made_by": by, "made_at": at, "uses": it.uses,
                          "last_used": it.last_used, "archived_at": it.archived_at, "pinned": it.pinned, "path": dir.join("SKILL.md"),
                          "chat": chats.get(key).cloned().unwrap_or_default(),
                          "successes": it.successes, "failures": it.failures, "last_outcome": it.last_outcome,
                          "last_failure_at": it.last_failure_at, "needs_refinement": needs_refinement(&it)}));
    }
    let rank = |v: &Value| match v["state"].as_str() { Some("stale") => 0, Some("archived") => 1, _ => 2 };
    items.sort_by_key(rank);
    json!({"active": active, "stale": stale, "archived": archived, "items": items})
}

/// The chat each skill was made in (its first `create` line's `chat`).
fn chats_from_ledger(know: &Path) -> HashMap<String, String> {
    let text = std::fs::read_to_string(know.join(LEARN_DIR).join("ledger.jsonl")).unwrap_or_default();
    let mut out = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["kind"] != "skill" || v["action"] != "create" {
            continue;
        }
        if let (Some(path), Some(chat)) = (v["path"].as_str(), v["chat"].as_str()) {
            if let Some(key) = key_of(know, Path::new(path)) {
                out.entry(key).or_insert_with(|| chat.to_string());
            }
        }
    }
    out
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
