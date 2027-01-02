//! Codex App Server (`codex app-server --stdio`) JSON-RPC 2.0 protocol layer over `live::Live`.
//!
//! Keeps one Codex process warm per chat, streams text/reasoning/tool notifications in real time,
//! supports clean `turn/interrupt`, and delivers true mid-turn steering via `turn/steer` (with automatic
//! recovery of any steer that races with `turn/completed`).

use crate::prelude::*;
use crate::acp::rpc_req;
use crate::{
    acp::Host,
    antigravity::{Out, pictures_in},
    live::{Live, is_picture_tool, push_tool_out},
};

const INIT_WAIT: Duration = secs(30);
const THREAD_WAIT: Duration = secs(30);
const POLL_SLICE: Duration = millis(100);
const STEER_DRAIN_WAIT: Duration = millis(150);

/// Cumulative token totals reported by `thread/tokenUsage/updated` (`tokenUsage.total`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Totals {
    input: u64,
    output: u64,
    reasoning: u64,
    cached: u64,
    cache_write: u64,
}

impl Totals {
    fn from_value(v: &Value) -> Option<Self> {
        if !v.is_object() {
            return None;
        }
        let n = |k: &str| v.uint(k);
        Some(Self {
            input: n("inputTokens"),
            output: n("outputTokens"),
            reasoning: n("reasoningOutputTokens"),
            cached: n("cachedInputTokens"),
            cache_write: n("cacheWriteInputTokens"),
        })
    }

    fn delta_since(&self, prev: &Totals) -> crate::usage::Turn {
        let raw_in = self.input.saturating_sub(prev.input);
        let cached = self.cached.saturating_sub(prev.cached);
        let cache_write = self.cache_write.saturating_sub(prev.cache_write);
        let out = self.output.saturating_sub(prev.output);
        let reasoning = self.reasoning.saturating_sub(prev.reasoning);
        crate::usage::Turn {
            input: raw_in.saturating_sub(cached),
            output: out.saturating_add(reasoning),
            cache_read: cached,
            cache_write,
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Session {
    initialized: bool,
    thread_id: Option<String>,
    /// the thread was opened ahead: the chat has yet to hear of it
    unsaid: bool,
    active_turn_id: Option<String>,
    prev_totals: Totals,
    in_flight_steers: HashMap<u32, String>,
    rejected_steers: Vec<String>,
}

/// Per-`Live` state stored on `live.set_state(...)` so concurrent `turn/steer` and `turn/interrupt` calls
/// can target the active `(threadId, turnId)` safely.
#[derive(Default)]
pub struct CodexState {
    inner: Mutex<Session>,
}

#[cfg(test)]
impl CodexState {
    pub fn set_active_for_test(&self, thread_id: &str, turn_id: &str) {
        let mut g = lock(&self.inner);
        g.initialized = true;
        g.thread_id = Some(thread_id.to_string());
        g.active_turn_id = Some(turn_id.to_string());
    }
}

/// Parameters for one kept Codex turn.
#[derive(Clone, Debug)]
pub struct Spec {
    pub workspace: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub codex_home: Option<PathBuf>,
    /// a project's manager's: it reads and writes nothing itself (`manager::lock`)
    pub manager: bool,
}

/// Outcome of one kept Codex turn.
#[derive(Debug, Default)]
pub struct End {
    /// True if the kept process closed or hit an unrecoverable transport/protocol error and must not be reused.
    pub ended: bool,
    /// True if the turn never began and should fall back to `codex exec` without counting against `live_fails`.
    pub unfit: bool,
    /// Steered messages that Codex rejected (or never acked before `turn/completed`) and must be re-queued.
    pub rejected_steers: Vec<String>,
}

/// True when an unexpected line arrives while the process is idle between turns.
pub fn stray(line: &[u8]) -> bool {
    serde_json::from_slice::<Value>(line).is_ok_and(|e| e["method"] == "turn/started")
}

fn user_input(text: &str, images: &[PathBuf]) -> Value {
    let mut items = Vec::with_capacity(1 + images.len());
    items.push(json!({"type": "text", "text": text}));
    for img in images {
        items.push(json!({"type": "localImage", "path": img.shown()}));
    }
    Value::Array(items)
}

fn state_of(live: &Arc<Live>) -> Arc<CodexState> {
    if let Some(s) = live.state().and_then(|s| s.downcast::<CodexState>().ok()) {
        return s;
    }
    let s = Arc::new(CodexState::default());
    live.set_state(s.clone());
    s
}

/// The state of a kept Codex process with the thread and the turn it is in, while it is in one.
fn active(live: &Arc<Live>) -> Option<(Arc<CodexState>, String, String)> {
    let state = live.state().filter(|_| !live.exited())?.downcast::<CodexState>().ok()?;
    let (thread, turn) = {
        let g = lock(&state.inner);
        (g.thread_id.clone()?, g.active_turn_id.clone()?)
    };
    Some((state, thread, turn))
}

/// Sends a native `turn/steer` JSON-RPC request to the active turn of a kept Codex process.
///
/// Returns `true` if the steer was written to stdin for the active `(threadId, turnId)`. If Codex later
/// rejects it (e.g. racing with `turn/completed`), the turn loop returns it in `End::rejected_steers`.
pub fn steer(live: &Arc<Live>, text: &str) -> bool {
    let Some((state, thread_id, turn_id)) = active(live) else { return false };
    let id = live.next_request();
    {
        let mut g = lock(&state.inner);
        if g.active_turn_id.as_deref() != Some(turn_id.as_str()) {
            return false;
        }
        g.in_flight_steers.insert(id, text.to_string());
    }
    let req = rpc_req(
        id,
        "turn/steer",
        json!({
            "threadId": thread_id,
            "expectedTurnId": turn_id,
            "input": user_input(text, &[]),
        }),
    );
    if live.write(&req).is_err() {
        lock(&state.inner).in_flight_steers.remove(&id);
        return false;
    }
    true
}

/// Sends a clean `turn/interrupt` for the active turn without killing the kept Codex process.
pub fn interrupt(live: &Arc<Live>) -> bool {
    let Some((_, thread_id, turn_id)) = active(live) else { return false };
    let id = live.next_request();
    live.write(&rpc_req(id, "turn/interrupt", json!({"threadId": thread_id, "turnId": turn_id}))).is_ok()
}

/// Handles any unexpected server-initiated JSON-RPC request so `codex app-server` never deadlocks waiting for a reply.
fn reply_server_request(live: &Live, msg: &Value, manager: bool) {
    let Some(id) = msg.get("id").filter(|v| !v.is_null()) else { return };
    let method = msg.text("method");
    let reply = match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"decision": if manager { "decline" } else { "accept" }}})
        }
        "item/tool/requestUserInput" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"answers": {}}})
        }
        "mcpServer/elicitation/request" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"action": "decline"}})
        }
        "item/permissions/requestApproval" => {
            json!({"jsonrpc": "2.0", "id": id, "result": {"permissions": {}, "scope": "turn"}})
        }
        _ => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("Unsupported server request: {method}")}})
        }
    };
    let _ = live.write(&reply);
}

