use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Found, Log, Roots, Session, claude_code, codex, has_table, name_or, read_only, time_of};

const P: &str = "orchestration_v2_projection_";

pub fn databases(root: &Path) -> Vec<PathBuf> {
    let folders = [root.join("userdata"), root.to_path_buf()];
    folders.iter().flat_map(|d| ["statev2.sqlite", "state.sqlite"].map(|n| d.join(n))).filter(|p| p.is_file()).collect()
}

fn ai_of(provider: &str) -> &'static str {
    let p = provider.to_lowercase();
    match () {
        () if p.contains("codex") => "chatgpt",
        () if p.contains("cursor") => "cursor",
        () if p.contains("opencode") => "opencode",
        () if p.contains("gemini") || p.contains("antigravity") => "gemini",
        () => "claude",
    }
}

fn session(roots: &Roots, ai: &str, native: Option<&str>) -> Option<Session> {
    let id = native.filter(|n| !n.is_empty())?;
    let file = match ai {
        "claude" => claude_code::file_of(&roots.claude, id),
        "chatgpt" => codex::file_of(&roots.codex, id),
        _ => None,
    };
    Some(Session { ai: ai.into(), id: id.into(), file })
}

fn projects(conn: &Connection) -> HashMap<String, String> {
    let Ok(mut stmt) = conn.prepare("SELECT project_id, workspace_root FROM projection_projects") else { return HashMap::new() };
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
}

fn natives(conn: &Connection) -> HashMap<String, String> {
    let Ok(mut stmt) = conn.prepare(&format!("SELECT provider_thread_id, payload_json FROM {P}provider_threads")) else { return HashMap::new() };
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
    let rows: Vec<(String, String)> = rows.map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
    rows.into_iter().filter_map(|(id, p)| Some((id, serde_json::from_str::<Value>(&p).ok()?["nativeThreadRef"]["nativeId"].as_str()?.to_string()))).collect()
}

fn newer(conn: &Connection, roots: &Roots) -> Result<Vec<Found>, String> {
    let (projects, natives) = (projects(conn), natives(conn));
    let mut stmt = conn
        .prepare(&format!("SELECT thread_id, project_id, title, default_provider, active_provider_thread_id, updated_at, payload_json FROM {P}threads WHERE deleted_at IS NULL"))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?)))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (id, project, title, provider, active, updated, payload) in rows.filter_map(Result::ok) {
        let p: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
        let first: Option<String> = conn.query_row(&format!("SELECT payload_json FROM {P}messages WHERE thread_id = ?1 AND role = 'user' ORDER BY created_at LIMIT 1"), [&id], |r| r.get(0)).ok();
        let Some(first) = first.and_then(|f| serde_json::from_str::<Value>(&f).ok()) else { continue };
        if p["lineage"]["relationshipToParent"] == "subagent" {
            continue;
        }
        let ai = ai_of(&provider);
        out.push(Found {
            name: name_or(Some(&title), &said(first["text"].as_str().unwrap_or(""))),
            origin: "T3 Code".into(),
            ai: ai.into(),
            project: p["worktreePath"].as_str().map(str::to_string).or_else(|| projects.get(&project).cloned()),
            updated: time_of(&json!(updated)).unwrap_or(0.0),
            session: session(roots, ai, active.as_ref().and_then(|a| natives.get(a)).map(String::as_str)),
            id,
        });
    }
    Ok(out)
}

fn older(conn: &Connection, roots: &Roots) -> Result<Vec<Found>, String> {
    let projects = projects(conn);
    let mut stmt = conn.prepare("SELECT thread_id, project_id, title, worktree_path, updated_at FROM projection_threads WHERE deleted_at IS NULL").map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?)))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (id, project, title, tree, updated) in rows.filter_map(Result::ok) {
        let Ok(first) = conn.query_row("SELECT text FROM projection_thread_messages WHERE thread_id = ?1 AND role = 'user' ORDER BY created_at LIMIT 1", [&id], |r| r.get::<_, String>(0)) else { continue };
        let ran: Option<(String, Option<String>)> = conn.query_row("SELECT provider_name, resume_cursor_json FROM provider_session_runtime WHERE thread_id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).ok();
        let ai = ai_of(ran.as_ref().map(|(p, _)| p.as_str()).unwrap_or(""));
        let cursor: Value = ran.and_then(|(_, c)| serde_json::from_str(&c?).ok()).unwrap_or(Value::Null);
        let native = ["resume", "sessionId", "threadId"].iter().find_map(|k| cursor[*k].as_str());
        out.push(Found {
            name: name_or(Some(&title), &said(&first)),
            origin: "T3 Code".into(),
            ai: ai.into(),
            project: tree.or_else(|| projects.get(&project).cloned()),
            updated: time_of(&json!(updated)).unwrap_or(0.0),
            session: session(roots, ai, native),
            id,
        });
    }
    Ok(out)
}

