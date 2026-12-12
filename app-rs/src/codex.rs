//! ChatGPT via OpenAI's headless `codex exec` CLI (`--json`, `-c sandbox_mode="workspace-write"` in Ask me,
//! `--dangerously-bypass-approvals-and-sandbox` in Full auto / Studio).
//!
//! Tool servers and Fridae's toolbox are passed per-turn via `-c` overrides rather than workspace files.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Instant, SystemTime},
};

use serde_json::{Map, Value, json};

use crate::{
    antigravity::{Out, pictures_in},
    live::{backoff_secs, is_http_server, is_link, is_picture_tool, lock, push_tool_out, run_captured},
    paths,
};

const BEGIN: &str = "# fridae-studios:begin (written by Fridae Studios; edit outside these two lines)";
const END: &str = "# fridae-studios:end";
const BUILTIN_SERVERS: [&str; 5] = ["rbxkit", "Roblox_Studio", "agy_fast", "fridae", "fridae-direct"];

const REFRESH_TTL_SECS: u64 = 5 * 60;
const BINARY_CHECK_SECS: u64 = 30;

type BinaryFp = (PathBuf, Option<SystemTime>);

#[derive(Default)]
struct ModelCache {
    models: Vec<(String, String)>,
    efforts: BTreeMap<String, Vec<String>>,
    last_probe: Option<Instant>,
    last_fp_check: Option<Instant>,
    failures: u32,
    binary_fp: Option<BinaryFp>,
}

/// Cached Codex models, per-model reasoning efforts, probe timestamps, and binary fingerprint.
static MODELS: Mutex<ModelCache> = Mutex::new(ModelCache {
    models: Vec::new(),
    efforts: BTreeMap::new(),
    last_probe: None,
    last_fp_check: None,
    failures: 0,
    binary_fp: None,
});
static LOADING: AtomicBool = AtomicBool::new(false);

fn binary_fingerprint() -> Option<BinaryFp> {
    let exe = paths::find_codex()?;
    let real = fs::canonicalize(&exe).unwrap_or(exe);
    let mtime = fs::metadata(&real).ok().and_then(|m| m.modified().ok());
    Some((real, mtime))
}

fn refresh_due(empty: bool, elapsed_secs: Option<u64>, failures: u32, binary_changed: bool) -> bool {
    let Some(elapsed) = elapsed_secs else { return true };
    if empty {
        elapsed >= backoff_secs(failures)
    } else {
        elapsed >= REFRESH_TTL_SECS || (binary_changed && elapsed >= BINARY_CHECK_SECS)
    }
}

/// Parses `codex debug models` JSON into priority-ordered `(slug, display_name)` pairs and per-model effort lists.
pub fn parse_catalog(raw: &str) -> (Vec<(String, String)>, BTreeMap<String, Vec<String>>) {
    let Ok(d) = serde_json::from_str::<Value>(raw) else { return (Vec::new(), BTreeMap::new()) };
    let mut list: Vec<(i64, String, String, Vec<String>)> = d["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let slug = m["slug"].as_str()?.to_string();
            let name = m["display_name"].as_str()?.to_string();
            let priority = m["priority"].as_i64().unwrap_or(99);
            let mut efforts = Vec::new();
            for lvl in m["supported_reasoning_levels"].as_array().into_iter().flatten() {
                if let Some(e) = lvl["effort"].as_str()
                    && crate::agents::ALL_EFFORTS.contains(&e)
                    && !efforts.iter().any(|x| x == e)
                {
                    efforts.push(e.to_string());
                }
            }
            Some((priority, slug, name, efforts))
        })
        .collect();
    list.sort_by_key(|m| m.0);
    let mut models = Vec::with_capacity(list.len());
    let mut efforts = BTreeMap::new();
    for (_, id, name, ef) in list {
        if !ef.is_empty() {
            efforts.insert(id.clone(), ef);
        }
        models.push((id, name));
    }
    (models, efforts)
}

/// Parses `codex debug models` JSON into `(slug, display_name)` pairs ordered by priority.
pub fn parse_models(raw: &str) -> Vec<(String, String)> {
    parse_catalog(raw).0
}

