//! Read legacy skill records and restore archived skills on request.

use std::path::MAIN_SEPARATOR_STR;

use serde::{Deserialize, Serialize};

use crate::prelude::*;

const FILE: &str = "skills.json";
const LEARN_DIR: &str = ".fridae-learning";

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

fn made_by_of(by: &str) -> String {
    if by.starts_with("ai:") || by == "ai" { "ai".into() } else { by.to_string() }
}

fn key_path(know: &Path, key: &str) -> PathBuf { know.join(key.replace('/', MAIN_SEPARATOR_STR)) }

pub(crate) fn key_of(know: &Path, path: &Path) -> Option<String> {
    let dir = if path.file_name().is_some_and(|n| n == "SKILL.md") { path.parent()? } else { path };
    let rel: PathBuf = match dir.strip_prefix(know) {
        Ok(r) => r.to_path_buf(),
        Err(_) => {
            let (k, d) = (know.canonicalize().ok()?, dir.parent()?.canonicalize().ok()?.join(dir.file_name()?));
            d.strip_prefix(&k).ok()?.to_path_buf()
        }
    };
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().shown()).collect();
    (!parts.is_empty() && parts.iter().all(|p| !p.is_empty() && p != "..")).then(|| parts.join("/"))
}

fn scan_ledger_creates(know: &Path, skill_only: bool, mut visit: impl FnMut(String, &Value)) {
    let text = fs::read_to_string(know.join(LEARN_DIR).join("ledger.jsonl")).unwrap_or_default();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["action"] != "create" || (skill_only && v["kind"] != "skill") { continue; }
        if let Some(path) = v.str("path")
            && let Some(key) = key_of(know, Path::new(path))
        {
            visit(key, &v);
        }
    }
}

fn made_and_chats_from_ledger(know: &Path) -> (HashMap<String, (String, f64)>, HashMap<String, String>) {
    let (mut made, mut chats) = (HashMap::new(), HashMap::new());
    scan_ledger_creates(know, true, |key, v| {
        if let Some(by) = v.str("by") {
            made.entry(key.clone()).or_insert_with(|| (made_by_of(by), v.float("at")));
        }
        if let Some(chat) = v.str("chat") {
            chats.entry(key).or_insert_with(|| chat.to_string());
        }
    });
    (made, chats)
}

pub(crate) fn learned_in(know: &Path) -> (HashMap<String, String>, BTreeMap<String, Item>) {
    let mut made = HashMap::new();
    scan_ledger_creates(know, false, |key, v| {
        if let Some(by) = v.str("by") {
            made.entry(key).or_insert_with(|| made_by_of(by));
        }
    });
    (made, load_in(know).skills)
}

pub(crate) fn learned_files(know: &Path) -> [PathBuf; 2] {
    [know.join(LEARN_DIR).join("ledger.jsonl"), file_in(know)]
}

pub(crate) fn knowledge() -> PathBuf { crate::categories::knowledge(&paths::PATHS.home) }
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
    let _one = lock(&WRITING);
    let mut rec = load_in(know);
    let out = f(&mut rec);
    save_in(know, &rec);
    out
}

pub fn stale_keys() -> HashSet<String> {
    load_in(&knowledge()).skills.into_iter().filter(|(_, i)| i.state == SkillState::Stale).map(|(k, _)| k).collect()
}

pub fn key_for_dir(dir: &str) -> Option<String> { key_of(&knowledge(), Path::new(dir)) }

fn learn_cli(args: &[String]) -> Option<Value> {
    #[cfg(test)]
    if let Some(v) = MOVER.with(|m| m.borrow().as_ref().map(|f| f(args))) { return v; }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (out, _, ok) = crate::signin::run_limited(paths::cli(&args), secs(30))?;
    ok.then(|| parse_json(out.trim())).flatten()
}

fn learn_move(know: &Path, args: &[&str]) -> Option<String> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    learn_cli(&owned).filter(|v| v["ok"] == true)?.get("path")?.as_str().and_then(|p| key_of(know, Path::new(p)))
}

#[cfg(test)]
thread_local! {
    static MOVER: std::cell::RefCell<Option<Box<dyn Fn(&[String]) -> Option<Value>>>> = const { std::cell::RefCell::new(None) };
}

pub fn keep(key: &str) -> Value { keep_in(&knowledge(), key) }

fn keep_in(know: &Path, key: &str) -> Value {
    change(know, |rec| match rec.skills.get_mut(key) {
        Some(it) => {
            it.pinned = true;
            if it.state == SkillState::Stale { it.state = SkillState::Active; }
            json!({"ok": true})
        }
        None => err_json("That skill is not in the record."),
    })
}

pub fn restore(key: &str) -> Value { restore_in(&knowledge(), key, paths::now_secs()) }

fn restore_in(know: &Path, key: &str, now: f64) -> Value {
    let it = {
        let _one = lock(&WRITING);
        let Some(it) = load_in(know).skills.get(key)
            .filter(|i| i.state == SkillState::Archived && !i.archived_to.is_empty()).cloned()
        else { return err_json("That skill is not put away."); };
        it
    };
    let away = key_path(know, &it.archived_to).shown();
    let Some(back) = learn_move(know, &["learn", "restore", &away, "--by", "user", "--json"]) else {
        return err_json("The skill could not be put back.");
    };
    change(know, |rec| {
        rec.skills.remove(key);
        rec.skills.insert(back.clone(), Item { state: SkillState::Active, pinned: true, last_used: now, archived_to: String::new(), archived_at: 0.0, ..it });
    });
    json!({"ok": true, "key": back, "path": key_path(know, &back)})
}

pub fn summary() -> Value {
    let mut v = summary_in(&knowledge());
    for it in v["items"].as_array_mut().into_iter().flatten() {
        let name = it.str("chat").nonempty().and_then(agents::get).map(|a| a.name());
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
            "last_failure_at": it.last_failure_at,
        }));
    }
    items.sort_by_key(|v| match v.str("state") { Some("stale") => 0, Some("archived") => 1, _ => 2 });
    json!({"active": active, "stale": stale, "archived": archived, "items": items})
}

#[test]
fn legacy_archives_remain_restorable_without_running_cleanup() {
    let know = std::env::temp_dir().join(format!("restore-{}", paths::random_hex(2)));
    fs::create_dir_all(know.join(LEARN_DIR)).unwrap();
    let key = "UI/Skills/menu";
    let away = "UI/Skills/.archive/menu";
    let mut rec = Record::default();
    rec.skills.insert(key.into(), Item {
        state: SkillState::Archived, archived_to: away.into(), made_by: "reviewer".into(), ..Item::default()
    });
    assert!(save_in(&know, &rec));
    assert_eq!(summary_in(&know)["archived"], 1);
    MOVER.with(|m| *m.borrow_mut() = Some(Box::new(|_| None)));
    assert_eq!(restore_in(&know, key, 1.0)["ok"], false);
    assert_eq!(load_in(&know), rec);
    let dest = know.join(key);
    let src = know.join(away);
    MOVER.with(|m| *m.borrow_mut() = Some(Box::new(move |args| {
        assert_eq!(&args[..2], ["learn", "restore"]);
        assert_eq!(Path::new(&args[2]), src);
        Some(json!({"ok": true, "path": dest}))
    })));
    assert_eq!(restore_in(&know, key, 2.0)["ok"], true);
    assert_eq!(load_in(&know).skills[key].state, SkillState::Active);
    assert_eq!(restore_in(&know, key, 3.0)["ok"], false);
    MOVER.with(|m| *m.borrow_mut() = None);
    fs::remove_dir_all(know).unwrap();
}
