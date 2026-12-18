//! Open-ended Style Guides & auto-learning store for Fridae Shorts (`<work>/shorts/style-guides/`).
//! Shares the exact JSON format with `python/rbxpromo/guides.py` so UI actions and AI MCP tool calls
//! stay in lockstep.
use crate::{agents::BUS, paths};
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

static LOCK: Mutex<()> = Mutex::new(());

const RULE_KEYS: [&str; 5] = ["hook", "pacing", "captions", "voice", "audio"];

fn dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("shorts-guides");
    #[allow(unreachable_code)]
    paths::work("shorts").join("style-guides")
}

fn now_iso() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    // Civil date from Unix epoch (Howard Hinnant's algorithm)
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
    m.insert("voice".into(), json!("Caramel-2 Female · normal tone · natural pauses"));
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
            items.push(val);
        }
    }
    items.sort_by(|a, b| {
        let ta = a["updated_at"].as_str().unwrap_or("");
        let tb = b["updated_at"].as_str().unwrap_or("");
        tb.cmp(ta)
    });
    items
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
                format!("{} Style", first.split('·').next().unwrap_or("Learned").trim())
            } else {
                return json!({"ok": false, "error": "Give a name, plain-English description, or at least one TikTok/clip reference."});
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
            let auto_learn = body["auto_learn"].as_bool().unwrap_or(true);
            let desc = if !prompt.is_empty() {
                prompt.chars().take(400).collect::<String>()
            } else {
                format!("Learned from {} reference(s).", refs.len())
            };
            let guide = json!({
                "id": id,
                "name": name,
                "description": desc,
                "auto_learn": auto_learn,
                "learned_from_count": refs.len().max(usize::from(!lessons.is_empty())),
                "created_at": now,
                "updated_at": now,
                "references": refs,
                "rules": rules,
                "recent_lessons": lessons,
            });
            if let Err(e) = write_guide_in(root, &id, &guide) {
                return json!({"ok": false, "error": e});
            }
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
            if let Some(on) = body["auto_learn"].as_bool() {
                guide["auto_learn"] = json!(on);
            }
            if let Some(patch) = body["rules"].as_object() {
                let rules = guide["rules"].as_object_mut();
                if let Some(map) = rules {
                    for k in RULE_KEYS {
                        if let Some(v) = patch.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                            map.insert(k.into(), json!(v.chars().take(300).collect::<String>()));
                        }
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
            json!({"ok": true, "guide": guide, "guides": list_in(root)})
        }
        "delete" => {
            let Some(id) = body["id"].as_str().and_then(safe_id) else {
                return json!({"ok": false, "error": "Invalid style guide id."});
            };
            let _ = fs::remove_file(root.join(format!("{id}.json")));
            json!({"ok": true, "guides": list_in(root)})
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_learn_update_and_delete_style_guide() {
        let root = paths::test_dir("sg-crud");
        let _ = fs::remove_dir_all(&root);
        let created = handle_post_in(&root, &json!({
            "action": "from_references",
            "name": "Motif Moody",
            "prompt": "Slow moody synth cuts with breathing room",
            "references": ["https://www.tiktok.com/@analog.frames/video/12345"]
        }));
        assert_eq!(created["ok"], true, "{created}");
        let id = created["guide"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["guide"]["references"][0]["kind"], "tiktok");
        assert!(created["guide"]["rules"]["voice"].as_str().unwrap().contains("thinking"));

        let learned = handle_post_in(&root, &json!({
            "action": "learn",
            "id": id,
            "lesson": "Keep 0.8s cover hold before drop",
            "add_references": ["https://www.instagram.com/reel/AbCd123/"]
        }));
        assert_eq!(learned["ok"], true);
        assert_eq!(learned["guide"]["learned_from_count"], 2);
        assert_eq!(learned["guide"]["references"].as_array().unwrap().len(), 2);

        let deleted = handle_post_in(&root, &json!({"action": "delete", "id": id}));
        assert_eq!(deleted["ok"], true);
        assert!(list_in(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_traversal_ids() {
        let root = paths::test_dir("sg-bad-id");
        assert_eq!(handle_post_in(&root, &json!({"action": "delete", "id": "../escape"}))["ok"], false);
        assert_eq!(handle_post_in(&root, &json!({"action": "update", "id": "a/b"}))["ok"], false);
    }
}