enum CallErr {
    /// It answered with an error.
    Rpc,
    Closed,
    Stopped,
    Timeout,
}

fn rpc_call(
    live: &Live,
    rx: &mpsc::Receiver<crate::live::Line>,
    host: &mut dyn Host,
    method: &str,
    params: Value,
    timeout: Duration,
    manager: bool,
) -> Result<Value, CallErr> {
    let id = live.next_request();
    if live.write(&rpc_req(id, method, params)).is_err() {
        return Err(CallErr::Closed);
    }
    let deadline = Instant::now() + timeout;
    loop {
        if host.stopped() {
            return Err(CallErr::Stopped);
        }
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            return Err(CallErr::Timeout);
        };
        match rx.recv_timeout(rem.min(POLL_SLICE)) {
            Ok(Some(raw)) => {
                let Ok(msg) = serde_json::from_slice::<Value>(&raw) else { continue };
                if msg.get("id").and_then(Value::as_u64) == Some(id as u64) && msg.get("method").is_none() {
                    if msg.get("error").is_some_and(|v| !v.is_null()) {
                        return Err(CallErr::Rpc);
                    }
                    return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                }
                if msg.get("id").is_some_and(|v| !v.is_null()) && msg.get("method").is_some() {
                    reply_server_request(live, &msg, manager);
                }
            }
            Ok(None) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(CallErr::Closed),
        }
    }
}

/// Translates `codex app-server` v2 notifications for one turn into `Out` events.
#[derive(Default)]
pub struct StreamTurn {
    shown_tools: HashSet<String>,
    open_tools: HashSet<String>,
    long_tools: HashSet<String>,
    streamed_text: HashMap<String, String>,
    streamed_reasoning: HashSet<String>,
    latest_totals: Option<Totals>,
    last_error: Option<String>,
}

impl StreamTurn {
    pub fn open_count(&self) -> usize {
        self.open_tools.len()
    }

    pub fn has_long_tool(&self) -> bool {
        !self.long_tools.is_empty()
    }

    fn flush_leftover_text(&mut self, out: &mut Vec<Out>) {
        let rest: Vec<(String, String)> = self.streamed_text.drain().collect();
        for (_, text) in rest {
            let trimmed = text.trim_end();
            if !trimmed.trim().is_empty() {
                out.push(Out::Text(trimmed.to_string()));
            }
        }
    }

