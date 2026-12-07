//! Always-on headless server Director orchestration tools:
//! `director_overview`, `director_agents`, `director_jobs`, and `director_plans`.
//!
//! Strictly gated on `crate::web_ui::ENABLED_ON_THIS_BUILD` in `defs()` so desktop
//! macOS/Windows/GUI builds never expose server-only Director tools.

use serde_json::{Map, Value, json};

use super::{opt_bool, opt_choice, opt_int, opt_text, reads, text, words};
use crate::app_mcp::card::CardSpec;
use crate::app_mcp::{Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, fail};

const OVERVIEW_TASK_CAP: usize = 30;
const MAX_SCHEDULE_PROMPT_BYTES: usize = 32_000;
const VALID_JOB_STATES: [&str; 8] = [
    "queued",
    "claimed",
    "running",
    "verifying",
    "blocked",
    "done",
    "failed",
    "cancelled",
];

fn director_access(args: &Map<String, Value>) -> Access {
    if args.get("action").and_then(Value::as_str).map(str::trim) == Some("list") {
        Access::Reads
    } else {
        Access::WritesThreads
    }
}

fn check_director_writer(
    call: &Call,
    needs_full_access: bool,
    destructive_card: Option<CardSpec>,
) -> Result<access::Caller, Failure> {
    let caller = access::writing_caller(call.scope)?;
    if call.scope.subagent || caller.agent.is_subagent() {
        return Err(fail(
            "capability_denied",
            "Helper and subagent chats cannot mutate Director agents, jobs, or plans.",
        ));
    }
    if needs_full_access && caller.limits.runtime != access::Runtime::FullAccess {
        return Err(fail(
            "runtime_mode_escalation_denied",
            "Full auto is required for autonomous bots, shell verifiers, pre-checks, or full-auto plans.",
        ));
    }
    if let Some(card) = destructive_card {
        access::environment_gate(call, &caller, card, true)?;
    }
    Ok(caller)
}

/// Director tools exposed to MCP clients (headless Linux server builds only).
pub fn defs() -> Vec<ToolDef> {
    if !crate::web_ui::ENABLED_ON_THIS_BUILD {
        return Vec::new();
    }
    all_defs()
}

/// Unconditional list of the four Director tools for unit tests on any OS.
#[cfg(test)]
pub fn defs_for_test() -> Vec<ToolDef> {
    all_defs()
}

fn all_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "director_overview",
            title: "Server overview",
            description: "Read a live snapshot of this server's autonomous state: always-on agents/bots, newest 30 background jobs, recurring plans/watches, and summary counts and names of enabled connections (no secrets).",
            schema: schema_overview,
            hints: Hints::READ,
            access: reads,
            labels: labels_overview,
            handler: overview,
        },
        ToolDef {
            name: "director_agents",
            title: "Manage autonomous agents",
            description: "List, spawn, update, pause, resume, delete, or update memory on autonomous server agents/bots. With `action: \"spawn\"` and an optional `schedule`, creates the bot and links a recurring plan automatically. Its result confirms it.",
            schema: schema_agents,
            hints: Hints::WRITE,
            access: director_access,
            labels: labels_agents,
            handler: agents_tool,
        },
        ToolDef {
            name: "director_jobs",
            title: "Manage background jobs",
            description: "List, enqueue, cancel, or retry durable background jobs in the server task queue. Jobs can target a specific autonomous agent/bot or run unassigned, with optional worktree isolation and verification. Its result confirms it.",
            schema: schema_jobs,
            hints: Hints::WRITE,
            access: director_access,
            labels: labels_jobs,
            handler: jobs_tool,
        },
        ToolDef {
            name: "director_plans",
            title: "Manage recurring plans",
            description: "List, create, toggle (pause/resume), run immediately, or delete recurring server watches and scheduled plans. Its result confirms it.",
            schema: schema_plans,
            hints: Hints::WRITE,
            access: director_access,
            labels: labels_plans,
            handler: plans_tool,
        },
    ]
}

// ------------------------------------------------------------------------------------------------ schemas

fn schema_overview() -> Value {
    json!({
        "type": "object",
        "properties": {}
    })
}

fn schedule_prop() -> Value {
    json!({
        "type": "object",
        "description": "Schedule: {\"kind\":\"once\",\"in_minutes\":30} or {\"kind\":\"once\",\"at\":<unix_secs>} for a one-shot reminder, {\"kind\":\"daily\",\"hour\":9,\"minute\":0,\"days\":[1,2,3,4,5]}, {\"kind\":\"interval\",\"every_minutes\":30}, {\"kind\":\"weekly\",\"day\":1,\"hour\":9,\"minute\":0}, {\"kind\":\"cron\",\"expr\":\"0 9 * * 1-5\"}, or {\"kind\":\"manual\"}."
    })
}

