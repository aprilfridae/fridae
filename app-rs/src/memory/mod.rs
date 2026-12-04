//! Unified persistent memory store (`<private>/memory/`).
//!
//! Replaces the 10 legacy memory/vault stores (`About you.md`, global & per-project `House rules.md`,
//! user/vault Markdown notes, server-agent & routine notepads/reflections) with one atomic `0600`
//! store (`entries.json`), one BM25 retrieval path (`search`), loss-free startup migration (`migrate`),
//! and silent background CRDT peer sync (`sync`).

pub mod migrate;
pub mod search;
pub mod sync;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{categories, learning, paths::{self, PATHS}, remote_common};

const STORE_DIR: &str = "memory";
const ENTRIES_FILE: &str = "entries.json";

pub const MAX_ID_CHARS: usize = 240;
pub const MAX_TITLE_CHARS: usize = 160;
pub const MAX_CONTENT_BYTES: usize = 32 * 1024;
pub const MAX_TAGS: usize = 16;
pub const MAX_TAG_CHARS: usize = 40;
pub const MAX_ENTRIES: usize = 4_000;

/// Single category taxonomy inside the unified memory store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemoryKind {
    About,
    Rule,
    Note,
    Reflection,
}

impl MemoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MemoryKind::About => "about",
            MemoryKind::Rule => "rule",
            MemoryKind::Note => "note",
            MemoryKind::Reflection => "reflection",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "about" => Some(MemoryKind::About),
            "rule" | "rules" => Some(MemoryKind::Rule),
            "note" | "notes" => Some(MemoryKind::Note),
            "reflection" | "reflections" => Some(MemoryKind::Reflection),
            _ => None,
        }
    }
}

/// One durable unit in unified memory, carrying a hybrid logical clock `(hlc_ms, hlc_seq, node_id)`
/// and tombstone flag for conflict-free Last-Write-Wins peer sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryEntry {
    pub id: String,
    pub kind: MemoryKind,
    pub title: String,
    pub content: String,
    pub project: Option<String>,
    pub tags: Vec<String>,
    pub source: String,
    pub hlc_ms: u64,
    pub hlc_seq: u32,
    pub node_id: String,
    pub deleted: bool,
}

