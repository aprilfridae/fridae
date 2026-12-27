//! `project_scripts`: a project's dev servers and other commands (`crate::project_scripts`), for its manager alone: the
//! user has no page for them and tells the project's Bot instead. Not among the tools at the bots' door, since it runs
//! commands directly.

use crate::prelude::*;
use crate::app_mcp::card::CardSpec;
use crate::app_mcp::{Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, fail, invalid, obj_schema, prop_bool, prop_enum, prop_str, prop_str_max, tool_def, trim_opt_str};
use crate::manager;
use crate::project_scripts::{self as scripts, MAX_COMMAND, MAX_NAME, ProjectScript, ScriptRun, Within};
use super::{max_len, need, opt_bool, opt_choice, text, words};

pub const NAME: &str = "project_scripts";
const ACTIONS: [&str; 6] = ["list", "start", "stop", "logs", "save", "delete"];
/// How long a start is watched: a server says its port by then, and what cannot run has ended.
const WATCH: Duration = secs(4);
const WHEN: [&str; 4] = ["runOnWorktreeCreate", "async", "stopOnSettle", "runOnSettle"];

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Scripts and servers",
        "The commands of the project you manage that run on this computer: dev servers, builds, what sets up a new copy of the project. list: every script, and what runs now with its ports. start (`script`): in the project's folder, or with `chatId` in that chat's own copy of it. It answers within seconds with the port, or why it ended. stop. logs: the last lines it wrote. save: a new one (`name`, `command`) or a change to one (`script` and what changes). delete. For work at set times use cronjob.",
        schema, Hints::WRITE, |a| if matches!(text(a, "action"), Some("list" | "logs")) { Access::Reads } else { Access::WritesThreads }, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("action", prop_enum(&ACTIONS, "")),
        ("script", prop_str("Its id or name, for all but list and a new one.")),
        ("name", prop_str_max(MAX_NAME, "save.")),
        ("command", prop_str_max(MAX_COMMAND, "save: one shell command.")),
        ("chatId", prop_str("start: run it in this chat's copy of the project.")),
        ("previewUrl", prop_str_max(500, "save: where it can be seen, if not at its port.")),
        ("runOnWorktreeCreate", prop_bool("save: run it in every new copy of the project a chat gets.")),
        ("async", prop_bool("save: false makes that chat wait for it.")),
        ("runOnSettle", prop_bool("save: run it in a chat's copy when that chat is put away.")),
        ("stopOnSettle", prop_bool("save: stop it when the chat it runs for is put away.")),
    ], &["action"])
}

fn labels(args: &Object) -> (Labels, Summary) {
    match text(args, "action") {
        Some("start") => words("Start", "Starting", "Started", "a command", "Started", "command", "commands"),
        Some("stop") => words("Stop", "Stopping", "Stopped", "a command", "Stopped", "command", "commands"),
        Some("save") => words("Save", "Saving", "Saved", "a command", "Saved", "command", "commands"),
        Some("delete") => words("Delete", "Deleting", "Deleted", "a command", "Deleted", "command", "commands"),
        _ => words("Look at", "Looking at", "Looked at", "the commands", "Looked at the commands", "time", "times"),
    }
}

fn told(r: &ScriptRun) -> Value {
    let lines = |n: usize| r.output.iter().skip(r.output.len().saturating_sub(n)).cloned().collect::<Vec<_>>();
    json!({
        "run": r.run_id, "script": r.script_id, "name": r.name, "state": r.status, "forSeconds": (r.ended_at.unwrap_or_else(paths::now_secs) - r.started_at).max(0.0) as u64,
        "ports": r.ports, "url": r.preview_url.clone().or_else(|| r.ports.first().map(|p| format!("http://localhost:{p}"))), "exitCode": r.exit_code, "chatId": r.chat_id, "branch": r.branch,
        // (why it ended: nothing else says it)
        "lastLines": if r.status == "failed" { lines(20) } else { Vec::new() },
    })
}

