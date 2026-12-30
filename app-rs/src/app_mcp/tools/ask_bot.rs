//! `ask_bot`: a chat hands work to its project's Bot (`crate::bots`). Shown only once one is connected.

use crate::prelude::*;
use crate::app_mcp::{Access, Call, Hints, Labels, Outcome, Summary, ToolDef, access, invalid, obj_schema, prop_enum, prop_str_max, tool_def};
use super::{max_len, need, opt_choice, text, words};

pub const NAME: &str = "ask_bot";
const MOST: usize = 20_000;
const KINDS: [&str; 3] = ["browser", "mail", "account"];

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "The project's Bot",
        "Hand work to your project's Bot: an agent that lives with another service (such as Grok Bot) and has a cloud computer, a browser and the user's connected accounts (mail, calendar, drive, chat apps and more) there. Use it for what needs those: signing up or in somewhere, looking things up across many pages, filling in or reading websites, anything in the user's accounts. Not for work on this computer or its files, which it cannot see. `task` must stand alone, in a few plain sentences: what to do, what to bring back, and any limits. Write no more than it needs: the user waits while you write. The answer comes later as a message that starts with [Bot]: go on with other work or end your turn, and never wait or poll. Each run spends the user's plan, so ask for everything in one go. Never ask it to pay, send, publish or delete unless the user said so, and never put keys or passwords in `task`.",
        schema, Hints::WRITE, |_| Access::WritesThreads, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("title", prop_str_max(80, "A few words for what it does.")),
        ("task", prop_str_max(MOST, "The whole task. It knows nothing else.")),
        ("kind", prop_enum(&KINDS, "What it needs the Bot for. browser unless you say so.")),
    ], &["title", "task"])
}

fn labels(args: &Object) -> (Labels, Summary) {
    let _ = text(args, "title");
    words("Hand work to", "Handing work to", "Handed work to", "the Bot", "Handed the Bot", "task", "tasks")
}

fn run(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let title = need(args, "title", "Pass `title`.")?;
    let task = need(args, "task", "Pass `task`.")?;
    max_len("task", task, MOST)?;
    let kind = opt_choice(args, "kind", &KINDS)?.unwrap_or_else(|| KINDS[0].into());
    // (the chat of a scheduled run is gone before an answer comes: that goes to the chat which hears of the job)
    let elsewhere = crate::routines::heard_by(&caller.agent.id);
    let (turn, woken) = crate::bots::ask_for(elsewhere.as_ref().unwrap_or(&caller.agent.id), title, task, &kind).map_err(invalid)?;
    let when = if woken { "" } else { " This one cannot be woken: it finds the task when it next looks in, which can take hours. If it is urgent, tell the user to ask it to check Fridae." };
    if elsewhere.is_some() { return Ok(json!({"turn": turn, "sent": true, "next": format!("Its answer goes to the chat that hears of this scheduled job, which carries on with it. End your turn with just NOTHING NEW when nothing else is left to do.{when}")})); }
    Ok(json!({"turn": turn, "sent": true, "next": format!("Its answer comes to this chat as a message that starts with [Bot]. Go on with what does not need it, or end your turn.{when}")}))
}