fn schema_agents() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list", "spawn", "update", "pause", "resume", "delete", "memory_set", "memory_delete", "notify"],
                "description": "Operation to perform on autonomous server agents/bots (or `notify` to message the user directly on Telegram/outbound channels)."
            },
            "id": {
                "type": "string",
                "description": "Agent id (or exact name) for update, pause, resume, delete, memory_set, memory_delete, or notify."
            },
            "name": {
                "type": "string",
                "maxLength": 80,
                "description": "Unique name of the autonomous bot (required for spawn)."
            },
            "role_summary": {
                "type": "string",
                "maxLength": 240,
                "description": "Short summary of the bot's responsibilities (required for spawn)."
            },
            "system_prompt": {
                "type": "string",
                "description": "Standing persona and rules for this autonomous bot."
            },
            "projects": {
                "type": "array",
                "items": {"type": "string"},
                "description": "Project folder paths bound to this bot."
            },
            "skills": {
                "type": "array",
                "items": {"type": "string"},
                "description": "Always-loaded skill names for this bot."
            },
            "ai": {
                "type": "string",
                "description": "Optional AI provider override (e.g. claude, chatgpt, gemini, opencode, cursor)."
            },
            "model": {
                "type": "string",
                "description": "Optional model id override."
            },
            "effort": {
                "type": "string",
                "enum": ["low", "medium", "high", "max"],
                "description": "Optional reasoning effort."
            },
            "worktree_mode": {
                "type": "string",
                "enum": ["per_task", "always", "off"],
                "description": "Git worktree isolation policy (defaults to per_task)."
            },
            "full_auto": {
                "type": "boolean",
                "description": "Whether the bot runs in Full auto mode (defaults to true)."
            },
            "concurrency": {
                "type": "integer",
                "minimum": 1,
                "maximum": 4,
                "description": "Maximum concurrent tasks for this bot (1..4)."
            },
            "daily_token_cap": {
                "type": "integer",
                "minimum": 0,
                "description": "Optional daily UTC token ceiling (0 = unlimited)."
            },
            "max_run_minutes": {
                "type": "integer",
                "minimum": 0,
                "maximum": 240,
                "description": "Per-task run budget in minutes (0 = unlimited)."
            },
            "max_consecutive_failures": {
                "type": "integer",
                "minimum": 0,
                "maximum": 20,
                "description": "Consecutive failures before the circuit breaker opens (0 = disabled)."
            },
            "schedule": schedule_prop(),
            "schedule_prompt": {
                "type": "string",
                "description": "Instructions executed on each scheduled run when spawning with `schedule`."
            },
            "pre_check": {
                "type": "string",
                "description": "Optional zero-token shell pre-check command attached to the spawned bot's schedule."
            },
            "pre_check_mode": {
                "type": "string",
                "enum": ["on_change", "on_nonzero"],
                "description": "When pre_check triggers a turn: `on_change` (stdout digest changed) or `on_nonzero` (exit != 0)."
            },
            "key": {
                "type": "string",
                "maxLength": 80,
                "description": "Memory notepad key for memory_set or memory_delete."
            },
            "value": {
                "type": "string",
                "description": "Memory notepad value for memory_set."
            },
            "message": {
                "type": "string",
                "description": "Direct message or reminder text to send to the user via this agent's Telegram/notification channel (for action: notify)."
            }
        },
        "required": ["action"]
    })
}

fn schema_jobs() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list", "enqueue", "cancel", "retry"],
                "description": "Operation to perform on background queue jobs."
            },
            "id": {
                "type": "string",
                "description": "Job id for cancel or retry."
            },
            "title": {
                "type": "string",
                "maxLength": 140,
                "description": "Short job title (required for enqueue)."
            },
            "prompt": {
                "type": "string",
                "description": "Full task instructions (required for enqueue)."
            },
            "agent_id": {
                "type": "string",
                "description": "Optional target autonomous agent id or name (for enqueue or list filter)."
            },
            "project": {
                "type": "string",
                "description": "Optional project folder path (for enqueue or list filter)."
            },
            "state": {
                "type": "string",
                "enum": ["queued", "claimed", "running", "verifying", "blocked", "done", "failed", "cancelled"],
                "description": "Optional state filter for list (queued, claimed, running, verifying, blocked, done, failed, cancelled)."
            },
            "priority": {
                "type": "string",
                "enum": ["urgent", "high", "normal", "low"],
                "description": "Queue priority (defaults to normal)."
            },
            "worktree": {
                "type": "boolean",
                "description": "Run in an isolated git worktree when a git project is set."
            },
            "verify_cmd": {
                "type": "string",
                "description": "Optional shell verification command to run before marking the job done."
            },
            "verify_mode": {
                "type": "string",
                "enum": ["none", "command", "critic", "command_then_critic"],
                "description": "Verification gate mode."
            },
            "depends_on": {
                "type": "array",
                "items": {"type": "string"},
                "description": "Optional upstream job ids that must finish before this job starts."
            }
        },
        "required": ["action"]
    })
}

