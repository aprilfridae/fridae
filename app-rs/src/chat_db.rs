//! Embedded SQLite storage for chats, append-only chat events, open-chat state, and FTS5 full-text search.
//!
//! Stores chats in `<chats_dir>/chats.db` (WAL mode) with automatic, non-destructive import of any
//! legacy `<id>.json`, `deleted/<id>.json`, `moved/<id>.json`, and `_open.txt` files on disk.

use std::hash::{Hash, Hasher};

use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, params, types::Value as Cell};
use serde::{Serialize, Serializer};

use crate::prelude::*;
use crate::db;

pub const DB_FILE: &str = "chats.db";

const KNOWN_TOP_KEYS: &[&str] = &[
    "id",
    "name",
    "session",
    "project",
    "role",
    "expert",
    "expert_text",
    "parent",
    "team",
    "result_written",
    "ai",
    "model",
    "account",
    "account_name",
    "account_at",
    "account_pinned",
    "account_pick",
    "handover",
    "handover_summary",
    "carry",
    "carry_fallback",
    "pinned",
    "archived",
    "persistent",
    "agent_owner",
    "updated",
    "user_count",
    "queued",
    "unread",
    "snooze_until",
    "group",
    "root",
    "tree",
    "tree_borrowed",
    "tree_wanted",
    "events",
];

const TOOL_OUT_FTS_CHARS: usize = 2_000;

/// The events an open chat needs at hand from before the part it has in memory (`agents::log`): where its turns start
/// and how it stood, and those that are changed where they are.
const MARKS: &str = "('user', 'ai', 'model', 'account', 'account_pick', 'context', 'compact', 'question', 'changes')";

/// What is kept of one of `MARKS`: a message without its words, a turn's changes without its files, any other whole.
fn mark_of(kind: &str, payload: &str) -> Option<Value> {
    #[derive(serde::Deserialize)]
    struct Turn { turn: Option<u64> }
    if kind == "changes" {
        return Some(json!({"kind": kind, "turn": serde_json::from_str::<Turn>(payload).ok()?.turn}));
    }
    let mut mark: Value = parse_json(payload)?;
    if kind == "user" && let Some(m) = mark.as_object_mut() {
        m.retain(|k, _| matches!(k.as_str(), "kind" | "auto" | "steered" | "model_note" | "model_swap" | "model_told"));
    }
    Some(mark)
}

/// A column that holds JSON as text, or null when it holds none.
fn json_text<S: Serializer>(text: &Option<String>, out: S) -> std::result::Result<S::Ok, S::Error> {
    text.as_deref().and_then(parse_json).serialize(out)
}
fn no_json(text: &Option<String>) -> bool { text.as_deref().and_then(parse_json).is_none_or(|v| v.is_null()) }
fn is_off(flag: &bool) -> bool { !flag }

/// Metadata for one saved chat row (without its event log), which it is also told as (`to_full_json`).
#[derive(Clone, Debug, Serialize)]
pub struct ChatRecord {
    pub id: String,
    #[serde(skip)]
    pub state: String,
    pub name: String,
    pub session: Option<String>,
    pub project: Option<String>,
    pub role: Option<String>,
    pub expert: Option<String>,
    pub expert_text: Option<String>,
    pub parent: Option<String>,
    pub team: Option<String>,
    pub result_written: bool,
    pub ai: String,
    pub model: Option<String>,
    pub account: u8,
    pub account_name: Option<String>,
    pub account_at: f64,
    pub account_pinned: bool,
    pub account_pick: Option<String>,
    pub handover: Option<String>,
    #[serde(rename = "handover_summary", serialize_with = "json_text")]
    pub handover_summary_json: Option<String>,
    #[serde(rename = "carry", serialize_with = "json_text")]
    pub carry_json: Option<String>,
    pub carry_fallback: Option<String>,
    pub pinned: bool,
    pub archived: bool,
    pub persistent: bool,
    pub agent_owner: Option<String>,
    pub unread: bool,
    pub snooze_until: f64,
    pub group: Option<String>,
    pub root: Option<String>,
    #[serde(rename = "tree", serialize_with = "json_text", skip_serializing_if = "no_json")]
    pub tree_json: Option<String>,
    #[serde(skip_serializing_if = "is_off")]
    pub tree_borrowed: bool,
    #[serde(skip_serializing_if = "is_off")]
    pub tree_wanted: bool,
    pub updated: f64,
    pub user_count: usize,
    #[serde(skip)]
    pub queued_json: String,
    #[serde(skip)]
    pub extra_json: String,
}

/// The events a chat file holds.
fn events_in(d: &Value) -> Vec<Value> { d.items("events").filter(|e| e["kind"].is_string()).cloned().collect() }

impl ChatRecord {
    pub fn is_helper(&self) -> bool {
        self.parent.is_some() || self.team.is_some()
    }

