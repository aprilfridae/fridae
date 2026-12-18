//! Social Connections (YouTube, Instagram, TikTok) & Scheduled Video Publishing for Fridae Shorts.
//!
//! Credentials live in `<private>/shorts-connections.json` (0600, listed in `paths::app_secrets()`),
//! never returned raw to UI/tools, and automatically injected as `FRIDAE_SHORTS_CONNECTIONS_FILE`
//! into every chat/agent's `rbxkit` MCP server so agents start authenticated with zero setup.
use crate::{
    agents::{self, BUS},
    paths::{self, Start},
};
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

static CONN_LOCK: Mutex<()> = Mutex::new(());
static SCHED_LOCK: Mutex<()> = Mutex::new(());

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

fn now_iso() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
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

fn read_raw_conns(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["platforms"].as_object().cloned())
        .unwrap_or_default()
}

fn write_raw_conns(path: &Path, platforms: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create private folder: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(&json!({"platforms": platforms})).map_err(|e| e.to_string())?;
    if !crate::promo::write_atomic(path, &bytes) {
        return Err("Could not save connections.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub(crate) fn list_connections_in(path: &Path) -> Vec<Value> {
    let raw = read_raw_conns(path);
    PLATFORMS
        .iter()
        .map(|&pid| {
            let (name, mode, label, note, scopes) = platform_meta(pid);
            let rec = raw.get(pid).and_then(Value::as_object);
            let connected = rec.and_then(|r| r.get("connected")).and_then(Value::as_bool).unwrap_or(false);
            let handle = rec.and_then(|r| r.get("handle")).and_then(Value::as_str).unwrap_or("");
            let account_name = rec.and_then(|r| r.get("account_name")).and_then(Value::as_str).unwrap_or("");
            let last_checked = rec.and_then(|r| r.get("last_checked")).and_then(Value::as_str).unwrap_or("");
            let has_token = rec.and_then(|r| r.get("access_token")).and_then(Value::as_str).is_some_and(|t| !t.is_empty());
            json!({
                "platform": pid,
                "name": name,
                "connected": connected,
                "handle": handle,
                "account_name": account_name,
                "schedule_mode": mode,
                "schedule_label": label,
                "schedule_note": note,
                "scopes": scopes,
                "last_checked": last_checked,
                "has_token": has_token,
                "agent_access": if connected { "All chats & agents authenticated" } else { "Connect once to enable in every chat" },
            })
        })
        .collect()
}

pub(crate) fn post_connections_in(path: &Path, body: &Value) -> Value {
    let plat = body["platform"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    if !PLATFORMS.contains(&plat.as_str()) {
        return json!({"ok": false, "error": "Unknown platform. Choose youtube, instagram, or tiktok."});
    }
    let action = body["action"].as_str().unwrap_or("connect").trim();
    let mut raw = read_raw_conns(path);

    match action {
        "disconnect" => {
            raw.remove(&plat);
            if let Err(e) = write_raw_conns(path, &raw) {
                return json!({"ok": false, "error": e});
            }
        }
        "connect" | "update" => {
            let mut rec = raw.get(&plat).and_then(Value::as_object).cloned().unwrap_or_default();
            rec.insert("connected".into(), json!(true));
            if let Some(h) = body["handle"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                let normalized = if h.starts_with('@') { h.to_string() } else { format!("@{h}") };
                rec.insert("handle".into(), json!(normalized.chars().take(80).collect::<String>()));
            }
            if let Some(an) = body["account_name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                rec.insert("account_name".into(), json!(an.chars().take(100).collect::<String>()));
            }
            if let Some(tok) = body["access_token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                rec.insert("access_token".into(), json!(tok));
            }
            if let Some(rtok) = body["refresh_token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                rec.insert("refresh_token".into(), json!(rtok));
            }
            if let Some(ig_id) = body["ig_user_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                rec.insert("ig_user_id".into(), json!(ig_id));
            }
            rec.insert("last_checked".into(), json!(now_iso()));
            raw.insert(plat.clone(), Value::Object(rec));
            if let Err(e) = write_raw_conns(path, &raw) {
                return json!({"ok": false, "error": e});
            }
        }
        "test" => {
            let ok = raw.get(&plat).and_then(|v| v["connected"].as_bool()).unwrap_or(false);
            return json!({"ok": ok, "connected": ok, "connections": list_connections_in(path)});
        }
        _ => return json!({"ok": false, "error": format!("Unknown connection action '{action}'.")}),
    }
    let list = list_connections_in(path);
    let one = list.iter().find(|c| c["platform"].as_str() == Some(plat.as_str())).cloned().unwrap_or(Value::Null);
    json!({"ok": true, "connection": one, "connections": list})
}

/// GET /api/shorts/connections
pub fn api_get_connections() -> Value {
    let _g = CONN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    json!({"ok": true, "connections": list_connections_in(&connections_file())})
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

fn read_schedules(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["items"].as_array().cloned())
        .unwrap_or_default()
}

fn write_schedules(path: &Path, items: &[Value]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create shorts folder: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(&json!({"items": items})).map_err(|e| e.to_string())?;
    if !crate::promo::write_atomic(path, &bytes) {
        return Err("Could not save schedule.".into());
    }
    Ok(())
}

fn valid_iso(raw: &str) -> bool {
    let s = raw.trim();
    s.len() >= 16 && s.contains('T') && (s.ends_with('Z') || s.contains('+') || s[10..].contains('-'))
}

pub(crate) fn post_schedule_in(sched_path: &Path, conn_path: &Path, body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("schedule").trim();
    let mut items = read_schedules(sched_path);
    match action {
        "cancel" | "delete" => {
            let id = body["id"].as_str().unwrap_or("").trim();
            let before = items.len();
            items.retain(|x| x["id"].as_str() != Some(id));
            if items.len() == before {
                return json!({"ok": false, "error": "Scheduled item not found."});
            }
            if let Err(e) = write_schedules(sched_path, &items) {
                return json!({"ok": false, "error": e});
            }
            json!({"ok": true, "items": items})
        }
        "reschedule" => {
            let id = body["id"].as_str().unwrap_or("").trim();
            let publish_at = body["publish_at"].as_str().unwrap_or("").trim();
            if !valid_iso(publish_at) {
                return json!({"ok": false, "error": "publish_at must be an ISO-8601 date and time."});
            }
            let Some(item) = items.iter_mut().find(|x| x["id"].as_str() == Some(id)) else {
                return json!({"ok": false, "error": "Scheduled item not found."});
            };
            item["publish_at"] = json!(publish_at);
            item["status"] = json!(if item["platform"].as_str() == Some("youtube") { "scheduled" } else { "queued" });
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
            let plat = body["platform"].as_str().unwrap_or("").trim().to_ascii_lowercase();
            if !PLATFORMS.contains(&plat.as_str()) {
                return json!({"ok": false, "error": "Unknown platform. Choose youtube, instagram, or tiktok."});
            }
            let publish_at = if action == "publish_now" {
                now_iso()
            } else {
                let raw = body["publish_at"].as_str().unwrap_or("").trim();
                if !valid_iso(raw) {
                    return json!({"ok": false, "error": "Give publish_at as an ISO-8601 timestamp (e.g. 2026-12-18T17:00:00Z)."});
                }
                raw.to_string()
            };
            let conns = read_raw_conns(conn_path);
            let conn = conns.get(&plat).and_then(Value::as_object);
            if !conn.and_then(|c| c.get("connected")).and_then(Value::as_bool).unwrap_or(false) {
                return json!({"ok": false, "error": format!("Connect {} in Settings -> Connections before scheduling.", platform_meta(&plat).0)});
            }
            let handle = conn.and_then(|c| c.get("handle")).and_then(Value::as_str).unwrap_or("");
            let (_, mode, _, _, _) = platform_meta(&plat);
            let id = format!("sch-{}", crate::remote_common::random_hex(5));
            let short_id = body["short_id"].as_str().unwrap_or("").trim();
            let short_title = body["short_title"].as_str().or_else(|| body["title"].as_str()).unwrap_or("Untitled Short").trim();
            let item = json!({
                "id": id,
                "short_id": short_id,
                "short_title": short_title.chars().take(100).collect::<String>(),
                "video_path": body["video_path"].as_str().unwrap_or("").trim(),
                "video_url": body["video_url"].as_str().unwrap_or("").trim(),
                "chat_id": body["chat_id"].as_str().unwrap_or("").trim(),
                "platform": plat,
                "handle": handle,
                "publish_at": publish_at,
                "mode": mode,
                "tiktok_mode": if body["tiktok_mode"].as_str() == Some("direct") { "direct" } else { "inbox" },
                "status": if plat == "youtube" && action != "publish_now" { "scheduled" } else { "queued" },
                "caption": body["caption"].as_str().unwrap_or("").trim().chars().take(2200).collect::<String>(),
                "created_at": now_iso(),
                "remote_id": "",
                "error": "",
            });
            items.insert(0, item.clone());
            if let Err(e) = write_schedules(sched_path, &items) {
                return json!({"ok": false, "error": e});
            }
            json!({"ok": true, "item": item, "items": items})
        }
        _ => json!({"ok": false, "error": format!("Unknown schedule action '{action}'.")}),
    }
}

/// GET /api/shorts/schedule?chat=<id>
pub fn api_get_schedule(chat_id: &str) -> Value {
    let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut items = read_schedules(&schedules_file());
    let filter = chat_id.trim();
    if !filter.is_empty() {
        items.retain(|x| x["chat_id"].as_str() == Some(filter));
    }
    json!({"ok": true, "items": items})
}

/// POST /api/shorts/schedule
pub fn api_post_schedule(body: &Value) -> Value {
    let res = {
        let _sc = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _cn = CONN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        post_schedule_in(&schedules_file(), &connections_file(), body)
    };
    if res["ok"] == true {
        BUS.put("shorts_schedule", json!({"action": body["action"].as_str().unwrap_or("schedule")}));
    }
    res
}

/// Background watcher that checks queued schedules every 30s and runs `rbx promo run-due` when any
/// queued upload exists. Stops cleanly on app shutdown.
pub fn watch() {
    thread::spawn(|| {
        while !agents::shutting() {
            let has_queued = {
                let _g = SCHED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                read_schedules(&schedules_file()).iter().any(|x| x["status"].as_str() == Some("queued"))
            };
            if has_queued {
                let mut cmd = paths::cli(&["promo", "run-due"]);
                cmd.env("FRIDAE_SHORTS_CONNECTIONS_FILE", connections_file());
                if let Ok(out) = cmd.run_output()
                    && out.status.success()
                    && let Ok(v) = serde_json::from_slice::<Value>(&out.stdout)
                    && v["ran"].as_array().is_some_and(|a| !a.is_empty())
                {
                    BUS.put("shorts_schedule", json!({"ran": v["ran"]}));
                }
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
    fn connections_never_expose_raw_tokens_and_roundtrip_cleanly() {
        let dir = paths::test_dir("sc-tokens");
        let _ = fs::remove_dir_all(&dir);
        let cf = dir.join("shorts-connections.json");
        let r = post_connections_in(&cf, &json!({
            "action": "connect",
            "platform": "youtube",
            "handle": "fridaestudios",
            "account_name": "Fridae Studios",
            "access_token": "ya29.super-secret-token"
        }));
        assert_eq!(r["ok"], true);
        let serialized = serde_json::to_string(&r).unwrap();
        assert!(!serialized.contains("ya29.super-secret-token"), "raw token must never appear in response");
        assert_eq!(r["connection"]["handle"], "@fridaestudios");
        assert_eq!(r["connection"]["has_token"], true);
        assert_eq!(r["connection"]["schedule_mode"], "native_api");

        let d = post_connections_in(&cf, &json!({"action": "disconnect", "platform": "youtube"}));
        assert_eq!(d["ok"], true);
        assert_eq!(d["connection"]["connected"], false);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn schedule_requires_connected_platform_and_supports_reschedule_and_cancel() {
        let dir = paths::test_dir("sc-sched");
        let _ = fs::remove_dir_all(&dir);
        let cf = dir.join("shorts-connections.json");
        let sf = dir.join("schedules.json");

        // Disconnected platform rejected
        let blocked = post_schedule_in(&sf, &cf, &json!({
            "platform": "instagram",
            "publish_at": "2026-12-20T18:00:00Z",
            "short_id": "s1"
        }));
        assert_eq!(blocked["ok"], false);

        post_connections_in(&cf, &json!({"action": "connect", "platform": "instagram", "handle": "@motif.audio"}));
        let added = post_schedule_in(&sf, &cf, &json!({
            "platform": "instagram",
            "publish_at": "2026-12-20T18:00:00Z",
            "short_id": "s1",
            "short_title": "Motif Teaser",
            "caption": "Meet Motif"
        }));
        assert_eq!(added["ok"], true, "{added}");
        assert_eq!(added["item"]["status"], "queued");
        assert_eq!(added["item"]["mode"], "fridae_scheduler");
        let sid = added["item"]["id"].as_str().unwrap().to_string();

        let moved = post_schedule_in(&sf, &cf, &json!({
            "action": "reschedule",
            "id": sid,
            "publish_at": "2026-12-21T19:30:00Z"
        }));
        assert_eq!(moved["ok"], true);
        assert_eq!(moved["item"]["publish_at"], "2026-12-21T19:30:00Z");

        let gone = post_schedule_in(&sf, &cf, &json!({"action": "cancel", "id": sid}));
        assert_eq!(gone["ok"], true);
        assert!(gone["items"].as_array().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
