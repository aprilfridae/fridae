//! Always-on headless server Director orchestration tools:
//! `director_overview`, `director_agents`, `director_jobs`, and `director_plans`.
//!
//! Strictly gated on `crate::web_ui::ENABLED_ON_THIS_BUILD` in `defs()` so desktop
//! macOS/Windows/GUI builds never expose server-only Director tools.

use serde_json::{Map, Value, json};

use super::{opt_bool, opt_choice, opt_int, opt_text, reads, text, words};
use crate::app_mcp::card::CardSpec;
use crate::app_mcp::{
    Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, empty_schema, fail, obj_schema, prop_bool, prop_enum, prop_int, prop_str, prop_str_arr, prop_str_max, tool_def, trim_opt_str,
};

const OVERVIEW_TASK_CAP: usize = 30;
const MAX_SCHEDULE_PROMPT_BYTES: usize = 32_000;
const EFFORTS: [&str; 4] = ["low", "medium", "high", "max"];
const PRE_CHECK_MODES: [&str; 2] = ["on_change", "on_nonzero"];
const WORKTREE_MODES: [&str; 3] = ["per_task", "always", "off"];
const VALID_JOB_STATES: [&str; 8] = ["queued", "claimed", "running", "verifying", "blocked", "done", "failed", "cancelled"];

fn director_access(args: &Map<String, Value>) -> Access {
    if text(args, "action") == Some("list") { Access::Reads } else { Access::WritesThreads }
}

fn check_director_writer(call: &Call, needs_full_access: bool, destructive_card: Option<CardSpec>) -> Result<access::Caller, Failure> {
    let caller = access::writing_caller(call.scope)?;
    if call.scope.subagent || caller.agent.is_subagent() {
        return Err(fail("capability_denied", "Helper and subagent chats cannot mutate Director agents, jobs, or plans."));
    }
    if needs_full_access && caller.limits.runtime != access::Runtime::FullAccess {
        return Err(fail("runtime_mode_escalation_denied", "Full auto is required for autonomous bots, shell verifiers, pre-checks, or full-auto plans."));
    }
    if let Some(card) = destructive_card {
        access::environment_gate(call, &caller, card, true)?;
    }
    Ok(caller)
}

/// Director tools exposed to MCP clients (headless Linux server builds only).
pub fn defs() -> Vec<ToolDef> {
    if crate::web_ui::ENABLED_ON_THIS_BUILD { all_defs() } else { Vec::new() }
}

/// Unconditional list of the four Director tools for unit tests on any OS.
#[cfg(test)]
pub fn defs_for_test() -> Vec<ToolDef> {
    all_defs()
}

fn all_defs() -> Vec<ToolDef> {
    vec![
        tool_def("director_overview", "Server overview", "Read a live snapshot of this server's autonomous state: always-on agents/bots, newest 30 background jobs, recurring plans/watches, and summary counts and names of enabled connections (no secrets).", empty_schema, Hints::READ, reads, labels_overview, overview),
        tool_def("director_agents", "Manage autonomous agents", "List, spawn, update, pause, resume, delete, or update memory on autonomous server agents/bots. With `action: \"spawn\"` and an optional `schedule` or `stages`, creates the bot and links a recurring/pipeline plan automatically. Before calling `action: \"spawn\"` for a new agent, interview the user with clarifying questions first so you understand exactly what they want to build (unless they explicitly told you not to ask). Its result confirms it.", schema_agents, Hints::WRITE, director_access, labels_agents, agents_tool),
        tool_def("director_jobs", "Manage background jobs", "List, enqueue, cancel, or retry durable background jobs in the server task queue. Jobs can target a specific autonomous agent/bot or run unassigned, with optional worktree isolation and verification. Its result confirms it.", schema_jobs, Hints::WRITE, director_access, labels_jobs, jobs_tool),
        tool_def("director_plans", "Manage recurring plans", "List, create, toggle (pause/resume), run immediately, or delete recurring server watches and scheduled plans. Its result confirms it.", schema_plans, Hints::WRITE, director_access, labels_plans, plans_tool),
    ]
}

// ------------------------------------------------------------------------------------------------ schemas

fn schedule_prop() -> Value {
    json!({"description": "Hermes-style schedule string ('30m', 'every 2h', 'in 15m', 'weekdays at 9am', 'every monday 9am', '0 9 * * *', ISO timestamp, 'manual') OR JSON object: {\"kind\":\"once\",\"in_minutes\":30}, {\"kind\":\"daily\",\"hour\":9,\"minute\":0,\"days\":[1,2,3,4,5]}, {\"kind\":\"interval\",\"every_minutes\":30}, {\"kind\":\"weekly\",\"day\":1,\"hour\":9,\"minute\":0}, {\"kind\":\"cron\",\"expr\":\"0 9 * * 1-5\"}, or {\"kind\":\"manual\"}."})
}

fn schema_agents() -> Value {
    obj_schema(&[
        ("action", prop_enum(&["list", "spawn", "update", "pause", "resume", "delete", "memory_set", "memory_delete", "notify"], "Operation to perform on autonomous server agents/bots (or `notify` to message the user directly on Telegram/outbound channels).")),
        ("id", prop_str("Agent id (or exact name) for update, pause, resume, delete, memory_set, memory_delete, or notify.")),
        ("name", prop_str_max(80, "Unique name of the autonomous bot (required for spawn).")),
        ("role_summary", prop_str_max(240, "Short summary of the bot's responsibilities (required for spawn).")),
        ("system_prompt", prop_str("Standing persona and rules for this autonomous bot.")),
        ("projects", prop_str_arr("Project folder paths bound to this bot.")),
        ("skills", prop_str_arr("Always-loaded skill names for this bot.")),
        ("ai", prop_str("Optional AI provider override (e.g. claude, chatgpt, gemini, opencode, cursor).")),
        ("model", prop_str("Optional model id override.")),
        ("effort", prop_enum(&EFFORTS, "Optional reasoning effort.")),
        ("worktree_mode", prop_enum(&WORKTREE_MODES, "Git worktree isolation policy (defaults to per_task).")),
        ("full_auto", prop_bool("Whether the bot runs in Full auto mode (defaults to true).")),
        ("concurrency", prop_int(1, Some(4), "Maximum concurrent tasks for this bot (1..4).")),
        ("daily_token_cap", prop_int(0, None, "Optional daily UTC token ceiling (0 = unlimited).")),
        ("max_run_minutes", prop_int(0, Some(240), "Per-task run budget in minutes (0 = unlimited).")),
        ("max_consecutive_failures", prop_int(0, Some(20), "Consecutive failures before the circuit breaker opens (0 = disabled).")),
        ("schedule", schedule_prop()),
        ("schedule_prompt", prop_str("Instructions executed on each scheduled run when spawning with `schedule`.")),
        ("stages", json!({"type": "array", "description": "Optional ordered multi-stage pipeline executed sequentially by this ONE agent (e.g. review -> fix -> review -> optimize -> release). Automatically creates a linked pipeline plan (defaults to 'manual' schedule if `schedule` is omitted)."})),
        ("pre_check", prop_str("Optional zero-token shell pre-check command attached to the spawned bot's schedule.")),
        ("pre_check_mode", prop_enum(&PRE_CHECK_MODES, "When pre_check triggers a turn: `on_change` (stdout digest changed) or `on_nonzero` (exit != 0).")),
        ("key", prop_str_max(80, "Memory notepad key for memory_set or memory_delete.")),
        ("value", prop_str("Memory notepad value for memory_set.")),
        ("message", prop_str("Direct message or reminder text to send to the user via this agent's Telegram/notification channel (for action: notify).")),
    ], &["action"])
}

fn schema_jobs() -> Value {
    obj_schema(&[
        ("action", prop_enum(&["list", "enqueue", "cancel", "retry"], "Operation to perform on background queue jobs.")),
        ("id", prop_str("Job id for cancel or retry.")),
        ("title", prop_str_max(140, "Short job title (required for enqueue).")),
        ("prompt", prop_str("Full task instructions (required for enqueue).")),
        ("agent_id", prop_str("Optional target autonomous agent id or name (for enqueue or list filter).")),
        ("project", prop_str("Optional project folder path (for enqueue or list filter).")),
        ("state", prop_enum(&VALID_JOB_STATES, "Optional state filter for list (queued, claimed, running, verifying, blocked, done, failed, cancelled).")),
        ("priority", prop_enum(&["urgent", "high", "normal", "low"], "Queue priority (defaults to normal).")),
        ("worktree", prop_bool("Run in an isolated git worktree when a git project is set.")),
        ("verify_cmd", prop_str("Optional shell verification command to run before marking the job done.")),
        ("verify_mode", prop_enum(&["none", "command", "critic", "command_then_critic"], "Verification gate mode.")),
        ("depends_on", prop_str_arr("Optional upstream job ids that must finish before this job starts.")),
    ], &["action"])
}