    pub fn from_json(id_fallback: &str, state: &str, d: &Value) -> Self {
        let id = d.str("id").nonempty().unwrap_or(id_fallback).to_string();
        let name = d.str("name").nonempty().unwrap_or("Chat").to_string();
        let s_opt = |k: &str| d.owned(k);
        let b_or = |k: &str| d.flag(k);
        let user_count = d["user_count"].as_u64().map_or_else(|| d.items("events").filter(|e| e["kind"] == "user").count(), |n| n as usize);
        let json_of = |k: &str, fits: fn(&Value) -> bool| d.get(k).filter(|v| fits(v)).map(Value::to_string);
        let given = |v: &Value| !v.is_null();
        let tree_json = json_of("tree", Value::is_object);
        let tree_borrowed = tree_json.is_some() && b_or("tree_borrowed");
        let tree_wanted = tree_json.is_none() && b_or("tree_wanted");
        let extra: Object = d.as_object().into_iter().flatten().filter(|(k, _)| !KNOWN_TOP_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();

        ChatRecord {
            id,
            state: state.to_string(),
            name,
            session: s_opt("session"),
            project: s_opt("project"),
            role: s_opt("role"),
            expert: s_opt("expert"),
            expert_text: s_opt("expert_text"),
            parent: s_opt("parent"),
            team: s_opt("team"),
            result_written: b_or("result_written"),
            ai: d.str("ai").nonempty().unwrap_or("claude").to_string(),
            model: s_opt("model"),
            account: d.uint("account").min(u8::MAX as u64) as u8,
            account_name: s_opt("account_name"),
            account_at: d.float("account_at"),
            account_pinned: b_or("account_pinned"),
            account_pick: s_opt("account_pick"),
            handover: s_opt("handover"),
            handover_summary_json: json_of("handover_summary", given),
            carry_json: json_of("carry", given),
            carry_fallback: s_opt("carry_fallback"),
            pinned: b_or("pinned"),
            archived: b_or("archived"),
            persistent: b_or("persistent"),
            agent_owner: d.filled("agent_owner").owned(),
            unread: d["unread"] == true,
            snooze_until: d["snooze_until"].as_f64().filter(|t| t.is_finite() && *t > 0.0).unwrap_or(0.0),
            group: d.str("group").map(agents::group_name),
            root: d.str("root").nonempty().owned(),
            tree_json,
            tree_borrowed,
            tree_wanted,
            updated: d.float("updated"),
            user_count,
            queued_json: json_of("queued", Value::is_array).unwrap_or_else(|| "[]".into()),
            extra_json: Value::Object(extra).to_string(),
        }
    }

    /// Formats the compact sidebar/history summary matching `agents::SavedSummary`.
    #[cfg(test)]
    pub fn to_summary_json(&self) -> Value {
        let shown_name = if self.name.is_empty() { "Chat" } else { self.name.as_str() };
        let expert = if self.expert.is_some() {
            json!(self.name.split(':').next().unwrap_or("").trim())
        } else {
            Value::Null
        };
        let branch = self
            .tree_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .map(|v| v["branch"].clone())
            .unwrap_or(Value::Null);
        json!({
            "id": self.id,
            "name": shown_name,
            "project": self.project,
            "ai": if self.ai.is_empty() { "claude" } else { self.ai.as_str() },
            "updated": self.updated,
            "messages": self.user_count,
            "pinned": self.pinned,
            "archived": self.archived,
            "persistent": self.persistent,
            "agent_owner": self.agent_owner,
            "role": self.role,
            "parent": self.parent,
            "team": self.team,
            "expert": expert,
            "unread": self.unread,
            "snooze_until": self.snooze_until,
            "group": self.group,
            "root": self.root,
            "branch": branch,
        })
    }

    /// Reconstructs the full JSON object with the supplied `events` array.
    pub fn to_full_json(&self, events: Vec<Value>) -> Value {
        let mut o = match parse_json(&self.extra_json) { Some(Value::Object(extra)) => extra, _ => Map::new() };
        if let Ok(Value::Object(own)) = serde_json::to_value(self) { o.extend(own); }
        if let Some(Value::Array(q)) = parse_json(&self.queued_json) && !q.is_empty() { o.set("queued", Value::Array(q)); }
        o.set("events", Value::Array(events));
        Value::Object(o)
    }
}

/// Candidate match returned from `chat_fts`.
#[cfg(test)]
#[derive(Clone, Debug)]
pub struct FtsHit {
    pub chat_id: String,
    pub seq: i64,
    pub kind: String,
    pub body: String,
    pub rank: f64,
}

/// What `each` makes of every row a query finds; a row it can make nothing of is left out.
fn rows<T>(conn: &Connection, sql: &str, with: impl Params, each: impl FnMut(&Row<'_>) -> rusqlite::Result<T>) -> Result<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql).str_err()?;
    let found = stmt.query_map(with, each).str_err()?.filter_map(Result::ok).collect();
    Ok(found)
}

fn init_chat_schema(conn: &Connection) -> Result {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS chats (
             id TEXT PRIMARY KEY,
             state TEXT NOT NULL DEFAULT 'active',
             name TEXT NOT NULL DEFAULT 'Chat',
             session TEXT,
             project TEXT,
             role TEXT,
             expert TEXT,
             expert_text TEXT,
             parent TEXT,
             team TEXT,
             result_written INTEGER NOT NULL DEFAULT 0,
             ai TEXT NOT NULL DEFAULT 'claude',
             model TEXT,
             account INTEGER NOT NULL DEFAULT 0,
             account_name TEXT,
             account_at REAL NOT NULL DEFAULT 0.0,
             account_pinned INTEGER NOT NULL DEFAULT 0,
             account_pick TEXT,
             handover TEXT,
             handover_summary_json TEXT,
             carry_json TEXT,
             carry_fallback TEXT,
             pinned INTEGER NOT NULL DEFAULT 0,
             archived INTEGER NOT NULL DEFAULT 0,
             persistent INTEGER NOT NULL DEFAULT 0,
             agent_owner TEXT,
             updated REAL NOT NULL DEFAULT 0.0,
             user_count INTEGER NOT NULL DEFAULT 0,
             queued_json TEXT NOT NULL DEFAULT '[]',
             extra_json TEXT NOT NULL DEFAULT '{}',
             unread INTEGER NOT NULL DEFAULT 0,
             snooze_until REAL NOT NULL DEFAULT 0.0,
             chat_group TEXT,
             root TEXT,
             tree_json TEXT,
             tree_borrowed INTEGER NOT NULL DEFAULT 0,
             tree_wanted INTEGER NOT NULL DEFAULT 0,
             rev INTEGER NOT NULL DEFAULT 0
         );",
    )
    .context("could not initialize chats sqlite schema")?;

    let cols: Vec<String> = rows(conn, "PRAGMA table_info(chats)", [], |r| r.get(1)).context("could not read chats sqlite schema")?;
    for (col, ty) in [
        ("unread", "INTEGER NOT NULL DEFAULT 0"),
        ("snooze_until", "REAL NOT NULL DEFAULT 0.0"),
        ("chat_group", "TEXT"),
        ("root", "TEXT"),
        ("tree_json", "TEXT"),
        ("tree_borrowed", "INTEGER NOT NULL DEFAULT 0"),
        ("tree_wanted", "INTEGER NOT NULL DEFAULT 0"),
        ("rev", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !cols.iter().any(|c| c == col) {
            conn.execute(&format!("ALTER TABLE chats ADD COLUMN {col} {ty}"), [])
                .map_err(|e| format!("could not migrate chats.{col}: {e}"))?;
        }
    }

    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_chats_state_arch_upd ON chats(state, archived, updated DESC);
         CREATE INDEX IF NOT EXISTS idx_chats_state_upd ON chats(state, updated DESC);
         CREATE INDEX IF NOT EXISTS idx_chats_project ON chats(state, project, updated DESC);
         CREATE TABLE IF NOT EXISTS chat_events (
             chat_id TEXT NOT NULL,
             seq INTEGER NOT NULL,
             kind TEXT NOT NULL,
             payload_json TEXT NOT NULL,
             PRIMARY KEY (chat_id, seq),
             FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
         );
         CREATE VIRTUAL TABLE IF NOT EXISTS chat_fts USING fts5(
             chat_id UNINDEXED,
             seq UNINDEXED,
             kind UNINDEXED,
             body,
             tokenize = 'unicode61'
         );
         CREATE TABLE IF NOT EXISTS open_chats (
             pos INTEGER PRIMARY KEY,
             chat_id TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS legacy_imports (
             rel_path TEXT PRIMARY KEY,
             mtime_ns INTEGER NOT NULL,
             size INTEGER NOT NULL,
             chat_id TEXT NOT NULL,
             sqlite_touched INTEGER NOT NULL DEFAULT 0
         );
         PRAGMA user_version = 2;",
    )
    .context("could not initialize chats sqlite indexes")
}

fn row_to_record(row: &Row<'_>) -> rusqlite::Result<ChatRecord> {
    Ok(ChatRecord {
        id: row.get(0)?,
        state: row.get(1)?,
        name: row.get(2)?,
        session: row.get(3)?,
        project: row.get(4)?,
        role: row.get(5)?,
        expert: row.get(6)?,
        expert_text: row.get(7)?,
        parent: row.get(8)?,
        team: row.get(9)?,
        result_written: row.get(10)?,
        ai: row.get(11)?,
        model: row.get(12)?,
        account: row.get::<_, i64>(13)?.clamp(0, u8::MAX as i64) as u8,
        account_name: row.get(14)?,
        account_at: row.get(15)?,
        account_pinned: row.get(16)?,
        account_pick: row.get(17)?,
        handover: row.get(18)?,
        handover_summary_json: row.get(19)?,
        carry_json: row.get(20)?,
        carry_fallback: row.get(21)?,
        pinned: row.get(22)?,
        archived: row.get(23)?,
        persistent: row.get(24)?,
        agent_owner: row.get(25)?,
        updated: row.get(26)?,
        user_count: row.get::<_, i64>(27)?.max(0) as usize,
        queued_json: row.get(28)?,
        extra_json: row.get(29)?,
        unread: row.get(30)?,
        snooze_until: row.get(31)?,
        group: row.get(32)?,
        root: row.get(33)?,
        tree_json: row.get(34)?,
        tree_borrowed: row.get(35)?,
        tree_wanted: row.get(36)?,
    })
}

const SELECT_CHAT_COLS: &str = "id, state, name, session, project, role, expert, expert_text, parent, team,
    result_written, ai, model, account, account_name, account_at, account_pinned, account_pick,
    handover, handover_summary_json, carry_json, carry_fallback, pinned, archived, persistent,
    agent_owner, updated, user_count, queued_json, extra_json,
    unread, snooze_until, chat_group, root, tree_json, tree_borrowed, tree_wanted";

/// The saved chat with this id that is not deleted or moved away.
fn active_record(conn: &Connection, id: &str) -> Result<Option<ChatRecord>> {
    conn.prepare_cached(&format!("SELECT {SELECT_CHAT_COLS} FROM chats WHERE id = ?1 AND state = 'active'"))
        .and_then(|mut s| s.query_row([id], row_to_record).optional())
        .str_err()
}

const SELECT_SUMMARY_COLS: &str = "id, name, project, ai, updated, user_count, pinned, archived, persistent,
    agent_owner, role, parent, team, expert, unread, snooze_until, chat_group, root, tree_json";

#[derive(serde::Deserialize)]
struct TreeBranchOnly {
    #[serde(default)]
    branch: Option<Value>,
}

fn row_to_summary(row: &Row<'_>) -> rusqlite::Result<(String, Value)> {
    let text = |at: usize| row.get::<_, Option<String>>(at);
    let flag = |at: usize| row.get::<_, bool>(at);
    let real = |at: usize| row.get::<_, f64>(at);
    let (id, name, ai): (String, String, String) = (row.get(0)?, row.get(1)?, row.get(3)?);
    let expert = text(13)?.map(|_| name.split(':').next().unwrap_or("").trim());
    let branch = text(18)?.and_then(|s| serde_json::from_str::<TreeBranchOnly>(&s).ok()).and_then(|t| t.branch);
    let val = json!({
        "id": id,
        "name": if name.is_empty() { "Chat" } else { &name },
        "project": text(2)?,
        "ai": if ai.is_empty() { "claude" } else { &ai },
        "updated": real(4)?,
        "messages": row.get::<_, i64>(5)?.max(0),
        "pinned": flag(6)?,
        "archived": flag(7)?,
        "persistent": flag(8)?,
        "agent_owner": text(9)?,
        "role": text(10)?,
        "parent": text(11)?,
        "team": text(12)?,
        "expert": expert,
        "unread": flag(14)?,
        "snooze_until": real(15)?,
        "group": text(16)?,
        "root": text(17)?,
        "branch": branch,
    });
    Ok((id, val))
}

/// The words of an event the full-text index has.
fn fts_unit_for_event(ev: &Value) -> Option<(&'static str, &str)> {
    let (kind, words) = match ev.str("kind")? {
        "user" => ("user", &ev["text"]),
        "text" => ("text", &ev["text"]),
        "tool" => ("tool", if ev["label"].is_string() { &ev["label"] } else { &ev["text"] }),
        "tool_out" => ("tool_out", if ev["tail"].is_string() { &ev["tail"] } else { &ev["text"] }),
        _ => return None,
    };
    let text = words.as_str()?.trim();
    let cut = text.char_indices().nth(TOOL_OUT_FTS_CHARS).filter(|_| kind == "tool_out").map_or(text.len(), |(i, _)| i);
    Some((kind, &text[..cut])).filter(|(_, t)| !t.is_empty())
}

fn upsert_chat_header_tx(tx: &Transaction<'_>, rec: &ChatRecord) -> Result {
    tx.prepare_cached(
        "INSERT INTO chats (
             id, state, name, session, project, role, expert, expert_text, parent, team,
             result_written, ai, model, account, account_name, account_at, account_pinned, account_pick,
             handover, handover_summary_json, carry_json, carry_fallback, pinned, archived, persistent,
             agent_owner, updated, user_count, queued_json, extra_json,
             unread, snooze_until, chat_group, root, tree_json, tree_borrowed, tree_wanted, rev
         ) VALUES (
             ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
             ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
             ?19, ?20, ?21, ?22, ?23, ?24, ?25,
             ?26, ?27, ?28, ?29, ?30,
             ?31, ?32, ?33, ?34, ?35, ?36, ?37, 0
         )
         ON CONFLICT(id) DO UPDATE SET
             state = excluded.state,
             name = excluded.name,
             session = excluded.session,
             project = excluded.project,
             role = excluded.role,
             expert = excluded.expert,
             expert_text = excluded.expert_text,
             parent = excluded.parent,
             team = excluded.team,
             result_written = excluded.result_written,
             ai = excluded.ai,
             model = excluded.model,
             account = excluded.account,
             account_name = excluded.account_name,
             account_at = excluded.account_at,
             account_pinned = excluded.account_pinned,
             account_pick = excluded.account_pick,
             handover = excluded.handover,
             handover_summary_json = excluded.handover_summary_json,
             carry_json = excluded.carry_json,
             carry_fallback = excluded.carry_fallback,
             pinned = excluded.pinned,
             archived = excluded.archived,
             persistent = excluded.persistent,
             agent_owner = excluded.agent_owner,
             updated = excluded.updated,
             user_count = excluded.user_count,
             queued_json = excluded.queued_json,
             extra_json = excluded.extra_json,
             unread = excluded.unread,
             snooze_until = excluded.snooze_until,
             chat_group = excluded.chat_group,
             root = excluded.root,
             tree_json = excluded.tree_json,
             tree_borrowed = excluded.tree_borrowed,
             tree_wanted = excluded.tree_wanted,
             rev = chats.rev + 1",
    )
    .context("prepare chat header failed")?
    .execute(params![
            rec.id,
            rec.state,
            rec.name,
            rec.session,
            rec.project,
            rec.role,
            rec.expert,
            rec.expert_text,
            rec.parent,
            rec.team,
            rec.result_written,
            rec.ai,
            rec.model,
            i64::from(rec.account),
            rec.account_name,
            rec.account_at,
            rec.account_pinned,
            rec.account_pick,
            rec.handover,
            rec.handover_summary_json,
            rec.carry_json,
            rec.carry_fallback,
            rec.pinned,
            rec.archived,
            rec.persistent,
            rec.agent_owner,
            rec.updated,
            rec.user_count as i64,
            rec.queued_json,
            rec.extra_json,
            rec.unread,
            rec.snooze_until,
            rec.group,
            rec.root,
            rec.tree_json,
            rec.tree_borrowed,
            rec.tree_wanted,
        ],
    )
    .map_err(|e| format!("could not upsert chat {}: {e}", rec.id))?;
    Ok(())
}

/// How many events a chat has: they are numbered from 0 without gaps.
fn event_count(conn: &Connection, chat_id: &str) -> Result<usize> {
    conn.prepare_cached("SELECT coalesce(max(seq) + 1, 0) FROM chat_events WHERE chat_id = ?1")
        .and_then(|mut s| s.query_row(params![chat_id], |r| r.get::<_, u32>(0)))
        .map(|n| n as usize)
        .context("count chat events failed")
}

/// Take a chat's rows numbered `seqs` (-1 is its name) out of the full-text index. They are found in the table the
/// index keeps its text in: asked for one chat's rows, the index itself reads those of every chat, slowly.
fn forget_words(conn: &Connection, chat_id: &str, seqs: std::ops::RangeInclusive<i64>) -> Result {
    conn.prepare_cached("DELETE FROM chat_fts WHERE rowid IN (SELECT id FROM chat_fts_content WHERE c0 = ?1 AND c1 BETWEEN ?2 AND ?3)")
        .and_then(|mut s| s.execute(params![chat_id, seqs.start(), seqs.end()]))
        .map(|_| ())
        .context("could not trim chat_fts")
}
const ALL_ROWS: std::ops::RangeInclusive<i64> = -1..=i64::MAX;

/// Put one text of a chat in the full-text index.
fn index_words(conn: &Connection, chat_id: &str, seq: i64, kind: &str, body: &str) -> Result {
    if body.trim().is_empty() { return Ok(()); }
    conn.prepare_cached("INSERT INTO chat_fts (chat_id, seq, kind, body) VALUES (?1, ?2, ?3, ?4)")
        .and_then(|mut s| s.execute(params![chat_id, seq, kind, body]))
        .map(|_| ())
        .context("insert chat_fts failed")
}

/// `changed` rows of a chat were changed here: its old file no longer says how it stands.
fn touched(tx: &Transaction<'_>, id: &str, changed: usize) -> usize {
    if changed > 0 { let _ = tx.execute("UPDATE legacy_imports SET sqlite_touched = 1 WHERE chat_id = ?1", [id]); }
    changed
}

fn save_chat_events_tx(
    tx: &Transaction<'_>,
    rec: &ChatRecord,
    tail_events: &[Value],
    start_seq: usize,
    edits: &[(usize, Value)],
    any_legacy: bool,
) -> Result<bool> {
    let old: Option<(String, String)> = tx
        .prepare_cached("SELECT state, name FROM chats WHERE id = ?1")
        .context("prepare chat lookup failed")?
        .query_row(params![rec.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .context("read chat state failed")?;
    let prev_count = event_count(tx, &rec.id)?;

    // The caller only cloned the tail; if SQLite is missing rows before `start_seq`,
    // signal it to fall back to a full save instead of silently leaving a gap.
    if prev_count < start_seq {
        return Ok(false);
    }

    upsert_chat_header_tx(tx, rec)?;

    if prev_count > start_seq {
        tx.execute("DELETE FROM chat_events WHERE chat_id = ?1 AND seq >= ?2", params![rec.id, start_seq as i64])
            .context("could not trim chat_events")?;
        forget_words(tx, &rec.id, start_seq as i64..=i64::MAX)?;
    }

    // The title is indexed again only when it changed: an autosave every few seconds must not churn the index.
    let active = rec.state == "active";
    match &old {
        Some((state, name)) if active && *state == rec.state && *name == rec.name => {}
        Some(_) if active => forget_words(tx, &rec.id, -1..=-1).and_then(|()| index_words(tx, &rec.id, -1, "title", &rec.name))?,
        None if active => index_words(tx, &rec.id, -1, "title", &rec.name)?,
        Some((state, _)) if state == "active" => forget_words(tx, &rec.id, ALL_ROWS)?,
        _ => {}
    }

    // (the events changed where they are, `chat_db::MARKS`, are none the index has words of)
    for (seq, ev) in edits {
        tx.prepare_cached("UPDATE chat_events SET kind = ?3, payload_json = ?4 WHERE chat_id = ?1 AND seq = ?2")
            .and_then(|mut s| s.execute(params![rec.id, *seq as i64, ev.str("kind"), ev.to_string()]))
            .context("update chat_event failed")?;
    }
    if !tail_events.is_empty() {
        let mut ins_ev = tx
            .prepare_cached(
                "INSERT OR REPLACE INTO chat_events (chat_id, seq, kind, payload_json) VALUES (?1, ?2, ?3, ?4)",
            )
            .context("prepare chat_events failed")?;
        for (i, ev) in tail_events.iter().enumerate() {
            let seq = (start_seq + i) as i64;
            let kind = ev.text("kind");
            let payload = serde_json::to_string(ev).context("serialize event failed")?;
            ins_ev
                .execute(params![rec.id, seq, kind, payload])
                .context("insert chat_event failed")?;
            if active && let Some((fts_kind, body)) = fts_unit_for_event(ev) {
                index_words(tx, &rec.id, seq, fts_kind, body)?;
            }
        }
    }

    if any_legacy || start_seq == 0 { touched(tx, &rec.id, 1); }
    Ok(true)
}

/// Takes a chat out of the database, with its events and its words.
fn drop_chat_tx(tx: &Transaction<'_>, id: &str) -> Result<usize> {
    let _ = forget_words(tx, id, ALL_ROWS);
    tx.execute("DELETE FROM chats WHERE id = ?1", [id]).str_err()
}

/// The open chats, in order. Written once, they are no longer taken from `_open.txt`.
fn write_open_tx(tx: &Transaction<'_>, ids: &[String]) -> Result {
    for (pos, id) in ids.iter().enumerate() {
        tx.execute("INSERT OR REPLACE INTO open_chats (pos, chat_id) VALUES (?1, ?2)", params![pos as i64, id]).context("insert open_chat failed")?;
    }
    tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('migrated_open_txt', '1')", []).map(drop).context("record open_txt meta failed")
}

fn rebuild_fts_for_chat_tx(tx: &Transaction<'_>, chat_id: &str) -> Result {
    forget_words(tx, chat_id, ALL_ROWS)?;
    let row: Option<(String, String)> = tx
        .query_row("SELECT state, name FROM chats WHERE id = ?1", params![chat_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .context("read chat state failed")?;
    let Some((_, name)) = row.filter(|(state, _)| state == "active") else { return Ok(()) };
    index_words(tx, chat_id, -1, "title", &name)?;
    let events: Vec<(i64, String)> = rows(tx, "SELECT seq, payload_json FROM chat_events WHERE chat_id = ?1 ORDER BY seq ASC", [chat_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .context("query events for fts failed")?;
    for (seq, payload) in events {
        if let Ok(ev) = serde_json::from_str::<Value>(&payload) && let Some((kind, body)) = fts_unit_for_event(&ev) {
            index_words(tx, chat_id, seq, kind, body)?;
        }
    }
    Ok(())
}

/// How many saved chats a list holds, the newest. Importing brings in years of them at once.
const LISTED_MOST: usize = 2_000;

fn query_summaries_locked(
    conn: &Connection,
    state: &str,
    open_set: &HashSet<&str>,
    archived: Option<bool>,
) -> Result<Vec<Value>> {
    let limit = (LISTED_MOST + open_set.len()) as i64;
    let which = if archived.is_some() { "archived = ?2" } else { "?2 IS NULL" };
    let sql = format!(
        "SELECT {SELECT_SUMMARY_COLS} FROM chats
         WHERE state = ?1 AND persistent = 0 AND (agent_owner IS NULL OR trim(agent_owner) = '')
           AND {which}
         ORDER BY updated DESC
         LIMIT ?3"
    );
    let found = rows(conn, &sql, params![state, archived, limit], row_to_summary)?;
    Ok(found.into_iter().filter(|(id, _)| !open_set.contains(id.as_str())).map(|(_, summary)| summary).take(LISTED_MOST).collect())
}

fn mtime_ns(meta: &fs::Metadata) -> i64 { paths::changed(meta).as_nanos().min(i64::MAX as u128) as i64 }

fn file_sig(path: &Path) -> Option<(i64, i64)> {
    let meta = fs::metadata(path).ok()?;
    Some((mtime_ns(&meta), meta.len().min(i64::MAX as u64) as i64))
}

#[cfg(unix)]
fn path_inode(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path).ok()?;
    Some((m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn path_inode(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|_| (0, 0))
}

struct ConnSlot {
    conn: Connection,
    #[cfg(unix)]
    ino: Option<(u64, u64)>,
    initial_synced: bool,
    last_dir_sig: Option<(i64, i64, i64, i64)>,
    any_legacy: bool,
    last_legacy_sync: Option<Instant>,
}

fn dir_mtime_ns(path: &Path) -> i64 {
    fs::metadata(path).map_or(-1, |m| mtime_ns(&m))
}

/// Thread-safe handle to `<dir>/chats.db`.
pub struct ChatDb {
    dir: PathBuf,
    slot: Mutex<Option<ConnSlot>>,
    rev: AtomicU64,
    any_legacy: AtomicBool,
}

static REGISTRY: LazyLock<Mutex<HashMap<PathBuf, Arc<ChatDb>>>> = LazyLock::new(Default::default);

const STAMP_COLS: &str = "c.updated, c.name, c.archived, c.rev, c.project,
    (SELECT coalesce(max(e.seq) + 1, 0) FROM chat_events e WHERE e.chat_id = c.id), c.id";

/// What changes when a chat does, and how many events it has.
fn row_to_stamp(r: &Row<'_>) -> rusqlite::Result<(u64, u64)> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    r.get::<_, String>(1)?.hash(&mut h);
    r.get::<_, bool>(2)?.hash(&mut h);
    r.get::<_, f64>(0)?.to_bits().hash(&mut h);
    r.get::<_, i64>(3)?.hash(&mut h);
    r.get::<_, Option<String>>(4)?.hash(&mut h);
    Ok((h.finish(), r.get::<_, i64>(5)?.max(0) as u64))
}

impl ChatDb {
    /// Preserve conversations, including their ids and messages, as normal chats. All but `keep`: the master Bot's is meant to stand.
    pub fn release_legacy_chats(&self, keep: &str) -> Result {
        if !self.db_path().is_file() && !self.has_legacy_json() { return Ok(()); }
        self.with_conn(false, true, |conn| {
            conn.execute("UPDATE chats SET persistent=0, agent_owner=NULL, rev=rev+1 WHERE (persistent<>0 OR agent_owner IS NOT NULL) AND id<>?1", [keep])
                .map(|_| ()).str_err()
        })
    }

    pub fn shared() -> Arc<Self> {
        Self::for_dir(&paths::work("chats"))
    }

    pub fn for_dir(dir: &Path) -> Arc<Self> {
        let mut reg = lock(&REGISTRY);
        if let Some(existing) = reg.get(dir) {
            return existing.clone();
        }
        let handle = Arc::new(ChatDb {
            dir: dir.to_path_buf(),
            slot: Mutex::new(None),
            rev: AtomicU64::new(1),
            any_legacy: AtomicBool::new(false),
        });
        if reg.len() > 64 {
            reg.clear();
        }
        reg.insert(dir.to_path_buf(), handle.clone());
        handle
    }

    pub fn generation(&self) -> u64 {
        self.rev.load(Ordering::Relaxed)
    }

    fn bump_gen(&self) {
        self.rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    fn current_dir_sig(&self) -> (i64, i64, i64, i64) {
        (
            dir_mtime_ns(&self.dir),
            dir_mtime_ns(&self.dir.join("deleted")),
            dir_mtime_ns(&self.dir.join("moved")),
            dir_mtime_ns(&self.dir.join("_open.txt")),
        )
    }

    fn with_conn<T>(&self, create_if_missing: bool, sync_legacy: bool, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let db_path = self.db_path();
        if !create_if_missing && !db_path.is_file() && !self.has_legacy_json() {
            bail!("chats db does not exist");
        }
        let mut guard = lock(&self.slot);
        let needs_open = match guard.as_ref() {
            None => true,
            Some(slot) => {
                #[cfg(unix)]
                {
                    let cur = path_inode(&db_path);
                    cur.is_none() || cur != slot.ino
                }
                #[cfg(not(unix))]
                {
                    !db_path.is_file()
                }
            }
        };
        if needs_open {
            let conn = db::open_db(&db_path, false)?;
            init_chat_schema(&conn)?;
            #[cfg(unix)]
            let ino = path_inode(&db_path);
            *guard = Some(ConnSlot {
                conn,
                #[cfg(unix)]
                ino,
                initial_synced: false,
                last_dir_sig: None,
                any_legacy: false,
                last_legacy_sync: None,
            });
        }
        let slot = guard.as_mut().expect("connection open");
        let must_sync = !slot.initial_synced || sync_legacy;
        if must_sync {
            let sig = self.current_dir_sig();
            let should_sync = !slot.initial_synced
                || slot.last_dir_sig != Some(sig)
                || (slot.any_legacy
                    && (cfg!(test)
                        || slot
                            .last_legacy_sync
                            .is_none_or(|t| t.elapsed() >= secs(5))));
            if should_sync {
                slot.any_legacy = self.sync_legacy_locked(&mut slot.conn)?;
                self.any_legacy.store(slot.any_legacy, Ordering::Relaxed);
                slot.last_legacy_sync = Some(Instant::now());
            }
            slot.initial_synced = true;
            slot.last_dir_sig = Some(sig);
        }
        f(&mut slot.conn)
    }

    /// Reads with `f`: nothing when there is no database, or when it cannot be read.
    fn look<T: Default>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> T { self.with_conn(false, true, f).unwrap_or_default() }

    /// Changes one chat in a transaction of its own; true when `work` changed a row.
    fn change(&self, chat_id: &str, work: impl FnOnce(&Transaction<'_>, &str) -> Result<usize>) -> bool {
        let id = paths::base_name(chat_id);
        self.look(|conn| {
            let tx = conn.transaction().str_err()?;
            let changed = work(&tx, &id)? > 0;
            tx.commit().str_err()?;
            if changed { self.bump_gen(); }
            Ok(changed)
        })
    }

    fn has_legacy_json(&self) -> bool {
        let any_in = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|e| e == "json"));
        any_in(&self.dir) || any_in(&self.dir.join("deleted")) || any_in(&self.dir.join("moved")) || self.dir.join("_open.txt").is_file()
    }

    /// Automatically imports any new or externally-modified legacy `.json` chat files and `_open.txt`.
    /// Returns `true` if any legacy `.json` files exist on disk in the watched folders.
    fn sync_legacy_locked(&self, conn: &mut Connection) -> Result<bool> {
        let mut candidates: Vec<(String, &'static str, PathBuf, i64, i64)> = Vec::new();
        for (prefix, state, folder) in [
            ("", "active", self.dir.clone()),
            ("deleted/", "deleted", self.dir.join("deleted")),
            ("moved/", "moved", self.dir.join("moved")),
        ] {
            let Ok(rd) = fs::read_dir(&folder) else { continue };
            for ent in rd.flatten() {
                let path = ent.path();
                if !path.extension().is_some_and(|e| e == "json") {
                    continue;
                }
                let Some(fname) = path.name_text() else { continue };
                let Some((mtime_ns, size)) = file_sig(&path) else { continue };
                let rel = format!("{prefix}{fname}");
                candidates.push((rel, state, path, mtime_ns, size));
            }
        }

        let seen_rels: HashSet<String> = candidates.iter().map(|c| c.0.clone()).collect();
        let known: HashMap<String, (i64, i64, String, bool)> =
            rows(conn, "SELECT rel_path, mtime_ns, size, chat_id, sqlite_touched FROM legacy_imports", [], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))
                .unwrap_or_default().into_iter().collect();

        // If an externally-managed legacy active .json file was removed before SQLite ever touched it, remove its row too.
        let vanished: Vec<(String, String)> = known
            .iter()
            .filter(|(rel, (_, _, _, touched))| !*touched && !rel.contains('/') && !seen_rels.contains(rel.as_str()))
            .map(|(rel, (_, _, cid, _))| (rel.clone(), cid.clone()))
            .collect();
        if !vanished.is_empty() {
            let tx = conn.transaction().context("legacy vanish tx failed")?;
            for (rel, cid) in &vanished {
                let _ = drop_chat_tx(&tx, cid);
                let _ = tx.execute("DELETE FROM legacy_imports WHERE rel_path = ?1", params![rel]);
            }
            tx.commit().context("legacy vanish commit failed")?;
            self.bump_gen();
        }

        let any_legacy = !candidates.is_empty();
        let todo: Vec<_> = candidates.into_iter().filter(|(rel, _, _, mt, sz)| known.get(rel).is_none_or(|k| (k.0, k.1) != (*mt, *sz))).collect();
        if !todo.is_empty() {
            let tx = conn.transaction().context("legacy import tx failed")?;
            for (rel, state, path, mt, sz) in todo {
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
                let Some(val) = read_json(&path).filter(Value::is_object) else { continue };
                let rec = ChatRecord::from_json(stem, state, &val);
                save_chat_events_tx(&tx, &rec, &events_in(&val), 0, &[], true)?;
                tx.execute(
                    "INSERT OR REPLACE INTO legacy_imports (rel_path, mtime_ns, size, chat_id, sqlite_touched) VALUES (?1, ?2, ?3, ?4, 0)",
                    params![rel, mt, sz, rec.id],
                )
                .context("record legacy import failed")?;
            }
            tx.commit().context("legacy import commit failed")?;
            self.bump_gen();
        }

        // One-time import of legacy `_open.txt` if present and not yet imported.
        let open_txt = self.dir.join("_open.txt");
        if open_txt.is_file() {
            let migrated: Option<String> = conn
                .query_row("SELECT value FROM meta WHERE key = 'migrated_open_txt'", [], |r| r.get(0))
                .optional()
                .unwrap_or(None);
            if migrated.is_none() {
                let text = fs::read_to_string(&open_txt).unwrap_or_default();
                let tx = conn.transaction().context("open_txt import tx failed")?;
                let existing: i64 = tx.query_row("SELECT count(*) FROM open_chats", [], |r| r.get(0)).unwrap_or(0);
                let ids: Vec<String> = if existing == 0 { text.lines().trimmed().owned().collect() } else { Vec::new() };
                write_open_tx(&tx, &ids)?;
                tx.commit().context("open_txt import commit failed")?;
            }
        }

        Ok(any_legacy)
    }

    /// Saves a chat record and appends/replaces events from `clean_prefix..`.
    pub fn save_chat(&self, rec: &ChatRecord, events: &[Value], clean_prefix: usize) -> Result {
        let res = self.with_conn(true, false, |conn| {
            let any_legacy = self.any_legacy.load(Ordering::Relaxed);
            let tx = conn.transaction().context("save_chat tx failed")?;
            let start = clean_prefix.min(events.len());
            if !save_chat_events_tx(&tx, rec, &events[start..], start, &[], any_legacy)? {
                // SQLite is missing rows before `clean_prefix`, so rewrite the full history.
                save_chat_events_tx(&tx, rec, events, 0, &[], any_legacy)?;
            }
            tx.commit().context("save_chat commit failed")
        });
        if res.is_ok() {
            self.bump_gen();
        }
        res
    }

    /// Saves a chat header plus only its tail events (`start_seq..`) and those of the earlier ones that were changed
    /// (`edits`), avoiding a full history clone.
    ///
    /// Returns `Ok(false)` when SQLite has fewer than `start_seq` rows, so the caller can fall back
    /// to [`Self::save_chat`] with the complete log.
    pub fn save_changes(&self, rec: &ChatRecord, tail_events: &[Value], start_seq: usize, edits: &[(usize, Value)]) -> Result<bool> {
        let res = self.with_conn(true, false, |conn| {
            let any_legacy = self.any_legacy.load(Ordering::Relaxed);
            let tx = conn.transaction().context("save_changes tx failed")?;
            if !save_chat_events_tx(&tx, rec, tail_events, start_seq, edits, any_legacy)? {
                return Ok(false);
            }
            tx.commit().context("save_changes commit failed")?;
            Ok(true)
        });
        if res.as_ref().is_ok_and(|&saved| saved) {
            self.bump_gen();
        }
        res
    }

    #[cfg(test)]
    pub fn save_chat_tail(&self, rec: &ChatRecord, tail_events: &[Value], start_seq: usize) -> Result<bool, String> {
        self.save_changes(rec, tail_events, start_seq, &[])
    }

    /// Saves a complete chat from a JSON object (used by `move_in` and tests).
    pub fn save_chat_json(&self, id: &str, state: &str, d: &Value) -> Result {
        self.save_chat(&ChatRecord::from_json(id, state, d), &events_in(d), 0)
    }

    pub fn exists_in_state(&self, chat_id: &str, state: &str) -> bool {
        let id = paths::base_name(chat_id);
        self.look(|conn| conn.prepare_cached("SELECT 1 FROM chats WHERE id = ?1 AND state = ?2").and_then(|mut s| s.exists(params![id, state])).str_err())
    }

    pub fn exists_active(&self, chat_id: &str) -> bool {
        self.exists_in_state(chat_id, "active")
    }

    pub fn count_for_first_run(&self) -> usize {
        let n: i64 = self.look(|conn| {
            conn.query_row("SELECT count(*) FROM chats WHERE state = 'active' AND (persistent = 0 OR user_count > 0)", [], |r| r.get(0)).str_err()
        });
        n.max(0) as usize
    }

    /// Reads only the metadata row for an active chat (no event deserialization).
    pub fn read_meta(&self, chat_id: &str) -> Option<ChatRecord> {
        let id = paths::base_name(chat_id);
        self.look(|conn| active_record(conn, &id))
    }

    /// Metadata rows for every chat (in any state) that still records a worktree.
    pub fn tree_records(&self) -> Vec<ChatRecord> {
        self.look(|conn| rows(conn, &format!("SELECT {SELECT_CHAT_COLS} FROM chats WHERE tree_json IS NOT NULL ORDER BY updated DESC"), [], row_to_record))
    }

    /// Metadata rows for every saved chat across all states (used by the read-only cleanup scanner).
    pub fn all_chat_records(&self) -> Vec<ChatRecord> {
        self.look(|conn| rows(conn, &format!("SELECT {SELECT_CHAT_COLS} FROM chats ORDER BY updated DESC"), [], row_to_record))
    }

    /// Drops a chat's stale worktree pointer after that worktree was cleaned up (any chat state).
    /// `again`: the chat's next message gets a fresh worktree (one that worked in its lead's doesn't ask for its own).
    pub fn clear_tree_pointer(&self, chat_id: &str, expected: &str, again: bool) -> bool {
        self.change(chat_id, |tx, id| {
            let sql = "UPDATE chats SET tree_json = NULL, tree_wanted = (?3 AND tree_borrowed = 0), tree_borrowed = 0, rev = rev + 1 WHERE id = ?1 AND tree_json = ?2";
            let changed = tx.execute(sql, params![id, expected, again]).str_err()?;
            Ok(touched(tx, id, changed))
        })
    }

    /// Reads the full chat JSON (metadata + ordered events) for an active chat.
    pub fn read_chat_json(&self, chat_id: &str) -> Option<Value> {
        let id = paths::base_name(chat_id);
        self.look(|conn| {
            let Some(rec) = active_record(conn, &id)? else { return Ok(None) };
            let events: Vec<String> = rows(conn, "SELECT payload_json FROM chat_events WHERE chat_id = ?1 ORDER BY seq ASC", [&rec.id], |r| r.get(0))?;
            Ok(Some(rec.to_full_json(events.iter().filter_map(|s| parse_json(s)).collect())))
        })
    }

    /// An active chat without its messages: its record, how many events it has, and its marks with their places.
    pub fn read_outline(&self, chat_id: &str) -> Option<(ChatRecord, usize, Vec<(usize, Value)>)> {
        let rec = self.read_meta(chat_id)?;
        self.with_conn(false, false, |conn| {
            let len = event_count(conn, &rec.id)?;
            let mut stmt = conn
                .prepare_cached(&format!("SELECT seq, kind, payload_json FROM chat_events WHERE chat_id = ?1 AND kind IN {MARKS} ORDER BY seq"))
                .str_err()?;
            let mut rows = stmt.query(params![rec.id]).str_err()?;
            let mut marks = Vec::new();
            while let Ok(Some(r)) = rows.next() {
                if let (Ok(at), Ok(kind), Ok(payload)) = (r.get::<_, u32>(0), r.get_ref(1), r.get_ref(2))
                    && let (Ok(kind), Ok(payload)) = (kind.as_str(), payload.as_str())
                    && let Some(mark) = mark_of(kind, payload)
                {
                    marks.push((at as usize, mark));
                }
            }
            Ok(Some((rec, len, marks)))
        })
        .unwrap_or_default()
    }

    /// The events of a chat from place `from` up to `to`; one that is not there or cannot be read is null.
    pub fn read_events(&self, chat_id: &str, from: usize, to: usize) -> Result<Vec<Value>> {
        self.with_conn(false, false, |conn| {
            let mut out = vec![Value::Null; to.saturating_sub(from)];
            let mut stmt = conn
                .prepare_cached("SELECT seq, payload_json FROM chat_events WHERE chat_id = ?1 AND seq >= ?2 AND seq < ?3 ORDER BY seq")
                .str_err()?;
            let mut rows = stmt.query(params![chat_id, from as i64, to as i64]).str_err()?;
            while let Some(r) = rows.next().str_err()? {
                if let (Ok(at), Ok(payload)) = (r.get::<_, u32>(0), r.get_ref(1)) && let Ok(payload) = payload.as_str() {
                    out[at as usize - from] = serde_json::from_str(payload).unwrap_or_default();
                }
            }
            Ok(out)
        })
    }

    /// The `most` messages (the user's and the AI's) nearest to place `at` of a chat, on one side of it, nearest first.
    pub fn messages_near(&self, chat_id: &str, at: usize, later: bool, most: usize) -> Vec<(usize, String, String)> {
        let (side, order) = if later { (">", "ASC") } else { ("<", "DESC") };
        self.with_conn(false, false, |conn| {
            let mut stmt = conn.prepare_cached(&format!("SELECT seq, kind, payload_json FROM chat_events WHERE chat_id = ?1 AND seq {side} ?2 AND kind IN ('user', 'text') ORDER BY seq {order}")).str_err()?;
            let rows = stmt.query_map(params![chat_id, at as i64], |r| Ok((r.get::<_, u32>(0)?, r.get(1)?, r.get::<_, String>(2)?))).str_err()?;
            let text = |payload: String| parse_json(&payload)?.str("text").nonblank().owned();
            Ok(rows.flatten().filter_map(|(at, kind, payload)| Some((at as usize, kind, text(payload)?))).take(most).collect())
        })
        .unwrap_or_default()
    }

    /// Take in chat files that were put in the folder, or changed there, since the last look.
    pub fn take_in_files(&self) { let _ = self.with_conn(false, true, |_| Ok(())); }

    pub fn sessions(&self) -> HashSet<String> {
        self.look(|conn| rows(conn, "SELECT DISTINCT session FROM chats WHERE session IS NOT NULL AND session != ''", [], |r| r.get(0))).into_iter().collect()
    }

    /// Reads all active chats with their `(id, updated)` pairs, newest first.
    pub fn list_active_ids(&self) -> Vec<(String, f64)> {
        self.look(|conn| rows(conn, "SELECT id, updated FROM chats WHERE state = 'active' ORDER BY updated DESC", [], |r| Ok((r.get(0)?, r.get(1)?))))
    }

    /// Returns `(id, stamp)` for every active chat in one SQL query (used by `chat_index`).
    pub fn list_active_stamps(&self) -> Vec<(String, (u64, u64))> {
        self.look(|conn| rows(conn, &format!("SELECT {STAMP_COLS} FROM chats c WHERE c.state = 'active'"), [], |r| Ok((r.get(6)?, row_to_stamp(r)?))))
    }

    /// Returns the stamp for one active chat (or `None` if absent/inactive).
    pub fn chat_stamp(&self, chat_id: &str) -> Option<(u64, u64)> {
        let id = paths::base_name(chat_id);
        let sql = format!("SELECT {STAMP_COLS} FROM chats c WHERE c.id = ?1 AND c.state = 'active'");
        self.look(|conn| conn.prepare_cached(&sql).and_then(|mut s| s.query_row([id], row_to_stamp).optional()).str_err())
    }

    /// Reads the raw ordered `payload_json` strings for one active chat's events.
    #[cfg(test)]
    pub fn read_chat_event_payloads(&self, chat_id: &str) -> Option<Vec<String>> {
        let id = paths::base_name(chat_id);
        self.with_conn(false, false, |conn| {
            let exists: Option<i64> = conn
                .query_row("SELECT 1 FROM chats WHERE id = ?1 AND state = 'active'", params![id], |r| r.get(0))
                .optional()
                .map_err(|e| e.to_string())?;
            if exists.is_none() {
                return Ok(None);
            }
            let mut stmt = conn
                .prepare_cached("SELECT payload_json FROM chat_events WHERE chat_id = ?1 ORDER BY seq ASC")
                .map_err(|e| e.to_string())?;
            let rows: Vec<String> = stmt
                .query_map(params![id], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            Ok(Some(rows))
        })
        .ok()
        .flatten()
    }

    /// Lists saved chat summaries (excluding open IDs, persistent chats, and server-agent-owned chats).
    pub fn list_summaries(&self, state: &str, open: &[String], archived: Option<bool>) -> Vec<Value> {
        let open_set: HashSet<&str> = open.iter().map(String::as_str).collect();
        self.look(|conn| query_summaries_locked(conn, state, &open_set, archived))
    }

    /// The saved chats of the projects that `which` picks, all of them (`list_summaries` stops at the newest).
    pub fn in_projects(&self, which: impl Fn(&str) -> bool) -> Vec<String> {
        let all = self.look(|conn| rows(conn, "SELECT id, project FROM chats WHERE state = 'active' AND persistent = 0 AND project IS NOT NULL", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))));
        all.into_iter().filter(|(_, p)| which(p)).map(|(id, _)| id).collect()
    }

    #[cfg(test)]
    pub fn list_split_summaries(&self, open: &[String]) -> (Vec<Value>, Vec<Value>) {
        let (active, archived, _) = self.list_history_bundle(open);
        (active, archived)
    }

    /// Fetches active, archived, and deleted chat summaries in a single SQLite connection lock.
    pub fn list_history_bundle(&self, open: &[String]) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
        let open_set: HashSet<&str> = open.iter().map(String::as_str).collect();
        self.look(|conn| {
            let active = query_summaries_locked(conn, "active", &open_set, Some(false))?;
            let archived = query_summaries_locked(conn, "active", &open_set, Some(true))?;
            let deleted = query_summaries_locked(conn, "deleted", &HashSet::new(), None)?;
            Ok((active, archived, deleted))
        })
    }

    /// Updates a single metadata field on an active saved chat without rewriting its events.
    pub fn update_field(&self, chat_id: &str, key: &str, value: &Value) -> bool {
        self.change(chat_id, |tx, id| {
            let flag = value.as_bool().map(|on| Cell::from(on));
            let (column, to) = match key {
                "pinned" | "archived" | "persistent" => (key, flag.or(Some(false.into()))),
                "unread" | "tree_wanted" => (key, flag),
                "agent_owner" => (key, Some(value.as_str().trimmed().owned().into())),
                "root" => (key, Some(value.as_str().nonempty().owned().into())),
                "name" => (key, Some(value.as_str().nonempty().unwrap_or("Chat").to_string().into())),
                "snooze_until" => (key, value.as_f64().filter(|t| t.is_finite() && *t >= 0.0).map(|t| if t > 0.0 { t } else { 0.0 }.into())),
                "group" => ("chat_group", match value {
                    Value::Null => Some(Cell::Null),
                    Value::String(s) => Some(agents::group_name(s).into()),
                    _ => None,
                }),
                _ => (key, None),
            };
            let Some(to) = to else { return Ok(0) };
            let changed = tx.execute(&format!("UPDATE chats SET {column} = ?2, rev = rev + 1 WHERE id = ?1 AND state = 'active'"), params![id, to]).str_err()?;
            if changed > 0 && let ("name", Cell::Text(name)) = (key, &to) {
                let _ = forget_words(tx, id, -1..=-1).and_then(|()| index_words(tx, id, -1, "title", name));
            }
            Ok(touched(tx, id, changed))
        })
    }

    /// Transitions a chat between `'active'`, `'deleted'`, and `'moved'`, keeping `chat_fts` consistent.
    pub fn transition_state(&self, chat_id: &str, from_state: &str, to_state: &str) -> bool {
        self.change(chat_id, |tx, id| {
            let changed = tx.execute("UPDATE chats SET state = ?3 WHERE id = ?1 AND state = ?2", params![id, from_state, to_state]).str_err()?;
            if changed > 0 {
                if to_state == "active" { rebuild_fts_for_chat_tx(tx, id)?; } else { forget_words(tx, id, ALL_ROWS)?; }
            }
            Ok(touched(tx, id, changed))
        })
    }

    /// Permanently deletes a chat (and cascades its `chat_events` and `chat_fts` rows).
    pub fn purge_chat(&self, chat_id: &str) -> bool { self.change(chat_id, drop_chat_tx) }
    /// The settled chats nothing has happened in since `before`: saved, not open, not pinned, not put in the archive by hand,
    /// and no agent's or helper's.
    pub fn settled_before(&self, before: f64) -> Vec<String> {
        self.look(|conn| rows(conn, "SELECT id FROM chats WHERE state = 'active' AND updated < ?1 AND pinned = 0 AND archived = 0 AND persistent = 0 AND parent IS NULL AND team IS NULL AND COALESCE(agent_owner, '') = '' AND id NOT IN (SELECT chat_id FROM open_chats) ORDER BY updated", [before], |r| r.get(0)))
    }
    /// Whether another chat goes on in the same conversation of an AI.
    pub fn session_shared(&self, chat_id: &str, session: &str) -> bool {
        self.look(|conn| conn.query_row("SELECT EXISTS(SELECT 1 FROM chats WHERE session = ?1 AND id <> ?2)", params![session, chat_id], |r| r.get(0)).str_err())
    }
    /// Purges a chat, saved or deleted, that nobody wrote in and nothing was said in. One with anything to read stays.
    pub fn purge_empty(&self, chat_id: &str) -> bool {
        self.change(chat_id, |tx, id| {
            let held: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1 AND user_count > 0) OR EXISTS(SELECT 1 FROM chat_events WHERE chat_id = ?1 AND json_extract(payload_json, '$.kind') IN ('user', 'text', 'job_result'))", [id], |r| r.get(0)).str_err()?;
            if held { Ok(0) } else { drop_chat_tx(tx, id) }
        })
    }

    /// Purges expired saved non-persistent helper chats (plus any legacy `.json` files for them).
    pub fn purge_saved_helpers(&self, open: &[String], now: f64, max_age_secs: f64, gemini_helper_role: &str) -> Vec<String> {
        let open_set: HashSet<&str> = open.iter().map(String::as_str).collect();
        self.look(|conn| {
            let helpers: Vec<(String, Option<String>, f64)> = rows(conn,
                "SELECT id, role, updated FROM chats
                 WHERE state = 'active' AND persistent = 0 AND (parent IS NOT NULL OR team IS NOT NULL)",
                [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            let expired = |role: Option<&str>, updated: f64| max_age_secs <= 0.0 || role == Some(gemini_helper_role) || (now - updated) >= max_age_secs;
            let doomed: Vec<String> = helpers.into_iter()
                .filter(|(id, role, updated)| !open_set.contains(id.as_str()) && expired(role.as_deref(), *updated))
                .map(|(id, ..)| id).collect();
            if doomed.is_empty() { return Ok(doomed); }
            let tx = conn.transaction().str_err()?;
            for id in &doomed { let _ = drop_chat_tx(&tx, id); }
            tx.commit().str_err()?;
            self.bump_gen();
            Ok(doomed)
        })
    }

    /// Persists the ordered list of open top-level chat IDs.
    pub fn save_open_ids(&self, ids: &[String]) -> Result {
        self.with_conn(true, false, |conn| {
            let tx = conn.transaction().str_err()?;
            tx.execute("DELETE FROM open_chats", []).str_err()?;
            write_open_tx(&tx, ids)?;
            tx.commit().str_err()
        })
    }

    /// Returns the ordered list of previously open top-level non-helper chat IDs.
    pub fn load_open_ids(&self) -> Vec<String> {
        let sql = "SELECT o.chat_id
                   FROM open_chats o
                   LEFT JOIN chats c ON c.id = o.chat_id AND c.state = 'active'
                   WHERE c.parent IS NULL AND c.team IS NULL
                   ORDER BY o.pos ASC";
        self.look(|conn| rows(conn, sql, [], |r| r.get(0)))
    }

    /// Runs an FTS5 query across `chat_fts` joined with active `chats`, returning candidate hits.
    #[cfg(test)]
    pub fn query_fts(&self, fts_match: &str, limit: usize) -> Vec<FtsHit> {
        if limit == 0 || fts_match.trim().is_empty() {
            return Vec::new();
        }
        self.with_conn(false, true, |conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT f.chat_id, f.seq, f.kind, f.body, bm25(chat_fts) AS rank
                     FROM chat_fts f
                     JOIN chats c ON c.id = f.chat_id
                     WHERE chat_fts MATCH ?1 AND c.state = 'active'
                     ORDER BY rank ASC
                     LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let out = stmt
                .query_map(params![fts_match, limit as i64], |r| {
                    Ok(FtsHit {
                        chat_id: r.get(0)?,
                        seq: r.get(1)?,
                        kind: r.get(2)?,
                        body: r.get(3)?,
                        rank: r.get(4)?,
                    })
                })
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            Ok(out)
        })
        .unwrap_or_default()
    }

    /// Runs a fast SQLite search for `search.rs`: finds active chats matching all words/phrases
    /// (via FTS5 for candidate narrowing when possible, or indexed scan for substring queries),
    /// returning `(ChatRecord, Vec<(usize, String, String)>)` sorted newest-first.
    pub fn search_messages_newest_first(
        &self,
        phrases: &[String],
        words: &[String],
        max_chats: usize,
    ) -> Vec<(ChatRecord, Vec<(usize, String, String)>)> {
        let tokens = |term: &str| -> Vec<String> { term.split(|c: char| !c.is_alphanumeric()).nonempty().owned().collect() };
        let phrases_as_words = phrases.iter().map(|p| tokens(p).join(" ")).nonempty().map(|p| db::fts5_quote(&p));
        let fts_clauses: Vec<String> = phrases_as_words.chain(words.iter().flat_map(|w| tokens(w)).map(|t| format!("{}*", db::fts5_quote(&t)))).collect();
        // Use FTS5 phrase/prefix matching first, and fall back cleanly to LIKE scan if any query term could match
        // mid-word (e.g. "needle" in "rareneedle") or punctuation.
        let like_terms: Vec<String> = phrases
            .iter()
            .chain(words)
            .map(|t| format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")))
            .collect();

        self.look(|conn| {
            // Fast path: get candidate chat_ids via FTS5 first (using phrase/prefix match), then check if any
            // non-FTS substring matches exist via SQLite LIKE on active chats.
            let mut chat_ids: Vec<String> = Vec::new();
            let mut take = |sql: &str, what: &str, most: usize| {
                for id in rows(conn, sql, params![what, most as i64], |r| r.get(0)).unwrap_or_default() {
                    if !chat_ids.contains(&id) { chat_ids.push(id); }
                }
                chat_ids.len()
            };
            let mut found = 0;
            if !fts_clauses.is_empty() {
                found = take(
                    "SELECT DISTINCT c.id, c.updated
                     FROM chat_fts f
                     JOIN chats c ON c.id = f.chat_id
                     WHERE chat_fts MATCH ?1 AND c.state = 'active' AND f.kind IN ('title', 'user', 'text')
                     ORDER BY c.updated DESC
                     LIMIT ?2",
                    &fts_clauses.join(" AND "), max_chats * 2,
                );
            }
            // Fallback/supplement for mid-word substring matches or punctuation-only queries.
            if found < max_chats && let Some(first_like) = like_terms.first() {
                take(
                    "SELECT DISTINCT c.id, c.updated
                     FROM chats c
                     LEFT JOIN chat_events e ON e.chat_id = c.id AND e.kind IN ('user', 'text')
                     WHERE c.state = 'active'
                       AND (lower(c.name) LIKE ?1 ESCAPE '\\' OR lower(e.payload_json) LIKE ?1 ESCAPE '\\')
                     ORDER BY c.updated DESC
                     LIMIT ?2",
                    first_like, max_chats * 3,
                );
            }

            let mut results = Vec::with_capacity(chat_ids.len());
            for cid in chat_ids {
                let Some(rec) = active_record(conn, &cid)? else { continue };
                let said: Vec<(i64, String, String)> = rows(conn,
                    "SELECT seq, kind, payload_json FROM chat_events WHERE chat_id = ?1 AND kind IN ('user', 'text') ORDER BY seq ASC",
                    [&rec.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                let msgs = said.into_iter().filter_map(|(seq, kind, payload)| Some((seq.max(0) as usize, kind, parse_json(&payload)?.owned("text")?))).collect();
                results.push((rec, msgs));
            }
            results.sort_by(|a: &(ChatRecord, _), b| b.0.updated.total_cmp(&a.0.updated));
            Ok(results)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_standing_chat_does_not_skip_first_setup() {
        let dir = paths::test_dir("first-setup-chat");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = ChatDb::for_dir(&dir);
        let mut chat = ChatRecord::from_json("c1-1", "active", &json!({
            "id":"c1-1", "name":"Director", "persistent":true, "agent_owner":"ag_abc"
        }));
        db.save_chat(&chat, &[], 0).unwrap();
        assert_eq!(db.count_for_first_run(), 0);
        chat.user_count = 1;
        db.save_chat(&chat, &[json!({"kind":"user","text":"Hello"})], 0).unwrap();
        assert_eq!(db.count_for_first_run(), 1);
        let before = db.read_chat_event_payloads("c1-1").unwrap();
        db.release_legacy_chats("c1-1").unwrap();
        assert!(db.read_meta("c1-1").unwrap().persistent, "the master Bot's chat stays one");
        db.release_legacy_chats("").unwrap();
        db.release_legacy_chats("").unwrap();
        let row = db.read_meta("c1-1").unwrap();
        assert!(!row.persistent && row.agent_owner.is_none());
        assert_eq!(db.read_chat_event_payloads("c1-1").unwrap(), before);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_sidebar_lists_every_chat_after_a_big_import() {
        let dir = paths::test_dir("chat-db-many");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = ChatDb::for_dir(&dir);
        for i in 0..450 {
            let id = format!("c{i}-1");
            store.save_chat_json(&id, "active", &json!({"id": id, "name": "Old chat", "updated": i as f64 + 1.0, "events": [{"kind": "user", "text": "hi"}]})).unwrap();
        }
        let listed = store.list_history_bundle(&["c7-1".to_string()]).0;
        assert_eq!(listed.len(), 449, "all but the one that is open");
        assert_eq!((listed[0]["id"].as_str(), listed[448]["id"].as_str()), (Some("c449-1"), Some("c0-1")), "newest first");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn incremental_save_append_rewind_and_fts5() {
        let dir = paths::test_dir("chat-db-inc");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = ChatDb::for_dir(&dir);

        let mut rec = ChatRecord::from_json(
            "c1-1",
            "active",
            &json!({"id": "c1-1", "name": "SQLite Migration", "project": "/p/fridae", "ai": "gemini", "updated": 100.0}),
        );
        let mut events = vec![
            json!({"kind": "user", "text": "Move chats to sqlite"}),
            json!({"kind": "text", "text": "Using rusqlite bundled with FTS5"}),
        ];
        rec.user_count = 1;
        store.save_chat(&rec, &events, 0).unwrap();

        // Append two more events incrementally (clean_prefix = 2).
        events.push(json!({"kind": "user", "text": "Add incremental append"}));
        events.push(json!({"kind": "text", "text": "Only new rows are inserted"}));
        rec.user_count = 2;
        rec.updated = 200.0;
        store.save_chat(&rec, &events, 2).unwrap();

        let full = store.read_chat_json("c1-1").unwrap();
        assert_eq!(full["events"].as_array().unwrap().len(), 4);
        assert_eq!(full["events"][3]["text"], "Only new rows are inserted");

        let hits = store.query_fts(&db::fts5_and_query(["rusqlite", "fts5"]).unwrap(), 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].seq, 1);

        // Rewind to 2 events (clean_prefix = 2 should delete seq >= 2).
        events.truncate(2);
        rec.user_count = 1;
        store.save_chat(&rec, &events, 2).unwrap();
        assert_eq!(store.read_chat_json("c1-1").unwrap()["events"].as_array().unwrap().len(), 2);
        assert!(store.query_fts(&db::fts5_quote("incremental"), 10).is_empty());

        // Delete & restore state transitions update FTS5 cleanly.
        assert!(store.transition_state("c1-1", "active", "deleted"));
        assert!(!store.exists_active("c1-1"));
        assert!(store.query_fts(&db::fts5_quote("rusqlite"), 10).is_empty());

        assert!(store.transition_state("c1-1", "deleted", "active"));
        assert!(store.exists_active("c1-1"));
        assert_eq!(store.query_fts(&db::fts5_quote("rusqlite"), 10).len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_imports_legacy_json_without_overwriting_newer_sqlite_changes() {
        let dir = paths::test_dir("chat-db-legacy");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("deleted")).unwrap();
        fs::write(
            dir.join("c10-1.json"),
            json!({"id": "c10-1", "name": "Legacy Chat", "updated": 50.0, "events": [{"kind": "user", "text": "hello legacy"}]}).to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("deleted/c10-2.json"),
            json!({"id": "c10-2", "name": "Trash Chat", "updated": 40.0, "events": [{"kind": "user", "text": "in trash"}]}).to_string(),
        )
        .unwrap();
        fs::write(dir.join("_open.txt"), "c10-1\n").unwrap();

        let store = ChatDb::for_dir(&dir);
        assert!(store.exists_active("c10-1"));
        assert!(store.exists_in_state("c10-2", "deleted"));
        assert_eq!(store.load_open_ids(), vec!["c10-1"]);

        // Pin & delete in SQLite even while legacy c10-1.json remains untouched on disk.
        assert!(store.update_field("c10-1", "pinned", &json!(true)));
        assert!(store.read_meta("c10-1").unwrap().pinned);
        assert!(store.transition_state("c10-1", "active", "deleted"));
        assert!(!store.exists_active("c10-1"), "untouched legacy json must not resurrect deleted chat");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_chat_tail_appends_rewinds_and_falls_back() {
        let dir = paths::test_dir("chat-db-tail");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = ChatDb::for_dir(&dir);

        let mut rec = ChatRecord::from_json(
            "c30-1",
            "active",
            &json!({"id": "c30-1", "name": "Tail Chat", "project": "/p/fridae", "updated": 100.0}),
        );
        let events = vec![
            json!({"kind": "user", "text": "first"}),
            json!({"kind": "text", "text": "second"}),
        ];
        rec.user_count = 1;
        store.save_chat(&rec, &events, 0).unwrap();

        // Append only the tail events, as `Agent::save()` would.
        let tail = vec![
            json!({"kind": "user", "text": "third"}),
            json!({"kind": "text", "text": "fourth"}),
        ];
        rec.user_count = 2;
        rec.updated = 200.0;
        assert!(store.save_chat_tail(&rec, &tail, 2).unwrap());
        let full = store.read_chat_json("c30-1").unwrap();
        assert_eq!(full["events"].as_array().unwrap().len(), 4);
        assert_eq!(full["events"][3]["text"], "fourth");

        // Rewind: the tail replaces everything from `start_seq` onward.
        let rewound = vec![json!({"kind": "user", "text": "replacement"})];
        rec.user_count = 2;
        rec.updated = 300.0;
        assert!(store.save_chat_tail(&rec, &rewound, 2).unwrap());
        let full = store.read_chat_json("c30-1").unwrap();
        assert_eq!(full["events"].as_array().unwrap().len(), 3);
        assert_eq!(full["events"][2]["text"], "replacement");
        assert!(store.query_fts(&db::fts5_quote("fourth"), 10).is_empty());

        // Signal fallback instead of leaving a gap when SQLite has fewer rows than `start_seq`.
        assert!(!store.save_chat_tail(&rec, &tail, 10).unwrap());
        assert_eq!(store.read_chat_json("c30-1").unwrap()["events"].as_array().unwrap().len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_chat_tail_keeps_title_fts_until_rename() {
        let dir = paths::test_dir("chat-db-tail-title");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = ChatDb::for_dir(&dir);
        let title_hits = |term: &str| -> usize {
            store
                .query_fts(&db::fts5_quote(term), 10)
                .into_iter()
                .filter(|h| h.seq == -1)
                .count()
        };
        let title_rowid = || -> i64 {
            store
                .with_conn(false, true, |conn| {
                    conn.query_row(
                        "SELECT rowid FROM chat_fts WHERE chat_id = ?1 AND seq = -1",
                        params!["c31-1"],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
                })
                .unwrap()
        };

        let mut rec = ChatRecord::from_json(
            "c31-1",
            "active",
            &json!({"id": "c31-1", "name": "Alpha", "updated": 1.0}),
        );
        store.save_chat(&rec, &[json!({"kind": "user", "text": "hello"})], 0).unwrap();
        assert_eq!(title_hits("Alpha"), 1);
        let rowid_before = title_rowid();

        // An unchanged title on an append must preserve the existing title row.
        rec.updated = 2.0;
        assert!(store.save_chat_tail(&rec, &[json!({"kind": "text", "text": "more"})], 1).unwrap());
        assert_eq!(title_hits("Alpha"), 1);
        assert_eq!(title_rowid(), rowid_before, "unchanged title must not be rewritten");

        // A rename refreshes the title FTS row.
        rec.name = "Beta".into();
        rec.updated = 3.0;
        assert!(store.save_chat_tail(&rec, &[json!({"kind": "text", "text": "renamed"})], 2).unwrap());
        assert_eq!(title_hits("Alpha"), 0);
        assert_eq!(title_hits("Beta"), 1);
        assert_ne!(title_rowid(), rowid_before, "rename must rewrite the title row");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_split_summaries_splits_active_and_archived() {
        let dir = paths::test_dir("chat-db-split");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = ChatDb::for_dir(&dir);
        for (id, archived) in [("c40-1", false), ("c40-2", true)] {
            let rec = ChatRecord::from_json(
                id,
                "active",
                &json!({"id": id, "name": id, "archived": archived, "updated": 10.0}),
            );
            store.save_chat(&rec, &[json!({"kind": "user", "text": "hi"})], 0).unwrap();
        }

        let (active, archived) = store.list_split_summaries(&[]);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0]["id"], "c40-1");
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0]["id"], "c40-2");

        let (active, archived) = store.list_split_summaries(&["c40-1".to_string()]);
        assert!(active.is_empty(), "open chats are excluded");
        assert_eq!(archived.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn org_and_tree_fields_round_trip_and_migrate_v1_schema() {
        let dir = paths::test_dir("chat-db-org-tree");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Create a v1-era chats table lacking the org/tree/rev columns, then open via ChatDb.
        {
            let conn = db::open_db(&dir.join(DB_FILE), false).unwrap();
            conn.execute_batch(
                "CREATE TABLE chats (
                     id TEXT PRIMARY KEY,
                     state TEXT NOT NULL DEFAULT 'active',
                     name TEXT NOT NULL DEFAULT 'Chat',
                     session TEXT,
                     project TEXT,
                     role TEXT,
                     expert TEXT,
                     expert_text TEXT,
                     parent TEXT,
                     team TEXT,
                     result_written INTEGER NOT NULL DEFAULT 0,
                     ai TEXT NOT NULL DEFAULT 'claude',
                     model TEXT,
                     account INTEGER NOT NULL DEFAULT 0,
                     account_name TEXT,
                     account_at REAL NOT NULL DEFAULT 0.0,
                     account_pinned INTEGER NOT NULL DEFAULT 0,
                     account_pick TEXT,
                     handover TEXT,
                     handover_summary_json TEXT,
                     carry_json TEXT,
                     carry_fallback TEXT,
                     pinned INTEGER NOT NULL DEFAULT 0,
                     archived INTEGER NOT NULL DEFAULT 0,
                     persistent INTEGER NOT NULL DEFAULT 0,
                     agent_owner TEXT,
                     updated REAL NOT NULL DEFAULT 0.0,
                     user_count INTEGER NOT NULL DEFAULT 0,
                     queued_json TEXT NOT NULL DEFAULT '[]',
                     extra_json TEXT NOT NULL DEFAULT '{}'
                 );
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }

        let store = ChatDb::for_dir(&dir);
        let tree_val = json!({"path": "/tmp/trees/proj-1/shop", "branch": "fridae/shop", "base": "main", "sub": ""});
        store
            .save_chat_json(
                "c20-1",
                "active",
                &json!({
                    "id": "c20-1",
                    "name": "Org Tree",
                    "unread": true,
                    "snooze_until": 1_900_000_000.0,
                    "group": "",
                    "root": "c20-0",
                    "tree": tree_val,
                    "tree_borrowed": true,
                    "updated": 10.0,
                    "events": [{"kind": "user", "text": "hello"}]
                }),
            )
            .unwrap();

        let rec = store.read_meta("c20-1").unwrap();
        assert_eq!((rec.unread, rec.snooze_until), (true, 1_900_000_000.0));
        assert_eq!(rec.group.as_deref(), Some(""), "empty string group is distinct from null");
        assert_eq!(rec.root.as_deref(), Some("c20-0"));
        assert!(rec.tree_borrowed && !rec.tree_wanted);
        let summary = rec.to_summary_json();
        assert_eq!(summary["branch"], "fridae/shop");
        assert_eq!(summary["group"], "");

        let full = store.read_chat_json("c20-1").unwrap();
        assert_eq!(full["tree"]["branch"], "fridae/shop");
        assert_eq!(full["tree_borrowed"], true);
        assert!(full.get("tree_wanted").is_none());

        assert!(store.update_field("c20-1", "group", &json!("Lava stage")));
        assert_eq!(store.read_meta("c20-1").unwrap().group.as_deref(), Some("Lava stage"));
        assert!(store.update_field("c20-1", "group", &Value::Null));
        assert_eq!(store.read_meta("c20-1").unwrap().group, None);
        assert!(store.update_field("c20-1", "unread", &json!(false)));
        assert!(!store.read_meta("c20-1").unwrap().unread);
        assert!(store.update_field("c20-1", "snooze_until", &json!(50.0)));
        assert_eq!(store.read_meta("c20-1").unwrap().snooze_until, 50.0);

        let _ = fs::remove_dir_all(&dir);
    }
}
