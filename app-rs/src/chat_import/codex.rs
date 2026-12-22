use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::{Found, Log, PEEK_MOST, Session, by_id, each_line, from_fridae, has, in_parallel, modified, name_or, open_lines, time_of};

const BASES_MOST: usize = 8;

pub fn said(text: &str) -> String {
    const SEEN: &str = "</in-app-browser-context>";
    let text = match text.find(SEEN) {
        Some(i) if text.trim_start().starts_with("<in-app-browser-context") => text[i + SEEN.len()..].trim().trim_start_matches("## My request:"),
        _ => text,
    };
    const ASKED: &str = "## My request for Codex:";
    if let Some(i) = text.find(ASKED) {
        return text[i + ASKED.len()..].trim().to_string();
    }
    let t = text.trim();
    let app = ["<environment_context", "# AGENTS.md instructions", "<user_instructions", "<turn_aborted", "<external_codex_apps", "<send_user_message_question", "<subagent_notification", "<permissions instructions"];
    if app.iter().any(|p| t.starts_with(p)) { String::new() } else { t.to_string() }
}

fn words(content: &Value) -> String {
    let parts = content.as_array().into_iter().flatten();
    let text = parts.filter_map(|p| p["text"].as_str()).map(said).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    let picture = |p: &Value| p["type"].as_str().is_some_and(|t| t.to_lowercase().contains("image"));
    if text.is_empty() && content.as_array().is_some_and(|c| c.iter().any(picture)) { "Picture".into() } else { text }
}

fn asked(p: &Value) -> Option<String> {
    let text = match (p["type"].as_str()?, p["role"].as_str()) {
        ("item_completed", _) if p["item"]["type"] == "UserMessage" => words(&p["item"]["content"]),
        ("user_message", _) => {
            let text = said(p["message"].as_str().unwrap_or(""));
            let pictures = ["images", "local_images"].iter().any(|k| p[*k].as_array().is_some_and(|i| !i.is_empty()));
            if text.is_empty() && pictures { "Picture".into() } else { text }
        }
        ("message", Some("user")) => words(&p["content"]),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

/// A thread Codex started for itself. (`{"custom": name}` is a chat of the user's own, in an app built on Codex.)
fn helper(meta: &Value) -> bool {
    let source = &meta["source"];
    !source["subagent"].is_null() || !source["internal"].is_null() || matches!(meta["thread_source"].as_str(), Some("subagent" | "guardian_review" | "memory_consolidation"))
}

fn origin(who: &str) -> &'static str {
    let who = who.to_lowercase();
    if who.contains("t3") {
        "T3 Code"
    } else if who.contains("desktop") {
        "ChatGPT desktop app"
    } else if who.contains("vscode") {
        "Codex in VS Code"
    } else {
        "Codex CLI"
    }
}

fn head(path: &Path) -> Option<Value> {
    let mut line = Vec::new();
    std::io::BufRead::read_until(&mut open_lines(path).ok()?, b'\n', &mut line).ok()?;
    let row: Value = serde_json::from_slice(&line).ok()?;
    (row["type"] == "session_meta").then(|| row["payload"].clone())
}

fn peek(path: &Path, names: &HashMap<String, String>) -> Option<Found> {
    let meta = head(path)?;
    let id = meta["id"].as_str()?.to_string();
    if helper(&meta) {
        return None;
    }
    let mut first = String::new();
    each_line(path, PEEK_MOST, |line| {
        if !(has(line, "user_message\"") || has(line, "\"UserMessage\"") || has(line, "\"role\":\"user\"")) {
            return true;
        }
        if let Some(text) = serde_json::from_slice::<Value>(line).ok().and_then(|r| asked(&r["payload"])) {
            first = text;
        }
        first.is_empty()
    })
    .ok()?;
    let forked = !meta["history_base"].is_null();
    if (first.is_empty() && !forked) || from_fridae(&first) {
        return None;
    }
    Some(Found {
        name: name_or(names.get(&id).map(String::as_str), &first),
        origin: origin(meta["originator"].as_str().unwrap_or("")).into(),
        ai: "chatgpt".into(),
        project: meta["cwd"].as_str().map(str::to_string),
        updated: last_said(path).unwrap_or_else(|| modified(path)),
        session: Some(Session { ai: "chatgpt".into(), id: id.clone(), file: Some(path.to_path_buf()) }),
        id,
    })
}

fn files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if kind.is_dir() && depth < 6 {
                walk(&e.path(), depth + 1, out);
            } else if kind.is_file() && name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")) {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    for d in ["sessions", "archived_sessions"] {
        walk(&root.join(d), 0, &mut out);
    }
    out.sort();
    out
}

fn last_said(path: &Path) -> Option<f64> {
    if path.extension().is_some_and(|e| e == "zst") {
        return None;
    }
    let tail = super::claude_code::tail(path);
    let mut rows = tail.split(|b| *b == b'\n').rev().filter_map(|l| serde_json::from_slice::<Value>(l).ok());
    rows.find_map(|r| time_of(&r["timestamp"]))
}

