//! Multi-account Social Connections (YouTube, Instagram, TikTok), Scheduled Video Publishing,
//! and Social Stats for Fridae Shorts.
//!
//! Credentials live in `<private>/shorts-connections.json` (0600 atomic write, listed in
//! `paths::app_secrets()`), never returned raw to UI/tools, and automatically injected as
//! `FRIDAE_SHORTS_CONNECTIONS_FILE` into every chat/agent's `rbxkit` MCP server so agents start
//! authenticated with zero setup.
use crate::{
    agents::{self, BUS},
    paths::{self, Start},
    promo,
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

// A removed account should leave no refresh credentials on disk. Retain the
// one undo opportunity per store in memory for the same interval as the UI.
struct Undo {
    path: PathBuf,
    removed_at: std::time::Instant,
    entry: Value,
}
static RECENT: Mutex<Vec<Undo>> = Mutex::new(Vec::new());
const UNDO_TTL: Duration = Duration::from_secs(8);

fn remember_removed(path: &Path, entry: Value) {
    let removed_at = std::time::Instant::now();
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    recent.retain(|item| item.path != path && item.removed_at.elapsed() < UNDO_TTL);
    recent.push(Undo { path: path.into(), removed_at, entry });
    thread::spawn(|| {
        thread::sleep(UNDO_TTL);
        RECENT.lock().unwrap_or_else(|e| e.into_inner())
            .retain(|item| item.removed_at.elapsed() < UNDO_TTL);
    });
}

static CONN_LOCK: Mutex<()> = Mutex::new(());
static SCHED_LOCK: Mutex<()> = Mutex::new(());
static DUE_RUNNING: AtomicBool = AtomicBool::new(false);
static DUE_PENDING: AtomicBool = AtomicBool::new(false);

pub const PLATFORMS: [&str; 3] = ["youtube", "instagram", "tiktok"];

pub fn connections_file() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("shorts-conns").join("shorts-connections.json");
    #[allow(unreachable_code)]
    paths::private_dir().join("shorts-connections.json")
}

pub fn schedules_file() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("shorts-sched").join("schedules.json");
    #[allow(unreachable_code)]
    paths::work("shorts").join("schedules.json")
}

pub fn stats_file() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("shorts-stats").join("stats.json");
    #[allow(unreachable_code)]
    paths::work("shorts").join("stats.json")
}

fn cards_dir() -> PathBuf {
    paths::work("promo-cards")
}

/// Cross-process advisory lock beside `target` (shared with `python/rbxpromo/publish.py`) so Rust
/// and short-lived Python workers never clobber concurrent read-modify-write commits.
fn with_file_lock<T>(target: &Path, f: impl FnOnce() -> T) -> T {
    let lock_path = PathBuf::from(format!("{}.lock", target.display()));
    if let Some(parent) = lock_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock_path).ok();
    #[cfg(unix)]
    if let Some(ref lf) = file {
        use std::os::unix::io::AsRawFd;
        unsafe {
            let _ = libc::flock(lf.as_raw_fd(), libc::LOCK_EX);
        }
    }
    let out = f();
    #[cfg(unix)]
    if let Some(ref lf) = file {
        use std::os::unix::io::AsRawFd;
        unsafe {
            let _ = libc::flock(lf.as_raw_fd(), libc::LOCK_UN);
        }
    }
    out
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn secs_to_iso(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn now_iso() -> String {
    secs_to_iso(now_secs())
}

/// Strictly parse an ISO-8601 timestamp with UTC or numeric timezone offset into Unix seconds.
/// Never slices raw UTF-8 byte offsets without ASCII bounds checks.
pub(crate) fn iso_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    if !s.is_ascii() || s.len() < 16 {
        return None;
    }
    let b = s.as_bytes();
    if b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') || b.get(10) != Some(&b'T') || b.get(13) != Some(&b':') {
        return None;
    }
    let num = |a: usize, e: usize| s.get(a..e)?.parse::<i64>().ok();
    let (y, mo, d, h, mi) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?);
    let (sec, tail) = if b.get(16) == Some(&b':') {
        (num(17, 19)?, s.get(19..)?)
    } else {
        (0, s.get(16..)?)
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || !(0..=23).contains(&h) || !(0..=59).contains(&mi) || !(0..=59).contains(&sec) {
        return None;
    }
    // Optional fractional seconds before zone
    let zone = if let Some(after_dot) = tail.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        &after_dot[digits..]
    } else {
        tail
    };
    let offset = match zone {
        "Z" | "z" => 0,
        z if z.starts_with('+') || z.starts_with('-') => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let rest = &z[1..];
            let (zh, zm) = if rest.len() == 5 && rest.as_bytes()[2] == b':' {
                (rest[0..2].parse::<i64>().ok()?, rest[3..5].parse::<i64>().ok()?)
            } else if rest.len() == 4 {
                (rest[0..2].parse::<i64>().ok()?, rest[2..4].parse::<i64>().ok()?)
            } else {
                return None;
            };
            if !(0..=23).contains(&zh) || !(0..=59).contains(&zm) {
                return None;
            }
            (zh * 3600 + zm * 60) * sign
        }
        _ => return None,
    };
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

fn parse_publish_at_utc(raw: &str) -> Option<String> {
    iso_secs(raw).map(secs_to_iso)
}

fn platform_meta(id: &str) -> (&'static str, &'static str, &'static str, &'static str, &'static [&'static str]) {
    match id {
        "youtube" => (
            "YouTube",
            "native_api",
            "Native scheduled publishing (publishAt)",
            "Uploads privately via YouTube Data API v3 with status.publishAt so YouTube publishes automatically even when your computer is off.",
            &["youtube.upload", "youtube.readonly"],
        ),
        "instagram" => (
            "Instagram",
            "fridae_scheduler",
            "Scheduled via Fridae Server (Reels Graph API)",
            "Instagram Graph API has no native future timestamp; Fridae's always-on scheduler creates the Reel container and publishes on schedule.",
            &["instagram_content_publish", "instagram_basic"],
        ),
        _ => (
            "TikTok",
            "fridae_scheduler_or_inbox",
            "Fridae Server schedule or TikTok Inbox Draft",
            "TikTok Content Posting API has no native publish_at; Fridae schedules Direct Post (audited apps) or pushes a draft to your TikTok mobile inbox.",
            &["video.upload", "video.publish"],
        ),
    }
}

