//! Non-invasive integration of MIT `agy-fast` (https://github.com/INK-Q/agy-fast) for batched code search,
//! multi-language symbol outlines, targeted slices, atomic multi-file edits, and concurrent checks.
//!
//! Runs through `agy-fast/fridae-guard.mjs` so Fridae's secret-read bans (`paths::app_secrets`), protected-write bans
//! (`paths::app_protected` + workspace `.agents`/`.cursor`), and workspace containment are enforced on every MCP call,
//! and exposes read-only tools only (`batch_search`, `quick_outline`, `read_slices`) in Ask-me mode or on sandboxed
//! backends (Cursor, Codex).

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::paths::{self, PATHS, Start};

/// Key used inside every agent's `mcpServers` config and `--allowedTools` (`mcp__agy_fast`).
pub const SERVER_NAME: &str = "agy_fast";
/// Settings key in `config.json`.
pub const SETTING_KEY: &str = "agy_fast";

const READ_ONLY_TOOLS: &str = "batch_search,quick_outline,read_slices";
const FULL_TOOLS: &str = "batch_search,quick_outline,read_slices,apply_edits,run_checks";
const NODE_CACHE_TTL: Duration = Duration::from_secs(600);

static NODE_CACHE: Mutex<Option<(Instant, Option<(PathBuf, u32, String)>)>> = Mutex::new(None);

/// Where Fridae keeps the bundled `agy-fast` runtime files.
pub fn kit_dir() -> PathBuf {
    PATHS.kit.join("agy-fast")
}

/// Where Google Antigravity CLI discovers installed plugins (`~/.gemini/config/plugins/agy-fast`).
pub fn cli_plugin_dir() -> PathBuf {
    paths::home_dir().join(".gemini").join("config").join("plugins").join("agy-fast")
}

fn guard_script() -> PathBuf {
    kit_dir().join("fridae-guard.mjs")
}

fn runtime_present() -> bool {
    let dir = kit_dir();
    dir.join("fridae-guard.mjs").is_file() && dir.join("dist").join("mcp-server.mjs").is_file()
}

/// Finds `node` and returns `(exe, major_version, raw_version_tag)` when Node.js >= 20 is available (600s cache).
pub fn node_info() -> Option<(PathBuf, u32, String)> {
    {
        let cache = NODE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, val)) = cache.as_ref()
            && (val.is_some() && at.elapsed() < NODE_CACHE_TTL || at.elapsed() < Duration::from_secs(30))
        {
            return val.clone();
        }
    }
    let val = (|| {
        let exe = paths::which("node")?;
        let mut cmd = Command::new(&exe);
        cmd.arg("-v");
        let (out, _, ok) = crate::signin::run_limited(cmd, Duration::from_secs(5))?;
        if !ok {
            return None;
        }
        let raw = out.trim().to_string();
        let major: u32 = raw.trim_start_matches('v').split('.').next()?.parse().ok()?;
        Some((exe, major, raw))
    })();
    *NODE_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), val.clone()));
    val
}

