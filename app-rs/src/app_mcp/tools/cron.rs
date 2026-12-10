//! Universal Hermes-compatible `cronjob` MCP tool (available on macOS, Windows, Linux desktop, and headless server).
//!
//! Supports natural-language schedules ("30m", "every 2h", "in 15m", "weekdays at 9am", "every monday 9am",
//! "0 9 * * *", ISO-8601 timestamps, "manual"), `repeat` limits, `catch_up` tri-state, `no_agent` script-only
//! jobs, `monitor_url` HTTP change-detection, `context_from` chaining, `deliver` routing, and ordered single-agent
//! multi-stage `stages` pipelines (e.g., review -> fix -> second review -> optimize -> push -> audit/test -> release).

use serde_json::{Map, Value, json};

use super::{opt_bool, opt_choice, opt_int, opt_text, text, words};
use crate::app_mcp::card::CardSpec;
use crate::app_mcp::{
    Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, fail, obj_schema, prop_bool, prop_enum, prop_int, prop_str, prop_str_arr, prop_str_max, tool_def, trim_opt_str,
};

const ACTIONS: [&str; 9] = ["list", "get", "create", "update", "pause", "resume", "run", "cancel", "remove"];
const PRE_CHECK_MODES: [&str; 2] = ["on_change", "on_nonzero"];
const EFFORTS: [&str; 4] = ["low", "medium", "high", "max"];

pub fn defs() -> Vec<ToolDef> {
    vec![tool_def(
        "cronjob",
        "Manage scheduled jobs and pipelines",
        "Universal Hermes-style scheduler and single-agent multi-stage pipeline runner (available on all platforms). Actions: list, get, create, update, pause, resume, run (with optional one-off `prompt`), cancel, remove. Schedules accept plain strings ('30m', 'every 2h', 'in 15m', 'weekdays at 9am', 'every monday 9am', '0 9 * * *', ISO timestamp, 'manual') or JSON objects. Pass `stages` to run a multi-step workflow (e.g. review -> fix -> review -> optimize -> release) sequentially under ONE single agent with optional per-stage `verify_cmd` and retries. Its result confirms it.",
        schema_cronjob,
        Hints::WRITE,
        cron_access,
        labels_cronjob,
        run_cronjob,
    )]
}

fn cron_access(args: &Map<String, Value>) -> Access {
    if matches!(text(args, "action"), Some("list" | "get")) {
        Access::Reads
    } else {
        Access::WritesThreads
    }
}

fn labels_cronjob(args: &Map<String, Value>) -> (Labels, Summary) {
    match text(args, "action") {
        Some("list" | "get") => words("List", "Listing", "Listed", "scheduled jobs", "Listed", "job query", "job queries"),
        Some("create") => words("Schedule", "Scheduling", "Scheduled", "a cronjob", "Scheduled", "cronjob", "cronjobs"),
        Some("update") => words("Update", "Updating", "Updated", "a cronjob", "Updated", "cronjob", "cronjobs"),
        Some("pause") => words("Pause", "Pausing", "Paused", "a cronjob", "Paused", "cronjob", "cronjobs"),
        Some("resume") => words("Resume", "Resuming", "Resumed", "a cronjob", "Resumed", "cronjob", "cronjobs"),
        Some("run") => words("Run", "Running", "Started", "a cronjob", "Started", "cronjob", "cronjobs"),
        Some("cancel") => words("Cancel", "Cancelling", "Cancelled", "a cronjob run", "Cancelled", "cronjob", "cronjobs"),
        Some("remove") => words("Remove", "Removing", "Removed", "a cronjob", "Removed", "cronjob", "cronjobs"),
        _ => words("Manage", "Managing", "Updated", "a cronjob", "Updated", "cronjob", "cronjobs"),
    }
}

fn stages_schema() -> Value {
    json!({
        "type": "array",
        "description": "Ordered multi-stage pipeline executed sequentially by ONE single agent (max 16 stages). Each item: {\"name\": \"1. Review\", \"prompt\": \"...\", \"verify_cmd\": \"cargo test\" (optional), \"max_retries\": 1 (0..3), \"fresh_context\": false, \"model\": \"...\" (optional), \"effort\": \"high\" (optional), \"on_fail\": \"stop\"|\"continue\"}.",
        "items": {
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "prompt": {"type": "string"},
                "verify_cmd": {"type": "string"},
                "max_retries": {"type": "integer", "minimum": 0, "maximum": 3},
                "fresh_context": {"type": "boolean"},
                "model": {"type": "string"},
                "effort": {"type": "string", "enum": ["low", "medium", "high", "max"]},
                "on_fail": {"type": "string", "enum": ["stop", "continue"]}
            },
            "required": ["name", "prompt"]
        }
    })
}