    /// Processes one JSON-RPC notification `(method, params)`. Returns `(outs, turn_completed)`.
    fn feed(&mut self, method: &str, params: &Value, prev_totals: &mut Totals) -> (Vec<Out>, bool) {
        let mut out = Vec::new();
        match method {
            "item/agentMessage/delta" => {
                if let Some(delta) = params.str("delta").nonempty() {
                    let id = params.text("itemId").to_string();
                    self.streamed_text.entry(id).or_default().push_str(delta);
                    out.push(Out::TextDelta(delta.to_string()));
                }
            }
            "item/reasoning/summaryPartAdded" => {
                let id = params.text("itemId");
                let idx = params.uint("summaryIndex");
                if idx > 0 && self.streamed_reasoning.contains(id) {
                    out.push(Out::ThinkingDelta("\n\n".to_string()));
                }
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                if let Some(delta) = params.str("delta").nonempty() {
                    let id = params.text("itemId").to_string();
                    self.streamed_reasoning.insert(id);
                    out.push(Out::ThinkingDelta(delta.to_string()));
                }
            }
            "item/started" | "item/completed" => {
                let done = method == "item/completed";
                let item = &params["item"];
                let id = item.text("id").to_string();
                let kind = item.text("type");
                if done {
                    self.open_tools.remove(&id);
                    self.long_tools.remove(&id);
                }
                let mut tool_args: Option<Value> = None;
                let tool = match kind {
                    "agentMessage" if done => {
                        let fallback = self.streamed_text.remove(&id).unwrap_or_default();
                        let text = item.str("text").nonblank().unwrap_or(&fallback);
                        if !text.trim().is_empty() {
                            out.push(Out::Text(text.trim_end().to_string()));
                        }
                        None
                    }
                    "reasoning" if done => {
                        if !self.streamed_reasoning.contains(&id) {
                            let joined = item["summary"]
                                .as_array()
                                .or_else(|| item["content"].as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|s| s.as_str().or_else(|| s.str("text")))
                                        .joined("\n")
                                })
                                .unwrap_or_default();
                            if !joined.trim().is_empty() {
                                out.push(Out::Thinking(joined.trim_end().to_string()));
                            }
                        }
                        None
                    }
                    "imageGeneration" if done => {
                        if let Some(p) = item.str("savedPath").nonblank() {
                            out.push(Out::Pictures(vec![p.to_string()]));
                        }
                        None
                    }
                    "mcpToolCall" => {
                        let tname = item.str("tool").or(item.str("name")).unwrap_or("a tool");
                        let server = item.text("server");
                        if matches!(server, "fridae" | "fridae-direct") {
                            if !done {
                                self.open_tools.insert(id.clone());
                                if paths::waits_long(tname) {
                                    self.long_tools.insert(id.clone());
                                }
                            }
                            if self.shown_tools.insert(id) {
                                out.push(Out::Tool(format!("{server}.{tname}")));
                            }
                            return (out, false);
                        }
                        if item["arguments"].as_object().is_some_and(|o| !o.is_empty()) {
                            tool_args = Some(item["arguments"].clone());
                        }
                        if done && is_picture_tool(tname) {
                            let pictures = pictures_in(&item["result"].to_string());
                            if !pictures.is_empty() {
                                out.push(Out::Pictures(pictures));
                            }
                        }
                        Some(tname.to_string())
                    }
                    "contextCompaction" => {
                        out.push(Out::Compaction { state: if done { "done" } else { "running" }, error: None });
                        None
                    }
                    kind => crate::codex::own_tool(kind, item).map(|(name, args)| {
                        tool_args = args;
                        name.to_string()
                    }),
                };
                if let Some(name) = tool {
                    if !done {
                        self.open_tools.insert(id.clone());
                        if paths::waits_long(&name) {
                            self.long_tools.insert(id.clone());
                        }
                    }
                    if self.shown_tools.insert(id) {
                        push_tool_out(&mut out, name, tool_args);
                    }
                }
            }
            "thread/tokenUsage/updated" => {
                let tu = &params["tokenUsage"];
                if let Some(tot) = Totals::from_value(&tu["total"]) {
                    self.latest_totals = Some(tot);
                }
                let last = &tu["last"];
                let used = last["totalTokens"].as_u64().filter(|n| *n > 0).unwrap_or_else(|| {
                    last.uint("inputTokens").saturating_add(last.uint("outputTokens"))
                });
                if used > 0 {
                    let max = tu["modelContextWindow"].as_u64().filter(|n| *n > 0);
                    out.push(Out::Context { used, max });
                }
            }
            "error" => {
                if params["willRetry"].as_bool() != Some(true)
                    && let Some(msg) = params["error"].str("message").nonempty()
                {
                    self.last_error = Some(msg.to_string());
                }
            }
            "turn/completed" => {
                self.flush_leftover_text(&mut out);
                if let Some(tot) = self.latest_totals.take() {
                    let delta = tot.delta_since(prev_totals);
                    *prev_totals = tot;
                    if delta.total() > 0 {
                        out.push(Out::Usage(delta));
                    }
                }
                let status = params["turn"].str("status").unwrap_or("completed");
                if status == "failed" {
                    let why = params["turn"]["error"].str("message")
                        .nonempty()
                        .owned()
                        .or_else(|| self.last_error.take())
                        .unwrap_or_else(|| "ChatGPT stopped with an error.".to_string());
                    out.push(Out::Failed(why));
                }
                out.push(Out::Finished);
                return (out, true);
            }
            _ => {}
        }
        (out, false)
    }
}