/// Fetches Codex's model catalog (`codex debug models`) in the background (with backoff via `refresh_models`).
pub fn load_models() {
    if LOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    {
        let mut m = lock(&MODELS);
        let now = Instant::now();
        m.last_probe = Some(now);
        m.last_fp_check = Some(now);
    }
    std::thread::spawn(|| {
        let fp = binary_fingerprint();
        let probe_with = |exe: &Path, account: Option<&str>| -> (Vec<(String, String)>, BTreeMap<String, Vec<String>>) {
            let mut cmd = Command::new(exe);
            cmd.args(["debug", "models"]);
            paths::child_env(&mut cmd, "chatgpt");
            if !crate::accounts::env_of(&mut cmd, "chatgpt", account) {
                return (Vec::new(), BTreeMap::new());
            }
            run_captured(&mut cmd, std::time::Duration::from_secs(60), false)
                .map(|(out, _)| parse_catalog(&out))
                .unwrap_or_default()
        };
        let (list, efforts) = paths::find_codex()
            .map(|exe| {
                let first = if crate::signin::known_out("chatgpt") { (Vec::new(), BTreeMap::new()) } else { probe_with(&exe, None) };
                if !first.0.is_empty() {
                    return first;
                }
                for name in crate::accounts::list("chatgpt") {
                    if crate::accounts::ready("chatgpt", &name) {
                        let got = probe_with(&exe, Some(&name));
                        if !got.0.is_empty() {
                            return got;
                        }
                    }
                }
                if crate::signin::known_out("chatgpt") { probe_with(&exe, None) } else { first }
            })
            .unwrap_or_default();
        let mut m = lock(&MODELS);
        let now = Instant::now();
        m.last_probe = Some(now);
        m.last_fp_check = Some(now);
        if !list.is_empty() {
            m.models = list;
            m.efforts = efforts;
            m.failures = 0;
            m.binary_fp = fp;
        } else {
            m.failures = m.failures.saturating_add(1);
        }
        LOADING.store(false, Ordering::SeqCst);
    });
}

/// Refreshes Codex's model catalog: retries with backoff when empty, every 5 minutes once loaded,
/// or immediately after `codex` is upgraded on disk.
pub fn refresh_models() {
    let (empty, elapsed, failures, check_fp, prev_fp) = {
        let mut m = lock(&MODELS);
        let empty = m.models.is_empty();
        let elapsed = m.last_probe.map(|t| t.elapsed().as_secs());
        let check_fp = !empty
            && elapsed.is_some_and(|e| e >= BINARY_CHECK_SECS && e < REFRESH_TTL_SECS)
            && m.last_fp_check.is_none_or(|t| t.elapsed().as_secs() >= BINARY_CHECK_SECS);
        if check_fp {
            m.last_fp_check = Some(Instant::now());
        }
        (empty, elapsed, m.failures, check_fp, if check_fp { m.binary_fp.clone() } else { None })
    };
    let binary_changed = check_fp && binary_fingerprint() != prev_fp;
    if refresh_due(empty, elapsed, failures, binary_changed) {
        load_models();
    }
}

/// Models Codex offers as `(id, name)`, best first (empty until loaded).
pub fn models() -> Vec<(String, String)> {
    lock(&MODELS).models.clone()
}

/// Supported reasoning efforts per Codex model slug (only models whose catalog lists efforts).
pub fn model_efforts() -> BTreeMap<String, Vec<String>> {
    lock(&MODELS).efforts.clone()
}

/// Supported reasoning efforts for `model` (or the default Codex model when `None`), if known from the catalog.
pub fn efforts_for(model: Option<&str>) -> Option<Vec<String>> {
    let m = lock(&MODELS);
    let key = model.map(str::to_string).or_else(|| {
        m.models.iter().find(|(id, _)| id.contains("astra")).or(m.models.first()).map(|(id, _)| id.clone())
    })?;
    m.efforts.get(&key).cloned()
}

/// Union of reasoning efforts supported across loaded Codex models (in canonical order), falling back to base efforts.
pub fn all_efforts() -> Vec<String> {
    let m = lock(&MODELS);
    let mut out: Vec<String> = crate::agents::ALL_EFFORTS
        .iter()
        .filter(|e| m.efforts.values().any(|list| list.iter().any(|x| x == **e)))
        .map(|e| (*e).to_string())
        .collect();
    if out.is_empty() {
        out = crate::agents::EFFORTS.iter().map(|e| (*e).to_string()).collect();
    }
    out
}

/// Default ChatGPT model: newest Astra, else first listed.
pub fn default_model() -> Option<String> {
    let list = models();
    list.iter().find(|(id, _)| id.contains("astra")).or(list.first()).map(|(id, _)| id.clone())
}