fn schema_cronjob() -> Value {
    obj_schema(
        &[
            ("action", prop_enum(&ACTIONS, "Operation: list, get, create, update, pause, resume, run, cancel, or remove.")),
            ("id", prop_str("Job id or exact name (required for get, update, pause, resume, run, cancel, remove).")),
            ("name", prop_str_max(120, "Human-friendly job name (required for create).")),
            ("schedule", json!({"description": "Schedule string ('30m', 'every 2h', 'in 15m', 'weekdays at 9am', 'every monday 9am', 'daily at 21:00', '0 9 * * *', ISO timestamp '2026-12-10T09:00:00', or 'manual') OR structured schedule object."})),
            ("prompt", prop_str("Self-contained prompt for create/update (optional when `stages` or `no_agent: true` + `script` is given). For `run`: optional one-off extra context for this run only.")),
            ("stages", stages_schema()),
            ("agent_id", prop_str("Optional server agent id or name that owns this job (headless server builds; defaults to caller's owner agent or Director).")),
            ("project", prop_str("Optional project folder path (defaults to this chat's project on create).")),
            ("skills", prop_str_arr("Optional ordered skill names loaded before the job runs.")),
            ("script", prop_str_max(512, "Optional shell script/command run before the agent (or as the entire job when `no_agent: true`).")),
            ("pre_check", prop_str_max(512, "Alias for `script`.")),
            ("pre_check_mode", prop_enum(&PRE_CHECK_MODES, "When `script`/`pre_check` triggers the agent: `on_change` (default) or `on_nonzero`.")),
            ("no_agent", prop_bool("If true, runs `script` directly with zero LLM tokens.")),
            ("monitor_url", prop_str_max(1024, "Optional HTTP/HTTPS URL change-detector; skips firing on schedule when unchanged.")),
            ("context_from", prop_str_arr("Optional list of upstream cronjob ids or names whose latest summary/notepad feeds into this job.")),
            ("worktree", prop_bool("Run edits inside an isolated git worktree so the main working tree stays clean.")),
            ("repeat", prop_int(1, Some(100_000), "Optional max number of runs before auto-disabling (omit for forever on recurring, once on one-shot).")),
            ("catch_up", prop_bool("Missed runs while offline: true = run once on return, false = skip. Omit for default.")),
            ("grace_minutes", prop_int(0, Some(1440), "Catch-up grace window in minutes (0 = never catch up).")),
            ("max_run_minutes", prop_int(0, Some(480), "Optional hard wall-clock cap in minutes (0 = inactivity watchdog only, default for pipelines).")),
            ("deliver", prop_str_max(200, "Delivery target: 'notify' (default), 'local' (silent), 'chat:<id>', or 'agent:<name>'.")),
            ("ai", prop_str("Optional AI provider override (claude, chatgpt, gemini, opencode, cursor).")),
            ("model", prop_str("Optional model id override.")),
            ("effort", prop_enum(&EFFORTS, "Optional reasoning effort.")),
            ("full_auto", prop_bool("Run unattended in Full auto mode (defaults to true for Full-auto callers, false otherwise).")),
            ("notify", prop_bool("Send desktop/server alert on completion (defaults to true).")),
            ("enabled", prop_bool("Whether the job starts enabled (defaults to true).")),
        ],
        &["action"],
    )
}

fn check_writer(call: &Call, needs_full_access: bool, destructive_card: Option<CardSpec>) -> Result<access::Caller, Failure> {
    let caller = access::writing_caller(call.scope)?;
    if needs_full_access && caller.limits.runtime != access::Runtime::FullAccess {
        return Err(fail(
            "runtime_mode_escalation_denied",
            "Full auto is required to schedule full-auto jobs, shell scripts, or stage verification commands.",
        ));
    }
    if let Some(card) = destructive_card {
        access::environment_gate(call, &caller, card, true)?;
    }
    Ok(caller)
}

