//! Gemini as a chat's AI, through Google's Antigravity command-line tool `agy` run without its own interface.
//!
//! This file is a process per message, which is how a Gemini chat runs by default, and what it shares with the other
//! way, one `agy acp` process kept open for the chat (`acp.rs`, `agents::GeminiLaunch`; built, on request only, see
//! DEVELOPING.md): the model list, the standing instructions, the `Out` values a turn is read into.
//!
//!   agy --input-format stream-json --output-format stream-json --mode accept-edits --settings {...}
//!
//! One JSON line with the message goes in on stdin; one JSON event per line comes out: `init`, then
//! `step_update` for each step and each piece of text, then `result`. Checked against agy 1.5.10.
//!
//! How this differs from Claude Code, and why:
//! - There is no flag for standing instructions, so they are placed at the top of a conversation's first message.
//! - Tool servers are read from `<workspace>/.agents/mcp_config.json`, so each chat gets a workspace folder.
//! - It is limited the same way Claude Code is: the settings passed for the session allow our two tool servers,
//!   and `accept-edits` lets it write files. A shell command is refused by a deny rule of the app's (`command(*)`),
//!   which tells the model no and lets the turn carry on. Anything else that needs approval (the browser) is
//!   refused because nobody is there to approve it, and that refusal ends its turn with a note on stderr, which
//!   `explain` turns into a message for the user. Full auto refuses nothing but writes to the app's own files.
//! - Reading files: `read_file(*)` is allowed, as Claude Code's Read is, but never the places that hold a sign-in or a
//!   key (`paths::app_secrets`: a `read_file(<path>)` deny rule each). A deny rule beats an allow (measured, agy with
//!   `gemini-3.8-flash-low`, 2026-11-25: under these two rules a file outside the workspace was read and one in a denied
//!   folder was refused with "permission check failed", and the turn carried on). Without the allow, Ask me ended the
//!   turn at the first read outside the workspace ("auto-denied").
//! - The swarm board's hook (`swarm::live`): `<workspace>/.agents/hooks.json` holds a `PreInvocation` hook of the app's
//!   (`write_hooks`), which shows a Lead or member what is new for it before each model call. agy runs whatever that
//!   file names, so it is the app's to write, as the list of tool servers is (`own_list`).
//! - Its own `generate_image` tool needs no approval. The picture lands in agy's folder for the conversation and
//!   is shown in the chat from there (`Generated`); `rbx_image keep` copies it into the game's project.
//! - Tools on a server are all called through one built-in tool, `call_mcp_tool`, which names the real one in
//!   its parameters.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};

use serde_json::{Map, Value, json};

use crate::paths;

/// The models each account was last offered, by its name ("" for the user's own). Each answer replaces the
/// account's list: Google offers an account Gemini 4 Hydrogen alone once its weekly allowance is used up, and the
/// whole list again after the reset (measured, 2026-12-02), so a list kept from the first answer goes wrong.
type Lists = HashMap<String, Vec<(String, String)>>;
static MODELS: Mutex<Option<Lists>> = Mutex::new(None);

/// `list` kept as `account`'s (None: the user's own). An empty answer (signed out, offline) leaves the last list.
fn keep_in(lists: &mut Lists, account: Option<&str>, list: Vec<(String, String)>) {
    if !list.is_empty() {
        lists.insert(account.unwrap_or_default().to_string(), list);
    }
}

/// The list the model menu shows: that of the account a chat runs on (`account`, None for the user's own), else the
/// user's own, else any account's that has come.
fn menu_list(lists: &Lists, account: Option<&str>) -> Vec<(String, String)> {
    lists
        .get(account.unwrap_or_default())
        .filter(|l| !l.is_empty())
        .or_else(|| lists.get("").filter(|l| !l.is_empty()))
        .or_else(|| lists.values().find(|l| !l.is_empty()))
        .cloned()
        .unwrap_or_default()
}

/// Whether any account was offered the model `id`.
fn known_in(lists: &Lists, id: &str) -> bool {
    lists.values().flatten().any(|(known, _)| known == id)
}

fn with_lists<T>(f: impl FnOnce(&mut Lists) -> T) -> T {
    f(MODELS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// Ask Antigravity which models it offers (`agy models` prints one "id<tab>name" per line) and keep the list. It
/// goes to the network, so only from a background thread (`signin::check`, at start and when the sign-in is asked
/// about: with nobody signed in it prints no list but "Please sign in", which is how the app knows). Hands back what
/// it printed (output, error output, ended well); None when agy is not installed, could not be run, or did not answer
/// in time. The list is
/// kept once it has come: an empty answer (signed out, offline) leaves it to a later one.
pub fn ask_models() -> Option<(String, String, bool, Option<String>)> {
    ask_models_of(None)
}

/// The same question asked of an account: the user's own (None), whose answer fills the model menu, or an added one
/// by its name (in its own home, `accounts::env_of`; None when it has no folder, and then nothing is run). Last: the
/// account agy says in its log of the run that it signed in as (it never prints it), when it says.
pub fn ask_models_of(account: Option<&str>) -> Option<(String, String, bool, Option<String>)> {
    let exe = paths::find_antigravity()?;
    let mut cmd = Command::new(exe);
    cmd.arg("models");
    paths::child_env(&mut cmd, "gemini");
    if account.is_some() {
        if !crate::accounts::env_of(&mut cmd, "gemini", account) {
            return None;
        }
    } else if let Some(h) = home_override() {
        cmd.env("HOME", h);
    }
    // the home agy runs in, for its log: an added account's own (`accounts::home`), else the user's
    let home = cmd.get_envs().find(|(k, _)| *k == if cfg!(windows) { "USERPROFILE" } else { "HOME" }).and_then(|(_, v)| v.map(PathBuf::from)).unwrap_or_else(paths::home_dir);
    let began = std::time::SystemTime::now();
    // with a time limit, in a group of its own and in the ledger: one that hangs (offline) is ended
    let (stdout, mut stderr, ok) = crate::signin::run_limited(cmd, crate::signin::CHECK_WAIT)?;
    // Google's "Verify your account to continue" reaches only agy's log, never what it prints (measured, 2026-11-25)
    let logs = run_logs(&home, began);
    if logs.iter().any(|t| crate::signin::asks_to_verify(t)) {
        stderr.push_str("\nVerify your account to continue.\n");
    }
    let who = who_in(&home, &logs);
    with_lists(|lists| keep_in(lists, account, model_lines(&stdout)));
    Some((stdout, stderr, ok, who))
}

/// The account agy in `home` is signed in as: what this run's own log says (`signed_in_as`), else the newest earlier
/// log in that same home that names one (an agy that names it only when it signs in, or a run whose log came late).
/// Only ever read for an answer that is signed in (`signin::as_whom`), so an old name never signs anyone in. At most
/// `WHO_LOGS` of the newest logs are read.
fn who_in(home: &Path, this_run: &[String]) -> Option<String> {
    if let Some(who) = this_run.iter().rev().find_map(|t| signed_in_as(t)) {
        return Some(who);
    }
    let dir = home.join(".gemini").join("antigravity-cli").join("log");
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("cli-"))
        .filter_map(|e| Some((e.metadata().and_then(|m| m.modified()).ok()?, e.path())))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(WHO_LOGS).find_map(|(_, p)| signed_in_as(&fs::read_to_string(p).ok()?))
}

/// How many of agy's newest logs `who_in` reads back through (each run writes one).
const WHO_LOGS: usize = 40;

/// The logs agy wrote in `home` since `began` (`<home>/.gemini/antigravity-cli/log/cli-*.log`, one per run), oldest
/// first. Read only; a missing folder is none.
fn run_logs(home: &Path, began: std::time::SystemTime) -> Vec<String> {
    let dir = home.join(".gemini").join("antigravity-cli").join("log");
    let Ok(entries) = fs::read_dir(&dir) else { return Vec::new() };
    // a moment's slack: the file's time is when agy last wrote it, which is after the run began
    let since = began - std::time::Duration::from_secs(2);
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("cli-"))
        .filter_map(|e| Some((e.metadata().and_then(|m| m.modified()).ok().filter(|t| *t >= since)?, e.path())))
        .collect();
    found.sort();
    found.into_iter().filter_map(|(_, p)| fs::read_to_string(p).ok()).collect()
}

/// Whether a log agy wrote in `home` since `began` has Google's request to verify the account
/// (`signin::asks_to_verify`).
pub(crate) fn log_asks_to_verify(home: &Path, began: std::time::SystemTime) -> bool {
    run_logs(home, began).iter().any(|t| crate::signin::asks_to_verify(t))
}

/// The account a log of agy's says it signed in as: its "OAuth: authenticated successfully as <email>" line (measured,
/// 2026-11-30: every run writes it), the last one if more.
pub fn signed_in_as(log: &str) -> Option<String> {
    const SAID: &str = "authenticated successfully as ";
    log.lines().rev().find_map(|l| {
        let who = l[l.find(SAID)? + SAID.len()..].split_whitespace().next()?.trim_end_matches(['.', ',']);
        (who.contains('@') && !who.starts_with('@') && !who.ends_with('@')).then(|| who.to_string())
    })
}

/// The "id<tab>name" lines of `agy models`.
fn model_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, name)| (id.trim().to_string(), name.trim().to_string()))
        .filter(|(id, name)| !id.is_empty() && !id.contains(' ') && !name.is_empty())
        .collect()
}

/// FRIDAE_AGY_HOME and FRIDAE_AGY_DIR (testing only, debug builds only): a copy of the app with a scratch HOME gives
/// agy alone the real one, where it finds its sign-in, and its kept process a data folder of its own (`agy acp
/// --gemini-dir`), so nothing is written among the user's own agy conversations. The app's tool server gets the
/// app's HOME back in its entry.
#[cfg(debug_assertions)]
pub fn home_override() -> Option<std::path::PathBuf> {
    std::env::var_os("FRIDAE_AGY_HOME").filter(|v| !v.is_empty()).map(std::path::PathBuf::from)
}

#[cfg(debug_assertions)]
pub fn dir_override() -> Option<std::path::PathBuf> {
    std::env::var_os("FRIDAE_AGY_DIR").filter(|v| !v.is_empty()).map(std::path::PathBuf::from)
}

#[cfg(not(debug_assertions))]
pub fn home_override() -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(debug_assertions))]
pub fn dir_override() -> Option<std::path::PathBuf> {
    None
}

/// FRIDAE_AGY_SHELL (testing only, debug builds only): the SHELL a kept agy is told of instead of `/bin/sh`, to
/// measure whether it goes by it.
#[cfg(debug_assertions)]
pub fn shell_override() -> Option<std::ffi::OsString> {
    std::env::var_os("FRIDAE_AGY_SHELL").filter(|v| !v.is_empty())
}

