use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::{Value, json};

use super::{Found, Log, PEEK_MOST, Session, each_line, from_fridae, has, in_parallel, modified, name_or, time_of};

const TAIL: u64 = 262_144;
const PICTURES_MOST: usize = 8;

static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    let tags = ["system-reminder", "local-command-caveat", "local-command-stdout", "local-command-stderr", "command-message", "task-notification", "fridae_now", "ide_opened_file", "ide_selection", "artifact-view-context", "side-sessions-event", "wake", "create-pr-command", "agent-message", "cross-session-message"];
    let each: Vec<String> = tags.iter().map(|t| format!(r"<{t}\b[^>]*>.*?</{t}>")).collect();
    Regex::new(&format!("(?s){}", each.join("|"))).unwrap()
});
static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<command-name>\s*(.*?)\s*</command-name>(?:.*?<command-args>\s*(.*?)\s*</command-args>)?").unwrap());

fn is_log(line: &[u8]) -> bool {
    has(line, "\"type\":\"api-request") || has(line, "\"type\":\"file-history")
}

pub fn said(text: &str) -> String {
    if let Some(c) = COMMAND.captures(text) {
        return format!("{} {}", &c[1], c.get(2).map(|m| m.as_str()).unwrap_or("")).trim().to_string();
    }
    let text = HIDDEN.replace_all(text, "");
    let text = text.trim();
    if text.starts_with("[Request interrupted by user") || text.starts_with("Caveat: The messages below") { String::new() } else { text.to_string() }
}

fn words(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n\n"),
        _ => String::new(),
    }
}

fn typed(row: &Value) -> Option<&Value> {
    if row["isSidechain"] == true {
        return None;
    }
    if row["type"] == "attachment" {
        let a = &row["attachment"];
        let by_user = a["type"] == "queued_command" && a["isMeta"] != true && a["commandMode"].as_str().is_none_or(|m| m == "prompt") && a["origin"]["kind"].as_str().is_none_or(|k| k == "human");
        return by_user.then_some(&a["prompt"]);
    }
    let hidden = ["isMeta", "isCompactSummary", "isVisibleInTranscriptOnly"].iter().any(|k| row[*k] == true);
    if row["type"] != "user" || hidden || row["origin"]["kind"].as_str().is_some_and(|k| k != "human") {
        return None;
    }
    let content = &row["message"]["content"];
    let answers = content.as_array().is_some_and(|c| c.iter().any(|b| b["type"] == "tool_result"));
    (!answers).then_some(content)
}

fn origin(entry: &str) -> &'static str {
    match entry {
        "claude-desktop" => "Claude desktop app",
        "t3-code" => "T3 Code",
        "claude-vscode" => "Claude in VS Code",
        _ => "Claude Code",
    }
}

