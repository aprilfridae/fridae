//! `project_manager`: a project's manager keeps its jobs with it (`crate::manager`). Only a manager's chat is shown it.

use crate::prelude::*;
use crate::app_mcp::{Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, fail, invalid, obj_schema, prop_bool, prop_enum, prop_str, prop_str_arr, prop_str_max, tool_def};
use crate::manager::{self, DONE, NEEDS, STOPPED};
use super::chats::{model_selection_prop, selection_arg};
use super::{chat_chip, max_len, need, opt_choice, opt_text, text, words};

pub const NAME: &str = "project_manager";
const MOST: usize = 120_000;
const ACTIONS: [&str; 11] = ["overview", "combine", "start", "update", "card", "answer", "status", "take_over", "give_back", "drop", "works"];

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Project manager",
        "overview lists jobs and pullGroups. combine checks a group by job. start queues title and message after dependencies. update sets done, needs or stopped, or revises a waiting message. Read a card before you answer, using only the user's words. status sets or clears a short sidebar line. take_over adopts a chat silently. give_back releases it. drop removes a job. works sets whether you do the job yourself. Use chat_send for follow-up. Never poll or wait for jobs. They report back.",
        schema, Hints::WRITE, |a| if matches!(text(a, "action"), Some("overview" | "card")) { Access::Reads } else { Access::WritesThreads }, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("action", prop_enum(&ACTIONS, "")),
        ("job", prop_str("Job id.")),
        ("title", prop_str_max(60, "Short job title.")),
        ("message", prop_str_max(MOST, "start: the whole task. The chat knows nothing else. update: the new one, for a job that still waits. answer: your own words, alone or with a `choice`. status: what you are doing.")),
        ("card", prop_str("answer: the `card` that action card gave you.")),
        ("choice", prop_str("Answer label or selected alternative job id.")),
        ("alternative", prop_bool("start: competing solution, only if requested.")),
        ("issueProvider", prop_str("start: optional connected tracker, github, gitlab, linear or jira. Pass issueScope and issueId too.")),
        ("issueScope", prop_str("The connected repository, team or project key.")),
        ("issueId", prop_str("Issue number, ID or key. Reuses the existing job for repeat deliveries.")),
        ("issueQuery", prop_str("Optional search for a Linear or Jira issue.")),
        ("after", prop_str_arr("start: ids of jobs to be finished first.")),
        ("chatId", prop_str("Open project chat to reuse or take over.")),
        ("machine", prop_str_max(80, "start: leave it out. Only to pick among otherComputers; with a Linux server linked jobs run nowhere else.")),
        ("modelSelection", model_selection_prop()),
        ("state", prop_enum(&[DONE, NEEDS, STOPPED], "update.")),
        ("itself", prop_bool("works.")),
        ("note", prop_str_max(300, "update: what came of it, or the question for the user, in a few words.")),
    ], &["action"])
}

fn labels(args: &Object) -> (Labels, Summary) {
    match text(args, "action") {
        Some("combine") => words("Verify", "Verifying", "Verified", "combined changes", "Requested verification", "group", "groups"),
        Some("start") => words("Start", "Starting", "Started", "a job", "Started", "job", "jobs"),
        Some("update") => words("Mark", "Marking", "Marked", "a job", "Marked", "job", "jobs"),
        Some("card") => words("Read", "Reading", "Read", "a job's question", "Read", "question", "questions"),
        Some("answer") => words("Answer", "Answering", "Answered", "a job", "Answered", "job", "jobs"),
        Some("status") => words("Set", "Setting", "Set", "its status line", "Set its status line", "time", "times"),
        Some("take_over") => words("Take over", "Taking over", "Took over", "a chat", "Took over", "chat", "chats"),
        Some("give_back") => words("Give back", "Giving back", "Gave back", "a chat", "Gave back", "chat", "chats"),
        Some("works") => words("Change", "Changing", "Changed", "how it works", "Changed how it works", "time", "times"),
        Some("drop") => words("Drop", "Dropping", "Dropped", "a job", "Dropped", "job", "jobs"),
        _ => words("Look at", "Looking at", "Looked at", "the jobs", "Looked at the jobs", "time", "times"),
    }
}