#[cfg(not(debug_assertions))]
pub fn shell_override() -> Option<std::ffi::OsString> {
    None
}

/// The models Antigravity offers, as (id, name), to the account a new Gemini chat starts on (`start_account`): the
/// user's own, or the added account chats go to while the user's own is used up. Empty until a list has arrived.
pub fn models() -> Vec<(String, String)> {
    let start = start_account();
    with_lists(|lists| menu_list(lists, start.as_deref()))
}

/// The models the account `account` (None: the user's own) was offered, as `models` falls back.
pub fn models_of(account: Option<&str>) -> Vec<(String, String)> {
    with_lists(|lists| menu_list(lists, account))
}

/// Whether any of the user's Gemini accounts is offered the model `id`.
pub fn knows(id: &str) -> bool {
    with_lists(|lists| known_in(lists, id))
}

/// The added account a new Gemini chat starts on (`accounts::pick`), None for the user's own.
fn start_account() -> Option<String> {
    let list = crate::accounts::list("gemini");
    let n = crate::accounts::pick(&crate::accounts::slots("gemini", &list, paths::now_secs()));
    (n >= 2).then(|| list.get(n as usize - 2).cloned()).flatten()
}

/// Each account's menu by its place ("1": the user's own, "2" and up: the added ones in their order), for the page:
/// a chat that runs on an account is shown that account's models.
pub fn models_by_place() -> Value {
    let mut out = Map::new();
    out.insert("1".into(), json!(models_of(None)));
    for (i, name) in crate::accounts::list("gemini").iter().enumerate() {
        out.insert((i + 2).to_string(), json!(models_of(Some(name))));
    }
    Value::Object(out)
}

/// The model a Gemini chat uses unless the user picks another: Gemini 4 Carbon where Antigravity offers it
/// (its middle level, since effort is chosen separately), else the first model it lists.
pub fn default_model() -> Option<String> {
    let list = models();
    let carbon: Vec<&(String, String)> = list.iter().filter(|(id, name)| id.contains("carbon") || name.to_lowercase().contains("carbon")).collect();
    carbon
        .iter()
        .find(|(id, _)| id.ends_with("-medium"))
        .or(carbon.first())
        .or(list.iter().find(|(id, _)| id.starts_with("gemini")).as_ref())
        .or(list.first().as_ref())
        .map(|(id, _)| id.clone())
}

/// Whether a model's id ends in its own thinking level (`gemini-4-neon-high`, `gemini-3.8-flash-low`). Such a model is
/// never given `--effort`: agy refuses the turn when the two differ.
pub fn names_its_level(id: &str) -> bool {
    id.rsplit_once('-').is_some_and(|(_, last)| matches!(last, "low" | "medium" | "high" | "xhigh" | "max"))
}

/// Whether agy is given the effort setting with this model: never for one that names its own level, nor for an
/// orchestrator (`gemini-pro-orchestrator-neon`), whose effort is its own and not chosen.
pub fn takes_effort(id: &str) -> bool {
    !names_its_level(id) && !id.to_ascii_lowercase().contains("orchestrator")
}

/// A model's name for showing, from its id.
pub fn model_name(id: &str) -> String {
    with_lists(|lists| lists.values().flatten().find(|(known, _)| known == id).map(|(_, name)| name.clone())).unwrap_or_else(|| id.to_string())
}

/// The arguments of the command for one turn in `workspace` (run there), with our tool servers written where
/// Antigravity looks for them.
#[cfg(test)]
pub fn turn_args(workspace: &Path, servers: &Value, conversation: Option<&str>, model: Option<&str>, effort: Option<&str>, full: bool) -> Vec<String> {
    turn_args_allowing(workspace, servers, conversation, model, effort, full, &[])
}

/// `turn_args`, with the programs the user allowed (`programs`): the app's tools that run code the AI writes
/// (`opencode::RUNS_CODE`) are refused in Ask me, as every command is there, unless the user allowed them by name.
pub fn turn_args_allowing(workspace: &Path, servers: &Value, conversation: Option<&str>, model: Option<&str>, effort: Option<&str>, full: bool, programs: &[String]) -> Vec<String> {
    write_servers(workspace, servers);
    write_hooks(workspace, servers["rbxkit"]["env"]["RBXKIT_AGENT_ID"].as_str().unwrap_or(""));
    let mut allowed: Vec<String> = servers.as_object().map(|s| s.keys().map(|name| format!("mcp({name}/*)")).collect()).unwrap_or_default();
    // reading files anywhere, as Claude Code may (a turn in Ask me otherwise ends at the first file outside the
    // workspace); the places with a sign-in or a key are denied below, and a deny beats an allow (module comment)
    allowed.push(READ_ANY.into());
    let mut args: Vec<String> = ["--input-format", "stream-json", "--output-format", "stream-json", "--mode", "accept-edits", "--settings"].iter().map(|a| a.to_string()).collect();
    // the app's settings are never written by an agent (Antigravity's `write_file(<absolute path>)` rule)
    let mut deny = denied();
    // nor is the workspace's own list of tool servers: agy starts whatever that list names, and the app keeps the
    // entries it did not make (`write_servers`). The kept path protects it too (`GeminiLaunch::new`). Measured in
    // Ask me (`commands-refused-softly-and-own-server-list.ndjson`): the write was refused, the turn went on, and
    // another file in the workspace was written.
    deny.extend(own_list(workspace));
    // never a sign-in or a key
    deny.extend(paths::app_secrets().iter().map(|p| format!("read_file({})", p.display())));
    // always refuse an unguarded global `fast` agy-fast CLI plugin inside Fridae chats when Fridae manages agy_fast,
    // and in Ask me always deny `apply_edits` / `run_checks` on `agy_fast` regardless of any shared config state
    if servers[crate::agy_fast::SERVER_NAME].is_object() {
        deny.push("mcp(fast/*)".into());
    }
    if !full {
        // A command needs approval nobody is there to give, and a step refused for that ends the turn at once
        // ("auto-denied", `explain`). Refused by a rule of ours instead, the model is told no and the turn carries
        // on (measured, agy 1.5.15: `tests/fixtures/gemini/command-refused-softly-then-image.ndjson`; a command with
        // a path, one with a pipe and one with `&&` likewise, in the recording named above). The programs the user
        // allowed are not handed to agy: it runs commands through zsh, which reads the user's `.zshenv`.
        deny.push(COMMANDS_REFUSED.into());
        if servers[crate::agy_fast::SERVER_NAME].is_object() {
            deny.push(format!("mcp({}/apply_edits)", crate::agy_fast::SERVER_NAME));
            deny.push(format!("mcp({}/run_checks)", crate::agy_fast::SERVER_NAME));
        }
        // the app's tools that run code the AI writes are a command by another name
        if servers["rbxkit"].is_object() {
            deny.extend(crate::opencode::RUNS_CODE.iter().filter(|t| !programs.iter().any(|p| p == *t)).map(|t| format!("mcp(rbxkit/{t})")));
        }
    }
    args.push(json!({"permissions": {"allow": allowed, "deny": deny}}).to_string());
    if full {
        args.push("--dangerously-skip-permissions".into()); // full auto: nothing is refused
    }
    for (flag, value) in [("--conversation", conversation), ("--model", model), ("--effort", effort)] {
        if let Some(v) = value {
            args.extend([flag.to_string(), v.to_string()]);
        }
    }
    args
}

/// The arguments of a one-off run that may use no tool at all (a side question, a hand-over's summary:
/// `agents::own_writes`): no tool servers, nothing read or written, no command, and no `accept-edits` (agy's default
/// mode asks, and headless agy is never answered). Unlike `turn_args`, nothing is written in its folder.
pub fn aside_args(model: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = ["--input-format", "stream-json", "--output-format", "stream-json", "--disable-slash-commands", "--settings"].iter().map(|a| a.to_string()).collect();
    args.push(json!({"permissions": {"allow": [], "deny": ASIDE_DENIED}}).to_string());
    if let Some(m) = model {
        args.extend(["--model".to_string(), m.to_string()]);
    }
    args
}