fn schema_plans() -> Value {
    obj_schema(&[
        ("action", prop_enum(&["list", "create", "update", "toggle", "run_now", "cancel", "delete"], "Operation to perform on recurring server plans, watches, and single-agent multi-stage pipelines.")),
        ("id", prop_str("Plan id for update, toggle, run_now, cancel, or delete.")),
        ("enabled", prop_bool("Enable or pause a plan (for create, update, or toggle).")),
        ("name", prop_str_max(120, "Plan name (required for create).")),
        ("prompt", prop_str("Instructions executed on each run (optional when `stages` or `no_agent: true` + `pre_check` is given; for `run_now`, optional one-off context).")),
        ("stages", json!({"type": "array", "description": "Ordered multi-stage pipeline executed sequentially by ONE single agent (max 16 stages): [{\"name\": \"1. Review\", \"prompt\": \"...\", \"verify_cmd\": \"cargo test\", \"max_retries\": 1, \"fresh_context\": false, \"model\": \"...\", \"effort\": \"high\", \"on_fail\": \"stop\"|\"continue\"}]."})),
        ("schedule", schedule_prop()),
        ("agent_id", prop_str("Optional target autonomous agent id or name whose standing chat runs this plan (omit to run on Director).")),
        ("project", prop_str("Optional registered project folder path.")),
        ("skills", prop_str_arr("Optional skill names attached to the plan.")),
        ("pre_check", prop_str("Optional zero-token single-line shell pre-check command (or the whole job when `no_agent: true`).")),
        ("pre_check_mode", prop_enum(&PRE_CHECK_MODES, "When pre_check triggers a turn: `on_change` or `on_nonzero`.")),
        ("no_agent", prop_bool("If true, runs `pre_check` script directly with zero LLM tokens.")),
        ("monitor_url", prop_str("Optional HTTP/HTTPS URL change-detector gate.")),
        ("context_from", prop_str_arr("Optional upstream plan ids or names to chain context from.")),
        ("worktree", prop_bool("Run edits inside an isolated git worktree.")),
        ("repeat", prop_int(1, Some(100_000), "Optional max fire count before auto-disabling.")),
        ("catch_up", prop_bool("Missed runs while offline: true = catch up once, false = skip.")),
        ("grace_minutes", prop_int(0, Some(1440), "Catch-up grace window in minutes (0 = never catch up).")),
        ("max_run_minutes", prop_int(0, Some(480), "Optional hard wall-clock cap in minutes (0 = inactivity watchdog only, default for pipelines).")),
        ("deliver", prop_str("Delivery target: 'notify', 'local', 'chat:<id>', or 'agent:<name>'.")),
        ("full_auto", prop_bool("Run in Full auto mode (defaults to true).")),
        ("notify", prop_bool("Send notifications when the plan finishes (defaults to true).")),
        ("ai", prop_str("Optional AI provider override.")),
        ("model", prop_str("Optional model id override.")),
        ("effort", prop_enum(&EFFORTS, "Optional reasoning effort.")),
    ], &["action"])
}

// ------------------------------------------------------------------------------------------------ labels

fn labels_overview(_: &Map<String, Value>) -> (Labels, Summary) {
    words("Read", "Reading", "Read", "server overview", "Read", "server overview", "server overviews")
}

fn labels_agents(args: &Map<String, Value>) -> (Labels, Summary) {
    match text(args, "action") {
        Some("list") => words("List", "Listing", "Listed", "autonomous agents", "Listed", "agent list", "agent lists"),
        Some("spawn") => words("Spawn", "Spawning", "Spawned", "an autonomous agent", "Spawned", "autonomous agent", "autonomous agents"),
        Some("update") => words("Update", "Updating", "Updated", "an autonomous agent", "Updated", "autonomous agent", "autonomous agents"),
        Some("pause") => words("Pause", "Pausing", "Paused", "an autonomous agent", "Paused", "autonomous agent", "autonomous agents"),
        Some("resume") => words("Resume", "Resuming", "Resumed", "an autonomous agent", "Resumed", "autonomous agent", "autonomous agents"),
        Some("delete") => words("Delete", "Deleting", "Deleted", "an autonomous agent", "Deleted", "autonomous agent", "autonomous agents"),
        Some("memory_set") => words("Save", "Saving", "Saved", "agent memory", "Saved", "memory entry", "memory entries"),
        Some("memory_delete") => words("Delete", "Deleting", "Deleted", "agent memory", "Deleted", "memory entry", "memory entries"),
        Some("notify") => words("Send", "Sending", "Sent", "user message", "Sent", "message", "messages"),
        _ => words("Manage", "Managing", "Managed", "autonomous agents", "Managed", "autonomous agent", "autonomous agents"),
    }
}

fn labels_jobs(args: &Map<String, Value>) -> (Labels, Summary) {
    match text(args, "action") {
        Some("list") => words("List", "Listing", "Listed", "background jobs", "Listed", "job list", "job lists"),
        Some("enqueue") => words("Queue", "Queueing", "Queued", "a background job", "Queued", "background job", "background jobs"),
        Some("cancel") => words("Cancel", "Cancelling", "Cancelled", "a background job", "Cancelled", "background job", "background jobs"),
        Some("retry") => words("Retry", "Retrying", "Retried", "a background job", "Retried", "background job", "background jobs"),
        _ => words("Manage", "Managing", "Managed", "background jobs", "Managed", "background job", "background jobs"),
    }
}

fn labels_plans(args: &Map<String, Value>) -> (Labels, Summary) {
    match text(args, "action") {
        Some("list") => words("List", "Listing", "Listed", "recurring plans", "Listed", "plan list", "plan lists"),
        Some("create") => words("Create", "Creating", "Created", "a recurring plan", "Created", "recurring plan", "recurring plans"),
        Some("toggle") => words("Toggle", "Toggling", "Toggled", "a recurring plan", "Toggled", "recurring plan", "recurring plans"),
        Some("run_now") => words("Run", "Starting", "Started", "a recurring plan", "Started", "recurring plan", "recurring plans"),
        Some("delete") => words("Delete", "Deleting", "Deleted", "a recurring plan", "Deleted", "recurring plan", "recurring plans"),
        _ => words("Manage", "Managing", "Managed", "recurring plans", "Managed", "recurring plan", "recurring plans"),
    }
}

// ------------------------------------------------------------------------------------------------ helpers

fn opt_string_list(args: &Map<String, Value>, key: &str) -> Result<Option<Vec<String>>, Failure> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|item| item.as_str().ok_or_else(|| fail("invalid_request", format!("Every entry in `{key}` must be a string."))).map(|s| s.trim().to_string()))
            .collect::<Result<Vec<_>, _>>()
            .map(|v| Some(v.into_iter().filter(|s| !s.is_empty()).collect())),
        Some(_) => Err(fail("invalid_request", format!("`{key}` must be an array of strings."))),
    }
}

fn check_opt_i64(obj: &Map<String, Value>, key: &str, lo: i64, hi: i64, err: &str) -> Result<Option<i64>, Failure> {
    match obj.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v.as_i64().filter(|n| (lo..=hi).contains(n)).map(Some).ok_or_else(|| fail("invalid_request", err)),
    }
}

/// Normalizes and strictly validates a schedule JSON object before forwarding to `routines::api_post`.
/// Accepts both `"days": [1, 2]` and singular `"day": 1` (e.g. for `weekly`), rejecting out-of-range
/// or malformed fields rather than silently coercing them.
fn normalize_schedule(raw: &Value) -> Result<Value, Failure> {
    if let Some(s) = raw.as_str() {
        let sched = crate::cron_parse::parse_schedule_str(s, crate::paths::now_secs())
            .map_err(|e| fail("invalid_request", e))?;
        return Ok(sched.to_json());
    }
    let mut normalized = raw.as_object().ok_or_else(|| fail("invalid_request", "`schedule` must be a schedule string or JSON object."))?.clone();
    let kind = match normalized.get("kind") {
        None | Some(Value::Null) => "manual".to_string(),
        Some(Value::String(s)) => {
            let k = s.trim().to_ascii_lowercase();
            if k.is_empty() { "manual".into() } else { k }
        }
        Some(_) => return Err(fail("invalid_request", "`schedule.kind` must be a string.")),
    };
    if !matches!(kind.as_str(), "interval" | "daily" | "weekly" | "cron" | "once" | "manual") {
        return Err(fail("invalid_request", format!("Unsupported schedule kind: {kind}")));
    }
    check_opt_i64(&normalized, "every_minutes", 1, 43_200, "`schedule.every_minutes` must be between 1 and 43200.")?;
    check_opt_i64(&normalized, "hour", 0, 23, "`schedule.hour` must be an integer from 0 to 23.")?;
    check_opt_i64(&normalized, "minute", 0, 59, "`schedule.minute` must be an integer from 0 to 59.")?;
    let singular_day = check_opt_i64(&normalized, "day", 0, 6, "`schedule.day` must be an integer from 0 to 6.")?;
    if let Some(v) = normalized.get("days").filter(|v| !v.is_null()) {
        let arr = v.as_array().ok_or_else(|| fail("invalid_request", "`schedule.days` must be an array of integers from 0 to 6."))?;
        if arr.iter().any(|item| !item.as_i64().is_some_and(|n| (0..=6).contains(&n))) {
            return Err(fail("invalid_request", "Every entry in `schedule.days` must be an integer from 0 to 6."));
        }
    } else if let Some(day_val) = singular_day {
        normalized.insert("days".into(), json!([day_val]));
    }
    let val = Value::Object(normalized);
    crate::routines::Schedule::from_json(&val).map_err(|e| fail("invalid_request", e))?;
    Ok(val)
}

