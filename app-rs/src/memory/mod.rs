//! Unified persistent memory store (`<private>/memory/memory.db`).
//!
//! Replaces the 10 legacy memory/vault stores (`About you.md`, global & per-project `House rules.md`,
//! user/vault Markdown notes, server-agent & routine notepads/reflections) with one SQLite `0600`
//! store (`memory.db` with FTS5 index, auto-migrated from legacy `entries.json`), BM25 retrieval
//! (`search`), loss-free startup migration (`migrate`), and silent background CRDT peer sync (`sync`).

pub mod migrate;
pub mod search;
pub mod sync;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{categories, db, learning, paths::{self, PATHS}, remote_common};

const STORE_DIR: &str = "memory";
const DB_FILE: &str = "memory.db";
const LEGACY_ENTRIES_FILE: &str = "entries.json";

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

/// Isolated handle over `<dir>/memory.db` (auto-migrating legacy `<dir>/entries.json` on first open).
/// Global app calls use `MemoryStore::shared()`, while tests instantiate `MemoryStore::open(temp_dir)`
/// so real `<private>/memory/` is never mutated.
pub struct MemoryStore {
    dir: PathBuf,
    conn: Mutex<Option<Connection>>,
    entries: Mutex<BTreeMap<String, MemoryEntry>>,
    hlc_last: Mutex<(u64, u32)>,
    /// Changes on every write, so derived indexes (search) can reuse one build until the next change.
    rev: AtomicU64,
}

/// Source of every store revision, so two stores opened on one folder (a reopen) never share a revision number.
static NEXT_REV: AtomicU64 = AtomicU64::new(1);

static SHARED: LazyLock<MemoryStore> = LazyLock::new(|| MemoryStore::open(&store_dir()));

fn init_memory_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS memory_entries (
             id TEXT PRIMARY KEY,
             kind TEXT NOT NULL,
             title TEXT NOT NULL,
             content TEXT NOT NULL,
             project TEXT,
             tags_json TEXT NOT NULL,
             source TEXT NOT NULL,
             hlc_ms INTEGER NOT NULL,
             hlc_seq INTEGER NOT NULL,
             node_id TEXT NOT NULL,
             deleted INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_memory_live_hlc ON memory_entries(deleted, hlc_ms DESC, id);
         CREATE INDEX IF NOT EXISTS idx_memory_project ON memory_entries(deleted, project);
         CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
             id UNINDEXED,
             title,
             tags,
             content,
             tokenize = 'unicode61'
         );
         PRAGMA user_version = 1;",
    )
    .map_err(|e| format!("could not initialize memory sqlite schema: {e}"))
}

fn write_entry_tx(tx: &rusqlite::Transaction<'_>, entry: &MemoryEntry) -> Result<(), String> {
    let tags_json = serde_json::to_string(&entry.tags).unwrap_or_else(|_| "[]".into());
    tx.execute(
        "INSERT INTO memory_entries (id, kind, title, content, project, tags_json, source, hlc_ms, hlc_seq, node_id, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
             kind = excluded.kind,
             title = excluded.title,
             content = excluded.content,
             project = excluded.project,
             tags_json = excluded.tags_json,
             source = excluded.source,
             hlc_ms = excluded.hlc_ms,
             hlc_seq = excluded.hlc_seq,
             node_id = excluded.node_id,
             deleted = excluded.deleted",
        params![
            entry.id,
            entry.kind.as_str(),
            entry.title,
            entry.content,
            entry.project,
            tags_json,
            entry.source,
            entry.hlc_ms as i64,
            entry.hlc_seq as i64,
            entry.node_id,
            if entry.deleted { 1i64 } else { 0i64 },
        ],
    )
    .map_err(|e| format!("could not write memory row: {e}"))?;
    tx.execute("DELETE FROM memory_fts WHERE id = ?1", params![entry.id])
        .map_err(|e| format!("could not update memory fts: {e}"))?;
    if !entry.deleted {
        let tags_text = entry.tags.join(" ");
        tx.execute(
            "INSERT INTO memory_fts (id, title, tags, content) VALUES (?1, ?2, ?3, ?4)",
            params![entry.id, entry.title, tags_text, entry.content],
        )
        .map_err(|e| format!("could not insert memory fts: {e}"))?;
    }
    Ok(())
}

