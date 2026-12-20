//! Explicit-save Style Guides store for Fridae Shorts (`<work>/shorts/style-guides/`).
//!
//! Style guides are saved only when the user explicitly asks to save a guide after refining a short.
//! Shares the exact JSON format with `python/rbxpromo/guides.py` so UI actions and AI MCP tool calls
//! stay in lockstep, and watches `.receipts/` for MCP-created guides to emit the chat receipt card.
use crate::{
    agents::{self, BUS},
    paths,
};
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

static LOCK: Mutex<()> = Mutex::new(());

const RULE_KEYS: [&str; 5] = ["hook", "pacing", "captions", "voice", "audio"];

pub(crate) fn dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("shorts-guides");
    #[allow(unreachable_code)]
    paths::work("shorts").join("style-guides")
}

fn trash_dir(root: &Path) -> PathBuf {
    root.join(".trash")
}

fn receipts_dir(root: &Path) -> PathBuf {
    root.join(".receipts")
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn now_iso() -> String {
    let secs = now_secs();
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

fn iso_secs(s: &str) -> Option<i64> {
    crate::shorts_publish::iso_secs(s)
}

fn normalize_saved_at(raw: i64) -> i64 {
    if raw > 10_000_000_000 { raw / 1000 } else { raw }
}

fn write_index_in(root: &Path) {
    let items = list_in(root);
    let mut lines = vec!["# Shorts Style Guides".to_string(), String::new()];
    if items.is_empty() {
        lines.push("No style guides saved yet. Refine a short until you like it, then ask the chat to save its style.".into());
    }
    for g in &items {
        let name = g["name"].as_str().unwrap_or("");
        let id = g["id"].as_str().unwrap_or("");
        lines.push(format!("## {name} (`{id}`)"));
        if let Some(desc) = g["description"].as_str().filter(|s| !s.is_empty()) {
            lines.push(desc.to_string());
        }
        if let Some(sf) = g["saved_from"].as_str().filter(|s| !s.is_empty()) {
            lines.push(format!("- Saved from: {sf}"));
        }
        if let Some(rules) = g["rules"].as_object() {
            for k in RULE_KEYS {
                if let Some(v) = rules.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    let mut chars = k.chars();
                    let titled = match chars.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                        None => String::new(),
                    };
                    lines.push(format!("- **{titled}:** {v}"));
                }
            }
        }
        lines.push(String::new());
    }
    let body = format!("{}\n", lines.join("\n").trim());
    let _ = crate::promo::write_atomic(&root.join("INDEX.md"), body.as_bytes());
}

fn safe_id(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 64 {
        return None;
    }
    let mut chars = s.chars();
    if !chars.next()?.is_ascii_alphanumeric() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return None;
    }
    Some(s.to_string())
}

fn make_id(name: &str) -> String {
    let mut slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug = slug.trim_matches('-');
    let short = if slug.is_empty() { "style" } else { &slug[..slug.len().min(32)] };
    format!("sg-{short}-{}", crate::remote_common::random_hex(3))
}

fn default_rules() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("hook".into(), json!("Open with visual motion or clear focal subject in the first 0.6s"));
    m.insert("pacing".into(), json!("Beat-aligned 1.2s–2.0s shots with tight transitions"));
    m.insert("captions".into(), json!("Clean readable sans-serif captions inside the lower safe zone"));
    m.insert("voice".into(), json!("Supertonic 3 or natural clip audio matching the project pick"));
    m.insert("audio".into(), json!("-16 LUFS mastered voice over ducked music bed"));
    m
}

fn normalize_ref(v: &Value) -> Option<Value> {
    if let Some(raw) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(parse_ref_str(raw));
    }
    let obj = v.as_object()?;
    if let Some(url) = obj.get("url").and_then(Value::as_str).map(str::trim).filter(|s| s.starts_with("http://") || s.starts_with("https://")) {
        let mut base = parse_ref_str(url);
        if let Some(lbl) = obj.get("label").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            base["label"] = json!(lbl.chars().take(120).collect::<String>());
        }
        return Some(base);
    }
    if let Some(path) = obj.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        let label = obj.get("label").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| paths::base_name(path));
        return Some(json!({"kind": "clip", "label": label, "path": path}));
    }
    None
}