fn names(root: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in fs::read_to_string(root.join("session_index.jsonl")).unwrap_or_default().lines() {
        let Ok(row) = serde_json::from_str::<Value>(line) else { continue };
        if let (Some(id), Some(name)) = (row["id"].as_str(), row["thread_name"].as_str()) {
            out.insert(id.to_string(), name.to_string());
        }
    }
    out
}

pub fn list(root: &Path) -> Vec<Found> {
    let names = names(root);
    by_id(in_parallel(&files(root), |p| peek(p, &names)))
}

pub fn file_of(root: &Path, session: &str) -> Option<PathBuf> {
    let ends = [format!("-{session}.jsonl"), format!("-{session}.jsonl.zst")];
    files(root).into_iter().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| ends.iter().any(|e| n.ends_with(e)))).max_by(|a, b| modified(a).total_cmp(&modified(b)))
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Items,
    Events,
    Raw,
}

enum Step {
    User(String),
    Text(String),
    Tool(String, Value, String),
    Out(String, Value, bool),
    Error(String),
    Undo(u64),
}

fn item_steps(item: &Value, out: &mut Vec<(Style, Step)>) {
    let call = item["id"].as_str().unwrap_or("").to_string();
    let failed = matches!(item["status"].as_str(), Some("failed" | "declined"));
    let mut tool = |name: &str, input: Value, answer: Value, error: bool| {
        out.push((Style::Items, Step::Tool(name.to_string(), input, call.clone())));
        out.push((Style::Items, Step::Out(call.clone(), answer, error)));
    };
    match item["type"].as_str().unwrap_or("") {
        "UserMessage" => out.push((Style::Items, Step::User(words(&item["content"])))),
        "AgentMessage" => {
            let text = item["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n\n");
            out.push((Style::Items, Step::Text(text)));
        }
        "CommandExecution" => {
            let asked = item["parsed_cmd"].as_array().and_then(|c| c.first()).and_then(|c| c["cmd"].as_str()).map(|c| json!(c)).unwrap_or_else(|| item["command"].clone());
            tool("Bash", json!({"command": asked}), item["aggregated_output"].clone(), failed || item["exit_code"].as_i64().is_some_and(|c| c != 0));
        }
        "McpToolCall" => tool(item["tool"].as_str().unwrap_or("tool"), item["arguments"].clone(), item["result"]["content"].clone(), failed || item["result"]["isError"] == true),
        "FileChange" => {
            let files: Vec<&String> = item["changes"].as_object().into_iter().flatten().map(|(k, _)| k).collect();
            tool("Edit", json!({"path": files}), Value::Null, failed);
        }
        "ImageView" => tool("Read", json!({"path": item["path"]}), Value::Null, false),
        "WebSearch" => tool("WebSearch", json!({"query": item["query"]}), Value::Null, false),
        "Extension" => tool(if item["query"].is_string() { "WebSearch" } else { item["kind"].as_str().unwrap_or("tool") }, json!({"query": item["query"]}), Value::Null, false),
        _ => {}
    }
}

fn arguments(p: &Value) -> Value {
    let raw = p["arguments"].as_str().or(p["input"].as_str()).unwrap_or("");
    serde_json::from_str::<Value>(raw).ok().filter(Value::is_object).unwrap_or_else(|| json!({"command": raw}))
}

fn answer(output: &Value) -> Value {
    match output {
        Value::Array(parts) => json!(parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")),
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(v) if v["output"].is_string() => v["output"].clone(),
            _ => output.clone(),
        },
        other => other["content"].clone(),
    }
}

fn steps(row: &Value, out: &mut Vec<(Style, Step)>) {
    let p = &row["payload"];
    let call = p["call_id"].as_str().unwrap_or("").to_string();
    match (row["type"].as_str(), p["type"].as_str().unwrap_or("")) {
        (Some("event_msg"), "item_completed") => item_steps(&p["item"], out),
        (Some("event_msg"), "user_message") => out.push((Style::Events, Step::User(asked(p).unwrap_or_default()))),
        (Some("event_msg"), "thread_rolled_back") => out.push((Style::Raw, Step::Undo(p["num_turns"].as_u64().unwrap_or(0)))),
        (Some("event_msg"), "error" | "stream_error") => out.push((Style::Raw, Step::Error(p["message"].as_str().unwrap_or("").into()))),
        (Some("response_item"), "message") if p["role"] == "user" => out.push((Style::Raw, Step::User(asked(p).unwrap_or_default()))),
        (Some("response_item"), "message") if p["role"] == "assistant" => {
            let text = p["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n\n");
            out.push((Style::Raw, Step::Text(text)));
        }
        (Some("response_item"), "function_call" | "custom_tool_call") => {
            let name = p["name"].as_str().unwrap_or("tool");
            let name = if matches!(name, "shell" | "shell_command" | "exec_command" | "exec" | "container.exec") { "Bash" } else if name == "apply_patch" { "Edit" } else { name };
            let input = if name == "Edit" { json!({"path": patched(p["input"].as_str().unwrap_or(""))}) } else { arguments(p) };
            out.push((Style::Raw, Step::Tool(name.into(), input, call)));
        }
        (Some("response_item"), "local_shell_call") => out.push((Style::Raw, Step::Tool("Bash".into(), json!({"command": p["action"]["command"]}), call))),
        (Some("response_item"), "web_search_call") => out.push((Style::Raw, Step::Tool("WebSearch".into(), json!({"query": p["action"]["query"]}), call))),
        (Some("response_item"), "function_call_output" | "custom_tool_call_output") => out.push((Style::Raw, Step::Out(call, answer(&p["output"]), false))),
        _ => {}
    }
}