fn read_legacy_json_entries(path: &Path) -> Vec<MemoryEntry> {
    let Ok(raw) = fs::read_to_string(path) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else { return Vec::new() };
    let Some(arr) = v["entries"].as_array().or_else(|| v.as_array()) else { return Vec::new() };
    arr.iter().filter_map(MemoryEntry::from_json).collect()
}

fn load_all_from_conn(conn: &Connection) -> BTreeMap<String, MemoryEntry> {
    let mut map = BTreeMap::new();
    let Ok(mut stmt) = conn.prepare_cached(
        "SELECT id, kind, title, content, project, tags_json, source, hlc_ms, hlc_seq, node_id, deleted
         FROM memory_entries",
    ) else {
        return map;
    };
    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let kind_s: String = row.get(1)?;
        let title: String = row.get(2)?;
        let content: String = row.get(3)?;
        let project: Option<String> = row.get(4)?;
        let tags_json: String = row.get(5)?;
        let source: String = row.get(6)?;
        let hlc_ms: i64 = row.get(7)?;
        let hlc_seq: i64 = row.get(8)?;
        let node_id: String = row.get(9)?;
        let deleted: i64 = row.get(10)?;
        Ok((id, kind_s, title, content, project, tags_json, source, hlc_ms, hlc_seq, node_id, deleted))
    });
    if let Ok(iter) = rows {
        for r in iter.flatten() {
            let Some(kind) = MemoryKind::parse(&r.1) else { continue };
            let tags: Vec<String> = serde_json::from_str(&r.5).unwrap_or_default();
            let entry = MemoryEntry {
                id: r.0,
                kind,
                title: r.2,
                content: r.3,
                project: r.4,
                tags,
                source: r.6,
                hlc_ms: r.7.max(0) as u64,
                hlc_seq: r.8.clamp(0, u32::MAX as i64) as u32,
                node_id: r.9,
                deleted: r.10 != 0,
            };
            map.insert(entry.id.clone(), entry);
        }
    }
    map
}

