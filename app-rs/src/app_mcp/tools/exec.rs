//! Programmatic tool calling (`execute_code`): runs a short-lived Python 3 script against an
//! ephemeral, single-use authenticated loopback RPC bridge that routes `call(name, args)` and
//! `fridae.<tool>(...)` straight through Fridae's own permission-checked MCP dispatcher.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

use super::{max_len, opt_int, text, words, writes_threads};
use crate::app_mcp::{
    Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, call_tool, exposure, fail, keys, listable, obj_schema, prop_int, prop_str_max, registry, tool_def,
};
use crate::paths::{self, Start};

const MAX_CODE_CHARS: usize = 65_536;
const DEFAULT_TIMEOUT_SECS: i64 = 30;
const MIN_TIMEOUT_SECS: i64 = 1;
const MAX_TIMEOUT_SECS: i64 = 120;
const MAX_RPC_CALLS: usize = 40;
const MAX_RPC_LINE_BYTES: usize = 1024 * 1024;
const MAX_STDOUT_BYTES: usize = 32 * 1024;
const MAX_STDERR_BYTES: usize = 16 * 1024;

const BLOCKED_INNER_TOOLS: [&str; 4] = ["execute_code", "tool_call", "tool_search", "ask_user"];

/// Minimal pure-stdlib Python bootstrap that reads the user script from stdin and exposes
/// `call()`, `try_call()`, `tools()`, `fridae.<tool>(...)`, and `ToolError`.
pub const PY_BOOTSTRAP: &str = r#"
import json, os, socket, sys

_PORT = int(os.environ["FRIDAE_EXEC_PORT"])
_TOKEN = os.environ["FRIDAE_EXEC_TOKEN"]

class ToolError(RuntimeError):
    def __init__(self, code, message):
        self.code = code
        self.message = message
        super().__init__(f"{code}: {message}")

def _rpc(payload):
    payload["token"] = _TOKEN
    raw = (json.dumps(payload, separators=(",", ":")) + "\n").encode("utf-8")
    with socket.create_connection(("127.0.0.1", _PORT), timeout=120) as sock:
        sock.sendall(raw)
        sock.shutdown(socket.SHUT_WR)
        chunks = []
        while True:
            buf = sock.recv(65536)
            if not buf:
                break
            chunks.append(buf)
    line = b"".join(chunks).decode("utf-8", errors="replace").strip()
    if not line:
        raise ToolError("orchestration_error", "Empty RPC response from Fridae.")
    return json.loads(line)

def tools():
    resp = _rpc({"op": "list"})
    if not resp.get("ok"):
        raise ToolError(resp.get("code", "orchestration_error"), resp.get("error", "Failed to list tools."))
    return resp.get("tools", [])

def call(name, arguments=None, **kwargs):
    if arguments is None:
        args = dict(kwargs)
    elif isinstance(arguments, dict):
        args = dict(arguments)
        args.update(kwargs)
    else:
        raise TypeError("arguments must be a dict or None")
    resp = _rpc({"op": "call", "name": str(name), "arguments": args})
    if not resp.get("ok"):
        raise ToolError(resp.get("code", "orchestration_error"), resp.get("error", "Tool call failed."))
    return resp.get("result")

def try_call(name, arguments=None, **kwargs):
    try:
        return call(name, arguments, **kwargs), None
    except ToolError as exc:
        return None, {"code": exc.code, "message": exc.message}

class _FridaeProxy:
    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)
        def _invoke(arguments=None, **kwargs):
            return call(name, arguments, **kwargs)
        _invoke.__name__ = name
        return _invoke

fridae = _FridaeProxy()
_code = sys.stdin.read()
_ns = {
    "__name__": "__main__",
    "call": call,
    "try_call": try_call,
    "tools": tools,
    "fridae": fridae,
    "ToolError": ToolError,
}
exec(compile(_code, "<execute_code>", "exec"), _ns, _ns)
"#;