/// Version string from bundled `agy-fast/plugin.json`.
pub fn version() -> Option<String> {
    let text = fs::read_to_string(kit_dir().join("plugin.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v["version"].as_str().map(str::to_string)
}

/// Whether Fridae should attach `agy_fast` to chats.
/// Defaults to off in `#[cfg(test)]` so existing prompt/MCP unit tests are unaffected unless explicitly enabled, and on
/// by default in production when the bundled runtime + Node >= 20 are present (unless toggled off in Settings › Tools).
pub fn enabled() -> bool {
    let cfg = paths::load_config_arc();
    if let Some(explicit) = cfg.get(SETTING_KEY).and_then(Value::as_bool) {
        return explicit;
    }
    !cfg!(test) && runtime_present()
}

/// Builds the stdio `mcpServers` entry for `agy_fast` for `workspace` in Ask-me (`!full`) or Full-auto (`full`) mode.
/// All per-chat tools & secret/write ban envs live in `env` (stripped from shared `.agents/mcp_config.json` by
/// `antigravity::write_servers` and forwarded per-process by `antigravity::env_of_chat`).
pub fn mcp_entry(workspace: Option<&Path>, full: bool) -> Option<Value> {
    if !runtime_present() {
        return None;
    }
    let (node, major, _) = node_info()?;
    if major < 20 {
        return None;
    }
    let mut env = serde_json::Map::new();
    let deny_read: Vec<String> = paths::app_secrets().into_iter().map(|p| p.display().to_string()).collect();
    let mut deny_write: Vec<String> = paths::app_protected().into_iter().map(|(p, _)| p.display().to_string()).collect();
    if let Some(ws) = workspace {
        deny_write.push(ws.join(".agents").join("mcp_config.json").display().to_string());
        deny_write.push(ws.join(".agents").join("hooks.json").display().to_string());
        deny_write.push(ws.join(".cursor").display().to_string());
        env.insert("FRIDAE_WORKSPACE".into(), json!(ws.display().to_string()));
    }
    let tools = if full { FULL_TOOLS } else { READ_ONLY_TOOLS };
    env.insert("FRIDAE_AGY_FAST_TOOLS".into(), json!(tools));
    env.insert("FRIDAE_DENY_READ".into(), json!(serde_json::to_string(&deny_read).unwrap_or_else(|_| "[]".into())));
    env.insert("FRIDAE_DENY_WRITE".into(), json!(serde_json::to_string(&deny_write).unwrap_or_else(|_| "[]".into())));
    env.insert("AGY_FAST_AUTO_UPDATE".into(), json!("off"));
    env.insert("AGY_FAST_ALLOW_OUTSIDE_CWD".into(), json!("0"));
    Some(json!({
        "type": "stdio",
        "command": node.display().to_string(),
        "args": [guard_script().display().to_string()],
        "env": Value::Object(env),
    }))
}

/// Concise routing hint added to standing instructions only while `agy_fast` is attached to a chat.
pub fn prompt_hint(full: bool) -> &'static str {
    if full {
        "\n\nAccelerator (`agy_fast` MCP server): Prefer `batch_search` when running 2+ code/path/git queries, `quick_outline` or `read_slices` to map unfamiliar large files before reading ranges, `apply_edits` for coordinated multi-hunk or multi-file edits (plus optional `verify`), and `run_checks` to run independent checks concurrently."
    } else {
        "\n\nAccelerator (`agy_fast` MCP server, read-only): Prefer `batch_search` when running 2+ code/path/git queries and `quick_outline` or `read_slices` to map large unfamiliar files quickly."
    }
}

fn cli_installed() -> bool {
    let dir = cli_plugin_dir();
    dir.join("plugin.json").is_file() && dir.join("dist").join("mcp-server.mjs").is_file()
}

/// `GET /api/agy-fast`: availability, setting toggle, Node/rg checks, and Antigravity CLI plugin status.
pub fn status() -> Value {
    let node = node_info();
    let (node_ok, node_version) = match &node {
        Some((_, maj, raw)) => (*maj >= 20, Some(raw.clone())),
        None => (false, None),
    };
    json!({
        "ok": true,
        "available": runtime_present(),
        "enabled": enabled(),
        "version": version(),
        "node_ok": node_ok,
        "node_version": node_version,
        "has_rg": paths::which("rg").is_some(),
        "cli_available": paths::find_antigravity().is_some(),
        "cli_installed": cli_installed(),
        "cli_path": cli_plugin_dir().display().to_string(),
    })
}

pub fn set_enabled(on: bool) -> Value {
    paths::update_config(|cfg| cfg.insert(SETTING_KEY.into(), json!(on)));
    crate::agents::BUS.put("settings_changed", json!({}));
    status()
}

/// Runs a live MCP `initialize` + `tools/list` handshake against `fridae-guard.mjs`.
pub fn check_live() -> Value {
    let Some(entry) = mcp_entry(Some(&PATHS.work), false) else {
        return json!({"ok": false, "error": "Requires Node.js >= 20 and bundled agy-fast runtime."});
    };
    let Some(cmd_str) = entry["command"].as_str() else {
        return json!({"ok": false, "error": "Missing node path."});
    };
    let mut cmd = Command::new(cmd_str);
    if let Some(args) = entry["args"].as_array() {
        for a in args.iter().filter_map(Value::as_str) {
            cmd.arg(a);
        }
    }
    if let Some(env) = entry["env"].as_object() {
        for (k, v) in env {
            if let Some(s) = v.as_str() {
                cmd.env(k, s);
            }
        }
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let began = Instant::now();
    let Ok(mut child) = cmd.start() else {
        return json!({"ok": false, "error": "Could not start agy-fast stdio process."});
    };
    let pid = child.id();
    let Some(mut stdin) = child.stdin.take() else {
        paths::end_trees(&[pid]);
        let _ = child.wait();
        return json!({"ok": false, "error": "Failed to open stdio pipe."});
    };
    let Some(stdout) = child.stdout.take() else {
        paths::end_trees(&[pid]);
        let _ = child.wait();
        return json!({"ok": false, "error": "Failed to capture stdout."});
    };

    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"fridae-check","version":"1.0"}}});
    let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}});
    let payload = format!("{init}\n{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}}\n{list}\n");
    if stdin.write_all(payload.as_bytes()).is_err() || stdin.flush().is_err() {
        paths::end_trees(&[pid]);
        let _ = child.wait();
        return json!({"ok": false, "error": "Failed to send MCP handshake."});
    }

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut tools: Vec<String> = Vec::new();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            if msg["id"] == 2 {
                if let Some(arr) = msg["result"]["tools"].as_array() {
                    tools = arr.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect();
                }
                break;
            }
        }
        let _ = tx.send(tools);
    });

    let tools = rx.recv_timeout(Duration::from_secs(8)).ok();
    drop(stdin);
    paths::end_trees(&[pid]);
    let _ = child.wait();
    let ms = began.elapsed().as_millis() as u64;
    match tools {
        Some(list) if !list.is_empty() => json!({"ok": true, "latency_ms": ms, "tools": list}),
        Some(_) => json!({"ok": false, "latency_ms": ms, "error": "MCP server returned no tools."}),
        None => json!({"ok": false, "latency_ms": ms, "error": "Timed out waiting for MCP handshake."}),
    }
}