fn platform_list() -> Vec<Value> {
    PLATFORMS.iter().map(|&p| json!({"id": p, "name": platform_meta(p).0})).collect()
}

fn normalize_handle(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let prefixed = if trimmed.starts_with('@') { trimmed.to_string() } else { format!("@{trimmed}") };
    prefixed.chars().take(80).collect()
}

struct ConnStore {
    accounts: Vec<Map<String, Value>>,
    deleted: Vec<Value>,
}

fn read_conn_store(path: &Path) -> ConnStore {
    let Some(val) = fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
        return ConnStore { accounts: Vec::new(), deleted: Vec::new() };
    };
    let deleted = val["deleted"].as_array().cloned().unwrap_or_default();
    if let Some(arr) = val["accounts"].as_array() {
        let mut accounts = Vec::new();
        for item in arr {
            if let Some(mut obj) = item.as_object().cloned() {
                let plat = obj.get("platform").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
                if !PLATFORMS.contains(&plat.as_str()) {
                    continue;
                }
                obj.insert("platform".into(), json!(plat));
                if obj.get("id").and_then(Value::as_str).is_none_or(|s| s.trim().is_empty()) {
                    obj.insert("id".into(), json!(plat));
                }
                accounts.push(obj);
            }
        }
        return ConnStore { accounts, deleted };
    }
    // Migrate legacy single-account `{"platforms": {"youtube": {...}}}` format seamlessly.
    let mut accounts = Vec::new();
    if let Some(map) = val["platforms"].as_object() {
        for &pid in &PLATFORMS {
            if let Some(mut obj) = map.get(pid).and_then(Value::as_object).cloned() {
                let has_any = obj.get("connected").and_then(Value::as_bool).unwrap_or(false)
                    || obj.get("handle").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
                    || obj.get("access_token").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
                if !has_any {
                    continue;
                }
                obj.insert("id".into(), json!(pid));
                obj.insert("platform".into(), json!(pid));
                accounts.push(obj);
            }
        }
    }
    ConnStore { accounts, deleted }
}

fn write_conn_store(path: &Path, store: &ConnStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create private folder: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let accounts: Vec<Value> = store.accounts.iter().cloned().map(Value::Object).collect();
    let deleted: Vec<Value> = store.deleted.iter().take(20).cloned().collect();
    let bytes = serde_json::to_vec_pretty(&json!({"accounts": accounts, "deleted": deleted})).map_err(|e| e.to_string())?;
    // private=true creates the temp file atomically with mode 0600 before writing any secret bytes.
    paths::write_atomic_file(path, &bytes, true).map_err(|e| format!("Could not save connections: {e}"))
}

fn account_has_token(rec: &Map<String, Value>) -> bool {
    rec.get("access_token").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty())
}

fn account_ready(rec: &Map<String, Value>) -> bool {
    rec.get("connected").and_then(Value::as_bool).unwrap_or(false)
        && !rec.get("expired").and_then(Value::as_bool).unwrap_or(false)
        && account_has_token(rec)
}

fn public_account(rec: &Map<String, Value>) -> Value {
    let pid = rec.get("platform").and_then(Value::as_str).unwrap_or("youtube");
    let (name, mode, label, note, scopes) = platform_meta(pid);
    let id = rec.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(pid);
    let connected = rec.get("connected").and_then(Value::as_bool).unwrap_or(false);
    let expired = rec.get("expired").and_then(Value::as_bool).unwrap_or(false);
    let handle = rec.get("handle").and_then(Value::as_str).unwrap_or("");
    let account_name = rec.get("account_name").and_then(Value::as_str).unwrap_or("");
    let last_checked = rec.get("last_checked").and_then(Value::as_str).unwrap_or("");
    let has_token = account_has_token(rec);
    json!({
        "id": id,
        "platform": pid,
        "name": name,
        "connected": connected,
        "expired": expired,
        "handle": handle,
        "account_name": account_name,
        "schedule_mode": mode,
        "schedule_label": label,
        "schedule_note": note,
        "scopes": scopes,
        "last_checked": last_checked,
        "has_token": has_token,
        "agent_access": if connected && !expired && has_token { "All chats & agents authenticated" } else { "Connect once to enable in every chat" },
    })
}

pub(crate) fn list_connections_in(path: &Path) -> Vec<Value> {
    with_file_lock(path, || read_conn_store(path).accounts.iter().map(public_account).collect())
}

fn apply_account_fields(rec: &mut Map<String, Value>, body: &Value, is_new: bool) {
    let new_token = body["access_token"].as_str().map(str::trim).filter(|s| !s.is_empty());
    if let Some(tok) = new_token {
        rec.insert("access_token".into(), json!(tok));
        rec.insert("connected".into(), json!(true));
        rec.insert("expired".into(), json!(false));
    } else if is_new {
        rec.insert("connected".into(), json!(true));
        rec.insert("expired".into(), json!(false));
    }
    if let Some(h) = body["handle"].as_str().map(normalize_handle).filter(|s| !s.is_empty()) {
        if rec.get("account_name").and_then(Value::as_str).is_none_or(str::is_empty) {
            rec.insert("account_name".into(), json!(h.trim_start_matches('@')));
        }
        rec.insert("handle".into(), json!(h));
    }
    if let Some(an) = body["account_name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        rec.insert("account_name".into(), json!(an.chars().take(100).collect::<String>()));
    }
    if let Some(rtok) = body["refresh_token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        rec.insert("refresh_token".into(), json!(rtok));
    }
    if let Some(ig_id) = body["ig_user_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        rec.insert("ig_user_id".into(), json!(ig_id));
    }
    rec.insert("last_checked".into(), json!(now_iso()));
}