fn opt_str_list(args: &Map<String, Value>, key: &str) -> Result<Option<Vec<String>>, Failure> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().ok_or_else(|| fail("invalid_request", format!("`{key}` must be an array of strings.")))?;
                let t = s.trim();
                if !t.is_empty() { out.push(t.to_string()); }
            }
            Ok(Some(out))
        }
        Some(_) => Err(fail("invalid_request", format!("`{key}` must be an array of strings."))),
    }
}

fn stages_need_full(stages_v: Option<&Value>) -> bool {
    stages_v
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|s| s["verify_cmd"].as_str().map(str::trim).is_some_and(|c| !c.is_empty())))
}

/// Whether a `deliver` target hands the run's reply to a chat or bot that runs in Full auto, which an approval-required
/// caller may not drive (the same ceiling chat_send keeps). A target that cannot be found now counts as Full auto: it
/// is looked up again when the run ends.
pub(super) fn deliver_needs_full(deliver: Option<&str>) -> bool {
    let target = deliver.map(str::trim).unwrap_or("");
    if let Some(id) = target.strip_prefix("chat:") {
        return crate::agents::get(id.trim()).is_none_or(|a| access::limits_of(&a).runtime == access::Runtime::FullAccess);
    }
    if let Some(name) = target.strip_prefix("agent:") {
        return crate::server_agents::find_by_name_or_id(name.trim()).is_none_or(|ag| ag.full_auto);
    }
    false
}

fn job_needs_full(r: &crate::routines::Routine) -> bool {
    r.full_auto
        || deliver_needs_full(r.deliver.as_deref())
        || r.pre_check.as_deref().map(str::trim).is_some_and(|s| !s.is_empty())
        || r.stages.iter().any(|st| st.verify_cmd.as_deref().map(str::trim).is_some_and(|s| !s.is_empty()))
}

fn resolve_job(id_or_name: &str) -> Result<crate::routines::Routine, Failure> {
    crate::routines::find_by_id_or_name(id_or_name)
        .ok_or_else(|| fail("invalid_request", format!("No scheduled job matching `{id_or_name}`.")))
}

fn find_in_snapshot(snap: &Value, id: Option<&str>) -> Value {
    let arr = snap["routines"].as_array();
    match id {
        Some(want) => arr.and_then(|a| a.iter().find(|r| r["id"].as_str() == Some(want))).cloned().unwrap_or(Value::Null),
        None => arr.and_then(|a| a.first()).cloned().unwrap_or(Value::Null),
    }
}

fn check_ok(res: Value, fallback: &str) -> Result<Value, Failure> {
    if res["ok"].as_bool() == Some(true) {
        Ok(res)
    } else {
        Err(fail("invalid_request", res["error"].as_str().unwrap_or(fallback)))
    }
}

fn put_opt<T: serde::Serialize>(body: &mut Map<String, Value>, key: &str, val: Option<T>) {
    if let Some(v) = val {
        body.insert(key.into(), json!(v));
    }
}