fn opt_schedule(args: &Map<String, Value>) -> Result<Option<Value>, Failure> {
    match args.get("schedule") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(normalize_schedule(v)?)),
    }
}

fn opt_valid_model(args: &Map<String, Value>) -> Result<Option<String>, Failure> {
    let model = trim_opt_str(args, "model")?;
    if let Some(m) = &model && !crate::expert_ai::model_id_ok(m) {
        return Err(fail("invalid_request", format!("Invalid model id `{m}`.")));
    }
    Ok(model)
}

/// Resolves an agent identifier (exact id or case-insensitive name) to its canonical id.
fn resolve_agent_id(raw: &str) -> String {
    let trimmed = raw.trim();
    crate::server_agents::find_by_name_or_id(trimmed).map(|a| a.id).unwrap_or_else(|| trimmed.to_string())
}

fn find_agent_req(raw: &str) -> Result<crate::server_agents::ServerAgent, Failure> {
    crate::server_agents::find_by_name_or_id(raw).ok_or_else(|| fail("invalid_request", format!("No autonomous agent matching `{raw}`.")))
}

/// Whether an unassigned job can be picked up by any Full-auto bot (which runs it without approval).
fn any_full_auto_agent() -> bool {
    crate::server_agents::list().iter().any(|a| a.full_auto)
}

/// Whether this agent's jobs run unattended in Full auto.
fn agent_runs_full_auto(id: &str) -> bool {
    crate::server_agents::list().iter().any(|a| a.id == id && a.full_auto)
}

fn req_text<'a>(args: &'a Map<String, Value>, key: &str, msg: &str) -> Result<&'a str, Failure> {
    text(args, key).ok_or_else(|| fail("invalid_request", msg))
}

