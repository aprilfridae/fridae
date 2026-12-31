//! Fridae's own toolbox for the AIs it runs: an MCP server on the app's local server (`POST/DELETE /mcp`) that lets a
//! chat's AI operate the app itself (chats, projects, settings, the theme). Port of T3 Code's app-control MCP server
//! (commit 9ceb8bfb, MIT, Copyright (c) 2026 T3 Tools Inc.): see THIRD_PARTY.md.

pub mod access;
pub mod bridge;
pub mod card;
pub mod events;
pub mod exposure;
pub mod http;
pub mod instructions;
pub mod keys;
pub mod secrets;
pub mod tools;
#[cfg(test)]
mod e2e_tests;

use crate::prelude::*;

use sha2::{Digest, Sha256};

/// The toolbox's server name, as every AI is handed it (tools read `mcp__fridae__chat_launch`, etc.).
pub const SERVER_NAME: &str = "fridae";
/// The MCP protocol version served (T3's stateful one).
pub const PROTOCOL: &str = "2025-06-18";

#[cfg(test)]
static ENDPOINT_FOR_TEST: Mutex<Option<String>> = Mutex::new(None);

/// Where an AI reaches the toolbox: `http://127.0.0.1:<port>/mcp` on the local server; None before it is up.
pub fn endpoint() -> Option<String> {
    #[cfg(test)]
    return ENDPOINT_FOR_TEST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    #[cfg(not(test))]
    crate::server::local().map(|(port, _)| format!("http://127.0.0.1:{port}/mcp"))
}

/// Tests: what `endpoint()` answers (None: as if the local server were not up).
#[cfg(test)]
pub fn set_endpoint_for_test(url: Option<String>) { *ENDPOINT_FOR_TEST.lock().unwrap_or_else(|e| e.into_inner()) = url; }

/// A project's id for agents: "p" + first 12 hex of SHA-256 of its normalized folder path.
pub fn project_id(path: &str) -> String {
    let norm = path.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    format!("p{}", &paths::hex(&Sha256::digest(norm.as_bytes()))[..12])
}

/// A link title with `[`, `]` and `\` escaped, so the markdown link stays one link.
fn link_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        if matches!(c, '[' | ']' | '\\') { out.push('\\'); }
        out.push(c);
    }
    out
}

/// Shared schema and argument helpers for `app_mcp::tools`.
pub(crate) fn obj_schema(entries: &[(&str, Value)], required: &[&str]) -> Value {
    let props: Object = entries.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect();
    if required.is_empty() { json!({"type": "object", "properties": props}) } else { json!({"type": "object", "properties": props, "required": required}) }
}
pub(crate) fn empty_schema() -> Value { json!({"type": "object", "properties": {}}) }
fn with_desc(mut v: Value, desc: &str) -> Value { if !desc.is_empty() { v["description"] = json!(desc); } v }
pub(crate) fn prop_str(desc: &str) -> Value { with_desc(json!({"type": "string"}), desc) }
pub(crate) fn prop_str_max(max: usize, desc: &str) -> Value { with_desc(json!({"type": "string", "maxLength": max}), desc) }
pub(crate) fn prop_enum(vals: &[&str], desc: &str) -> Value { with_desc(json!({"type": "string", "enum": vals}), desc) }
pub(crate) fn prop_bool(desc: &str) -> Value { with_desc(json!({"type": "boolean"}), desc) }
pub(crate) fn prop_str_arr(desc: &str) -> Value { with_desc(json!({"type": "array", "items": {"type": "string"}}), desc) }
pub(crate) fn prop_int(min: i64, max: Option<i64>, desc: &str) -> Value {
    let mut v = json!({"type": "integer", "minimum": min});
    if let Some(m) = max { v["maximum"] = json!(m); }
    with_desc(v, desc)
}
pub(crate) fn trim_opt_str(args: &Object, key: &str) -> Result<Option<String>, Failure> {
    Ok(tools::opt_text(args, key)?.map(|s| s.trim().to_string()).nonempty())
}

#[allow(clippy::too_many_arguments)]
pub(crate) const fn tool_def(
    name: &'static str, title: &'static str, description: &'static str, schema: fn() -> Value, hints: Hints,
    access: fn(&Object) -> Access, labels: fn(&Object) -> (Labels, Summary),
    handler: fn(&Call, &Object) -> Outcome,
) -> ToolDef {
    ToolDef { name, title, description, schema, hints, access, labels, handler }
}

/// A chat as agents mention it (quoted verbatim, drawn as a chip on the page).
pub fn chat_link(chat_id: &str, title: &str) -> String { format!("[{}](fridae://chat/{chat_id})", link_title(title)) }
/// A project as agents mention it.
pub fn project_link(project_id: &str, name: &str) -> String { format!("[{}](fridae://project/{project_id})", link_title(name)) }
/// A chat's run id from when its turn started (`Agent::turn_started`); None before its first turn.
pub fn run_id(turn_started: f64) -> Option<String> { (turn_started > 0.0).then(|| format!("r{}", (turn_started * 1000.0) as u64)) }