fn patched(patch: &str) -> Vec<String> {
    patch.lines().filter_map(|l| ["*** Update File: ", "*** Add File: ", "*** Delete File: "].iter().find_map(|h| l.strip_prefix(h))).map(str::to_string).collect()
}

fn asks(all: &[(Style, Step)], style: Style) -> bool {
    all.iter().any(|(s, step)| *s == style && matches!(step, Step::User(t) if !t.is_empty()))
}

fn chosen(mut all: Vec<(Style, Step)>, out: &mut Vec<Step>) {
    let first = all.iter().position(|(s, step)| *s == Style::Items && matches!(step, Step::User(t) if !t.is_empty()));
    let newer = first.map(|i| all.split_off(i)).unwrap_or_default();
    if let Some((_, Step::User(same))) = newer.first() {
        while let Some(i) = all.iter().rposition(|(_, s)| matches!(s, Step::User(t) if !t.is_empty()))
            && matches!(&all[i].1, Step::User(t) if t == same)
            && !all[i..].iter().any(|(_, s)| matches!(s, Step::Text(_) | Step::Tool(..)))
        {
            // (only the old-style copies of this message: the same words with an answer after them were said before)
            all.truncate(i);
        }
        if !all.iter().any(|(_, s)| matches!(s, Step::Text(_) | Step::Tool(..))) {
            all.clear();
        }
    }
    let events = asks(&all, Style::Events);
    let older = all.into_iter().filter(|(style, step)| match (step, style) {
        (Step::Error(_) | Step::Undo(_), _) => true,
        (_, Style::Items) => false,
        (Step::User(_), Style::Events) => events,
        (Step::User(_), Style::Raw) => !events,
        _ => true,
    });
    out.extend(older.map(|(_, step)| step));
    out.extend(newer.into_iter().filter(|(style, step)| *style == Style::Items || matches!(step, Step::Error(_) | Step::Undo(_))).map(|(_, step)| step));
}

fn read(root: &Path, path: &Path, end: usize, deep: usize, out: &mut Vec<Step>) -> Result<(), String> {
    let (mut seen, mut own) = (0, Vec::new());
    if let Some(base) = head(path).map(|m| m["history_base"].clone()).filter(Value::is_object)
        && deep < BASES_MOST
        && let Some(id) = base["thread_id"].as_str()
        && let Some(from) = file_of(root, id)
    {
        read(root, &from, base["end_byte_offset"].as_u64().map(|n| n as usize).unwrap_or(usize::MAX), deep + 1, out)?;
    }
    each_line(path, usize::MAX, |line| {
        seen += line.len();
        if seen > end {
            return false;
        }
        if (has(line, "\"response_item\"") || has(line, "\"event_msg\""))
            && !has(line, "\"token_count\"")
            && let Ok(row) = serde_json::from_slice::<Value>(line)
        {
            steps(&row, &mut own);
        }
        true
    })
    .map_err(|e| format!("Couldn't read it: {e}"))?;
    chosen(own, out);
    Ok(())
}

pub fn load(root: &Path, found: &Found) -> Result<Vec<Value>, String> {
    let path = found.session.as_ref().and_then(|s| s.file.as_deref()).ok_or("Its file is gone.")?;
    let mut all = Vec::new();
    read(root, path, usize::MAX, 0, &mut all)?;
    let mut log = Log::default();
    for step in all {
        match step {
            Step::User(text) => log.user(&text, Vec::new()),
            Step::Text(text) => log.text(&text),
            Step::Tool(name, input, call) => log.tool(&name, &input, &call),
            Step::Out(call, content, error) => log.tool_out(&call, &content, error),
            Step::Error(text) => log.error(&text),
            Step::Undo(turns) => log.undo(turns),
        }
    }
    Ok(log.finish())
}

pub fn copy(data: &[u8], session: &str, new: &str) -> Option<Vec<u8>> {
    let nl = data.iter().position(|b| *b == b'\n')?;
    let head: Value = serde_json::from_slice(&data[..nl]).ok()?;
    if head["type"] != "session_meta" || head["payload"]["id"] != session || !head["payload"]["history_base"].is_null() {
        return None;
    }
    let text = std::str::from_utf8(data).ok()?;
    let mut out = text.to_string();
    for key in ["id", "session_id", "thread_id"] {
        out = out.replace(&format!("\"{key}\":\"{session}\""), &format!("\"{key}\":\"{new}\""));
    }
    Some(out.into_bytes())
}