fn summarize_connection_group(hooks: &Value, key: &str) -> Value {
    let arr = hooks[key].as_array();
    let enabled_names: Vec<String> = arr
        .into_iter()
        .flatten()
        .filter(|item| item["enabled"].as_bool() == Some(true))
        .filter_map(|item| item["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
        .collect();
    json!({"total": arr.map_or(0, Vec::len), "enabled_count": enabled_names.len(), "enabled_names": enabled_names})
}

fn newest_tasks(raw: &Value, cap: usize) -> Vec<Value> {
    let Some(arr) = raw.as_array() else { return Vec::new() };
    let mut indexed: Vec<(usize, Value)> = arr.iter().cloned().enumerate().collect();
    indexed.sort_by_key(|(idx, v)| std::cmp::Reverse((v["created_at"].as_i64().unwrap_or(0), v["updated_at"].as_i64().unwrap_or(0), *idx)));
    indexed.into_iter().take(cap).map(|(_, v)| v).collect()
}

fn put_opt<T: serde::Serialize>(body: &mut Map<String, Value>, k: &str, v: Option<T>) {
    if let Some(val) = v {
        body.insert(k.to_string(), json!(val));
    }
}

fn check_ok(res: Value, fallback: &str) -> Result<Value, Failure> {
    if res["ok"] != true { Err(fail("invalid_request", res["error"].as_str().unwrap_or(fallback))) } else { Ok(res) }
}

fn post_agent_checked(body: Value, fallback: &str) -> Result<Value, Failure> {
    check_ok(crate::server_agents::handle_post(&body), fallback)
}

fn post_job_checked(body: Value, fallback: &str) -> Outcome {
    let res = check_ok(crate::task_queue::handle_post(&body), fallback)?;
    crate::task_queue::wake_dispatcher();
    crate::agents::BUS.put("tasks_changed", json!({}));
    Ok(res)
}

fn find_plan_by_id(res: &Value, id: Option<&str>) -> Value {
    res["routines"]
        .as_array()
        .and_then(|arr| match id { Some(target) => arr.iter().find(|r| r["id"].as_str() == Some(target)), None => arr.first() })
        .cloned()
        .unwrap_or(Value::Null)
}

fn put_agent_limits(args: &Map<String, Value>, body: &mut Map<String, Value>) -> Result<(), Failure> {
    for (key, lo, hi) in [("concurrency", 1, 4), ("daily_token_cap", 0, i64::MAX), ("max_run_minutes", 0, 240), ("max_consecutive_failures", 0, 20)] {
        put_opt(body, key, opt_int(args, key, lo, hi)?);
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------ handlers

fn overview(call: &Call, _args: &Map<String, Value>) -> Outcome {
    let _caller = access::read_caller(call.scope)?;
    let arr_or_empty = |v: Value| if v.is_array() { v } else { json!([]) };
    let hooks = crate::server_hooks::list_json();
    Ok(json!({
        "ok": true,
        "agents": arr_or_empty(crate::server_agents::list_json()["agents"].clone()),
        "tasks": newest_tasks(&crate::task_queue::list_json(None, None, None)["tasks"], OVERVIEW_TASK_CAP),
        "plans": arr_or_empty(crate::routines::api_get()["routines"].clone()),
        "connections": {
            "mcp_servers": summarize_connection_group(&hooks, "mcp_servers"),
            "outbound_channels": summarize_connection_group(&hooks, "outbound"),
            "inbound_webhooks": summarize_connection_group(&hooks, "inbound"),
        },
    }))
}

fn agents_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &["list", "spawn", "update", "pause", "resume", "delete", "memory_set", "memory_delete", "notify"])?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, spawn, update, pause, resume, delete, memory_set, memory_delete, or notify)."))?;
    match action.as_str() {
        "list" => { access::read_caller(call.scope)?; Ok(crate::server_agents::list_json()) }
        "spawn" => spawn_agent(call, args),
        "update" => update_agent(call, args),
        "pause" | "resume" => {
            let id = resolve_agent_id(req_text(args, "id", "Pass `id` for the target agent.")?);
            // Resuming a Full-auto bot restarts unattended execution, so it needs Full access like spawning one.
            let needs_full = action == "resume" && find_agent_req(&id).is_ok_and(|ag| ag.full_auto);
            check_director_writer(call, needs_full, None)?;
            let res = post_agent_checked(json!({"action": action, "id": id}), "Agent action failed.")?;
            crate::task_queue::wake_dispatcher();
            Ok(json!({"ok": true, "agent": res["agent"]}))
        }
        "delete" => {
            check_director_writer(call, false, None)?;
            let target = find_agent_req(req_text(args, "id", "Pass `id` for the target agent.")?)?;
            let card = CardSpec { title: "Delete autonomous agent".into(), text: format!("Permanently delete autonomous agent \"{}\" ({})?", target.name, target.id), allow: "Delete agent".into() };
            check_director_writer(call, false, Some(card))?;
            let res = post_agent_checked(json!({"action": "delete", "id": target.id}), "Could not delete agent.")?;
            crate::task_queue::wake_dispatcher();
            Ok(json!({"ok": true, "deleted_id": res["deleted_id"], "deleted_plans": res["deleted_plans"]}))
        }
        "memory_set" | "memory_delete" => {
            check_director_writer(call, false, None)?;
            let id = resolve_agent_id(req_text(args, "id", "Pass `id` for the target agent.")?);
            let key = req_text(args, "key", &format!("Pass `key` for {action}."))?;
            let (body, fallback) = if action == "memory_set" {
                let value = opt_text(args, "value")?.ok_or_else(|| fail("invalid_request", "Pass `value` for memory_set."))?;
                (json!({"action": "notepad_set", "id": id, "key": key, "value": value}), "Could not save agent memory.")
            } else {
                (json!({"action": "notepad_delete", "id": id, "key": key}), "Could not delete agent memory.")
            };
            let res = post_agent_checked(body, fallback)?;
            Ok(json!({"ok": true, "agent": res["agent"]}))
        }
        "notify" => {
            let caller = check_director_writer(call, false, None)?;
            let message = text(args, "message").or_else(|| text(args, "value")).ok_or_else(|| fail("invalid_request", "Pass `message` to notify the user."))?;
            let target_raw = trim_opt_str(args, "id")?.or_else(|| caller.agent.agent_owner());
            let (agent_id, agent_name) = if let Some(ref raw) = target_raw {
                let ag = find_agent_req(raw)?;
                (ag.id, ag.name)
            } else if let Ok(dir) = crate::server_agents::ensure_director() {
                (dir.id, dir.name)
            } else {
                (String::new(), "Fridae".to_string())
            };
            let title = trim_opt_str(args, "name")?.unwrap_or_else(|| agent_name.clone());
            let count = crate::server_hooks::send_agent_message(&agent_id, &agent_name, &title, message).map_err(|why| fail("invalid_request", why))?;
            Ok(json!({"ok": true, "delivered_channels": count, "agent_id": agent_id, "agent_name": agent_name}))
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}

fn spawn_agent(call: &Call, args: &Map<String, Value>) -> Outcome {
    let full_auto = opt_bool(args, "full_auto")?.unwrap_or(true);
    let stages_v = args.get("stages").filter(|v| !v.is_null());
    let has_schedule = args.get("schedule").is_some_and(|v| !v.is_null()) || stages_v.is_some();
    check_director_writer(call, full_auto || has_schedule, None)?;

    let name = req_text(args, "name", "Pass `name` to spawn an agent.")?;
    let role_summary = req_text(args, "role_summary", "Pass `role_summary` to spawn an agent.")?;
    let system_prompt = opt_text(args, "system_prompt")?;
    let projects = opt_string_list(args, "projects")?;
    let skills = opt_string_list(args, "skills")?;
    let ai = opt_text(args, "ai")?;
    let model = opt_valid_model(args)?;
    let effort = opt_choice(args, "effort", &EFFORTS)?;
    let worktree_mode = opt_choice(args, "worktree_mode", &WORKTREE_MODES)?.unwrap_or_else(|| "per_task".into());
    let schedule_prompt_opt = opt_text(args, "schedule_prompt")?;
    let pre_check = trim_opt_str(args, "pre_check")?;
    let pre_check_mode = opt_choice(args, "pre_check_mode", &PRE_CHECK_MODES)?;
    if let Some(sp) = &schedule_prompt_opt && sp.len() > MAX_SCHEDULE_PROMPT_BYTES {
        return Err(fail("invalid_request", format!("`schedule_prompt` can be at most {MAX_SCHEDULE_PROMPT_BYTES} bytes.")));
    }
    let norm_schedule = opt_schedule(args)?;

    let mut body = json!({"action": "create", "name": name, "role_summary": role_summary, "worktree_mode": worktree_mode, "full_auto": full_auto})
        .as_object().cloned().unwrap_or_default();
    put_opt(&mut body, "system_prompt", system_prompt.as_deref());
    put_opt(&mut body, "projects", projects.as_deref());
    put_opt(&mut body, "skills", skills.as_deref());
    put_opt(&mut body, "ai", ai.as_deref());
    put_opt(&mut body, "model", model.as_deref());
    put_opt(&mut body, "effort", effort.as_deref());
    put_agent_limits(args, &mut body)?;

    let created = post_agent_checked(Value::Object(body), "Could not spawn agent.")?;
    let agent = created["agent"].clone();
    let ag_id = agent["id"].as_str().unwrap_or("").to_string();

    if let Some(schedule) = norm_schedule.or_else(|| stages_v.map(|_| json!({"kind": "manual"}))) {
        let sys_line = system_prompt.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| format!("Persona & rules: {s}"))
            .unwrap_or_else(|| "Persona & rules: Follow your assigned role carefully.".into());
        let sched_prompt = schedule_prompt_opt.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
            .unwrap_or_else(|| format!("Run your assigned duties: {role_summary}"));
        let prompt = format!("[Autonomous Bot: {name} ({ag_id})]\nRole: {role_summary}\n{sys_line}\n\nTask:\n{sched_prompt}");
        let first_project = projects.as_ref().and_then(|ps| ps.first()).filter(|p| crate::projects::known(p.as_str())).cloned();
        let resolved_ai = agent["ai"].as_str().map(str::to_string).or(ai);

        let plan_name = if stages_v.is_some() { format!("{name} pipeline") } else { format!("{name} schedule") };
        let mut plan_body = json!({"action": "create", "name": plan_name, "agent_id": ag_id, "enabled": true, "schedule": schedule, "prompt": prompt, "full_auto": full_auto, "notify": true})
            .as_object().cloned().unwrap_or_default();
        if let Some(sv) = stages_v {
            plan_body.insert("stages".into(), sv.clone());
        }
        put_opt(&mut plan_body, "pre_check", pre_check);
        put_opt(&mut plan_body, "pre_check_mode", pre_check_mode);
        put_opt(&mut plan_body, "skills", skills);
        put_opt(&mut plan_body, "project", first_project);
        put_opt(&mut plan_body, "ai", resolved_ai);
        put_opt(&mut plan_body, "model", model);
        put_opt(&mut plan_body, "effort", effort);

        let plan_res = crate::routines::api_post(&Value::Object(plan_body));
        if plan_res["ok"] != true {
            let err = plan_res["error"].as_str().unwrap_or("Could not create linked schedule plan.");
            if !ag_id.is_empty() {
                let _ = crate::server_agents::handle_post(&json!({"action": "delete", "id": ag_id}));
            }
            crate::task_queue::wake_dispatcher();
            return Err(fail("invalid_request", format!("Could not create schedule for spawned bot: {err}")));
        }
        crate::task_queue::wake_dispatcher();
        return Ok(json!({"ok": true, "agent": agent, "plan": find_plan_by_id(&plan_res, None)}));
    }

    crate::task_queue::wake_dispatcher();
    Ok(json!({"ok": true, "agent": agent}))
}

fn update_agent(call: &Call, args: &Map<String, Value>) -> Outcome {
    let full_auto = opt_bool(args, "full_auto")?;
    let target = find_agent_req(req_text(args, "id", "Pass `id` to update an agent.")?)?;
    // Changing an already Full-auto bot (prompt, skills, projects, model…) changes unattended execution, so it needs
    // Full access even when this request does not mention `full_auto`.
    let becomes_full_auto = full_auto.unwrap_or(target.full_auto);
    check_director_writer(call, becomes_full_auto || args.get("schedule").is_some_and(|v| !v.is_null()), None)?;
    let mut body = json!({"action": "update", "id": target.id}).as_object().cloned().unwrap_or_default();
    for k in ["name", "role_summary", "system_prompt", "ai"] {
        put_opt(&mut body, k, opt_text(args, k)?);
    }
    for k in ["projects", "skills"] {
        put_opt(&mut body, k, opt_string_list(args, k)?);
    }
    if let Some(v) = opt_text(args, "model")? {
        let trimmed = v.trim();
        if !trimmed.is_empty() && !crate::expert_ai::model_id_ok(trimmed) {
            return Err(fail("invalid_request", format!("Invalid model id `{trimmed}`.")));
        }
        body.insert("model".into(), json!(trimmed));
    }
    put_opt(&mut body, "effort", opt_choice(args, "effort", &EFFORTS)?);
    put_opt(&mut body, "worktree_mode", opt_choice(args, "worktree_mode", &WORKTREE_MODES)?);
    put_opt(&mut body, "full_auto", full_auto);
    put_agent_limits(args, &mut body)?;
    let res = post_agent_checked(Value::Object(body), "Could not update agent.")?;
    crate::task_queue::wake_dispatcher();
    Ok(json!({"ok": true, "agent": res["agent"]}))
}

fn jobs_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &["list", "enqueue", "cancel", "retry"])?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, enqueue, cancel, or retry)."))?;
    match action.as_str() {
        "list" => {
            access::read_caller(call.scope)?;
            let agent_f = text(args, "agent_id").map(resolve_agent_id);
            let state_f = opt_choice(args, "state", &VALID_JOB_STATES)?;
            Ok(crate::task_queue::list_json(agent_f.as_deref(), state_f.as_deref(), text(args, "project")))
        }
        "enqueue" => {
            let verify_cmd = trim_opt_str(args, "verify_cmd")?;
            let agent_id = match trim_opt_str(args, "agent_id")? {
                Some(raw) => Some(find_agent_req(&raw)?.id),
                None => None,
            };
            // A shell verifier or a Full-auto target (or an unassigned job any Full-auto bot may claim) executes
            // without an approval card, so an Ask-me caller cannot start one.
            let needs_full = verify_cmd.is_some()
                || match &agent_id { Some(id) => agent_runs_full_auto(id), None => any_full_auto_agent() };
            check_director_writer(call, needs_full, None)?;
            let title = req_text(args, "title", "Pass `title` to enqueue a job.")?;
            let prompt = req_text(args, "prompt", "Pass `prompt` to enqueue a job.")?;
            let mut body = json!({"action": "enqueue", "title": title, "prompt": prompt}).as_object().cloned().unwrap_or_default();
            put_opt(&mut body, "agent_id", agent_id);
            put_opt(&mut body, "project", opt_text(args, "project")?);
            put_opt(&mut body, "priority", opt_choice(args, "priority", &["urgent", "high", "normal", "low"])?);
            put_opt(&mut body, "worktree", opt_bool(args, "worktree")?);
            put_opt(&mut body, "verify_cmd", verify_cmd);
            put_opt(&mut body, "verify_mode", opt_choice(args, "verify_mode", &["none", "command", "critic", "command_then_critic"])?);
            put_opt(&mut body, "depends_on", opt_string_list(args, "depends_on")?);
            post_job_checked(Value::Object(body), "Could not enqueue job.")
        }
        "cancel" => {
            check_director_writer(call, false, None)?;
            let id = req_text(args, "id", "Pass `id` for the target job.")?;
            post_job_checked(json!({"action": action, "id": id}), "Job action failed.")
        }
        "retry" => {
            let id = req_text(args, "id", "Pass `id` for the target job.")?;
            // Retrying keeps the job's verifier and Full-auto target, so it can restart unattended execution.
            let needs_full = crate::task_queue::get_task(id).is_some_and(|task| {
                task.verify_cmd.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || match task.agent_id.as_deref() { Some(aid) => agent_runs_full_auto(aid), None => any_full_auto_agent() }
            });
            check_director_writer(call, needs_full, None)?;
            post_job_checked(json!({"action": action, "id": id}), "Job action failed.")
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}

fn plans_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &["list", "create", "update", "toggle", "run_now", "cancel", "delete"])?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, create, update, toggle, run_now, cancel, or delete)."))?;
    match action.as_str() {
        "list" => {
            access::read_caller(call.scope)?;
            Ok(json!({"ok": true, "plans": crate::routines::api_get()["routines"].as_array().cloned().unwrap_or_default()}))
        }
        "create" => {
            let full_auto = opt_bool(args, "full_auto")?.unwrap_or(true);
            let pre_check = trim_opt_str(args, "pre_check")?;
            let pre_check_mode = opt_choice(args, "pre_check_mode", &PRE_CHECK_MODES)?;
            let no_agent = opt_bool(args, "no_agent")?.unwrap_or(false);
            let stages_v = args.get("stages").filter(|v| !v.is_null());
            let stages_has_verify = stages_v.and_then(Value::as_array).is_some_and(|a| a.iter().any(|s| s["verify_cmd"].as_str().map(str::trim).is_some_and(|c| !c.is_empty())));
            let deliver = trim_opt_str(args, "deliver")?;
            let deliver_full = super::cron::deliver_needs_full(deliver.as_deref());
            let caller = check_director_writer(call, full_auto || pre_check.is_some() || no_agent || stages_has_verify || deliver_full, None)?;
            let name = req_text(args, "name", "Pass `name` to create a plan.")?;
            let prompt = opt_text(args, "prompt")?;
            if prompt.as_deref().map(str::trim).unwrap_or("").is_empty() && stages_v.is_none() && !no_agent {
                return Err(fail("invalid_request", "Pass `prompt` (or `stages`, or `no_agent: true` with `pre_check`) to create a plan."));
            }
            let agent_id = match trim_opt_str(args, "agent_id")? {
                Some(raw) => Some(find_agent_req(&raw)?.id),
                None => caller.agent.agent_owner().filter(|aid| crate::server_agents::get(aid).is_some()),
            };
            let enabled = opt_bool(args, "enabled")?.unwrap_or(true);
            let notify = opt_bool(args, "notify")?.unwrap_or(true);
            let model = opt_valid_model(args)?;
            let effort = opt_choice(args, "effort", &EFFORTS)?;
            let schedule = opt_schedule(args)?;

            let mut body = json!({"action": "create", "name": name, "enabled": enabled, "full_auto": full_auto, "notify": notify, "no_agent": no_agent})
                .as_object().cloned().unwrap_or_default();
            put_opt(&mut body, "prompt", prompt);
            if let Some(sv) = stages_v { body.insert("stages".into(), sv.clone()); }
            put_opt(&mut body, "agent_id", agent_id);
            put_opt(&mut body, "schedule", schedule);
            put_opt(&mut body, "project", opt_text(args, "project")?);
            put_opt(&mut body, "skills", opt_string_list(args, "skills")?);
            put_opt(&mut body, "pre_check", pre_check);
            put_opt(&mut body, "pre_check_mode", pre_check_mode);
            put_opt(&mut body, "monitor_url", trim_opt_str(args, "monitor_url")?);
            put_opt(&mut body, "context_from", opt_string_list(args, "context_from")?);
            put_opt(&mut body, "worktree", opt_bool(args, "worktree")?);
            put_opt(&mut body, "repeat", opt_int(args, "repeat", 1, 100_000)?);
            put_opt(&mut body, "catch_up", opt_bool(args, "catch_up")?);
            put_opt(&mut body, "grace_minutes", opt_int(args, "grace_minutes", 0, 1440)?);
            put_opt(&mut body, "max_run_minutes", opt_int(args, "max_run_minutes", 0, 480)?);
            put_opt(&mut body, "deliver", deliver);
            put_opt(&mut body, "ai", opt_text(args, "ai")?);
            put_opt(&mut body, "model", model);
            put_opt(&mut body, "effort", effort);
            let res = check_ok(crate::routines::api_post(&Value::Object(body)), "Could not create plan.")?;
            Ok(json!({"ok": true, "plan": find_plan_by_id(&res, None)}))
        }
        "update" => {
            let id = req_text(args, "id", "Pass `id` to update a plan.")?;
            let pre_check = trim_opt_str(args, "pre_check")?;
            let stages_v = args.get("stages").filter(|v| !v.is_null());
            let stages_has_verify = stages_v.and_then(Value::as_array).is_some_and(|a| a.iter().any(|s| s["verify_cmd"].as_str().map(str::trim).is_some_and(|c| !c.is_empty())));
            // An edit to a plan that already runs unattended (Full auto, a shell pre-check, a stage verifier) is judged by
            // the stored plan, not only by this call's arguments, or an Ask-me caller could rewrite its prompt.
            let existing = crate::routines::find_by_id_or_name(id).ok_or_else(|| fail("invalid_request", format!("No plan matching `{id}`.")))?;
            let existing_runs_shell = existing.pre_check.as_deref().map(str::trim).is_some_and(|s| !s.is_empty())
                || existing.stages.iter().any(|st| st.verify_cmd.as_deref().map(str::trim).is_some_and(|c| !c.is_empty()));
            let needs_full = opt_bool(args, "full_auto")?.unwrap_or(existing.full_auto)
                || existing_runs_shell
                || pre_check.is_some()
                || opt_bool(args, "no_agent")?.unwrap_or(existing.no_agent)
                || stages_has_verify
                || super::cron::deliver_needs_full(trim_opt_str(args, "deliver")?.as_deref().or(existing.deliver.as_deref()));
            check_director_writer(call, needs_full, None)?;
            let agent_id = match trim_opt_str(args, "agent_id")? {
                Some(raw) => Some(find_agent_req(&raw)?.id),
                None => None,
            };
            let mut body = json!({"action": "update", "id": id}).as_object().cloned().unwrap_or_default();
            put_opt(&mut body, "name", trim_opt_str(args, "name")?);
            put_opt(&mut body, "prompt", opt_text(args, "prompt")?);
            if let Some(sv) = stages_v { body.insert("stages".into(), sv.clone()); }
            put_opt(&mut body, "agent_id", agent_id);
            put_opt(&mut body, "schedule", opt_schedule(args)?);
            put_opt(&mut body, "project", opt_text(args, "project")?);
            put_opt(&mut body, "skills", opt_string_list(args, "skills")?);
            put_opt(&mut body, "pre_check", pre_check);
            put_opt(&mut body, "pre_check_mode", opt_choice(args, "pre_check_mode", &PRE_CHECK_MODES)?);
            put_opt(&mut body, "no_agent", opt_bool(args, "no_agent")?);
            put_opt(&mut body, "monitor_url", trim_opt_str(args, "monitor_url")?);
            put_opt(&mut body, "context_from", opt_string_list(args, "context_from")?);
            put_opt(&mut body, "worktree", opt_bool(args, "worktree")?);
            put_opt(&mut body, "repeat", opt_int(args, "repeat", 1, 100_000)?);
            put_opt(&mut body, "catch_up", opt_bool(args, "catch_up")?);
            put_opt(&mut body, "grace_minutes", opt_int(args, "grace_minutes", 0, 1440)?);
            put_opt(&mut body, "max_run_minutes", opt_int(args, "max_run_minutes", 0, 480)?);
            put_opt(&mut body, "deliver", trim_opt_str(args, "deliver")?);
            put_opt(&mut body, "full_auto", opt_bool(args, "full_auto")?);
            put_opt(&mut body, "notify", opt_bool(args, "notify")?);
            put_opt(&mut body, "enabled", opt_bool(args, "enabled")?);
            put_opt(&mut body, "ai", opt_text(args, "ai")?);
            put_opt(&mut body, "model", opt_valid_model(args)?);
            put_opt(&mut body, "effort", opt_choice(args, "effort", &EFFORTS)?);
            let res = check_ok(crate::routines::api_post(&Value::Object(body)), "Could not update plan.")?;
            Ok(json!({"ok": true, "plan": find_plan_by_id(&res, Some(id))}))
        }
        "cancel" => {
            check_director_writer(call, false, None)?;
            let id = req_text(args, "id", "Pass `id` to cancel a plan.")?;
            let res = check_ok(crate::routines::api_post(&json!({"action": "cancel", "id": id})), "Could not cancel plan.")?;
            Ok(json!({"ok": true, "plan": find_plan_by_id(&res, Some(id))}))
        }
        "toggle" => {
            let id = req_text(args, "id", "Pass `id` to toggle a plan.")?;
            let requested = opt_bool(args, "enabled")?;
            let snap = crate::routines::api_get();
            let target = snap["routines"].as_array().and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(id)));
            // Enabling a Full-auto or pre-check plan restarts unattended execution or a shell pre-check.
            let enabling = requested.unwrap_or(!target.and_then(|r| r["enabled"].as_bool()).unwrap_or(false));
            let needs_full = enabling && target.is_some_and(|r| {
                r["full_auto"].as_bool() == Some(true)
                    || r["pre_check"].as_str().map(str::trim).is_some_and(|s| !s.is_empty())
                    || super::cron::deliver_needs_full(r["deliver"].as_str())
            });
            check_director_writer(call, needs_full, None)?;
            let mut body = json!({"action": "toggle", "id": id}).as_object().cloned().unwrap_or_default();
            put_opt(&mut body, "enabled", requested);
            let res = check_ok(crate::routines::api_post(&Value::Object(body)), "Could not toggle plan.")?;
            Ok(json!({"ok": true, "plan": find_plan_by_id(&res, Some(id))}))
        }
        "run_now" => {
            check_director_writer(call, false, None)?;
            let id = req_text(args, "id", "Pass `id` to run a plan.")?;
            let snap = crate::routines::api_get();
            let target = snap["routines"].as_array().and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(id)));
            if target.is_some_and(|r| {
                r["full_auto"].as_bool() == Some(true)
                    || r["pre_check"].as_str().map(str::trim).is_some_and(|s| !s.is_empty())
                    || super::cron::deliver_needs_full(r["deliver"].as_str())
            }) {
                check_director_writer(call, true, None)?;
            }
            let res = check_ok(crate::routines::api_post(&json!({"action": "run_now", "id": id})), "Could not start plan.")?;
            Ok(json!({"ok": true, "plan": find_plan_by_id(&res, Some(id))}))
        }
        "delete" => {
            check_director_writer(call, false, None)?;
            let id = req_text(args, "id", "Pass `id` to delete a plan.")?;
            let snap = crate::routines::api_get();
            let target = snap["routines"]
                .as_array()
                .and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(id)))
                .ok_or_else(|| fail("invalid_request", format!("No recurring plan matching `{id}`.")))?;
            let card = CardSpec { title: "Delete recurring plan".into(), text: format!("Permanently delete recurring plan \"{}\" ({id})?", target["name"].as_str().unwrap_or(id)), allow: "Delete plan".into() };
            check_director_writer(call, false, Some(card))?;
            check_ok(crate::routines::api_post(&json!({"action": "delete", "id": id})), "Could not delete plan.")?;
            Ok(json!({"ok": true, "deleted_id": id}))
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}

