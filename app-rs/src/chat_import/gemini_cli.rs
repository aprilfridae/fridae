use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::{Value, json};

use super::{Found, Log, by_id, from_fridae, in_parallel, modified, name_or, time_of};

fn files(root: &Path) -> Vec<PathBuf> {
    let folders = fs::read_dir(root.join("tmp")).into_iter().flatten().flatten().map(|d| d.path().join("chats"));
    let mut out: Vec<PathBuf> = folders
        .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("session-") && (n.ends_with(".json") || n.ends_with(".jsonl"))))
        .collect();
    out.sort();
    out
}

pub fn any(root: &Path) -> bool {
    !files(root).is_empty()
}

/// A session as Gemini CLI reads it back: later rows of its file change, or take back, the messages before them.
fn read(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    if path.extension().is_some_and(|e| e == "json") {
        return serde_json::from_str(&text).ok();
    }
    let (mut chat, mut messages) = (json!({}), Vec::new());
    for row in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        replay(row, &mut chat, &mut messages);
    }
    chat["messages"] = json!(messages);
    Some(chat)
}

fn replay(row: Value, chat: &mut Value, messages: &mut Vec<Value>) {
    if let Some(id) = row["$rewindTo"].as_str() {
        // (to a message that isn't there: back to the start)
        messages.truncate(messages.iter().position(|m| m["id"] == id).unwrap_or(0));
    } else if row["$patch"].is_object() {
        patch(&row["$patch"], messages);
    } else if row["id"].is_string() {
        put(row, messages);
    } else if let Some(o) = row["$set"].as_object().or(row.as_object()) {
        for (k, v) in o {
            let Some(all) = v.as_array().filter(|_| k == "messages") else {
                chat[k.as_str()] = v.clone();
                continue;
            };
            if row["$set"].is_object() {
                messages.clear();
            }
            all.iter().for_each(|m| put(m.clone(), messages));
        }
    }
}

fn put(message: Value, messages: &mut Vec<Value>) {
    match messages.iter_mut().find(|m| m["id"] == message["id"]) {
        Some(m) => *m = message,
        None => messages.push(message),
    }
}

fn patch(p: &Value, messages: &mut Vec<Value>) {
    for change in std::iter::once(p).chain(p["updates"].as_array().into_iter().flatten()).filter(|c| c["id"].is_string()) {
        let Some(m) = messages.iter_mut().find(|m| m["id"] == change["id"]) else { continue };
        if let Some(content) = change.get("content") {
            m["content"] = content.clone();
        }
        for call in change["toolCalls"].as_array().into_iter().flatten() {
            let had = m.get_mut("toolCalls").and_then(Value::as_array_mut).into_iter().flatten().find(|c| c["id"] == call["id"]);
            if let (Some(had), Some(result)) = (had, call.get("result")) {
                had["result"] = result.clone();
            }
        }
    }
    let ids = |k: &str| p[k].as_array().cloned().unwrap_or_default();
    let (gone, order) = (ids("removeIds"), ids("orderIds"));
    messages.retain(|m| !gone.contains(&m["id"]));
    // (the ones in `orderIds` go last, in that order)
    messages.sort_by_key(|m| order.iter().position(|id| *id == m["id"]).map_or(0, |i| i + 1));
}

fn words(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str().or(p.as_str())).collect::<Vec<_>>().join("\n\n"),
        other => other["text"].as_str().unwrap_or("").to_string(),
    }
}

/// What the user said. Gemini CLI also tells the model about the folder, and what hooks add, in user messages: in one of
/// their own, or around the words that were typed.
fn said(content: &Value) -> String {
    static OWN: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?s)<session_context>.*?</session_context>|<hook_context>.*?</hook_context>").unwrap());
    OWN.replace_all(&words(content), "").into_owned()
}

fn found(path: &Path) -> Option<Found> {
    let chat = read(path)?;
    let first = chat["messages"].as_array()?.iter().filter(|m| m["type"] == "user").map(|m| said(&m["content"])).find(|t| !t.trim().is_empty())?;
    if from_fridae(&first) || chat["kind"] == "subagent" {
        return None;
    }
    let folder = path.parent().and_then(Path::parent).map(|d| d.join(".project_root")).and_then(|f| fs::read_to_string(f).ok()).map(|t| t.trim().to_string());
    Some(Found {
        id: chat["sessionId"].as_str()?.to_string(),
        name: name_or(chat["summary"].as_str(), &first),
        origin: "Gemini CLI".into(),
        ai: "gemini".into(),
        project: folder.filter(|f| !f.is_empty()),
        updated: time_of(&chat["lastUpdated"]).unwrap_or_else(|| modified(path)),
        session: None,
    })
}

pub fn list(root: &Path) -> Vec<Found> {
    by_id(in_parallel(&files(root), |p| found(p)))
}

pub fn load(root: &Path, id: &str) -> Result<Vec<Value>, String> {
    let chat = files(root).iter().filter_map(|p| read(p)).filter(|c| c["sessionId"] == id).max_by(|a, b| time_of(&a["lastUpdated"]).unwrap_or(0.0).total_cmp(&time_of(&b["lastUpdated"]).unwrap_or(0.0)));
    let chat = chat.ok_or("Gemini CLI doesn't have that chat any more.")?;
    let mut log = Log::default();
    for m in chat["messages"].as_array().into_iter().flatten() {
        let text = words(&m["content"]);
        match m["type"].as_str() {
            Some("user") => log.user(&said(&m["content"]), Vec::new()),
            Some("gemini") => {
                log.text(&text);
                for t in m["toolCalls"].as_array().into_iter().flatten() {
                    let call = t["id"].as_str().unwrap_or("");
                    log.tool(t["name"].as_str().unwrap_or("tool"), &t["args"], call);
                    let said = t["resultDisplay"].as_str().map(str::to_string).or_else(|| t["result"][0]["functionResponse"]["response"]["output"].as_str().map(str::to_string));
                    log.tool_out(call, &json!(said), t["status"] == "error");
                }
            }
            Some("error") => log.error(&text),
            _ => {}
        }
    }
    Ok(log.finish())
}