fn schema_plans() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list", "create", "toggle", "run_now", "delete"],
                "description": "Operation to perform on recurring server plans and watches."
            },
            "id": {
                "type": "string",
                "description": "Plan id for toggle, run_now, or delete."
            },
            "enabled": {
                "type": "boolean",
                "description": "Enable or pause a plan (for create or toggle)."
            },
            "name": {
                "type": "string",
                "maxLength": 120,
                "description": "Plan name (required for create)."
            },
            "prompt": {
                "type": "string",
                "description": "Instructions executed on each run (required for create)."
            },
            "schedule": schedule_prop(),
            "agent_id": {
                "type": "string",
                "description": "Optional target autonomous agent id or name whose standing chat runs this plan (omit to run on Director)."
            },
            "project": {
                "type": "string",
                "description": "Optional registered project folder path."
            },
            "skills": {
                "type": "array",
                "items": {"type": "string"},
                "description": "Optional skill names attached to the plan."
            },
            "pre_check": {
                "type": "string",
                "description": "Optional zero-token single-line shell pre-check command."
            },
            "pre_check_mode": {
                "type": "string",
                "enum": ["on_change", "on_nonzero"],
                "description": "When pre_check triggers a turn: `on_change` or `on_nonzero`."
            },
            "full_auto": {
                "type": "boolean",
                "description": "Run in Full auto mode (defaults to true)."
            },
            "notify": {
                "type": "boolean",
                "description": "Send notifications when the plan finishes (defaults to true)."
            },
            "ai": {
                "type": "string",
                "description": "Optional AI provider override."
            },
            "model": {
                "type": "string",
                "description": "Optional model id override."
            },
            "effort": {
                "type": "string",
                "enum": ["low", "medium", "high", "max"],
                "description": "Optional reasoning effort."
            }
        },
        "required": ["action"]
    })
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
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| fail("invalid_request", format!("Every entry in `{key}` must be a string.")))?;
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
            Ok(Some(out))
        }
        Some(_) => Err(fail("invalid_request", format!("`{key}` must be an array of strings."))),
    }
}

/// Normalizes and strictly validates a schedule JSON object before forwarding to `routines::api_post`.
/// Accepts both `"days": [1, 2]` and singular `"day": 1` (e.g. for `weekly`), rejecting out-of-range
/// or malformed fields rather than silently coercing them.
fn normalize_schedule(raw: &Value) -> Result<Value, Failure> {
    let Some(obj) = raw.as_object() else {
        return Err(fail("invalid_request", "`schedule` must be a JSON object."));
    };
    let mut normalized = obj.clone();

    let kind = match normalized.get("kind") {
        None | Some(Value::Null) => "manual".to_string(),
        Some(Value::String(s)) => {
            let k = s.trim().to_ascii_lowercase();
            if k.is_empty() { "manual".to_string() } else { k }
        }
        Some(_) => return Err(fail("invalid_request", "`schedule.kind` must be a string.")),
    };
    if !matches!(kind.as_str(), "interval" | "daily" | "weekly" | "cron" | "once" | "manual") {
        return Err(fail("invalid_request", format!("Unsupported schedule kind: {kind}")));
    }

    if let Some(v) = normalized.get("every_minutes")
        && !v.is_null()
    {
        let Some(n) = v.as_i64() else {
            return Err(fail("invalid_request", "`schedule.every_minutes` must be an integer >= 1."));
        };
        if !(1..=43_200).contains(&n) {
            return Err(fail("invalid_request", "`schedule.every_minutes` must be between 1 and 43200."));
        }
    }

    if let Some(v) = normalized.get("hour")
        && !v.is_null()
    {
        let Some(n) = v.as_i64() else {
            return Err(fail("invalid_request", "`schedule.hour` must be an integer from 0 to 23."));
        };
        if !(0..=23).contains(&n) {
            return Err(fail("invalid_request", "`schedule.hour` must be an integer from 0 to 23."));
        }
    }

    if let Some(v) = normalized.get("minute")
        && !v.is_null()
    {
        let Some(n) = v.as_i64() else {
            return Err(fail("invalid_request", "`schedule.minute` must be an integer from 0 to 59."));
        };
        if !(0..=59).contains(&n) {
            return Err(fail("invalid_request", "`schedule.minute` must be an integer from 0 to 59."));
        }
    }

    let mut singular_day: Option<i64> = None;
    if let Some(v) = normalized.get("day")
        && !v.is_null()
    {
        let Some(n) = v.as_i64() else {
            return Err(fail("invalid_request", "`schedule.day` must be an integer from 0 to 6."));
        };
        if !(0..=6).contains(&n) {
            return Err(fail("invalid_request", "`schedule.day` must be an integer from 0 to 6."));
        }
        singular_day = Some(n);
    }

    if let Some(v) = normalized.get("days")
        && !v.is_null()
    {
        let Some(arr) = v.as_array() else {
            return Err(fail("invalid_request", "`schedule.days` must be an array of integers from 0 to 6."));
        };
        for item in arr {
            let Some(n) = item.as_i64() else {
                return Err(fail("invalid_request", "Every entry in `schedule.days` must be an integer from 0 to 6."));
            };
            if !(0..=6).contains(&n) {
                return Err(fail("invalid_request", "Every entry in `schedule.days` must be an integer from 0 to 6."));
            }
        }
    } else if let Some(day_val) = singular_day {
        normalized.insert("days".into(), json!([day_val]));
    }

    let val = Value::Object(normalized);
    crate::routines::Schedule::from_json(&val).map_err(|e| fail("invalid_request", e))?;
    Ok(val)
}

/// Resolves an agent identifier (exact id or case-insensitive name) to its canonical id.
fn resolve_agent_id(raw: &str) -> String {
    let trimmed = raw.trim();
    crate::server_agents::find_by_name_or_id(trimmed)
        .map(|a| a.id)
        .unwrap_or_else(|| trimmed.to_string())
}