fn run(call: &Call, args: &Object) -> Outcome {
    let action = opt_choice(args, "action", &ACTIONS)?.ok_or_else(|| invalid("Pass action: list, start, stop, logs, save or delete."))?;
    let caller = if matches!(action.as_str(), "list" | "logs") { access::read_caller(call.scope)? } else { access::writing_caller(call.scope)? };
    let m = manager::of_chat(&caller.agent.id).ok_or_else(|| fail("capability_denied", "This chat is not a project's manager."))?;
    let project = m.project.as_str();
    let (all, _) = scripts::list_scripts(Path::new(project));
    let runs = scripts::list_runs(project);
    if action == "list" { return Ok(json!({"scripts": all, "runs": runs.iter().filter(|r| r.status == "running").map(told).collect::<Vec<_>>()})); }
    let named = trim_opt_str(args, "script")?;
    let known = named.as_deref().and_then(|n| all.iter().find(|s| s.id == n).or_else(|| all.iter().find(|s| s.name.eq_ignore_ascii_case(n))));
    if action == "save" {
        if named.is_some() && known.is_none() { return Err(none_such()); }
        return save(project, args, known, &all);
    }
    let named = need(args, "script", "Pass `script`: its id or name. See list.")?;
    // (one that was taken off the list may still run)
    let id = known.map_or(named, |s| s.id.as_str());
    let its: Vec<&ScriptRun> = runs.iter().filter(|r| r.script_id == id || r.run_id == named || r.name.eq_ignore_ascii_case(named)).collect();
    let running = || its.iter().filter(|r| r.status == "running");
    match action.as_str() {
        "start" => {
            let script = known.ok_or_else(none_such)?;
            let within = match trim_opt_str(args, "chatId")? {
                None => None,
                Some(c) => {
                    let a = agents::get(&c).filter(|a| a.project().is_some_and(|p| projects::same(&p, project))).ok_or_else(|| invalid("There is no open chat of your project with that id."))?;
                    Some(Within { folder: a.work_folder().unwrap_or_else(|| project.into()).into(), branch: a.tree().map(|t| t.branch), chat: a.id.clone() })
                }
            };
            let folder = within.as_ref().map_or_else(|| PathBuf::from(project), |w| w.folder.clone());
            if let Some(r) = running().find(|r| Path::new(&r.cwd) == folder) { return Ok(json!({"already": true, "run": told(r)})); }
            let mut r = scripts::start(project, &script.id, within).map_err(invalid)?;
            let end = Instant::now() + WATCH;
            while r.status == "running" && r.ports.is_empty() && Instant::now() < end && !call.cancelled.load(Ordering::SeqCst) {
                sleep(millis(100));
                if let Some(now) = scripts::get_run(&r.run_id) { r = now; }
            }
            Ok(json!({"run": told(&r)}))
        }
        "stop" => {
            let stopped = running().filter(|r| scripts::stop_run(&r.run_id)).count();
            if stopped == 0 { return Err(invalid("It isn't running.")); }
            Ok(json!({"stopped": stopped}))
        }
        "logs" => {
            let r = its.first().ok_or_else(|| invalid("It has not run since the app was opened."))?;
            Ok(json!({"run": told(r), "output": r.output}))
        }
        _ => {
            let script = known.ok_or_else(none_such)?;
            if script.source.as_deref() != Some("local") { return Err(invalid(format!("It is in the project's own {}. A job can take it out there.", script.source.as_deref().unwrap_or("files")))); }
            let card = CardSpec { title: "Delete command".into(), text: format!("Delete \"{}\" ({})?", script.name, super::cut(&script.command, 200)), allow: "Delete".into() };
            access::environment_gate(call, &caller, card, true)?;
            running().for_each(|r| { scripts::stop_run(&r.run_id); });
            scripts::remove(project, &script.id).map_err(invalid)?;
            Ok(json!({"deleted": script.id}))
        }
    }
}

fn none_such() -> Failure { invalid("The project has no script by that id or name. See list.") }

fn save(project: &str, args: &Object, known: Option<&ProjectScript>, all: &[ProjectScript]) -> Outcome {
    let mut now = known.map_or_else(|| json!({}), |s| json!(s));
    for (key, most) in [("name", MAX_NAME), ("command", MAX_COMMAND), ("previewUrl", 500)] {
        if let Some(v) = trim_opt_str(args, key)? { max_len(key, &v, most)?; now[key] = json!(v); }
    }
    for key in WHEN { if let Some(v) = opt_bool(args, key)? { now[key] = json!(v); } }
    if known.is_none() { need(args, "name", "Pass `name`.")?; need(args, "command", "Pass `command`.")?; }
    let mut script: ProjectScript = serde_json::from_value(now).map_err(|_| invalid("That script could not be read."))?;
    if known.is_none() {
        // (a new one never takes the place of another that happens to be called the same)
        script.id = scripts::id_for(&script.name);
        if all.iter().any(|s| s.id == script.id) { return Err(invalid(format!("There is one by that name already. Pass `script`: \"{}\" to change it.", script.id))); }
    }
    Ok(json!({"script": scripts::save(project, script).map_err(invalid)?}))
}