/// T3's tool hints (Effect defaults: read_only false, destructive = !read_only, idempotent false, open_world true).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hints { pub read_only: bool, pub destructive: bool, pub idempotent: bool, pub open_world: bool }
impl Hints {
    /// Effect's defaults for a tool that only reads.
    pub const READ: Hints = Hints { read_only: true, destructive: false, idempotent: false, open_world: true };
    /// Effect's defaults for a tool that changes something.
    pub const WRITE: Hints = Hints { read_only: false, destructive: true, idempotent: false, open_world: true };
}

/// What a call may do, and so which caller check runs before its handler (T3's declaration kinds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access { Reads, ReadsAsCaller, WritesThreads, StartsThreads, WritesEnvironment }

/// A tool row's words, T3's [action, running, done, detail] ("Rename", "Renaming", "Renamed", "a project").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Labels { pub action: &'static str, pub running: &'static str, pub done: &'static str, pub detail: &'static str }

/// How several done rows of one kind fold into one ("Renamed 2 projects").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary { pub verb: &'static str, pub one: &'static str, pub many: &'static str }

/// One toolbox tool.
#[derive(Clone, Copy)]
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    pub hints: Hints,
    pub access: fn(&Object) -> Access,
    pub labels: fn(&Object) -> (Labels, Summary),
    pub handler: fn(&Call, &Object) -> Outcome,
}

/// One call of a tool, as its handler sees it.
pub struct Call<'a> {
    pub scope: &'a keys::Scope,
    pub cancelled: &'a AtomicBool,
    pub exposure: exposure::Mode,
    links: Mutex<Vec<Value>>,
    // Sent only as an MCP image block, never as tool-row text or structured JSON.
    picture: Mutex<Option<(&'static str, Vec<u8>)>>,
}

impl<'a> Call<'a> {
    pub fn new(scope: &'a keys::Scope, cancelled: &'a AtomicBool, exposure: exposure::Mode) -> Call<'a> {
        Call { scope, cancelled, exposure, links: Mutex::new(Vec::new()), picture: Mutex::new(None) }
    }
    /// Chips for this call's tool row: `{"kind": "chat"|"project", "id", "title"}` each.
    pub fn links(&self, links: Vec<Value>) { lock(&self.links).extend(links); }
    fn taken_links(&self) -> Vec<Value> { mem::take(&mut *lock(&self.links)) }
}

/// A declared failure: one of `CODES` and a message for the agent.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure { pub code: &'static str, pub message: String }

pub type Outcome = Result<Value, Failure>;

/// The refusal of something that was asked for in a way no tool takes.
pub(crate) fn invalid(why: impl Into<String>) -> Failure { fail("invalid_request", why) }

pub fn fail(code: &'static str, message: impl Into<String>) -> Failure {
    debug_assert!(CODES.contains(&code), "undeclared failure code {code}");
    Failure { code, message: message.into() }
}

/// T3's failure codes (contracts/orchestratorMcp.ts), Fridae's card's three, and a pull request that did not go through.
pub const CODES: [&str; 19] = [
    "capability_denied", "parent_not_active", "provider_unavailable", "model_unavailable", "runtime_mode_escalation_denied",
    "task_not_found", "task_not_cancellable", "thread_not_found", "run_not_found", "thread_not_sendable",
    "thread_not_interruptible", "invalid_request", "orchestration_error", "thread_credential_required",
    "target_required", "declined", "cancelled", "timed_out", "pull_request_failed",
];

/// A tool's answer: both forms, since clients differ in which they read.
pub fn ok_result(v: &Value) -> Value { json!({"isError": false, "structuredContent": v, "content": [{"type": "text", "text": v.to_string()}]}) }
pub fn fail_result(f: &Failure) -> Value {
    tool_failure(f, false)
}

fn tool_failure(f: &Failure, swarm_poll: bool) -> Value {
    let mut body = json!({"_tag": "FridaeToolFailure", "code": f.code, "message": f.message});
    if swarm_poll {
        // Older pollers only test !reply.done. End the loop even for those callers,
        // while preserving the MCP error and its reason in both representations.
        body["done"] = json!(true);
        body["timedOut"] = json!(false);
        let mut result = ok_result(&body);
        result["isError"] = json!(true);
        return result;
    }
    json!({"isError": true, "content": [{"type": "text", "text": body.to_string()}]})
}
/// A handler that panicked (the cause is never shown to the agent).
pub fn crash_result() -> Value { json!({"isError": true, "content": [{"type": "text", "text": "Tool execution failed due to an internal server error."}]}) }

