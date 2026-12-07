//! ChatGPT as the chat's AI, through OpenAI's command-line tool `codex` run without its own interface.
//!
//!   codex exec [resume <thread>] --json --skip-git-repo-check --trust --sandbox workspace-write -
//!
//! The message goes in on stdin; one JSON event per line comes out: `thread.started`, then `item.started` /
//! `item.completed` for each command, tool call and reply, then `turn.completed` (or `turn.failed`).
//!
//! How this differs from Claude Code, and why:
//! - There is no flag for standing instructions, so they are placed at the top of a conversation's first message.
//! - Tool servers are read from `<workspace>/.codex/config.toml` (only for a trusted folder, hence `--trust`),
//!   so each chat gets a workspace folder. Our servers are marked as approved there, because nobody is present to
//!   answer an approval question.
//! - Its own commands run in its sandbox: they can write inside the workspace and nowhere else.

use crate::paths::Start;
use std::{collections::HashSet, fs, path::Path, process::Command};

use serde_json::{Map, Value};

use crate::{
    antigravity::{Out, pictures_in},
    paths,
};

const BEGIN: &str = "# fridae-studios:begin (written by Fridae Studios; edit outside these two lines)";
const END: &str = "# fridae-studios:end";

static MODELS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();

/// Ask Codex which models it offers (`codex debug models` prints its catalog as JSON). Done once, in the background.
pub fn load_models() {
    std::thread::spawn(|| {
        let Some(exe) = paths::find_codex() else { return };
        let mut cmd = Command::new(exe);
        cmd.args(["debug", "models"]);
        paths::quiet(&mut cmd);
        paths::child_env(&mut cmd, "chatgpt");
        paths::own_group(&mut cmd);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        // within a time limit, so a catalog that never comes leaves no process or thread behind
        let Some((out, _)) = cmd.start().ok().and_then(|c| crate::opencode::output_within(c, std::time::Duration::from_secs(60))) else { return };
        let Ok(d) = serde_json::from_str::<Value>(&out) else { return };
        let mut list: Vec<(i64, String, String)> = d["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["visibility"] == "list")
            .filter_map(|m| Some((m["priority"].as_i64().unwrap_or(99), m["slug"].as_str()?.to_string(), m["display_name"].as_str()?.to_string())))
            .collect();
        list.sort_by_key(|m| m.0);
        let _ = MODELS.set(list.into_iter().map(|(_, id, name)| (id, name)).collect());
    });
}

/// The models Codex offers, as (id, name), best first. Empty until the list has arrived.
pub fn models() -> &'static [(String, String)] {
    MODELS.get().map(Vec::as_slice).unwrap_or(&[])
}

/// The model a ChatGPT chat uses unless the user picks another: the newest Astra (Codex lists newest first).
pub fn default_model() -> Option<String> {
    let list = models();
    list.iter().find(|(id, _)| id.contains("astra")).or(list.first()).map(|(id, _)| id.clone())
}