fn open_and_init_memory_db(dir: &Path) -> Result<Connection, String> {
    let db_path = dir.join(DB_FILE);
    let mut conn = db::open_db(&db_path, true)?;
    init_memory_schema(&conn)?;

    let migrated: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'migrated_from_json'", [], |r| r.get(0))
        .optional()
        .map_err(|e| format!("could not read memory meta: {e}"))?;
    let legacy_path = dir.join(LEGACY_ENTRIES_FILE);
    if migrated.is_none() && legacy_path.is_file() {
        let legacy = read_legacy_json_entries(&legacy_path);
        let tx = conn.transaction().map_err(|e| format!("memory migration tx failed: {e}"))?;
        for entry in &legacy {
            let exists: Option<i64> = tx
                .query_row("SELECT 1 FROM memory_entries WHERE id = ?1", params![entry.id], |r| r.get(0))
                .optional()
                .map_err(|e| format!("memory migration check failed: {e}"))?;
            if exists.is_none() {
                write_entry_tx(&tx, entry)?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('migrated_from_json', '1')",
            [],
        )
        .map_err(|e| format!("memory migration meta write failed: {e}"))?;
        tx.commit().map_err(|e| format!("memory migration commit failed: {e}"))?;
    }
    Ok(conn)
}

impl MemoryStore {
    pub fn shared() -> &'static Self {
        &SHARED
    }

    pub fn open(dir: &Path) -> Self {
        let db_path = dir.join(DB_FILE);
        let legacy_path = dir.join(LEGACY_ENTRIES_FILE);
        let (conn, map) = if db_path.is_file() || legacy_path.is_file() {
            match open_and_init_memory_db(dir) {
                Ok(c) => {
                    let m = load_all_from_conn(&c);
                    (Some(c), m)
                }
                Err(_) => {
                    let mut m = BTreeMap::new();
                    for e in read_legacy_json_entries(&legacy_path) {
                        m.insert(e.id.clone(), e);
                    }
                    (None, m)
                }
            }
        } else {
            (None, BTreeMap::new())
        };
        let max_hlc = map.values().fold((0u64, 0u32), |acc, e| if (e.hlc_ms, e.hlc_seq) > acc { (e.hlc_ms, e.hlc_seq) } else { acc });
        MemoryStore {
            dir: dir.to_path_buf(),
            conn: Mutex::new(conn),
            entries: Mutex::new(map),
            hlc_last: Mutex::new(max_hlc),
            rev: AtomicU64::new(NEXT_REV.fetch_add(1, Ordering::Relaxed)),
        }
    }

    /// Changes on every store write (unique across stores in this process); an unchanged value means a derived index is still current.
    pub fn revision(&self) -> u64 {
        self.rev.load(Ordering::Relaxed)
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

    fn persist_entries(&self, touched: &[&MemoryEntry]) -> Result<(), String> {
        // The map has already changed, so bump before writing: a failed write still invalidates derived indexes.
        self.rev.store(NEXT_REV.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
        if touched.is_empty() {
            return Ok(());
        }
        ensure_private_dir(&self.dir)?;
        let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(open_and_init_memory_db(&self.dir)?);
        }
        let conn = guard.as_mut().expect("connection initialized");
        let tx = conn.transaction().map_err(|e| format!("could not start memory tx: {e}"))?;
        for entry in touched {
            write_entry_tx(&tx, entry)?;
        }
        tx.commit().map_err(|e| format!("could not commit memory tx: {e}"))?;
        #[cfg(unix)]
        db::set_private_db_perms(&self.dir.join(DB_FILE));
        Ok(())
    }

    /// Queries the embedded SQLite FTS5 index (`memory_fts`) with weighted BM25 (title 2.0, tags 1.5, content 1.0)
    /// and optional project affinity boost, returning `(id, score)` sorted highest first.
    #[allow(dead_code)]
    pub fn fts_search(&self, query: &str, project: Option<&str>, limit: usize) -> Vec<(String, f64)> {
        if limit == 0 {
            return Vec::new();
        }
        let mut terms: Vec<String> = Vec::new();
        let mut cur = String::new();
        for ch in query.chars() {
            if ch.is_ascii_alphanumeric() {
                cur.push(ch.to_ascii_lowercase());
            } else if !ch.is_ascii() && ch.is_alphanumeric() {
                cur.extend(ch.to_lowercase());
            } else if !cur.is_empty() {
                if cur.len() >= 2 && !terms.contains(&cur) {
                    terms.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
        }
        if cur.len() >= 2 && !terms.contains(&cur) {
            terms.push(cur);
        }
        let Some(fts_q) = db::fts5_or_query(terms.iter().map(String::as_str)) else {
            return Vec::new();
        };
        let proj_key = project.map(str::trim).filter(|s| !s.is_empty()).map(categories::path_key);
        let guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let Some(conn) = guard.as_ref() else { return Vec::new() };
        let Ok(mut stmt) = conn.prepare_cached(
            "SELECT f.id, -bm25(memory_fts, 0.0, 2.0, 1.5, 1.0) AS score, e.project
             FROM memory_fts f
             JOIN memory_entries e ON e.id = f.id
             WHERE memory_fts MATCH ?1 AND e.deleted = 0
             ORDER BY score DESC
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        let fetch_limit = (limit * 4).max(40) as i64;
        let mut scored: Vec<(String, f64)> = stmt
            .query_map(params![fts_q, fetch_limit], |row| {
                let id: String = row.get(0)?;
                let score: f64 = row.get(1)?;
                let proj: Option<String> = row.get(2)?;
                Ok((id, score.max(0.001), proj))
            })
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|(id, mut score, proj)| {
                if let Some(pk) = &proj_key {
                    match proj.as_deref() {
                        Some(ep) if ep == pk => score *= 1.35,
                        Some(_) => score *= 0.45,
                        None => {}
                    }
                }
                (id, score)
            })
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(limit);
        scored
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
        self.persist_entries(&[&entry])?;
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
        let persisted = entry.clone();
        g.insert(entry.id.clone(), entry);
        self.persist_entries(&[&persisted])?;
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
        let tombstone = MemoryEntry {
            content: String::new(),
            hlc_ms,
            hlc_seq,
            node_id: local_node_id(),
            deleted: true,
            ..prev
        };
        g.insert(clean_id, tombstone.clone());
        self.persist_entries(&[&tombstone])?;
        Ok(true)
    }

    /// Applies incoming CRDT entries using strict `(hlc_ms, hlc_seq, node_id)` Last-Write-Wins.
    /// Rejects non-deleted entries containing secrets, injections, or exfil patterns.
    pub fn merge_remote(&self, incoming: &[MemoryEntry]) -> Result<usize, String> {
        let mut changed: Vec<MemoryEntry> = Vec::new();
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
                    changed.push(entry.clone());
                }
            }
        }
        let merged = changed.len();
        if merged > 0 {
            let refs: Vec<&MemoryEntry> = changed.iter().collect();
            self.persist_entries(&refs)?;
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

/// RFC 3986 percent-encoding for URL query parameter values.
pub fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Builds `/api/memory?...` query path for forwarding desktop reads to the paired server.
pub fn build_memory_query(kind: Option<&str>, project: Option<&str>, q: Option<&str>, include_guides: bool, limit: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(k) = kind.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("kind={}", encode_query_component(k)));
    }
    if let Some(p) = project.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("project={}", encode_query_component(p)));
    }
    if let Some(qs) = q.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("q={}", encode_query_component(qs)));
    }
    if include_guides {
        parts.push("include_guides=1".into());
    }
    parts.push(format!("limit={}", limit.clamp(1, 50)));
    format!("/api/memory?{}", parts.join("&"))
}