/// Builds the `codex exec` (or `codex exec resume`) command for one turn in `workspace` with per-turn `-c` MCP overrides.
///
/// Uses `-c sandbox_mode="workspace-write"` in Ask me (so both `exec` and `exec resume` accept it — `exec resume`
/// rejects `--sandbox`), and `--dangerously-bypass-approvals-and-sandbox` in Full auto / Studio. Options always precede
/// positional `[SESSION_ID]` and `-` (stdin prompt).
#[allow(clippy::too_many_arguments)]
pub fn command(
    exe: &Path,
    workspace: &Path,
    servers: &Value,
    thread: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    full: bool,
    toolbox: Option<&crate::app_mcp::Wire>,
    images: &[PathBuf],
) -> Command {
    unwrite_servers(workspace);
    let mut cmd = Command::new(exe);
    cmd.arg("exec");
    if thread.is_some() {
        cmd.arg("resume");
    }
    cmd.args(["--json", "--skip-git-repo-check", "--trust"]);
    if full {
        cmd.arg("--dangerously-bypass-approvals-and-sandbox");
    } else {
        cmd.args(["-c", "sandbox_mode=\"workspace-write\""]);
    }
    if let Some(model) = model {
        cmd.args(["--model", model]);
    }
    if let Some(e) = effort {
        cmd.args(["-c", &format!("model_reasoning_effort={}", quoted(e))]);
    }
    for img in images {
        cmd.arg("-i").arg(img);
    }
    let (overrides, extra_env) = server_overrides(servers, &paths::allowed_commands());
    for o in overrides {
        cmd.args(["-c", &o]);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    if let Some(w) = toolbox {
        for o in toolbox_overrides(&w.url) {
            cmd.args(["-c", &o]);
        }
        cmd.env("FRIDAE_MCP_KEY", &w.raw);
    }
    if let Some(id) = thread {
        cmd.arg(id);
    }
    cmd.arg("-").current_dir(workspace);
    cmd
}

/// Builds the kept-open `codex app-server --stdio` command with per-process `-c` MCP and toolbox overrides.
///
/// Model, effort, and per-turn sandbox/approval policies are passed on `thread/start` / `turn/start` so switching
/// model or effort mid-chat reuses the warm process without respawning, and mid-turn steering goes over `turn/steer`.
pub fn app_server_command(
    exe: &Path,
    workspace: &Path,
    servers: &Value,
    full: bool,
    toolbox: Option<&crate::app_mcp::Wire>,
) -> Command {
    unwrite_servers(workspace);
    let mut cmd = Command::new(exe);
    cmd.args(["app-server", "--stdio"]);
    cmd.args(["-c", if full { "sandbox_mode=\"danger-full-access\"" } else { "sandbox_mode=\"workspace-write\"" }]);
    let (overrides, extra_env) = server_overrides(servers, &paths::allowed_commands());
    for o in overrides {
        cmd.args(["-c", &o]);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    if let Some(w) = toolbox {
        for o in toolbox_overrides(&w.url) {
            cmd.args(["-c", &o]);
        }
        cmd.env("FRIDAE_MCP_KEY", &w.raw);
    }
    cmd.current_dir(workspace);
    cmd
}

/// What a side run (`/btw`) turns off: Codex keeps some built-in tools whatever is asked, so what holds it is the
/// read-only sandbox with no approvals, no shell, no web search, and none of the user's own MCP servers or hooks.
const ASIDE_OFF: [&str; 10] = ["shell_tool", "code_mode_host", "image_generation", "browser_use", "computer_use", "apps", "plugins", "multi_agent", "goals", "hooks"];

/// A side run, like Codex's own `/side`: an ephemeral fork of the chat's `thread` (nothing saved, the chat itself
/// untouched), or a new ephemeral run given the chat as text when there is none. It reads its prompt on stdin.
pub fn aside_command(exe: &Path, folder: &Path, thread: Option<&str>, model: Option<&str>) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("exec");
    if let Some(id) = thread {
        cmd.args(["fork", id]);
    }
    cmd.args(["--json", "--skip-git-repo-check", "--ephemeral", "--ignore-user-config"]);
    // (`exec fork` takes no `--sandbox`: the setting itself, for both)
    cmd.args(["-c", "sandbox_mode=\"read-only\"", "-c", "approval_policy=\"never\"", "-c", "web_search=\"disabled\""]);
    for f in ASIDE_OFF {
        cmd.args(["--disable", f]);
    }
    if let Some(model) = model {
        cmd.args(["--model", model]);
    }
    cmd.arg("-").current_dir(folder);
    cmd
}

/// A side run's answer: its final message (commentary such as "I'll check…" left out), and what it used.
pub fn aside_reply(printed: &str) -> Result<(String, crate::usage::Turn), String> {
    let (mut last, mut fin, mut used, mut failed) = (None, None, crate::usage::Turn::default(), None);
    for e in printed.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let item = &e["item"];
        match e["type"].as_str().unwrap_or("") {
            "item.completed" if item["type"] == "agent_message" => {
                if let Some(t) = item["text"].as_str().filter(|t| !t.trim().is_empty()) {
                    if item["phase"] == "final_answer" {
                        fin = Some(t.to_string());
                    }
                    last = Some(t.to_string());
                }
            }
            "turn.completed" => used = crate::usage::Turn::from_codex(&e["usage"]),
            "turn.failed" | "error" => failed = e["error"]["message"].as_str().or(e["message"].as_str()).map(str::to_string),
            _ => {}
        }
    }
    match fin.or(last) {
        Some(t) => Ok((t, used)),
        None => Err(failed.unwrap_or_else(|| "ChatGPT answered with nothing.".into())),
    }
}

