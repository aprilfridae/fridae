//! Durable background jobs for ordinary chats.
use serde_json::{Map, Value, json};

use super::{opt_bool, opt_choice, opt_text, text, words};

use crate::app_mcp::{
    Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, fail, obj_schema, prop_bool, prop_enum, prop_str, prop_str_arr, prop_str_max, tool_def, trim_opt_str,
};

const VALID_JOB_STATES: [&str; 8] = ["queued", "claimed", "running", "verifying", "blocked", "done", "failed", "cancelled"];

fn job_access(args: &Map<String, Value>) -> Access {
    if text(args, "action") == Some("list") { Access::Reads } else { Access::WritesThreads }
}
fn check_writer(call: &Call) -> Result<access::Caller, Failure> {
    let caller = access::writing_caller(call.scope)?;
    if call.scope.subagent || caller.agent.is_subagent() {
        return Err(fail("capability_denied", "Helper and subagent chats cannot mutate background jobs."));
    }
    Ok(caller)
}

pub fn defs() -> Vec<ToolDef> {
    if !crate::web_ui::ENABLED_ON_THIS_BUILD { return vec![]; }
    vec![tool_def("background_jobs", "Manage background jobs", "List, enqueue, cancel, or retry background jobs with optional dependencies, worktree isolation and verification.", schema_jobs, Hints::WRITE, job_access, labels_jobs, jobs_tool)]
}
fn schema_jobs() -> Value {
    obj_schema(&[
        ("action", prop_enum(&["list", "enqueue", "cancel", "retry"], "Operation to perform on background queue jobs.")),
        ("id", prop_str("Job id for cancel or retry.")),
        ("title", prop_str_max(140, "Short job title (required for enqueue).")),
        ("prompt", prop_str("Full task instructions (required for enqueue).")),
        ("project", prop_str("Optional project folder path (for enqueue or list filter).")),
        ("state", prop_enum(&VALID_JOB_STATES, "Optional state filter for list (queued, claimed, running, verifying, blocked, done, failed, cancelled).")),
        ("priority", prop_enum(&["urgent", "high", "normal", "low"], "Queue priority (defaults to normal).")),
        ("worktree", prop_bool("Run in an isolated git worktree when a git project is set.")),
        ("verify_cmd", prop_str("Optional shell verification command to run before marking the job done.")),
        ("verify_mode", prop_enum(&["none", "command", "critic", "command_then_critic"], "Verification gate mode.")),
        ("depends_on", prop_str_arr("Optional upstream job ids that must finish before this job starts.")),
    ], &["action"])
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

fn req_text<'a>(args: &'a Map<String, Value>, key: &str, msg: &str) -> Result<&'a str, Failure> {
    text(args, key).ok_or_else(|| fail("invalid_request", msg))
}

fn put_opt<T: serde::Serialize>(body: &mut Map<String, Value>, k: &str, v: Option<T>) {
    if let Some(val) = v {
        body.insert(k.to_string(), json!(val));
    }
}

fn check_ok(res: Value, fallback: &str) -> Result<Value, Failure> {
    if res["ok"] != true { Err(fail("invalid_request", res["error"].as_str().unwrap_or(fallback))) } else { Ok(res) }
}

fn post_job_checked(body: Value, fallback: &str) -> Outcome {
    let res = check_ok(crate::task_queue::handle_post(&body), fallback)?;
    crate::task_queue::wake_dispatcher();
    crate::agents::BUS.put("tasks_changed", json!({}));
    Ok(res)
}

fn jobs_tool(call: &Call, args: &Map<String, Value>) -> Outcome {
    let action = opt_choice(args, "action", &["list", "enqueue", "cancel", "retry"])?
        .ok_or_else(|| fail("invalid_request", "Pass `action` (list, enqueue, cancel, or retry)."))?;
    match action.as_str() {
        "list" => {
            access::read_caller(call.scope)?;
            let state_f = opt_choice(args, "state", &VALID_JOB_STATES)?;
            Ok(crate::task_queue::list_json(None, state_f.as_deref(), text(args, "project")))
        }
        "enqueue" => {
            let verify_cmd = trim_opt_str(args, "verify_cmd")?;
            let caller = check_writer(call)?;
            let title = req_text(args, "title", "Pass `title` to enqueue a job.")?;
            let prompt = req_text(args, "prompt", "Pass `prompt` to enqueue a job.")?;
            let mut body = json!({"action": "enqueue", "title": title, "prompt": prompt}).as_object().cloned().unwrap_or_default();
            put_opt(&mut body, "project", opt_text(args, "project")?.or_else(|| caller.agent.project()));
            put_opt(&mut body, "priority", opt_choice(args, "priority", &["urgent", "high", "normal", "low"])?);
            put_opt(&mut body, "worktree", opt_bool(args, "worktree")?);
            put_opt(&mut body, "verify_cmd", verify_cmd);
            put_opt(&mut body, "verify_mode", opt_choice(args, "verify_mode", &["none", "command", "critic", "command_then_critic"])?);
            put_opt(&mut body, "depends_on", opt_string_list(args, "depends_on")?);
            post_job_checked(Value::Object(body), "Could not enqueue job.")
        }
        "cancel" => {
            check_writer(call)?;
            let id = req_text(args, "id", "Pass `id` for the target job.")?;
            post_job_checked(json!({"action": action, "id": id}), "Job action failed.")
        }
        "retry" => {
            let id = req_text(args, "id", "Pass `id` for the target job.")?;
            check_writer(call)?;
            post_job_checked(json!({"action": action, "id": id}), "Job action failed.")
        }
        _ => Err(fail("invalid_request", "Unsupported `action`.")),
    }
}
