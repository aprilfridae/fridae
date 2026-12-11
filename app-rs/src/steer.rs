//! "Send now": what the user writes to a busy chat reaches it at its next step, mid-turn, not when its turn ends.
//!
//!   WORK/steer/<agent id>.jsonl  what the user wrote to a busy chat: {"t", "text"} per line, taken whole (renamed
//!                                away, then read) by the hook at the chat's next step, else by the app when the turn
//!                                ends (`steer_left`), which queues it first.
//!
//! How each AI is shown it:
//! - Claude Code: a `PostToolUse` hook in the session's `--settings` (`claude_settings`) prints
//!   `{"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": "..."}}`.
//! - Gemini (agy): `<workspace>/.agents/hooks.json` (`antigravity::write_hooks`) runs the same hook as `PreInvocation`,
//!   before each model call, which prints `{"injectSteps": [{"systemMessage": {"systemMessage": "..."}}]}`.
//! - Claude live and Codex live sessions are steered directly (`agents::try_steer_claude_live` / `try_steer_codex_live`).
//!
//! The hook is this program itself (`fridae --board-hook <ai> <agent id>`, `hook_main`; the flag keeps its old name so
//! hooks already written into workspaces keep working): it starts in milliseconds and opens no console window.

use crate::{
    agents::{Agent, Ask},
    paths,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

static STEERED: Mutex<Vec<(String, String, Ask)>> = Mutex::new(Vec::new());

/// Whether a chat has its live steering hook ready now.
pub fn steerable_now(agent: &Agent) -> bool { crate::caps::of(&agent.ai()).steerable_hooks && agent.steer_hook_ready() }

/// Keep a "Send now" message for the busy chat's next hook step.
pub fn steer_now(agent_id: &str, text: &str, ask: &Ask) -> bool {
    if !put_steer(agent_id, text) { return false; }
    lock(&STEERED).push((agent_id.into(), text.into(), ask.clone()));
    true
}

/// Re-queue any unconsumed steering messages at the front of the chat's queue when its turn ends.
pub fn steer_left(agent: &Agent) {
    let kept: Vec<(String, Ask)> = {
        let mut all = lock(&STEERED);
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut *all).into_iter().partition(|(id, _, _)| *id == agent.id);
        *all = rest;
        mine.into_iter().map(|(_, t, a)| (t, a)).collect()
    };
    for text in take_steer(&agent.id).iter().rev() {
        let ask = kept.iter().find(|(t, _)| t == text).map(|(_, a)| a.clone()).unwrap_or_default();
        agent.queue_first(text, Ask { shown: true, ..ask });
    }
}


/// An agent id as the app makes them: letters, digits, '-' and '_' only (it names a file).
fn plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}





fn steer_file(agent: &str) -> Option<PathBuf> {
    plain(agent).then(|| paths::work("steer").join(format!("{agent}.jsonl")))
}

/// Keep a message the user wrote to a busy Lead for its next step.
pub fn put_steer(agent: &str, text: &str) -> bool {
    let Some(file) = steer_file(agent) else { return false };
    let _ = fs::create_dir_all(file.parent().unwrap());
    let line = format!("{}\n", json!({"t": paths::now_secs(), "text": text}));
    fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| f.write_all(line.as_bytes())).is_ok()
}

/// Take what the user wrote to this Lead (oldest first), so it is shown once: the file is renamed away first, and
/// whoever renames it has it (the hook, or the app at the turn's end).
pub fn take_steer(agent: &str) -> Vec<String> {
    let Some(file) = steer_file(agent) else { return Vec::new() };
    if !file.exists() {
        return Vec::new();
    }
    let mine = file.with_extension(format!("{}.taking", paths::random_hex(1)));
    if fs::rename(&file, &mine).is_err() {
        return Vec::new();
    }
    let text = fs::read_to_string(&mine).unwrap_or_default();
    let _ = fs::remove_file(&mine);
    text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v["text"].as_str().map(str::to_string)).filter(|t| !t.trim().is_empty()).collect()
}



/// What the user wrote to this chat while it worked and has not been shown yet ("" when nothing). Takes it, so it
/// is shown once.
pub fn unseen_text(agent: &str) -> String {
    let steer = take_steer(agent);
    if steer.is_empty() {
        return String::new();
    }
    let mut out = vec!["THE USER WROTE TO YOU while you were working. Answer them now in a line or two and do what they ask; it comes before the task you were on:".to_string()];
    out.extend(steer.iter().map(|t| format!("> {}", t.trim().replace('\n', "\n> "))));
    out.join("\n")
}