fn check_no_symlinks(path: &Path, root: &Path) -> Result<(), String> {
    let mut cur = path.to_path_buf();
    loop {
        if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                return Err(format!("Refusing to traverse or modify symlink `{}`.", cur.display()));
            }
        }
        if cur == root {
            break;
        }
        let Some(parent) = cur.parent() else { break };
        cur = parent.to_path_buf();
    }
    Ok(())
}

fn copy_plugin_tree(src: &Path, dst: &Path) -> Result<(), String> {
    check_no_symlinks(dst, &paths::home_dir())?;
    if fs::symlink_metadata(dst).is_ok() {
        fs::remove_dir_all(dst).map_err(|e| format!("Could not replace existing plugin folder: {e}"))?;
    }
    fs::create_dir_all(dst).map_err(|e| format!("Could not create plugin folder: {e}"))?;
    for rel in [
        "plugin.json",
        "mcp_config.json",
        "hooks.json",
        "LICENSE",
        "assets/logo.svg",
        "rules/AGENTS.md",
        "dist/mcp-server.mjs",
        "dist/session-start.mjs",
    ] {
        let s = src.join(rel);
        let d = dst.join(rel);
        if let Some(parent) = d.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not create folder: {e}"))?;
        }
        fs::copy(&s, &d).map_err(|e| format!("Could not copy {rel}: {e}"))?;
    }
    Ok(())
}

/// Copies the bundled `agy-fast` plugin into `~/.gemini/config/plugins/agy-fast` and enables it via `agy` if present.
pub fn install_cli_plugin() -> Value {
    if !runtime_present() {
        return json!({"ok": false, "error": "Bundled agy-fast files are missing.", "status": status()});
    }
    let dst = cli_plugin_dir();
    if let Err(e) = copy_plugin_tree(&kit_dir(), &dst) {
        return json!({"ok": false, "error": e, "status": status()});
    }
    let mut note = format!("Installed into {}.", dst.display());
    if let Some(agy) = paths::find_antigravity() {
        let mut cmd = Command::new(agy);
        cmd.args(["plugin", "enable", "agy-fast"]);
        if let Some((_, _, true)) = crate::signin::run_limited(cmd, Duration::from_secs(10)) {
            note.push_str(" Enabled in Antigravity CLI.");
        }
    }
    let mut out = status();
    out["note"] = json!(note);
    out
}

pub fn remove_cli_plugin() -> Value {
    if let Some(agy) = paths::find_antigravity() {
        let mut cmd = Command::new(agy);
        cmd.args(["plugin", "disable", "agy-fast"]);
        let _ = crate::signin::run_limited(cmd, Duration::from_secs(10));
    }
    let dst = cli_plugin_dir();
    if let Err(e) = check_no_symlinks(&dst, &paths::home_dir()) {
        return json!({"ok": false, "error": e, "status": status()});
    }
    if fs::symlink_metadata(&dst).is_ok() {
        if let Err(e) = fs::remove_dir_all(&dst) {
            return json!({"ok": false, "error": format!("Could not remove plugin folder: {e}"), "status": status()});
        }
    }
    let mut out = status();
    out["note"] = json!("Removed from Antigravity CLI plugins.");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_entry_gates_tools_by_mode_and_passes_security_env() {
        let Some(ro) = mcp_entry(Some(Path::new("/tmp/proj")), false) else {
            // Node >= 20 not installed on this runner
            return;
        };
        assert_eq!(ro["args"].as_array().map(|a| a.len()), Some(1));
        assert_eq!(ro["env"]["FRIDAE_AGY_FAST_TOOLS"], READ_ONLY_TOOLS);
        assert_eq!(ro["env"]["AGY_FAST_AUTO_UPDATE"], "off");
        assert_eq!(ro["env"]["AGY_FAST_ALLOW_OUTSIDE_CWD"], "0");
        assert_eq!(ro["env"]["FRIDAE_WORKSPACE"], "/tmp/proj");
        assert!(ro["env"]["FRIDAE_DENY_READ"].as_str().unwrap_or("").starts_with('['));
        let dw = ro["env"]["FRIDAE_DENY_WRITE"].as_str().unwrap_or("");
        assert!(dw.contains("mcp_config.json") && dw.contains(".cursor"));

        let full = mcp_entry(Some(Path::new("/tmp/proj")), true).unwrap();
        assert_eq!(full["env"]["FRIDAE_AGY_FAST_TOOLS"], FULL_TOOLS);
    }

    #[test]
    fn live_handshake_lists_expected_tools_when_node_present() {
        if node_info().is_none_or(|(_, maj, _)| maj < 20) || !runtime_present() {
            return;
        }
        let res = check_live();
        assert_eq!(res["ok"], true, "{res}");
        let tools: Vec<&str> = res["tools"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(tools.contains(&"batch_search"));
        assert!(tools.contains(&"quick_outline"));
        assert!(tools.contains(&"read_slices"));
        assert!(!tools.contains(&"apply_edits"), "read-only handshake exposes no edit tool");
    }
}