fn find_account_idx(accounts: &[Map<String, Value>], id: &str, plat: &str) -> Option<usize> {
    if !id.is_empty() {
        return accounts.iter().position(|a| a.get("id").and_then(Value::as_str) == Some(id));
    }
    if !plat.is_empty() {
        return accounts.iter().position(|a| a.get("platform").and_then(Value::as_str) == Some(plat));
    }
    None
}

pub(crate) fn post_connections_in(path: &Path, body: &Value) -> Value {
    with_file_lock(path, || post_connections_locked(path, body))
}

fn post_connections_locked(path: &Path, body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("connect").trim();
    let id = body["id"].as_str().unwrap_or("").trim();
    let plat = body["platform"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    let mut store = read_conn_store(path);

    let changed_id: Option<String>;
    match action {
        "restore" => {
            if id.is_empty() {
                return json!({"ok": false, "error": "Give an account id to restore."});
            }
            let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
            let Some(pos) = recent.iter().position(|d| d.path == path && d.removed_at.elapsed() < UNDO_TTL
                && d.entry["id"].as_str() == Some(id)) else {
                return json!({"ok": false, "error": "That account cannot be restored."});
            };
            let entry = &recent[pos].entry;
            let at = entry["at"].as_u64().unwrap_or(store.accounts.len() as u64) as usize;
            let Some(acct) = entry["account"].as_object().cloned() else {
                return json!({"ok": false, "error": "That account cannot be restored."});
            };
            let restored_id = acct.get("id").and_then(Value::as_str).unwrap_or(id).to_string();
            if store.accounts.iter().any(|a| a.get("id") == acct.get("id")
                || (a.contains_key("provider_id") && a.get("platform") == acct.get("platform")
                    && a.get("provider_id") == acct.get("provider_id"))) {
                return json!({"ok":false,"error":"That account has already been added."});
            }
            let insert_at = at.min(store.accounts.len());
            store.accounts.insert(insert_at, acct);
            if let Err(e) = write_conn_store(path, &store) {
                return json!({"ok": false, "error": e});
            }
            recent.remove(pos);
            changed_id = Some(restored_id);
        }
        "add" => {
            if !PLATFORMS.contains(&plat.as_str()) {
                return json!({"ok": false, "error": "Unknown platform. Choose youtube, instagram, or tiktok."});
            }
            let handle = body["handle"].as_str().map(normalize_handle).unwrap_or_default();
            if handle.is_empty() {
                return json!({"ok": false, "error": "Enter a handle for this account."});
            }
            let new_id = format!("{}-{}", &plat[..2], crate::remote_common::random_hex(4));
            let mut rec = Map::new();
            rec.insert("id".into(), json!(new_id));
            rec.insert("platform".into(), json!(plat));
            apply_account_fields(&mut rec, body, true);
            store.accounts.push(rec);
            if let Err(e) = write_conn_store(path, &store) {
                return json!({"ok": false, "error": e});
            }
            changed_id = Some(new_id);
        }
        "connect" | "update" => {
            if let Some(idx) = find_account_idx(&store.accounts, id, &plat) {
                let rec = &mut store.accounts[idx];
                if rec.contains_key("provider_id") {
                    return json!({"ok":false,"error":"Sign in again to change this account."});
                }
                apply_account_fields(rec, body, false);
                changed_id = rec.get("id").and_then(Value::as_str).map(str::to_string);
            } else {
                if !PLATFORMS.contains(&plat.as_str()) {
                    return json!({"ok": false, "error": "Unknown platform. Choose youtube, instagram, or tiktok."});
                }
                let new_id = if !id.is_empty() { id.to_string() } else { plat.clone() };
                let mut rec = Map::new();
                rec.insert("id".into(), json!(new_id));
                rec.insert("platform".into(), json!(plat));
                apply_account_fields(&mut rec, body, true);
                store.accounts.push(rec);
                changed_id = Some(new_id);
            }
            if let Err(e) = write_conn_store(path, &store) {
                return json!({"ok": false, "error": e});
            }
        }
        "disconnect" => {
            let Some(idx) = find_account_idx(&store.accounts, id, &plat) else {
                if !PLATFORMS.contains(&plat.as_str()) {
                    return json!({"ok": false, "error": "Account not found."});
                }
                let list: Vec<Value> = store.accounts.iter().map(public_account).collect();
                return json!({"ok": true, "connection": Value::Null, "connections": list, "platforms": platform_list()});
            };
            let rec = &mut store.accounts[idx];
            rec.insert("connected".into(), json!(false));
            rec.insert("expired".into(), json!(false));
            rec.remove("access_token");
            rec.remove("refresh_token");
            rec.insert("last_checked".into(), json!(now_iso()));
            changed_id = rec.get("id").and_then(Value::as_str).map(str::to_string);
            if let Err(e) = write_conn_store(path, &store) {
                return json!({"ok": false, "error": e});
            }
        }
        "remove" => {
            let Some(idx) = find_account_idx(&store.accounts, id, &plat) else {
                return json!({"ok": false, "error": "Account not found."});
            };
            let removed = store.accounts.remove(idx);
            let rid = removed.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            store.deleted.retain(|d| d["id"].as_str() != Some(rid.as_str()));

            if let Err(e) = write_conn_store(path, &store) {
                return json!({"ok": false, "error": e});
            }
            remember_removed(path, json!({"id": rid, "at": idx, "account": Value::Object(removed)}));
            changed_id = None;
        }
        "test" => {
            let ok = find_account_idx(&store.accounts, id, &plat).is_some_and(|idx| account_ready(&store.accounts[idx]));
            let list: Vec<Value> = store.accounts.iter().map(public_account).collect();
            return json!({"ok": ok, "connected": ok, "connections": list, "platforms": platform_list()});
        }
        _ => return json!({"ok": false, "error": format!("Unknown connection action '{action}'.")}),
    }
    let list: Vec<Value> = store.accounts.iter().map(public_account).collect();
    let one = changed_id
        .as_deref()
        .and_then(|cid| list.iter().find(|c| c["id"].as_str() == Some(cid)).cloned())
        .unwrap_or(Value::Null);
    json!({"ok": true, "connection": one, "connections": list, "platforms": platform_list()})
}

/// GET /api/shorts/connections
pub fn api_get_connections() -> Value {
    let _g = CONN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    json!({"ok": true, "connections": list_connections_in(&connections_file()), "platforms": platform_list()})
}

/// POST /api/shorts/connections
pub fn api_post_connections(body: &Value) -> Value {
    let res = {
        let _g = CONN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        post_connections_in(&connections_file(), body)
    };
    if res["ok"] == true {
        BUS.put("shorts_connections", json!({"platform": body["platform"].as_str().unwrap_or("")}));
    }
    res
}

// ------------------------------------------------------------------ schedules

fn normalize_schedule_item(mut item: Value) -> Value {
    let status = item["status"].as_str().unwrap_or("scheduled").to_string();
    let canonical = match status.as_str() {
        "queued" => "scheduled",
        "published" => "posted",
        other => other,
    };
    item["status"] = json!(canonical);
    if item.get("account").and_then(Value::as_str).is_none_or(str::is_empty) {
        let plat = item["platform"].as_str().unwrap_or("").to_string();
        item["account"] = json!(plat);
    }
    if item.get("posted_at").and_then(Value::as_str).is_none_or(str::is_empty)
        && let Some(pa) = item.get("published_at").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
    {
        item["posted_at"] = json!(pa);
    }
    item
}

fn read_schedules(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["items"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .map(normalize_schedule_item)
        .collect()
}

fn write_schedules(path: &Path, items: &[Value]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create shorts folder: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(&json!({"items": items})).map_err(|e| e.to_string())?;
    if !promo::write_atomic(path, &bytes) {
        return Err("Could not save schedule.".into());
    }
    Ok(())
}

fn resolve_card_video(cards_root: &Path, short_id: &str) -> String {
    if !promo::valid_id(short_id) {
        return String::new();
    }
    let p = cards_root.join(format!("{short_id}.json"));
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["video"].as_str().map(str::to_string))
        .unwrap_or_default()
}

pub(crate) fn post_schedule_in(sched_path: &Path, conn_path: &Path, cards_root: &Path, body: &Value) -> Value {
    with_file_lock(sched_path, || {
        with_file_lock(conn_path, || post_schedule_locked(sched_path, conn_path, cards_root, body))
    })
}

fn post_schedule_locked(sched_path: &Path, conn_path: &Path, cards_root: &Path, body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("schedule").trim();
    let mut items = read_schedules(sched_path);
    match action {
        "cancel" | "delete" => {
            let id = body["id"].as_str().unwrap_or("").trim();
            if !id.is_empty() {
                let Some(pos) = items.iter().position(|x| x["id"].as_str() == Some(id)) else {
                    return json!({"ok": false, "error": "Scheduled item not found."});
                };
                if items[pos]["status"].as_str() == Some("posted") {
                    return json!({"ok": false, "error": "Posts that are already live cannot be cancelled."});
                }
                items.remove(pos);
            } else {
                let short_id = body["short_id"].as_str().unwrap_or("").trim();
                if short_id.is_empty() {
                    return json!({"ok": false, "error": "Give a schedule id or short_id to cancel."});
                }
                let only: Option<HashSet<String>> = body["accounts"].as_array().map(|arr| {
                    arr.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
                });
                items.retain(|x| {
                    let same_short = x["short_id"].as_str() == Some(short_id);
                    let waiting = matches!(x["status"].as_str(), Some("scheduled" | "failed"));
                    let matches_acct = only.as_ref().is_none_or(|set| {
                        x["account"].as_str().is_some_and(|a| set.contains(a))
                    });
                    !(same_short && waiting && matches_acct)
                });
            }
            if let Err(e) = write_schedules(sched_path, &items) {
                return json!({"ok": false, "error": e});
            }
            json!({"ok": true, "items": items})
        }
        "retry" => {
            let id = body["id"].as_str().unwrap_or("").trim();
            let short_id = body["short_id"].as_str().unwrap_or("").trim();
            if id.is_empty() && short_id.is_empty() {
                return json!({"ok": false, "error": "Give a schedule id or short_id to retry."});
            }
            let store = read_conn_store(conn_path);
            let mut retried = 0usize;
            for item in &mut items {
                let matched = if !id.is_empty() {
                    item["id"].as_str() == Some(id)
                } else {
                    item["short_id"].as_str() == Some(short_id)
                };
                if !matched || item["status"].as_str() != Some("failed") {
                    continue;
                }
                let acct_id = item["account"].as_str().unwrap_or("");
                let plat = item["platform"].as_str().unwrap_or("");
                let Some(idx) = find_account_idx(&store.accounts, acct_id, plat) else {
                    return json!({"ok": false, "error": "Account is no longer connected. Reconnect it in Settings -> Connections."});
                };
                let conn = &store.accounts[idx];
                if !account_ready(conn) {
                    let handle = conn.get("handle").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(acct_id);
                    return json!({"ok": false, "error": format!("Reconnect {handle} in Settings -> Connections before retrying.")});
                }
                item["status"] = json!("posting");
                item["error"] = json!("");
                item["publish_at"] = json!(now_iso());
                retried += 1;
            }
            if retried == 0 {
                return json!({"ok": false, "error": "No failed post found to retry."});
            }
            if let Err(e) = write_schedules(sched_path, &items) {
                return json!({"ok": false, "error": e});
            }
            json!({"ok": true, "items": items})
        }
        "reschedule" => {
            let id = body["id"].as_str().unwrap_or("").trim();
            let Some(publish_at) = body["publish_at"].as_str().and_then(parse_publish_at_utc) else {
                return json!({"ok": false, "error": "publish_at must be an ISO-8601 date and time."});
            };
            let Some(item) = items.iter_mut().find(|x| x["id"].as_str() == Some(id)) else {
                return json!({"ok": false, "error": "Scheduled item not found."});
            };
            if item["status"].as_str() == Some("posted") {
                return json!({"ok": false, "error": "Posts that are already live cannot be rescheduled."});
            }
            item["publish_at"] = json!(publish_at);
            item["status"] = json!("scheduled");
            item["error"] = json!("");
            if let Some(cap) = body["caption"].as_str() {
                item["caption"] = json!(cap.trim().chars().take(2200).collect::<String>());
            }
            let updated = item.clone();
            if let Err(e) = write_schedules(sched_path, &items) {
                return json!({"ok": false, "error": e});
            }
            json!({"ok": true, "item": updated, "items": items})
        }
        "schedule" | "publish_now" => {
            let publish_at = if action == "publish_now" {
                now_iso()
            } else {
                let Some(utc) = body["publish_at"].as_str().and_then(parse_publish_at_utc) else {
                    return json!({"ok": false, "error": "Give publish_at as an ISO-8601 timestamp (e.g. 2026-12-18T17:00:00Z)."});
                };
                utc
            };
            let store = read_conn_store(conn_path);
            let mut target_accounts: Vec<&Map<String, Value>> = Vec::new();
            if let Some(arr) = body["accounts"].as_array() {
                let mut seen = HashSet::new();
                for raw_id in arr.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                    if !seen.insert(raw_id.to_string()) {
                        continue;
                    }
                    let Some(idx) = find_account_idx(&store.accounts, raw_id, "") else {
                        return json!({"ok": false, "error": format!("Account '{raw_id}' is not connected. Add it in Settings -> Connections.")});
                    };
                    let conn = &store.accounts[idx];
                    if !account_ready(conn) {
                        let who = conn.get("handle").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(raw_id);
                        return json!({"ok": false, "error": format!("Reconnect {who} in Settings -> Connections before scheduling.")});
                    }
                    target_accounts.push(conn);
                }
                if target_accounts.is_empty() {
                    return json!({"ok": false, "error": "Choose at least one connected account."});
                }
            } else {
                // Legacy single-platform caller support.
                let plat = body["platform"].as_str().unwrap_or("").trim().to_ascii_lowercase();
                if !PLATFORMS.contains(&plat.as_str()) {
                    return json!({"ok": false, "error": "Unknown platform. Choose youtube, instagram, or tiktok."});
                }
                let acct_id = body["account"].as_str().unwrap_or("").trim();
                let found = if !acct_id.is_empty() {
                    find_account_idx(&store.accounts, acct_id, "")
                } else {
                    store.accounts.iter().position(|a| {
                        a.get("platform").and_then(Value::as_str) == Some(plat.as_str()) && account_ready(a)
                    })
                };
                let Some(idx) = found else {
                    return json!({"ok": false, "error": format!("Connect {} in Settings -> Connections before scheduling.", platform_meta(&plat).0)});
                };
                let conn = &store.accounts[idx];
                if !account_ready(conn) {
                    return json!({"ok": false, "error": format!("Connect {} in Settings -> Connections before scheduling.", platform_meta(&plat).0)});
                }
                target_accounts.push(conn);
            }

            let short_id = body["short_id"].as_str().unwrap_or("").trim();
            let short_title = body["short_title"].as_str().or_else(|| body["title"].as_str()).unwrap_or("Untitled Short").trim();
            let title = body["title"].as_str().unwrap_or("").trim();
            let raw_video = body["video_path"].as_str().unwrap_or("").trim();
            let video_path = if !raw_video.is_empty() && !raw_video.starts_with("/media/promo/") {
                raw_video.to_string()
            } else if !short_id.is_empty() {
                resolve_card_video(cards_root, short_id)
            } else {
                String::new()
            };
            let video_url = body["video_url"].as_str().unwrap_or("").trim();
            let chat_id = body["chat_id"].as_str().unwrap_or("").trim();
            let caption: String = body["caption"].as_str().unwrap_or("").trim().chars().take(2200).collect();
            let tiktok_mode = if body["tiktok_mode"].as_str() == Some("direct") { "direct" } else { "inbox" };
            let status = if action == "publish_now" { "posting" } else { "scheduled" };

            let mut created = Vec::new();
            for conn in target_accounts {
                let plat = conn.get("platform").and_then(Value::as_str).unwrap_or("youtube");
                let acct_id = conn.get("id").and_then(Value::as_str).unwrap_or(plat);
                let handle = conn.get("handle").and_then(Value::as_str).unwrap_or("");
                let (_, mode, _, _, _) = platform_meta(plat);
                if !short_id.is_empty() {
                    items.retain(|x| {
                        !(x["short_id"].as_str() == Some(short_id)
                            && x["account"].as_str() == Some(acct_id)
                            && x["status"].as_str() != Some("posted"))
                    });
                }
                let mut item = json!({
                    "id": format!("sch-{}", crate::remote_common::random_hex(5)),
                    "short_id": short_id,
                    "short_title": short_title.chars().take(100).collect::<String>(),
                    "title": title.chars().take(100).collect::<String>(),
                    "video_path": video_path,
                    "video_url": video_url,
                    "chat_id": chat_id,
                    "platform": plat,
                    "account": acct_id,
                    "handle": handle,
                    "publish_at": publish_at,
                    "mode": mode,
                    "status": status,
                    "caption": caption,
                    "created_at": now_iso(),
                    "remote_id": "",
                    "error": "",
                });
                if plat == "tiktok" {
                    item["tiktok_mode"] = json!(tiktok_mode);
                }
                items.insert(0, item.clone());
                created.push(item);
            }
            if let Err(e) = write_schedules(sched_path, &items) {
                return json!({"ok": false, "error": e});
            }
            let has_youtube = created.iter().any(|c| c["platform"].as_str() == Some("youtube"));
            let first = created.into_iter().next().unwrap_or(Value::Null);
            json!({"ok": true, "item": first, "items": items, "has_youtube": has_youtube})
        }
        _ => json!({"ok": false, "error": format!("Unknown schedule action '{action}'.")}),
    }
}