const REMOTE_PROMPT_TTL: Duration = Duration::from_secs(60);
static REMOTE_ABOUT_CACHE: LazyLock<Mutex<(Option<Instant>, Option<String>)>> = LazyLock::new(|| Mutex::new((None, None)));
static REMOTE_RULES_CACHE: LazyLock<Mutex<(Option<Instant>, Value)>> = LazyLock::new(|| Mutex::new((None, Value::Null)));
static REFRESHING_ABOUT: AtomicBool = AtomicBool::new(false);
static REFRESHING_RULES: AtomicBool = AtomicBool::new(false);

#[cfg_attr(not(feature = "window"), allow(dead_code))]
fn refresh_cache_async<T: Clone + Send + 'static>(
    flag: &'static AtomicBool,
    cache: &'static LazyLock<Mutex<(Option<Instant>, T)>>,
    endpoint: &'static str,
    extract: fn(&Value) -> Option<T>,
) {
    if flag.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        struct Reset(&'static AtomicBool);
        impl Drop for Reset {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _reset = Reset(flag);
        let fetched = sync::primary_server_peer()
            .and_then(|peer| sync::remote_get(&peer.id, endpoint))
            .and_then(|v| extract(&v));
        let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
        let next_val = fetched.unwrap_or_else(|| g.1.clone());
        *g = (Some(Instant::now()), next_val);
    });
}

#[cfg_attr(not(feature = "window"), allow(dead_code))]
fn refresh_about_async() {
    refresh_cache_async(&REFRESHING_ABOUT, &REMOTE_ABOUT_CACHE, "/api/about-you", |v| {
        v["text"].as_str().map(|t| {
            let clean = t.trim_end_matches(['\r', '\n']);
            Some(if clean.trim().is_empty() { String::new() } else { clean.to_string() })
        })
    });
}

#[cfg_attr(not(feature = "window"), allow(dead_code))]
fn refresh_rules_async() {
    refresh_cache_async(&REFRESHING_RULES, &REMOTE_RULES_CACHE, "/api/memory?kind=rule&limit=50", |v| {
        (v["ok"].as_bool() == Some(true)).then(|| v.clone())
    });
}

