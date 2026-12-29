//! A chat's pull request, for its AI: how finished work reaches the project's main branch (`crate::pulls`).
use super::{max_len, opt_bool, opt_choice, opt_int, opt_text, reads, words, writes_threads};
use crate::{
    app_mcp::{
        Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, card::CardSpec, fail, invalid, obj_schema,
        prop_bool, prop_enum, prop_int, prop_str, prop_str_max, tool_def,
    },
    manager,
    pulls::{self, How, Which},
};
use serde_json::{Map, Value, json};
use std::path::Path;

type Args = Map<String, Value>;
pub const NAME: &str = "pull_request";
const ACTIONS: [&str; 6] = ["open", "update", "status", "list", "merge", "close"];

pub(super) fn definition() -> ToolDef {
    tool_def(
        NAME,
        "Pull request",
        "Open or update this chat's pull request, or read, list, merge or close one. `open` commits what is left in your worktree, sends the branch and opens the request into the branch it started from (kept in Fridae when the project is not on GitHub); `update` does the same for later work. `merge` and `close` only when the user asks. Its result confirms it.",
        schema,
        Hints::WRITE,
        access_of,
        labels,
        run,
    )
}

fn schema() -> Value {
    obj_schema(
        &[
            ("action", prop_enum(&ACTIONS, "")),
            ("title", prop_str_max(200, "Open, update: what changes, in a line")),
            ("body", prop_str_max(20_000, "Open, update: what changed, why, and how it was checked (Markdown). Others may read it: no private paths or details")),
            ("base", prop_str_max(200, "Open: the branch it goes into, when that isn't the one this work started from")),
            ("number", prop_int(1, None, "Status, merge, close: another request of this project, from list. Omit for this chat's")),
            ("keptIn", prop_enum(&["github", "fridae"], "With number: where that request is, when both have one")),
            ("project", prop_str("Only for a bot from outside Fridae")),
            ("anyway", prop_bool("Merge although checks failed or a review asked for changes. Only when the user says so")),
        ],
        &["action"],
    )
}

/// What a bot from outside does with a request: look, and merge or close one once the user pressed Allow. Opening one is the
/// chat's that did the work.
const FROM_OUTSIDE: [&str; 4] = ["list", "status", "merge", "close"];

/// Its entry at the bots' door, where the project is named as in the door's other tools.
pub fn at_the_door(mut listing: Value) -> Value {
    let props = &mut listing["inputSchema"]["properties"];
    if let Some(p) = props.as_object_mut() { for own in ["title", "body", "base"] { p.remove(own); } }
    props["action"]["enum"] = json!(FROM_OUTSIDE);
    props["number"]["description"] = json!("Status, merge, close: which request, from list");
    props["project"] = prop_str("The project's id: the `project` of the message you were sent");
    listing["inputSchema"]["required"] = json!(["action", "project"]);
    listing["description"] = json!("The pull requests of a project you run. list, status (where one stands, with its checks), merge and close: only when the user said so, and Fridae asks them once more before it does it.");
    listing
}

/// The project a bot from outside names: one that it runs.
fn named(call: &Call, args: &Args) -> Result<String, Failure> {
    let id = opt_text(args, "project")?.unwrap_or_default();
    let seats = crate::bots::acts_in(&call.scope.chat).map(|who| manager::seats_of(&who)).unwrap_or_default();
    seats.iter().find(|s| manager::seat_id(s) == id.trim()).map(|s| manager::folder(s).to_string()).ok_or_else(|| invalid("Pass the `project` of the message you were sent: the id of a project you run."))
}

/// The user's own yes to what a bot from outside wants done with a request: the commit it stood at when they were asked. What
/// cannot be merged now is said at once, without asking them.
fn allowed(call: &Call, caller: &access::Caller, action: &str, project: &str, which: &Which, anyway: bool) -> Result<String, Failure> {
    let v = pulls::look(project, which, true).map_err(refused)?;
    let head = v["head"].as_str().unwrap_or("").to_string();
    if v["state"] != "open" { return Ok(head); } // (nothing is done to one that is over: the answer says so)
    let (number, title, base, say) = (&v["number"], v["title"].as_str().unwrap_or(""), v["base"].as_str().unwrap_or(""), v["say"].as_str().unwrap_or(""));
    let name = crate::projects::name_of(project);
    let card = if action == "merge" {
        let how = match v["step"].as_str().unwrap_or("") {
            "draft" | "conflicts" => return Err(refused(format!("#{number} can't be merged now. {say}."))),
            "failing" | "changes" | "review" if !anyway => return Err(refused(format!("#{number} can't be merged now. {say}."))),
            "failing" => " Its checks failed.",
            "changes" | "review" => " Its review is still open.",
            "running" | "waiting" if anyway => " Its checks are still running, and it would not wait for them.",
            "running" | "waiting" => " It merges by itself once its checks pass, unless new commits come in.",
            _ => "",
        };
        CardSpec { title: format!("Merge #{number}"), text: format!("Merge \"{title}\" into {base} of {name}.{how}"), allow: "Merge it".into() }
    } else {
        CardSpec { title: format!("Close #{number}"), text: format!("Close \"{title}\" of {name} without merging it. Its branch stays."), allow: "Close it".into() }
    };
    access::environment_gate(call, caller, card, true)?;
    Ok(head)
}

fn access_of(args: &Args) -> Access { if reading(args) { reads(args) } else { writes_threads(args) } }

fn reading(args: &Args) -> bool { matches!(args.get("action").and_then(Value::as_str), Some("status" | "list")) }