pub fn defs() -> Vec<ToolDef> {
    vec![tool_def(
        "execute_code",
        "Run Python tool batch",
        "Run a Python 3 script that chains multiple Fridae tools in one turn via `call(name, args)` or `fridae.<tool>(...)` (also `try_call`, `tools()`, `ToolError`). Use when batching 3+ Fridae calls or filtering large results so only your printed summary enters context. Requires Full auto and inherits this chat's exact permissions.",
        schema_exec,
        Hints::WRITE,
        writes_threads,
        labels_exec,
        run_exec,
    )]
}

fn schema_exec() -> Value {
    obj_schema(
        &[
            (
                "code",
                prop_str_max(
                    MAX_CODE_CHARS,
                    "Python 3 script to execute. Globals available: `call(name, arguments=None, **kwargs)`, `try_call(...)`, `tools()`, `fridae.<tool_name>(...)`, and `ToolError`. Print only the concise summary or JSON you want back.",
                ),
            ),
            ("timeoutSec", prop_int(MIN_TIMEOUT_SECS, Some(MAX_TIMEOUT_SECS), "Timeout in seconds (1..120, default 30).")),
        ],
        &["code"],
    )
}

fn labels_exec(_: &Map<String, Value>) -> (Labels, Summary) {
    words("Run", "Running", "Ran", "a Python tool batch", "Ran", "tool batch", "tool batches")
}

struct RpcContext {
    scope: keys::Scope,
    exposure: exposure::Mode,
    token: String,
    cancelled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    call_log: Arc<Mutex<Vec<Value>>>,
}

fn read_bounded_pipe(mut reader: impl Read, max_bytes: usize) -> (String, bool) {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if kept.len() < max_bytes {
                    let take = (max_bytes - kept.len()).min(n);
                    kept.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
        }
    }
    let mut text = String::from_utf8_lossy(&kept).into_owned();
    if truncated {
        text.push_str("\n[truncated]");
    }
    (text, truncated)
}

fn read_rpc_line(stream: &TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream.take(MAX_RPC_LINE_BYTES as u64 + 1));
    let mut line = String::new();
    let n = reader.read_line(&mut line).ok()?;
    if n == 0 || line.len() > MAX_RPC_LINE_BYTES {
        return None;
    }
    Some(line)
}