fn summarize_connection_group(hooks: &Value, key: &str) -> Value {
    let arr = hooks[key].as_array();
    let total = arr.map(Vec::len).unwrap_or(0);
    let enabled_names: Vec<String> = arr
        .into_iter()
        .flatten()
        .filter(|item| item["enabled"].as_bool() == Some(true))
        .filter_map(|item| item["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
        .collect();
    json!({
        "total": total,
        "enabled_count": enabled_names.len(),
        "enabled_names": enabled_names,
    })
}

fn newest_tasks(raw: &Value, cap: usize) -> Vec<Value> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    let mut indexed: Vec<(usize, Value)> = arr.iter().cloned().enumerate().collect();
    indexed.sort_by(|(idx_a, a), (idx_b, b)| {
        let key_a = (
            a["created_at"].as_i64().unwrap_or(0),
            a["updated_at"].as_i64().unwrap_or(0),
            *idx_a,
        );
        let key_b = (
            b["created_at"].as_i64().unwrap_or(0),
            b["updated_at"].as_i64().unwrap_or(0),
            *idx_b,
        );
        key_b.cmp(&key_a)
    });
    indexed.into_iter().take(cap).map(|(_, v)| v).collect()
}

// ------------------------------------------------------------------------------------------------ handlers

fn overview(call: &Call, _args: &Map<String, Value>) -> Outcome {
    let _caller = access::read_caller(call.scope)?;

    let agents_val = crate::server_agents::list_json()["agents"].clone();
    let agents = if agents_val.is_array() { agents_val } else { json!([]) };

    let tasks_json = crate::task_queue::list_json(None, None, None);
    let tasks = newest_tasks(&tasks_json["tasks"], OVERVIEW_TASK_CAP);

    let plans_val = crate::routines::api_get()["routines"].clone();
    let plans = if plans_val.is_array() { plans_val } else { json!([]) };

    let hooks = crate::server_hooks::list_json();
    let connections = json!({
        "mcp_servers": summarize_connection_group(&hooks, "mcp_servers"),
        "outbound_channels": summarize_connection_group(&hooks, "outbound"),
        "inbound_webhooks": summarize_connection_group(&hooks, "inbound"),
    });

    Ok(json!({
        "ok": true,
        "agents": agents,
        "tasks": tasks,
        "plans": plans,
        "connections": connections,
    }))
}

fn agents_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(
        args,
        "action",
        &["list", "spawn", "update", "pause", "resume", "delete", "memory_set", "memory_delete", "notify"],
    )?
    .ok_or_else(|| fail("invalid_request", "Pass `action` (list, spawn, update, pause, resume, delete, memory_set, memory_delete, or notify)."))?;

    if action == "list" {
        let _caller = access::read_caller(call.scope)?;
        return Ok(crate::server_agents::list_json());
    }

    match action.as_str() {
        "spawn" => spawn_agent(call, args),
        "update" => update_agent(call, args),
        "pause" | "resume" => {
            let _caller = check_director_writer(call, false, None)?;
            let raw_id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` for the target agent."))?;
            let id = resolve_agent_id(raw_id);
            let res = crate::server_agents::handle_post(&json!({"action": action, "id": id}));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Agent action failed.")));
            }
            crate::task_queue::wake_dispatcher();
            Ok(json!({"ok": true, "agent": res["agent"]}))
        }
        "delete" => {
            let _caller = check_director_writer(call, false, None)?;
            let raw_id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` for the target agent."))?;
            let target = crate::server_agents::find_by_name_or_id(raw_id)
                .ok_or_else(|| fail("invalid_request", format!("No autonomous agent matching `{raw_id}`.")))?;
            let card = CardSpec {
                title: "Delete autonomous agent".into(),
                text: format!("Permanently delete autonomous agent \"{}\" ({})?", target.name, target.id),
                allow: "Delete agent".into(),
            };
            let _caller = check_director_writer(call, false, Some(card))?;
            let res = crate::server_agents::handle_post(&json!({"action": "delete", "id": target.id}));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not delete agent.")));
            }
            crate::task_queue::wake_dispatcher();
            Ok(json!({
                "ok": true,
                "deleted_id": res["deleted_id"],
                "deleted_plans": res["deleted_plans"],
            }))
        }
        "memory_set" => {
            let _caller = check_director_writer(call, false, None)?;
            let raw_id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` for the target agent."))?;
            let id = resolve_agent_id(raw_id);
            let key = text(args, "key").ok_or_else(|| fail("invalid_request", "Pass `key` for memory_set."))?;
            let value = opt_text(args, "value")?.ok_or_else(|| fail("invalid_request", "Pass `value` for memory_set."))?;
            let res = crate::server_agents::handle_post(&json!({
                "action": "notepad_set",
                "id": id,
                "key": key,
                "value": value,
            }));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not save agent memory.")));
            }
            Ok(json!({"ok": true, "agent": res["agent"]}))
        }
        "memory_delete" => {
            let _caller = check_director_writer(call, false, None)?;
            let raw_id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` for the target agent."))?;
            let id = resolve_agent_id(raw_id);
            let key = text(args, "key").ok_or_else(|| fail("invalid_request", "Pass `key` for memory_delete."))?;
            let res = crate::server_agents::handle_post(&json!({
                "action": "notepad_delete",
                "id": id,
                "key": key,
            }));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not delete agent memory.")));
            }
            Ok(json!({"ok": true, "agent": res["agent"]}))
        }
        "notify" => {
            let caller = check_director_writer(call, false, None)?;
            let message = text(args, "message")
                .or_else(|| text(args, "value"))
                .ok_or_else(|| fail("invalid_request", "Pass `message` to notify the user."))?;
            let target_raw = opt_text(args, "id")?
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| caller.agent.agent_owner());
            let (agent_id, agent_name) = if let Some(ref raw) = target_raw {
                let ag = crate::server_agents::find_by_name_or_id(raw)
                    .ok_or_else(|| fail("invalid_request", format!("No autonomous agent matching `{raw}`.")))?;
                (ag.id, ag.name)
            } else if let Ok(dir) = crate::server_agents::ensure_director() {
                (dir.id, dir.name)
            } else {
                (String::new(), "Fridae".to_string())
            };
            let title = opt_text(args, "name")?
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| agent_name.clone());
            match crate::server_hooks::send_agent_message(&agent_id, &agent_name, &title, message) {
                Ok(count) => Ok(json!({
                    "ok": true,
                    "delivered_channels": count,
                    "agent_id": agent_id,
                    "agent_name": agent_name,
                })),
                Err(why) => Err(fail("invalid_request", why)),
            }
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}