const MAX_NAMED_ARGUMENTS: usize = 5;
const MAX_ARGUMENT_NAME_CHARS: usize = 64;

/// Check args against schema `properties` and drop null fields; refuse unknown arguments by name.
pub fn check_args(def: &ToolDef, args: &Object) -> Result<Object> {
    let accepted: Vec<String> = (def.schema)()["properties"].as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default();
    let unknown: Vec<&String> = args.keys().filter(|k| !accepted.contains(k)).collect();
    if !unknown.is_empty() {
        let named: Vec<String> = unknown.iter().take(MAX_NAMED_ARGUMENTS).map(|k| Value::String(tools::cut(k, MAX_ARGUMENT_NAME_CHARS)).to_string()).collect();
        let more = if unknown.len() > named.len() { format!(" and {} more", unknown.len() - named.len()) } else { String::new() };
        let accepted_text = if accepted.is_empty() { "none".to_string() } else { accepted.join(", ") };
        bail!("Unknown argument{} {}{more}. Accepted arguments: {accepted_text}.", if unknown.len() == 1 { "" } else { "s" }, named.join(", "));
    }
    Ok(args.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// How an AI's launch reaches the toolbox: endpoint and chat key (Debug is redacted).
#[derive(Clone)]
pub struct Wire {
    pub url: String,
    pub raw: String,
    pub deferred: bool,
    /// for a project's manager, which is not told of tools it has not got (`manager::lock`)
    pub manager: bool,
}

impl Wire {
    /// The `Authorization` header value.
    pub fn authorization(&self) -> String { format!("Bearer {}", self.raw) }
    /// Env vars read by `Fridae --mcp-bridge` (`bridge::config_from`).
    pub fn bridge_env(&self) -> Vec<(&'static str, String)> {
        let mut env = vec![("FRIDAE_MCP_ENDPOINT", self.url.clone()), ("FRIDAE_MCP_AUTHORIZATION", self.authorization())];
        if self.deferred { env.push(("FRIDAE_MCP_TOOL_EXPOSURE", "deferred-proxy".to_string())); }
        env
    }
}

/// Projects and open chats visible to this wire's key (`tools::now_text`).
pub fn now_for(w: &Wire) -> Option<String> { Some(tools::now_text(&keys::global().resolve(&w.raw).ok()?)) }

/// Fridae's toolbox as a disk tool-list entry (stdio bridge; endpoint/key come via `Wire::bridge_env`).
pub fn bridge_entry() -> Value {
    let exe = paths::current_exe().map(|p| p.shown()).unwrap_or_default();
    json!({"command": exe, "args": ["--mcp-bridge"]})
}

impl std::fmt::Debug for Wire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("[redacted]") }
}

/// Chat's toolbox wiring for an AI launch; None while the local server is not up.
pub fn wire_for(chat: &str, ai: &str, subagent: bool, manager: bool) -> Option<Wire> {
    Some(Wire { url: endpoint()?, raw: keys::global().prepare(chat, ai, subagent).raw, deferred: ai == "gemini", manager })
}

/// Every tool a call can name: core tools, deferred tools, and test tools under cfg(test).
pub fn registry() -> Vec<ToolDef> {
    let mut all = tools::defs();
    all.extend(exposure::defs());
    #[cfg(test)]
    all.extend(test_defs());
    all
}

/// The tools `tools/list` may show (test tools only when a test asks on its thread).
pub(crate) fn listable() -> Vec<ToolDef> {
    #[cfg(test)]
    if !SHOW_TEST_TOOLS.with(|s| s.get()) {
        return registry().into_iter().filter(|d| !d.name.starts_with("test_")).collect();
    }
    registry()
}

#[cfg(test)]
thread_local! {
    pub(crate) static SHOW_TEST_TOOLS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tools whose `clientRequestId` replays the first answer instead of acting twice.
pub const IDEMPOTENT: [&str; 5] = ["worktree_swarm", "chat_launch", "chat_send", "chat_interrupt", "chat_update"];
const REPLAY_FOR: Duration = secs(3600);
const REPLAY_MAX: usize = 1024;

type ReplayKey = (String, String, String);
static REPLAYS: Mutex<Option<HashMap<ReplayKey, (Instant, Option<Value>)>>> = Mutex::new(None);
static REPLAY_DONE: Condvar = Condvar::new();

fn is_idempotent(name: &str) -> bool { IDEMPOTENT.contains(&name) || (cfg!(test) && name.starts_with("test_count")) }

#[cfg(test)]
fn mark_running_for_test(key: &ReplayKey, at: std::time::Instant) {
    REPLAYS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(key.clone(), (at, None));
}

fn replay_begin(key: &ReplayKey, cancelled: &AtomicBool) -> Option<Value> {
    let mut guard = lock(&REPLAYS);
    loop {
        if cancelled.get() {
            return Some(fail_result(&Failure { code: "cancelled", message: "The call was cancelled while the same request was still running.".into() }));
        }
        let map = guard.get_or_insert_with(Default::default);
        map.retain(|_, (at, _)| at.elapsed() < REPLAY_FOR);
        match map.get(key) {
            Some((_, Some(v))) => return Some(v.clone()),
            Some((_, None)) => guard = REPLAY_DONE.wait_for(guard, secs(1)),
            None => {
                if map.len() >= REPLAY_MAX
                    && let Some(k) = map.iter().filter(|(_, (_, v))| v.is_some()).min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone())
                {
                    map.remove(&k);
                }
                map.insert(key.clone(), (Instant::now(), None));
                return None;
            }
        }
    }
}