fn handle_rpc_request(ctx: &RpcContext, calls_used: &mut usize, req: &Value) -> Value {
    if req.get("token").and_then(Value::as_str) != Some(ctx.token.as_str()) {
        return json!({"ok": false, "code": "capability_denied", "error": "Invalid RPC token."});
    }
    if ctx.cancelled.load(Ordering::SeqCst) {
        return json!({"ok": false, "code": "cancelled", "error": "Execution was cancelled."});
    }
    match req.get("op").and_then(Value::as_str).unwrap_or("") {
        "list" => {
            let is_standing = crate::server_agents::is_standing_chat(&ctx.scope.chat);
            let tools: Vec<Value> = listable()
                .into_iter()
                .filter(|d| !BLOCKED_INNER_TOOLS.contains(&d.name) && (!d.name.starts_with("director_") || is_standing))
                .map(|d| json!({"name": d.name, "description": d.description}))
                .collect();
            json!({"ok": true, "tools": tools})
        }
        "call" => {
            if *calls_used >= MAX_RPC_CALLS {
                return json!({"ok": false, "code": "invalid_request", "error": format!("Exceeded maximum of {MAX_RPC_CALLS} tool calls per execute_code run.")});
            }
            let Some(name) = req.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                return json!({"ok": false, "code": "invalid_request", "error": "Tool name is required."});
            };
            if BLOCKED_INNER_TOOLS.contains(&name) {
                return json!({"ok": false, "code": "capability_denied", "error": format!("Cannot invoke '{name}' from inside execute_code.")});
            }
            if name.starts_with("director_") && !crate::server_agents::is_standing_chat(&ctx.scope.chat) {
                return json!({"ok": false, "code": "capability_denied", "error": format!("Tool '{name}' is only available to standing server-agent chats.")});
            }
            if !registry().iter().any(|d| d.name == name) {
                return json!({"ok": false, "code": "invalid_request", "error": format!("Unknown Fridae tool: {name}")});
            }
            let args = match req.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v @ Value::Object(_)) => v.clone(),
                Some(_) => return json!({"ok": false, "code": "invalid_request", "error": "arguments must be a JSON object."}),
            };
            *calls_used += 1;
            let started = Instant::now();
            let outcome = call_tool(&ctx.scope, name, args, &ctx.cancelled, ctx.exposure);
            let ms = started.elapsed().as_millis() as u64;
            let reply = match outcome {
                Ok(v) if v.get("isError").and_then(Value::as_bool) != Some(true) => {
                    let result = v.get("structuredContent").cloned().unwrap_or_else(|| v.get("content").cloned().unwrap_or(Value::Null));
                    json!({"ok": true, "result": result})
                }
                Ok(v) => {
                    let raw = v["content"][0]["text"].as_str().unwrap_or("Tool call failed.");
                    if let Ok(parsed) = serde_json::from_str::<Value>(raw)
                        && let Some(msg) = parsed.get("message").and_then(Value::as_str)
                    {
                        let code = parsed.get("code").and_then(Value::as_str).unwrap_or("orchestration_error");
                        json!({"ok": false, "code": code, "error": msg})
                    } else {
                        json!({"ok": false, "code": "orchestration_error", "error": raw})
                    }
                }
                Err((code, msg)) => json!({"ok": false, "code": format!("rpc_{code}"), "error": msg}),
            };
            let ok = reply.get("ok").and_then(Value::as_bool).unwrap_or(false);
            ctx.call_log.lock().unwrap_or_else(|e| e.into_inner()).push(json!({"tool": name, "ok": ok, "ms": ms}));
            reply
        }
        other => json!({"ok": false, "code": "invalid_request", "error": format!("Unknown RPC op: {other}")}),
    }
}

fn spawn_rpc_server(listener: TcpListener, ctx: RpcContext) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut calls_used = 0usize;
        for incoming in listener.incoming() {
            if ctx.stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut stream) = incoming else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
            if ctx.stop.load(Ordering::SeqCst) {
                break;
            }
            let reply = match read_rpc_line(&stream) {
                Some(line) => match serde_json::from_str::<Value>(&line) {
                    Ok(req) => handle_rpc_request(&ctx, &mut calls_used, &req),
                    Err(_) => json!({"ok": false, "code": "invalid_request", "error": "Malformed JSON RPC request."}),
                },
                None => continue,
            };
            let mut wire = reply.to_string();
            wire.push('\n');
            let _ = stream.write_all(wire.as_bytes());
            let _ = stream.flush();
        }
    })
}