impl MemoryEntry {
    /// Strict total-order version tuple for CRDT Last-Write-Wins resolution.
    pub fn version(&self) -> (u64, u32, &str) {
        (self.hlc_ms, self.hlc_seq, self.node_id.as_str())
    }

    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), json!(self.id));
        o.insert("kind".into(), json!(self.kind.as_str()));
        o.insert("title".into(), json!(self.title));
        o.insert("content".into(), json!(self.content));
        if let Some(p) = &self.project {
            o.insert("project".into(), json!(p));
        }
        o.insert("tags".into(), json!(self.tags));
        o.insert("source".into(), json!(self.source));
        o.insert("hlc_ms".into(), json!(self.hlc_ms));
        o.insert("hlc_seq".into(), json!(self.hlc_seq));
        o.insert("node_id".into(), json!(self.node_id));
        if self.deleted {
            o.insert("deleted".into(), json!(true));
        }
        Value::Object(o)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = sanitize_id(v["id"].as_str()?)?;
        let kind = MemoryKind::parse(v["kind"].as_str()?)?;
        let title = clip_chars(v["title"].as_str().unwrap_or(""), MAX_TITLE_CHARS);
        let content = clip_bytes(v["content"].as_str().unwrap_or(""), MAX_CONTENT_BYTES);
        let project = v["project"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| categories::path_key(s));
        let mut tags = Vec::new();
        if let Some(arr) = v["tags"].as_array() {
            for item in arr.iter().take(MAX_TAGS) {
                if let Some(t) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let clean = clip_chars(t, MAX_TAG_CHARS);
                    if !clean.is_empty() && !tags.contains(&clean) {
                        tags.push(clean);
                    }
                }
            }
        }
        let source = clip_chars(v["source"].as_str().unwrap_or("user"), 64);
        let hlc_ms = v["hlc_ms"].as_u64().unwrap_or(0);
        let hlc_seq = v["hlc_seq"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
        let node_id = clip_chars(v["node_id"].as_str().unwrap_or("local"), 64);
        let deleted = v["deleted"].as_bool().unwrap_or(false);
        Some(MemoryEntry { id, kind, title, content, project, tags, source, hlc_ms, hlc_seq, node_id, deleted })
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn local_node_id() -> String {
    remote_common::identity()["id"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("local").to_string()
}

pub fn store_dir() -> PathBuf {
    paths::private_dir().join(STORE_DIR)
}

pub(crate) fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("could not create memory directory: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn clip_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    trimmed.chars().take(max_chars).collect()
}

pub fn clip_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

pub fn sanitize_id(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .replace('\\', "/")
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .collect();
    let clean = clean.trim_matches('/').to_string();
    if clean.is_empty() || clean.len() > MAX_ID_CHARS || clean.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..") {
        return None;
    }
    Some(clean)
}

/// Validates title/content with `learning::scan::scan` before persisting or accepting synced entries.
pub fn validate_safe(title: &str, content: &str) -> Result<(), String> {
    for text in [title, content] {
        if let Some(f) = learning::scan::scan(text).into_iter().next() {
            return Err(format!("Blocked {} in memory entry: {}", f.kind, f.what));
        }
    }
    Ok(())
}

/// Redacts only secret findings during legacy migration while still dropping injection/exfil payloads.
pub fn clean_legacy_content(text: &str) -> Option<String> {
    let findings = learning::scan::scan(text);
    if findings.iter().any(|f| f.kind == "injection" || f.kind == "exfil") {
        return None;
    }
    if findings.iter().any(|f| f.kind == "secret") {
        Some(crate::compact::mask(text))
    } else {
        Some(text.to_string())
    }
}

/// Isolated handle over `<dir>/entries.json`. Global app calls use `MemoryStore::shared()`, while
/// tests instantiate `MemoryStore::open(temp_dir)` so real `<private>/memory/` is never mutated.
pub struct MemoryStore {
    dir: PathBuf,
    entries: Mutex<BTreeMap<String, MemoryEntry>>,
    hlc_last: Mutex<(u64, u32)>,
}

static SHARED: LazyLock<MemoryStore> = LazyLock::new(|| MemoryStore::open(&store_dir()));

impl MemoryStore {
    pub fn shared() -> &'static Self {
        &SHARED
    }

    pub fn open(dir: &Path) -> Self {
        let mut map = BTreeMap::new();
        let path = dir.join(ENTRIES_FILE);
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(arr) = v["entries"].as_array().or_else(|| v.as_array()) {
                    for item in arr {
                        if let Some(entry) = MemoryEntry::from_json(item) {
                            map.insert(entry.id.clone(), entry);
                        }
                    }
                }
            }
        }
        let max_hlc = map.values().fold((0u64, 0u32), |acc, e| if (e.hlc_ms, e.hlc_seq) > acc { (e.hlc_ms, e.hlc_seq) } else { acc });
        MemoryStore {
            dir: dir.to_path_buf(),
            entries: Mutex::new(map),
            hlc_last: Mutex::new(max_hlc),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Generates a monotonic HLC pair `(hlc_ms, hlc_seq)` strictly greater than any local tick seen so far.
    pub fn next_hlc(&self, min_ms: u64) -> (u64, u32) {
        let wall = now_ms().max(min_ms).max(1);
        let mut g = self.hlc_last.lock().unwrap_or_else(|e| e.into_inner());
        let next = if wall > g.0 {
            (wall, 0)
        } else {
            (g.0, g.1.saturating_add(1))
        };
        *g = next;
        next
    }

    pub fn observe_hlc(&self, ms: u64, seq: u32) {
        let mut g = self.hlc_last.lock().unwrap_or_else(|e| e.into_inner());
        if (ms, seq) > *g {
            *g = (ms, seq);
        }
    }

    fn persist_locked(&self, map: &BTreeMap<String, MemoryEntry>) -> Result<(), String> {
        ensure_private_dir(&self.dir)?;
        let entries: Vec<Value> = map.values().map(MemoryEntry::to_json).collect();
        let payload = json!({
            "version": 1,
            "updated_at": now_ms(),
            "entries": entries,
        });
        let raw = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        remote_common::write_private(&self.dir.join(ENTRIES_FILE), raw.as_bytes())
            .map_err(|e| format!("could not write memory store: {e}"))
    }

    pub fn get(&self, id: &str) -> Option<MemoryEntry> {
        let g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        g.get(id).filter(|e| !e.deleted).cloned()
    }

    pub fn all_live(&self) -> Vec<MemoryEntry> {
        let g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        g.values().filter(|e| !e.deleted).cloned().collect()
    }

    pub fn all_raw(&self) -> Vec<MemoryEntry> {
        let g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        g.values().cloned().collect()
    }

    /// Inserts or updates a memory entry after running `learning::scan::scan`.
    pub fn upsert(
        &self,
        id: &str,
        kind: MemoryKind,
        title: &str,
        content: &str,
        project: Option<&str>,
        tags: Vec<String>,
        source: &str,
    ) -> Result<MemoryEntry, String> {
        let id = sanitize_id(id).ok_or_else(|| "Invalid memory id.".to_string())?;
        let title = clip_chars(if title.trim().is_empty() { &id } else { title }, MAX_TITLE_CHARS);
        let content = clip_bytes(content.trim_end(), MAX_CONTENT_BYTES);
        validate_safe(&title, &content)?;
        let (hlc_ms, hlc_seq) = self.next_hlc(0);
        let entry = MemoryEntry {
            id: id.clone(),
            kind,
            title,
            content,
            project: project.map(str::trim).filter(|s| !s.is_empty()).map(categories::path_key),
            tags: tags.into_iter().take(MAX_TAGS).map(|t| clip_chars(&t, MAX_TAG_CHARS)).filter(|t| !t.is_empty()).collect(),
            source: clip_chars(source, 64),
            hlc_ms,
            hlc_seq,
            node_id: local_node_id(),
            deleted: false,
        };
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if !g.contains_key(&id) && g.len() >= MAX_ENTRIES {
            return Err("Memory store reached maximum entry limit.".into());
        }
        g.insert(id, entry.clone());
        self.persist_locked(&g)?;
        Ok(entry)
    }

    /// Inserts an already-sanitized migration entry only if `id` does not yet exist.
    pub fn insert_if_absent(&self, mut entry: MemoryEntry) -> Result<bool, String> {
        let safe_id = match sanitize_id(&entry.id) {
            Some(clean) => clean,
            None => {
                let prefix = entry.kind.as_str();
                normalize_or_hash_id(&format!("{prefix}/migrated"), &entry.id)
            }
        };
        entry.id = safe_id;
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if g.contains_key(&entry.id) {
            return Ok(false);
        }
        if entry.hlc_ms == 0 {
            let (ms, seq) = self.next_hlc(0);
            entry.hlc_ms = ms;
            entry.hlc_seq = seq;
        } else {
            self.observe_hlc(entry.hlc_ms, entry.hlc_seq);
        }
        g.insert(entry.id.clone(), entry);
        self.persist_locked(&g)?;
        Ok(true)
    }

    /// Marks an entry deleted with a CRDT tombstone so peers converge without resurrecting old copies.
    pub fn delete(&self, id: &str) -> Result<bool, String> {
        let Some(clean_id) = sanitize_id(id) else { return Ok(false) };
        let (hlc_ms, hlc_seq) = self.next_hlc(0);
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(prev) = g.get(&clean_id).cloned() else {
            return Ok(false);
        };
        if prev.deleted {
            return Ok(false);
        }
        g.insert(
            clean_id,
            MemoryEntry {
                content: String::new(),
                hlc_ms,
                hlc_seq,
                node_id: local_node_id(),
                deleted: true,
                ..prev
            },
        );
        self.persist_locked(&g)?;
        Ok(true)
    }

    /// Applies incoming CRDT entries using strict `(hlc_ms, hlc_seq, node_id)` Last-Write-Wins.
    /// Rejects non-deleted entries containing secrets, injections, or exfil patterns.
    pub fn merge_remote(&self, incoming: &[MemoryEntry]) -> Result<usize, String> {
        let mut merged = 0usize;
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        for entry in incoming {
            if !entry.deleted && validate_safe(&entry.title, &entry.content).is_err() {
                continue;
            }
            let wins = match g.get(&entry.id) {
                None => true,
                Some(cur) => entry.version() > cur.version(),
            };
            if wins {
                self.observe_hlc(entry.hlc_ms, entry.hlc_seq);
                if g.contains_key(&entry.id) || g.len() < MAX_ENTRIES {
                    g.insert(entry.id.clone(), entry.clone());
                    merged += 1;
                }
            }
        }
        if merged > 0 {
            self.persist_locked(&g)?;
        }
        Ok(merged)
    }

    pub fn list_json(&self, kind: Option<MemoryKind>, project: Option<&str>) -> Value {
        let proj_key = project.map(str::trim).filter(|s| !s.is_empty()).map(categories::path_key);
        let live = self.all_live();
        let mut counts = BTreeMap::new();
        for e in &live {
            *counts.entry(e.kind.as_str()).or_insert(0usize) += 1;
        }
        let mut rows: Vec<MemoryEntry> = live
            .into_iter()
            .filter(|e| kind.is_none_or(|k| e.kind == k))
            .filter(|e| proj_key.as_ref().is_none_or(|pk| e.project.as_deref().is_none_or(|ep| ep == pk)))
            .collect();
        rows.sort_by(|a, b| b.hlc_ms.cmp(&a.hlc_ms).then_with(|| a.id.cmp(&b.id)));
        let by_kind: Map<String, Value> = counts.into_iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        json!({
            "ok": true,
            "total": rows.len(),
            "by_kind": Value::Object(by_kind),
            "entries": rows.iter().map(MemoryEntry::to_json).collect::<Vec<_>>(),
            "sync": sync::status_json(),
        })
    }
}