/// Fridae's toolbox overrides (`fridae` + `fridae-direct`) with bearer token passed via `FRIDAE_MCP_KEY`.
fn toolbox_overrides(url: &str) -> Vec<String> {
    let qurl = quoted(url);
    let mut out = Vec::new();
    for (name, tools) in [("fridae", "disabled_tools"), ("fridae-direct", "enabled_tools")] {
        out.extend([
            format!("mcp_servers.{name}.url={qurl}"),
            format!("mcp_servers.{name}.bearer_token_env_var=\"FRIDAE_MCP_KEY\""),
            format!("mcp_servers.{name}.tool_timeout_sec=3900"),
            format!("mcp_servers.{name}.{tools}=[\"chat_wait\"]"),
            format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""),
        ]);
    }
    out.push("mcp_servers.fridae-direct.omit_tools_from=[\"code_mode\",\"deferred\"]".to_string());
    out.push(format!("developer_instructions={}", quoted(crate::app_mcp::instructions::system_text().trim())));
    out
}

/// Formats `s` as a TOML basic string (identical to JSON string quoting).
fn quoted(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

fn plain_key(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Converts MCP server specs into per-turn `-c mcp_servers.<name>.*` overrides and secret env pairs.
fn server_overrides(servers: &Value, allowed: &[String]) -> (Vec<String>, Vec<(String, String)>) {
    let (mut out, mut extra_env, mut hdr_idx) = (Vec::new(), Vec::new(), 0usize);
    for (name, server) in servers.as_object().unwrap_or(&Map::new()).iter().filter(|(n, _)| plain_key(n)) {
        if is_http_server(server) {
            let Some(url) = server["url"].as_str().filter(|u| !u.is_empty()) else { continue };
            out.push(format!("mcp_servers.{name}.url={}", quoted(url)));
            let mut env_hdr_pairs = Vec::new();
            for (hk, hv) in server["headers"].as_object().into_iter().flatten() {
                if let Some(val) = hv.as_str() {
                    hdr_idx += 1;
                    let env_key = format!("FRIDAE_MCP_HDR_{hdr_idx}");
                    env_hdr_pairs.push(format!("{} = {}", quoted(hk), quoted(&env_key)));
                    extra_env.push((env_key, val.to_string()));
                }
            }
            if !env_hdr_pairs.is_empty() {
                out.push(format!("mcp_servers.{name}.env_http_headers={{{}}}", env_hdr_pairs.join(", ")));
            }
        } else {
            let args: Vec<String> = server["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(quoted).collect();
            out.extend([
                format!("mcp_servers.{name}.command={}", quoted(server["command"].as_str().unwrap_or(""))),
                format!("mcp_servers.{name}.args=[{}]", args.join(",")),
                format!("mcp_servers.{name}.startup_timeout_sec=30"),
            ]);
            if BUILTIN_SERVERS.contains(&name.as_str()) {
                let env: Vec<String> = server["env"].as_object().into_iter().flatten().map(|(k, v)| format!("{} = {}", quoted(k), quoted(v.as_str().unwrap_or("")))).collect();
                out.push(format!("mcp_servers.{name}.env={{{}}}", env.join(", ")));
            } else {
                let mut keys = Vec::new();
                for (k, val) in server["env"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k, v.as_str()?))) {
                    keys.push(quoted(k));
                    extra_env.push((k.clone(), val.to_string()));
                }
                if !keys.is_empty() {
                    out.push(format!("mcp_servers.{name}.env_vars=[{}]", keys.join(",")));
                }
            }
            if name == "rbxkit" {
                let off: Vec<String> = crate::opencode::RUNS_CODE.iter().filter(|t| !allowed.iter().any(|a| a == *t)).map(|t| quoted(t)).collect();
                if !off.is_empty() {
                    out.push(format!("mcp_servers.rbxkit.disabled_tools=[{}]", off.join(",")));
                }
            }
        }
        out.extend([
            format!("mcp_servers.{name}.tool_timeout_sec=900"),
            format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""),
        ]);
    }
    (out, extra_env)
}

