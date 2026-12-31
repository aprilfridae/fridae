//! `bots`: how the master Bot leads the captains, and a captain its crew (`crate::master`). Only a chat that has Bots to lead
//! is shown it.
use crate::app_mcp::{Access, Call, Hints, Labels, Outcome, Summary, ToolDef, access, chat_link, fail, invalid, obj_schema, prop_bool, prop_enum, prop_str, prop_str_max, tool_def};
use crate::{manager, master, prelude::*};
use super::{chat_chip, max_len, need, opt_bool, opt_choice, opt_text, text, words};

pub const NAME: &str = "bots";
const ACTIONS: [&str; 6] = ["list", "tell", "read", "make", "stop", "status"];

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Lead the Bots",
        "list shows the Bots you lead, their projects and what they are at. tell gives one a task: call it once for each Bot that has a part, and they work at the same time. They report back to you by themselves, so never poll. read shows a Bot's last reply and its jobs. make adds a Bot to a project for a lasting task. stop ends what one is at. status sets or clears your own short line.",
        schema, Hints::WRITE, |a| if matches!(text(a, "action"), Some("list" | "read")) { Access::Reads } else { Access::WritesThreads }, labels, run)
}
fn schema() -> Value {
    obj_schema(&[
        ("action", prop_enum(&ACTIONS, "")),
        ("bot", prop_str("Which one: its `bot` id from list, or its name.")),
        ("title", prop_str_max(60, "tell: the task in a few words.")),
        ("message", prop_str_max(60_000, "tell: the whole task; the Bot knows nothing else. status: your line, or \"\".")),
        ("answers", prop_bool("tell: whether your message is the user's answer to what that Bot asked them. Needed only while it has a question open.")),
        ("projectId", prop_str("make: the project's id, from project_list.")),
        ("name", prop_str_max(40, "make.")),
        ("role", prop_str_max(300, "make: what it is for, in the user's words.")),
    ], &["action"])
}
fn labels(args: &Object) -> (Labels, Summary) {
    match text(args, "action") {
        Some("tell") => words("Pass work to", "Passing work to", "Passed work to", "a Bot", "Passed work to", "Bot", "Bots"),
        Some("read") => words("Read", "Reading", "Read", "a Bot's reply", "Read", "Bot's reply", "Bots' replies"),
        Some("make") => words("Make", "Making", "Made", "a Bot", "Made", "Bot", "Bots"),
        Some("stop") => words("Stop", "Stopping", "Stopped", "a Bot", "Stopped", "Bot", "Bots"),
        Some("status") => words("Set", "Setting", "Set", "its status line", "Set its status line", "time", "times"),
        _ => words("Look at", "Looking at", "Looked at", "the Bots", "Looked at the Bots", "time", "times"),
    }
}
fn run(call: &Call, args: &Object) -> Outcome {
    let me = call.scope.chat.as_str();
    if !master::leads(me) { return Err(fail("capability_denied", "You have no other Bots to lead.")); }
    let which = || need(args, "bot", "Pass `bot`: its id from list, or its name.");
    match opt_choice(args, "action", &ACTIONS)?.ok_or_else(|| invalid("Pass action: list, tell, read, make, stop or status."))?.as_str() {
        "list" => { access::read_caller(call.scope)?; Ok(json!({"bots": master::bots(me)})) }
        "read" => { access::read_caller(call.scope)?; master::look(me, which()?).map_err(invalid) }
        "tell" => {
            access::writing_caller(call.scope)?;
            let message = opt_text(args, "message")?.unwrap_or_default();
            max_len("message", &message, 60_000)?;
            let o = master::give(me, which()?, text(args, "title").unwrap_or(""), &message, opt_bool(args, "answers")?).map_err(invalid)?;
            call.links(vec![chat_chip(&o.chat, &o.bot)]);
            Ok(json!({"order": o.id, "given": o.title, "link": chat_link(&o.chat, &o.bot), "next": "It reports back by itself. Tell the others that have a part, then answer the user."}))
        }
        "make" => {
            access::writing_caller(call.scope)?;
            if !master::is(me) { return Err(fail("capability_denied", "Only the user or the master Bot makes a Bot. Start a job with project_manager instead.")); }
            let id = need(args, "projectId", "Pass `projectId`, from project_list.")?;
            let project = crate::projects::list().into_iter().find_map(|p| p.owned("path").filter(|x| crate::app_mcp::project_id(x) == id)).ok_or_else(|| invalid("There is no project with that id on this computer."))?;
            let m = manager::add_one(&project, need(args, "name", "Pass `name`.")?, text(args, "role").unwrap_or(""), None).map_err(invalid)?;
            call.links(vec![chat_chip(&m.chat, &m.bot.name)]);
            Ok(json!({"bot": manager::seat_id(&m.seat()), "name": m.bot.name, "link": chat_link(&m.chat, &m.bot.name)}))
        }
        "stop" => { access::writing_caller(call.scope)?; let n = master::stop(me, which()?).map_err(invalid)?; Ok(json!({"stopped": true, "jobsStopped": n})) }
        _ if !master::is(me) => Err(invalid("Set your line with project_manager, action status.")),
        _ => { access::writing_caller(call.scope)?; Ok(json!({"status": master::set_status(args.str("message").unwrap_or(""))})) }
    }
}