/// Normalizes a project path into slash-separated segments with no leading/empty components.
pub fn clean_project_key(project: &str) -> String {
    let raw = categories::path_key(project).replace('\\', "/");
    raw.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/")
}

/// Builds a valid `sanitize_id`-compliant ID under `prefix`, hashing deterministically if over `MAX_ID_CHARS`.
pub fn normalize_or_hash_id(prefix: &str, rest: &str) -> String {
    let clean_prefix = prefix.trim().trim_matches('/');
    let clean_rest: String = rest
        .replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect::<Vec<_>>()
        .join("/");
    let candidate = if clean_rest.is_empty() {
        clean_prefix.to_string()
    } else if clean_prefix.is_empty() {
        clean_rest
    } else {
        format!("{clean_prefix}/{clean_rest}")
    };
    if let Some(valid) = sanitize_id(&candidate) {
        return valid;
    }
    let mut h = Sha256::new();
    h.update(rest.as_bytes());
    let hex: String = h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    if clean_prefix.is_empty() {
        format!("h-{hex}")
    } else {
        format!("{clean_prefix}/h-{hex}")
    }
}

/// Canonical memory id for project-scoped House rules.
pub fn project_rule_id(project: &str) -> String {
    normalize_or_hash_id("rule/project", &clean_project_key(project))
}