fn build_python_command(port: u16, token: &str, cwd: &PathBuf, use_cli_fallback: bool) -> Command {
    let mut cmd = if use_cli_fallback {
        let exe = paths::PATHS.cli_exe.as_ref().expect("cli_exe checked by caller");
        let mut c = Command::new(exe);
        c.arg("--exec");
        c
    } else {
        let mut c = Command::new(paths::python());
        c.args(["-I", "-u", "-c", PY_BOOTSTRAP]);
        c
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir(cwd);
    paths::strip_secret_env(&mut cmd);
    cmd.env_remove("FRIDAE_MCP_AUTHORIZATION")
        .env_remove("FRIDAE_MCP_ENDPOINT")
        .env_remove("FRIDAE_WEB_TOKEN");
    crate::shared_env::apply_all(&mut cmd);
    cmd.env("FRIDAE_EXEC_PORT", port.to_string())
        .env("FRIDAE_EXEC_TOKEN", token)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8");
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    cmd
}

fn spawn_python(port: u16, token: &str, cwd: &PathBuf) -> Result<std::process::Child, Failure> {
    let mut cmd = build_python_command(port, token, cwd, false);
    match cmd.start() {
        Ok(child) => Ok(child),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && paths::PATHS.cli_exe.is_some() => {
            let mut fb = build_python_command(port, token, cwd, true);
            fb.start().map_err(|fe| fail("orchestration_error", format!("Failed to launch bundled Python runner: {fe}")))
        }
        Err(e) => Err(fail("orchestration_error", format!("Failed to launch Python (`{}`): {e}", paths::python()))),
    }
}

fn run_exec(call: &Call, args: &Map<String, Value>) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let code = text(args, "code").ok_or_else(|| fail("invalid_request", "`code` is required and cannot be empty."))?;
    max_len("code", code, MAX_CODE_CHARS)?;
    let timeout_secs = opt_int(args, "timeoutSec", MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS)?.unwrap_or(DEFAULT_TIMEOUT_SECS);
    let timeout = Duration::from_secs(timeout_secs as u64);

    let cwd = caller
        .agent
        .work_folder()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);

    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| fail("orchestration_error", format!("Failed to bind local RPC port: {e}")))?;
    let port = listener.local_addr().map_err(|e| fail("orchestration_error", format!("Failed to read RPC port: {e}")))?.port();
    let token = crate::remote_common::random_hex(16);
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::new(AtomicBool::new(call.cancelled.load(Ordering::SeqCst)));
    let call_log = Arc::new(Mutex::new(Vec::new()));

    let rpc_handle = spawn_rpc_server(
        listener,
        RpcContext {
            scope: call.scope.clone(),
            exposure: call.exposure,
            token: token.clone(),
            cancelled: cancelled.clone(),
            stop: stop.clone(),
            call_log: call_log.clone(),
        },
    );

    let started = Instant::now();
    let mut child = match spawn_python(port, &token, &cwd) {
        Ok(c) => c,
        Err(f) => {
            stop.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(("127.0.0.1", port));
            let _ = rpc_handle.join();
            return Err(f);
        }
    };
    let pid = child.id();

    let stdin_code = code.to_string();
    let stdin_handle = child.stdin.take().map(|mut stdin| {
        thread::spawn(move || {
            let _ = stdin.write_all(stdin_code.as_bytes());
            let _ = stdin.flush();
        })
    });
    let stdout_handle = child.stdout.take().map(|r| thread::spawn(move || read_bounded_pipe(r, MAX_STDOUT_BYTES)));
    let stderr_handle = child.stderr.take().map(|r| thread::spawn(move || read_bounded_pipe(r, MAX_STDERR_BYTES)));

    let mut timed_out = false;
    let mut was_cancelled = false;
    let exit_code: i32 = loop {
        if call.cancelled.load(Ordering::SeqCst) {
            cancelled.store(true, Ordering::SeqCst);
            was_cancelled = true;
            paths::end_trees(&[pid]);
            let _ = child.kill();
            let _ = child.wait();
            break -1;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    cancelled.store(true, Ordering::SeqCst);
                    paths::end_trees(&[pid]);
                    let _ = child.kill();
                    let _ = child.wait();
                    break -1;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                paths::end_trees(&[pid]);
                let _ = child.kill();
                let _ = child.wait();
                break -1;
            }
        }
    };

    stop.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect(("127.0.0.1", port));
    let _ = rpc_handle.join();
    if let Some(h) = stdin_handle { let _ = h.join(); }
    let (stdout, stdout_truncated) = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let (stderr, stderr_truncated) = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let calls = call_log.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let duration_ms = started.elapsed().as_millis() as u64;

    if was_cancelled {
        return Err(fail("cancelled", "execute_code was cancelled."));
    }
    if timed_out {
        let mut msg = format!("execute_code timed out after {timeout_secs}s ({} tool calls completed).", calls.len());
        if !stdout.trim().is_empty() {
            msg.push_str(&format!("\nPartial stdout:\n{}", super::cut(stdout.trim(), 500)));
        }
        if !stderr.trim().is_empty() {
            msg.push_str(&format!("\nPartial stderr:\n{}", super::cut(stderr.trim(), 500)));
        }
        return Err(fail("timed_out", msg));
    }

    let mut out = json!({
        "ok": exit_code == 0,
        "exitCode": exit_code,
        "stdout": stdout,
        "durationMs": duration_ms,
        "toolCalls": calls.len(),
        "calls": calls,
    });
    if !stderr.is_empty() {
        out["stderr"] = json!(stderr);
    }
    if stdout_truncated {
        out["stdoutTruncated"] = json!(true);
    }
    if stderr_truncated {
        out["stderrTruncated"] = json!(true);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_mcp::tools::testing::{call, caller, err, ok, serial};
    use crate::app_mcp::{drop_chat, keys};

    #[test]
    fn executes_python_and_chains_fridae_tools_in_one_turn() {
        let _g = serial();
        let a = caller(true);
        let script = r#"
import json
caps = call("fridae_capabilities")
projs = fridae.project_list(limit=5)
chats = fridae.chat_list(allProjects=True, limit=5)
avail = [t["name"] for t in tools()]
print(json.dumps({
    "has_ai": "ais" in caps or "providers" in caps or isinstance(caps, dict),
    "proj_list": isinstance(projs.get("projects"), list),
    "chat_list": isinstance(chats.get("chats"), list),
    "no_self": "execute_code" not in avail,
    "no_director": all(not n.startswith("director_") for n in avail),
}))
"#;
        let v = ok(&call(&a, "execute_code", json!({"code": script})));
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["exitCode"], 0, "{v}");
        assert_eq!(v["toolCalls"], 3, "{v}");
        let parsed: Value = serde_json::from_str(v["stdout"].as_str().unwrap().trim()).unwrap();
        assert_eq!(parsed["has_ai"], true);
        assert_eq!(parsed["proj_list"], true);
        assert_eq!(parsed["chat_list"], true);
        assert_eq!(parsed["no_self"], true);
        assert_eq!(parsed["no_director"], true);
        drop_chat(&a);
    }

    #[test]
    fn blocks_recursion_and_director_privilege_escalation() {
        let _g = serial();
        let a = caller(true);
        let script = r#"
import json
r1, e1 = try_call("execute_code", {"code": "print(1)"})
r2, e2 = try_call("tool_call", {"name": "project_list"})
r3, e3 = try_call("director_overview")
print(json.dumps({"e1": e1["code"], "e2": e2["code"], "e3": e3["code"]}))
"#;
        let v = ok(&call(&a, "execute_code", json!({"code": script})));
        assert_eq!(v["ok"], true, "{v}");
        let parsed: Value = serde_json::from_str(v["stdout"].as_str().unwrap().trim()).unwrap();
        assert_eq!(parsed["e1"], "capability_denied");
        assert_eq!(parsed["e2"], "capability_denied");
        assert_eq!(parsed["e3"], "capability_denied");
        drop_chat(&a);
    }

    #[test]
    fn enforces_timeout_and_cleans_up_child() {
        let _g = serial();
        let a = caller(true);
        let r = call(&a, "execute_code", json!({"code": "import time\nprint('started', flush=True)\ntime.sleep(10)", "timeoutSec": 1}));
        let (code, msg) = err(&r);
        assert_eq!(code, "timed_out", "{msg}");
        assert!(msg.contains("timed out after 1s"), "{msg}");
        drop_chat(&a);
    }

    #[test]
    fn enforces_rpc_call_budget() {
        let _g = serial();
        let a = caller(true);
        let script = format!(
            "import json\nerrs = []\nfor i in range({}):\n  _, e = try_call('project_list', limit=1)\n  if e: errs.append(e['code'])\nprint(json.dumps({{'errs': errs}}))",
            MAX_RPC_CALLS + 2
        );
        let v = ok(&call(&a, "execute_code", json!({"code": script})));
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["toolCalls"], MAX_RPC_CALLS);
        let parsed: Value = serde_json::from_str(v["stdout"].as_str().unwrap().trim()).unwrap();
        assert_eq!(parsed["errs"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["errs"][0], "invalid_request");
        drop_chat(&a);
    }

    #[test]
    fn scrubs_sensitive_env_vars_and_rejects_bad_rpc_token() {
        let _g = serial();
        let a = caller(true);
        let script = r#"
import json, os, socket
port = int(os.environ["FRIDAE_EXEC_PORT"])
with socket.create_connection(("127.0.0.1", port), timeout=5) as s:
    s.sendall(b'{"token":"wrong","op":"list"}\n')
    s.shutdown(socket.SHUT_WR)
    buf = b""
    while True:
        chunk = s.recv(4096)
        if not chunk:
            break
        buf += chunk
    resp = json.loads(buf.decode())
print(json.dumps({
    "bad_ok": resp["ok"],
    "bad_code": resp["code"],
    "no_mcp_auth": "FRIDAE_MCP_AUTHORIZATION" not in os.environ,
    "no_web_tok": "FRIDAE_WEB_TOKEN" not in os.environ,
}))
"#;
        let v = ok(&call(&a, "execute_code", json!({"code": script})));
        assert_eq!(v["ok"], true, "{v}");
        let parsed: Value = serde_json::from_str(v["stdout"].as_str().unwrap().trim()).unwrap();
        assert_eq!(parsed["bad_ok"], false);
        assert_eq!(parsed["bad_code"], "capability_denied");
        assert_eq!(parsed["no_mcp_auth"], true);
        assert_eq!(parsed["no_web_tok"], true);
        drop_chat(&a);
    }

    #[test]
    fn build_python_command_strips_provider_keys_session_vars_and_tokens() {
        let cwd = std::env::temp_dir();
        let cmd = build_python_command(43210, "ephemeral-exec-token", &cwd, false);
        let removed: Vec<String> = cmd
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        let set: std::collections::HashMap<String, String> = cmd
            .get_envs()
            .filter_map(|(k, v)| v.map(|v| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())))
            .collect();
        for k in paths::CLAUDE_SESSION_VARS
            .iter()
            .chain(paths::SHELL_INJECTED_VARS.iter())
            .chain(paths::COMMON_SECRET_ENV_VARS.iter())
            .chain(&[
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "OPENAI_API_KEY",
                "CODEX_API_KEY",
                "GEMINI_API_KEY",
                "GOOGLE_API_KEY",
                "CURSOR_API_KEY",
                "FRIDAE_MCP_AUTHORIZATION",
                "FRIDAE_MCP_ENDPOINT",
                "FRIDAE_WEB_TOKEN",
            ])
        {
            assert!(removed.contains(&k.to_string()), "expected env_remove for {k}");
        }
        assert_eq!(set.get("FRIDAE_EXEC_PORT").map(String::as_str), Some("43210"));
        assert_eq!(set.get("FRIDAE_EXEC_TOKEN").map(String::as_str), Some("ephemeral-exec-token"));
    }

    #[test]
    fn ordinary_chat_can_list_background_jobs() {
        let _g = serial();
        let chat = caller(true);
        let scope = keys::Scope { chat: chat.id.clone(), ai: chat.ai(), subagent: false, namespace: "test".into() };
        let flag = AtomicBool::new(false);
        let script = r#"
import json
names = [t["name"] for t in tools()]
has_dir = "background_jobs" in names
snap = fridae.background_jobs(action="list") if has_dir else None
print(json.dumps({"has_director": has_dir, "got_snap": isinstance(snap, dict)}))
"#;
        let r = call_tool(&scope, "execute_code", json!({"code": script}), &flag, exposure::Mode::Full).unwrap();
        let v = ok(&r);
        let parsed: Value = serde_json::from_str(v["stdout"].as_str().unwrap().trim()).unwrap();
        assert_eq!(parsed["has_director"], true);
        assert_eq!(parsed["got_snap"], true);
        drop_chat(&chat);
    }
}