fn spawn_agent(call: &Call, args: &Map<String, Value>) -> Outcome {
    let full_auto = opt_bool(args, "full_auto")?.unwrap_or(true);
    let has_schedule = args.get("schedule").is_some_and(|v| !v.is_null());
    let _caller = check_director_writer(call, full_auto || has_schedule, None)?;

    let name = text(args, "name").ok_or_else(|| fail("invalid_request", "Pass `name` to spawn an agent."))?;
    let role_summary = text(args, "role_summary").ok_or_else(|| fail("invalid_request", "Pass `role_summary` to spawn an agent."))?;
    let system_prompt = opt_text(args, "system_prompt")?;
    let projects = opt_string_list(args, "projects")?;
    let skills = opt_string_list(args, "skills")?;
    let ai = opt_text(args, "ai")?;
    let model = opt_text(args, "model")?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let effort = opt_choice(args, "effort", &["low", "medium", "high", "max"])?;
    let worktree_mode = opt_choice(args, "worktree_mode", &["per_task", "always", "off"])?.unwrap_or_else(|| "per_task".to_string());
    let concurrency = opt_int(args, "concurrency", 1, 4)?;
    let daily_token_cap = opt_int(args, "daily_token_cap", 0, i64::MAX)?;
    let max_run_minutes = opt_int(args, "max_run_minutes", 0, 240)?;
    let max_consecutive_failures = opt_int(args, "max_consecutive_failures", 0, 20)?;
    let schedule_prompt_opt = opt_text(args, "schedule_prompt")?;
    let pre_check = opt_text(args, "pre_check")?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let pre_check_mode = opt_choice(args, "pre_check_mode", &["on_change", "on_nonzero"])?;

    // Validate model, schedule_prompt, and schedule up-front before mutating the agent store.
    if let Some(m) = &model
        && !crate::expert_ai::model_id_ok(m)
    {
        return Err(fail("invalid_request", format!("Invalid model id `{m}`.")));
    }
    if let Some(sp) = &schedule_prompt_opt
        && sp.len() > MAX_SCHEDULE_PROMPT_BYTES
    {
        return Err(fail(
            "invalid_request",
            format!("`schedule_prompt` can be at most {MAX_SCHEDULE_PROMPT_BYTES} bytes."),
        ));
    }
    let norm_schedule = match args.get("schedule") {
        None | Some(Value::Null) => None,
        Some(v) => Some(normalize_schedule(v)?),
    };

    let mut body = Map::new();
    body.insert("action".into(), json!("create"));
    body.insert("name".into(), json!(name));
    body.insert("role_summary".into(), json!(role_summary));
    body.insert("worktree_mode".into(), json!(worktree_mode));
    body.insert("full_auto".into(), json!(full_auto));
    if let Some(sp) = &system_prompt {
        body.insert("system_prompt".into(), json!(sp));
    }
    if let Some(ps) = &projects {
        body.insert("projects".into(), json!(ps));
    }
    if let Some(sk) = &skills {
        body.insert("skills".into(), json!(sk));
    }
    if let Some(a) = &ai {
        body.insert("ai".into(), json!(a));
    }
    if let Some(m) = &model {
        body.insert("model".into(), json!(m));
    }
    if let Some(ef) = &effort {
        body.insert("effort".into(), json!(ef));
    }
    if let Some(c) = concurrency {
        body.insert("concurrency".into(), json!(c));
    }
    if let Some(cap) = daily_token_cap {
        body.insert("daily_token_cap".into(), json!(cap));
    }
    if let Some(mins) = max_run_minutes {
        body.insert("max_run_minutes".into(), json!(mins));
    }
    if let Some(fails) = max_consecutive_failures {
        body.insert("max_consecutive_failures".into(), json!(fails));
    }

    let created = crate::server_agents::handle_post(&Value::Object(body));
    if created["ok"] != true {
        return Err(fail("invalid_request", created["error"].as_str().unwrap_or("Could not spawn agent.")));
    }
    let agent = created["agent"].clone();
    let ag_id = agent["id"].as_str().unwrap_or("").to_string();

    if let Some(schedule) = norm_schedule {
        let sys_prompt_line = system_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("Persona & rules: {s}"))
            .unwrap_or_else(|| "Persona & rules: Follow your assigned role carefully.".to_string());
        let sched_prompt = schedule_prompt_opt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Run your assigned duties: {role_summary}"));
        let prompt = format!(
            "[Autonomous Bot: {name} ({ag_id})]\nRole: {role_summary}\n{sys_prompt_line}\n\nTask:\n{sched_prompt}"
        );
        let first_project = projects
            .as_ref()
            .and_then(|ps| ps.first())
            .filter(|p| crate::projects::known(p.as_str()))
            .cloned();
        let resolved_ai = agent["ai"].as_str().map(str::to_string).or_else(|| ai.clone());

        let mut plan_body = Map::new();
        plan_body.insert("action".into(), json!("create"));
        plan_body.insert("name".into(), json!(format!("{name} schedule")));
        plan_body.insert("agent_id".into(), json!(ag_id));
        plan_body.insert("enabled".into(), json!(true));
        plan_body.insert("schedule".into(), schedule);
        plan_body.insert("prompt".into(), json!(prompt));
        if let Some(ref pc) = pre_check {
            plan_body.insert("pre_check".into(), json!(pc));
        }
        if let Some(ref pcm) = pre_check_mode {
            plan_body.insert("pre_check_mode".into(), json!(pcm));
        }
        if let Some(sk) = &skills {
            plan_body.insert("skills".into(), json!(sk));
        }
        if let Some(proj) = first_project {
            plan_body.insert("project".into(), json!(proj));
        }
        if let Some(a) = &resolved_ai {
            plan_body.insert("ai".into(), json!(a));
        }
        if let Some(m) = &model {
            plan_body.insert("model".into(), json!(m));
        }
        if let Some(ef) = &effort {
            plan_body.insert("effort".into(), json!(ef));
        }
        plan_body.insert("full_auto".into(), json!(full_auto));
        plan_body.insert("notify".into(), json!(true));

        let plan_res = crate::routines::api_post(&Value::Object(plan_body));
        if plan_res["ok"] != true {
            let err = plan_res["error"]
                .as_str()
                .unwrap_or("Could not create linked schedule plan.");
            if !ag_id.is_empty() {
                let _ = crate::server_agents::handle_post(&json!({"action": "delete", "id": ag_id}));
            }
            crate::task_queue::wake_dispatcher();
            return Err(fail(
                "invalid_request",
                format!("Could not create schedule for spawned bot: {err}"),
            ));
        }
        crate::task_queue::wake_dispatcher();
        let plan = plan_res["routines"].as_array().and_then(|a| a.first()).cloned().unwrap_or(Value::Null);
        return Ok(json!({
            "ok": true,
            "agent": agent,
            "plan": plan,
        }));
    }

    crate::task_queue::wake_dispatcher();
    Ok(json!({
        "ok": true,
        "agent": agent,
    }))
}