/// Remove waiting (`status != "posted"`) schedule rows for a deleted short, returning them for restore.
pub(crate) fn cancel_waiting_for_short_in(sched_path: &Path, short_id: &str) -> Vec<Value> {
    with_file_lock(sched_path, || {
        let items = read_schedules(sched_path);
        let mut removed = Vec::new();
        let mut kept = Vec::new();
        for item in items {
            if item["short_id"].as_str() == Some(short_id) && item["status"].as_str() != Some("posted") {
                removed.push(item);
            } else {
                kept.push(item);
            }
        }
        if !removed.is_empty() {
            let _ = write_schedules(sched_path, &kept);
        }
        removed
    })
}

pub(crate) fn restore_waiting_rows_in(sched_path: &Path, rows: Vec<Value>) -> usize {
    if rows.is_empty() {
        return 0;
    }
    with_file_lock(sched_path, || {
        let mut items = read_schedules(sched_path);
        let mut existing: HashSet<String> = items.iter().filter_map(|x| x["id"].as_str().map(str::to_string)).collect();
        let mut added = 0;
        for row in rows {
            let id = row["id"].as_str().unwrap_or("").to_string();
            if !id.is_empty() && existing.insert(id) {
                items.push(normalize_schedule_item(row));
                added += 1;
            }
        }
        if added > 0 {
            let _ = write_schedules(sched_path, &items);
        }
        added
    })
}