fn replay_end(key: &ReplayKey, answer: Option<Value>) {
    let mut guard = lock(&REPLAYS);
    let map = guard.get_or_insert_with(Default::default);
    match answer {
        Some(v) => { map.insert(key.clone(), (Instant::now(), Some(v))); }
        None => { map.remove(key); }
    }
    REPLAY_DONE.notify_all();
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// Dispatch one tool call: validate args, handle idempotency, run access check + handler, emit `apptool` row.
pub fn call_tool(scope: &keys::Scope, name: &str, args: Value, cancelled: &AtomicBool, exposure: exposure::Mode) -> Result<Value, (i64, String)> {
    let def = registry().into_iter().find(|d| d.name == name).ok_or_else(|| (-32601, format!("Unknown tool: {name}")))?;
    // (here, so a call by way of `tool_call` or a script is refused as well; a bot from outside has limits of its own)
    if scope.ai != crate::bots::AI && crate::manager::lock::refuses(&scope.chat, def.name) { return Ok(fail_result(&crate::manager::lock::refusal(def.name))); }
    if def.name == exposure::TOOL_CALL { return exposure::call(scope, args, cancelled, exposure); }
    let args = match args {
        Value::Null => Map::new(),
        Value::Object(m) => m,
        _ => return Err((-32602, "arguments must be a JSON object.".to_string())),
    };
    let args = check_args(&def, &args).map_err(|m| (-32602, m))?;
    // A swarm poll must always reflect current state, even if the client repeats the start key.
    let can_replay = is_idempotent(name) && (name != "worktree_swarm" || tools::text(&args, "action") == Some("start"));
    let replay = args.str("clientRequestId").filter(|_| can_replay)
        .map(|id| (scope.namespace.clone(), name.to_string(), id.to_string()));
    if let Some(v) = replay.as_ref().and_then(|k| replay_begin(k, cancelled)) { return Ok(v); }
    let mut guard = ReplayGuard(replay);
    let (result, keep) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_tool(&def, scope, &args, cancelled, exposure))).unwrap_or_else(|_| (crash_result(), false));
    if let Some(key) = guard.0.take() { replay_end(&key, keep.then(|| result.clone())); }
    Ok(result)
}

struct ReplayGuard(Option<ReplayKey>);
impl Drop for ReplayGuard {
    fn drop(&mut self) { if let Some(key) = self.0.take() { replay_end(&key, None); } }
}

fn run_tool(def: &ToolDef, scope: &keys::Scope, args: &Object, cancelled: &AtomicBool, exposure: exposure::Mode) -> (Value, bool) {
    let allowed = match (def.access)(args) {
        Access::Reads | Access::ReadsAsCaller => access::read_caller(scope).map(|_| ()),
        Access::WritesThreads | Access::StartsThreads | Access::WritesEnvironment => access::writing_caller(scope).map(|_| ()),
    };
    let refused = allowed.is_err();
    let swarm_poll = def.name == "worktree_swarm" && matches!(tools::text(args, "action"), Some("wait" | "status"));
    // A background poll can outlive its lead. Never append activity to an inactive
    // chat, even if a stale client ignores the terminal response and retries.
    if swarm_poll && let Err(f) = &allowed {
        return (tool_failure(f, true), false);
    }
    let call_id = rc::random_hex(8);
    let (labels, summary) = (def.labels)(args);
    // (what a bot only looks at is no news to the user)
    let row_to = agents::get(&scope.chat).filter(|_| def.name != "tool_call" && !(scope.ai == crate::bots::AI && matches!((def.access)(args), Access::Reads | Access::ReadsAsCaller)));
    let row = |status: &str, label: String, links: Vec<Value>| {
        if let Some(agent) = &row_to {
            agent.put("apptool", json!({"call": call_id, "tool": def.name, "status": status, "label": label,
                "summary": {"verb": summary.verb, "one": summary.one, "many": summary.many}, "links": links}));
        }
    };
    row("running", format!("{} {}", labels.running, labels.detail), vec![]);
    let call = Call::new(scope, cancelled, exposure);
    let outcome = match allowed {
        Err(f) => Some(Err(f)),
        Ok(()) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (def.handler)(&call, args))).ok(),
    };
    let links = call.taken_links();
    match outcome {
        Some(Ok(v)) => {
            row("done", format!("{} {}", labels.done, labels.detail), links);
            let mut answer = ok_result(&v);
            if let Some((kind, picture)) = lock(&call.picture).take() {
                use base64::{Engine, engine::general_purpose::STANDARD};
                answer["content"].as_array_mut().unwrap().push(json!({"type":"image","mimeType":kind,"data":STANDARD.encode(picture)}));
                return (answer, false);
            }
            (answer, true)
        }
        Some(Err(f)) => {
            let (status, word) = if f.code == "declined" { ("declined", "Declined") } else { ("failed", "Failed") };
            let mut label = format!("{word} to {} {}", lower_first(labels.action), labels.detail);
            if def.name == "worktree_swarm" && status == "failed" {
                label = tools::swarm_failure_label(&f).to_string();
            }
            row(status, label, links);
            (tool_failure(&f, swarm_poll), !refused)
        }
        None => { row("failed", format!("Failed to {} {}", lower_first(labels.action), labels.detail), links); (crash_result(), false) }
    }
}