/// Runs one turn on a kept `codex app-server --stdio` process.
pub fn turn(live: &Arc<Live>, spec: &Spec, resume: Option<&str>, text: &str, fresh_handover: Option<&dyn Fn() -> String>, images: &[PathBuf], host: &mut dyn Host) -> End {
    run(live, spec, resume, Some(text), fresh_handover, images, host)
}

/// Opens the thread that the next turn goes on in, with its tools, before its message is there.
pub fn open(live: &Arc<Live>, spec: &Spec, resume: Option<&str>) -> bool { !run(live, spec, resume, None, None, &[], &mut crate::acp::Unheard).ended }

/// One turn; without a `text` only what comes before it.
fn run(live: &Arc<Live>, spec: &Spec, resume: Option<&str>, text: Option<&str>, fresh_handover: Option<&dyn Fn() -> String>, images: &[PathBuf], host: &mut dyn Host) -> End {
    let state = state_of(live);
    let rx = live.lines();

    // 1. Initialize once per process
    let initialized = lock(&state.inner).initialized;
    if !initialized {
        let init_params = json!({
            "clientInfo": {"name": "fridae", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true},
        });
        match rpc_call(live, &rx, host, "initialize", init_params, INIT_WAIT, spec.manager) {
            Ok(_) => {
                if live.write(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}})).is_err() {
                    return End { ended: true, ..Default::default() };
                }
                lock(&state.inner).initialized = true;
            }
            Err(CallErr::Stopped) => return End { ended: true, ..Default::default() },
            Err(_) => return End { ended: true, ..Default::default() },
        }
    }

    // 2. Start or resume thread once per process
    let mut prompt_text = text.unwrap_or("").to_string();
    let (existing_thread, unsaid) = { let mut g = lock(&state.inner); (g.thread_id.clone(), text.is_some() && mem::take(&mut g.unsaid)) };
    let thread_id = match existing_thread {
        Some(tid) => {
            if unsaid { host.out(Out::Conversation(tid.clone())); }
            tid
        }
        None => {
            let mut open = |old: Option<&str>| {
                let mut params = json!({"cwd": spec.workspace.shown(), "approvalPolicy": "never", "sandbox": if spec.manager { "read-only" } else { "danger-full-access" }});
                if let Some(id) = old { params["threadId"] = json!(id); }
                if let Some(m) = &spec.model { params["model"] = json!(m); }
                rpc_call(live, &rx, host, if old.is_some() { "thread/resume" } else { "thread/start" }, params, THREAD_WAIT, spec.manager)
                    .map(|res| res["thread"].str("id").nonempty().or(old).owned())
            };
            let mut thread = None;
            if let Some(sid) = resume.nonempty() {
                match open(Some(sid)) {
                    Ok(id) => thread = id,
                    // Thread missing or incompatible on disk — start a fresh thread with handover context.
                    Err(CallErr::Rpc) if text.is_none() => return End { ended: true, ..Default::default() },
                    Err(CallErr::Rpc) => if let Some(h) = fresh_handover { prompt_text = h(); }
                    Err(_) => return End { ended: true, ..Default::default() },
                }
            }
            let Some(tid) = thread.or_else(|| open(None).ok().flatten()) else { return End { ended: true, ..Default::default() } };
            {
                let mut g = lock(&state.inner);
                g.thread_id = Some(tid.clone());
                g.prev_totals = Totals::default();
                g.unsaid = text.is_none();
            }
            host.out(Out::Conversation(tid.clone()));
            tid
        }
    };

    if text.is_none() { return End::default(); }

    // 3. Wire clean turn/interrupt stopper and send turn/start
    {
        let l = Arc::downgrade(live);
        live.set_stopper(Box::new(move || l.upgrade().is_some_and(|live| interrupt(&live))));
    }
    {
        let mut g = lock(&state.inner);
        g.active_turn_id = None;
        g.in_flight_steers.clear();
        g.rejected_steers.clear();
    }

    let mut turn_params = json!({
        "threadId": thread_id,
        "input": user_input(&prompt_text, images),
        "approvalPolicy": "never",
        "sandboxPolicy": {"type": if spec.manager { "readOnly" } else { "dangerFullAccess" }},
    });
    if let Some(m) = &spec.model {
        turn_params["model"] = json!(m);
    }
    if let Some(e) = &spec.effort {
        turn_params["effort"] = json!(e);
    }
    let start_req_id = live.next_request();
    let started = paths::now_secs();
    host.submitting();
    if live.write(&rpc_req(start_req_id, "turn/start", turn_params)).is_err() {
        return End { ended: true, ..Default::default() };
    }

    host.out(Out::Model("ChatGPT".to_string()));
    let mut active_model = spec.model.clone();
    let mut stream = StreamTurn::default();
    let mut activity = host.guarded().then(crate::cli_bot::progress::Activity::default);
    let mut active_turn: Option<String> = None;
    let begun = |turn: &Value, host: &mut dyn Host, active_turn: &mut Option<String>| {
        if let Some(tid) = turn.str("id").nonempty() {
            *active_turn = Some(tid.to_string());
            lock(&state.inner).active_turn_id = Some(tid.to_string());
        }
        host.began();
        host.heard();
        host.taken();
    };
    let mut prev_totals = lock(&state.inner).prev_totals;
    let mut ended = false;
    let mut completed = false;

    loop {
        match rx.recv_timeout(POLL_SLICE) {
            Ok(Some(raw)) => {
                let Ok(msg) = serde_json::from_slice::<Value>(&raw) else { continue };
                let msg_id = msg.get("id").and_then(Value::as_u64);
                let method = msg.str("method");

                // Server-initiated JSON-RPC request (has both id and method)
                if msg.get("id").is_some_and(|v| !v.is_null()) && method.is_some() {
                    reply_server_request(live, &msg, spec.manager);
                    continue;
                }

                // Response to our turn/start request
                if msg_id == Some(start_req_id as u64) && method.is_none() {
                    if let Some(err) = msg.get("error").filter(|v| !v.is_null()) {
                        let why = err.str("message").unwrap_or("ChatGPT could not start this turn.").to_string();
                        host.heard();
                        host.out(Out::Failed(why));
                        host.out(Out::Finished);
                        completed = true;
                        break;
                    }
                    begun(&msg["result"]["turn"], host, &mut active_turn);
                    continue;
                }

                // Response to an in-flight turn/steer (or turn/interrupt) request
                if let Some(rid) = msg_id.filter(|_| method.is_none()) {
                    let rid32 = rid as u32;
                    let mut g = lock(&state.inner);
                    if let Some(steered_text) = g.in_flight_steers.remove(&rid32)
                        && msg.get("error").is_some_and(|v| !v.is_null())
                    {
                        g.rejected_steers.push(steered_text);
                    }
                    continue;
                }

                // Notification
                let Some(method) = method else { continue };
                let params = &msg["params"];
                // Native helpers share this process. Filter before a child's turn/started
                // can replace the lead's steer target or its completion can end our turn.
                if params.str("threadId").is_some_and(|id| id != thread_id) {
                    continue;
                }
                if activity.is_some() && let (Some(active), Some(id)) = (active_turn.as_deref(), params.str("turnId")) && id != active {
                    continue;
                }
                if method == "turn/started" {
                    begun(&params["turn"], host, &mut active_turn);
                    continue;
                }
                if method == "turn/completed"
                    && let Some(done_tid) = params["turn"].str("id").nonempty()
                    && let Some(cur) = active_turn.as_deref()
                    && done_tid != cur
                {
                    continue;
                }
                if matches!(method, "item/commandExecution/outputDelta" | "item/fileChange/outputDelta" | "item/mcpToolCall/progress") {
                    host.heard();
                    if activity.as_mut().is_none_or(|clock| clock.native("chatgpt", &msg)) {
                        host.activity(stream.has_long_tool(), stream.open_count() > 0);
                    }
                    continue;
                }
                if method == "model/rerouted"
                    && params["threadId"] == thread_id.as_str()
                    && let Some(id) = active_turn.as_deref()
                    && params["turnId"] == id
                    && let Some(model) = params.str("toModel").filter(|m| crate::expert_ai::model_id_ok(m))
                {
                    active_model = Some(model.to_string());
                    host.out(Out::Model(model.into()));
                }
                if method == "turn/completed"
                    && let Some(id) = params["turn"].str("id")
                    && let Some(model) = crate::codex::model_used(&thread_id, started, Some(id), spec.codex_home.as_deref())
                {
                    active_model = Some(model.clone());
                    host.out(Out::Model(model));
                }
                let (outs, is_done) = stream.feed(method, params, &mut prev_totals);
                // Completion can close a tool without producing any visible output.
                let advances = activity.as_mut().map_or(!outs.is_empty(), |clock| clock.native("chatgpt", &msg));
                if !outs.is_empty() {
                    host.heard();
                    for o in outs {
                        let o = match o {
                            Out::Usage(u) => Out::Usage(u.with_model(active_model.clone())),
                            other => other,
                        };
                        host.out(o);
                    }
                }
                if advances {
                    host.activity(stream.has_long_tool(), stream.open_count() > 0);
                }
                if is_done {
                    completed = true;
                    break;
                }
            }
            Ok(None) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if host.stopped() && active_turn.is_none() {
                    ended = true;
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                ended = true;
                break;
            }
        }
    }

    // Clear active turn so late steers don't target a finished turn, and drain any pending steer acks/errors.
    lock(&state.inner).active_turn_id = None;
    lock(&state.inner).prev_totals = prev_totals;

    if completed && !ended && !lock(&state.inner).in_flight_steers.is_empty() {
        let until = Instant::now() + STEER_DRAIN_WAIT;
        while !lock(&state.inner).in_flight_steers.is_empty() {
            let Some(rem) = until.checked_duration_since(Instant::now()) else { break };
            match rx.recv_timeout(rem) {
                Ok(Some(raw)) => {
                    let Ok(msg) = serde_json::from_slice::<Value>(&raw) else { continue };
                    if msg.get("method").is_none()
                        && let Some(rid) = msg.get("id").and_then(Value::as_u64)
                    {
                        let mut g = lock(&state.inner);
                        if let Some(steered_text) = g.in_flight_steers.remove(&(rid as u32))
                            && msg.get("error").is_some_and(|v| !v.is_null())
                        {
                            g.rejected_steers.push(steered_text);
                        }
                    }
                }
                Ok(None) => continue,
                Err(_) => break,
            }
        }
    }

    let rejected_steers = {
        let mut g = lock(&state.inner);
        let mut out = mem::take(&mut g.rejected_steers);
        // Any steer that still got no response before disconnect/timeout is also recovered so it is never lost.
        let mut leftover: Vec<(u32, String)> = g.in_flight_steers.drain().collect();
        leftover.sort_by_key(|(id, _)| *id);
        out.extend(leftover.into_iter().map(|(_, t)| t));
        out
    };

    End { ended, unfit: false, rejected_steers }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[derive(Default)]
    struct RecHost {
        outs: Vec<Out>,
        heard: bool,
        taken: bool,
        stopped: bool,
        guarded: bool,
        progress: Vec<bool>,
    }

    impl Host for RecHost {
        fn out(&mut self, out: Out) { self.outs.push(out); }
        fn heard(&mut self) { self.heard = true; }
        fn taken(&mut self) { self.taken = true; }
        fn guarded(&self) -> bool { self.guarded }
        fn activity(&mut self, _long_tool: bool, tool_open: bool) { self.progress.push(tool_open); }
        fn began(&mut self) {}
        fn end(&mut self) {}
        fn stopped(&mut self) -> bool { self.stopped }
        fn note(&mut self, _text: &str) {}
    }

    #[test]
    fn stream_turn_handles_deltas_tools_usage_and_completion() {
        let mut st = StreamTurn::default();
        let mut prev = Totals::default();

        // Reasoning summary streaming
        let (o1, done) = st.feed("item/reasoning/summaryTextDelta", &json!({"itemId": "r1", "delta": "Checking files"}), &mut prev);
        assert!(!done);
        assert!(matches!(o1.as_slice(), [Out::ThinkingDelta(t)] if t == "Checking files"));
        let (o2, _) = st.feed("item/reasoning/summaryPartAdded", &json!({"itemId": "r1", "summaryIndex": 1}), &mut prev);
        assert!(matches!(o2.as_slice(), [Out::ThinkingDelta(t)] if t == "\n\n"));
        let (o3, _) = st.feed("item/completed", &json!({"item": {"id": "r1", "type": "reasoning", "summary": ["Checking files"]}}), &mut prev);
        assert!(o3.is_empty(), "already streamed reasoning must not emit duplicate Thinking");

        // Command tool start/complete
        let (t1, _) = st.feed("item/started", &json!({"item": {"id": "c1", "type": "commandExecution", "command": "ls -la"}}), &mut prev);
        assert_eq!(st.open_count(), 1);
        assert!(matches!(t1.as_slice(), [Out::ToolArgs(n, a)] if n == "run_command" && a["command"] == "ls -la"));
        let (t2, _) = st.feed("item/completed", &json!({"item": {"id": "c1", "type": "commandExecution", "command": "ls -la"}}), &mut prev);
        assert!(t2.is_empty(), "same tool id shown only once");
        assert_eq!(st.open_count(), 0);

        // Agent message delta + commit
        let (d1, _) = st.feed("item/agentMessage/delta", &json!({"itemId": "m1", "delta": "Hello "}), &mut prev);
        let (d2, _) = st.feed("item/agentMessage/delta", &json!({"itemId": "m1", "delta": "world"}), &mut prev);
        assert!(matches!(d1.as_slice(), [Out::TextDelta(t)] if t == "Hello "));
        assert!(matches!(d2.as_slice(), [Out::TextDelta(t)] if t == "world"));
        let (m1, _) = st.feed("item/completed", &json!({"item": {"id": "m1", "type": "agentMessage", "text": "Hello world"}}), &mut prev);
        assert!(matches!(m1.as_slice(), [Out::Text(t)] if t == "Hello world"));

        // Token usage + context
        let (u1, _) = st.feed(
            "thread/tokenUsage/updated",
            &json!({"tokenUsage": {
                "total": {"inputTokens": 300, "cachedInputTokens": 60, "outputTokens": 50, "reasoningOutputTokens": 10},
                "last": {"totalTokens": 230, "inputTokens": 200, "outputTokens": 30},
                "modelContextWindow": 258400
            }}),
            &mut prev,
        );
        assert!(matches!(u1.as_slice(), [Out::Context { used: 230, max: Some(258400) }]));

        // Turn completed emits delta usage + Finished
        let (fin, done) = st.feed("turn/completed", &json!({"turn": {"id": "t1", "status": "completed"}}), &mut prev);
        assert!(done);
        assert!(fin.iter().any(|o| matches!(o, Out::Usage(u) if u.input == 240 && u.cache_read == 60 && u.output == 60)));
        assert!(fin.iter().any(|o| matches!(o, Out::Finished)));
        assert_eq!(prev.input, 300);

        // Turn 2 delta subtracts Turn 1 totals
        let mut st2 = StreamTurn::default();
        st2.feed(
            "thread/tokenUsage/updated",
            &json!({"tokenUsage": {
                "total": {"inputTokens": 450, "cachedInputTokens": 100, "outputTokens": 70, "reasoningOutputTokens": 10},
                "last": {"totalTokens": 170}
            }}),
            &mut prev,
        );
        let (fin2, done2) = st2.feed("turn/completed", &json!({"turn": {"id": "t2", "status": "completed"}}), &mut prev);
        assert!(done2);
        assert!(fin2.iter().any(|o| matches!(o, Out::Usage(u) if u.input == 110 && u.cache_read == 40 && u.output == 20)));
    }

    #[cfg(unix)]
    #[test]
    fn idle_codex_goal_start_terminates_the_kept_process_before_reuse() {
        // Reproduce the old lifecycle with a controlled gap after turn/completed.
        // The reader schedules cleanup before forwarding the unsolicited start.
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"
            read -r first
            echo '{"method":"turn/completed","params":{"turn":{"id":"first"}}}'
            read -r release
            echo '{"method":"turn/started","params":{"turn":{"id":"goal"}}}'
            read -r wait
        "#]);
        paths::own_group(&mut cmd);
        let live = Live::start_as(cmd, "k".into(), "chatgpt", stray).unwrap();
        let wait = Duration::from_secs(8);
        live.set_in_turn(true);
        live.write(&json!({"method":"turn/start"})).unwrap();
        live.lines().recv_timeout(wait).unwrap();
        live.set_in_turn(false);
        live.write(&json!({"release":true})).unwrap();
        live.lines().recv_timeout(wait).unwrap();
        assert!(live.strayed());
        live.set_in_turn(true); // Fridae reusing the process cannot undo the pending termination.
        assert!(paths::leader_exited(live.pid, wait));
        assert_eq!(live.reap(), Some((false, -1)));
    }

    #[cfg(unix)]
    #[test]
    fn kept_server_handles_init_turn_steer_and_rejected_steer_recovery() {
        // Fake codex app-server over /bin/sh: responds to initialize, thread/start, turn/start, and turn/steer.
        let script = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      printf '{"id":%s,"result":{"userAgent":"fake"}}\n' "$id"
      ;;
    *'"method":"thread/start"'*)
      id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      printf '{"id":%s,"result":{"thread":{"id":"th-1"}}}\n' "$id"
      ;;
    *'"method":"turn/start"'*)
      # Check the wire payload, including the next selection on a reused server.
      case "$line" in *'"model":"gpt-6.3-astra"'*) ;; *) exit 1 ;; esac
      case "$line" in
        *'"turn 2"'*) case "$line" in *'"effort":"low"'*) ;; *) exit 2 ;; esac ;;
        *) case "$line" in *'"effort":"ultra"'*) ;; *) exit 3 ;; esac ;;
      esac
      id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      printf '{"id":%s,"result":{"turn":{"id":"tu-1"}}}\n' "$id"
      printf '{"method":"turn/started","params":{"threadId":"th-1","turn":{"id":"tu-1","status":"inProgress"}}}\n'
      printf '{"method":"item/started","params":{"threadId":"th-1","turnId":"tu-1","item":{"id":"cmd-1","type":"commandExecution","command":"echo wait"}}}\n'
      printf '{"method":"item/commandExecution/outputDelta","params":{"threadId":"th-1","turnId":"old","itemId":"cmd-1","delta":"stale"}}\n'
      for i in 1 2; do
        printf '{"method":"item/commandExecution/outputDelta","params":{"threadId":"th-1","turnId":"tu-1","itemId":"cmd-1","delta":"working"}}\n'
      done
      printf '{"method":"item/completed","params":{"threadId":"th-1","turnId":"tu-1","item":{"id":"cmd-1","type":"commandExecution","command":"echo wait"}}}\n'
      ;;
    *'"method":"turn/steer"'*)
      id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      case "$line" in
        *'REJECT ME'*)
          printf '{"id":%s,"error":{"code":-32000,"message":"turn already finished"}}\n' "$id"
          printf '{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"tu-1","status":"completed"}}}\n'
          ;;
        *)
          printf '{"id":%s,"result":{"turnId":"tu-1"}}\n' "$id"
          # A native helper shares this app-server, but has a different thread.
          printf '{"method":"turn/started","params":{"threadId":"child","turn":{"id":"child-turn","status":"inProgress"}}}\n'
          printf '{"method":"item/agentMessage/delta","params":{"threadId":"child","turnId":"child-turn","itemId":"child-msg","delta":"helper reply"}}\n'
          printf '{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"child-turn","status":"completed"}}}\n'
          printf '{"method":"item/agentMessage/delta","params":{"threadId":"th-1","turnId":"tu-1","itemId":"m1","delta":"steered ok"}}\n'
          printf '{"method":"item/completed","params":{"threadId":"th-1","turnId":"tu-1","item":{"id":"m1","type":"agentMessage","text":"steered ok"}}}\n'
          printf '{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"tu-1","status":"completed"}}}\n'
          ;;
      esac
      ;;
  esac
