//! `grok_bot`: a chat hands work to the user's Grok Bot (`crate::grok_bot`). Shown only once the Bot is connected.

use crate::prelude::*;
use crate::app_mcp::{Access, Call, Hints, Labels, Outcome, Summary, ToolDef, access, invalid, obj_schema, prop_str_max, tool_def};
use super::{max_len, need, text, words};

pub const NAME: &str = "grok_bot";
const MOST: usize = 20_000;

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Grok Bot",
        "Hand work to the user's Grok Bot: an agent with its own cloud computer, a fast browser and the user's connected accounts (mail, calendar, drive, chat apps and more). Use it for what needs those: looking things up across many pages, filling in or reading websites, anything in the user's accounts. Not for work on this computer or its files, which it cannot see. `task` must stand alone: what to do, what to bring back and in what form, and any limits. The answer comes later as a message that starts with [Grok Bot]: go on with other work or end your turn, and never wait or poll. Each run spends the user's plan, so ask for everything in one go. Never ask it to pay, send, publish or delete unless the user said so, and never put keys or passwords in `task`.",
        schema, Hints::WRITE, |_| Access::WritesThreads, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("title", prop_str_max(80, "A few words for what it does.")),
        ("task", prop_str_max(MOST, "The whole task. It knows nothing else.")),
    ], &["title", "task"])
}

fn labels(args: &Object) -> (Labels, Summary) {
    let _ = text(args, "title");
    words("Hand work to", "Handing work to", "Handed work to", "Grok Bot", "Handed Grok Bot", "task", "tasks")
}

fn run(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let title = need(args, "title", "Pass `title`.")?;
    let task = need(args, "task", "Pass `task`.")?;
    max_len("task", task, MOST)?;
    let turn = crate::grok_bot::ask(&caller.agent.id, title, task).map_err(invalid)?;
    Ok(json!({"turn": turn, "sent": true, "next": "Its answer comes to this chat as a message that starts with [Grok Bot]. Go on with what does not need it, or end your turn."}))
}