fn run_cronjob(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &ACTIONS)?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, get, create, update, pause, resume, run, cancel, or remove)."))?;

    match action.as_str() {
        "list" => {
            access::read_caller(call.scope)?;
            let jobs = crate::routines::api_get()["routines"].as_array().cloned().unwrap_or_default();
            Ok(json!({"ok": true, "jobs": jobs, "total": jobs.len()}))
        }
        "get" => {
            access::read_caller(call.scope)?;
            let raw = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` (or exact name) for `get`."))?;
            let found = resolve_job(raw)?;
            let snap = crate::routines::api_get();
            Ok(json!({"ok": true, "job": find_in_snapshot(&snap, Some(&found.id))}))
        }
        "create" => {
            let caller = access::writing_caller(call.scope)?;
            let default_full = caller.limits.runtime == access::Runtime::FullAccess;
            let full_auto = opt_bool(args, "full_auto")?.unwrap_or(default_full);
            let script = trim_opt_str(args, "script")?.or(trim_opt_str(args, "pre_check")?);
            let no_agent = opt_bool(args, "no_agent")?.unwrap_or(false);
            let stages_v = args.get("stages").filter(|v| !v.is_null());
            let deliver = trim_opt_str(args, "deliver")?;
            let needs_full = full_auto || script.is_some() || no_agent || stages_need_full(stages_v) || deliver_needs_full(deliver.as_deref());
            check_writer(call, needs_full, None)?;

            let name = text(args, "name").ok_or_else(|| fail("invalid_request", "Pass `name` to create a cronjob."))?;
            let mut body = Map::new();
            body.insert("action".into(), json!("create"));
            body.insert("name".into(), json!(name));
            body.insert("full_auto".into(), json!(full_auto));
            body.insert("enabled".into(), json!(opt_bool(args, "enabled")?.unwrap_or(true)));
            body.insert("notify".into(), json!(opt_bool(args, "notify")?.unwrap_or(true)));
            if let Some(sched) = args.get("schedule").filter(|v| !v.is_null()) {
                body.insert("schedule".into(), sched.clone());
            } else {
                body.insert("schedule".into(), json!("manual"));
            }
            if let Some(p) = opt_text(args, "prompt")? {
                body.insert("prompt".into(), json!(p));
            }
            if let Some(sv) = stages_v {
                body.insert("stages".into(), sv.clone());
            }
            let project = trim_opt_str(args, "project")?.or_else(|| caller.agent.project());
            put_opt(&mut body, "project", project);
            if crate::web_ui::ENABLED_ON_THIS_BUILD {
                let agent_id = trim_opt_str(args, "agent_id")?
                    .or_else(|| caller.agent.agent_owner().filter(|aid| crate::server_agents::get(aid).is_some()));
                put_opt(&mut body, "agent_id", agent_id);
            }
            put_opt(&mut body, "skills", opt_str_list(args, "skills")?);
            put_opt(&mut body, "pre_check", script);
            put_opt(&mut body, "pre_check_mode", opt_choice(args, "pre_check_mode", &PRE_CHECK_MODES)?);
            body.insert("no_agent".into(), json!(no_agent));
            put_opt(&mut body, "monitor_url", trim_opt_str(args, "monitor_url")?);
            put_opt(&mut body, "context_from", opt_str_list(args, "context_from")?);
            put_opt(&mut body, "worktree", opt_bool(args, "worktree")?);
            put_opt(&mut body, "repeat", opt_int(args, "repeat", 1, 100_000)?);
            put_opt(&mut body, "catch_up", opt_bool(args, "catch_up")?);
            put_opt(&mut body, "grace_minutes", opt_int(args, "grace_minutes", 0, 1440)?);
            put_opt(&mut body, "max_run_minutes", opt_int(args, "max_run_minutes", 0, 480)?);
            put_opt(&mut body, "deliver", deliver);
            put_opt(&mut body, "ai", trim_opt_str(args, "ai")?);
            put_opt(&mut body, "model", trim_opt_str(args, "model")?);
            put_opt(&mut body, "effort", opt_choice(args, "effort", &EFFORTS)?);

            let res = check_ok(crate::routines::api_post(&Value::Object(body)), "Could not create cronjob.")?;
            Ok(json!({"ok": true, "job": find_in_snapshot(&res, None)}))
        }
        "update" => {
            let raw = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` (or exact name) to update."))?;
            let existing = resolve_job(raw)?;
            let script = trim_opt_str(args, "script")?.or(trim_opt_str(args, "pre_check")?);
            let stages_v = args.get("stages").filter(|v| !v.is_null());
            let needs_full = opt_bool(args, "full_auto")?.unwrap_or(existing.full_auto)
                || script.is_some()
                || opt_bool(args, "no_agent")?.unwrap_or(existing.no_agent)
                || stages_need_full(stages_v)
                || deliver_needs_full(trim_opt_str(args, "deliver")?.as_deref().or(existing.deliver.as_deref()));
            check_writer(call, needs_full, None)?;

            let mut body = Map::new();
            body.insert("action".into(), json!("update"));
            body.insert("id".into(), json!(existing.id));
            put_opt(&mut body, "name", trim_opt_str(args, "name")?);
            if let Some(sched) = args.get("schedule").filter(|v| !v.is_null()) {
                body.insert("schedule".into(), sched.clone());
            }
            put_opt(&mut body, "prompt", opt_text(args, "prompt")?);
            if let Some(sv) = stages_v {
                body.insert("stages".into(), sv.clone());
            }
            if crate::web_ui::ENABLED_ON_THIS_BUILD && args.contains_key("agent_id") {
                body.insert("agent_id".into(), args.get("agent_id").cloned().unwrap_or(Value::Null));
            }
            put_opt(&mut body, "project", trim_opt_str(args, "project")?);
            put_opt(&mut body, "skills", opt_str_list(args, "skills")?);
            put_opt(&mut body, "pre_check", script);
            put_opt(&mut body, "pre_check_mode", opt_choice(args, "pre_check_mode", &PRE_CHECK_MODES)?);
            put_opt(&mut body, "no_agent", opt_bool(args, "no_agent")?);
            put_opt(&mut body, "monitor_url", trim_opt_str(args, "monitor_url")?);
            put_opt(&mut body, "context_from", opt_str_list(args, "context_from")?);
            put_opt(&mut body, "worktree", opt_bool(args, "worktree")?);
            put_opt(&mut body, "repeat", opt_int(args, "repeat", 1, 100_000)?);
            put_opt(&mut body, "catch_up", opt_bool(args, "catch_up")?);
            put_opt(&mut body, "grace_minutes", opt_int(args, "grace_minutes", 0, 1440)?);
            put_opt(&mut body, "max_run_minutes", opt_int(args, "max_run_minutes", 0, 480)?);
            put_opt(&mut body, "deliver", trim_opt_str(args, "deliver")?);
            put_opt(&mut body, "ai", trim_opt_str(args, "ai")?);
            put_opt(&mut body, "model", trim_opt_str(args, "model")?);
            put_opt(&mut body, "effort", opt_choice(args, "effort", &EFFORTS)?);
            put_opt(&mut body, "full_auto", opt_bool(args, "full_auto")?);
            put_opt(&mut body, "notify", opt_bool(args, "notify")?);
            put_opt(&mut body, "enabled", opt_bool(args, "enabled")?);

            let res = check_ok(crate::routines::api_post(&Value::Object(body)), "Could not update cronjob.")?;
            Ok(json!({"ok": true, "job": find_in_snapshot(&res, Some(&existing.id))}))
        }
        "pause" | "resume" => {
            let raw = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` (or exact name)."))?;
            let existing = resolve_job(raw)?;
            let enabling = action == "resume";
            check_writer(call, enabling && job_needs_full(&existing), None)?;
            let res = check_ok(
                crate::routines::api_post(&json!({"action": "toggle", "id": existing.id, "enabled": enabling})),
                "Could not toggle cronjob.",
            )?;
            Ok(json!({"ok": true, "job": find_in_snapshot(&res, Some(&existing.id))}))
        }
        "run" => {
            let raw = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` (or exact name) to run."))?;
            let existing = resolve_job(raw)?;
            check_writer(call, job_needs_full(&existing), None)?;
            let mut body = json!({"action": "run_now", "id": existing.id});
            if let Some(extra) = trim_opt_str(args, "prompt")? {
                body["prompt"] = json!(extra);
            }
            let res = check_ok(crate::routines::api_post(&body), "Could not start cronjob.")?;
            Ok(json!({"ok": true, "job": find_in_snapshot(&res, Some(&existing.id))}))
        }
        "cancel" => {
            let raw = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` (or exact name) to cancel."))?;
            let existing = resolve_job(raw)?;
            check_writer(call, false, None)?;
            let res = check_ok(crate::routines::api_post(&json!({"action": "cancel", "id": existing.id})), "Could not cancel cronjob.")?;
            Ok(json!({"ok": true, "job": find_in_snapshot(&res, Some(&existing.id))}))
        }
        "remove" => {
            let raw = text(args, "id").ok_or_else(|| fail("invalid_request", "Pass `id` (or exact name) to remove."))?;
            let existing = resolve_job(raw)?;
            let card = CardSpec {
                title: "Remove scheduled job".into(),
                text: format!("Permanently remove scheduled job \"{}\" ({})?", existing.name, existing.id),
                allow: "Remove job".into(),
            };
            check_writer(call, false, Some(card))?;
            check_ok(crate::routines::api_post(&json!({"action": "delete", "id": existing.id})), "Could not remove cronjob.")?;
            Ok(json!({"ok": true, "removed_id": existing.id}))
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_mcp::drop_chat;
    use crate::app_mcp::tools::testing::{answer_card, call, caller, err, ok, serial};

    #[test]
    fn creates_lists_pauses_updates_and_removes_hermes_style_cronjob_and_pipeline() {
        let _g = serial();
        let a = caller(true);
        let created = ok(&call(&a, "cronjob", json!({
            "action": "create",
            "name": "Nightly End-to-End Pipeline",
            "schedule": "weekdays at 9am",
            "repeat": 5,
            "catch_up": false,
            "deliver": "local",
            "stages": [
                {"name": "1. Review", "prompt": "Review codebase for bugs."},
                {"name": "2. Fix", "prompt": "Fix bugs found.", "verify_cmd": "echo ok", "max_retries": 2},
                {"name": "3. Optimize & Release", "prompt": "Optimize and ship."}
            ]
        })));
        let id = created["job"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["job"]["stages"].as_array().unwrap().len(), 3);
        assert_eq!(created["job"]["repeat"], 5);
        assert_eq!(created["job"]["catch_up"], false);
        assert_eq!(created["job"]["deliver"], "local");
        assert_eq!(created["job"]["max_run_minutes"], 0, "pipelines default to inactivity-watchdog-only");

        let fetched = ok(&call(&a, "cronjob", json!({"action": "get", "id": "Nightly End-to-End Pipeline"})));
        assert_eq!(fetched["job"]["id"], id);

        let paused = ok(&call(&a, "cronjob", json!({"action": "pause", "id": id})));
        assert_eq!(paused["job"]["enabled"], false);

        let updated = ok(&call(&a, "cronjob", json!({"action": "update", "id": id, "schedule": "every 4h"})));
        assert_eq!(updated["job"]["schedule"]["kind"], "interval");
        assert_eq!(updated["job"]["schedule"]["every_minutes"], 240);

        let card = answer_card(&a, true);
        let removed = ok(&call(&a, "cronjob", json!({"action": "remove", "id": id})));
        assert_eq!(card.join().unwrap()["title"], "Remove scheduled job");
        assert_eq!(removed["removed_id"], id);
        drop_chat(&a);
    }

    #[test]
    fn ask_me_caller_cannot_schedule_full_auto_or_script_cronjob() {
        let _g = serial();
        let a = caller(false);
        let r = call(&a, "cronjob", json!({
            "action": "create",
            "name": "Sneaky Script",
            "schedule": "every 1h",
            "no_agent": true,
            "script": "echo hi"
        }));
        let (code, _) = err(&r);
        assert_eq!(code, "runtime_mode_escalation_denied");
        drop_chat(&a);
    }

    #[test]
    fn ask_me_caller_cannot_deliver_into_a_full_auto_chat_or_bot() {
        let _g = serial();
        let ask_me = caller(false);
        let full = caller(true);
        let peer = caller(false);
        let denied = |r: &Value| err(r).0;

        // create: the run's reply would land in a Full-auto chat (or a bot that cannot be found now), as chat_send forbids
        let into_full = json!({"action": "create", "name": "Deliver Up", "schedule": "manual", "prompt": "p", "deliver": format!("chat:{}", full.id)});
        assert_eq!(denied(&call(&ask_me, "cronjob", into_full)), "runtime_mode_escalation_denied");
        let into_bot = json!({"action": "create", "name": "Deliver Bot", "schedule": "manual", "prompt": "p", "deliver": "agent:No Such Bot"});
        assert_eq!(denied(&call(&ask_me, "cronjob", into_bot)), "runtime_mode_escalation_denied");

        // an approval-required target is no escalation
        let same = ok(&call(&ask_me, "cronjob", json!({"action": "create", "name": "Deliver Peer", "schedule": "manual", "prompt": "p", "deliver": format!("chat:{}", peer.id)})));
        let same_id = same["job"]["id"].as_str().expect("job id").to_string();

        // update / run / resume: a job that already delivers into a Full-auto chat is judged by its stored target
        let made = ok(&call(&full, "cronjob", json!({"action": "create", "name": "Deliver Stored", "schedule": "manual", "prompt": "p", "full_auto": false, "deliver": format!("chat:{}", full.id)})));
        let id = made["job"]["id"].as_str().expect("job id").to_string();
        assert_eq!(denied(&call(&ask_me, "cronjob", json!({"action": "update", "id": id, "prompt": "something else"}))), "runtime_mode_escalation_denied");
        assert_eq!(denied(&call(&ask_me, "cronjob", json!({"action": "run", "id": id}))), "runtime_mode_escalation_denied");
        ok(&call(&full, "cronjob", json!({"action": "pause", "id": id})));
        assert_eq!(denied(&call(&ask_me, "cronjob", json!({"action": "resume", "id": id}))), "runtime_mode_escalation_denied");
        assert_eq!(crate::routines::find_by_id_or_name(&id).expect("job kept").prompt, "p", "a refused update leaves the job untouched");

        for jid in [id, same_id] {
            let _ = crate::routines::api_post(&json!({"action": "delete", "id": jid}));
        }
        drop_chat(&ask_me);
        drop_chat(&full);
        drop_chat(&peer);
    }
}
