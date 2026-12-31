//! What a manager may do itself: read, look something up, and hand work out. Everything that would do the work (a shell,
//! writing files, helpers of its own, other people's tool servers) is taken from it, on every AI that can answer there.
//!
//! The limits hold only while one of the user's AIs answers in its chat. A bot that lives elsewhere has its own (`bots::door`).
//! Each launcher takes away what its AI has (`agents`, `codex`, `opencode`, `acp`, `antigravity`, `cursor`); what is here is
//! common to all: Fridae's own tools, the tool servers, and what the chat is told.

use crate::app_mcp::{Failure, fail, tools};
use crate::prelude::*;

/// `RBXKIT_AGENT_ROLE` of its rbxkit, which then has only what a manager needs (`rbxtools.MANAGER_TOOLS`).
pub const ROLE: &str = "manager";

/// Fridae's tools a manager has. A new tool is not among them until somebody puts it here.
const TOOLS: [&str; 32] = [
    tools::manager::NAME, tools::scripts::NAME, tools::cron::NAME, tools::ask_bot::NAME, "ask_user", "pull_request",
    "fridae_capabilities", crate::app_mcp::exposure::TOOL_SEARCH, crate::app_mcp::exposure::TOOL_CALL,
    "chat_list", "chat_search", "chat_read", "chat_send", "chat_interrupt", "chat_update", "chat_organize", "chat_configure",
    "chat_queue", "chat_launch", "chat_handoff",
    "memory_file", "project_list", "project_read", "project_create", "project_update", "project_delete",
    "settings_read", "settings_update", "theme_read", "theme_set", "computer", tools::bots::NAME,
];

/// Whether this chat hands work out and does none: a manager's, with one of the user's AIs or a program here
/// answering in it. (One that has a
/// job of its own does that itself.)
pub fn locked(chat: &str) -> bool { crate::master::is(chat) || super::of_chat(chat).is_some_and(|m| !m.works && (!m.bot_runs() || crate::bots::runs_here(&m.by))) }

/// Whether a tool of Fridae's is kept from this chat. Asked where tools are listed, searched for and called: one that is only
/// not listed could still be called by its name.
pub fn refuses(chat: &str, tool: &str) -> bool {
    // (the master Bot leads Bots and no project: a job of its own would be nobody's)
    if crate::master::is(chat) { return !TOOLS.contains(&tool) || matches!(tool, tools::manager::NAME | tools::scripts::NAME); }
    !TOOLS.contains(&tool) && locked(chat)
}

pub fn refusal(tool: &str) -> Failure {
    if tool == tools::manager::NAME || tool == tools::scripts::NAME { return fail("capability_denied", format!("The master Bot has no project, and so no {tool}. Tell the project's captain, with `bots`.")); }
    fail("capability_denied", format!("A project's manager hands work out and does none itself, so it has no {tool}. Start a job with project_manager (action start): its chat can."))
}

/// The tool servers a manager keeps: the user's others (GitHub, a browser, Blender) could do the work.
pub fn keep_servers(servers: &mut Value) {
    if let Some(all) = servers.as_object_mut() { all.retain(|name, _| name == "rbxkit" || name == crate::app_mcp::SERVER_NAME); }
}

/// What a manager is told before its own instructions, in place of what a chat that does the work is told.
const BASE: &str = include_str!("../text/manager_base.txt");

/// Read-only manager instructions. `folder`: the project's, or its copy that the chat has.
pub fn instructions(chat: &str, ai: &str, folder: Option<&str>) -> String {
    if crate::master::is(chat) { return crate::master::instructions(); }
    let reads = match ai {
        // (it reads through its shell, and looks things up only together with that)
        "chatgpt" => "You have no shell, and with it neither files nor the web: read PROJECT.md with `memory_file`. For anything else start a job.",
        _ => "You can read the project's files and look things up on the web. You have no shell and cannot write a file.",
    };
    let place = folder.map(|f| format!("The project's folder is {f}. ")).unwrap_or_default();
    BASE.replace("{place}", &place).replace("{reads}", reads) + &super::prompt(chat)
}

/// Ends every message to a manager: an AI that got its instructions once has lost them after a compaction.
pub fn reminder(chat: &str) -> &'static str { if crate::master::is(chat) { crate::master::REMINDER } else { REMINDER } }
pub(crate) const REMINDER: &str = "\n\n[You are this project's captain: read, answer, and hand work out with project_manager. You cannot do the work yourself.]";