fn parse_ref_str(raw: &str) -> Value {
    let low = raw.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        let (kind, label) = if low.contains("tiktok.com") {
            let handle = raw
                .split("tiktok.com/")
                .nth(1)
                .and_then(|rest| rest.split('/').next())
                .filter(|h| h.starts_with('@'))
                .unwrap_or("TikTok");
            ("tiktok", format!("{handle} · TikTok reference"))
        } else if low.contains("instagram.com") {
            ("instagram", "Instagram Reel reference".into())
        } else if low.contains("youtube.com") || low.contains("youtu.be") {
            ("youtube", "YouTube Short reference".into())
        } else {
            ("link", "Video reference".into())
        };
        json!({"kind": kind, "label": label, "url": raw})
    } else {
        json!({"kind": "clip", "label": paths::base_name(raw), "path": raw})
    }
}

fn normalize_guide(mut val: Value) -> Value {
    if let Some(sa) = val.get("saved_at").and_then(Value::as_i64) {
        val["saved_at"] = json!(normalize_saved_at(sa));
    } else if let Some(secs) = val["created_at"].as_str().and_then(iso_secs) {
        val["saved_at"] = json!(secs);
    }
    val
}

pub(crate) fn list_in(root: &Path) -> Vec<Value> {
    let mut items = Vec::new();
    let Ok(rd) = fs::read_dir(root) else { return items };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&p)
            && let Ok(val) = serde_json::from_str::<Value>(&raw)
            && val["id"].is_string()
            && val["name"].is_string()
        {
            items.push(normalize_guide(val));
        }
    }
    items.sort_by(|a, b| {
        let ta = a["updated_at"].as_str().unwrap_or("");
        let tb = b["updated_at"].as_str().unwrap_or("");
        tb.cmp(ta)
    });
    items
}

pub(crate) fn get_in(root: &Path, id: &str) -> Option<Value> {
    let id = safe_id(id)?;
    let raw = fs::read_to_string(root.join(format!("{id}.json"))).ok()?;
    let val = serde_json::from_str::<Value>(&raw).ok()?;
    (val["id"].is_string() && val["name"].is_string()).then(|| normalize_guide(val))
}

pub fn get_guide(id: &str) -> Option<Value> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    get_in(&dir(), id)
}

fn write_guide_in(root: &Path, id: &str, guide: &Value) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("Could not create style guides folder: {e}"))?;
    let bytes = serde_json::to_vec_pretty(guide).map_err(|e| e.to_string())?;
    if !crate::promo::write_atomic(&root.join(format!("{id}.json")), &bytes) {
        return Err("Could not save style guide.".into());
    }
    Ok(())
}

/// GET /api/shorts/guides
pub fn api_get() -> Value {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    json!({"ok": true, "guides": list_in(&dir())})
}