pub fn cancel_waiting_for_short(short_id: &str) -> Vec<Value> {
    let removed = {
        let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        cancel_waiting_for_short_in(&schedules_file(), short_id)
    };
    if !removed.is_empty() {
        BUS.put("shorts_schedule", json!({"action": "cancel", "short_id": short_id}));
    }
    removed
}

pub fn restore_waiting_rows(rows: Vec<Value>) {
    let added = {
        let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        restore_waiting_rows_in(&schedules_file(), rows)
    };
    if added > 0 {
        BUS.put("shorts_schedule", json!({"action": "restore"}));
    }
}

/// GET /api/shorts/schedule?chat=<id>
pub fn api_get_schedule(chat_id: &str) -> Value {
    let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut items = with_file_lock(&schedules_file(), || read_schedules(&schedules_file()));
    let filter = chat_id.trim();
    if !filter.is_empty() {
        items.retain(|x| x["chat_id"].as_str() == Some(filter));
    }
    json!({"ok": true, "items": items})
}

/// POST /api/shorts/schedule
pub fn api_post_schedule(body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("schedule").trim();
    let res = {
        let _sc = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _cn = CONN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        post_schedule_in(&schedules_file(), &connections_file(), &cards_dir(), body)
    };
    if res["ok"] == true {
        BUS.put("shorts_schedule", json!({"action": action}));
        if matches!(action, "publish_now" | "retry") || (action == "schedule" && res["has_youtube"] == true) {
            spawn_run_due();
        }
    }
    res
}

