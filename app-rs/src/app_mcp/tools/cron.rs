//! Universal Hermes-compatible `cronjob` MCP tool (available on macOS, Windows, Linux desktop, and headless server).
//!
//! Supports natural-language schedules ("30m", "every 2h", "in 15m", "weekdays at 9am", "every monday 9am",
//! "0 9 * * *", ISO-8601 timestamps, "manual"), `repeat` limits, `catch_up` tri-state, `no_agent` script-only
//! jobs, `monitor_url` HTTP change-detection, `context_from` chaining, `deliver` routing, and ordered single-agent
//! multi-stage `stages` pipelines (e.g., review -> fix -> second review -> optimize -> push -> audit/test -> release).
//!
//! A job can also be started from outside: schedule "webhook" makes it an address and a key (`connect`), said once.
//!
//! The user has no page for these: they tell the project's Bot, which has every job of its project here, whoever made it
//! (`Reach`). A bot at the door (`crate::bots::door`) has those of the projects it runs, without what runs a command itself.

use crate::prelude::*;
use crate::manager;
use crate::app_mcp::card::CardSpec;
use crate::app_mcp::{
    Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, fail, invalid, obj_schema, prop_bool, prop_enum,
    prop_int, prop_str, prop_str_arr, prop_str_max, tool_def, trim_opt_str,
};
use super::{check_ok, need, opt_bool, opt_choice, opt_int, opt_text, put_opt, text, words};

pub const NAME: &str = "cronjob";
const TEMPLATES: [&str; 3] = ["ci_triage", "pr_review", "blockers"];
const ACTIONS: [&str; 11] = ["list", "get", "create", "update", "pause", "resume", "run", "replay", "cancel", "remove", "note"];
const PRE_CHECK_MODES: [&str; 2] = ["on_change", "on_nonzero"];
const EFFORTS: [&str; 4] = ["low", "medium", "high", "max"];

pub fn defs() -> Vec<ToolDef> {
    vec![tool_def(
        NAME,
        "Manage scheduled jobs and pipelines",
        "Universal Hermes-style scheduler and single-agent multi-stage pipeline runner (available on all platforms). Actions: list, get, create, update, pause, resume, run (with optional one-off `prompt`), replay (saved run_id from get), cancel, remove, note (`key`, `value`: explicit scheduler state only, use memory_file scope job for progress). Schedules accept plain strings ('30m', 'every 2h', 'constantly', 'in 15m', 'weekdays at 9am', 'every monday 9am', '0 9 * * *', ISO timestamp, 'webhook' for one that another service starts, 'manual') or JSON objects. Pass `stages` to run a multi-step workflow (e.g. review -> fix -> review -> optimize -> release) sequentially under ONE single agent with optional per-stage `verify_cmd` and retries. Its result confirms it.",
        schema_cronjob,
        Hints::WRITE,
        cron_access,
        labels_cronjob,
        run_cronjob,
    )]
}

fn cron_access(args: &Object) -> Access {
    if matches!(text(args, "action"), Some("list" | "get")) {
        Access::Reads
    } else {
        Access::WritesThreads
    }
}