pub fn tail(path: &Path) -> Vec<u8> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = File::open(path)?;
        let from = f.metadata()?.len().saturating_sub(TAIL);
        f.seek(SeekFrom::Start(from))?;
        let mut out = Vec::new();
        f.take(TAIL).read_to_end(&mut out)?;
        if from > 0 {
            let cut = out.iter().position(|b| *b == b'\n').map(|i| i + 1).unwrap_or(out.len());
            out.drain(..cut);
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

fn peek(path: &Path) -> Option<Found> {
    let id = path.file_stem()?.to_str()?.to_string();
    let (mut entry, mut cwd, mut first, mut title, mut given, mut own) = (String::new(), None::<String>, String::new(), None::<String>, None::<String>, false);
    let mut names = |row: &Value| {
        if let Some(t) = row["customTitle"].as_str() {
            given = Some(t.to_string());
        } else if let Some(t) = row["aiTitle"].as_str().or(row["summary"].as_str().filter(|_| row["type"] == "summary")) {
            title = Some(t.to_string());
        }
    };
    each_line(path, PEEK_MOST, |line| {
        if is_log(line) {
            return true;
        }
        let Ok(row) = serde_json::from_slice::<Value>(line) else { return true };
        names(&row);
        if entry.is_empty() && let Some(e) = row["entrypoint"].as_str() {
            entry = e.to_string();
        }
        if cwd.is_none() {
            cwd = row["cwd"].as_str().map(str::to_string);
        }
        if let Some(content) = typed(&row) {
            let raw = words(content);
            own = own || from_fridae(&raw);
            first = said(&raw);
            if first.is_empty() && content.as_array().is_some_and(|c| c.iter().any(|b| b["type"] == "image")) {
                first = "Picture".into();
            }
        }
        first.is_empty()
    })
    .ok()?;
    if first.is_empty() || own {
        return None;
    }
    let mut updated = None;
    for line in tail(path).split(|b| *b == b'\n') {
        if !(has(line, "\"timestamp\"") || has(line, "itle\"")) || is_log(line) {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(line) else { continue };
        names(&row);
        updated = time_of(&row["timestamp"]).or(updated);
    }
    Some(Found {
        name: name_or(given.as_deref().or(title.as_deref()), &first),
        origin: origin(&entry).into(),
        ai: "claude".into(),
        project: cwd,
        updated: updated.unwrap_or_else(|| modified(path)),
        session: Some(Session { ai: "claude".into(), id: id.clone(), file: Some(path.to_path_buf()) }),
        id,
    })
}

fn files(root: &Path) -> Vec<PathBuf> {
    let folders = fs::read_dir(root.join("projects")).into_iter().flatten().flatten().map(|d| d.path()).filter(|p| p.is_dir());
    let mut out: Vec<PathBuf> = folders
        .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl") && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| !n.starts_with("agent-")))
        .collect();
    out.sort();
    out
}

pub fn file_of(root: &Path, session: &str) -> Option<PathBuf> {
    let name = format!("{session}.jsonl");
    let found = fs::read_dir(root.join("projects")).ok()?.flatten().map(|d| d.path().join(&name)).filter(|p| p.is_file());
    found.max_by(|a, b| modified(a).total_cmp(&modified(b)))
}

pub fn list(root: &Path) -> Vec<Found> {
    super::by_id(in_parallel(&files(root), |p| peek(p)))
}

struct Row {
    uuid: String,
    parent: Option<String>,
    human: bool,
    steps: Vec<Step>,
}

enum Step {
    User(String, Vec<String>),
    Text(String),
    Tool(String, Value, String),
    Out(String, Value, bool),
    Error(String),
}

fn pictures(content: &Value) -> Vec<String> {
    let parts = content.as_array().into_iter().flatten().filter(|b| b["type"] == "image");
    parts.filter_map(|b| b["source"]["data"].as_str()).take(PICTURES_MOST).filter_map(crate::attach::save_chat_image_b64).collect()
}

fn short(content: &Value) -> Value {
    match content {
        Value::Array(parts) => Value::Array(parts.iter().filter(|p| p["type"] == "text").cloned().collect()),
        other => other.clone(),
    }
}

fn steps(row: &Value) -> Vec<Step> {
    if let Some(content) = typed(row) {
        let (text, images) = (said(&words(content)), pictures(content));
        return if text.is_empty() && images.is_empty() { Vec::new() } else { vec![Step::User(text, images)] };
    }
    let mut out = Vec::new();
    let failed = row["isApiErrorMessage"] == true;
    for b in row["message"]["content"].as_array().into_iter().flatten() {
        match (row["type"].as_str(), b["type"].as_str()) {
            (Some("assistant"), Some("text")) => {
                let text = b["text"].as_str().unwrap_or("").to_string();
                out.push(if failed { Step::Error(text) } else { Step::Text(text) });
            }
            (Some("assistant"), Some("tool_use" | "server_tool_use")) => out.push(Step::Tool(b["name"].as_str().unwrap_or("").into(), b["input"].clone(), b["id"].as_str().unwrap_or("").into())),
            (Some("user"), Some("tool_result")) => out.push(Step::Out(b["tool_use_id"].as_str().unwrap_or("").into(), short(&b["content"]), b["is_error"] == true)),
            _ => {}
        }
    }
    out
}

fn kept(rows: &[Row]) -> Vec<bool> {
    let place: HashMap<&str, usize> = rows.iter().enumerate().map(|(i, r)| (r.uuid.as_str(), i)).collect();
    let before = |i: usize| rows[i].parent.as_deref().and_then(|p| place.get(p).copied().filter(|p| *p < i).or_else(|| i.checked_sub(1)));
    let mut active = HashSet::new();
    let mut at = rows.len().checked_sub(1);
    while let Some(i) = at {
        active.insert(i);
        at = before(i);
    }
    let mut asked: Vec<Option<usize>> = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let by = if r.human { Some(i) } else { before(i).and_then(|p| asked[p]) };
        asked.push(by);
    }
    asked.into_iter().map(|a| a.is_none_or(|a| active.contains(&a))).collect()
}

pub fn load(found: &Found) -> Result<Vec<Value>, String> {
    let path = found.session.as_ref().and_then(|s| s.file.as_deref()).ok_or("Its file is gone.")?;
    let mut rows: Vec<Row> = Vec::new();
    each_line(path, usize::MAX, |line| {
        if !has(line, "\"uuid\":") || is_log(line) {
            return true;
        }
        let Ok(row) = serde_json::from_slice::<Value>(line) else { return true };
        let Some(uuid) = row["uuid"].as_str() else { return true };
        if row["isSidechain"] == true {
            return true;
        }
        let steps = steps(&row);
        rows.push(Row {
            uuid: uuid.to_string(),
            parent: row["parentUuid"].as_str().or(row["logicalParentUuid"].as_str()).map(str::to_string),
            human: matches!(steps.first(), Some(Step::User(..))),
            steps,
        });
        true
    })
    .map_err(|e| format!("Couldn't read it: {e}"))?;
    let keep = kept(&rows);
    let mut log = Log::default();
    for step in rows.into_iter().zip(keep).filter(|(_, k)| *k).flat_map(|(r, _)| r.steps) {
        match step {
            Step::User(text, images) => log.user(&text, images),
            Step::Text(text) => log.text(&text),
            Step::Tool(name, input, call) => log.tool(&name, &input, &call),
            Step::Out(call, content, error) => log.tool_out(&call, &content, error),
            Step::Error(text) => log.error(&text),
        }
    }
    Ok(log.finish())
}

pub fn copy(data: &[u8], session: &str, new: &str) -> Option<Vec<u8>> {
    let (was, now) = (format!("\"sessionId\":\"{session}\""), format!("\"sessionId\":\"{new}\""));
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut any = false;
    for line in data.split_inclusive(|b| *b == b'\n').filter(|l| l.ends_with(b"\n")) {
        if !has(line, "\"uuid\":") && !has(line, "itle\":") {
            continue;
        }
        if is_log(line) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(line) else { continue };
        any = any || text.contains(&was);
        out.extend_from_slice(text.replace(&was, &now).as_bytes());
    }
    (any && serde_json::from_slice::<Value>(out.split(|b| *b == b'\n').next()?).is_ok_and(|v| v != json!(null))).then_some(out)
}