fn run(call: &Call, args: &Object) -> Outcome {
    let action = opt_choice(args, "action", &ACTIONS)?.ok_or_else(|| invalid("Pass action: overview, combine, start, update, card, answer, status, take_over, give_back, drop or works."))?;
    let caller = if matches!(action.as_str(), "overview" | "card") { access::read_caller(call.scope)? } else { access::writing_caller(call.scope)? };
    let m = manager::of_chat(&caller.agent.id).ok_or_else(|| fail("capability_denied", "This chat is not a project's manager."))?;
    let gone = || -> Failure { invalid("There is no job with that id, or it has not started yet. See overview.") };
    match action.as_str() {
        "overview" => { let v = manager::overview(&m.seat()); manager::saw(&m.chat, &v); Ok(v) }
        "combine" => manager::combined::start(&m.seat(), need(args, "job", "Pass a job in the group.")?, opt_text(args, "choice")?.as_deref().unwrap_or(""), false).map_err(invalid),
        "start" => {
            let title = need(args, "title", "Pass `title`.")?.to_string();
            let message = opt_text(args, "message")?.filter(|t| !t.trim().is_empty()).ok_or_else(|| invalid("Pass `message`."))?;
            max_len("message", &message, MOST)?;
            let after = match args.get("after") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(a)) if a.iter().all(Value::is_string) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                Some(_) => return Err(invalid("`after` takes job ids.")),
            };
            let (ai, model, effort, account) = selection_arg(args)?;
            let j = manager::source::linked(&m.seat(), manager::Start { alternative: super::opt_bool(args, "alternative")?.unwrap_or(false), title, message, after, chat: opt_text(args, "chatId")?.unwrap_or_default(), ai, model, effort, account, machine: opt_text(args, "machine")?.unwrap_or_default() }, text(args,"issueProvider").unwrap_or(""), text(args,"issueScope").unwrap_or(""), text(args,"issueId").unwrap_or(""), text(args,"issueQuery").unwrap_or("")).map_err(invalid)?;
            if !j.chat.is_empty() { call.links(vec![chat_chip(&j.chat, &j.title)]); }
            Ok(json!({"job": j.id, "title": j.title, "state": j.state, "note": j.waits_for(), "computer": j.on(), "chatId": j.chat, "link": (!j.chat.is_empty()).then(|| crate::app_mcp::chat_link(&j.chat, &j.title))}))
        }
        "update" => {
            let id = need(args, "job", "Pass `job`.")?;
            if let Some(message) = opt_text(args, "message")?.filter(|t| !t.trim().is_empty()) {
                max_len("message", &message, MOST)?;
                if !manager::rebrief(&m.seat(), id, &message) { return Err(invalid("That job is not waiting any more. Use chat_send to tell its chat.")); }
                return Ok(json!({"job": id, "state": manager::WAITING}));
            }
            let state = opt_choice(args, "state", &[DONE, NEEDS, STOPPED])?.ok_or_else(|| invalid("Pass `state`, or a new `message` for a job that waits."))?;
            if state == DONE { manager::still_asks(&m.seat(), id).map_err(invalid)?; }
            if state == STOPPED { manager::stop_job(&m.seat(), id).map_err(invalid)?; }
            if !manager::set_job(&m.seat(), id, &state, opt_text(args, "note")?.as_deref()) { return Err(gone()); }
            Ok(json!({"job": id, "state": state}))
        }
        "card" => manager::read_ask(&m.seat(), need(args, "job", "Pass `job`.")?).map_err(invalid),
        "answer" => manager::answer_ask(&m.seat(), need(args, "job", "Pass `job`.")?, need(args, "card", "Pass `card`, from action card.")?, opt_text(args, "choice")?.as_deref(), opt_text(args, "message")?.as_deref()).map_err(invalid),
        "status" => {
            let line = args.get("message").and_then(Value::as_str).ok_or_else(|| invalid("Pass `message`: the line, or \"\" to take it away."))?;
            Ok(json!({"status": manager::set_status(&m.seat(), line).map_err(invalid)?}))
        }
        "works" => {
            let itself = super::opt_bool(args, "itself")?.ok_or_else(|| invalid("Pass `itself`: true or false."))?;
            let changed = manager::set_works(&m.seat(), itself).map_err(invalid)?;
            Ok(json!({"itself": itself, "next": if changed { "End your turn now, with a line to the user. You are started again at once, with the tools for it." } else { "It is that way already. Go on." }}))
        }
        "take_over" => {
            let j = manager::adopt(&m.seat(), need(args, "chatId", "Pass `chatId`.")?, false).map_err(invalid)?;
            if !j.chat.is_empty() { call.links(vec![chat_chip(&j.chat, &j.title)]); }
            Ok(json!({"job": j.id, "title": j.title, "state": j.state, "chatId": j.chat}))
        }
        "give_back" => {
            let j = manager::release(&m.seat(), need(args, "job", "Pass `job`.")?, false).map_err(invalid)?;
            Ok(json!({"chatId": j.chat, "title": j.title, "givenBack": true}))
        }
        _ => {
            let id = need(args, "job", "Pass `job`.")?;
            if !manager::drop_job(&m.seat(), id) { return Err(gone()); }
            Ok(json!({"job": id, "dropped": true}))
        }
    }
}
