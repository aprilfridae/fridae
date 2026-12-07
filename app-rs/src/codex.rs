//! ChatGPT via OpenAI's headless `codex exec` CLI (`--json --sandbox workspace-write`).
//!
//! Tool servers and Fridae's toolbox are passed per-turn via `-c` overrides rather than workspace files.

use std::{collections::HashSet, fs, path::Path, process::Command};

use serde_json::{Map, Value, json};

use crate::{antigravity::{Out, pictures_in}, live::{is_http_server, is_link, is_picture_tool, push_tool_out, run_captured}, paths};

const BEGIN: &str = "# fridae-studios:begin (written by Fridae Studios; edit outside these two lines)";
const END: &str = "# fridae-studios:end";
const BUILTIN_SERVERS: [&str; 5] = ["rbxkit", "Roblox_Studio", "agy_fast", "fridae", "fridae-direct"];

static MODELS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();

/// Fetches Codex's model catalog (`codex debug models`) once in the background.
pub fn load_models() {
    std::thread::spawn(|| {
        let Some(exe) = paths::find_codex() else { return };
        let mut cmd = Command::new(exe);
        cmd.args(["debug", "models"]);
        paths::child_env(&mut cmd, "chatgpt");
        let Some((out, _)) = run_captured(&mut cmd, std::time::Duration::from_secs(60), false) else { return };
        let Ok(d) = serde_json::from_str::<Value>(&out) else { return };
        let mut list: Vec<(i64, String, String)> = d["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list")
            .filter_map(|m| Some((m["priority"].as_i64().unwrap_or(99), m["slug"].as_str()?.to_string(), m["display_name"].as_str()?.to_string())))
            .collect();
        list.sort_by_key(|m| m.0);
        let _ = MODELS.set(list.into_iter().map(|(_, id, name)| (id, name)).collect());
    });
}

/// Models Codex offers as `(id, name)`, best first (empty until loaded).
pub fn models() -> &'static [(String, String)] {
    MODELS.get().map(Vec::as_slice).unwrap_or(&[])
}

/// Default ChatGPT model: newest Astra, else first listed.
pub fn default_model() -> Option<String> {
    let list = models();
    list.iter().find(|(id, _)| id.contains("astra")).or(list.first()).map(|(id, _)| id.clone())
}

/// Builds the `codex exec` command for one turn in `workspace` with per-turn `-c` MCP overrides.
#[allow(clippy::too_many_arguments)]
pub fn command(exe: &Path, workspace: &Path, servers: &Value, thread: Option<&str>, model: Option<&str>, effort: Option<&str>, full: bool, toolbox: Option<&crate::app_mcp::Wire>) -> Command {
    let _ = full;
    unwrite_servers(workspace);
    let mut cmd = Command::new(exe);
    cmd.arg("exec");
    if let Some(id) = thread {
        cmd.args(["resume", id]);
    }
    cmd.args(["--json", "--skip-git-repo-check", "--trust", "--sandbox", "workspace-write"]);
    if let Some(model) = model {
        cmd.args(["--model", model]);
    }
    if let Some(e) = effort {
        cmd.args(["-c", &format!("model_reasoning_effort={}", quoted(e))]);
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
    cmd.arg("-").current_dir(workspace);
    cmd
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
    announced: bool,
}

impl Turn {
    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        if !std::mem::replace(&mut self.announced, true) {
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