/// `fridae --board-hook <claude|gemini> <agent id>`: run by the AI before its next step. Prints the AI's hook output:
/// the unseen lines as context, or `{}`. Always ends well: a hook that fails must never stop the agent.
pub fn hook_main(args: &[String]) -> i32 {
    // what the AI sends on stdin is not needed, but is read so it never finds the pipe closed
    let mut sink = Vec::new();
    let _ = std::io::stdin().take(1 << 20).read_to_end(&mut sink);
    let ai = args.first().map(String::as_str).unwrap_or("");
    let agent = hook_chat(std::env::var("RBXKIT_AGENT_ID").ok(), args.get(1).map(String::as_str).unwrap_or(""));
    let text = if plain(&agent) { unseen_text(&agent) } else { String::new() };
    println!("{}", hook_output(ai, &text));
    0
}

/// The chat the hook runs for: the chat id in its environment when the AI passes the chat's own (agy shares one
/// hooks file among the chats of a folder), else the one on its command line.
pub(crate) fn hook_chat(env: Option<String>, arg: &str) -> String {
    env.map(|e| e.trim().to_string()).filter(|e| plain(e)).unwrap_or_else(|| arg.to_string())
}

/// The hook's output for each AI (`{}` when there is nothing to show).
pub fn hook_output(ai: &str, text: &str) -> Value {
    if text.is_empty() {
        return json!({});
    }
    let text = format!("[Fridae, live]\n{text}");
    match ai {
        "gemini" => json!({"injectSteps": [{"systemMessage": {"systemMessage": text}}]}),
        _ => json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": text}}),
    }
}

/// The hook's command line for a chat: this program, quoted (its folder may have a space). For Claude Code with '/'
/// (it may run hooks through Git Bash on Windows); for agy as Windows names it (`cmd /c`).
pub fn hook_command(ai: &str, agent: &str) -> Option<String> {
    if !plain(agent) {
        return None;
    }
    let exe = crate::paths::current_exe()?.display().to_string();
    let exe = if ai == "claude" { exe.replace('\\', "/") } else { exe };
    quoted_hook(&exe, ai, agent)
}

/// The command line in double quotes, which a shell reads as one word with a space in it. A path a shell would still
/// read something into inside them (`$`, `` ` ``, `"`, a `\` outside Windows, `%` in Windows' cmd) gets no hook:
/// the board then reaches the chat at its next turn instead.
pub(crate) fn quoted_hook(exe: &str, ai: &str, agent: &str) -> Option<String> {
    let unsafe_here: &[char] = if cfg!(windows) { &['"', '$', '`', '%'] } else { &['"', '$', '`', '\\'] };
    if exe.contains(unsafe_here) {
        return None;
    }
    Some(format!("\"{exe}\" --board-hook {ai} {agent}"))
}

/// The `--settings` Claude Code is given for a chat: the board hook after every tool call.
pub fn claude_settings(agent: &str) -> Option<String> {
    let cmd = hook_command("claude", agent)?;
    Some(json!({"hooks": {"PostToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": cmd, "timeout": 10}]}]}}).to_string())
}

/// The entry Fridae keeps in a Gemini workspace's `.agents/hooks.json`: the board hook before each model call.
pub fn gemini_hook(agent: &str) -> Option<Value> {
    let cmd = hook_command("gemini", agent)?;
    Some(json!({"PreInvocation": [{"type": "command", "command": cmd, "timeout": 10}]}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_never_lets_the_shell_read_anything_into_the_apps_path() {
        assert_eq!(quoted_hook("/Applications/My Apps/Fridae", "claude", "c1").as_deref(), Some("\"/Applications/My Apps/Fridae\" --board-hook claude c1"));
        for bad in ["/Users/x/$(touch y)/Fridae", "/Users/x/`id`/Fridae", "/Users/x/a\"b/Fridae", "/Users/x/%PATH%/$HOME/Fridae"] {
            assert_eq!(quoted_hook(bad, "claude", "c1"), None, "{bad}");
        }
    }

    #[test]
    fn the_hook_reads_the_chat_from_its_environment_first() {
        assert_eq!(hook_chat(Some("c2xyz".into()), "c1abc"), "c2xyz");
        assert_eq!(hook_chat(None, "c1abc"), "c1abc");
        assert_eq!(hook_chat(Some(String::new()), "c1abc"), "c1abc", "an empty value is none");
        assert_eq!(hook_chat(Some("../x".into()), "c1abc"), "c1abc", "only a plain chat id");
    }

    #[test]
    fn what_the_user_wrote_is_shown_once_in_each_ais_hook_shape() {
        let id = format!("steer-test-{}", paths::random_hex(4));
        assert!(put_steer(&id, "use blue instead"));
        let said = unseen_text(&id);
        assert!(said.contains("> use blue instead"), "{said}");
        assert_eq!(unseen_text(&id), "", "shown once");
        let out = hook_output("claude", &said);
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(out["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("use blue"));
        let g = hook_output("gemini", &said);
        assert!(g["injectSteps"][0]["systemMessage"]["systemMessage"].as_str().unwrap().contains("use blue"));
        assert_eq!(hook_output("claude", ""), json!({}));
        assert!(!put_steer("../x", "no"), "only a plain chat id names a file");
    }
}