// ------------------------------------------------------------------ stats

fn read_stats_file(path: &Path) -> (i64, Vec<Value>) {
    let Some(v) = fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
        return (0, Vec::new());
    };
    let checked = v["checked"].as_i64().unwrap_or(0);
    let records = v["records"].as_array().cloned().unwrap_or_default();
    (checked, records)
}

fn write_stats_file(path: &Path, checked: i64, records: &[Value]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create shorts folder: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(&json!({"checked": checked, "records": records})).map_err(|e| e.to_string())?;
    if !promo::write_atomic(path, &bytes) {
        return Err("Could not save stats.".into());
    }
    Ok(())
}

pub(crate) fn stats_in(stats_path: &Path, sched_path: &Path, since: f64, stamp_checked: bool) -> Value {
    with_file_lock(stats_path, || {
        let (mut checked, mut records) = read_stats_file(stats_path);
        let schedules = with_file_lock(sched_path, || read_schedules(sched_path));
        let mut covered: HashSet<(String, String)> = HashSet::new();
        for r in &records {
            if let (Some(a), Some(s)) = (r["account"].as_str(), r["short"].as_str()) {
                covered.insert((a.to_string(), s.to_string()));
            }
        }
        let mut changed = false;
        for item in schedules {
            if item["status"].as_str() != Some("posted") {
                continue;
            }
            let account = item["account"].as_str().unwrap_or("").trim();
            let short = item["short_id"].as_str().unwrap_or("").trim();
            if account.is_empty() || short.is_empty() || !covered.insert((account.to_string(), short.to_string())) {
                continue;
            }
            let t = item["posted_at"]
                .as_str()
                .and_then(iso_secs)
                .or_else(|| item["publish_at"].as_str().and_then(iso_secs))
                .unwrap_or_else(now_secs);
            let st = &item["stats"];
            records.push(json!({
                "t": t,
                "account": account,
                "short": short,
                "views": st["views"].as_i64().unwrap_or(0),
                "likes": st["likes"].as_i64().unwrap_or(0),
                "comments": st["comments"].as_i64().unwrap_or(0),
                "shares": st["shares"].as_i64().unwrap_or(0),
                "posts": 1,
            }));
            changed = true;
        }
        if stamp_checked {
            checked = now_secs();
            changed = true;
        }
        if changed {
            let _ = write_stats_file(stats_path, checked, &records);
        }
        let filtered: Vec<Value> = if since > 0.0 {
            records.into_iter().filter(|r| r["t"].as_f64().unwrap_or(0.0) >= since).collect()
        } else {
            records
        };
        json!({"ok": true, "checked": checked, "records": filtered})
    })
}

/// GET/POST /api/shorts/stats {since?, refresh?}
pub fn api_stats(body: &Value) -> Value {
    let since = body["since"].as_f64().unwrap_or(0.0);
    let refresh = body["refresh"].as_bool().unwrap_or(false);
    let mut stamp = false;
    if refresh {
        let has_live_remote = {
            let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            with_file_lock(&schedules_file(), || read_schedules(&schedules_file())).iter().any(|x| {
                x["status"].as_str() == Some("posted")
                    && x["remote_id"].as_str().is_some_and(|r| !r.trim().is_empty())
            })
        };
        if has_live_remote {
            let mut cmd = paths::cli(&["promo", "refresh-stats"]);
            cmd.env("FRIDAE_SHORTS_CONNECTIONS_FILE", connections_file());
            match cmd.run_output() {
                Ok(out) if out.status.success() => match serde_json::from_slice::<Value>(&out.stdout) {
                    Ok(v) if v["ok"] == true => {
                        if v["expired_accounts"].as_array().is_some_and(|a| !a.is_empty()) {
                            BUS.put("shorts_connections", json!({"action": "expired"}));
                        }
                        if v["updated"].as_u64().unwrap_or(0) > 0 {
                            BUS.put("shorts_schedule", json!({"action": "stats"}));
                        }
                    }
                    _ => return json!({"ok": false, "error": "Could not parse refreshed social stats."}),
                },
                _ => return json!({"ok": false, "error": "Could not refresh social stats."}),
            }
        } else {
            stamp = true;
        }
    }
    let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    stats_in(&stats_file(), &schedules_file(), since, stamp)
}