/// The command for one turn in `workspace`, with our tool servers given on the command line (`server_overrides`).
/// Fridae's toolbox (`app_mcp`) is given there too (`toolbox_overrides`), never in the workspace's file.
///
/// Always in Codex's sandbox: Full auto and Studio never reach Codex (`caps`: its bypass flag lifts every rule, and
/// none of its options keeps the app's sign-ins and files out of reach), so `full` only says what was asked.
#[allow(clippy::too_many_arguments)]
pub fn command(exe: &Path, workspace: &Path, servers: &Value, thread: Option<&str>, model: Option<&str>, effort: Option<&str>, full: bool, toolbox: Option<&crate::app_mcp::Wire>) -> Command {
    let _ = full;
    unwrite_servers(workspace);
    let mut cmd = Command::new(exe);
    cmd.arg("exec");
    if let Some(id) = thread {
        cmd.args(["resume", id]);
    }
    cmd.args(["--json", "--skip-git-repo-check", "--trust"]);
    // it may only write in the workspace
    cmd.args(["--sandbox", "workspace-write"]);
    if let Some(model) = model {
        cmd.args(["--model", model]);
    }
    if let Some(e) = effort {
        cmd.arg("-c").arg(format!("model_reasoning_effort={}", quoted(e)));
    }
    let (overrides, extra_env) = server_overrides(servers, &paths::allowed_commands());
    for o in overrides {
        cmd.arg("-c").arg(o);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    if let Some(w) = toolbox {
        for o in toolbox_overrides(&w.url) {
            cmd.arg("-c").arg(o);
        }
        // the key: in the environment only, read by Codex through `bearer_token_env_var`
        cmd.env("FRIDAE_MCP_KEY", &w.raw);
    }
    cmd.arg("-"); // the message is read from stdin
    cmd.current_dir(workspace);
    cmd
}

// (Codex has no run without tools: it always has its shell, and its read-only sandbox keeps that from changing files
// but not from reading any the user can. So it answers no side question and writes no hand-over summary:
// `agents::Writer::runs_without_tools`.)

/// Fridae's toolbox as Codex's config overrides (T3's per-thread overrides): `fridae` with every tool but the blocking
/// `chat_wait`, and `fridae-direct` with only that one (Code Mode would turn a blocking wait into a polled nested
/// call). Each is approved as the app's other servers are (`write_servers`: nobody is there to answer an approval
/// question), may take 65 minutes a call (an Allow/Don't card waits up to 10), and reads its key from
/// `FRIDAE_MCP_KEY`. The instructions go in as developer instructions.
fn toolbox_overrides(url: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (name, tools) in [("fridae", "disabled_tools"), ("fridae-direct", "enabled_tools")] {
        out.push(format!("mcp_servers.{name}.url={}", quoted(url)));
        out.push(format!("mcp_servers.{name}.bearer_token_env_var=\"FRIDAE_MCP_KEY\""));
        out.push(format!("mcp_servers.{name}.tool_timeout_sec=3900"));
        out.push(format!("mcp_servers.{name}.{tools}=[\"chat_wait\"]"));
        out.push(format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""));
    }
    // (probe P2, codex-cli 0.169.1: accepted under --strict-config, which refuses unknown fields)
    out.push("mcp_servers.fridae-direct.omit_tools_from=[\"code_mode\",\"deferred\"]".to_string());
    out.push(format!("developer_instructions={}", quoted(crate::app_mcp::instructions::system_text().trim())));
    out
}