fn labels(args: &Args) -> (Labels, Summary) {
    let (one, many) = ("pull request", "pull requests");
    match args.get("action").and_then(Value::as_str).unwrap_or("") {
        "update" => words("Update", "Updating", "Updated", "the pull request", "Updated", one, many),
        "status" => words("Check", "Checking", "Checked", "the pull request", "Checked", one, many),
        "list" => words("List", "Listing", "Listed", "the pull requests", "Listed", one, many),
        "merge" => words("Merge", "Merging", "Merged", "a pull request", "Merged", one, many),
        "close" => words("Close", "Closing", "Closed", "a pull request", "Closed", one, many),
        _ => words("Open", "Opening", "Opened", "a pull request", "Opened", one, many),
    }
}

/// A request in the few facts an AI goes on: where it stands, and what is in the way.
fn told(v: &Value) -> Value {
    let mut out = json!({
        "number": v["number"], "title": v["title"], "state": v["state"], "stands": v["say"], "branch": v["branch"], "base": v["base"],
        "keptIn": if v["repo"] == "" { json!("Fridae") } else { v["repo"].clone() },
    });
    for (from, to) in [("url", "url"), ("said", "result"), ("note", "note"), ("author", "author"), ("files", "files"), ("add", "added"), ("del", "removed"), ("conflicts", "conflictsIn")] {
        if !matches!(&v[from], Value::Null) && v[from] != "" && v[from] != json!([]) { out[to] = v[from].clone(); }
    }
    if v["checks"]["failed"].as_array().is_some_and(|f| !f.is_empty()) { out["failedChecks"] = v["checks"]["failed"].clone(); }
    if v["held"].as_str().is_some_and(|h| !h.is_empty()) { out["didNotMergeByItself"] = v["held"].clone(); }
    if v["auto"] == true { out["mergesWhenChecksPass"] = json!(true); }
    out
}

fn refused(why: String) -> Failure { fail("pull_request_failed", why) }

fn run(call: &Call, args: &Args) -> Outcome {
    let action = opt_choice(args, "action", &ACTIONS)?.ok_or_else(|| fail("invalid_request", "Pass `action`: open, update, status, list, merge or close."))?;
    let caller = if reading(args) { access::read_caller(call.scope)? } else { access::writing_caller(call.scope)? };
    let outside = call.scope.ai == crate::bots::AI;
    if outside && !FROM_OUTSIDE.contains(&action.as_str()) { return Err(fail("capability_denied", "The chat that did the work opens and updates its own pull request. Tell that job.")); }
    let me = caller.agent.clone();
    let number = opt_int(args, "number", 1, i64::MAX)?.map(|n| n as u64);
    if !outside && args.contains_key("project") { return Err(invalid("Leave `project` out: you have your own project's requests.")); }
    let work = if outside { Err("Pass its `number`, from list.".to_string()) } else { me.pull_work() };
    // the project, also for a chat with nothing of its own to propose
    let project = match &work {
        Ok(w) => w.project.clone(),
        Err(_) => (if outside { Some(named(call, args)?) } else { me.project() }).map(|p| pulls::job_tree(Path::new(&p)).map_or(p, |(top, ..)| top.display().to_string())).ok_or_else(|| fail("invalid_request", "This chat is not in a project."))?,
    };
    if action == "list" {
        let all = pulls::list(&project, true);
        if all["ok"] != true { return Err(refused(all["error"].as_str().unwrap_or("The project's pull requests can't be read.").to_string())); }
        let mut out = json!({"pulls": all["pulls"].as_array().into_iter().flatten().map(told).collect::<Vec<_>>()});
        if all["error"] != "" { out["note"] = all["error"].clone(); }
        return Ok(out);
    }
    if matches!(action.as_str(), "open" | "update") {
        let text = |key: &str, max: usize| -> Result<String, Failure> {
            let t = opt_text(args, key)?.unwrap_or_default();
            max_len(key, &t, max)?;
            Ok(t)
        };
        let (title, body, base) = (text("title", 200)?, text("body", 20_000)?, text("base", 200)?);
        let mut work = work.map_err(refused)?;
        if !base.trim().is_empty() {
            if !crate::chat_tree::branch_ok(base.trim()) { return Err(fail("invalid_request", "`base` is not a branch's name.")); }
            work.base = base.trim().to_string();
        }
        return pulls::open(&work, &title, &body, false).map(|v| told(&v)).map_err(refused);
    }
    let branch = work.as_ref().map(|w| w.branch.clone());
    let kept = opt_choice(args, "keptIn", &["github", "fridae"])?.map(|k| if k == "fridae" { String::new() } else { crate::github::place_of(&project).map(|p| p.repo).unwrap_or_default() });
    let which = match (number, &branch) {
        (Some(n), _) => Which::Number(n, kept.as_deref()),
        (None, Ok(b)) => Which::Branch(b),
        (None, Err(why)) if outside => return Err(invalid(why.as_str())),
        (None, Err(why)) => return Err(refused(format!("{why} To name another request, pass `number`."))),
    };
    let anyway = opt_bool(args, "anyway")?.unwrap_or(false);
    let asked = if outside && action != "status" { Some(allowed(call, &caller, &action, &project, &which, anyway)?) } else { None };
    let how = How { when_ready: true, anyway };
    match action.as_str() {
        "status" => pulls::look(&project, &which, true),
        "close" => pulls::close(&project, &which),
        _ => match &asked {
            Some(head) => pulls::merge_only(&project, &which, how, Some(&me.id), head),
            None => pulls::merge(&project, &which, how, Some(&me.id)),
        },
    }
    .map(|v| told(&v))
    .map_err(refused)
}