// ------------------------------------------------------------------ background publisher

pub(crate) fn has_work_due(items: &[Value], now: i64) -> bool {
    items.iter().any(|x| match x["status"].as_str() {
        Some("posting") => true,
        Some("scheduled") => {
            let yt_pending = x["platform"].as_str() == Some("youtube")
                && x["remote_id"].as_str().is_none_or(|r| r.trim().is_empty());
            yt_pending || x["publish_at"].as_str().and_then(iso_secs).is_some_and(|ts| ts <= now)
        }
        _ => false,
    })
}

fn run_due_once() {
    if DUE_RUNNING.swap(true, Ordering::SeqCst) {
        DUE_PENDING.store(true, Ordering::SeqCst);
        return;
    }
    let _reset = paths::Lowers(&DUE_RUNNING);
    loop {
        DUE_PENDING.store(false, Ordering::SeqCst);
        if !crate::extensions::publishing(){break;}
        let mut cmd = paths::cli(&["promo", "run-due"]);
        cmd.env("FRIDAE_SHORTS_CONNECTIONS_FILE", connections_file());
        if let Ok(out) = cmd.run_output()
            && out.status.success()
            && let Ok(v) = serde_json::from_slice::<Value>(&out.stdout)
        {
            if v["ran"].as_array().is_some_and(|a| !a.is_empty()) {
                BUS.put("shorts_schedule", json!({"ran": v["ran"]}));
            }
            if v["expired_accounts"].as_array().is_some_and(|a| !a.is_empty()) {
                BUS.put("shorts_connections", json!({"action": "expired"}));
            }
        }
        if !DUE_PENDING.swap(false, Ordering::SeqCst) {
            break;
        }
    }
}

fn spawn_run_due() {
    #[cfg(not(test))]
    thread::spawn(run_due_once);
}