/// A string as TOML writes it. JSON's quoting is valid TOML for a basic string.
fn quoted(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// A name as one part of a config override's key (`mcp_servers.<name>.command`): Codex splits the key at its dots,
/// so only plain names are used; a server or setting named otherwise is left out rather than written wrongly.
fn plain_key(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Our servers as Codex's config overrides, one `-c` each: per chat on the command line, never in the workspace's
/// file, which every chat on the same game shares (a later chat's would otherwise be every chat's, its chat id among
/// them). Approved without asking (nobody is there to answer), except the app's tools that run code the AI writes
/// (`opencode::RUNS_CODE`), which are left out unless the user allowed them by name, as a program is.
fn server_overrides(servers: &Value, allowed: &[String]) -> (Vec<String>, Vec<(String, String)>) {
    let mut out = Vec::new();
    let mut extra_env: Vec<(String, String)> = Vec::new();
    let mut hdr_idx: usize = 0;
    for (name, server) in servers.as_object().unwrap_or(&Map::new()).iter().filter(|(n, _)| plain_key(n)) {
        let is_builtin = matches!(name.as_str(), "rbxkit" | "Roblox_Studio" | "agy_fast" | "fridae" | "fridae-direct");
        let is_http = server["type"].as_str() == Some("http") || (server["url"].is_string() && server["command"].is_null());
        if is_http {
            let Some(url) = server["url"].as_str().filter(|u| !u.is_empty()) else { continue };
            out.push(format!("mcp_servers.{name}.url={}", quoted(url)));
            out.push(format!("mcp_servers.{name}.tool_timeout_sec=900"));
            out.push(format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""));
            if let Some(hdrs) = server["headers"].as_object().filter(|m| !m.is_empty()) {
                let mut env_hdr_pairs = Vec::new();
                for (hk, hv) in hdrs {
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
            }
            continue;
        }
        let args: Vec<String> = server["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(quoted).collect();
        out.push(format!("mcp_servers.{name}.command={}", quoted(server["command"].as_str().unwrap_or(""))));
        out.push(format!("mcp_servers.{name}.args=[{}]", args.join(",")));
        out.push(format!("mcp_servers.{name}.startup_timeout_sec=30"));
        out.push(format!("mcp_servers.{name}.tool_timeout_sec=900")); // a texture request may wait minutes for the user
        out.push(format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""));
        if is_builtin {
            // built-in servers have non-secret metadata env; keep inline table
            let env: Vec<String> = server["env"].as_object().into_iter().flatten().map(|(k, v)| format!("{} = {}", quoted(k), quoted(v.as_str().unwrap_or("")))).collect();
            out.push(format!("mcp_servers.{name}.env={{{}}}", env.join(", ")));
        } else {
            // custom MCP server env may hold API tokens: pass via process env + env_vars, never in CLI argv!
            let mut keys = Vec::new();
            for (k, v) in server["env"].as_object().into_iter().flatten() {
                if let Some(val) = v.as_str() {
                    keys.push(quoted(k));
                    extra_env.push((k.clone(), val.to_string()));
                }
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
    (out, extra_env)
}

/// Takes the block of our servers an earlier version wrote into the workspace's Codex settings back out (between its
/// two marker lines, the end looked for after the start), leaving the rest alone.
fn unwrite_servers(workspace: &Path) {
    let dir = workspace.join(".codex");
    let path = dir.join("config.toml");
    // never through a symbolic link, nor over one: the app makes none, so it is not the app's to write
    let link = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
    if link(&path) || link(&dir) {
        return;
    }
    let Ok(old) = fs::read_to_string(&path) else { return };
    if let Some(new) = without_block(&old) {
        let _ = fs::write(path, new);
    }
}

/// The settings without our block, or None when there is none.
fn without_block(old: &str) -> Option<String> {
    let a = old.find(BEGIN)?;
    let b = a + old[a..].find(END)?;
    let rest = format!("{}{}", &old[..a], &old[b + END.len()..]);
    Some(if rest.trim().is_empty() { String::new() } else { rest.trim().to_string() + "\n" })
}

/// Reads one turn's events.
#[derive(Default)]
pub struct Turn {
    shown: HashSet<String>,
    announced: bool,
}

impl Turn {
    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        if !self.announced {
            self.announced = true;
            out.push(Out::Model("ChatGPT".to_string()));
        }
        let item = &e["item"];
        match e["type"].as_str().unwrap_or("") {
            "thread.started" => {
                if let Some(id) = e["thread_id"].as_str().filter(|s| !s.is_empty()) {
                    out.push(Out::Conversation(id.to_string()));
                }
            }
            kind @ ("item.started" | "item.completed") => {
                let id = item["id"].as_str().unwrap_or("").to_string();
                let mut tool_args: Option<Value> = None;
                let tool = match item["type"].as_str().unwrap_or("") {
                    "reasoning" => {
                        if kind == "item.completed" {
                            let th = item["text"]
                                .as_str()
                                .map(str::to_string)
                                .or_else(|| {
                                    let joined: String = item["summary"]
                                        .as_array()?
                                        .iter()
                                        .filter_map(|s| s.as_str().or_else(|| s["text"].as_str()))
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    (!joined.trim().is_empty()).then_some(joined)
                                })
                                .unwrap_or_default();
                            if !th.trim().is_empty() {
                                out.push(Out::Thinking(th.trim_end().to_string()));
                            }
                        }
                        None
                    }
                    "agent_message" => {
                        if kind == "item.completed" {
                            if let Some(text) = item["text"].as_str().filter(|t| !t.trim().is_empty()) {
                                out.push(Out::Text(text.to_string()));
                            }
                        }
                        None
                    }
                    "command_execution" => {
                        if let Some(c) = item["command"].as_str().filter(|s| !s.trim().is_empty()) {
                            tool_args = Some(serde_json::json!({"command": c}));
                        }
                        Some("run_command".to_string())
                    }
                    "file_change" => {
                        if let Some(p) = item["changes"].as_array().and_then(|a| a.first()).and_then(|c| c["path"].as_str()).filter(|s| !s.trim().is_empty()) {
                            tool_args = Some(serde_json::json!({"path": p}));
                        }
                        Some("Edit".to_string())
                    }
                    "web_search" => {
                        if let Some(q) = item["query"].as_str().filter(|s| !s.trim().is_empty()) {
                            tool_args = Some(serde_json::json!({"query": q}));
                        }
                        Some("WebSearch".to_string())
                    }
                    "mcp_tool_call" => {
                        // its tool results arrive as text too: show the pictures our tools report making
                        let tool = item["tool"].as_str().or(item["name"].as_str()).unwrap_or("a tool");
                        // Fridae's toolbox draws its own rows: named with its server so the chat knows it (`agents::is_toolbox_call`)
                        if let Some(server) = item["server"].as_str().filter(|s| *s == "fridae" || *s == "fridae-direct") {
                            if self.shown.insert(item["id"].as_str().unwrap_or("").to_string()) {
                                out.push(Out::Tool(format!("{server}.{tool}")));
                            }
                            return out;
                        }
                        if item["arguments"].as_object().is_some_and(|o| !o.is_empty()) {
                            tool_args = Some(item["arguments"].clone());
                        }
                        if kind == "item.completed" && (tool.starts_with("rbx_") || tool.starts_with("screen_capture")) {
                            let pictures = pictures_in(&item["result"].to_string());
                            if !pictures.is_empty() {
                                out.push(Out::Pictures(pictures));
                            }
                        }
                        Some(tool.to_string())
                    }
                    _ => None,
                };
                // a step is announced once, whether we first hear of it starting or finishing
                if let Some(name) = tool.filter(|_| self.shown.insert(id)) {
                    match tool_args {
                        Some(args) => out.push(Out::ToolArgs(name, args)),
                        None => out.push(Out::Tool(name)),
                    }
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

/// A plain-language message for what Codex wrote when it failed to start a turn, if we recognise it.
pub fn explain(stderr: &str) -> Option<&'static str> {
    let low = stderr.to_lowercase();
    if low.contains("not logged in") || low.contains("codex login") || low.contains("401") || low.contains("unauthorized") || low.contains("authentication") {
        Some("ChatGPT's command-line tool is not signed in. Open a terminal, run `codex login`, sign in with your ChatGPT account, then send your message again.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    #[test]
    fn codex_overrides_on_the_command_line_not_in_the_project() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-ws-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let w = crate::app_mcp::Wire { url: "http://127.0.0.1:5/mcp".into(), raw: "k-codex-raw".into(), deferred: false };
        let servers = json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}});
        let cmd = command(Path::new("/bin/codex"), &ws, &servers, None, None, None, false, Some(&w));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        for want in [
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
        assert!(args.iter().any(|a| a.starts_with("developer_instructions=") && a.contains("Ordinary coding tasks need no Fridae tools.")));
        assert!(!args.iter().any(|a| a.contains("k-codex-raw")), "the key is never an argument");
        let env: Vec<(String, Option<String>)> = cmd.get_envs().map(|(k, v)| (k.to_string_lossy().to_string(), v.map(|v| v.to_string_lossy().to_string()))).collect();
        assert!(env.contains(&("FRIDAE_MCP_KEY".to_string(), Some("k-codex-raw".to_string()))));
        assert!(!ws.join(".codex").join("config.toml").exists(), "nothing is written in the workspace");
        assert!(args.iter().any(|a| a == "mcp_servers.rbxkit.command=\"python3\""), "{args:?}");
        // without the toolbox: none of it
        let cmd = command(Path::new("/bin/codex"), &ws, &servers, None, None, None, false, None);
        assert!(!cmd.get_args().any(|a| a.to_string_lossy().contains("fridae")));
        assert!(!cmd.get_envs().any(|(k, _)| k == "FRIDAE_MCP_KEY"));
        let _ = fs::remove_dir_all(&ws);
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
}