fn update_agent(call: &Call, args: &Map<String, Value>) -> Outcome {
    let full_auto = opt_bool(args, "full_auto")?;
    let has_schedule = args.get("schedule").is_some_and(|v| !v.is_null());
    let _caller = check_director_writer(call, full_auto == Some(true) || has_schedule, None)?;

    let raw_id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` to update an agent."))?;
    let id = resolve_agent_id(raw_id);

    let mut body = Map::new();
    body.insert("action".into(), json!("update"));
    body.insert("id".into(), json!(id));

    if let Some(v) = opt_text(args, "name")? {
        body.insert("name".into(), json!(v));
    }
    if let Some(v) = opt_text(args, "role_summary")? {
        body.insert("role_summary".into(), json!(v));
    }
    if let Some(v) = opt_text(args, "system_prompt")? {
        body.insert("system_prompt".into(), json!(v));
    }
    if let Some(v) = opt_string_list(args, "projects")? {
        body.insert("projects".into(), json!(v));
    }
    if let Some(v) = opt_string_list(args, "skills")? {
        body.insert("skills".into(), json!(v));
    }
    if let Some(v) = opt_text(args, "ai")? {
        body.insert("ai".into(), json!(v));
    }
    if let Some(v) = opt_text(args, "model")? {
        let trimmed = v.trim();
        if !trimmed.is_empty() && !crate::expert_ai::model_id_ok(trimmed) {
            return Err(fail("invalid_request", format!("Invalid model id `{trimmed}`.")));
        }
        body.insert("model".into(), json!(trimmed));
    }
    if let Some(v) = opt_choice(args, "effort", &["low", "medium", "high", "max"])? {
        body.insert("effort".into(), json!(v));
    }
    if let Some(v) = opt_choice(args, "worktree_mode", &["per_task", "always", "off"])? {
        body.insert("worktree_mode".into(), json!(v));
    }
    if let Some(v) = full_auto {
        body.insert("full_auto".into(), json!(v));
    }
    if let Some(v) = opt_int(args, "concurrency", 1, 4)? {
        body.insert("concurrency".into(), json!(v));
    }
    if let Some(v) = opt_int(args, "daily_token_cap", 0, i64::MAX)? {
        body.insert("daily_token_cap".into(), json!(v));
    }
    if let Some(v) = opt_int(args, "max_run_minutes", 0, 240)? {
        body.insert("max_run_minutes".into(), json!(v));
    }
    if let Some(v) = opt_int(args, "max_consecutive_failures", 0, 20)? {
        body.insert("max_consecutive_failures".into(), json!(v));
    }

    let res = crate::server_agents::handle_post(&Value::Object(body));
    if res["ok"] != true {
        return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not update agent.")));
    }
    crate::task_queue::wake_dispatcher();
    Ok(json!({"ok": true, "agent": res["agent"]}))
}

fn jobs_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &["list", "enqueue", "cancel", "retry"])?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, enqueue, cancel, or retry)."))?;

    if action == "list" {
        let _caller = access::read_caller(call.scope)?;
        let agent_f = text(args, "agent_id").map(resolve_agent_id);
        let state_f = opt_choice(args, "state", &VALID_JOB_STATES)?;
        let project_f = text(args, "project");
        return Ok(crate::task_queue::list_json(agent_f.as_deref(), state_f.as_deref(), project_f));
    }

    match action.as_str() {
        "enqueue" => {
            let verify_cmd = opt_text(args, "verify_cmd")?
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let _caller = check_director_writer(call, verify_cmd.is_some(), None)?;

            let title = text(args, "title").ok_or_else(|| fail("invalid_request", "Pass `title` to enqueue a job."))?;
            let prompt = text(args, "prompt").ok_or_else(|| fail("invalid_request", "Pass `prompt` to enqueue a job."))?;
            let agent_id = match opt_text(args, "agent_id")? {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        let found = crate::server_agents::find_by_name_or_id(trimmed)
                            .ok_or_else(|| fail("invalid_request", format!("No autonomous agent matching `{trimmed}`.")))?;
                        Some(found.id)
                    }
                }
                None => None,
            };
            let project = opt_text(args, "project")?;
            let priority = opt_choice(args, "priority", &["urgent", "high", "normal", "low"])?;
            let worktree = opt_bool(args, "worktree")?;
            let verify_mode = opt_choice(args, "verify_mode", &["none", "command", "critic", "command_then_critic"])?;
            let depends_on = opt_string_list(args, "depends_on")?;

            let mut body = Map::new();
            body.insert("action".into(), json!("enqueue"));
            body.insert("title".into(), json!(title));
            body.insert("prompt".into(), json!(prompt));
            if let Some(aid) = agent_id {
                body.insert("agent_id".into(), json!(aid));
            }
            if let Some(p) = project {
                body.insert("project".into(), json!(p));
            }
            if let Some(pr) = priority {
                body.insert("priority".into(), json!(pr));
            }
            if let Some(wt) = worktree {
                body.insert("worktree".into(), json!(wt));
            }
            if let Some(vc) = verify_cmd {
                body.insert("verify_cmd".into(), json!(vc));
            }
            if let Some(vm) = verify_mode {
                body.insert("verify_mode".into(), json!(vm));
            }
            if let Some(deps) = depends_on {
                body.insert("depends_on".into(), json!(deps));
            }

            let res = crate::task_queue::handle_post(&Value::Object(body));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not enqueue job.")));
            }
            crate::task_queue::wake_dispatcher();
            crate::agents::BUS.put("tasks_changed", json!({}));
            Ok(res)
        }
        "cancel" | "retry" => {
            let _caller = check_director_writer(call, false, None)?;
            let id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` for the target job."))?;
            let res = crate::task_queue::handle_post(&json!({"action": action, "id": id}));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Job action failed.")));
            }
            crate::task_queue::wake_dispatcher();
            crate::agents::BUS.put("tasks_changed", json!({}));
            Ok(res)
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}