/// Tests: a new open chat on `ai`.
#[cfg(test)]
pub(crate) fn test_chat(ai: &str) -> std::sync::Arc<crate::agents::Agent> {
    crate::agents::new_agent(Some(ai))
}

/// Tests: close a test chat and revoke its key.
#[cfg(test)]
pub(crate) fn drop_chat(a: &crate::agents::Agent) {
    a.set_running_for_test(false);
    keys::global().revoke_chat(&a.id);
    crate::agents::remove_agent(&a.id);
}

#[cfg(test)]
fn test_defs() -> Vec<ToolDef> {
    use std::sync::atomic::Ordering::SeqCst;
    fn labels_read(_: &Map<String, Value>) -> (Labels, Summary) {
        (Labels { action: "Read", running: "Reading", done: "Read", detail: "a chat" }, Summary { verb: "Read", one: "chat", many: "chats" })
    }
    fn reads(_: &Map<String, Value>) -> Access { Access::Reads }
    fn writes(_: &Map<String, Value>) -> Access { Access::WritesThreads }
    fn starts(_: &Map<String, Value>) -> Access { Access::StartsThreads }
    fn schema_read() -> Value { json!({"type": "object", "properties": {"chatId": {"type": "string"}}}) }
    fn schema_fail() -> Value { json!({"type": "object", "properties": {"code": {"type": "string"}}}) }
    fn schema_count() -> Value { json!({"type": "object", "properties": {"clientRequestId": {"type": "string"}, "tag": {"type": "string"}}}) }
    fn schema_none() -> Value { json!({"type": "object", "properties": {}}) }
    fn read(call: &Call, args: &Map<String, Value>) -> Outcome {
        let id = args.get("chatId").and_then(Value::as_str).unwrap_or(&call.scope.chat).to_string();
        call.links(vec![json!({"kind": "chat", "id": id, "title": "Test"})]);
        Ok(json!({"chatId": id}))
    }
    fn failing(_: &Call, args: &Map<String, Value>) -> Outcome {
        let code = CODES.iter().find(|c| args.get("code").and_then(Value::as_str) == Some(**c)).copied().unwrap_or("invalid_request");
        Err(fail(code, "Test failure."))
    }
    fn bad_labels(_: &Map<String, Value>) -> (Labels, Summary) { panic!("test labels panic on purpose") }
    fn panicking(_: &Call, _: &Map<String, Value>) -> Outcome { panic!("test tool panics on purpose") }
    fn counting(_: &Call, _: &Map<String, Value>) -> Outcome { Ok(json!({"n": COUNTED.fetch_add(1, SeqCst) + 1})) }
    fn writing(_: &Call, _: &Map<String, Value>) -> Outcome { WROTE.fetch_add(1, SeqCst); Ok(json!({"wrote": true})) }
    fn waiting(call: &Call, _: &Map<String, Value>) -> Outcome {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !call.cancelled.load(SeqCst) && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(10)); }
        Ok(json!({"cancelled": call.cancelled.load(SeqCst)}))
    }
    let base = tool_def("test_read", "Read a chat (test)", "Test tool.", schema_read, Hints::READ, reads, labels_read, read);
    vec![
        base,
        ToolDef { name: "test_fail", schema: schema_fail, handler: failing, ..base },
        ToolDef { name: "test_panic", schema: schema_none, handler: panicking, ..base },
        ToolDef { name: "test_count", schema: schema_count, hints: Hints::WRITE, access: starts, handler: counting, ..base },
        ToolDef { name: "test_write", schema: schema_none, hints: Hints::WRITE, access: writes, handler: writing, ..base },
        ToolDef { name: "test_wait", schema: schema_none, handler: waiting, ..base },
        ToolDef { name: "test_count_badlabels", schema: schema_count, labels: bad_labels, handler: counting, ..base },
    ]
}