pub(crate) fn handle_post_in(root: &Path, body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("create").trim();
    match action {
        "create" | "from_references" => {
            let prompt = body["prompt"].as_str().or_else(|| body["description"].as_str()).unwrap_or("").trim();
            let refs: Vec<Value> = body["references"].as_array().into_iter().flatten().filter_map(normalize_ref).take(20).collect();
            let raw_name = body["name"].as_str().unwrap_or("").trim();
            let name = if !raw_name.is_empty() {
                raw_name.chars().take(80).collect::<String>()
            } else if !prompt.is_empty() {
                let words: Vec<&str> = prompt.split_whitespace().take(4).collect();
                format!("{} Style", words.join(" "))
            } else if let Some(first) = refs.first().and_then(|r| r["label"].as_str()) {
                format!("{} Style", first.split('·').next().unwrap_or("Saved").trim())
            } else {
                return json!({"ok": false, "error": "Give a name, plain-English description, or at least one reference."});
            };

            let mut rules = default_rules();
            let low = prompt.to_ascii_lowercase();
            if ["quiet", "calm", "moody", "cinematic", "slow", "atmospheric"].iter().any(|w| low.contains(w)) {
                rules.insert("hook".into(), json!("Hold establishing frame 0.8s–1.2s with subtle build before first cut"));
                rules.insert("voice".into(), json!("Caramel-2 Female · thinking tone · <p:500> breathing room"));
            } else if ["fast", "hype", "punchy", "energetic", "snappy"].iter().any(|w| low.contains(w)) {
                rules.insert("hook".into(), json!("Instant visual hook + punchy headline in the first 0.4s"));
                rules.insert("voice".into(), json!("Caramel-2 Male · excited tone · crisp cadence"));
            }
            if let Some(patch) = body["rules"].as_object() {
                for k in RULE_KEYS {
                    if let Some(v) = patch.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                        rules.insert(k.into(), json!(v.chars().take(300).collect::<String>()));
                    }
                }
            }
            let mut lessons = Vec::new();
            if !prompt.is_empty() {
                lessons.push(json!(format!("Creator direction: {}", prompt.chars().take(180).collect::<String>())));
            }
            let id = make_id(&name);
            let now = now_iso();
            let saved_at = normalize_saved_at(body["saved_at"].as_i64().unwrap_or_else(now_secs));
            let saved_from: String = body["saved_from"].as_str().unwrap_or("").trim().chars().take(120).collect();
            let auto_learn = body["auto_learn"].as_bool().unwrap_or(false);
            let desc = if !prompt.is_empty() {
                prompt.chars().take(400).collect::<String>()
            } else {
                format!("Saved from {} reference(s).", refs.len())
            };
            let mut guide = json!({
                "id": id,
                "name": name,
                "description": desc,
                "auto_learn": auto_learn,
                "learned_from_count": refs.len().max(1),
                "created_at": now,
                "updated_at": now,
                "saved_at": saved_at,
                "references": refs,
                "rules": rules,
                "recent_lessons": lessons,
            });
            if !saved_from.is_empty() {
                guide["saved_from"] = json!(saved_from);
            }
            if let Err(e) = write_guide_in(root, &id, &guide) {
                return json!({"ok": false, "error": e});
            }
            write_index_in(root);
            json!({"ok": true, "guide": guide, "guides": list_in(root)})
        }
        "update" | "learn" => {
            let Some(id) = body["id"].as_str().and_then(safe_id) else {
                return json!({"ok": false, "error": "Invalid style guide id."});
            };
            let path = root.join(format!("{id}.json"));
            let Ok(raw) = fs::read_to_string(&path) else {
                return json!({"ok": false, "error": "Style guide not found."});
            };
            let Ok(mut guide) = serde_json::from_str::<Value>(&raw) else {
                return json!({"ok": false, "error": "Style guide file could not be read."});
            };
            if let Some(n) = body["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                guide["name"] = json!(n.chars().take(80).collect::<String>());
            }
            if let Some(d) = body["description"].as_str() {
                guide["description"] = json!(d.trim().chars().take(400).collect::<String>());
            }
            if let Some(sf) = body["saved_from"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                guide["saved_from"] = json!(sf.chars().take(120).collect::<String>());
            }
            if let Some(on) = body["auto_learn"].as_bool() {
                guide["auto_learn"] = json!(on);
            }
            if let Some(patch) = body["rules"].as_object()
                && let Some(map) = guide["rules"].as_object_mut()
            {
                for k in RULE_KEYS {
                    if let Some(v) = patch.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                        map.insert(k.into(), json!(v.chars().take(300).collect::<String>()));
                    }
                }
            }
            if let Some(add_refs) = body["add_references"].as_array().or_else(|| body["references"].as_array()) {
                let mut existing = guide["references"].as_array().cloned().unwrap_or_default();
                for nr in add_refs.iter().filter_map(normalize_ref) {
                    let key = nr["url"].as_str().or_else(|| nr["path"].as_str()).unwrap_or("");
                    if !key.is_empty() && !existing.iter().any(|x| x["url"].as_str().or_else(|| x["path"].as_str()) == Some(key)) {
                        existing.push(nr);
                    }
                }
                existing.truncate(20);
                guide["references"] = Value::Array(existing);
            }
            if let Some(lesson) = body["lesson"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                let mut lessons = guide["recent_lessons"].as_array().cloned().unwrap_or_default();
                let entry: String = lesson.chars().take(240).collect();
                if !lessons.iter().any(|l| l.as_str() == Some(entry.as_str())) {
                    lessons.insert(0, json!(entry));
                }
                lessons.truncate(12);
                guide["recent_lessons"] = Value::Array(lessons);
                guide["learned_from_count"] = json!(guide["learned_from_count"].as_u64().unwrap_or(0) + 1);
            }
            guide["updated_at"] = json!(now_iso());
            if let Err(e) = write_guide_in(root, &id, &guide) {
                return json!({"ok": false, "error": e});
            }
            write_index_in(root);
            json!({"ok": true, "guide": normalize_guide(guide), "guides": list_in(root)})
        }
        "delete" => {
            let Some(id) = body["id"].as_str().and_then(safe_id) else {
                return json!({"ok": false, "error": "Invalid style guide id."});
            };
            let src = root.join(format!("{id}.json"));
            if let Ok(bytes) = fs::read(&src) {
                let trash = trash_dir(root);
                if let Err(e) = fs::create_dir_all(&trash) {
                    return json!({"ok": false, "error": format!("Could not move style guide to trash: {e}")});
                }
                if !crate::promo::write_atomic(&trash.join(format!("{id}.json")), &bytes) {
                    return json!({"ok": false, "error": "Could not back up style guide before deleting."});
                }
                if let Err(e) = fs::remove_file(&src) {
                    let _ = fs::remove_file(trash.join(format!("{id}.json")));
                    return json!({"ok": false, "error": format!("Could not delete style guide: {e}")});
                }
                write_index_in(root);
            }
            json!({"ok": true, "guides": list_in(root)})
        }
        "restore" => {
            let Some(id) = body["id"].as_str().and_then(safe_id) else {
                return json!({"ok": false, "error": "Invalid style guide id."});
            };
            let trashed = trash_dir(root).join(format!("{id}.json"));
            let Ok(raw) = fs::read_to_string(&trashed) else {
                return json!({"ok": false, "error": "That style guide cannot be restored."});
            };
            let Ok(guide) = serde_json::from_str::<Value>(&raw) else {
                return json!({"ok": false, "error": "That style guide could not be read."});
            };
            if let Err(e) = write_guide_in(root, &id, &guide) {
                return json!({"ok": false, "error": e});
            }
            let _ = fs::remove_file(&trashed);
            write_index_in(root);
            json!({"ok": true, "guide": normalize_guide(guide), "guides": list_in(root)})
        }
        _ => json!({"ok": false, "error": format!("Unknown style guide action '{action}'.")}),
    }
}