/// Reads About You from unified memory (falling back to `<home>/Knowledge/About you.md` when missing).
pub fn read_about_you(home: &Path) -> String {
    if home == PATHS.home {
        if let Some(entry) = MemoryStore::shared().get("about/you") {
            return entry.content;
        }
    }
    let path = crate::notes::all_dir(home).join("About you.md");
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
        return String::new();
    }
    let raw = fs::read_to_string(path).unwrap_or_default();
    if raw.trim().is_empty() { String::new() } else { raw.trim_end_matches(['\r', '\n']).to_string() }
}

/// Reads global and per-project House Rules `(global, project)` from unified memory with disk fallback.
pub fn read_house_rules(home: &Path, project: Option<&str>) -> (Option<String>, Option<String>) {
    let mem_global = if home == PATHS.home {
        MemoryStore::shared().get("rule/global").map(|e| e.content)
    } else {
        None
    };
    let mem_proj = if home == PATHS.home {
        project.and_then(|p| MemoryStore::shared().get(&project_rule_id(p)).map(|e| e.content))
    } else {
        None
    };
    let all = mem_global.or_else(|| fs::read_to_string(crate::notes::all_dir(home).join("House rules.md")).ok());
    let game = mem_proj.or_else(|| project.and_then(|p| fs::read_to_string(crate::projects::notes_dir(home, p).join("House rules.md")).ok()));
    (all, game)
}