#[cfg(test)]
static COUNTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static WROTE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A random UUIDv4 (no `uuid` crate): 16 secure random bytes, version 4, variant 10.
pub fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    rc::random(&mut b);
    (b[6], b[8]) = ((b[6] & 0x0f) | 0x40, (b[8] & 0x3f) | 0x80);
    let h = paths::hex(&b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn abc_schema() -> Value {
        json!({"type": "object", "properties": {"a": {"type": "number"}, "b": {}, "c": {}}})
    }

    fn def_with(schema: fn() -> Value) -> ToolDef {
        ToolDef { schema, ..test_defs()[0] }
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn ok_and_fail_shapes() {
        assert_eq!(ok_result(&json!({"a": 1})), json!({"isError": false, "structuredContent": {"a": 1}, "content": [{"type": "text", "text": "{\"a\":1}"}]}));
        let f = fail_result(&fail("thread_not_found", "x"));
        assert_eq!(f["isError"], json!(true));
        assert!(f.get("structuredContent").is_none());
        let text: Value = serde_json::from_str(f["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, json!({"_tag": "FridaeToolFailure", "code": "thread_not_found", "message": "x"}));
        assert_eq!(crash_result()["content"][0]["text"], "Tool execution failed due to an internal server error.");
        assert_eq!(CODES.len(), 19);
        assert!(CODES.contains(&"timed_out") && CODES.contains(&"target_required"));
    }

    #[test]
    fn unknown_arguments_are_named() {
        let def = def_with(abc_schema);
        assert_eq!(check_args(&def, &obj(json!({"a": 1, "zz": 2}))), Err("Unknown argument \"zz\". Accepted arguments: a, b, c.".to_string()));
        assert_eq!(check_args(&def, &obj(json!({"x": 1, "y": 2}))), Err("Unknown arguments \"x\", \"y\". Accepted arguments: a, b, c.".to_string()));
        let six = obj(json!({"u1": 0, "u2": 0, "u3": 0, "u4": 0, "u5": 0, "u6": 0}));
        assert_eq!(check_args(&def, &six), Err("Unknown arguments \"u1\", \"u2\", \"u3\", \"u4\", \"u5\" and 1 more. Accepted arguments: a, b, c.".to_string()));
        let long = "k".repeat(70);
        let err = check_args(&def, &obj(json!({ long.clone(): 1 }))).unwrap_err();
        assert!(err.starts_with(&format!("Unknown argument \"{}…\".", "k".repeat(64))), "{err}");
        let none = def_with(|| json!({"type": "object", "properties": {}}));
        assert_eq!(check_args(&none, &obj(json!({"q": 1}))), Err("Unknown argument \"q\". Accepted arguments: none.".to_string()));
        assert_eq!(check_args(&def, &obj(json!({"a": 1, "c": "x"}))), Ok(obj(json!({"a": 1, "c": "x"}))));
    }

    #[test]
    fn null_optional_fields_are_dropped() {
        let def = def_with(abc_schema);
        assert_eq!(check_args(&def, &obj(json!({"a": null}))), Ok(Map::new()));
        assert!(check_args(&def, &obj(json!({"zz": null}))).is_err(), "an unknown argument is unknown even when null");
    }

    #[test]
    fn project_id_is_stable_across_spellings() {
        let id = project_id("C:/Games/Shop/");
        assert_eq!(id, project_id("c:\\games\\shop"));
        assert!(id.starts_with('p'));
        assert_eq!(id.len(), 13);
        assert_ne!(id, project_id("c:\\games\\shop2"));
    }

    #[test]
    fn links_escape_brackets() {
        assert_eq!(chat_link("c1-2", "a [b]"), "[a \\[b\\]](fridae://chat/c1-2)");
        assert_eq!(project_link("p0123456789ab", "x\\y"), "[x\\\\y](fridae://project/p0123456789ab)");
    }

    #[test]
    fn run_id_from_turn_start() {
        assert_eq!(run_id(1732.5), Some("r1732500".to_string()));
        assert_eq!(run_id(0.0), None);
    }

    #[test]
    fn wire_debug_is_redacted() {
        let w = Wire { url: "http://127.0.0.1:1/mcp".into(), raw: "sekrit-key".into(), deferred: false, manager: false };
        assert_eq!(w.authorization(), "Bearer sekrit-key");
        let shown = format!("{w:?}");
        assert!(!shown.contains("sekrit") && shown.contains("[redacted]"), "{shown}");
        set_endpoint_for_test(None);
        assert!(wire_for("c-wire", "claude", false, false).is_none(), "no server, no toolbox");
        set_endpoint_for_test(Some("http://127.0.0.1:9/mcp".into()));
        let w = wire_for("c-wire", "gemini", false, false).unwrap();
        assert_eq!((w.url.as_str(), w.deferred), ("http://127.0.0.1:9/mcp", true), "Gemini takes the deferred tools");
        assert_eq!(keys::global().resolve(&w.raw).unwrap().chat, "c-wire");
        assert!(!wire_for("c-wire2", "claude", false, false).unwrap().deferred);
        keys::global().revoke_chat("c-wire");
        keys::global().revoke_chat("c-wire2");
        set_endpoint_for_test(None);
    }

    fn scope_for(a: &crate::agents::Agent, namespace: &str) -> keys::Scope {
        keys::Scope { chat: a.id.clone(), ai: a.ai(), subagent: false, namespace: namespace.into() }
    }

    fn apptools(a: &crate::agents::Agent) -> Vec<Value> {
        a.log_snapshot().into_iter().filter(|e| e["kind"] == "apptool").collect()
    }

    fn run(scope: &keys::Scope, name: &str, args: Value) -> Result<Value, (i64, String)> {
        call_tool(scope, name, args, &AtomicBool::new(false), exposure::Mode::Full)
    }

    #[test]
    fn call_tool_puts_running_then_done_with_labels() {
        let a = test_chat("claude");
        let scope = scope_for(&a, "ns-1");
        let got = run(&scope, "test_read", json!({"chatId": null})).unwrap();
        assert_eq!(got, ok_result(&json!({"chatId": a.id})));
        let ev = apptools(&a);
        assert_eq!(ev.len(), 2, "{ev:?}");
        assert_eq!((ev[0]["status"].as_str(), ev[0]["label"].as_str()), (Some("running"), Some("Reading a chat")));
        assert_eq!((ev[1]["status"].as_str(), ev[1]["label"].as_str()), (Some("done"), Some("Read a chat")));
        assert_eq!(ev[0]["call"], ev[1]["call"]);
        assert!(ev[0]["call"].as_str().is_some_and(|c| !c.is_empty()));
        assert_eq!(ev[1]["tool"], "test_read");
        assert_eq!(ev[1]["summary"], json!({"verb": "Read", "one": "chat", "many": "chats"}));
        assert_eq!(ev[1]["links"], json!([{"kind": "chat", "id": a.id, "title": "Test"}]));
        drop_chat(&a);
    }

    #[test]
    fn failed_and_declined_forms() {
        let a = test_chat("claude");
        let scope = scope_for(&a, "ns-2");
        let got = run(&scope, "test_fail", json!({"code": "invalid_request"})).unwrap();
        assert_eq!(got, fail_result(&fail("invalid_request", "Test failure.")));
        let got = run(&scope, "test_fail", json!({"code": "declined"})).unwrap();
        assert_eq!(got["isError"], true);
        let ev = apptools(&a);
        let ends: Vec<(&str, &str)> = ev.iter().filter(|e| e["status"] != "running").map(|e| (e["status"].as_str().unwrap(), e["label"].as_str().unwrap())).collect();
        assert_eq!(ends, vec![("failed", "Failed to read a chat"), ("declined", "Declined to read a chat")]);
        drop_chat(&a);
    }

    #[test]
    fn a_panic_is_an_internal_error() {
        let a = test_chat("claude");
        let got = run(&scope_for(&a, "ns-3"), "test_panic", json!({})).unwrap();
        assert_eq!(got, crash_result());
        assert_eq!(apptools(&a).last().unwrap()["status"], "failed");
        drop_chat(&a);
    }

    #[test]
    fn unknown_tool_is_method_not_found() {
        let a = test_chat("claude");
        assert_eq!(run(&scope_for(&a, "ns-4"), "nope", json!({})), Err((-32601, "Unknown tool: nope".to_string())));
        drop_chat(&a);
    }

    #[test]
    fn bad_args_are_invalid_params() {
        let a = test_chat("claude");
        let scope = scope_for(&a, "ns-5");
        assert_eq!(run(&scope, "test_read", json!({"zz": 1})), Err((-32602, "Unknown argument \"zz\". Accepted arguments: chatId.".to_string())));
        assert_eq!(run(&scope, "test_read", json!([1])), Err((-32602, "arguments must be a JSON object.".to_string())));
        assert_eq!(apptools(&a).len(), 0, "refused arguments draw no row");
        assert!(run(&scope, "test_read", Value::Null).is_ok(), "no arguments at all is an empty object");
        drop_chat(&a);
    }

    #[test]
    fn client_request_id_replays_within_the_namespace() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let before = COUNTED.load(std::sync::atomic::Ordering::SeqCst);
        let first = run(&scope_for(&a, "ns-6"), "test_count", json!({"clientRequestId": "same", "tag": a.id})).unwrap();
        let again = run(&scope_for(&a, "ns-6"), "test_count", json!({"clientRequestId": "same", "tag": a.id})).unwrap();
        assert_eq!(first, again);
        assert_eq!(COUNTED.load(std::sync::atomic::Ordering::SeqCst) - before, 1, "the handler ran once");
        let other = run(&scope_for(&a, "ns-7"), "test_count", json!({"clientRequestId": "same", "tag": a.id})).unwrap();
        assert_ne!(other, first, "another key's namespace runs it again");
        assert!(IDEMPOTENT.contains(&"chat_launch") && IDEMPOTENT.contains(&"chat_send") && IDEMPOTENT.contains(&"chat_interrupt") && IDEMPOTENT.contains(&"chat_update"));
        drop_chat(&a);
    }

    /// `call_tool` on another thread, given at most 5 s (a replay stuck "running" would block for ever).
    fn run_within_5s(scope: &keys::Scope, name: &'static str, args: Value) -> Result<Value, (i64, String)> {
        let (tx, rx) = std::sync::mpsc::channel();
        let scope = scope.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run(&scope, name, args));
        });
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the call never returned")
    }

    #[test]
    fn a_panic_outside_the_handler_releases_the_replay() {
        let a = test_chat("claude");
        let scope = scope_for(&a, "ns-9");
        let args = json!({"clientRequestId": "boom", "tag": a.id});
        assert_eq!(run_within_5s(&scope, "test_count_badlabels", args.clone()), Ok(crash_result()), "a panic in the labels is an internal error");
        assert_eq!(run_within_5s(&scope, "test_count_badlabels", args), Ok(crash_result()), "the retry runs again instead of waiting for ever");
        drop_chat(&a);
    }

    #[test]
    fn stale_running_replays_are_pruned() {
        let key: ReplayKey = ("ns-10".into(), "test_count".into(), "stale".into());
        mark_running_for_test(&key, std::time::Instant::now().checked_sub(REPLAY_FOR + std::time::Duration::from_secs(1)).unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let k = key.clone();
        std::thread::spawn(move || {
            let _ = tx.send(replay_begin(&k, &AtomicBool::new(false)));
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).expect("blocked on a stale entry"), None, "runs as the first call");
        replay_end(&key, None);
    }

    #[test]
    fn a_retry_waiting_for_the_first_call_stops_when_it_is_cancelled() {
        let key: ReplayKey = ("ns-12".into(), "test_count".into(), "waits".into());
        mark_running_for_test(&key, std::time::Instant::now());
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (k, c) = (key.clone(), cancelled.clone());
        std::thread::spawn(move || {
            let _ = tx.send(replay_begin(&k, &c));
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "it waits for the first call");
        cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("a cancelled wait ends").unwrap();
        assert!(got["content"][0]["text"].as_str().unwrap().contains("\"cancelled\""), "{got}");
        replay_end(&key, None);
    }

    #[test]
    fn access_refusals_are_not_replayed() {
        let a = test_chat("claude");
        let scope = scope_for(&a, "ns-11");
        let args = json!({"clientRequestId": "later", "tag": a.id});
        let refused = run(&scope, "test_count", args.clone()).unwrap();
        assert!(refused["content"][0]["text"].as_str().unwrap().contains("parent_not_active"));
        a.set_running_for_test(true);
        let ran = run(&scope, "test_count", args).unwrap();
        assert_eq!(ran["isError"], false, "a retry from a live turn runs: {ran}");
        drop_chat(&a);
    }

    #[test]
    fn writes_check_the_live_caller_before_the_handler() {
        let a = test_chat("claude");
        let before = WROTE.load(std::sync::atomic::Ordering::SeqCst);
        let got = run(&scope_for(&a, "ns-8"), "test_write", json!({})).unwrap();
        assert_eq!(got, fail_result(&fail("parent_not_active", "The calling AI no longer owns an active chat run.")));
        assert_eq!(WROTE.load(std::sync::atomic::Ordering::SeqCst), before, "handler not run");
        a.set_running_for_test(true);
        assert_eq!(run(&scope_for(&a, "ns-8"), "test_write", json!({})).unwrap()["isError"], false);
        drop_chat(&a);
    }

    #[test]
    fn uuids_are_version_4() {
        let u = uuid_v4();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        assert!(matches!(&u[19..20], "8" | "9" | "a" | "b"));
    }
}