pub fn list(root: &Path, roots: &Roots) -> Result<Vec<Found>, String> {
    let mut out: Vec<Found> = Vec::new();
    for path in databases(root) {
        let conn = read_only(&path)?;
        let mut here = Vec::new();
        if has_table(&conn, &format!("{P}threads")) {
            here.extend(newer(&conn, roots)?);
        }
        if has_table(&conn, "projection_threads") && has_table(&conn, "projection_thread_messages") {
            here.extend(older(&conn, roots)?);
        }
        here.retain(|f| !out.iter().any(|o| o.id == f.id));
        out.extend(here);
    }
    Ok(super::by_id(out))
}

fn said(text: &str) -> String {
    super::codex::said(&super::claude_code::said(text))
}

fn texts(v: &Value) -> Value {
    match v {
        Value::String(_) | Value::Array(_) => v.clone(),
        Value::Object(o) => {
            let said: Vec<&str> = ["stdout", "stderr", "output", "text", "content"].iter().filter_map(|k| o.get(*k)?.as_str()).filter(|s| !s.trim().is_empty()).collect();
            json!(said.join("\n"))
        }
        _ => Value::Null,
    }
}

fn step(log: &mut Log, kind: &str, d: &Value) {
    let call = d["id"].as_str().unwrap_or("");
    let failed = d["status"] == "failed";
    match kind {
        "user_message" => log.user(&said(d["text"].as_str().unwrap_or("")), Vec::new()),
        "assistant_message" => log.text(d["text"].as_str().unwrap_or("")),
        "command_execution" => {
            log.tool("Bash", &json!({"command": d["input"]}), call);
            log.tool_out(call, &texts(&d["output"]), failed || d["exitCode"].as_i64().is_some_and(|c| c != 0));
        }
        "dynamic_tool" => {
            log.tool(d["toolName"].as_str().unwrap_or("tool"), &d["input"], call);
            log.tool_out(call, &texts(&d["output"]), failed);
        }
        "file_change" => log.tool("Edit", &json!({"path": d["fileName"]}), call),
        "web_search" => log.tool("WebSearch", &json!({"query": d["patterns"]}), call),
        _ => {}
    }
}

pub fn load(root: &Path, id: &str) -> Result<Vec<Value>, String> {
    for path in databases(root) {
        let conn = read_only(&path)?;
        let mut log = Log::default();
        if has_table(&conn, &format!("{P}turn_items")) {
            let sql = if has_table(&conn, "orchestration_v2_turn_item_positions") {
                format!("SELECT i.type, i.payload_json FROM {P}turn_items i LEFT JOIN orchestration_v2_turn_item_positions p ON p.thread_id = i.thread_id AND p.turn_item_id = i.turn_item_id WHERE i.thread_id = ?1 ORDER BY coalesce(p.ordinal, i.ordinal)")
            } else {
                format!("SELECT type, payload_json FROM {P}turn_items WHERE thread_id = ?1 ORDER BY ordinal")
            };
            let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
            let rows = stmt.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
            for (kind, payload) in rows.filter_map(Result::ok) {
                if let Ok(d) = serde_json::from_str::<Value>(&payload) {
                    step(&mut log, &kind, &d);
                }
            }
        }
        if log.events.is_empty() && has_table(&conn, "projection_thread_messages") {
            let mut stmt = conn.prepare("SELECT role, text FROM projection_thread_messages WHERE thread_id = ?1 ORDER BY created_at, message_id").map_err(|e| e.to_string())?;
            let rows = stmt.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
            for (role, text) in rows.filter_map(Result::ok) {
                if role == "user" { log.user(&said(&text), Vec::new()) } else { log.text(&text) }
            }
        }
        if !log.events.is_empty() {
            return Ok(log.finish());
        }
    }
    Err("T3 Code doesn't have that chat any more.".into())
}