/// Removes any legacy Fridae block from `<workspace>/.codex/config.toml` (never follows symlinks).
fn unwrite_servers(workspace: &Path) {
    let dir = workspace.join(".codex");
    let path = dir.join("config.toml");
    if is_link(&path) || is_link(&dir) {
        return;
    }
    if let Ok(old) = fs::read_to_string(&path)
        && let Some(new) = without_block(&old)
    {
        let _ = fs::write(path, new);
    }
}

fn without_block(old: &str) -> Option<String> {
    let a = old.find(BEGIN)?;
    let b = a + old[a..].find(END)?;
    let rest = format!("{}{}", &old[..a], &old[b + END.len()..]);
    Some(if rest.trim().is_empty() { String::new() } else { rest.trim().to_string() + "\n" })
}

/// Reads one Codex turn's JSONL events.
#[derive(Default)]
pub struct Turn {
    shown: HashSet<String>,
}

fn reported_model(log: &str, started: f64, turn: Option<&str>) -> Option<String> {
    log.lines().rev().filter_map(|line| serde_json::from_str::<Value>(line).ok()).find_map(|v| {
        if v["type"] != "token_usage_record" || crate::limits::iso_secs(v["timestamp"].as_str()?)? < started { return None; }
        if turn.is_some_and(|id| v["payload"]["turn_id"].as_str() != Some(id)) { return None; }
        v["payload"]["model"].as_str().filter(|m| crate::expert_ai::model_id_ok(m)).map(str::to_string)
    })
}

pub fn model_used(session: &str, started: f64, turn: Option<&str>, codex_home: Option<&Path>) -> Option<String> {
    let mut file = fs::File::open(crate::carry::codex_rollout(session, codex_home)?).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(4 * 1024 * 1024);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(4 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
    reported_model(&String::from_utf8_lossy(&bytes), started, turn)
}

impl Turn {
    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        let item = &e["item"];
        match e["type"].as_str().unwrap_or("") {
            "thread.started" => {
                if let Some(id) = e["thread_id"].as_str().filter(|s| !s.is_empty()) {
                    out.push(Out::Conversation(id.to_string()));
                }
            }
            kind @ ("item.started" | "item.completed") => {
                let id = item["id"].as_str().unwrap_or("").to_string();
                let done = kind == "item.completed";
                let mut tool_args: Option<Value> = None;
                let tool = match item["type"].as_str().unwrap_or("") {
                    "reasoning" if done => {
                        let th = item["text"].as_str().map(str::to_string).or_else(|| {
                            let joined = item["summary"].as_array()?.iter().filter_map(|s| s.as_str().or_else(|| s["text"].as_str())).collect::<Vec<_>>().join("\n");
                            (!joined.trim().is_empty()).then_some(joined)
                        }).unwrap_or_default();
                        if !th.trim().is_empty() {
                            out.push(Out::Thinking(th.trim_end().to_string()));
                        }
                        None
                    }
                    "agent_message" if done => {
                        if let Some(text) = item["text"].as_str().filter(|t| !t.trim().is_empty()) {
                            out.push(Out::Text(text.to_string()));
                        }
                        None
                    }
                    "command_execution" => {
                        tool_args = item["command"].as_str().filter(|s| !s.trim().is_empty()).map(|c| json!({"command": c}));
                        Some("run_command".to_string())
                    }
                    "file_change" => {
                        tool_args = item["changes"].as_array().and_then(|a| a.first()).and_then(|c| c["path"].as_str()).filter(|s| !s.trim().is_empty()).map(|p| json!({"path": p}));
                        Some("Edit".to_string())
                    }
                    "web_search" => {
                        tool_args = item["query"].as_str().filter(|s| !s.trim().is_empty()).map(|q| json!({"query": q}));
                        Some("WebSearch".to_string())
                    }
                    "mcp_tool_call" => {
                        let tool = item["tool"].as_str().or(item["name"].as_str()).unwrap_or("a tool");
                        if let Some(server) = item["server"].as_str().filter(|s| matches!(*s, "fridae" | "fridae-direct")) {
                            if self.shown.insert(id) {
                                out.push(Out::Tool(format!("{server}.{tool}")));
                            }
                            return out;
                        }
                        if item["arguments"].as_object().is_some_and(|o| !o.is_empty()) {
                            tool_args = Some(item["arguments"].clone());
                        }
                        if done && is_picture_tool(tool) {
                            let pictures = pictures_in(&item["result"].to_string());
                            if !pictures.is_empty() {
                                out.push(Out::Pictures(pictures));
                            }
                        }
                        Some(tool.to_string())
                    }
                    _ => None,
                };
                if let Some(name) = tool.filter(|_| self.shown.insert(id)) {
                    push_tool_out(&mut out, name, tool_args);
                }
            }
            "turn.completed" => {
                out.push(Out::Usage(crate::usage::Turn::from_codex(&e["usage"])));
                out.push(Out::Finished);
            }
            "turn.failed" | "error" => {
                let why = e["error"]["message"].as_str().or(e["message"].as_str()).filter(|s| !s.is_empty()).unwrap_or("ChatGPT stopped with an error.");
                out.push(Out::Error(why.to_string()));
                out.push(Out::Finished);
            }
            _ => {}
        }
        out
    }
}