/// POST /api/shorts/guides
pub fn api_post(body: &Value) -> Value {
    let res = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        handle_post_in(&dir(), body)
    };
    if res["ok"] == true {
        BUS.put("shorts_guides", json!({"action": body["action"].as_str().unwrap_or("create")}));
    }
    res
}

/// Used by `/api/learning/item-undo` when undoing/redoing a `guide:<id>` chat receipt.
pub fn undo_receipt_entry(id: &str, redo: bool) -> Value {
    let action = if redo { "restore" } else { "delete" };
    let res = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = dir();
        if !redo && get_in(&root, id).is_none() {
            return json!({"ok": false, "why": "That style guide is no longer there."});
        }
        handle_post_in(&root, &json!({"action": action, "id": id}))
    };
    if res["ok"] == true {
        BUS.put("shorts_guides", json!({"action": action, "id": id}));
        json!({"ok": true, "undo": format!("guide:{id}")})
    } else {
        json!({"ok": false, "why": res["error"].as_str().unwrap_or("Could not update that style guide.")})
    }
}

pub(crate) fn drain_receipts_in(root: &Path) -> Vec<Value> {
    let rdir = receipts_dir(root);
    let Ok(rd) = fs::read_dir(&rdir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else { continue };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else { continue };
        if fs::remove_file(&p).is_ok() {
            out.push(val);
        }
    }
    out
}