/// Background watcher that checks due/posting schedules every 30s and runs `rbx promo run-due`.
/// Stops cleanly on app shutdown.
pub fn watch() {
    thread::spawn(|| {
        while !agents::shutting() {
            let due = crate::extensions::job("shorts", "publish") && crate::extensions::publishing() && {
                let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let items = with_file_lock(&schedules_file(), || read_schedules(&schedules_file()));
                has_work_due(&items, now_secs())
            };
            if due {
                run_due_once();
            }
            for _ in 0..30 {
                if agents::shutting() {
                    return;
                }
                thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_never_expose_raw_tokens_and_support_multi_account_crud_and_restore() {
        let dir = paths::test_dir("sc-multi");
        let _ = fs::remove_dir_all(&dir);
        let cf = dir.join("shorts-connections.json");

        assert!(list_connections_in(&cf).is_empty());

        let yt1 = post_connections_in(&cf, &json!({
            "action": "add",
            "platform": "youtube",
            "handle": "fieldnotes",
            "account_name": "Field Notes",
            "access_token": "ya29.secret-one"
        }));
        assert_eq!(yt1["ok"], true, "{yt1}");
        let id1 = yt1["connection"]["id"].as_str().unwrap().to_string();
        assert_eq!(yt1["connection"]["handle"], "@fieldnotes");
        assert_eq!(yt1["connection"]["has_token"], true);
        assert_eq!(yt1["connection"]["expired"], false);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cf).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "connections file must be 0600");
        }

        let yt2 = post_connections_in(&cf, &json!({
            "action": "add",
            "platform": "youtube",
            "handle": "@slowatlas",
            "access_token": "ya29.secret-two"
        }));
        assert_eq!(yt2["ok"], true);
        let id2 = yt2["connection"]["id"].as_str().unwrap().to_string();
        assert_ne!(id1, id2);
        assert_eq!(yt2["connections"].as_array().unwrap().len(), 2);

        let serialized = serde_json::to_string(&yt2).unwrap();
        assert!(!serialized.contains("ya29.secret-one") && !serialized.contains("ya29.secret-two"));

        // Disconnect clears token and keeps account row; handle-only update does NOT reconnect it
        let d = post_connections_in(&cf, &json!({"action": "disconnect", "id": id1, "platform": "youtube"}));
        assert_eq!(d["ok"], true);
        assert_eq!(d["connection"]["connected"], false);
        assert_eq!(d["connection"]["has_token"], false);

        let handle_only = post_connections_in(&cf, &json!({"action": "update", "id": id1, "handle": "@renamed"}));
        assert_eq!(handle_only["ok"], true);
        assert_eq!(handle_only["connection"]["handle"], "@renamed");
        assert_eq!(handle_only["connection"]["connected"], false, "handle-only edit must not mark disconnected account connected");

        // Remove then restore brings the exact account back in place
        let rm = post_connections_in(&cf, &json!({"action": "remove", "id": id1, "platform": "youtube"}));
        assert_eq!(rm["ok"], true);
        assert_eq!(rm["connections"].as_array().unwrap().len(), 1);
        let back = post_connections_in(&cf, &json!({"action": "restore", "id": id1, "platform": "youtube"}));
        assert_eq!(back["ok"], true, "{back}");
        assert_eq!(back["connections"].as_array().unwrap().len(), 2);
        assert_eq!(back["connections"][0]["id"], id1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_keeps_grants_only_in_memory() {
        let cf = paths::test_dir("sc-grants").join("shorts-connections.json");
        fs::create_dir_all(cf.parent().unwrap()).unwrap();
        let data = json!({"accounts":[{"id":"yt","platform":"youtube","provider_id":"my-yt","access_token":"test-grant","refresh_token":"test-refresh","connected":true}]});
        fs::write(&cf, data.to_string()).unwrap();
        assert_eq!(post_connections_in(&cf,&json!({"action":"remove","id":"yt"}))["ok"],true);
        let disk = fs::read_to_string(&cf).unwrap();
        assert!(!disk.contains("test-grant") && !disk.contains("test-refresh"));
        assert_eq!(post_connections_in(&cf,&json!({"action":"restore","id":"yt"}))["ok"],true);
        assert_eq!(read_conn_store(&cf).accounts[0]["refresh_token"], "test-refresh");
    }

    #[test]
    fn iso_parser_rejects_multibyte_utf8_and_normalizes_offsets() {
        // Must never panic on non-ASCII / multibyte UTF-8
        assert_eq!(parse_publish_at_utc("aéééééT00:00-08:00"), None);
        assert_eq!(parse_publish_at_utc("not-a-date-T-123456Z"), None);
        assert_eq!(parse_publish_at_utc("2026-12-19T09:00:00+09:00"), Some("2026-12-19T00:00:00Z".into()));
        assert_eq!(parse_publish_at_utc("2026-12-18T17:00:00-08:00"), Some("2026-12-19T01:00:00Z".into()));

        // Due check compares numeric timestamps, not strings
        let due_plus9 = json!({"status": "scheduled", "platform": "instagram", "publish_at": "2026-12-19T09:00:00+09:00"});
        let now_01z = iso_secs("2026-12-19T01:00:00Z").unwrap();
        assert!(has_work_due(&[due_plus9], now_01z));
        let future_minus8 = json!({"status": "scheduled", "platform": "instagram", "publish_at": "2026-12-18T20:00:00-08:00"});
        assert!(!has_work_due(&[future_minus8], now_01z));
    }

    #[test]
    fn legacy_platform_connections_file_migrates_cleanly() {
        let dir = paths::test_dir("sc-legacy");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cf = dir.join("shorts-connections.json");
        fs::write(&cf, serde_json::to_vec(&json!({
            "platforms": {
                "youtube": {"connected": true, "handle": "@legacy", "access_token": "tok"}
            }
        })).unwrap()).unwrap();
        let list = list_connections_in(&cf);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], "youtube");
        assert_eq!(list[0]["handle"], "@legacy");
        assert_eq!(list[0]["has_token"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_account_schedule_cancel_retry_and_stats_reconciliation() {
        let dir = paths::test_dir("sc-sched-multi");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("cards")).unwrap();
        let cf = dir.join("shorts-connections.json");
        let sf = dir.join("schedules.json");
        let stf = dir.join("stats.json");
        let cards = dir.join("cards");
        fs::write(cards.join("s1.json"), json!({"id": "s1", "video": "/tmp/s1.mp4", "title": "Tide"}).to_string()).unwrap();

        let yt = post_connections_in(&cf, &json!({"action": "add", "platform": "youtube", "handle": "@yt", "access_token": "t1"}));
        let tt = post_connections_in(&cf, &json!({"action": "add", "platform": "tiktok", "handle": "@tt", "access_token": "t2"}));
        let yt_id = yt["connection"]["id"].as_str().unwrap().to_string();
        let tt_id = tt["connection"]["id"].as_str().unwrap().to_string();

        let added = post_schedule_in(&sf, &cf, &cards, &json!({
            "action": "schedule",
            "short_id": "s1",
            "short_title": "Tide",
            "accounts": [yt_id, tt_id],
            "publish_at": "2026-12-20T18:00:00Z",
            "caption": "Watch the swell",
            "tiktok_mode": "direct"
        }));
        assert_eq!(added["ok"], true, "{added}");
        assert_eq!(added["has_youtube"], true);
        let items = added["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|x| x["status"] == "scheduled" && x["video_path"] == "/tmp/s1.mp4"));
        let tt_row = items.iter().find(|x| x["account"] == tt_id).unwrap();
        assert_eq!(tt_row["tiktok_mode"], "direct");

        // Cancel only the TikTok account by short_id + accounts
        let cancelled = post_schedule_in(&sf, &cf, &cards, &json!({
            "action": "cancel",
            "short_id": "s1",
            "accounts": [tt_id]
        }));
        assert_eq!(cancelled["ok"], true);
        assert_eq!(cancelled["items"].as_array().unwrap().len(), 1);
        assert_eq!(cancelled["items"][0]["account"], yt_id);

        // Mark YouTube item failed, then retry -> posting
        let mut raw = read_schedules(&sf);
        raw[0]["status"] = json!("failed");
        raw[0]["error"] = json!("network blip");
        let row_id = raw[0]["id"].as_str().unwrap().to_string();
        write_schedules(&sf, &raw).unwrap();
        let retried = post_schedule_in(&sf, &cf, &cards, &json!({"action": "retry", "short_id": "s1"}));
        assert_eq!(retried["ok"], true, "{retried}");
        assert_eq!(retried["items"][0]["status"], "posting");

        // Mark YouTube item posted with stats -> cannot be cancelled, and stats_in synthesizes baseline record
        let mut raw2 = read_schedules(&sf);
        raw2[0]["status"] = json!("posted");
        raw2[0]["posted_at"] = json!("2026-12-18T12:00:00Z");
        raw2[0]["stats"] = json!({"views": 420, "likes": 31, "comments": 4, "shares": 7});
        write_schedules(&sf, &raw2).unwrap();

        let cant_cancel = post_schedule_in(&sf, &cf, &cards, &json!({"action": "cancel", "id": row_id}));
        assert_eq!(cant_cancel["ok"], false, "already-posted row must not be cancellable");

        let stats = stats_in(&stf, &sf, 0.0, true);
        assert_eq!(stats["ok"], true);
        assert!(stats["checked"].as_i64().unwrap() > 0);
        let recs = stats["records"].as_array().unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0]["account"], yt_id);
        assert_eq!(recs[0]["short"], "s1");
        assert_eq!(recs[0]["views"], 420);
        assert_eq!(recs[0]["posts"], 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