/// Saves About You into unified memory (`about/you`) and wakes background peer sync.
pub fn write_about_you(text: &str) -> Result<Value, String> {
    let cleaned = text.trim_end_matches(['\r', '\n']);
    if cleaned.trim().is_empty() {
        let _ = MemoryStore::shared().delete("about/you")?;
        sync::notify();
        return Ok(json!({"ok": true, "used": 0, "cap": crate::agents::ABOUT_YOU_CAP}));
    }
    let entry = MemoryStore::shared().upsert("about/you", MemoryKind::About, "About you", cleaned, None, vec!["profile".into()], "user")?;
    sync::notify();
    Ok(json!({"ok": true, "used": entry.content.chars().count(), "cap": crate::agents::ABOUT_YOU_CAP}))
}

/// HTTP `GET /api/memory` handler.
pub fn api_get(kind: Option<&str>, project: Option<&str>, q: Option<&str>, include_guides: bool, limit: usize) -> Value {
    let mem = MemoryStore::shared();
    if let Some(query_str) = q.map(str::trim).filter(|s| !s.is_empty()) {
        let hits = search::search(mem, Some(&PATHS.kit), query_str, project, include_guides, limit.clamp(1, 50));
        return json!({
            "ok": true,
            "query": query_str,
            "hits": hits.iter().map(search::SearchHit::to_json).collect::<Vec<_>>(),
            "sync": sync::status_json(),
        });
    }
    let kind_filter = kind.and_then(MemoryKind::parse);
    mem.list_json(kind_filter, project)
}

/// HTTP `POST /api/memory` handler.
pub fn api_post(body: &Value) -> Value {
    let mem = MemoryStore::shared();
    let action = body["action"].as_str().unwrap_or("upsert").trim().to_ascii_lowercase();
    match action.as_str() {
        "search" => {
            let q = body["query"].as_str().unwrap_or("");
            let project = body["project"].as_str();
            let include_guides = body["include_guides"].as_bool().unwrap_or(false);
            let limit = body["limit"].as_u64().unwrap_or(12).clamp(1, 50) as usize;
            let hits = search::search(mem, Some(&PATHS.kit), q, project, include_guides, limit);
            json!({"ok": true, "hits": hits.iter().map(search::SearchHit::to_json).collect::<Vec<_>>()})
        }
        "delete" => {
            let id = body["id"].as_str().unwrap_or("");
            match mem.delete(id) {
                Ok(true) => {
                    sync::notify();
                    json!({"ok": true, "deleted": id})
                }
                Ok(false) => json!({"ok": false, "error": "Memory entry not found."}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        "upsert" => {
            let Some(kind) = body["kind"].as_str().and_then(MemoryKind::parse) else {
                return json!({"ok": false, "error": "Invalid memory kind (expected about, rule, note, or reflection)."});
            };
            let title = body["title"].as_str().unwrap_or("").trim();
            let content = body["content"].as_str().unwrap_or("");
            let project = body["project"].as_str().map(str::trim).filter(|s| !s.is_empty());
            let id = body["id"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| match kind {
                MemoryKind::About => "about/you".into(),
                MemoryKind::Rule => project.map(project_rule_id).unwrap_or_else(|| "rule/global".into()),
                MemoryKind::Note => format!("note/{}", remote_common::random_hex(6)),
                MemoryKind::Reflection => format!("reflection/{}", remote_common::random_hex(6)),
            });
            let tags: Vec<String> = body["tags"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            match mem.upsert(&id, kind, title, content, project, tags, "user") {
                Ok(entry) => {
                    sync::notify();
                    json!({"ok": true, "entry": entry.to_json()})
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        _ => json!({"ok": false, "error": "Unknown memory action."}),
    }
}