done
"#;
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        paths::own_group(&mut cmd);
        let live = Live::start_as(cmd, "k".into(), "chatgpt", stray).unwrap();
        live.set_in_turn(true);
        let mut spec = Spec { workspace: PathBuf::from("/tmp"), model: Some("gpt-6.3-astra".into()), effort: Some("ultra".into()), codex_home: None, manager: false };

        // Turn 1: steer accepted mid-turn
        let l1 = live.clone();
        let steer_thread = std::thread::spawn(move || {
            for _ in 0..80 {
                if steer(&l1, "Use blue instead") {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            false
        });
        let mut host = RecHost { guarded: true, ..Default::default() };
        let end = turn(&live, &spec, None, "hello", None, &[], &mut host);
        assert_eq!(host.progress, [true, true, false, false, false], "tool start, fresh output, silent close, message delta and message completion");
        assert!(steer_thread.join().unwrap(), "mid-turn steer succeeded");
        assert!(!end.ended && end.rejected_steers.is_empty());
        assert!(host.outs.iter().any(|o| matches!(o, Out::Conversation(id) if id == "th-1")));
        assert!(!host.outs.iter().any(|o| matches!(o, Out::Text(t) if t == "helper reply")));
        assert!(host.outs.iter().any(|o| matches!(o, Out::Text(t) if t == "steered ok")));

        // Turn 2 (warm process, no re-init): steer rejected by race -> returned in rejected_steers
        let l2 = live.clone();
        let steer_thread2 = std::thread::spawn(move || {
            for _ in 0..80 {
                if steer(&l2, "REJECT ME") {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            false
        });
        let mut host2 = RecHost::default();
        spec.effort = Some("low".into());
        let end2 = turn(&live, &spec, Some("th-1"), "turn 2", None, &[], &mut host2);
        assert!(steer_thread2.join().unwrap());
        assert!(!end2.ended);
        assert_eq!(end2.rejected_steers, ["REJECT ME"]);
        live.close();
    }
}
