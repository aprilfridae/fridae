//! `chat_handoff`: a chat goes on on another of the user's computers (`crate::handoff`). It always asks the user.

use crate::app_mcp::{Call, Hints, Labels, Outcome, Summary, ToolDef, access, card::CardSpec, fail, invalid, obj_schema, prop_str, prop_str_max, tool_def};
use crate::prelude::*;
use super::{max_len, need, opt_text, text, words, writes_threads};

pub const NAME: &str = "chat_handoff";
const MOST: usize = 20_000;

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Move a chat to another computer",
        "Move a chat of this computer, with its project's files, to another of the user's paired computers, where it goes on. Omit `chatId` for this chat. Only when the work needs that computer or the user asked: the user is always asked with a card first. It goes when its turn is over, so end yours; `message` is what it goes on with there. A Bot's job moves along with its chat. For new work there use `machine` of chat_launch or project_manager instead.",
        schema, Hints::WRITE, writes_threads, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("machine", prop_str_max(80, "The paired computer, by its name or id.")),
        ("chatId", prop_str("A chat's id (chatId), not its link.")),
        ("message", prop_str_max(MOST, "What it is to do there first. Without one it waits for the user.")),
    ], &["machine"])
}
fn labels(_: &Object) -> (Labels, Summary) { words("Move", "Moving", "Moved", "a chat to another computer", "Moved", "chat", "chats") }

fn run(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    if text(args, "chatId").is_some_and(|c| crate::chat_relay::split_qualified(c).is_some()) { return Err(invalid("That chat is on another computer. Only the user can move it from there, from the computer menu in its message box.")); }
    let chat = access::resolve_chat(&caller, text(args, "chatId"), true)?;
    if !chat.is_ordinary() || crate::manager::is_manager(&chat.id) || agents::is_protected_standing_chat(&chat.id) { return Err(invalid("That chat stays on this computer.")); }
    let message = opt_text(args, "message")?.filter(|m| !m.trim().is_empty());
    if let Some(m) = &message { max_len("message", m, MOST)?; }
    let (machine, name) = crate::handoff::computer(need(args, "machine", "Pass `machine`.")?).map_err(invalid)?;
    crate::handoff::check(&machine, &name, &chat.ai()).map_err(|e| fail("capability_denied", e))?;
    let files = if chat.project().is_some() { " with its project's files" } else { "" };
    let card = CardSpec { title: format!("Move a chat to {name}"), text: format!("\"{}\" goes to {name}{files} and goes on there. What runs here, such as dev servers, does not come along.", chat.name()), allow: "Move it".into() };
    access::environment_gate(call, &caller, card, true)?;
    crate::handoff::begin(&chat, &machine, &name, message, &caller.agent.id).map_err(invalid)?;
    let next = if chat.id == caller.agent.id { "End your turn now: the chat goes there when it is over." } else { "It goes there when its turn is over." };
    Ok(json!({"chatId": chat.id, "moving": true, "machineName": name, "next": next}))
}