/// Reads About You non-blockingly: on desktop builds paired with an always-on server, serves the
/// cached server copy (refreshing asynchronously in the background when older than 60s) and
/// falls back immediately to local unified memory / `About you.md`.
pub fn read_about_you(home: &Path) -> String {
    if home == PATHS.home {
        #[cfg(all(feature = "window", not(test)))]
        {
            let (stale, cached) = {
                let g = REMOTE_ABOUT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                let stale = g.0.is_none_or(|at| at.elapsed() >= REMOTE_PROMPT_TTL);
                (stale, g.1.clone())
            };
            if stale {
                refresh_about_async();
            }
            if let Some(t) = cached {
                return t;
            }
        }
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

/// Extracts `(global, project)` house rules from a server `GET /api/memory?kind=rule` JSON payload.
pub fn extract_house_rules_from_json(v: &Value, project: Option<&str>) -> Option<(Option<String>, Option<String>)> {
    if v["ok"].as_bool() != Some(true) {
        return None;
    }
    let entries = v["entries"].as_array()?;
    let proj_id = project.map(project_rule_id);
    let mut all = None;
    let mut game = None;
    for item in entries {
        let Some(id) = item["id"].as_str() else { continue };
        let Some(content) = item["content"].as_str() else { continue };
        if id == "rule/global" {
            all = Some(content.to_string());
        } else if proj_id.as_deref() == Some(id) {
            game = Some(content.to_string());
        }
    }
    Some((all, game))
}

/// Reads global and per-project House Rules `(global, project)` non-blockingly from the
/// cached paired server snapshot (refreshing asynchronously when older than 60s), with immediate
/// local unified memory + disk fallback.
pub fn read_house_rules(home: &Path, project: Option<&str>) -> (Option<String>, Option<String>) {
    if home == PATHS.home {
        #[cfg(all(feature = "window", not(test)))]
        {
            let (stale, cached) = {
                let g = REMOTE_RULES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                let stale = g.0.is_none_or(|at| at.elapsed() >= REMOTE_PROMPT_TTL);
                (stale, g.1.clone())
            };
            if stale {
                refresh_rules_async();
            }
            if !cached.is_null() && let Some(rules) = extract_house_rules_from_json(&cached, project) {
                return rules;
            }
        }
    }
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

/// Saves About You to the paired server (canonical) and mirrors to local cache, or saves locally when offline.
pub fn write_about_you(text: &str) -> Result<Value, String> {
    let cleaned = text.trim_end_matches(['\r', '\n']);
    if let Some(peer) = sync::primary_server_peer() {
        if let Some(v) = sync::remote_post(&peer.id, "/api/about-you", &json!({"text": text})) {
            if v["ok"].as_bool() == Some(true) {
                // Best-effort offline cache mirror; canonical copy is already on the server.
                if cleaned.trim().is_empty() {
                    let _ = MemoryStore::shared().delete("about/you");
                } else {
                    let _ = MemoryStore::shared().upsert("about/you", MemoryKind::About, "About you", cleaned, None, vec!["profile".into()], "user");
                }
                return Ok(v);
            }
            return Err(v["why"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .unwrap_or("Could not save About you on server.")
                .to_string());
        }
    }
    if cleaned.trim().is_empty() {
        let _ = MemoryStore::shared().delete("about/you")?;
        sync::notify();
        return Ok(json!({"ok": true, "used": 0, "cap": crate::agents::ABOUT_YOU_CAP}));
    }
    let entry = MemoryStore::shared().upsert("about/you", MemoryKind::About, "About you", cleaned, None, vec!["profile".into()], "user")?;
    sync::notify();
    Ok(json!({"ok": true, "used": entry.content.chars().count(), "cap": crate::agents::ABOUT_YOU_CAP}))
}

/// HTTP `GET /api/memory` handler (proxies to paired always-on server on desktop, local on server/offline).
pub fn api_get(kind: Option<&str>, project: Option<&str>, q: Option<&str>, include_guides: bool, limit: usize) -> Value {
    if let Some(peer) = sync::primary_server_peer() {
        let path = build_memory_query(kind, project, q, include_guides, limit);
        if let Some(mut v) = sync::remote_get(&peer.id, &path) {
            if v["ok"].as_bool() == Some(true) {
                if let Some(sync_obj) = v.get_mut("sync").and_then(Value::as_object_mut) {
                    sync_obj.insert("source".into(), json!("network"));
                    sync_obj.insert("server".into(), json!(peer.name));
                } else {
                    v["sync"] = json!({"source": "network", "server": peer.name});
                }
                return v;
            }
        }
    }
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

/// HTTP `POST /api/memory` handler (proxies writes/searches to paired always-on server on desktop).
pub fn api_post(body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("upsert").trim().to_ascii_lowercase();
    if let Some(peer) = sync::primary_server_peer() {
        if let Some(v) = sync::remote_post(&peer.id, "/api/memory", body) {
            if v["ok"].as_bool() == Some(true) {
                match action.as_str() {
                    "delete" => {
                        if let Some(id) = body["id"].as_str() {
                            let _ = MemoryStore::shared().delete(id);
                        }
                    }
                    "upsert" => {
                        if let Some(entry) = MemoryEntry::from_json(&v["entry"]) {
                            let _ = MemoryStore::shared().merge_remote(&[entry]);
                        }
                    }
                    _ => {}
                }
            }
            return v;
        }
    }
    let mem = MemoryStore::shared();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_query_percent_encodes_parameters() {
        let q = build_memory_query(Some("note"), Some("/Users/a b/proj"), Some("hello world & more"), true, 25);
        assert_eq!(
            q,
            "/api/memory?kind=note&project=%2FUsers%2Fa%20b%2Fproj&q=hello%20world%20%26%20more&include_guides=1&limit=25"
        );
    }

    #[test]
    fn extract_house_rules_parses_global_and_project_entries() {
        let proj = "/work/demo";
        let pid = project_rule_id(proj);
        let payload = json!({
            "ok": true,
            "entries": [
                { "id": "rule/global", "kind": "rule", "content": "Global rule" },
                { "id": pid, "kind": "rule", "content": "Project rule" }
            ]
        });
        let (all, game) = extract_house_rules_from_json(&payload, Some(proj)).unwrap();
        assert_eq!(all.as_deref(), Some("Global rule"));
        assert_eq!(game.as_deref(), Some("Project rule"));
    }

    #[test]
    fn sqlite_persists_migrates_legacy_json_and_tracks_fts5() {
        let dir = paths::test_dir("memory-sqlite");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Seed a legacy entries.json before opening the SQLite store.
        let legacy = json!({
            "version": 1,
            "entries": [
                {
                    "id": "note/legacy-1",
                    "kind": "note",
                    "title": "Audio routing",
                    "content": "Sidechain kick into sub bass bus in FL Studio.",
                    "project": "/work/music",
                    "tags": ["audio", "mix"],
                    "source": "user",
                    "hlc_ms": 1_700_000_000_000u64,
                    "hlc_seq": 2,
                    "node_id": "mac-1"
                },
                {
                    "id": "note/legacy-tombstone",
                    "kind": "note",
                    "title": "Old",
                    "content": "",
                    "tags": [],
                    "source": "user",
                    "hlc_ms": 1_700_000_000_001u64,
                    "hlc_seq": 0,
                    "node_id": "mac-1",
                    "deleted": true
                }
            ]
        });
        fs::write(dir.join(LEGACY_ENTRIES_FILE), legacy.to_string()).unwrap();

        let store = MemoryStore::open(&dir);
        assert!(dir.join(DB_FILE).is_file(), "opening with legacy entries.json creates memory.db");
        assert!(store.get("note/legacy-1").is_some());
        assert!(store.get("note/legacy-tombstone").is_none());
        assert_eq!(store.all_raw().len(), 2, "tombstone must survive migration for CRDT sync");

        // FTS5 finds the migrated note immediately.
        let hits = store.fts_search("sidechain bass", Some("/work/music"), 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "note/legacy-1");

        // Upsert a new note and delete the legacy one.
        store.upsert("note/new-sqlite", MemoryKind::Note, "Tiling WM", "Hyprland animations stay snappy", None, vec!["linux".into()], "user").unwrap();
        assert!(store.delete("note/legacy-1").unwrap());
        assert!(store.fts_search("sidechain", None, 5).is_empty(), "deleted entries must be removed from FTS5");
        assert_eq!(store.fts_search("Hyprland snappy", None, 5).len(), 1);

        // Reopen from disk: migrated_from_json prevents resurrecting deleted legacy entries.
        drop(store);
        let reopened = MemoryStore::open(&dir);
        assert!(reopened.get("note/legacy-1").is_none(), "deleted legacy entry must not resurrect from entries.json");
        assert_eq!(reopened.get("note/new-sqlite").unwrap().title, "Tiling WM");
        assert_eq!(reopened.fts_search("Hyprland", None, 5).len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