fn plans_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &["list", "create", "toggle", "run_now", "delete"])?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, create, toggle, run_now, or delete)."))?;

    if action == "list" {
        let _caller = access::read_caller(call.scope)?;
        let snap = crate::routines::api_get();
        let plans = snap["routines"].as_array().cloned().unwrap_or_default();
        return Ok(json!({"ok": true, "plans": plans}));
    }

    match action.as_str() {
        "create" => {
            let full_auto = opt_bool(args, "full_auto")?.unwrap_or(true);
            let pre_check = opt_text(args, "pre_check")?
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let pre_check_mode = opt_choice(args, "pre_check_mode", &["on_change", "on_nonzero"])?;
            let _caller = check_director_writer(call, full_auto || pre_check.is_some(), None)?;

            let name = text(args, "name").ok_or_else(|| fail("invalid_request", "Pass `name` to create a plan."))?;
            let prompt = text(args, "prompt").ok_or_else(|| fail("invalid_request", "Pass `prompt` to create a plan."))?;
            let agent_id = match opt_text(args, "agent_id")? {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        _caller.agent.agent_owner().filter(|aid| crate::server_agents::get(aid).is_some())
                    } else {
                        let found = crate::server_agents::find_by_name_or_id(trimmed)
                            .ok_or_else(|| fail("invalid_request", format!("No autonomous agent matching `{trimmed}`.")))?;
                        Some(found.id)
                    }
                }
                None => _caller.agent.agent_owner().filter(|aid| crate::server_agents::get(aid).is_some()),
            };
            let enabled = opt_bool(args, "enabled")?.unwrap_or(true);
            let notify = opt_bool(args, "notify")?.unwrap_or(true);
            let project = opt_text(args, "project")?;
            let skills = opt_string_list(args, "skills")?;
            let ai = opt_text(args, "ai")?;
            let model = opt_text(args, "model")?
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(m) = &model
                && !crate::expert_ai::model_id_ok(m)
            {
                return Err(fail("invalid_request", format!("Invalid model id `{m}`.")));
            }
            let effort = opt_choice(args, "effort", &["low", "medium", "high", "max"])?;
            let schedule = match args.get("schedule") {
                None | Some(Value::Null) => None,
                Some(v) => Some(normalize_schedule(v)?),
            };

            let mut body = Map::new();
            body.insert("action".into(), json!("create"));
            body.insert("name".into(), json!(name));
            body.insert("prompt".into(), json!(prompt));
            body.insert("enabled".into(), json!(enabled));
            body.insert("full_auto".into(), json!(full_auto));
            body.insert("notify".into(), json!(notify));
            if let Some(aid) = agent_id {
                body.insert("agent_id".into(), json!(aid));
            }
            if let Some(s) = schedule {
                body.insert("schedule".into(), s);
            }
            if let Some(p) = project {
                body.insert("project".into(), json!(p));
            }
            if let Some(sk) = skills {
                body.insert("skills".into(), json!(sk));
            }
            if let Some(pc) = pre_check {
                body.insert("pre_check".into(), json!(pc));
            }
            if let Some(pcm) = pre_check_mode {
                body.insert("pre_check_mode".into(), json!(pcm));
            }
            if let Some(a) = ai {
                body.insert("ai".into(), json!(a));
            }
            if let Some(m) = model {
                body.insert("model".into(), json!(m));
            }
            if let Some(ef) = effort {
                body.insert("effort".into(), json!(ef));
            }

            let res = crate::routines::api_post(&Value::Object(body));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not create plan.")));
            }
            let plan = res["routines"].as_array().and_then(|a| a.first()).cloned().unwrap_or(Value::Null);
            Ok(json!({"ok": true, "plan": plan}))
        }
        "toggle" => {
            let _caller = check_director_writer(call, false, None)?;
            let id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` to toggle a plan."))?;
            let enabled = opt_bool(args, "enabled")?;
            let mut body = Map::new();
            body.insert("action".into(), json!("toggle"));
            body.insert("id".into(), json!(id));
            if let Some(en) = enabled {
                body.insert("enabled".into(), json!(en));
            }
            let res = crate::routines::api_post(&Value::Object(body));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not toggle plan.")));
            }
            let plan = res["routines"]
                .as_array()
                .and_then(|a| a.iter().find(|r| r["id"].as_str() == Some(id)))
                .cloned()
                .unwrap_or(Value::Null);
            Ok(json!({"ok": true, "plan": plan}))
        }
        "run_now" => {
            let _caller = check_director_writer(call, false, None)?;
            let id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` to run a plan."))?;
            let snap = crate::routines::api_get();
            let target = snap["routines"]
                .as_array()
                .and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(id)));
            let needs_full = target.is_some_and(|r| {
                r["full_auto"].as_bool() == Some(true)
                    || r["pre_check"].as_str().map(str::trim).is_some_and(|s| !s.is_empty())
            });
            if needs_full {
                let _caller = check_director_writer(call, true, None)?;
            }
            let res = crate::routines::api_post(&json!({"action": "run_now", "id": id}));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not start plan.")));
            }
            let plan = res["routines"]
                .as_array()
                .and_then(|a| a.iter().find(|r| r["id"].as_str() == Some(id)))
                .cloned()
                .unwrap_or(Value::Null);
            Ok(json!({"ok": true, "plan": plan}))
        }
        "delete" => {
            let _caller = check_director_writer(call, false, None)?;
            let id = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` to delete a plan."))?;
            let snap = crate::routines::api_get();
            let target = snap["routines"]
                .as_array()
                .and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(id)))
                .ok_or_else(|| fail("invalid_request", format!("No recurring plan matching `{id}`.")))?;
            let plan_name = target["name"].as_str().unwrap_or(id);
            let card = CardSpec {
                title: "Delete recurring plan".into(),
                text: format!("Permanently delete recurring plan \"{plan_name}\" ({id})?"),
                allow: "Delete plan".into(),
            };
            let _caller = check_director_writer(call, false, Some(card))?;
            let res = crate::routines::api_post(&json!({"action": "delete", "id": id}));
            if res["ok"] != true {
                return Err(fail("invalid_request", res["error"].as_str().unwrap_or("Could not delete plan.")));
            }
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