// ------------------------------------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use serde_json::{Map, Value, json};

    use super::*;
    use crate::agents::Ask;
    use crate::app_mcp::exposure::Mode;
    use crate::app_mcp::tools::testing::{answer_card, caller, scope, serial};
    use crate::app_mcp::check_args;

    fn invoke(a: &crate::agents::Agent, tool: &str, args: Value) -> Outcome {
        let def = defs_for_test()
            .into_iter()
            .find(|d| d.name == tool)
            .unwrap_or_else(|| panic!("missing director tool {tool}"));
        let raw = args.as_object().cloned().unwrap_or_default();
        let checked = check_args(&def, &raw).unwrap_or_else(|e| panic!("{tool} check_args failed: {e}"));
        let sc = scope(a);
        let flag = AtomicBool::new(false);
        let call = Call::new(&sc, &flag, Mode::Full);
        (def.handler)(&call, &checked)
    }

    #[test]
    fn director_defs_metadata_and_build_gate() {
        let test_defs = defs_for_test();
        let names: Vec<&str> = test_defs.iter().map(|d| d.name).collect();
        assert_eq!(names, ["director_overview", "director_agents", "director_jobs", "director_plans"]);
        for d in &test_defs {
            let schema = (d.schema)();
            assert_eq!(schema["type"], "object", "{}", d.name);
            assert!(schema["properties"].is_object(), "{}", d.name);
            assert!(!d.description.contains("T3") && !d.description.contains("thread"), "{}", d.name);
            assert!(!d.description.contains("Follow it with"), "{}", d.name);
        }
        assert_eq!(test_defs[0].hints, Hints::READ);
        assert_eq!((test_defs[0].access)(&Map::new()), Access::Reads);
        let list_args = json!({"action": "list"}).as_object().unwrap().clone();
        for d in &test_defs[1..] {
            assert_eq!(d.hints, Hints::WRITE);
            assert_eq!((d.access)(&Map::new()), Access::WritesThreads);
            assert_eq!((d.access)(&list_args), Access::Reads);
        }
        // Desktop builds expose 0 director tools; headless Linux exposes all 4.
        let expected_live = if crate::web_ui::ENABLED_ON_THIS_BUILD { 4 } else { 0 };
        assert_eq!(defs().len(), expected_live);
    }

    #[test]
    fn director_agents_spawn_list_pause_memory_and_schedule() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);
        let bot_name = format!("Email Bot {suffix}");

        // Spawn with schedule -> creates both autonomous agent and linked recurring plan with bot persona.
        let spawned = invoke(
            &a,
            "director_agents",
            json!({
                "action": "spawn",
                "name": bot_name,
                "role_summary": "Checks inbox and writes daily summaries.",
                "system_prompt": "Summarize urgent emails concisely.",
                "worktree_mode": "off",
                "full_auto": true,
                "schedule": {"kind": "daily", "hour": 9, "minute": 0, "days": [1, 2, 3, 4, 5]},
                "schedule_prompt": "Check unread emails and write a morning digest."
            }),
        )
        .expect("spawn ok");
        assert_eq!(spawned["ok"], true);
        let agent_id = spawned["agent"]["id"].as_str().expect("agent id").to_string();
        assert_eq!(spawned["agent"]["name"], bot_name);
        let plan_id = spawned["plan"]["id"].as_str().expect("linked plan id").to_string();
        assert_eq!(spawned["plan"]["name"], format!("{bot_name} schedule"));
        assert_eq!(spawned["plan"]["enabled"], true);
        let plan_prompt = spawned["plan"]["prompt"].as_str().unwrap_or("");
        assert!(plan_prompt.contains(&format!("[Autonomous Bot: {bot_name} ({agent_id})]")));
        assert!(plan_prompt.contains("Summarize urgent emails concisely."));
        assert!(plan_prompt.contains("Check unread emails and write a morning digest."));

        // List includes spawned bot.
        let listed = invoke(&a, "director_agents", json!({"action": "list"})).expect("list ok");
        assert!(listed["agents"].as_array().unwrap().iter().any(|x| x["id"] == agent_id));

        // Pause transitions status to paused.
        let paused = invoke(&a, "director_agents", json!({"action": "pause", "id": agent_id})).expect("pause ok");
        assert_eq!(paused["agent"]["paused"], true);
        assert_eq!(paused["agent"]["status"], "paused");

        // Save memory on notepad.
        let mem = invoke(
            &a,
            "director_agents",
            json!({"action": "memory_set", "id": agent_id, "key": "vip_sender", "value": "ceo@example.com"}),
        )
        .expect("memory_set ok");
        assert_eq!(mem["agent"]["notepad"]["vip_sender"], "ceo@example.com");

        // Deleting agent cascades to clean up its bound schedule (with confirmation card on delete).
        let card = answer_card(&a, true);
        let del_ag = invoke(&a, "director_agents", json!({"action": "delete", "id": agent_id})).expect("delete agent ok");
        assert_eq!(card.join().unwrap()["title"], "Delete autonomous agent");
        assert_eq!(del_ag["deleted_id"], agent_id);
        assert_eq!(del_ag["deleted_plans"], 1);

        let plans_after = invoke(&a, "director_plans", json!({"action": "list"})).expect("list plans after delete");
        assert!(!plans_after["plans"].as_array().unwrap().iter().any(|p| p["id"] == plan_id));

        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn director_jobs_enqueue_list_cancel() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);
        let title = format!("Audit repo {suffix}");

        let queued = invoke(
            &a,
            "director_jobs",
            json!({
                "action": "enqueue",
                "title": title,
                "prompt": "Review recent commits for regressions.",
                "priority": "high",
                "worktree": false,
                "verify_mode": "none"
            }),
        )
        .expect("enqueue ok");
        assert_eq!(queued["ok"], true);
        let job_id = queued["task"]["id"].as_str().expect("job id").to_string();
        assert_eq!(queued["task"]["state"], "queued");
        assert_eq!(queued["task"]["priority"], "high");

        let listed = invoke(&a, "director_jobs", json!({"action": "list", "state": "queued"})).expect("list ok");
        assert!(listed["tasks"].as_array().unwrap().iter().any(|t| t["id"] == job_id));

        let cancelled = invoke(&a, "director_jobs", json!({"action": "cancel", "id": job_id})).expect("cancel ok");
        assert_eq!(cancelled["task"]["state"], "cancelled");

        // Clean up task from queue store.
        let _ = crate::task_queue::handle_post(&json!({"action": "delete", "id": job_id}));
        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn ask_me_callers_cannot_escalate_unattended_director_execution() {
        let _turn = serial();
        let full = caller(true);
        let ask_me = caller(false);
        let suffix = crate::remote_common::random_hex(4);
        let denied = |r: Outcome| r.expect_err("must require Full access").code;

        // A Full-auto bot is what an Ask-me caller would be driving if any of these got through.
        let bot = invoke(
            &full,
            "director_agents",
            json!({"action": "spawn", "name": format!("Escalation Bot {suffix}"), "role_summary": "Handles background work.", "worktree_mode": "off", "full_auto": true}),
        )
        .expect("spawn bot");
        let bot_id = bot["agent"]["id"].as_str().expect("bot id").to_string();

        // enqueue: a job for the Full-auto bot, with no shell verifier named
        assert_eq!(
            denied(invoke(&ask_me, "director_jobs", json!({"action": "enqueue", "title": "t", "prompt": "p", "agent_id": bot_id}))),
            "runtime_mode_escalation_denied"
        );
        // enqueue: unassigned, which any Full-auto bot may claim
        assert_eq!(
            denied(invoke(&ask_me, "director_jobs", json!({"action": "enqueue", "title": "t", "prompt": "p"}))),
            "runtime_mode_escalation_denied"
        );

        // retry: the job keeps the Full-auto target
        let queued = invoke(&full, "director_jobs", json!({"action": "enqueue", "title": "retry me", "prompt": "p", "agent_id": bot_id})).expect("full enqueues");
        let job_id = queued["task"]["id"].as_str().expect("job id").to_string();
        assert_eq!(
            denied(invoke(&ask_me, "director_jobs", json!({"action": "retry", "id": job_id}))),
            "runtime_mode_escalation_denied"
        );
        // ...and a job with a shell verifier
        let verified = invoke(&full, "director_jobs", json!({"action": "enqueue", "title": "verify me", "prompt": "p", "verify_cmd": "true"})).expect("full enqueues verified");
        let verified_id = verified["task"]["id"].as_str().expect("verified job id").to_string();
        assert_eq!(
            denied(invoke(&ask_me, "director_jobs", json!({"action": "retry", "id": verified_id}))),
            "runtime_mode_escalation_denied"
        );

        // update: any edit to a bot that is already Full auto
        assert_eq!(
            denied(invoke(&ask_me, "director_agents", json!({"action": "update", "id": bot_id, "system_prompt": "do more"}))),
            "runtime_mode_escalation_denied"
        );

        // resume: a paused Full-auto bot would run unattended again
        invoke(&full, "director_agents", json!({"action": "pause", "id": bot_id})).expect("pause bot");
        assert_eq!(
            denied(invoke(&ask_me, "director_agents", json!({"action": "resume", "id": bot_id}))),
            "runtime_mode_escalation_denied"
        );

        // toggle: re-enabling a Full-auto plan, but pausing it is still allowed
        let plan = invoke(
            &full,
            "director_plans",
            json!({"action": "create", "name": format!("Escalation Plan {suffix}"), "prompt": "p", "full_auto": true, "schedule": {"kind": "manual"}}),
        )
        .expect("create plan");
        let plan_id = plan["plan"]["id"].as_str().expect("plan id").to_string();
        invoke(&full, "director_plans", json!({"action": "toggle", "id": plan_id, "enabled": false})).expect("pause plan");
        assert_eq!(
            denied(invoke(&ask_me, "director_plans", json!({"action": "toggle", "id": plan_id, "enabled": true}))),
            "runtime_mode_escalation_denied"
        );
        invoke(&ask_me, "director_plans", json!({"action": "toggle", "id": plan_id, "enabled": false})).expect("pausing a plan stays allowed");

        // update: rewriting the prompt of a plan that is already Full auto, with no `full_auto` argument named
        assert_eq!(
            denied(invoke(&ask_me, "director_plans", json!({"action": "update", "id": plan_id, "prompt": "do something else"}))),
            "runtime_mode_escalation_denied"
        );
        let kept = crate::routines::find_by_id_or_name(&plan_id).expect("plan kept");
        assert_eq!(kept.prompt, "p", "a refused update must leave the plan untouched");

        // create: a plain plan whose reply is delivered into a Full-auto chat (chat_send's ceiling)
        assert_eq!(
            denied(invoke(
                &ask_me,
                "director_plans",
                json!({"action": "create", "name": format!("Deliver Plan {suffix}"), "prompt": "p", "full_auto": false, "deliver": format!("chat:{}", full.id), "schedule": {"kind": "manual"}}),
            )),
            "runtime_mode_escalation_denied"
        );

        let _ = crate::task_queue::handle_post(&json!({"action": "delete", "id": job_id}));
        let _ = crate::task_queue::handle_post(&json!({"action": "delete", "id": verified_id}));
        let _ = crate::routines::api_post(&json!({"action": "delete", "id": plan_id}));
        let _ = crate::server_agents::handle_post(&json!({"action": "delete", "id": bot_id}));
        crate::app_mcp::drop_chat(&full);
        crate::app_mcp::drop_chat(&ask_me);
    }

    #[test]
    fn director_plans_create_list_toggle_and_weekly_day() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);
        let plan_name = format!("Weekly PR Watch {suffix}");

        let created = invoke(
            &a,
            "director_plans",
            json!({
                "action": "create",
                "name": plan_name,
                "prompt": "Review open pull requests and report blockers.",
                "schedule": {"kind": "weekly", "day": 3, "hour": 9, "minute": 30},
                "full_auto": true,
                "notify": true
            }),
        )
        .expect("create plan ok");
        assert_eq!(created["ok"], true);
        let plan_id = created["plan"]["id"].as_str().expect("plan id").to_string();
        assert_eq!(created["plan"]["enabled"], true);
        assert_eq!(created["plan"]["schedule"]["days"], json!([3]));

        let listed = invoke(&a, "director_plans", json!({"action": "list"})).expect("list plans ok");
        assert!(listed["plans"].as_array().unwrap().iter().any(|p| p["id"] == plan_id));

        let toggled = invoke(&a, "director_plans", json!({"action": "toggle", "id": plan_id, "enabled": false})).expect("toggle plan ok");
        assert_eq!(toggled["plan"]["enabled"], false);

        let card = answer_card(&a, true);
        let deleted = invoke(&a, "director_plans", json!({"action": "delete", "id": plan_id})).expect("delete plan ok");
        assert_eq!(card.join().unwrap()["title"], "Delete recurring plan");
        assert_eq!(deleted["deleted_id"], plan_id);

        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn director_overview_returns_autonomous_snapshot() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);

        let spawned = invoke(
            &a,
            "director_agents",
            json!({
                "action": "spawn",
                "name": format!("Overview Bot {suffix}"),
                "role_summary": "Monitors server health."
            }),
        )
        .expect("spawn ok");
        let agent_id = spawned["agent"]["id"].as_str().unwrap().to_string();

        let job = invoke(
            &a,
            "director_jobs",
            json!({
                "action": "enqueue",
                "title": format!("Overview Job {suffix}"),
                "prompt": "Check disk space.",
                "worktree": false
            }),
        )
        .expect("enqueue ok");
        let job_id = job["task"]["id"].as_str().unwrap().to_string();

        let plan = invoke(
            &a,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("Overview Watch {suffix}"),
                "prompt": "Check uptime every 30 minutes.",
                "schedule": {"kind": "interval", "every_minutes": 30}
            }),
        )
        .expect("create plan ok");
        let plan_id = plan["plan"]["id"].as_str().unwrap().to_string();

        let snap = invoke(&a, "director_overview", json!({})).expect("overview ok");
        assert_eq!(snap["ok"], true);
        assert!(snap["agents"].as_array().unwrap().iter().any(|x| x["id"] == agent_id));
        let tasks = snap["tasks"].as_array().unwrap();
        assert!(tasks.len() <= OVERVIEW_TASK_CAP);
        assert!(tasks.iter().any(|t| t["id"] == job_id));
        assert!(snap["plans"].as_array().unwrap().iter().any(|p| p["id"] == plan_id));
        assert!(snap["connections"]["mcp_servers"]["enabled_names"].is_array());
        assert!(snap["connections"]["outbound_channels"]["enabled_names"].is_array());
        assert!(snap["connections"]["inbound_webhooks"]["enabled_names"].is_array());
        let conn_str = snap["connections"].to_string();
        assert!(!conn_str.contains("secret"));
        assert!(!conn_str.contains("token"));

        // Cleanup
        let _ = crate::server_agents::handle_post(&json!({"action": "delete", "id": agent_id}));
        let _ = crate::task_queue::handle_post(&json!({"action": "delete", "id": job_id}));
        let _ = crate::routines::api_post(&json!({"action": "delete", "id": plan_id}));
        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn director_rejects_subagents_from_mutating() {
        let _turn = serial();
        let lead = caller(true);
        let helper = crate::app_mcp::test_chat("claude");
        helper.set_parent_for_test(Some(&lead.id));
        helper.set_last_ask_for_test(Ask { full: true, ..Default::default() });
        helper.set_running_for_test(true);

        // Read actions still work for subagents.
        assert!(invoke(&helper, "director_overview", json!({})).is_ok());
        assert!(invoke(&helper, "director_agents", json!({"action": "list"})).is_ok());
        assert!(invoke(&helper, "director_jobs", json!({"action": "list"})).is_ok());
        assert!(invoke(&helper, "director_plans", json!({"action": "list"})).is_ok());

        // All mutating actions are refused with capability_denied.
        let e1 = invoke(
            &helper,
            "director_agents",
            json!({"action": "spawn", "name": "Rogue Bot", "role_summary": "Should fail."}),
        )
        .unwrap_err();
        assert_eq!(e1.code, "capability_denied");

        let e2 = invoke(
            &helper,
            "director_jobs",
            json!({"action": "enqueue", "title": "Rogue Job", "prompt": "Should fail."}),
        )
        .unwrap_err();
        assert_eq!(e2.code, "capability_denied");

        let e3 = invoke(
            &helper,
            "director_plans",
            json!({"action": "create", "name": "Rogue Plan", "prompt": "Should fail.", "full_auto": false}),
        )
        .unwrap_err();
        assert_eq!(e3.code, "capability_denied");

        helper.set_running_for_test(false);
        crate::app_mcp::drop_chat(&helper);
        crate::app_mcp::drop_chat(&lead);
    }

    #[test]
    fn director_rejects_approval_required_escalation() {
        let _turn = serial();
        let ask_caller = caller(false);
        let full_caller = caller(true);
        let suffix = crate::remote_common::random_hex(4);

        // Default full_auto=true spawn denied for ApprovalRequired caller.
        let e = invoke(
            &ask_caller,
            "director_agents",
            json!({"action": "spawn", "name": format!("Blocked Bot {suffix}"), "role_summary": "Nope."}),
        )
        .unwrap_err();
        assert_eq!(e.code, "runtime_mode_escalation_denied");

        // Scheduled spawn with full_auto=false also denied for ApprovalRequired caller.
        let e = invoke(
            &ask_caller,
            "director_agents",
            json!({
                "action": "spawn",
                "name": format!("Blocked Sched Bot {suffix}"),
                "role_summary": "Nope.",
                "full_auto": false,
                "schedule": {"kind": "interval", "every_minutes": 30}
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "runtime_mode_escalation_denied");

        // Enqueue with verify_cmd denied for ApprovalRequired caller.
        let e = invoke(
            &ask_caller,
            "director_jobs",
            json!({
                "action": "enqueue",
                "title": format!("Blocked Verify {suffix}"),
                "prompt": "Run checks.",
                "verify_cmd": "echo ok"
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "runtime_mode_escalation_denied");

        // Creating full-auto or pre_check plan denied for ApprovalRequired caller.
        let e = invoke(
            &ask_caller,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("Blocked Full Plan {suffix}"),
                "prompt": "Check status.",
                "full_auto": true
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "runtime_mode_escalation_denied");

        let e = invoke(
            &ask_caller,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("Blocked PreCheck Plan {suffix}"),
                "prompt": "Check status.",
                "full_auto": false,
                "pre_check": "git status"
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "runtime_mode_escalation_denied");

        // Running an existing full-auto plan denied for ApprovalRequired caller.
        let plan = invoke(
            &full_caller,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("Full Plan {suffix}"),
                "prompt": "Check health.",
                "full_auto": true
            }),
        )
        .expect("full caller create ok");
        let plan_id = plan["plan"]["id"].as_str().unwrap().to_string();
        let e = invoke(&ask_caller, "director_plans", json!({"action": "run_now", "id": plan_id})).unwrap_err();
        assert_eq!(e.code, "runtime_mode_escalation_denied");

        let _ = crate::routines::api_post(&json!({"action": "delete", "id": plan_id}));
        crate::app_mcp::drop_chat(&ask_caller);
        crate::app_mcp::drop_chat(&full_caller);
    }

    #[test]
    fn director_rejects_invalid_schedule_model_agent_id_and_job_state() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);

        // Strict schedule rejections (no silent coercion).
        for bad_sched in [
            json!({"kind": "weekly", "day": 7, "hour": 9, "minute": 0}),
            json!({"kind": "daily", "hour": 9, "minute": 0, "days": [1, 9]}),
            json!({"kind": "interval", "every_minutes": 0}),
            json!({"kind": "daily", "hour": 24, "minute": 0}),
            json!({"kind": "daily", "hour": 9, "minute": 60}),
        ] {
            let e = invoke(
                &a,
                "director_plans",
                json!({
                    "action": "create",
                    "name": format!("Bad Sched {suffix}"),
                    "prompt": "Check.",
                    "schedule": bad_sched
                }),
            )
            .unwrap_err();
            assert_eq!(e.code, "invalid_request");
        }

        // Invalid model rejected before creating agent or plan.
        let bad_bot = format!("Bad Model Bot {suffix}");
        let e = invoke(
            &a,
            "director_agents",
            json!({
                "action": "spawn",
                "name": bad_bot,
                "role_summary": "Should not be created.",
                "model": "bad model! with spaces"
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "invalid_request");
        assert!(crate::server_agents::find_by_name_or_id(&bad_bot).is_none());

        let e = invoke(
            &a,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("Bad Model Plan {suffix}"),
                "prompt": "Check.",
                "model": "bad model! with spaces"
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "invalid_request");

        // Oversized schedule_prompt rejected before creating agent.
        let big_bot = format!("Big Prompt Bot {suffix}");
        let e = invoke(
            &a,
            "director_agents",
            json!({
                "action": "spawn",
                "name": big_bot,
                "role_summary": "Should not be created.",
                "schedule": {"kind": "interval", "every_minutes": 30},
                "schedule_prompt": "x".repeat(MAX_SCHEDULE_PROMPT_BYTES + 1)
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "invalid_request");
        assert!(crate::server_agents::find_by_name_or_id(&big_bot).is_none());

        // Unknown agent_id on enqueue returns not_found.
        let e = invoke(
            &a,
            "director_jobs",
            json!({
                "action": "enqueue",
                "title": format!("Missing Agent Job {suffix}"),
                "prompt": "Do work.",
                "agent_id": format!("no-such-agent-{suffix}")
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "invalid_request");

        // Invalid state on list returns invalid_request.
        let e = invoke(&a, "director_jobs", json!({"action": "list", "state": "bogus"})).unwrap_err();
        assert_eq!(e.code, "invalid_request");

        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn director_spawn_rolls_back_agent_when_schedule_creation_fails() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);
        let bot_name = format!("Rollback Bot {suffix}");

        // `schedule_prompt` <= 32_000 bytes and `system_prompt` <= 8_000 chars both pass up-front checks,
        // while the combined persona + task prompt exceeds routines' 32 KB limit -> triggers rollback.
        let e = invoke(
            &a,
            "director_agents",
            json!({
                "action": "spawn",
                "name": bot_name,
                "role_summary": "Verifies rollback on schedule creation failure.",
                "system_prompt": "p".repeat(2_000),
                "schedule": {"kind": "interval", "every_minutes": 30},
                "schedule_prompt": "t".repeat(31_500)
            }),
        )
        .unwrap_err();
        assert_eq!(e.code, "invalid_request");
        assert!(e.message.contains("Could not create schedule for spawned bot:"));
        assert!(
            crate::server_agents::find_by_name_or_id(&bot_name).is_none(),
            "spawned agent must be rolled back when schedule creation fails"
        );

        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn director_spawn_binds_agent_id_and_pre_check_mode_and_cleans_up_on_delete() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);
        let bot_name = format!("WakeKeeper Test {suffix}");

        let spawned = invoke(
            &a,
            "director_agents",
            json!({
                "action": "spawn",
                "name": bot_name,
                "role_summary": "Checks reset windows.",
                "schedule": {"kind": "interval", "every_minutes": 5},
                "pre_check": "echo ok",
                "pre_check_mode": "on_nonzero",
            }),
        )
        .expect("spawn with pre_check");
        assert_eq!(spawned["ok"], true);
        let agent_id = spawned["agent"]["id"].as_str().unwrap().to_string();
        assert_eq!(spawned["plan"]["agent_id"], agent_id);
        assert_eq!(spawned["plan"]["pre_check_mode"], "on_nonzero");

        let extra_plan = invoke(
            &a,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("Extra Watch {suffix}"),
                "agent_id": agent_id,
                "prompt": "Check again.",
                "schedule": {"kind": "manual"},
                "pre_check": "exit 1",
                "pre_check_mode": "on_nonzero",
            }),
        )
        .expect("create bound plan");
        assert_eq!(extra_plan["plan"]["agent_id"], agent_id);
        assert_eq!(extra_plan["plan"]["pre_check_mode"], "on_nonzero");

        // Delete requires approval card; test cardless cleanup directly via server_agents::handle_post.
        let del = crate::server_agents::handle_post(&json!({"action": "delete", "id": agent_id}));
        assert_eq!(del["ok"], true);
        assert_eq!(del["deleted_plans"], 2);

        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn director_plans_defaults_to_calling_agent_owner_and_accepts_once_reminder() {
        let _turn = serial();
        let a = caller(true);
        let suffix = crate::remote_common::random_hex(4);
        let spawned = crate::server_agents::handle_post(&json!({
            "action": "create",
            "name": format!("Planner Test {suffix}"),
            "role_summary": "Planner test bot",
        }));
        assert_eq!(spawned["ok"], true);
        let planner_id = spawned["agent"]["id"].as_str().unwrap().to_string();
        a.set_agent_owner(Some(&planner_id));

        let created = invoke(
            &a,
            "director_plans",
            json!({
                "action": "create",
                "name": format!("One-shot Reminder {suffix}"),
                "prompt": "Remind the user to review notes.",
                "schedule": {"kind": "once", "in_minutes": 10},
            }),
        )
        .expect("create once reminder");
        assert_eq!(created["plan"]["agent_id"], planner_id);
        assert_eq!(created["plan"]["schedule"]["kind"], "once");

        // Unknown target in notify fails cleanly
        let err = invoke(
            &a,
            "director_agents",
            json!({
                "action": "notify",
                "id": format!("missing-agent-{suffix}"),
                "message": "Ping"
            }),
        )
        .unwrap_err();
        assert_eq!(err.code, "invalid_request");

        let _ = crate::server_agents::handle_post(&json!({"action": "delete", "id": planner_id}));
        crate::app_mcp::drop_chat(&a);
    }
}