fn labels_cronjob(args: &Object) -> (Labels, Summary) {
    match text(args, "action") {
        Some("list" | "get") => words("List", "Listing", "Listed", "the jobs", "Looked at the jobs", "time", "times"),
        Some("create") => words("Set up", "Setting up", "Set up", "a job", "Set up", "job", "jobs"),
        Some("update") => words("Update", "Updating", "Updated", "a job", "Updated", "job", "jobs"),
        Some("pause") => words("Pause", "Pausing", "Paused", "a job", "Paused", "job", "jobs"),
        Some("resume") => words("Resume", "Resuming", "Resumed", "a job", "Resumed", "job", "jobs"),
        Some("replay") => words("Replay", "Replaying", "Replayed", "a job", "Started a replay", "job", "jobs"),
        Some("run") => words("Run", "Running", "Started", "a job", "Started", "job", "jobs"),
        Some("cancel") => words("Cancel", "Cancelling", "Cancelled", "a job", "Cancelled", "job", "jobs"),
        Some("note") => words("Save", "Saving", "Saved", "a scheduler value", "Saved", "note", "notes"),
        Some("remove") => words("Remove", "Removing", "Removed", "a job", "Removed", "job", "jobs"),
        _ => words("Manage", "Managing", "Updated", "a job", "Updated", "job", "jobs"),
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

fn webhook_schema() -> Value {
    json!({
        "type": "object",
        "description": "For schedule 'webhook', or to let a webhook start a job that also runs by the clock ({} is enough). The answer of create has the `address` and the `key`, once: give both to the user, or set them up at the service. The sender signs the body with the key (GitHub's `X-Hub-Signature-256`) or sends it as `Authorization: Bearer`. A delivery sent again within 7 days runs once; those that come while the job runs wait their turn.",
        "properties": {
            "filters": {"type": "array", "items": {"type": "string"}, "maxItems": 16, "description": "All must fit: 'field = value', 'field != value' or 'field ~ part'; 'a | b' is either. `event` is GitHub's X-GitHub-Event; others are fields of the payload. New or changed pull requests: ['event = pull_request', 'action = opened | reopened | synchronize']. Issues: ['event = issues', 'action = opened']. Comments: ['event = issue_comment', 'action = created']. Failed checks: ['event = check_suite', 'check_suite.conclusion = failure | timed_out']. Pushes: ['event = push', 'ref = refs/heads/main', 'deleted = false']."},
            "replay_key": {"type": "string", "description": "Field of the payload that names a delivery, for a sender without a delivery header (GitHub has one)."},
            "coalesce_seconds": {"type": "integer", "minimum": 0, "maximum": 3600, "description": "10 to 3600: deliveries this close together become one run. 0 is off."},
            "coalesce_key": {"type": "string", "description": "Merge only those with the same value in this field, like 'ref'."},
            "max_age_minutes": {"type": "integer", "minimum": 0, "maximum": 10080, "description": "One that waited longer is dropped (1440 when left out, 0 for never)."},
            "new_key": {"type": "boolean", "description": "For update: a new key, when the old one is lost or known to others. The old one stops at once."}
        }
    })
}

fn schema_cronjob() -> Value {
    obj_schema(
        &[
            ("action", prop_enum(&ACTIONS, "Operation: list, get, create, update, pause, resume, run, replay, cancel, remove, or note.")),
            ("id", prop_str("Job id or exact name (required for get, update, pause, resume, run, replay, cancel, remove).")),
            ("run_id", prop_str("For replay only. Choose a replayable run id from get. Reuses historical event inputs. Use run for fresh data.")),
            ("template", prop_enum(&TEMPLATES, "Optional on create. Adds a reusable CI triage, PR review or blocker report task. Use prompt to narrow its scope.")),
            ("key", prop_str_max(80, "note: what it is called, like 'last_seen'. Letters, digits, _ . and -.")),
            ("value", prop_str_max(16_000, "note: stored scheduler value, read explicitly with get. Empty removes it.")),
            ("name", prop_str_max(120, "Human-friendly job name (required for create).")),
            ("schedule", json!({"description": "Schedule string ('30m', 'every 2h', 'in 15m', 'weekdays at 9am', 'every monday 9am', 'daily at 21:00', '0 9 * * *', ISO timestamp '2026-12-10T09:00:00', 'webhook', or 'manual') OR structured schedule object."})),
            ("prompt", prop_str("Self-contained prompt for create/update (optional when `stages` or `no_agent: true` + `script` is given). For `run`: optional one-off extra context for this run only.")),
            ("stages", stages_schema()),
            ("webhook", webhook_schema()),
            ("chat_id", prop_str("Filter list by owning chat id. Regular chats own jobs they create and receive results by default.")),
            ("project", prop_str("Optional project folder path or project id (defaults to this chat's project on create).")),
            ("skills", prop_str_arr("Optional ordered skill names loaded before the job runs.")),
            ("script", prop_str_max(512, "Optional shell script/command run before the agent (or as the entire job when `no_agent: true`).")),
            ("pre_check", prop_str_max(512, "Alias for `script`.")),
            ("pre_check_mode", prop_enum(&PRE_CHECK_MODES, "When `script`/`pre_check` triggers the agent: `on_change` (default) or `on_nonzero`.")),
            ("no_agent", prop_bool("If true, runs `script` directly with zero LLM tokens.")),
            ("monitor_url", prop_str_max(1024, "Optional HTTP/HTTPS URL change-detector; skips firing on schedule when unchanged.")),
            ("context_from", prop_str_arr("Optional list of upstream cronjob ids or names whose latest run result feeds into this job.")),
            ("worktree", prop_bool("Run edits inside an isolated git worktree so the main working tree stays clean.")),
            ("repeat", prop_int(1, Some(100_000), "Optional max number of runs before auto-disabling (omit for forever on recurring, once on one-shot).")),
            ("catch_up", prop_bool("Missed runs while offline: true = run once on return, false = skip. Omit for default.")),
            ("grace_minutes", prop_int(0, Some(1440), "Catch-up grace window in minutes (0 = never catch up).")),
            ("max_run_minutes", prop_int(0, Some(480), "Optional hard wall-clock cap in minutes (0 = inactivity watchdog only, default for pipelines).")),
            ("deliver", prop_str_max(200, "Delivery target: 'notify', 'local' (silent) or 'chat:<id>'.")),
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

/// What runs a command by itself, with no AI in between.
const COMMANDS: [&str; 4] = ["script", "pre_check", "pre_check_mode", "no_agent"];
/// What a Bot seldom needs, for an AI whose list of tools has to stay short (`tool_search` still shows all of it).
const SELDOM: [&str; 12] = ["key", "value", "webhook", "pre_check", "pre_check_mode", "chat_id", "context_from", "grace_minutes", "catch_up", "monitor_url", "full_auto", "effort"];

fn without(mut listing: Value, names: &[&str]) -> Value {
    if let Some(props) = listing["inputSchema"]["properties"].as_object_mut() { props.retain(|name, _| !names.contains(&name.as_str())); }
    listing
}
/// Its entry in the short list a manager on Gemini starts with.
pub fn short(mut listing: Value) -> Value {
    listing["description"] = json!("Project routines. Create with name, schedule and prompt or template. Run uses fresh data. Replay uses a saved run.");
    let props = &mut listing["inputSchema"]["properties"];
    for (key, hint) in [
        ("action", "Operation."), ("id", "Routine id or exact name."),
        ("schedule", "Manual, interval, local time, cron, constantly or webhook."),
        ("prompt", "Task, template scope, or one-off run instructions."),
        ("run_id", "For replay. Choose a replayable id from get."),
        ("template", "Report preset for create."),
    ] { props[key]["description"] = json!(hint); }
    listing["inputSchema"]["properties"]["stages"] = json!({"type": "array", "items": {"type": "object"}, "description": "Steps for one agent, in order: {name, prompt, verify_cmd?, max_retries?}."});
    without(listing, &SELDOM)
}
/// Its entry at the bots' door: nothing there runs a command by itself, and the project is named as in the door's other tools.
pub fn at_the_door(mut listing: Value) -> Value {
    if let Some(stage) = listing["inputSchema"]["properties"]["stages"]["items"]["properties"].as_object_mut() { stage.remove("verify_cmd"); }
    listing["inputSchema"]["properties"]["stages"]["description"] = json!("Steps for one agent, in order, at most 16.");
    listing["inputSchema"]["properties"]["project"] = prop_str("The project's id: the `project` of the message you were sent. Always needed: you have the jobs of the projects you run.");
    listing["inputSchema"]["required"] = json!(["action", "project"]);
    listing["description"] = json!("The scheduled jobs of a project you run: work a chat in that project does at set times. list, get, create (`name`, `schedule`, `prompt`), update, pause, resume, run, cancel, remove. schedule: 'weekdays at 9am', 'every 2h', 'in 15m', '0 9 * * *', an ISO time, 'webhook' (another service starts it; the answer has its address and key, once) or 'manual'. The prompt must stand alone. What came of a run is told in the project's chat.");
    if let Some(actions) = listing["inputSchema"]["properties"]["action"]["enum"].as_array_mut() {
        actions.retain(|s| s != "replay");
    }
    without(listing, &[&COMMANDS[..], &["chat_id", "run_id", "template"]].concat())
}

/// Whose jobs a call has. A project's manager has all of its project's, and what it makes belongs there and is told in
/// its chat; so has a bot at the door, for a project it runs. Any other chat has all there are, as it always had.
struct Reach { project: Option<String>, chat: String, outside: bool }

impl Reach {
    fn of(call: &Call, args: &Object) -> Result<Reach, Failure> {
        let named = trim_opt_str(args, "project")?;
        if call.scope.ai == crate::bots::AI {
            if let Some(no) = COMMANDS.iter().find(|k| args.contains_key(**k)) { return Err(invalid(format!("`{no}` runs a command by itself, which is not yours to do from there. Say in `prompt` what the chat should do."))); }
            if args.get("stages").and_then(Value::as_array).is_some_and(|all| all.iter().any(|s| !s["verify_cmd"].is_null())) { return Err(invalid("`verify_cmd` runs a command by itself, which is not yours to do from there. Ask for the check in the stage's prompt.")); }
            let seats = crate::bots::acts_in(&call.scope.chat).map(|who| manager::seats_of(&who)).unwrap_or_default();
            let m = seats.iter().find(|s| Some(manager::seat_id(s)) == named).and_then(|s| manager::of_project(s))
                .ok_or_else(|| invalid("Pass the `project` of the message you were sent: the id of a project you run."))?;
            return Ok(Reach { project: Some(m.project), chat: m.chat, outside: true });
        }
        let chat = call.scope.chat.clone();
        let Some(m) = manager::of_chat(&chat) else { return Ok(Reach { project: None, chat, outside: false }) };
        if named.is_some_and(|p| !crate::projects::same(&folder_of(p), &m.project)) { return Err(fail("capability_denied", "You have the jobs of your own project. Another project's Bot has the others.")); }
        Ok(Reach { project: Some(m.project), chat, outside: false })
    }

    fn job(&self, args: &Object, missing: &str) -> Result<crate::routines::Routine, Failure> { self.find(need(args, "id", missing)?) }

    /// What a job is to read from others (`context_from`), as their ids: none from another project.
    fn sources(&self, body: &mut Object) -> Result<(), Failure> {
        let Some(named) = body.get("context_from").and_then(Value::as_array).filter(|_| self.project.is_some()) else { return Ok(()) };
        let ids = named.iter().filter_map(Value::as_str).map(|n| self.find(n).map(|r| r.id)).collect::<Result<Vec<_>, _>>()?;
        body.set("context_from", json!(ids));
        Ok(())
    }

    fn find(&self, named: &str) -> Result<crate::routines::Routine, Failure> {
        crate::routines::find_by_id_or_name(named, self.project.as_deref())
            .ok_or_else(|| invalid(format!("No scheduled job matching `{named}`{}.", if self.project.is_some() { " in your project. See action list" } else { "" })))
    }
}

/// A project as it was named: by its folder, or by its id.
fn folder_of(named: String) -> String { super::projects::path_of(&named).unwrap_or(named) }

/// The calling chat, for a change; a delete still asks the user with a card. Every chat runs Full auto
/// (`agents::full_auto`), so no job is out of a caller's reach.
fn check_writer(call: &Call, destructive_card: Option<CardSpec>) -> Result<access::Caller, Failure> {
    let caller = access::writing_caller(call.scope)?;
    if let Some(card) = destructive_card {
        access::environment_gate(call, &caller, card, true)?;
    }
    Ok(caller)
}

fn opt_str_list(args: &Object, key: &str) -> Result<Option<Vec<String>>, Failure> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().ok_or_else(|| invalid(format!("`{key}` must be an array of strings.")))?;
                let t = s.trim();
                if !t.is_empty() { out.push(t.to_string()); }
            }
            Ok(Some(out))
        }
        Some(_) => Err(invalid(format!("`{key}` must be an array of strings."))),
    }
}

fn find_in_snapshot(snap: &Value, id: Option<&str>) -> Value {
    snap.items("routines").find(|r| id.is_none_or(|want| r.str("id") == Some(want))).cloned().unwrap_or(Value::Null)
}

/// What is said about a job, as it is sent on to be saved.
fn sent(args: &Object) -> Result<Object, Failure> {
    let mut body = Map::new();
    for key in ["schedule", "stages"] { put_opt(&mut body, key, args.get(key).filter(|v| !v.is_null())); }
    put_opt(&mut body, "prompt", opt_text(args, "prompt")?);
    for key in ["name", "monitor_url", "deliver", "ai", "model"] { put_opt(&mut body, key, trim_opt_str(args, key)?); }
    put_opt(&mut body, "project", trim_opt_str(args, "project")?.map(folder_of));
    put_opt(&mut body, "pre_check", trim_opt_str(args, "script")?.or(trim_opt_str(args, "pre_check")?));
    for key in ["skills", "context_from"] { put_opt(&mut body, key, opt_str_list(args, key)?); }
    put_opt(&mut body, "pre_check_mode", opt_choice(args, "pre_check_mode", &PRE_CHECK_MODES)?);
    put_opt(&mut body, "effort", opt_choice(args, "effort", &EFFORTS)?);
    for key in ["no_agent", "worktree", "catch_up", "full_auto", "notify", "enabled"] { put_opt(&mut body, key, opt_bool(args, key)?); }
    for (key, least, most) in [("repeat", 1, 100_000), ("grace_minutes", 0, 1440), ("max_run_minutes", 0, 480)] { put_opt(&mut body, key, opt_int(args, key, least, most)?); }
    Ok(body)
}

/// What is asked for a job's webhook: `Some` when it is to have one.
struct Hooked { rules: Object, new_key: bool }

impl Hooked {
    /// Checked before anything is changed.
    fn of(args: &Object) -> Result<Option<Hooked>, Failure> {
        let by_it = |v: &Value| v.as_str().or_else(|| v.str("kind")).is_some_and(|s| s.trim().eq_ignore_ascii_case("webhook"));
        let mut rules = match args.get("webhook") {
            None | Some(Value::Null) if args.get("schedule").is_some_and(by_it) => Map::new(),
            None | Some(Value::Null) => return Ok(None),
            Some(v) => v.as_object().cloned().ok_or_else(|| invalid("`webhook` is an object, like {\"filters\": [\"action = opened\"]}."))?,
        };
        let new_key = opt_bool(&rules, "new_key")?.unwrap_or(false);
        rules.remove("new_key");
        const KNOWN: [&str; 5] = ["filters", "replay_key", "coalesce_seconds", "coalesce_key", "max_age_minutes"];
        if let Some(odd) = rules.keys().find(|k| !KNOWN.contains(&k.as_str())) { return Err(invalid(format!("Unknown `webhook` field `{odd}`. Use {} or new_key.", KNOWN.join(", ")))); }
        crate::webhook_routines::set_rules(&rules, &mut Default::default()).map_err(invalid)?;
        Ok(Some(Hooked { rules, new_key }))
    }

    /// Gives the job its webhook, or changes the one it has. A key is said once: when it is new.
    fn connect(self, job: &crate::routines::Routine) -> Result<Value, Failure> {
        let mut body = self.rules;
        let there = crate::server_hooks::of_routine(&job.id).into_iter().next();
        body.set("action", json!(if there.is_some() { "update_inbound" } else { "create_inbound" }));
        match &there { Some(h) => body.set("id", h["id"].clone()), None => { body.set("name", json!(job.name)); body.set("routine_id", json!(job.id)); } }
        let mut made = check_ok(crate::server_hooks::handle_post(&Value::Object(body)), "Could not set up the webhook.")?;
        if there.is_some() && self.new_key { made = check_ok(crate::server_hooks::handle_post(&json!({"action": "rotate_secret", "id": made["hook"]["id"]})), "Could not make a new key.")?; }
        let mut out = told(&made["hook"], 0);
        if let Some(key) = made.str("secret") {
            out["key"] = json!(key);
            out["note"] = json!("The key is said only now. This address works on the user's own network. A service on the internet needs a public https address of theirs that leads to it, and to nothing but /api/hooks/in/. In GitHub (the repository's Settings, Webhooks, or `gh api repos/OWNER/REPO/hooks`): this address is the payload URL, the key is the secret, and only the events the filters name need a tick.");
        }
        Ok(out)
    }
}

/// A webhook as an AI is told of it, without its key.
fn told(hook: &Value, deliveries: usize) -> Value {
    let path = hook.text("endpoint_path");
    let mut out = json!({"id": hook["id"], "address": crate::server::address_of(path).unwrap_or_else(|| path.into()), "path": path, "enabled": hook["enabled"]});
    for key in ["filters", "replay_key", "coalesce_seconds", "coalesce_key", "max_age_minutes"] { out[key] = hook[key].clone(); }
    if deliveries > 0 {
        let (last, waiting) = crate::webhook_routines::told(hook.text("id"), deliveries);
        (out["deliveries"], out["waiting"]) = (json!(last), json!(waiting));
    }
    out
}

fn run_cronjob(call: &Call, args: &Object) -> Outcome {
    let action = opt_choice(args, "action", &ACTIONS)?
        .ok_or_else(|| invalid("Pass `action` (list, get, create, update, pause, resume, run, replay, cancel, remove, or note)."))?;

    let template = opt_choice(args, "template", &TEMPLATES)?;
    if template.is_some() && (call.scope.ai == crate::bots::AI || action != "create" || args.contains_key("stages") || args.get("no_agent")==Some(&Value::Bool(true))) {
        return Err(invalid("Templates create single-agent routines without stages."));
    }
    if action != "replay" && args.contains_key("run_id") { return Err(invalid("Use replay with a saved run_id.")); }
    let reach = Reach::of(call, args)?;
    let job = |missing: &str| reach.job(args, missing);
    let change = |body: Value, failed: &str| {
        let res = check_ok(crate::routines::api_post(&body), failed)?;
        Ok(json!({"ok": true, "job": find_in_snapshot(&res, body.str("id"))}))
    };
    match action.as_str() {
        "list" => {
            access::read_caller(call.scope)?;
            // (a Bot looks here often, so it gets each in a line; `get` has the whole of one)
            if let Some(p) = &reach.project {
                let jobs: Vec<Value> = crate::routines::all_of(Some(p)).iter().map(crate::routines::Routine::brief).collect();
                return Ok(json!({"ok": true, "jobs": jobs, "total": jobs.len()}));
            }
            let chat_id = trim_opt_str(args, "chat_id")?;
            let jobs = crate::routines::api_list(chat_id.as_deref())["routines"].as_array().cloned().unwrap_or_default();
            Ok(json!({"ok": true, "jobs": jobs, "total": jobs.len()}))
        }
        "get" => {
            access::read_caller(call.scope)?;
            let found = job("Pass `id` (or exact name) for `get`.")?;
            let mut out = json!({"ok": true, "job": find_in_snapshot(&crate::routines::api_get(), Some(&found.id))});
            let hooks: Vec<Value> = crate::server_hooks::of_routine(&found.id).iter().map(|h| told(h, 10)).collect();
            if !hooks.is_empty() { out["webhooks"] = json!(hooks); }
            Ok(out)
        }
        "create" => {
            let caller = check_writer(call, None)?;
            need(args, "name", "Pass `name` to create a cronjob.")?;
            let hooked = Hooked::of(args)?;
            let mut body = sent(args)?;
            if let Some(template) = template {
                let task = match template.as_str() {
                    "ci_triage" => "Inspect failed checks on open PRs in this project. Match the current head and original worker. Report the failing step, evidence link and who should act. Flag superseded failures. Leave repair dispatch to the existing CI owner.",
                    "pr_review" => "Review the specified PR or this project's open PRs. Read each current diff and CI result. Report concrete regressions with file, line, impact and a test that would catch each. Group findings per PR.",
                    _ => "Summarize blocked work in this project. Check Bot jobs and open PRs. List each blocker, reason, owner and next action, with links. Highlight changes since the previous report.",
                };
                let scope = body.text("prompt").to_owned();
                body.set("prompt", json!(format!("{task} Report only. Do not edit, dispatch, post or merge.\n{scope}")));
            }
            reach.sources(&mut body)?;
            let mut unless_said = |key: &str, usual: Value| { body.entry(key).or_insert(usual); };
            unless_said("schedule", json!("manual"));
            for (key, usual) in [("full_auto", true), ("enabled", true), ("notify", true), ("no_agent", false)] { unless_said(key, json!(usual)); }
            if let Some(project) = reach.project.clone().or_else(|| caller.agent.project()) { unless_said("project", json!(project)); }
            // (a bot is no AI that could do the work here: the user's usual one does it)
            // (nor does the AI that a Bot's chat was made with say anything where a service answers in it)
            let its_own = !reach.outside && !manager::of_chat(&caller.agent.id).is_some_and(|m| m.bot_runs());
            if its_own && paths::AIS.contains(&caller.agent.ai().as_str()) { unless_said("ai", json!(caller.agent.ai())); }
            if its_own && body.str("ai") == Some(&caller.agent.ai()) && let Some(model) = caller.agent.model() { body.entry("model").or_insert(json!(model)); }
            if let Some(project) = &reach.project { body.set("project", json!(project)); }
            body.set("chat_id", json!(reach.chat));
            body.set("action", json!("create"));
            let mut out = change(Value::Object(body), "Could not create cronjob.")?;
            if let Some(hooked) = hooked {
                let made = reach.find(out["job"].text("id"))?;
                match hooked.connect(&made) {
                    Ok(hook) => out["webhook"] = hook,
                    // (without its address it would never run)
                    Err(e) => { crate::routines::api_post(&json!({"action": "delete", "id": made.id})); return Err(e); }
                }
            }
            Ok(out)
        }
        "update" => {
            let existing = job("Pass `id` (or exact name) to update.")?;
            check_writer(call, None)?;
            let hooked = Hooked::of(args)?;
            let mut body = sent(args)?;
            reach.sources(&mut body)?;
            if reach.project.is_some() { body.remove("project"); }
            body.set("action", json!("update"));
            body.set("id", json!(existing.id));
            let mut out = change(Value::Object(body), "Could not update cronjob.")?;
            let by_it = |s: &crate::routines::Schedule| *s == crate::routines::Schedule::Webhook;
            if let Some(hooked) = hooked {
                match hooked.connect(&existing) {
                    Ok(hook) => out["webhook"] = hook,
                    // (it keeps the times it had: with neither those nor an address it would never run)
                    Err(e) => { crate::routines::api_post(&json!({"action": "update", "id": existing.id, "schedule": existing.schedule})); return Err(e); }
                }
            }
            // (from now on it goes by the clock: nobody outside starts it any more)
            else if by_it(&existing.schedule) && !reach.find(&existing.id)?.schedule.eq(&existing.schedule) { crate::server_hooks::delete_of_routine(&existing.id); }
            Ok(out)
        }
        "note" => {
            if crate::routines::run_by(&call.scope.chat).is_some_and(|r| r.runs.iter().any(|run| run.status == "running" && run.replay_of.is_some())) {
                return Err(invalid("A replay cannot advance live routine notes."));
            }
            // (in a run it is that routine's, so it need not know its id)
            let existing = match crate::routines::run_by(&call.scope.chat) { Some(r) if trim_opt_str(args, "id")?.is_none() => r, _ => job("Pass `id`: whose note it is.")? };
            check_writer(call, None)?;
            let (key, value) = (need(args, "key", "Pass `key`.")?, opt_text(args, "value")?.unwrap_or_default());
            let body = if value.trim().is_empty() { json!({"action": "notepad_del", "id": existing.id, "key": key}) } else { json!({"action": "notepad_set", "id": existing.id, "key": key, "value": value}) };
            check_ok(crate::routines::api_post(&body), "Could not save the note.")?;
            Ok(json!({"ok": true, "id": existing.id, "key": key}))
        }
        "pause" | "resume" => {
            let existing = job("Pass `id` (or exact name).")?;
            check_writer(call, None)?;
            change(json!({"action": "toggle", "id": existing.id, "enabled": action == "resume"}), "Could not toggle cronjob.")
        }
        "replay" => {
            let existing = job("Pass the routine id and the original run_id.")?;
            check_writer(call, None)?;
            if reach.outside || existing.chat_id.as_deref()!=Some(&reach.chat) {
                return Err(invalid("Replay from the routine's original owning chat."));
            }
            if args.contains_key("prompt") { return Err(invalid("A replay keeps the original inputs. Use run for a new prompt.")); }
            let run = need(args, "run_id", "Select a replayable run_id from get.")?;
            change(json!({"action":"replay","id":existing.id,"run_id":run}), "Could not replay this run.")
        }
        "run" => {
            let existing = job("Pass `id` (or exact name) to run.")?;
            check_writer(call, None)?;
            let mut body = json!({"action": "run_now", "id": existing.id});
            if let Some(extra) = trim_opt_str(args, "prompt")? {
                body["prompt"] = json!(extra);
            }
            change(body, "Could not start cronjob.")
        }
        "cancel" => {
            let existing = job("Pass `id` (or exact name) to cancel.")?;
            check_writer(call, None)?;
            change(json!({"action": "cancel", "id": existing.id}), "Could not cancel cronjob.")
        }
        "remove" => {
            let existing = job("Pass `id` (or exact name) to remove.")?;
            let card = CardSpec {
                title: "Delete job".into(),
                text: format!("Delete \"{}\" for good?", existing.name),
                allow: "Delete".into(),
            };
            check_writer(call, Some(card))?;
            check_ok(crate::routines::api_post(&json!({"action": "delete", "id": existing.id})), "Could not remove cronjob.")?;
            Ok(json!({"ok": true, "removed_id": existing.id}))
        }
        _ => Err(invalid("Unsupported `action`.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_mcp::drop_chat;
    use crate::app_mcp::tools::testing::{answer_card, call, caller, err, ok, serial};

    #[test]
    fn routine_templates_create_normal_jobs_and_replay_needs_a_specific_run() {
        let _g = serial();
        let a = caller(true);
        for (template, expected) in [("ci_triage", "original worker"), ("pr_review", "diff"), ("blockers", "blocked")] {
            let made = ok(&call(&a, "cronjob", json!({"action":"create","name":template,"template":template,"prompt":"Only release work."})));
            let job = &made["job"];
            assert!(job.text("prompt").contains(expected) && job.text("prompt").contains("Only release work."), "{job}");
            assert_eq!(job["schedule"]["kind"], "manual");
            let result = call(&a, "cronjob", json!({"action":"replay","id":job["id"],"run_id":"absent"}));
            let _ = err(&result);
            assert!(crate::routines::find_by_id_or_name(job.text("id"), None).unwrap().runs.is_empty());
        }
        drop_chat(&a);
    }

    #[test]
    fn creates_lists_pauses_updates_and_removes_hermes_style_cronjob_and_pipeline() {
        let _g = serial();
        let a = caller(true);
        a.set_last_ask_for_test(crate::agents::Ask { full: true, model: Some("sonnet".into()), ..Default::default() });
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
        assert_eq!(created["job"]["chat_id"], a.id);
        assert_eq!(created["job"]["ai"], "claude");
        assert_eq!(created["job"]["model"], "sonnet");
        let mine = ok(&call(&a, "cronjob", json!({"action":"list", "chat_id":a.id})));
        assert!(mine["jobs"].as_array().unwrap().iter().any(|job| job["id"] == id));
        let other = ok(&call(&a, "cronjob", json!({"action":"list", "chat_id":"c0-0"})));
        assert!(!other["jobs"].as_array().unwrap().iter().any(|job| job["id"] == id));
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
        assert_eq!(card.join().unwrap()["title"], "Delete job");
        assert_eq!(removed["removed_id"], id);
        drop_chat(&a);
    }

    #[test]
    fn a_job_a_webhook_starts_gets_an_address_and_says_its_key_once() {
        let _g = serial();
        let a = caller(true);
        let made = ok(&call(&a, "cronjob", json!({"action": "create", "name": "On PR", "schedule": "webhook", "prompt": "Review it.", "webhook": {"filters": ["action = opened"], "coalesce_seconds": 30}})));
        let (id, hook) = (made["job"]["id"].clone(), made["webhook"].clone());
        assert!(made["job"]["schedule"]["kind"] == "webhook" && hook.text("address").ends_with(hook.text("path")) && hook.text("path").starts_with("/api/hooks/in/hk_"), "{made}");
        let key = hook.text("key").to_string();
        assert_eq!((key.len(), hook["filters"].clone(), hook["coalesce_seconds"].clone(), hook["max_age_minutes"].clone()), (64, json!(["action = opened"]), json!(30), json!(1440)));

        let seen = ok(&call(&a, "cronjob", json!({"action": "get", "id": id})));
        assert!(seen["webhooks"][0]["id"] == hook["id"] && seen["webhooks"][0]["deliveries"] == json!([]) && !seen.to_string().contains(&key), "{seen}");

        // changed: the same address, and a key only when a new one is asked for
        let same = ok(&call(&a, "cronjob", json!({"action": "update", "id": id, "webhook": {"filters": []}})));
        assert!(same["webhook"]["id"] == hook["id"] && same["webhook"]["filters"] == json!([]) && same["webhook"]["coalesce_seconds"] == 30 && same["webhook"]["key"].is_null(), "{same}");
        let new = ok(&call(&a, "cronjob", json!({"action": "update", "id": id, "webhook": {"new_key": true}})))["webhook"].clone();
        assert!(new["id"] == hook["id"] && new.text("key").len() == 64 && new.text("key") != key, "{new}");

        // on the clock nobody outside starts it, unless it is asked to have both
        ok(&call(&a, "cronjob", json!({"action": "update", "id": id, "schedule": "daily at 9am"})));
        assert!(crate::server_hooks::of_routine(id.as_str().unwrap()).is_empty());
        let both = ok(&call(&a, "cronjob", json!({"action": "update", "id": id, "webhook": {}})));
        assert!(both["job"]["schedule"]["kind"] == "daily" && both["webhook"].text("key").len() == 64, "{both}");

        let card = answer_card(&a, true);
        ok(&call(&a, "cronjob", json!({"action": "remove", "id": id})));
        card.join().unwrap();
        assert!(crate::server_hooks::of_routine(id.as_str().unwrap()).is_empty());
        drop_chat(&a);
    }

    #[test]
    fn a_job_whose_webhook_cannot_be_is_not_made() {
        let _g = serial();
        let a = caller(true);
        for bad in [json!({"filters": ["opened"]}), json!({"coalesce_seconds": 3}), json!({"filter": ["a = b"]}), json!("yes")] {
            let no = err(&call(&a, "cronjob", json!({"action": "create", "name": "Never made", "schedule": "webhook", "prompt": "x", "webhook": bad})));
            assert_eq!(no.0, "invalid_request", "{bad}: {no:?}");
        }
        assert!(crate::routines::find_by_id_or_name("Never made", None).is_none());
        drop_chat(&a);
    }
}