/// Plain-language explanation for recognized Codex startup stderr.
pub fn explain(stderr: &str) -> Option<&'static str> {
    let low = stderr.to_lowercase();
    ["not logged in", "codex login", "401", "unauthorized", "authentication"].iter().any(|k| low.contains(k))
        .then_some("ChatGPT's command-line tool is not signed in. Open a terminal, run `codex login`, sign in with your ChatGPT account, then send your message again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    #[test]
    fn runtime_model_ignores_previous_turns_and_configured_model() {
        let lines = [
            json!({"timestamp":"2026-12-10T21:00:01Z","type":"token_usage_record","payload":{"model":"gpt-old"}}),
            json!({"timestamp":"2026-12-10T21:00:03Z","type":"turn_context","payload":{"model":"gpt-selected"}}),
            json!({"timestamp":"2026-12-10T21:00:04Z","type":"token_usage_record","payload":{"model":"gpt-actual"}}),
        ].map(|event| event.to_string()).join("\n");
        let start = crate::limits::iso_secs("2026-12-10T21:00:02Z").unwrap();
        assert_eq!(reported_model(&lines, start, None).as_deref(), Some("gpt-actual"));
        assert_eq!(reported_model(&lines, start, Some("another-turn")), None);
        assert_eq!(reported_model(&lines, start + 3.0, None), None);
    }

    #[test]
    fn a_side_run_forks_the_thread_ephemerally_read_only_and_keeps_only_the_final_answer() {
        let args = |t: Option<&str>| aside_command(Path::new("/bin/codex"), Path::new("/tmp"), t, Some("gpt-x")).get_args().map(|a| a.to_string_lossy().to_string()).collect::<Vec<_>>();
        let forked = args(Some("th-1"));
        assert_eq!(&forked[..3], ["exec", "fork", "th-1"]);
        for want in ["--ephemeral", "--ignore-user-config", "sandbox_mode=\"read-only\"", "approval_policy=\"never\"", "shell_tool", "gpt-x"] {
            assert!(forked.iter().any(|a| a == want), "{want} in {forked:?}");
        }
        assert!(!forked.iter().any(|a| a.contains("workspace-write") || a.contains("danger")), "{forked:?}");
        assert_eq!(forked.last().unwrap(), "-");
        assert!(!args(None).iter().any(|a| a == "fork"));

        let printed = [
            json!({"type": "item.completed", "item": {"type": "error", "message": "Code Mode is unavailable"}}),
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "I'll check.", "phase": "commentary"}}),
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "It is adding a lock.", "phase": "final_answer"}}),
            json!({"type": "turn.completed", "usage": {"input_tokens": 10, "output_tokens": 3}}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        assert_eq!(aside_reply(&printed).unwrap().0, "It is adding a lock.");
        assert_eq!(aside_reply(&json!({"type": "turn.failed", "error": {"message": "no thread"}}).to_string()).err().as_deref(), Some("no thread"));
    }

    #[test]
    fn codex_overrides_on_the_command_line_not_in_the_project() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-ws-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let w = crate::app_mcp::Wire { url: "http://127.0.0.1:5/mcp".into(), raw: "k-codex-raw".into(), deferred: false };
        let servers = json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}});
        let cmd = command(Path::new("/bin/codex"), &ws, &servers, None, None, None, false, Some(&w), &[]);
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        for want in [
            "sandbox_mode=\"workspace-write\"",
            "mcp_servers.fridae.url=\"http://127.0.0.1:5/mcp\"",
            "mcp_servers.fridae.bearer_token_env_var=\"FRIDAE_MCP_KEY\"",
            "mcp_servers.fridae.tool_timeout_sec=3900",
            "mcp_servers.fridae.disabled_tools=[\"chat_wait\"]",
            "mcp_servers.fridae-direct.url=\"http://127.0.0.1:5/mcp\"",
            "mcp_servers.fridae-direct.bearer_token_env_var=\"FRIDAE_MCP_KEY\"",
            "mcp_servers.fridae-direct.tool_timeout_sec=3900",
            "mcp_servers.fridae-direct.enabled_tools=[\"chat_wait\"]",
            "mcp_servers.fridae-direct.omit_tools_from=[\"code_mode\",\"deferred\"]",
            "mcp_servers.fridae.default_tools_approval_mode=\"approve\"",
        ] {
            let at = args.iter().position(|a| a == want).unwrap_or_else(|| panic!("{want} in {args:?}"));
            assert_eq!(args[at - 1], "-c");
        }
        assert!(!args.iter().any(|a| a == "--sandbox" || a == "--dangerously-bypass-approvals-and-sandbox"), "{args:?}");
        assert!(args.iter().any(|a| a.starts_with("developer_instructions=") && a.contains("Ordinary coding tasks need no Fridae tools.")));
        assert!(!args.iter().any(|a| a.contains("k-codex-raw")), "the key is never an argument");
        let env: Vec<(String, Option<String>)> = cmd.get_envs().map(|(k, v)| (k.to_string_lossy().to_string(), v.map(|v| v.to_string_lossy().to_string()))).collect();
        assert!(env.contains(&("FRIDAE_MCP_KEY".to_string(), Some("k-codex-raw".to_string()))));
        assert!(!ws.join(".codex").join("config.toml").exists(), "nothing is written in the workspace");
        assert!(args.iter().any(|a| a == "mcp_servers.rbxkit.command=\"python3\""), "{args:?}");
        // without the toolbox: none of it
        let cmd = command(Path::new("/bin/codex"), &ws, &servers, None, None, None, false, None, &[]);
        assert!(!cmd.get_args().any(|a| a.to_string_lossy().contains("fridae")));
        assert!(!cmd.get_envs().any(|(k, _)| k == "FRIDAE_MCP_KEY"));
        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn resume_and_full_auto_and_images_order_options_before_session_id() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-resume-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let img = ws.join("shot.png");
        let cmd = command(Path::new("/bin/codex"), &ws, &json!({}), Some("sess-42"), Some("gpt-6.2-sol"), Some("high"), true, None, std::slice::from_ref(&img));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(&args[..2], ["exec", "resume"]);
        assert!(args.contains(&"--dangerously-bypass-approvals-and-sandbox".to_string()), "{args:?}");
        assert!(!args.contains(&"--sandbox".to_string()), "exec resume rejects --sandbox: {args:?}");
        assert!(!args.iter().any(|a| a.contains("sandbox_mode")), "full auto bypasses sandbox: {args:?}");
        let img_at = args.iter().position(|a| a == "-i").expect("-i flag");
        assert_eq!(args[img_at + 1], img.to_string_lossy());
        assert_eq!(&args[args.len() - 2..], ["sess-42", "-"], "session id and stdin dash come last: {args:?}");
        // Ask me resume uses -c sandbox_mode="workspace-write" instead of --sandbox
        let ask = command(Path::new("/bin/codex"), &ws, &json!({}), Some("sess-42"), None, None, false, None, &[]);
        let ask_args: Vec<String> = ask.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert!(ask_args.contains(&"sandbox_mode=\"workspace-write\"".to_string()), "{ask_args:?}");
        assert!(!ask_args.contains(&"--sandbox".to_string()), "{ask_args:?}");
        assert_eq!(&ask_args[ask_args.len() - 2..], ["sess-42", "-"]);
        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn parse_models_filters_and_sorts_by_priority() {
        let raw = r#"{"models":[
            {"slug":"gpt-hidden","display_name":"Hidden","visibility":"hide","priority":0,"supported_reasoning_levels":[{"effort":"persistent"}]},
            {"slug":"gpt-6.2-astra","display_name":"GPT-6.2-Astra","visibility":"list","priority":2,"supported_reasoning_levels":[{"effort":"low"},{"effort":"ultra"}]},
            {"slug":"gpt-6.3-astra","display_name":"GPT-6.3-Astra","visibility":"list","priority":1,"supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"},{"effort":"high"},{"effort":"xhigh"},{"effort":"max"},{"effort":"ultra"},{"effort":"persistent"},{"effort":"unknown_tier"}]}
        ]}"#;
        let (models, efforts) = parse_catalog(raw);
        assert_eq!(models, vec![("gpt-6.3-astra".into(), "GPT-6.3-Astra".into()), ("gpt-6.2-astra".into(), "GPT-6.2-Astra".into())]);
        assert_eq!(parse_models(raw), models);
        assert_eq!(efforts.get("gpt-6.3-astra").unwrap(), &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
        assert_eq!(efforts.get("gpt-6.2-astra").unwrap(), &["low", "ultra"]);
        assert!(!efforts.contains_key("gpt-hidden"));
    }

    #[test]
    fn refresh_due_handles_backoff_ttl_and_binary_upgrades() {
        assert!(refresh_due(true, None, 0, false));
        assert!(!refresh_due(true, Some(1), 1, false));
        assert!(refresh_due(true, Some(backoff_secs(1)), 1, false));
        // Loaded catalog stays fresh until TTL unless the codex binary changed
        assert!(!refresh_due(false, Some(60), 0, false));
        assert!(!refresh_due(false, Some(10), 0, true), "respects binary check cooldown");
        assert!(refresh_due(false, Some(BINARY_CHECK_SECS), 0, true), "reloads after codex update");
        assert!(refresh_due(false, Some(REFRESH_TTL_SECS), 0, false), "reloads after TTL even without binary change");
    }

    #[test]
    fn our_servers_go_on_the_command_line_quoted_and_the_old_block_comes_out() {
        let servers = json!({"rbxkit": {"command": "py", "args": ["m.py"], "env": {"RBXKIT_AGENT_ID": "c1", "A\"] x = 1 #": "v\"\n[x]"}}, "bad.name]": {"command": "x"}});
        let (o, _) = server_overrides(&servers, &[]);
        assert!(!o.iter().any(|l| l.contains("bad.name")), "a name that is no plain key is left out: {o:?}");
        let env = o.iter().find(|l| l.starts_with("mcp_servers.rbxkit.env=")).unwrap();
        assert!(env.contains(r#""RBXKIT_AGENT_ID" = "c1""#) && env.contains(r#""A\"] x = 1 #" = "v\"\n[x]""#) && env.ends_with('}'), "every key and value quoted: {env}");
        assert!(o.contains(&"mcp_servers.rbxkit.disabled_tools=[\"rbx_texture\",\"rbx_blender\"]".to_string()), "{o:?}");
        assert!(server_overrides(&servers, &["rbx_texture".into(), "rbx_blender".into()]).0.iter().all(|l| !l.contains("disabled_tools")));
        // the end marker is looked for after the start: one written above it by hand does not make a second block
        let old = format!("{END}\nmodel = \"x\"\n{BEGIN}\n[mcp_servers.rbxkit]\n{END}\n");
        assert_eq!(without_block(&old).unwrap(), format!("{END}\nmodel = \"x\"\n"));
        assert_eq!(without_block("model = 1\n"), None);
    }

    #[test]
    fn a_toolbox_call_is_named_by_its_server() {
        let mut t = Turn::default();
        let out = t.feed(&json!({"type": "item.started", "item": {"id": "i1", "type": "mcp_tool_call", "server": "fridae", "tool": "chat_launch"}}));
        assert!(out.iter().any(|o| matches!(o, Out::Tool(n) if n == "fridae.chat_launch")), "{}", out.len());
        let out = t.feed(&json!({"type": "item.started", "item": {"id": "i2", "type": "mcp_tool_call", "server": "rbxkit", "tool": "rbx_team"}}));
        assert!(out.iter().any(|o| matches!(o, Out::Tool(n) if n == "rbx_team")));
    }

    #[test]
    fn app_server_command_passes_stdio_and_overrides() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-as-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let w = crate::app_mcp::Wire { url: "http://127.0.0.1:9/mcp".into(), raw: "k-as-raw".into(), deferred: false };
        let servers = json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}});
        let cmd = app_server_command(Path::new("/bin/codex"), &ws, &servers, true, Some(&w));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(&args[..2], ["app-server", "--stdio"]);
        assert!(args.contains(&"sandbox_mode=\"danger-full-access\"".to_string()), "{args:?}");
        assert!(args.contains(&"mcp_servers.fridae.url=\"http://127.0.0.1:9/mcp\"".to_string()), "{args:?}");
        assert!(args.contains(&"mcp_servers.rbxkit.command=\"python3\"".to_string()), "{args:?}");
        assert!(!args.iter().any(|a| a.contains("k-as-raw")), "secret never in argv");
        let _ = fs::remove_dir_all(&ws);
    }
}