/// Watch `<work>/shorts/style-guides/.receipts/` for MCP-created style guides, refresh the UI's
/// Style menu, and emit the explicit "Style guide saved" receipt card in the originating chat.
pub fn watch() {
    let root = dir();
    loop {
        thread::sleep(agents::watch_nap());
        if agents::shutting() {
            return;
        }
        if !crate::extensions::job("shorts", "guide-receipts"){continue;}
        for receipt in drain_receipts_in(&root) {
            let gid = receipt["id"].as_str().unwrap_or("").trim();
            let name = receipt["name"].as_str().unwrap_or("").trim();
            if gid.is_empty() || name.is_empty() {
                continue;
            }
            BUS.put("shorts_guides", json!({"action": "create", "id": gid}));
            let agent_id = receipt["agent"].as_str().unwrap_or("").trim();
            if let Some(agent) = (!agent_id.is_empty()).then(|| agents::get(agent_id)).flatten() {
                let summary = receipt["summary"].as_str().unwrap_or(name);
                agent.put(
                    "learned",
                    json!({
                        "review": format!("rv-{gid}"),
                        "by": agent.ai_display_name(),
                        "asked": true,
                        "open": true,
                        "style_guide_receipt": true,
                        "items": [{
                            "id": gid,
                            "kind": "style_guide",
                            "title": name,
                            "summary": summary,
                            "status": "saved",
                            "entry": format!("guide:{gid}"),
                        }],
                    }),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_update_delete_and_restore_style_guide_explicit_only() {
        let root = paths::test_dir("sg-crud");
        let _ = fs::remove_dir_all(&root);
        let created = handle_post_in(&root, &json!({
            "action": "from_references",
            "name": "Motif Moody",
            "prompt": "Slow moody synth cuts with breathing room",
            "saved_from": "Where the tide turns",
            "references": ["https://www.tiktok.com/@analog.frames/video/12345"]
        }));
        assert_eq!(created["ok"], true, "{created}");
        let id = created["guide"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["guide"]["auto_learn"], false, "style guides default to explicit-only");
        assert_eq!(created["guide"]["saved_from"], "Where the tide turns");
        assert!(created["guide"]["saved_at"].as_i64().unwrap_or(0) > 0);
        assert_eq!(created["guide"]["references"][0]["kind"], "tiktok");
        assert!(created["guide"]["rules"]["voice"].as_str().unwrap().contains("thinking"));

        let renamed = handle_post_in(&root, &json!({"action": "update", "id": id, "name": "Quiet travel"}));
        assert_eq!(renamed["ok"], true);
        assert_eq!(renamed["guide"]["name"], "Quiet travel");

        let deleted = handle_post_in(&root, &json!({"action": "delete", "id": id}));
        assert_eq!(deleted["ok"], true);
        assert!(list_in(&root).is_empty());

        let restored = handle_post_in(&root, &json!({"action": "restore", "id": id}));
        assert_eq!(restored["ok"], true, "{restored}");
        assert_eq!(list_in(&root).len(), 1);
        assert_eq!(get_in(&root, &id).unwrap()["name"], "Quiet travel");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn drains_guide_receipts_once() {
        let root = paths::test_dir("sg-receipts");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(receipts_dir(&root)).unwrap();
        fs::write(
            receipts_dir(&root).join("sg-1.json"),
            json!({"id": "sg-1", "name": "Quiet travel", "summary": "Long takes", "agent": "c1"}).to_string(),
        )
        .unwrap();
        let first = drain_receipts_in(&root);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0]["id"], "sg-1");
        assert!(drain_receipts_in(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_traversal_ids() {
        let root = paths::test_dir("sg-bad-id");
        assert_eq!(handle_post_in(&root, &json!({"action": "delete", "id": "../escape"}))["ok"], false);
        assert_eq!(handle_post_in(&root, &json!({"action": "update", "id": "a/b"}))["ok"], false);
        assert_eq!(handle_post_in(&root, &json!({"action": "restore", "id": "../x"}))["ok"], false);
    }
}
