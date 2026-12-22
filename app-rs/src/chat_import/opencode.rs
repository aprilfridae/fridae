use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Found, Log, Session, by_id, from_fridae, has_table, name_or, read_only};

pub fn databases(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("opencode") && n.ends_with(".db")))
        .collect();
    out.sort();
    out
}

fn first_said(conn: &Connection, sql: &str, id: &str) -> String {
    let data: Option<String> = conn.query_row(sql, [id], |r| r.get(0)).ok();
    data.and_then(|d| serde_json::from_str::<Value>(&d).ok()).and_then(|v| v["text"].as_str().map(str::to_string)).unwrap_or_default()
}

const FIRST_V2: &str = "SELECT data FROM session_message WHERE session_id = ?1 AND type = 'user' ORDER BY seq LIMIT 1";
const FIRST_V1: &str = "SELECT p.data FROM part p JOIN message m ON m.id = p.message_id WHERE p.session_id = ?1 \
     AND json_extract(m.data, '$.role') = 'user' AND json_extract(p.data, '$.type') = 'text' ORDER BY m.time_created, p.id LIMIT 1";

fn listed(conn: &Connection, table: &str, first: &str) -> Result<Vec<Found>, String> {
    let sql = format!("SELECT id, coalesce(title, ''), directory, time_updated FROM {table} WHERE parent_id IS NULL");
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, f64>(3)?))).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (id, title, dir, updated) in rows.filter_map(Result::ok) {
        let said = first_said(conn, first, &id);
        if said.trim().is_empty() || from_fridae(&said) {
            continue;
        }
        let named = Some(title.as_str()).filter(|t| !t.starts_with("New session"));
        out.push(Found {
            name: name_or(named, &said),
            origin: "OpenCode".into(),
            ai: "opencode".into(),
            project: Some(dir),
            updated: updated / 1000.0,
            session: Some(Session { ai: "opencode".into(), id: id.clone(), file: None }),
            id,
        });
    }
    Ok(out)
}

pub fn list(root: &Path) -> Result<Vec<Found>, String> {
    let mut out = Vec::new();
    for path in databases(root) {
        let conn = read_only(&path)?;
        if has_table(&conn, "session_v2") && has_table(&conn, "session_message") {
            out.extend(listed(&conn, "session_v2", FIRST_V2)?);
        }
        if has_table(&conn, "session") && has_table(&conn, "message") && has_table(&conn, "part") {
            out.extend(listed(&conn, "session", FIRST_V1)?);
        }
    }
    Ok(by_id(out))
}

fn rows(conn: &Connection, sql: &str, id: &str) -> Result<Vec<(String, Value)>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(Result::ok).filter_map(|(k, d)| Some((k, serde_json::from_str(&d).ok()?))).collect())
}

fn tool(log: &mut Log, name: &str, call: &str, state: &Value) {
    log.tool(name, &state["input"], call);
    let error = state["status"] == "error";
    let said = [&state["error"]["message"], &state["error"], &state["output"], &state["content"]].into_iter().find(|v| v.is_string() || v.is_array()).cloned().unwrap_or(Value::Null);
    log.tool_out(call, &said, error);
}

fn pictures(files: &Value) -> Vec<String> {
    let images = files.as_array().into_iter().flatten().filter(|f| f["mime"].as_str().is_some_and(|m| m.starts_with("image/")));
    images.filter_map(|f| f["data"].as_str().or(f["url"].as_str().filter(|u| u.starts_with("data:")))).take(8).filter_map(crate::attach::save_chat_image_b64).collect()
}

fn undone_from(conn: &Connection, table: &str, id: &str) -> Option<String> {
    let data: Option<String> = conn.query_row(&format!("SELECT revert FROM {table} WHERE id = ?1"), [id], |r| r.get(0)).ok()?;
    serde_json::from_str::<Value>(&data?).ok()?["messageID"].as_str().map(str::to_string)
}

fn newer(conn: &Connection, id: &str) -> Result<Vec<Value>, String> {
    let mut log = Log::default();
    let end: Option<i64> = undone_from(conn, "session_v2", id).and_then(|m| conn.query_row("SELECT seq FROM session_message WHERE id = ?1", [m], |r| r.get(0)).ok());
    // OpenCode 2.6 keeps what an answer is made of in a table of its own. As it does, those come before any kept inline.
    let mut parts: HashMap<String, Vec<Value>> = HashMap::new();
    if has_table(conn, "session_part") {
        for (message, part) in rows(conn, "SELECT message_id, data FROM session_part WHERE session_id = ?1 ORDER BY ordinal", id)? {
            parts.entry(message).or_default().push(part);
        }
    }
    let sql = format!("SELECT id, type, data FROM session_message WHERE session_id = ?1 AND seq < {} ORDER BY seq", end.unwrap_or(i64::MAX));
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let messages = stmt.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(|e| e.to_string())?;
    for (message, kind, d) in messages.filter_map(Result::ok) {
        let Ok(d) = serde_json::from_str::<Value>(&d) else { continue };
        match kind.as_str() {
            "user" => log.user(d["text"].as_str().unwrap_or(""), pictures(&d["files"])),
            "assistant" => {
                for c in parts.get(&message).into_iter().chain(d["content"].as_array()).flatten() {
                    match c["type"].as_str() {
                        Some("text") => log.text(c["text"].as_str().unwrap_or("")),
                        Some("tool") => tool(&mut log, c["name"].as_str().unwrap_or("tool"), c["id"].as_str().unwrap_or(""), &c["state"]),
                        _ => {}
                    }
                }
                log.error(d["error"]["message"].as_str().unwrap_or(""));
            }
            _ => {}
        }
    }
    Ok(log.finish())
}

fn older(conn: &Connection, id: &str) -> Result<Vec<Value>, String> {
    let messages = rows(conn, "SELECT id, data FROM message WHERE session_id = ?1 ORDER BY time_created, id", id)?;
    let parts = rows(conn, "SELECT message_id, data FROM part WHERE session_id = ?1 ORDER BY id", id)?;
    let mut log = Log::default();
    let undone = undone_from(conn, "session", id);
    for (mid, m) in messages {
        if undone.as_ref() == Some(&mid) {
            break;
        }
        let own: Vec<&Value> = parts.iter().filter(|(k, _)| *k == mid).map(|(_, p)| p).collect();
        if m["role"] == "user" {
            let text = own.iter().filter(|p| p["type"] == "text" && p["synthetic"] != true && p["ignored"] != true).filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n\n");
            let files: Vec<Value> = own.iter().filter(|p| p["type"] == "file").map(|p| (*p).clone()).collect();
            log.user(&text, pictures(&json!(files)));
            continue;
        }
        for p in own {
            match p["type"].as_str() {
                Some("text") => log.text(p["text"].as_str().unwrap_or("")),
                Some("tool") => tool(&mut log, p["tool"].as_str().unwrap_or("tool"), p["callID"].as_str().unwrap_or(""), &p["state"]),
                _ => {}
            }
        }
        log.error(m["error"]["data"]["message"].as_str().unwrap_or(""));
    }
    Ok(log.finish())
}

pub fn load(root: &Path, id: &str) -> Result<Vec<Value>, String> {
    for path in databases(root) {
        let conn = read_only(&path)?;
        let in_table = |t: &str| has_table(&conn, t) && conn.query_row(&format!("SELECT 1 FROM {t} WHERE id = ?1"), [id], |_| Ok(())).is_ok();
        if in_table("session_v2") {
            return newer(&conn, id);
        }
        if in_table("session") {
            return older(&conn, id);
        }
    }
    Err("OpenCode doesn't have that chat any more.".into())
}