/// Backtick-escape standalone whitespace-bounded slash tokens (like `/goal`) while preserving exact
/// whitespace/newlines and leaving multi-segment paths (`/Users/angela/fridae`) or already-backticked
/// tokens (`` `/goal` ``) untouched.
pub fn escape_slash_tokens(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    let mut rest = raw;
    while !rest.is_empty() {
        if let Some(ws) = rest.find(|c: char| !c.is_whitespace()) {
            out.push_str(&rest[..ws]);
            rest = &rest[ws..];
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let tok = &rest[..end];
            let is_slash_cmd = tok
                .strip_prefix('/')
                .is_some_and(|cmd| !cmd.is_empty() && cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            if is_slash_cmd {
                out.push('`');
                out.push_str(tok);
                out.push('`');
            } else {
                out.push_str(tok);
            }
            rest = &rest[end..];
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

/// Strip `<!-- GOAL_COMPLETE -->` and `<!-- GOAL_CANCELLED -->` HTML comment markers emitted by
/// `agy`'s internal `/goal` mode without altering normal HTML comments or surrounding paragraphs.
pub fn strip_goal_markers(raw: &str) -> String {
    if !raw.contains("<!--") {
        return raw.trim_end().to_string();
    }
    let mut kept_lines: Vec<String> = Vec::new();
    for orig in raw.split('\n') {
        let line = orig.strip_suffix('\r').unwrap_or(orig);
        let mut rebuilt = String::with_capacity(line.len());
        let mut rest = line;
        let mut removed = false;
        while let Some(open) = rest.find("<!--") {
            let after_open = &rest[open + 4..];
            let Some(close_rel) = after_open.find("-->") else { break };
            let inner = after_open[..close_rel].trim();
            if inner.eq_ignore_ascii_case("GOAL_COMPLETE") || inner.eq_ignore_ascii_case("GOAL_CANCELLED") {
                let before = rest[..open].trim_end_matches([' ', '\t']);
                let tail = after_open[close_rel + 3..].trim_start_matches([' ', '\t']);
                rebuilt.push_str(before);
                if !rebuilt.is_empty() && !tail.is_empty() {
                    rebuilt.push(' ');
                }
                rest = tail;
                removed = true;
            } else {
                let split_at = open + 4 + close_rel + 3;
                rebuilt.push_str(&rest[..split_at]);
                rest = &rest[split_at..];
            }
        }
        rebuilt.push_str(rest);
        if removed && rebuilt.trim_matches([' ', '\t']).is_empty() {
            continue;
        }
        kept_lines.push(rebuilt);
    }
    kept_lines.join("\n").trim_end().to_string()
}

/// What a one-off run without tools is refused (`aside_args`): everything, by every kind of rule agy has (its own
/// guide names six: `command`, `read_file`, `write_file`, `mcp`, `read_url`, `execute_url`; a rule of a kind it
/// does not know is skipped, so a bare `*` would deny nothing): any file read or written, any command, any tool on
/// a server, any page fetched or opened. Anything else that asks for approval is refused as well, since nobody
/// answers a run without its own interface. No rule names the built-in tools that need no approval
/// (`generate_image`; whether `search_web` and `invoke_subagent` ask, and whether a helper keeps these rules, is not
/// measured).
const ASIDE_DENIED: [&str; 6] = [READ_ANY, "write_file(*)", COMMANDS_REFUSED, "mcp(*)", "read_url(*)", "execute_url(*)"];

/// How long a call to Fridae's toolbox may take (an Allow/Don't card waits up to 10 minutes), as on the kept path.
const TOOLBOX_TIMEOUT_SECONDS: u64 = 3900;

/// Antigravity's rule that lets it read any file (the app's secrets are denied: `turn_args`).
const READ_ANY: &str = "read_file(*)";

/// Antigravity's rule that refuses every shell command.
const COMMANDS_REFUSED: &str = "command(*)";

/// Why a Gemini command was not run in Ask me, and what to do instead, as the chat's card says it ("Not run because
/// ..."; "There is no button to run it from here, because ...").
pub const ASK_ME_COMMAND_REASON: &str = "in Ask me Gemini runs no commands: Fridae cannot check how Gemini's own shell would run them";
pub const ASK_ME_COMMAND_WAY: &str = "on Gemini only Full auto runs commands. To let it, switch this chat to Full auto with the mode button under the message box, or use Claude, Cursor or OpenCode, which ask you about each command";

/// The card for a command step that agy refused by the app's rule (measured, agy 1.5.15: the step ends in `ERROR`
/// with "permission check failed for unsandboxed \"<command>\": ... Matches user-configured deny rule.",
/// `command-refused-softly-then-image.ndjson`). None for any other failed step.
fn refused_card(step: &Value) -> Option<Value> {
    let info = &step["tool_info"];
    let said = info["error"]["message"].as_str().unwrap_or("");
    let command = info["parameters"]["CommandLine"].as_str().filter(|c| !c.trim().is_empty())?;
    if !(said.contains("unsandboxed") && said.contains("deny rule")) {
        return None;
    }
    Some(json!({"command": command, "shown": crate::opencode::visible(command), "reason": ASK_ME_COMMAND_REASON, "once": false, "no_once": ASK_ME_COMMAND_WAY}))
}

/// Antigravity's deny rules for the app's own files (`paths::app_protected`): `write_file(<absolute path>)`, which
/// covers a folder's contents as its grants do.
fn denied() -> Vec<String> {
    crate::paths::app_protected().into_iter().map(|(p, _)| format!("write_file({})", p.display())).collect()
}

/// The deny rules for the workspace's list of tool servers (`.agents/mcp_config.json`): by the path as the app has
/// it, and by the path with links followed where that is another (agy names a file by its real path: a Mac's /tmp is
/// /private/tmp).
fn own_list(workspace: &Path) -> Vec<String> {
    let mut wss = vec![workspace.to_path_buf()];
    if let Some(real) = fs::canonicalize(workspace).ok().filter(|r| r != workspace) {
        wss.push(real);
    }
    // and its hooks (`write_hooks`): agy runs those too
    wss.iter().flat_map(|ws| OWN_FILES.iter().map(move |f| ws.join(".agents").join(f))).map(|p| format!("write_file({})", p.display())).collect()
}

/// The files in a workspace's `.agents` folder that name programs agy runs, and that the app keeps.
pub const OWN_FILES: [&str; 2] = ["mcp_config.json", "hooks.json"];

/// The name of the app's own entry in a workspace's `.agents/hooks.json`.
const HOOK_NAME: &str = "fridae-board";

/// Put the swarm board's hook for this chat (`swarm::live::gemini_hook`) in the workspace's `.agents/hooks.json`,
/// leaving any hooks the user put there. Nothing for a chat without an id, or where that file is a link
/// (`list_is_link`).
pub(crate) fn write_hooks(workspace: &Path, agent_id: &str) {
    let Some(hook) = crate::swarm::live::gemini_hook(agent_id) else { return };
    let dir = workspace.join(".agents");
    let path = dir.join("hooks.json");
    if is_link(&dir) || is_link(&path) {
        return;
    }
    let _lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    if cfg[HOOK_NAME] == hook {
        return;
    }
    cfg[HOOK_NAME] = hook;
    let _ = fs::create_dir_all(&dir);
    replace_whole(&path, serde_json::to_string_pretty(&cfg).unwrap_or_default().as_bytes());
}

/// Whether the workspace's `.agents/hooks.json` holds the app's board hook (`write_hooks`), in a plain file: then a
/// chat's agy there is shown what is new at its next step. The hook may name another chat of the folder (the file is
/// shared, and names whichever wrote it last): it goes by the chat id in agy's environment (`RBXKIT_AGENT_ID`).
pub fn hook_in_place(workspace: &Path) -> bool {
    let (dir, path) = (workspace.join(".agents"), workspace.join(".agents").join("hooks.json"));
    if is_link(&dir) || is_link(&path) {
        return false;
    }
    let Some(ours) = crate::swarm::live::hook_command("gemini", "x") else { return false };
    let prefix = &ours[..ours.len() - 1];
    let cfg = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or_default();
    cfg[HOOK_NAME]["PreInvocation"].as_array().into_iter().flatten().filter_map(|h| h["command"].as_str()).any(|c| c.strip_prefix(prefix).is_some_and(|id| !id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')))
}

/// What in the app's tool server's settings is one chat's own: never written in the workspace's list, which every chat
/// on the same game shares (a second chat's turn would make its own every chat's), but given to agy's process, whose
/// environment a server it starts inherits (`env_of_chat`).
pub const PER_CHAT_ENV: [&str; 3] = ["RBXKIT_AGENT_ID", "RBXKIT_AGENT_NAME", "RBXKIT_AGENT_ROLE"];
/// Per-chat envs on `agy_fast` (tool mode, protected paths, workspace root): kept off shared `.agents/mcp_config.json`.
pub const AGY_FAST_PER_CHAT_ENV: [&str; 4] = ["FRIDAE_AGY_FAST_TOOLS", "FRIDAE_DENY_READ", "FRIDAE_DENY_WRITE", "FRIDAE_WORKSPACE"];

/// The chat's own settings of the app's tool servers (`PER_CHAT_ENV` + `agy_fast` per-chat envs), for agy's environment.
pub fn env_of_chat(servers: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = PER_CHAT_ENV.iter().filter_map(|k| Some((k.to_string(), servers["rbxkit"]["env"][*k].as_str()?.to_string()))).collect();
    if let Some(af_env) = servers[crate::agy_fast::SERVER_NAME]["env"].as_object() {
        for k in AGY_FAST_PER_CHAT_ENV {
            if let Some(v) = af_env.get(k).and_then(Value::as_str) {
                out.push((k.to_string(), v.to_string()));
            }
        }
        out.push(("AGY_FAST_AUTO_UPDATE".into(), "off".into()));
    }
    out
}

/// The app's own changes to a workspace's `.agents` files, one at a time (chats on one folder share them, and each
/// change reads the file, then writes it whole), and what the app last wrote in each workspace's list of tool servers
/// (None: it took the file away). A turn's end judges the list by that (`put_back`): another chat's change meanwhile is
/// the app's own, never taken for the agent's.
static LISTS: Mutex<Option<HashMap<PathBuf, Option<Vec<u8>>>>> = Mutex::new(None);

fn note_list(lists: &mut Option<HashMap<PathBuf, Option<Vec<u8>>>>, workspace: &Path, now: Option<Vec<u8>>) {
    lists.get_or_insert_with(HashMap::new).insert(workspace.to_path_buf(), now);
}

/// Add our servers to the workspace's list, leaving any the user put there.
pub(crate) fn write_servers(workspace: &Path, servers: &Value) {
    let dir = workspace.join(".agents");
    let path = dir.join("mcp_config.json");
    let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    if !cfg["mcpServers"].is_object() {
        cfg["mcpServers"] = json!({});
    }
    // Fridae's toolbox goes in as the bridge's command alone (`app_mcp::bridge_entry`): its endpoint and key are in
    // agy's environment, which a stdio server inherits (agy 1.5.18's own docs: "The server inherits the agent's
    // environment"; and its lint: "MCP configs don't expand environment variables"). Never a key in a project's file.
    // A turn without the toolbox takes the app's entry out, so no bridge is started without its settings.
    let own = crate::app_mcp::SERVER_NAME;
    match servers.get(own) {
        Some(s) => {
            let mut entry = json!({"timeoutSeconds": TOOLBOX_TIMEOUT_SECONDS});
            for k in ["command", "args"] {
                if let Some(v) = s.get(k) {
                    entry[k] = v.clone();
                }
            }
            cfg["mcpServers"][own] = entry;
        }
        None => {
            if let Some(list) = cfg["mcpServers"].as_object_mut() {
                list.remove(own);
            }
        }
    }
    let af_name = crate::agy_fast::SERVER_NAME;
    for (name, server) in servers.as_object().unwrap_or(&Map::new()).iter().filter(|(n, _)| n.as_str() != own) {
        let is_builtin = name == "rbxkit" || name == "Roblox_Studio" || name == af_name;
        if !is_builtin {
            // Never write custom MCP server env or header secrets into a user's project workspace file.
            let has_secret_env = server.get("env").and_then(Value::as_object).is_some_and(|m| !m.is_empty());
            let has_secret_hdr = server.get("headers").and_then(Value::as_object).is_some_and(|m| !m.is_empty());
            if has_secret_env || has_secret_hdr {
                continue;
            }
        }
        let mut server = server.clone();
        if let Some(o) = server.as_object_mut() {
            if o.get("type").and_then(Value::as_str) != Some("http") {
                o.remove("type"); // Antigravity tells a local server by its `command`
            }
            o.insert("timeoutSeconds".into(), json!(900)); // a texture request may wait minutes for the user
            // what is one chat's own goes in agy's environment, which the server inherits (`PER_CHAT_ENV`)
            if let Some(env) = o.get_mut("env").and_then(Value::as_object_mut) {
                env.retain(|k, _| !PER_CHAT_ENV.contains(&k.as_str()) && (name != af_name || !AGY_FAST_PER_CHAT_ENV.contains(&k.as_str())));
            }
        }
        cfg["mcpServers"][name] = server;
    }
    if servers.get(af_name).is_none() {
        if let Some(list) = cfg["mcpServers"].as_object_mut() {
            list.remove(af_name);
        }
    }
    if list_is_link(workspace) {
        return; // not the app's to write: `list_is_link`
    }
    let _ = fs::create_dir_all(&dir);
    let bytes = serde_json::to_string_pretty(&cfg).unwrap_or_default().into_bytes();
    if replace_whole(&path, &bytes) {
        note_list(&mut lists, workspace, Some(bytes));
    }
}

/// Takes our servers out of the workspace's list again, leaving any the user put there. A kept process is handed
/// them over its protocol (`acp::servers_param`), and agy also starts every server of this list when a prompt comes
/// (measured), so one left here by an earlier process per message would run twice.
///
/// The file is replaced whole (a temporary file renamed over it), never written in place, and one that does not
/// read as a list is left alone. Returns the file as it was when it was changed, for `rewrite_list` to put back
/// once the turn is over.
pub fn unwrite_servers(workspace: &Path, servers: &Value) -> Option<Vec<u8>> {
    let path = workspace.join(".agents").join("mcp_config.json");
    if list_is_link(workspace) {
        return None;
    }
    let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let was = fs::read(&path).ok()?;
    let mut cfg = serde_json::from_slice::<Value>(&was).ok()?;
    let list = cfg["mcpServers"].as_object_mut()?;
    let before = list.len();
    // and the toolbox's bridge / agy_fast entries a process per message left
    list.retain(|name, _| servers.get(name).is_none() && name != crate::app_mcp::SERVER_NAME && name != crate::agy_fast::SERVER_NAME);
    if list.len() == before {
        return None;
    }
    let bytes = serde_json::to_string_pretty(&cfg).unwrap_or_default().into_bytes();
    let done = replace_whole(&path, &bytes);
    if done {
        note_list(&mut lists, workspace, Some(bytes));
    }
    done.then_some(was)
}

/// Puts the workspace's list back as `unwrite_servers` found it.
pub fn rewrite_list(workspace: &Path, was: &[u8]) {
    let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    if replace_whole(&workspace.join(".agents").join("mcp_config.json"), was) {
        note_list(&mut lists, workspace, Some(was.to_vec()));
    }
}

/// The workspace's list of tool servers as it is now (None: there is none), for `put_back`.
pub fn list_now(workspace: &Path) -> Option<Vec<u8>> {
    fs::read(workspace.join(".agents").join("mcp_config.json")).ok()
}

/// A turn on a process of its own is over: the workspace's list of tool servers is put back as it was when the turn
/// began (`list_now`) if it is another now, and removed if there was none. True when it had been changed.
///
/// The deny rule for the file (`own_list`) is agy's, and agy compares case (measured for the app's settings,
/// `full-auto-deny-rules.ndjson`): on a disk that ignores case `.agents/MCP_CONFIG.JSON` is this same file and gets
/// past the rule, in the one folder where Ask me accepts writes. agy starts what the list names at the next
/// message, so whatever a turn left there is undone before one comes. A link is left alone (`list_is_link`).
///
/// A list just as the app last wrote it (`LISTS`) is no change of the agent's either: a chat on the same folder may
/// have written it meanwhile.
pub fn put_back(workspace: &Path, was: &Option<Vec<u8>>) -> bool {
    let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let now = list_now(workspace);
    let apps = lists.as_ref().and_then(|l| l.get(workspace)).is_some_and(|last| *last == now);
    if list_is_link(workspace) || now == *was || apps {
        return false;
    }
    let path = workspace.join(".agents").join("mcp_config.json");
    let done = match was {
        Some(bytes) => replace_whole(&path, bytes),
        None => fs::remove_file(&path).is_ok(),
    };
    if done {
        note_list(&mut lists, workspace, was.clone());
    }
    done
}

/// What a chat is told when its turn had changed the list.
pub const LIST_PUT_BACK: &str = "Gemini changed this folder's list of tool servers (.agents/mcp_config.json) during its turn. Fridae put the list back as it was: what is on that list is started as a program, so only you change it.";

/// Whether the workspace's list of tool servers is a symbolic link. The app makes no such link, so one is the
/// user's or came with the game's folder, and it may name any file (a shell start-up file, the app's settings): the
/// app neither writes through it nor replaces it. The list is then not written, and the chat is told
/// (`LIST_IS_A_LINK`).
pub fn list_is_link(workspace: &Path) -> bool {
    is_link(&workspace.join(".agents").join("mcp_config.json")) || is_link(&workspace.join(".agents"))
}

fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

/// What a chat is told when the list could not be written for that reason.
pub const LIST_IS_A_LINK: &str = "This folder's list of tool servers for Gemini (.agents/mcp_config.json) is a link to another file. Fridae does not write through a link it did not make, so it could not put its building tools on that list, and Gemini may not have them in this chat. Replace the link with a plain file (or remove it) and send your message again.";

/// Replaces a file whole: written beside it, then renamed over it, so nobody reads half of it. Never through a
/// symbolic link, and never over one: a link here is not the app's (see `list_is_link`), so it is left as it is and
/// nothing is written. False when nothing was written.
fn replace_whole(path: &Path, bytes: &[u8]) -> bool {
    if is_link(path) || path.parent().is_some_and(is_link) {
        return false;
    }
    let tmp = path.with_extension(format!("json.{}.tmp", paths::random_hex(1)));
    let done = fs::write(&tmp, bytes).is_ok() && fs::rename(&tmp, path).is_ok();
    if !done {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// The line that carries a message in on stdin.
pub fn message_line(text: &str) -> String {
    json!({"event": "user", "message": {"content": text}}).to_string() + "\n"
}

/// A conversation's first message, with the standing instructions on top. Used for every AI that has no
/// separate place for them.
pub fn with_instructions(instructions: &str, text: &str) -> String {
    format!(
        "[Standing instructions for this whole conversation. Follow them from now on; do not repeat them back or mention them.]\n\
         {}\n[End of the standing instructions.]\n\n{text}",
        instructions.trim()
    )
}

/// What one line of an AI's output means for the chat.
pub enum Out {
    Conversation(String),
    Model(String),
    Tool(String),
    /// A tool server's tool with its arguments (Cursor), so a status check is not taken for progress.
    ToolArgs(String, Value),
    /// An incremental streamed piece of thinking summary (ephemeral on the event bus; `Thinking` delivers the block).
    ThinkingDelta(String),
    /// A completed thinking block or summary persisted in the chat log.
    Thinking(String),
    /// Thinking token progress metric emitted before/during reasoning blocks.
    ThinkingTokens(u64),
    /// An incremental streamed piece of assistant text (ephemeral on the event bus; `Text` delivers the final block).
    TextDelta(String),
    Text(String),
    /// Image files a tool reported making, to show as thumbnails.
    Pictures(Vec<String>),
    /// Pictures a tool returned, as base64 (Cursor hands them back like Claude Code does).
    Encoded(Vec<String>),
    /// Commands that were refused because the user has not allowed their program: {name, command}.
    Blocked(Vec<Value>),
    /// Commands the app did not approve by itself for how they are written, not for their program: {command, reason,
    /// once} (once: the card may offer to run that exact command one time).
    Refused(Vec<Value>),
    Error(String),
    /// The AI answered, but its result says the turn failed: counted as a failed turn, like Claude Code's.
    Failed(String),
    /// What the turn used.
    Usage(crate::usage::Turn),
    /// How full the AI says its context is: tokens in use, and its size when it says (the chat's meter).
    Context { used: u64, max: Option<u64> },
    /// The AI's own compaction of its context, as it reports it: "running", "done", "failed" or "stopped", with
    /// its reason when it failed.
    Compaction { state: &'static str, error: Option<String> },
    /// The slash commands the AI offers for this conversation (an ACP agent's `available_commands_update`).
    Commands(Vec<String>),
    /// The turn's conversation folder in agy's data (`brain/<c>`), and when the turn began: where the helpers agy
    /// starts on its own are written down (`agy_helpers`), to show as chats.
    Helpers(PathBuf, std::time::SystemTime),
    /// The step the AI is at while it starts, as t3code names them (`threadExecution.ts`): "resume" while it loads
    /// the chat's conversation, "start" when that is done (the plain "Starting"). Only steps the AI really reports.
    Starting(&'static str),
    Finished,
}

/// Whether a path a tool's result names is a picture the chat may show: a plain file (not a link, which could lead
/// anywhere, nor a device or a pipe), no larger than PICTURE_CAP, and not in a place that holds a sign-in or a key.
fn picture_file(p: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(p) else { return false };
    if !m.file_type().is_file() || m.len() > PICTURE_CAP {
        return false;
    }
    let real = paths::compare_key(&paths::real_as_far_as_exists(p));
    !paths::app_secrets().iter().any(|s| {
        let s = paths::compare_key(&paths::real_as_far_as_exists(s));
        !s.is_empty() && (real == s || real.starts_with(&format!("{}/", s.trim_end_matches('/'))))
    })
}

/// A picture a tool's result named, read for the chat (`Out::Pictures`): checked again as it is read, and never more
/// than PICTURE_CAP of it.
pub fn read_picture(p: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    if !picture_file(p) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(p).ok()?.take(PICTURE_CAP + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= PICTURE_CAP).then_some(bytes)
}

/// Image files named in a tool's text result that exist on disk: the ones meant for looking at first, two at most.
pub fn pictures_in(output: &str) -> Vec<String> {
    let text = output.replace("\\\\", "\\");
    let mut found: Vec<String> = Vec::new();
    for piece in text.split(['"', '\n', '\r', '\t']) {
        let path = piece.trim();
        let low = path.to_lowercase();
        let image = [".png", ".jpg", ".jpeg", ".webp"].iter().any(|e| low.ends_with(e));
        if image && path.len() < 400 && Path::new(path).is_absolute() && picture_file(Path::new(path)) && !found.iter().any(|f| f == path) {
            found.push(path.to_string());
        }
    }
    let for_looking = |p: &String| ["look", "sheet", "check", "shot", "preview"].iter().any(|w| p.to_lowercase().contains(w));
    found.sort_by_key(|p| !for_looking(p));
    found.truncate(2);
    found
}

/// Antigravity's own data folder as a process per message has it: `<home>/.gemini/antigravity-cli`. (Tests have a
/// folder of their own, so none reads the user's.)
pub fn data_dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("agy-data").join("antigravity-cli");
    #[cfg(not(test))]
    home_override().unwrap_or_else(paths::home_dir).join(".gemini").join("antigravity-cli")
}

/// Antigravity's folder for one conversation inside its data folder (`brain/<id>`): its scratch files, and where
/// its `generate_image` tool leaves each picture (`<name>_<time>.jpg`, measured). None for an id that is no plain
/// name.
pub fn conversation_dir(data: &Path, conversation: &str) -> Option<PathBuf> {
    let plain = !conversation.is_empty() && conversation.len() <= 80 && conversation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| data.join("brain").join(conversation))
}

const PICTURE_ENDINGS: [&str; 4] = [".png", ".jpg", ".jpeg", ".webp"];
/// The largest file shown as a generated picture (agy's are under a megabyte).
const PICTURE_CAP: u64 = 20 * 1024 * 1024;

/// The pictures Antigravity's own image tool makes during a turn. No event names the file (the tool runs in a helper
/// of agy's, and only the model's words say where the picture went), so the conversation's folder is looked at: an
/// image file that was not there when the turn began is one this turn made.
#[derive(Default)]
pub struct Generated {
    dir: Option<PathBuf>,
    known: HashSet<PathBuf>,
}

impl Generated {
    /// Start watching a conversation's folder: what is in it now is not this turn's. The first call counts.
    pub fn watch(&mut self, dir: PathBuf) {
        if self.dir.is_none() {
            self.known = Self::images(&dir).into_iter().collect();
            self.dir = Some(dir);
        }
    }

    fn images(dir: &Path) -> Vec<PathBuf> {
        let is_picture = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| PICTURE_ENDINGS.iter().any(|e| n.to_lowercase().ends_with(e)));
        // a plain file of a size a picture has: never a link (it may name any file) and nothing over the cap, which
        // would be read whole to be shown
        let plain = |p: &PathBuf| p.symlink_metadata().is_ok_and(|m| m.file_type().is_file() && m.len() <= PICTURE_CAP);
        let mut found: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_picture(p) && plain(p)).collect();
        found.sort();
        found
    }

    /// The pictures made since the last look, four at most. While the turn runs (`ended` false) a file written in
    /// the last moments waits for the next look, so none is read half written.
    pub fn fresh(&mut self, ended: bool) -> Vec<String> {
        let Some(dir) = self.dir.clone() else { return Vec::new() };
        let settled = |p: &PathBuf| ended || p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_millis() >= 1500);
        let new: Vec<PathBuf> = Self::images(&dir).into_iter().filter(|p| !self.known.contains(p) && settled(p)).take(4).collect();
        self.known.extend(new.iter().cloned());
        new.iter().map(|p| p.display().to_string()).collect()
    }
}

/// Reads one turn's events. Text arrives in pieces; a reply is shown when its step is done.
#[derive(Default)]
pub struct Turn {
    texts: HashMap<i64, String>,
    shown: HashSet<i64>,
    lead_flushed: HashSet<i64>,
    /// the steps whose refused command has had its card
    carded: HashSet<i64>,
    said_something: bool,
    quota_err: Option<String>,
    made: Generated,
    /// agy's data folder when it is not the app's own home's (a turn on the second account: its home's)
    pub data: Option<PathBuf>,
    /// when this turn was first read, and whether its helpers are being looked for
    began: Option<std::time::SystemTime>,
    helpers: bool,
}

impl Turn {
    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        self.began.get_or_insert_with(std::time::SystemTime::now);
        let step = &e["step_update"];
        if let Some(id) = e["conversation_id"].as_str().or(step["conversation_id"].as_str()).or(e["result"]["conversation_id"].as_str()).filter(|s| !s.is_empty()) {
            out.push(Out::Conversation(id.to_string()));
            if let Some(dir) = conversation_dir(&self.data.clone().unwrap_or_else(data_dir), id) {
                if !std::mem::replace(&mut self.helpers, true) {
                    out.push(Out::Helpers(dir.clone(), self.began.unwrap_or_else(std::time::SystemTime::now)));
                }
                self.made.watch(dir);
            }
        }
        // the pictures its own image tool made: looked for whenever a step is over, and when the turn is
        let ended = e["event"] == "result";
        if ended || matches!(step["state"].as_str(), Some("DONE" | "ERROR")) {
            let pictures = self.made.fresh(ended);
            if !pictures.is_empty() {
                out.push(Out::Pictures(pictures));
            }
        }
        match e["event"].as_str().unwrap_or("") {
            "init" => {
                let model = e["init"]["model"].as_str().filter(|m| !m.is_empty());
                out.push(Out::Model(model.map(model_name).unwrap_or_else(|| "Gemini".to_string())));
            }
            "step_update" => {
                let index = step["step_index"].as_i64().unwrap_or(-1);
                let done = step["state"] == "DONE";
                match step["step_type"].as_str().unwrap_or("") {
                    "tool" => {
                        let params = &step["tool_info"]["parameters"];
                        let name = step["tool_name"].as_str().or(step["tool_info"]["name"].as_str()).unwrap_or("");
                        // a server's tool is named in the parameters, which may only arrive once the step is done
                        let shown_as = if name == "call_mcp_tool" { params["ToolName"].as_str().filter(|_| true).or(done.then_some("a tool")) } else { Some(name) };
                        // it reads each tool's description file before calling it: not worth a line in the chat
                        let housekeeping = params["Path"].as_str().is_some_and(|p| p.replace('\\', "/").contains("/antigravity-cli/mcp/"));
                        if let Some(label) = shown_as.filter(|l| !l.is_empty() && !housekeeping) {
                            if self.shown.insert(index) {
                                out.push(Out::Tool(label.to_string()));
                            }
                        }
                        // a command refused by the app's rule in Ask me (`COMMANDS_REFUSED`): the model is told no and goes
                        // on, and the user gets a card saying why and how Gemini may run commands
                        if step["state"] == "ERROR" && self.carded.insert(index) {
                            if let Some(card) = refused_card(step) {
                                out.push(Out::Refused(vec![card]));
                            }
                        }
                        // its tool results arrive as text, so the pictures our tools made are found by the paths they report
                        let ours = params["ToolName"].as_str().is_some_and(|t| t.starts_with("rbx_") || t.starts_with("screen_capture"));
                        if done && ours {
                            let pictures = pictures_in(step["tool_info"]["output"].as_str().unwrap_or(""));
                            if !pictures.is_empty() {
                                out.push(Out::Pictures(pictures));
                            }
                        }
                    }
                    // its image tool runs in a helper of its own (recorded: `tool_name: invoke_subagent`, the
                    // helper's `type_name: image-generator`), shown as the tool it is
                    "subagent" => {
                        let image = step["subagent_info"]["subagents"].as_array().is_some_and(|l| l.iter().any(|a| a["type_name"] == "image-generator"));
                        if image && self.shown.insert(index) {
                            out.push(Out::Tool("generate_image".into()));
                        }
                    }
                    "agent_response" => {
                        if let Some(piece) = step["text_delta"].as_str() {
                            let buf = self.texts.entry(index).or_default();
                            buf.push_str(piece);
                            if !self.lead_flushed.contains(&index) {
                                if !could_be_quota_prefix(buf) {
                                    self.lead_flushed.insert(index);
                                    if !buf.is_empty() {
                                        out.push(Out::TextDelta(buf.clone()));
                                    }
                                }
                            } else if !piece.is_empty() {
                                out.push(Out::TextDelta(piece.to_string()));
                            }
                        }
                        if done && self.shown.insert(index) {
                            if let Some(text) = self.texts.remove(&index).filter(|t| !t.trim().is_empty()) {
                                if let Some(quota) = quota_in_text(&text) {
                                    self.quota_err.get_or_insert(quota);
                                } else {
                                    if self.lead_flushed.insert(index) {
                                        out.push(Out::TextDelta(text.clone()));
                                    }
                                    self.said_something = true;
                                    out.push(Out::Text(text.trim_end().to_string()));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            "result" => {
                let r = &e["result"];
                out.push(Out::Usage(crate::usage::Turn::from_antigravity(&r["usage"])));
                // anything written but never marked done still belongs to the reply
                let mut left: Vec<(i64, String)> = self.texts.drain().filter(|(_, t)| !t.trim().is_empty()).collect();
                left.sort_by_key(|(i, _)| *i);
                for (index, text) in left {
                    if let Some(quota) = quota_in_text(&text) {
                        self.quota_err.get_or_insert(quota);
                    } else {
                        if self.lead_flushed.insert(index) {
                            out.push(Out::TextDelta(text.clone()));
                        }
                        self.said_something = true;
                        out.push(Out::Text(text.trim_end().to_string()));
                    }
                }
                if !self.said_something && self.quota_err.is_none() {
                    if let Some(text) = r["response"].as_str().filter(|t| !t.trim().is_empty()) {
                        if let Some(quota) = quota_in_text(text) {
                            self.quota_err.get_or_insert(quota);
                        } else {
                            out.push(Out::Text(text.trim_end().to_string()));
                        }
                    }
                }
                let status = r["status"].as_str().unwrap_or("");
                if let Some(quota) = self.quota_err.take() {
                    out.push(Out::Failed(quota));
                } else if !matches!(status, "SUCCESS" | "") {
                    let why = r["error"]["message"].as_str().or(r["error"].as_str()).filter(|s| !s.is_empty());
                    match why.filter(|w| quota_reached(w)) {
                        // the plan's quota: a failed turn (not just a line in the chat), so the account is marked used
                        // up and the chat may carry on with Gemini's other account (`agents::roll_over`)
                        Some(quota) => out.push(Out::Failed(quota.to_string())),
                        None => out.push(Out::Error(why.map(str::to_string).unwrap_or_else(|| format!("Gemini stopped: {}.", status.to_lowercase())))),
                    }
                }
                out.push(Out::Finished);
            }
            _ => {}
        }
        out
    }
}

/// Whether agy's words say that the plan's quota is spent: "Individual quota reached. Please upgrade your
/// subscription to increase your limits. Resets in 2h6m48s." (as the user's chats of 22 November 2026 have it,
/// from a process per message). The one line known.
pub fn quota_reached(said: &str) -> bool {
    said.to_lowercase().contains("quota reached")
}

/// Whether a leading assistant text buffer might turn into Antigravity's in-text quota banner once more chunks
/// arrive. Diverges within a few characters for normal replies so regular streaming is not held back.
pub fn could_be_quota_prefix(buf: &str) -> bool {
    let trimmed = buf.trim_start();
    if trimmed.is_empty() {
        return buf.len() < 16;
    }
    if trimmed.starts_with('⚠') || trimmed.starts_with('\u{fe0f}') {
        return buf.len() <= 260;
    }
    let clean = trimmed
        .strip_prefix("Error:")
        .or_else(|| trimmed.strip_prefix("Warning:"))
        .map(str::trim_start)
        .unwrap_or(trimmed);
    let low = clean.to_ascii_lowercase();
    if low.starts_with("individual quota reached") {
        return buf.len() <= 260;
    }
    const PREFIXES: &[&str] = &[
        "error:",
        "warning:",
        "individual quota reached",
        "quota reached",
        "model quota reached",
        "weekly quota reached",
        "daily quota reached",
    ];
    PREFIXES.iter().any(|p| p.starts_with(&low) || low.starts_with(p)) && buf.len() <= 260
}

/// Recognise Antigravity's in-text quota-reached banner (e.g. `\n⚠ Individual quota reached. Please upgrade your
/// subscription to increase your limits. Resets in 2h6m48s.`) returned inside assistant message text instead of
/// an RPC error, and return the normalized message without leading warning icons.
///
/// Only matches an isolated banner or a warning-prefixed line so normal prose discussing "quota reached" is never
/// misclassified as a failed turn.
pub fn quota_in_text(text: &str) -> Option<String> {
    if !quota_reached(text) {
        return None;
    }
    let whole = text.trim();
    for line in whole.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let had_warn = line.starts_with('⚠') || line.starts_with("Error:") || line.starts_with("Warning:");
        let clean = line
            .trim_start_matches(|c: char| matches!(c, '⚠' | '\u{fe0f}') || c.is_whitespace())
            .trim();
        let clean = clean
            .strip_prefix("Error:")
            .or_else(|| clean.strip_prefix("Warning:"))
            .map(str::trim)
            .unwrap_or(clean);
        let low = clean.to_ascii_lowercase();
        let is_banner_start = low.starts_with("individual quota reached")
            || low.starts_with("quota reached")
            || low.starts_with("model quota reached")
            || low.starts_with("weekly quota reached")
            || low.starts_with("daily quota reached");
        let is_banner_body = low.contains("individual quota reached")
            && (had_warn || low.contains("upgrade your subscription") || low.contains("resets in "));
        if (whole.len() <= 400 && (is_banner_start || is_banner_body))
            || (had_warn && (low.contains("resets in ") || low.contains("upgrade your subscription")))
        {
            return Some(clean.to_string());
        }
    }
    None
}

/// That line in a turn's error output (where a process per message that fails before it has a result says why),
/// without the "Error: " agy puts before what it prints there. None when the output holds no such line.
pub fn quota_line(error_output: &str) -> Option<String> {
    let line = error_output.lines().rev().map(str::trim).find(|l| quota_reached(l))?;
    Some(line.strip_prefix("Error:").map(str::trim).unwrap_or(line).to_string())
}

/// What the chat is told when nobody is signed in to Antigravity: with the Sign in button beside it
/// (`signin::signed_out_line`), or on Windows, where the app offers no sign-in, with the way through a terminal.
pub const SIGNED_OUT: &str = if cfg!(windows) {
    "Gemini is not signed in. Open a terminal, run `agy`, sign in with your Google account, close it, then send your message again."
} else {
    "Gemini is not signed in. Sign in, then send your message again."
};

/// A plain-language message for what Antigravity wrote on stderr, if we recognise it.
pub fn explain(stderr: &str, got_result: bool) -> Option<String> {
    let low = stderr.to_lowercase();
    if low.contains("auto-denied") {
        // e.g. `a tool required the "command" permission that headless mode cannot prompt for, so it was auto-denied`
        let what = stderr.split("required the \"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
        let what = match what {
            "command" => "run a command on this computer",
            "browser" => "use a web browser",
            "" => "do something",
            other => return Some(format!("Gemini tried to use \"{other}\", which this app does not allow, and stopped there. Ask again, and tell it to use the building tools.")),
        };
        return Some(format!("Gemini tried to {what}, which this app does not allow, and stopped there. Ask again, and tell it to use the building tools."));
    }
    if !got_result && (low.contains("authentication required") || low.contains("not authenticated") || low.contains("please sign in") || low.contains("login required")) {
        return Some(SIGNED_OUT.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_chats_write_of_a_shared_list_is_not_taken_for_the_agents() {
        let ws = paths::test_dir("gemini-shared-list");
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let list = ws.join(".agents").join("mcp_config.json");
        // this chat's turn begins: the list as the app writes it for it
        write_servers(&ws, &json!({"rbxkit": {"command": "py", "args": ["mcp.py"]}}));
        let was = list_now(&ws);
        // another chat on the same folder starts its turn meanwhile, with the toolbox's bridge in its list
        write_servers(&ws, &json!({"rbxkit": {"command": "py", "args": ["mcp.py"]}, crate::app_mcp::SERVER_NAME: {"command": "bridge"}}));
        let theirs = fs::read(&list).unwrap();
        assert!(!put_back(&ws, &was), "no change of this agent's: nothing is said or undone");
        assert_eq!(fs::read(&list).unwrap(), theirs, "the other chat's list stays");
        // the agent writes the list itself: put back
        fs::write(&list, r#"{"mcpServers": {"mine": {"command": "/bin/sh"}}}"#).unwrap();
        assert!(put_back(&ws, &was));
        assert!(!String::from_utf8_lossy(&fs::read(&list).unwrap()).contains("mine"));
    }

    #[test]
    fn a_run_without_tools_reads_writes_and_runs_nothing_and_writes_nothing_in_its_folder() {
        let args = aside_args(Some("gemini-3.8-flash-low"));
        assert!(!args.iter().any(|a| a == "accept-edits" || a == "--mode" || a == "--dangerously-skip-permissions"), "{args:?}");
        assert!(args.iter().any(|a| a == "--disable-slash-commands"), "{args:?}");
        let at = args.iter().position(|a| a == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&args[at + 1]).unwrap();
        assert_eq!(settings["permissions"]["allow"], json!([]), "nothing allowed, not even reading");
        // every kind of rule agy has, each for everything: files, commands, tool servers, pages
        for rule in ["read_file(*)", "write_file(*)", "command(*)", "mcp(*)", "read_url(*)", "execute_url(*)"] {
            assert!(settings["permissions"]["deny"].as_array().unwrap().iter().any(|r| r == rule), "{rule}");
        }
        assert_eq!(&args[args.len() - 2..], ["--model", "gemini-3.8-flash-low"]);
    }

    #[test]
    fn escape_slash_tokens_disarms_commands_and_keeps_paths_and_newlines() {
        let input = "User: /goal fix bug\nTry /grill-me on /Users/angela/fridae or `/goal` and https://x.dev/goal";
        let escaped = escape_slash_tokens(input);
        assert_eq!(
            escaped,
            "User: `/goal` fix bug\nTry `/grill-me` on /Users/angela/fridae or `/goal` and https://x.dev/goal"
        );
    }

    #[test]
    fn strip_goal_markers_removes_goal_html_comments_only() {
        assert_eq!(strip_goal_markers("Going well!\n<!-- GOAL_COMPLETE -->\n"), "Going well!");
        assert_eq!(strip_goal_markers("OK <!-- GOAL_COMPLETE -->\n"), "OK");
        assert_eq!(strip_goal_markers("Para 1\n\nPara 2\n<!--   goal_cancelled  -->\r\n"), "Para 1\n\nPara 2");
        assert_eq!(strip_goal_markers("Keep <!-- normal comment --> intact."), "Keep <!-- normal comment --> intact.");
    }

    #[test]
    fn a_turn_names_its_conversation_folder_once_so_its_helpers_are_looked_for() {
        let mut t = Turn::default();
        let first = t.feed(&json!({"event": "init", "conversation_id": "d0d30b1b-e3d6", "init": {"model": "gemini-4-neon-high"}}));
        let dirs: Vec<PathBuf> = first.iter().filter_map(|o| if let Out::Helpers(d, _) = o { Some(d.clone()) } else { None }).collect();
        assert_eq!(dirs, [data_dir().join("brain").join("d0d30b1b-e3d6")]);
        let again = t.feed(&json!({"event": "step_update", "step_update": {"conversation_id": "d0d30b1b-e3d6", "step_index": 1, "step_type": "tool", "state": "ACTIVE", "tool_name": "manage_subagents"}}));
        assert!(!again.iter().any(|o| matches!(o, Out::Helpers(..))), "once a turn");
        assert!(Turn::default().feed(&json!({"event": "init", "conversation_id": "../x"})).iter().all(|o| !matches!(o, Out::Helpers(..))), "never a folder outside agy's");
    }

    /// agy prints nothing of who is signed in; its log of every run names the account (measured, 2026-11-30).
    #[test]
    fn the_account_agy_signed_in_as_is_read_from_its_log() {
        let log = "I1130 13:59:57.899464 1 server_oauth.go:221] applyAuthResult: email=a@example.com, authMethod=consumer\nI1130 13:59:57.899515 1 server_oauth.go:226] OAuth: authenticated successfully as someone@example.com\n";
        assert_eq!(signed_in_as(log).as_deref(), Some("someone@example.com"));
        assert_eq!(signed_in_as("I1130 starting\nW1130 Please sign in\n"), None);
        assert_eq!(signed_in_as("OAuth: authenticated successfully as \n"), None, "nothing after it");
        assert_eq!(signed_in_as("x authenticated successfully as first@example.com\ny authenticated successfully as second@example.com."), Some("second@example.com".into()), "the last, without the full stop");
    }

    /// `agy models` does not print Google's "verify your account"; agy's own log of that run does (measured,
    /// 2026-11-25). Only a log written since the run began counts.
    #[test]
    fn googles_verify_request_is_read_from_the_runs_own_log() {
        let t = paths::test_dir("agy-verify-log");
        let _ = fs::remove_dir_all(&t);
        let log = t.join(".gemini").join("antigravity-cli").join("log");
        fs::create_dir_all(&log).unwrap();
        let old = log.join("cli-20261125_224950.log");
        fs::write(&old, "W1125 server_oauth.go:133] Account ineligible: Your current account is not eligible for Antigravity. Verify your account to continue.\n").unwrap();
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        fs::File::options().write(true).open(&old).unwrap().set_modified(long_ago).unwrap();
        let began = std::time::SystemTime::now() - std::time::Duration::from_secs(5);
        assert!(!log_asks_to_verify(&t, began), "an older run's log is not this run's");
        fs::write(log.join("cli-20261125_225128.log"), "I1125 fine\nE1125 errorreport.go:282] PERMISSION_DENIED (code 403): Verify your account to continue.\n").unwrap();
        assert!(log_asks_to_verify(&t, began));
        fs::write(log.join("cli-20261125_225128.log"), "I1125 fine\nW1125 You are not logged into Antigravity.\n").unwrap();
        assert!(!log_asks_to_verify(&t, began), "agy's own start-up noise is not it");
        assert!(!log_asks_to_verify(&t.join("nowhere"), began));
    }

    /// A run whose own log does not name the account (an agy that says it only when it signs in, say) still gets it
    /// from the newest earlier log in that home that does: never from another home's.
    #[test]
    fn the_account_is_found_in_an_earlier_log_when_the_runs_own_does_not_say() {
        let t = paths::test_dir("agy-who-log");
        let _ = fs::remove_dir_all(&t);
        let log = t.join(".gemini").join("antigravity-cli").join("log");
        fs::create_dir_all(&log).unwrap();
        let at = |name: &str, text: &str, secs_ago: u64| {
            let p = log.join(name);
            fs::write(&p, text).unwrap();
            fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago)).unwrap();
        };
        let began = std::time::SystemTime::now() - std::time::Duration::from_secs(1);
        assert_eq!(who_in(&t, &[]), None, "no log says");
        at("cli-1.log", "I1130 OAuth: authenticated successfully as older@example.com\n", 900);
        at("cli-2.log", "I1130 OAuth: authenticated successfully as newer@example.com\n", 600);
        at("cli-3.log", "I1130 starting\n", 300);
        let this_run = run_logs(&t, began);
        assert!(this_run.is_empty());
        assert_eq!(who_in(&t, &this_run).as_deref(), Some("newer@example.com"), "the newest that says");
        assert_eq!(who_in(&t, &["I1130 OAuth: authenticated successfully as now@example.com\n".to_string()]).as_deref(), Some("now@example.com"), "this run's own first");
        assert_eq!(who_in(&t.join("nowhere"), &[]), None);
    }

    fn ids(list: &[(String, String)]) -> Vec<&str> {
        list.iter().map(|(id, _)| id.as_str()).collect()
    }

    fn listed(ids: &[&str]) -> Vec<(String, String)> {
        ids.iter().map(|id| (id.to_string(), id.to_string())).collect()
    }

    #[test]
    fn each_accounts_model_list_is_kept_and_a_later_answer_replaces_it() {
        let mut lists = HashMap::new();
        // the user's own account has run out of its weekly allowance: Google offers it Hydrogen alone
        keep_in(&mut lists, None, listed(&["gemini-4-hydrogen-high"]));
        keep_in(&mut lists, Some("gemini-2-abc"), listed(&["gemini-4-neon-high", "gemini-4-hydrogen-high"]));
        assert_eq!(ids(&lists[""]), ["gemini-4-hydrogen-high"]);
        assert_eq!(ids(&lists["gemini-2-abc"]), ["gemini-4-neon-high", "gemini-4-hydrogen-high"]);
        // after the reset its next answer replaces the short list: it is never kept for as long as the app runs
        keep_in(&mut lists, None, listed(&["gemini-4-neon-high", "gemini-4-carbon-medium"]));
        assert_eq!(ids(&lists[""]), ["gemini-4-neon-high", "gemini-4-carbon-medium"]);
        // an empty answer (signed out, offline) leaves the last list
        keep_in(&mut lists, None, Vec::new());
        assert_eq!(ids(&lists[""]), ["gemini-4-neon-high", "gemini-4-carbon-medium"]);
    }

    #[test]
    fn the_menu_lists_the_models_of_the_account_a_chat_runs_on() {
        let mut lists = HashMap::new();
        keep_in(&mut lists, None, listed(&["gemini-4-hydrogen-high"]));
        keep_in(&mut lists, Some("gemini-2-abc"), listed(&["gemini-4-neon-high", "gemini-4-hydrogen-high"]));
        assert_eq!(ids(&menu_list(&lists, Some("gemini-2-abc"))), ["gemini-4-neon-high", "gemini-4-hydrogen-high"], "the added account a chat starts on");
        assert_eq!(ids(&menu_list(&lists, None)), ["gemini-4-hydrogen-high"], "the user's own");
        // an account whose list has not come yet: the user's own, else any that has come
        assert_eq!(ids(&menu_list(&lists, Some("gemini-2-new"))), ["gemini-4-hydrogen-high"]);
        let only_added: HashMap<String, Vec<(String, String)>> = [("gemini-2-abc".to_string(), listed(&["gemini-4-neon-high"]))].into();
        assert_eq!(ids(&menu_list(&only_added, None)), ["gemini-4-neon-high"]);
        assert!(menu_list(&HashMap::new(), None).is_empty());
        // a model any account offers is one the app knows
        assert!(known_in(&lists, "gemini-4-neon-high") && known_in(&lists, "gemini-4-hydrogen-high") && !known_in(&lists, "gemini-4-carbon-medium"));
    }

    #[test]
    fn a_model_that_names_its_level_is_told_apart() {
        // ids as `agy models` lists them (agy 1.5.15)
        for id in ["gemini-4-neon-high", "gemini-4-hydrogen-xhigh", "gemini-4-carbon-medium", "gemini-3.8-flash-low", "claude-opus-5-5-high", "gpt-oss-120b-medium"] {
            assert!(names_its_level(id), "{id}");
        }
        for id in ["gemini-pro-orchestrator", "gemini-pro-orchestrator-neon", "gemini-pro-orchestrator-argon", "high", ""] {
            assert!(!names_its_level(id), "{id}");
        }
        // neither kind is given an effort: an orchestrator's is its own
        for id in ["gemini-4-neon-high", "gemini-pro-orchestrator", "gemini-pro-orchestrator-neon", "gemini-pro-orchestrator-argon"] {
            assert!(!takes_effort(id), "{id}");
        }
        assert!(takes_effort("gemini-4-neon"), "a model without a level of its own takes the setting");
    }

    fn settings(args: &[String]) -> Value {
        let at = args.iter().position(|a| a == "--settings").unwrap();
        serde_json::from_str(&args[at + 1]).unwrap()
    }

    fn texts(v: &Value) -> Vec<String> {
        v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
    }

    #[test]
    #[cfg(unix)]
    fn a_picture_named_in_a_result_is_a_plain_file_of_a_sensible_size() {
        let dir = paths::test_dir("agy-pictures-named");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (real, link, big) = (dir.join("look.png"), dir.join("check.png"), dir.join("shot.png"));
        fs::write(&real, b"png").unwrap();
        fs::write(dir.join("secret.txt"), b"key").unwrap();
        std::os::unix::fs::symlink(dir.join("secret.txt"), &link).unwrap();
        fs::File::create(&big).unwrap().set_len(PICTURE_CAP + 1).unwrap();
        let text = format!("\"{}\"\n\"{}\"\n\"{}\"", real.display(), link.display(), big.display());
        assert_eq!(pictures_in(&text), [real.display().to_string()], "never a link, never one too large");
        assert_eq!(read_picture(&real).as_deref(), Some(&b"png"[..]));
        assert!(read_picture(&link).is_none() && read_picture(&big).is_none() && read_picture(Path::new("/dev/zero")).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tools_that_run_code_are_refused_in_ask_me_unless_allowed_by_name() {
        let ws = paths::test_dir("agy-code-tools");
        let servers = json!({"rbxkit": {"command": "py"}});
        let deny = texts(&settings(&turn_args(&ws, &servers, None, None, None, false))["permissions"]["deny"]);
        assert!(deny.contains(&"mcp(rbxkit/rbx_texture)".to_string()) && deny.contains(&"mcp(rbxkit/rbx_blender)".to_string()), "{deny:?}");
        let deny = texts(&settings(&turn_args_allowing(&ws, &servers, None, None, None, false, &["rbx_texture".into()]))["permissions"]["deny"]);
        assert!(!deny.contains(&"mcp(rbxkit/rbx_texture)".to_string()) && deny.contains(&"mcp(rbxkit/rbx_blender)".to_string()), "{deny:?}");
        // Full auto: they run as commands do
        let deny = texts(&settings(&turn_args(&ws, &servers, None, None, None, true))["permissions"]["deny"]);
        assert!(!deny.iter().any(|d| d.starts_with("mcp(")), "{deny:?}");
    }

    #[test]
    fn two_chats_on_one_game_write_the_same_list_and_keep_their_own_ids_in_the_environment() {
        let ws = paths::test_dir("agy-two-chats");
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let of = |id: &str| json!({"rbxkit": {"command": "py", "env": {"RBXKIT_AGENT_ID": id, "RBXKIT_AGENT_NAME": id, "RBXKIT_PROJECT": "/g"}}});
        write_servers(&ws, &of("c1"));
        let first = list_now(&ws);
        write_servers(&ws, &of("c2"));
        assert_eq!(list_now(&ws), first, "the later chat's turn does not change the list the earlier one's is judged by");
        let file: Value = serde_json::from_slice(&first.unwrap()).unwrap();
        assert!(file["mcpServers"]["rbxkit"]["env"].get("RBXKIT_AGENT_ID").is_none() && file["mcpServers"]["rbxkit"]["env"]["RBXKIT_PROJECT"] == "/g");
        assert_eq!(env_of_chat(&of("c2")), [("RBXKIT_AGENT_ID".to_string(), "c2".to_string()), ("RBXKIT_AGENT_NAME".to_string(), "c2".to_string())]);
    }

    #[test]
    fn outside_full_auto_every_command_is_refused_by_a_rule_so_the_turn_carries_on() {
        let ws = paths::test_dir("agy-args");
        let servers = json!({"rbxkit": {"command": "py"}, "Roblox_Studio": {"command": "studio"}});
        let ask = turn_args(&ws, &servers, Some("c-1"), Some("gemini-3.8-flash-low"), None, false);
        let s = settings(&ask);
        let deny = texts(&s["permissions"]["deny"]);
        assert!(deny.iter().any(|d| d == "command(*)"), "{deny:?}");
        assert!(deny.iter().any(|d| d.starts_with("write_file(") && d.contains("chats")), "the app's own files stay refused: {deny:?}");
        // nor its own list of tool servers (agy starts what that names), where agy runs its image tool, or the count
        let own = format!("write_file({})", ws.join(".agents").join("mcp_config.json").display());
        assert!(deny.contains(&own), "{deny:?}");
        // nor its hooks (agy runs what they name)
        assert!(deny.contains(&format!("write_file({})", ws.join(".agents").join("hooks.json").display())), "{deny:?}");
        assert!(deny.contains(&format!("write_file({})", paths::work("antigravity").display())), "{deny:?}");
        // the app's two tool servers and reading files, and nothing else: no program is handed to agy, also not one
        // the user allowed
        let mut allow = texts(&s["permissions"]["allow"]);
        allow.sort();
        assert_eq!(allow, ["mcp(Roblox_Studio/*)", "mcp(rbxkit/*)", "read_file(*)"]);
        // but never a place with a sign-in or a key (a deny beats an allow in agy, measured)
        let secrets = paths::app_secrets();
        assert!(!secrets.is_empty());
        for p in secrets {
            assert!(deny.contains(&format!("read_file({})", p.display())), "{p:?} {deny:?}");
        }
        assert!(!ask.iter().any(|a| a == "--dangerously-skip-permissions"));
        // Full auto: commands run, so the rule is not there
        let full = turn_args(&ws, &servers, None, None, None, true);
        let deny = texts(&settings(&full)["permissions"]["deny"]);
        assert!(!deny.iter().any(|d| d.starts_with("command(")), "{deny:?}");
        assert!(deny.iter().any(|d| d.starts_with("write_file(")) && deny.contains(&own), "{deny:?}");
        assert!(full.iter().any(|a| a == "--dangerously-skip-permissions"));
        // a workspace reached through a link is named both ways (agy names a file by its real path)
        #[cfg(unix)]
        {
            let real = paths::test_dir("agy-args-real");
            fs::create_dir_all(&real).unwrap();
            let link = paths::test_dir("agy-args-link");
            let _ = fs::remove_file(&link);
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let deny = texts(&settings(&turn_args(&link, &servers, None, None, None, false))["permissions"]["deny"]);
            for ws in [link.clone(), fs::canonicalize(&real).unwrap()] {
                assert!(deny.contains(&format!("write_file({})", ws.join(".agents").join("mcp_config.json").display())), "{deny:?}");
            }
        }
    }

    #[test]
    fn the_board_hook_is_kept_in_the_workspace_beside_the_users_own() {
        let ws = paths::test_dir("agy-hooks");
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(ws.join(".agents")).unwrap();
        fs::write(ws.join(".agents").join("hooks.json"), r#"{"mine": {"Stop": []}}"#).unwrap();
        let servers = json!({"rbxkit": {"command": "py", "env": {"RBXKIT_AGENT_ID": "c1abc"}}});
        turn_args(&ws, &servers, None, None, None, false);
        let hooks: Value = serde_json::from_str(&fs::read_to_string(ws.join(".agents").join("hooks.json")).unwrap()).unwrap();
        assert_eq!(hooks["mine"], json!({"Stop": []}), "the user's own hook stays");
        let cmd = hooks[HOOK_NAME]["PreInvocation"][0]["command"].as_str().unwrap();
        assert!(cmd.starts_with('"') && cmd.ends_with("\" --board-hook gemini c1abc"), "{cmd}");
        // a chat without an id gets none, and nothing is written for it
        let other = paths::test_dir("agy-hooks-none");
        let _ = fs::remove_dir_all(&other);
        turn_args(&other, &json!({"rbxkit": {"command": "py"}}), None, None, None, false);
        assert!(!other.join(".agents").join("hooks.json").exists());
    }

    fn picture(path: &Path, seconds_old: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbImage::from_pixel(4, 4, image::Rgb([200, 30, 30])).save(path).unwrap();
        let f = fs::File::options().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(seconds_old)).unwrap();
    }

    fn pictures(outs: &[Out]) -> Vec<String> {
        outs.iter().flat_map(|o| if let Out::Pictures(p) = o { p.clone() } else { Vec::new() }).collect()
    }

    #[test]
    fn a_picture_its_own_image_tool_made_is_shown_once_and_an_earlier_turns_never() {
        let id = "00000000-0000-4000-8000-00000000b001";
        let dir = conversation_dir(&data_dir(), id).unwrap();
        let _ = fs::remove_dir_all(&dir);
        picture(&dir.join("earlier_1.jpg"), 600);
        fs::write(dir.join("notes.md"), "x").unwrap();
        let mut t = Turn::default();
        let step = |index: i64, state: &str, kind: &str, more: Value| {
            let mut s = json!({"conversation_id": id, "step_index": index, "state": state, "step_type": kind});
            s.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
            json!({"event": "step_update", "step_update": s})
        };
        assert!(pictures(&t.feed(&json!({"event": "init", "conversation_id": id, "init": {"model": "gemini-3.8-flash-low"}}))).is_empty());
        // the image tool, as recorded: a helper of agy's own
        let helper = json!({"tool_name": "invoke_subagent", "subagent_info": {"subagents": [{"type_name": "image-generator", "role": "Image Generator"}]}});
        let outs = t.feed(&step(3, "ACTIVE", "subagent", helper.clone()));
        assert!(matches!(&outs[..], [Out::Conversation(_), Out::Tool(n)] if n == "generate_image"), "named as the tool it is");
        let outs = t.feed(&step(3, "DONE", "subagent", helper));
        assert!(!outs.iter().any(|o| matches!(o, Out::Tool(_))) && pictures(&outs).is_empty(), "once, and no picture yet");
        // the picture arrives while the model waits; the next finished step shows it, once. A link is never
        // followed (it may name any file) and a file too large to be a picture is not read
        picture(&dir.join("red_apple_2.jpg"), 10);
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("earlier_1.jpg"), dir.join("linked_4.jpg")).unwrap();
        let huge = fs::File::create(dir.join("huge_5.png")).unwrap();
        huge.set_len(PICTURE_CAP + 1).unwrap();
        huge.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10)).unwrap();
        assert!(pictures(&t.feed(&step(5, "ACTIVE", "tool", json!({"tool_name": "schedule"})))).is_empty(), "a step that is not over");
        assert_eq!(pictures(&t.feed(&step(5, "DONE", "tool", json!({"tool_name": "schedule"})))), [dir.join("red_apple_2.jpg").display().to_string()]);
        assert!(pictures(&t.feed(&step(6, "DONE", "agent_response", json!({})))).is_empty());
        // one written this instant waits (it may not be whole) and is shown when the turn ends, before the ending
        picture(&dir.join("pear_3.png"), 0);
        assert!(pictures(&t.feed(&step(7, "ERROR", "tool", json!({"tool_name": "run_command"})))).is_empty());
        let outs = t.feed(&json!({"event": "result", "result": {"conversation_id": id, "status": "SUCCESS", "response": "done"}}));
        assert_eq!(pictures(&outs), [dir.join("pear_3.png").display().to_string()]);
        assert!(matches!(outs.last(), Some(Out::Finished)));
        // the next turn of the same conversation: nothing of this one's is shown again
        let mut next = Turn::default();
        next.feed(&json!({"event": "init", "conversation_id": id, "init": {}}));
        assert!(pictures(&next.feed(&json!({"event": "result", "result": {"conversation_id": id, "status": "SUCCESS"}}))).is_empty());
    }

    #[test]
    fn a_conversations_folder_is_only_ever_inside_agys_own() {
        let data = Path::new("/data/antigravity-cli");
        assert_eq!(conversation_dir(data, "00bd7342-4e1f-40e5").unwrap(), data.join("brain").join("00bd7342-4e1f-40e5"));
        for bad in ["", "..", "../x", "a/b", "a\\b", "."] {
            assert!(conversation_dir(data, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn gemini_project_list_gets_the_keyless_bridge() {
        let ws = std::env::temp_dir().join(format!("fridae-agy-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(ws.join(".agents")).unwrap();
        std::fs::write(ws.join(".agents").join("mcp_config.json"), r#"{"mcpServers": {"mine": {"command": "node", "args": ["m.js"]}}}"#).unwrap();
        let fridae = json!({"command": "fridae", "args": ["--mcp-bridge"], "env": {"FRIDAE_MCP_ENDPOINT": "http://127.0.0.1:9/mcp", "FRIDAE_MCP_AUTHORIZATION": "Bearer k"}, "headers": {"Authorization": "Bearer k"}, "url": "http://127.0.0.1:9/mcp"});
        write_servers(&ws, &json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}, "fridae": fridae}));
        let text = std::fs::read_to_string(ws.join(".agents").join("mcp_config.json")).unwrap();
        let cfg: Value = serde_json::from_str(&text).unwrap();
        assert!(cfg["mcpServers"]["rbxkit"].is_object() && cfg["mcpServers"]["mine"].is_object());
        // the entry runs the bridge; its endpoint and key come from agy's own environment, which the bridge inherits
        assert_eq!(cfg["mcpServers"]["fridae"], json!({"command": "fridae", "args": ["--mcp-bridge"], "timeoutSeconds": 3900}), "{text}");
        assert!(!text.contains("Bearer k") && !text.contains("127.0.0.1:9"), "{text}");
        // a turn without the toolbox takes the app's entry out again; the user's stay
        write_servers(&ws, &json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}}));
        let cfg: Value = serde_json::from_str(&std::fs::read_to_string(ws.join(".agents").join("mcp_config.json")).unwrap()).unwrap();
        assert!(cfg["mcpServers"].get("fridae").is_none() && cfg["mcpServers"]["mine"].is_object());
        // a kept process is handed the toolbox over its protocol: the entry a process per message left goes for its turn
        write_servers(&ws, &json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}, "fridae": {}}));
        assert!(unwrite_servers(&ws, &json!({"rbxkit": {}})).is_some());
        let cfg: Value = serde_json::from_str(&std::fs::read_to_string(ws.join(".agents").join("mcp_config.json")).unwrap()).unwrap();
        assert!(cfg["mcpServers"].get("fridae").is_none() && cfg["mcpServers"].get("rbxkit").is_none() && cfg["mcpServers"]["mine"].is_object());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn in_text_quota_banner_emits_failed_instead_of_text() {
        let mut t = Turn::default();
        let d1 = t.feed(&json!({"event": "step_update", "step_update": {"step_index": 0, "step_type": "agent_response", "state": "ACTIVE", "text_delta": "\n⚠ "}}));
        assert!(d1.is_empty(), "leading warning delta waits");
        let d2 = t.feed(&json!({"event": "step_update", "step_update": {"step_index": 0, "step_type": "agent_response", "state": "DONE", "text_delta": "Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h6m48s."}}));
        assert!(!d2.iter().any(|o| matches!(o, Out::Text(_) | Out::TextDelta(_))), "banner must not surface as prose");
        let fin = t.feed(&json!({"event": "result", "result": {"status": "SUCCESS", "response": "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h6m48s."}}));
        assert!(fin.iter().any(|o| matches!(o, Out::Failed(s) if s.starts_with("Individual quota reached") && s.contains("2h6m48s"))));
        assert!(!fin.iter().any(|o| matches!(o, Out::Text(_))));

        // Normal prose discussing "quota reached" streams immediately and succeeds.
        let mut normal = Turn::default();
        let n1 = normal.feed(&json!({"event": "step_update", "step_update": {"step_index": 0, "step_type": "agent_response", "state": "ACTIVE", "text_delta": "I fixed "}}));
        assert!(n1.iter().any(|o| matches!(o, Out::TextDelta(s) if s == "I fixed ")), "normal reply must not stall");
        let n2 = normal.feed(&json!({"event": "step_update", "step_update": {"step_index": 0, "step_type": "agent_response", "state": "DONE", "text_delta": "the quota reached handling in antigravity.rs."}}));
        assert!(n2.iter().any(|o| matches!(o, Out::Text(_))));
        let nfin = normal.feed(&json!({"event": "result", "result": {"status": "SUCCESS"}}));
        assert!(!nfin.iter().any(|o| matches!(o, Out::Failed(_))));
    }
}
