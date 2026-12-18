//! Gemini via Google's headless Antigravity CLI (`agy --input-format stream-json --output-format stream-json`).
//!
//! Shares model discovery, `Out` events, `Generated` image tracking, and quota parsing with `acp.rs`.

use std::{collections::{HashMap, HashSet}, fs, io::Read, path::{Path, PathBuf}, process::Command, sync::Mutex, time::{Duration, SystemTime}};

use serde_json::{Map, Value, json};

use crate::{live::{debug_env, debug_path, is_link, is_picture_tool, lock, read_json_obj, under_key}, paths};

type Lists = HashMap<String, Vec<(String, String)>>;
static MODELS: Mutex<Option<Lists>> = Mutex::new(None);
/// Serializes `.agents/*` updates and records what Fridae last wrote to each workspace's `mcp_config.json`.
static LISTS: Mutex<Option<HashMap<PathBuf, Option<Vec<u8>>>>> = Mutex::new(None);

const WHO_LOGS: usize = 40;
const LOG_STAT_CAP: usize = 64;
type WhoCacheKey = (usize, String, crate::store_util::FileSig);
type WhoCacheMap = HashMap<PathBuf, (WhoCacheKey, Option<String>)>;
static WHO_CACHE: Mutex<Option<WhoCacheMap>> = Mutex::new(None);
const TOOLBOX_TIMEOUT_SECONDS: u64 = 3900;
const READ_ANY: &str = "read_file(*)";
const COMMANDS_REFUSED: &str = "command(*)";
const HOOK_NAME: &str = "fridae-board";
const ASIDE_DENIED: [&str; 6] = [READ_ANY, "write_file(*)", COMMANDS_REFUSED, "mcp(*)", "read_url(*)", "execute_url(*)"];
const PICTURE_ENDINGS: [&str; 4] = [".png", ".jpg", ".jpeg", ".webp"];
const PICTURE_CAP: u64 = 20 * 1024 * 1024;
const QUOTA_PREFIXES: [&str; 7] = ["model quota exhausted", "individual quota exhausted", "individual quota reached", "quota reached", "model quota reached", "weekly quota reached", "daily quota reached"];

/// Workspace `.agents` files managed by Fridae and protected against agent edits.
pub const OWN_FILES: [&str; 2] = ["mcp_config.json", "hooks.json"];
/// Per-chat `rbxkit` env vars passed via process environment instead of shared `.agents/mcp_config.json`.
pub const PER_CHAT_ENV: [&str; 3] = ["RBXKIT_AGENT_ID", "RBXKIT_AGENT_NAME", "RBXKIT_AGENT_ROLE"];
/// Per-chat `agy_fast` env vars kept off shared `.agents/mcp_config.json`.
pub const AGY_FAST_PER_CHAT_ENV: [&str; 4] = ["FRIDAE_AGY_FAST_TOOLS", "FRIDAE_DENY_READ", "FRIDAE_DENY_WRITE", "FRIDAE_WORKSPACE"];
pub const ASK_ME_COMMAND_REASON: &str = "in Ask me Gemini runs no commands: Fridae cannot check how Gemini's own shell would run them";
pub const ASK_ME_COMMAND_WAY: &str = "on Gemini only Full auto runs commands. To let it, switch this chat to Full auto with the mode button under the message box, or use Claude, Cursor or OpenCode, which ask you about each command";
pub const LIST_PUT_BACK: &str = "Gemini changed this folder's list of tool servers (.agents/mcp_config.json) during its turn. Fridae put the list back as it was: what is on that list is started as a program, so only you change it.";
pub const LIST_IS_A_LINK: &str = "This folder's list of tool servers for Gemini (.agents/mcp_config.json) is a link to another file. Fridae does not write through a link it did not make, so it could not put its building tools on that list, and Gemini may not have them in this chat. Replace the link with a plain file (or remove it) and send your message again.";
pub const SIGNED_OUT: &str = "Gemini is not signed in. Sign in, then send your message again.";

fn keep_in(lists: &mut Lists, account: Option<&str>, list: Vec<(String, String)>) {
    if !list.is_empty() {
        lists.insert(account.unwrap_or_default().to_string(), list);
    }
}

fn menu_list(lists: &Lists, account: Option<&str>) -> Vec<(String, String)> {
    lists.get(account.unwrap_or_default()).filter(|l| !l.is_empty())
        .or_else(|| lists.get("").filter(|l| !l.is_empty()))
        .or_else(|| lists.values().find(|l| !l.is_empty()))
        .cloned()
        .unwrap_or_default()
}

fn known_in(lists: &Lists, id: &str) -> bool {
    lists.values().flatten().any(|(known, _)| known == id)
}

fn with_lists<T>(f: impl FnOnce(&mut Lists) -> T) -> T {
    f(lock(&MODELS).get_or_insert_with(HashMap::new))
}

/// Queries `agy models` for the primary account and caches the resulting model list.
pub fn ask_models() -> Option<(String, String, bool, Option<String>)> {
    ask_models_of(None)
}

/// Queries `agy models` for `account` (`None` = primary), returning `(stdout, stderr, ok, email)`.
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
    let home_key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = cmd.get_envs().find(|(k, _)| *k == home_key).and_then(|(_, v)| v.map(PathBuf::from)).unwrap_or_else(paths::home_dir);
    let began = SystemTime::now();
    let (stdout, mut stderr, ok) = crate::signin::run_limited(cmd, crate::signin::CHECK_WAIT)?;
    let logs = run_logs(&home, began);
    if logs.iter().any(|t| crate::signin::asks_to_verify(t)) {
        stderr.push_str("\nVerify your account to continue.\n");
    }
    let who = who_in(&home, &logs);
    with_lists(|lists| keep_in(lists, account, model_lines(&stdout)));
    Some((stdout, stderr, ok, who))
}

fn cli_log_names(home: &Path) -> Vec<(String, PathBuf)> {
    let dir = home.join(".gemini").join("antigravity-cli").join("log");
    fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("cli-").then(|| (name, e.path()))
        })
        .collect()
}

fn cli_logs(home: &Path, since: Option<SystemTime>) -> Vec<(SystemTime, PathBuf)> {
    let mut entries = cli_log_names(home);
    // Real agy log folders accumulate thousands of timestamp-named `cli-YYYYMMDD_HHMMSS.log` files.
    // Narrow to the lexicographically newest window before calling `metadata()` to avoid thousands of stats.
    if entries.len() > LOG_STAT_CAP {
        let keep = LOG_STAT_CAP;
        entries.select_nth_unstable_by(keep, |a, b| b.0.cmp(&a.0));
        entries.truncate(keep);
    }
    entries
        .into_iter()
        .filter_map(|(_, path)| {
            let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            since.is_none_or(|s| mtime >= s).then_some((mtime, path))
        })
        .collect()
}

fn who_in(home: &Path, this_run: &[String]) -> Option<String> {
    if let Some(who) = this_run.iter().rev().find_map(|t| signed_in_as(t)) {
        if cfg!(not(test)) {
            if let Some(m) = lock(&WHO_CACHE).as_mut() {
                m.remove(home);
            }
        }
        return Some(who);
    }
    let mut entries = cli_log_names(home);
    if entries.is_empty() {
        return None;
    }
    let count = entries.len();
    let newest = entries.iter().max_by(|a, b| a.0.cmp(&b.0)).cloned();
    let cache_key = newest.map(|(n, p)| (count, n, crate::store_util::FileSig::of(&p)));
    if cfg!(not(test))
        && let Some(ref key) = cache_key
        && let Some(cached) = lock(&WHO_CACHE).as_ref().and_then(|m| m.get(home)).filter(|(k, _)| k == key).map(|(_, w)| w.clone())
    {
        return cached;
    }
    if entries.len() > LOG_STAT_CAP {
        let keep = LOG_STAT_CAP;
        entries.select_nth_unstable_by(keep, |a, b| b.0.cmp(&a.0));
        entries.truncate(keep);
    }
    let mut found: Vec<(SystemTime, PathBuf)> = entries
        .into_iter()
        .filter_map(|(_, p)| Some((fs::metadata(&p).and_then(|m| m.modified()).ok()?, p)))
        .collect();
    found.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    let who = found.into_iter().take(WHO_LOGS).find_map(|(_, p)| signed_in_as(&fs::read_to_string(p).ok()?));
    if cfg!(not(test))
        && let Some(key) = cache_key
    {
        let mut cache = lock(&WHO_CACHE);
        let map = cache.get_or_insert_with(HashMap::new);
        if map.len() > 32 {
            map.clear();
        }
        map.insert(home.to_path_buf(), (key, who.clone()));
    }
    who
}

fn run_logs(home: &Path, began: SystemTime) -> Vec<String> {
    let mut found = cli_logs(home, Some(began - Duration::from_secs(2)));
    found.sort();
    found.into_iter().filter_map(|(_, p)| fs::read_to_string(p).ok()).collect()
}

/// True if any agy CLI log written in `home` since `began` contains Google's verification prompt.
pub(crate) fn log_asks_to_verify(home: &Path, began: SystemTime) -> bool {
    run_logs(home, began).iter().any(|t| crate::signin::asks_to_verify(t))
}

/// Extracts the last authenticated email from an agy CLI log.
pub fn signed_in_as(log: &str) -> Option<String> {
    const SAID: &str = "authenticated successfully as ";
    log.lines().rev().find_map(|l| {
        let who = l[l.find(SAID)? + SAID.len()..].split_whitespace().next()?.trim_end_matches(['.', ',']);
        (who.contains('@') && !who.starts_with('@') && !who.ends_with('@')).then(|| who.to_string())
    })
}

fn model_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, name)| (id.trim().to_string(), name.trim().to_string()))
        .filter(|(id, name)| !id.is_empty() && !id.contains(' ') && !name.is_empty())
        .collect()
}

pub fn home_override() -> Option<PathBuf> {
    debug_path("FRIDAE_AGY_HOME")
}

pub fn dir_override() -> Option<PathBuf> {
    debug_path("FRIDAE_AGY_DIR")
}

pub fn shell_override() -> Option<std::ffi::OsString> {
    debug_env("FRIDAE_AGY_SHELL")
}

/// Models offered to the currently preferred starting Gemini account.
pub fn models() -> Vec<(String, String)> {
    let start = start_account();
    with_lists(|lists| menu_list(lists, start.as_deref()))
}

/// Models offered to `account` (`None` = primary), with fallback.
pub fn models_of(account: Option<&str>) -> Vec<(String, String)> {
    with_lists(|lists| menu_list(lists, account))
}

/// Do not use a different account’s fallback menu to qualify a rollover target.
pub fn offers_for(account: Option<&str>, model: &str) -> bool {
    with_lists(|lists| lists.get(account.unwrap_or_default()).is_none_or(|models| models.is_empty() || models.iter().any(|(id, _)| id == model)))
}

/// True if any Gemini account offers `id`.
pub fn knows(id: &str) -> bool {
    with_lists(|lists| known_in(lists, id))
}

fn start_account() -> Option<String> {
    let list = crate::accounts::list("gemini");
    let n = crate::accounts::pick(&crate::accounts::slots("gemini", &list, paths::now_secs()));
    (n >= 2).then(|| list.get(n as usize - 2).cloned()).flatten()
}

/// Model lists keyed by account slot (`"1"`, `"2"`, ...), plus the starting account's list in one lock pass.
pub fn models_and_places() -> (Vec<(String, String)>, Value) {
    let list = crate::accounts::list("gemini");
    let n = crate::accounts::pick(&crate::accounts::slots("gemini", &list, paths::now_secs()));
    let start = (n >= 2).then(|| list.get(n as usize - 2).map(String::as_str)).flatten();
    with_lists(|lists| {
        let primary_menu = menu_list(lists, start);
        let mut out = Map::with_capacity(list.len() + 1);
        out.insert("1".into(), json!(menu_list(lists, None)));
        for (i, name) in list.iter().enumerate() {
            out.insert((i + 2).to_string(), json!(menu_list(lists, Some(name))));
        }
        (primary_menu, Value::Object(out))
    })
}

/// Model lists keyed by account slot (`"1"`, `"2"`, ...).
#[cfg_attr(not(test), allow(dead_code))]
pub fn models_by_place() -> Value {
    models_and_places().1
}

pub(crate) fn default_model_in(list: &[(String, String)]) -> Option<String> {
    let carbon: Vec<&(String, String)> = list.iter().filter(|(id, name)| id.contains("carbon") || name.to_lowercase().contains("carbon")).collect();
    carbon.iter().find(|(id, _)| id.ends_with("-medium"))
        .or(carbon.first())
        .or(list.iter().find(|(id, _)| id.starts_with("gemini")).as_ref())
        .or(list.first().as_ref())
        .map(|(id, _)| id.clone())
}

/// Default Gemini model: Carbon medium, else any Carbon, else first `gemini*`, else first listed.
pub fn default_model() -> Option<String> {
    default_model_in(&models())
}

/// True if `id` already encodes a thinking level suffix (`-low`, `-medium`, `-high`, `-xhigh`, `-max`).
pub fn names_its_level(id: &str) -> bool {
    id.rsplit_once('-').is_some_and(|(_, last)| matches!(last, "low" | "medium" | "high" | "xhigh" | "max"))
}

/// True if `agy` accepts `--effort` for `id`.
pub fn takes_effort(id: &str) -> bool {
    !names_its_level(id) && !id.to_ascii_lowercase().contains("orchestrator")
}

/// Human-readable model name for `id` (falls back to `id`).
#[cfg(test)]
pub fn model_name(id: &str) -> String {
    with_lists(|lists| lists.values().flatten().find(|(known, _)| known == id).map(|(_, name)| name.clone())).unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
pub fn turn_args(workspace: &Path, servers: &Value, conversation: Option<&str>, model: Option<&str>, effort: Option<&str>, full: bool) -> Vec<String> {
    turn_args_allowing(workspace, servers, conversation, model, effort, full, &[])
}

/// Writes `.agents/{mcp_config,hooks}.json` and builds CLI arguments for one `agy` turn.
pub fn turn_args_allowing(workspace: &Path, servers: &Value, conversation: Option<&str>, model: Option<&str>, effort: Option<&str>, full: bool, programs: &[String]) -> Vec<String> {
    write_servers(workspace, servers);
    write_hooks(workspace, servers["rbxkit"]["env"]["RBXKIT_AGENT_ID"].as_str().unwrap_or(""));
    let mut allowed: Vec<String> = servers.as_object().map(|s| s.keys().map(|n| format!("mcp({n}/*)")).collect()).unwrap_or_default();
    allowed.push(READ_ANY.into());
    let mut deny = denied();
    deny.extend(own_list(workspace));
    deny.extend(paths::app_secrets().iter().map(|p| format!("read_file({})", p.display())));
    let af_name = crate::agy_fast::SERVER_NAME;
    if servers[af_name].is_object() {
        deny.push("mcp(fast/*)".into());
    }
    if !full {
        deny.push(COMMANDS_REFUSED.into());
        if servers[af_name].is_object() {
            deny.extend([format!("mcp({af_name}/apply_edits)"), format!("mcp({af_name}/run_checks)")]);
        }
        if servers["rbxkit"].is_object() {
            deny.extend(crate::opencode::RUNS_CODE.iter().filter(|t| !programs.iter().any(|p| p == *t)).map(|t| format!("mcp(rbxkit/{t})")));
        }
    }
    let mut args: Vec<String> = ["--input-format", "stream-json", "--output-format", "stream-json", "--mode", "accept-edits", "--settings"].map(str::to_string).to_vec();
    args.push(json!({"permissions": {"allow": allowed, "deny": deny}}).to_string());
    if full {
        args.push("--dangerously-skip-permissions".into());
    }
    for (flag, value) in [("--conversation", conversation), ("--model", model), ("--effort", effort)] {
        if let Some(v) = value {
            args.extend([flag.to_string(), v.to_string()]);
        }
    }
    args
}

/// CLI arguments for a tool-free one-off `agy` run (writes nothing to the workspace).
pub fn aside_args(model: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = ["--input-format", "stream-json", "--output-format", "stream-json", "--disable-slash-commands", "--settings"].map(str::to_string).to_vec();
    args.push(json!({"permissions": {"allow": [], "deny": ASIDE_DENIED}}).to_string());
    if let Some(m) = model {
        args.extend(["--model".to_string(), m.to_string()]);
    }
    args
}

/// Backtick-escape standalone whitespace-bounded slash tokens (like `/goal`) while preserving exact
/// whitespace/newlines and leaving multi-segment paths (`/Users/user/fridae`) or already-backticked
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

fn refused_card(step: &Value) -> Option<Value> {
    let info = &step["tool_info"];
    let said = info["error"]["message"].as_str().unwrap_or("");
    let command = info["parameters"]["CommandLine"].as_str().filter(|c| !c.trim().is_empty())?;
    (said.contains("unsandboxed") && said.contains("deny rule"))
        .then(|| json!({"command": command, "shown": crate::opencode::visible(command), "reason": ASK_ME_COMMAND_REASON, "once": false, "no_once": ASK_ME_COMMAND_WAY}))
}

fn denied() -> Vec<String> {
    paths::app_protected().into_iter().map(|(p, _)| format!("write_file({})", p.display())).collect()
}

fn own_list(workspace: &Path) -> Vec<String> {
    let mut wss = vec![workspace.to_path_buf()];
    if let Some(real) = fs::canonicalize(workspace).ok().filter(|r| r != workspace) {
        wss.push(real);
    }
    wss.iter().flat_map(|ws| OWN_FILES.iter().map(move |f| ws.join(".agents").join(f))).map(|p| format!("write_file({})", p.display())).collect()
}

fn mcp_config_path(workspace: &Path) -> PathBuf {
    workspace.join(".agents").join("mcp_config.json")
}

/// Installs the swarm board `PreInvocation` hook in `<workspace>/.agents/hooks.json` (never through symlinks).
pub(crate) fn write_hooks(workspace: &Path, agent_id: &str) {
    let Some(hook) = crate::steer::gemini_hook(agent_id) else { return };
    let dir = workspace.join(".agents");
    let path = dir.join("hooks.json");
    if is_link(&dir) || is_link(&path) {
        return;
    }
    let _lists = lock(&LISTS);
    let mut cfg = read_json_obj(&path);
    if cfg[HOOK_NAME] == hook {
        return;
    }
    cfg[HOOK_NAME] = hook;
    let _ = fs::create_dir_all(&dir);
    replace_whole(&path, serde_json::to_string_pretty(&cfg).unwrap_or_default().as_bytes());
}

/// True if `<workspace>/.agents/hooks.json` is a plain file containing Fridae's board hook.
pub fn hook_in_place(workspace: &Path) -> bool {
    let (dir, path) = (workspace.join(".agents"), workspace.join(".agents").join("hooks.json"));
    if is_link(&dir) || is_link(&path) {
        return false;
    }
    let Some(ours) = crate::steer::hook_command("gemini", "x") else { return false };
    let prefix = &ours[..ours.len() - 1];
    let cfg = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or_default();
    cfg[HOOK_NAME]["PreInvocation"].as_array().into_iter().flatten().filter_map(|h| h["command"].as_str())
        .any(|c| c.strip_prefix(prefix).is_some_and(|id| !id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')))
}

/// Extracts per-chat `rbxkit` and `agy_fast` env vars for the `agy` process environment.
pub fn env_of_chat(servers: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = PER_CHAT_ENV.iter().filter_map(|k| Some((k.to_string(), servers["rbxkit"]["env"][*k].as_str()?.to_string()))).collect();
    if let Some(af_env) = servers[crate::agy_fast::SERVER_NAME]["env"].as_object() {
        out.extend(AGY_FAST_PER_CHAT_ENV.iter().filter_map(|k| Some((k.to_string(), af_env.get(*k)?.as_str()?.to_string()))));
        out.push(("AGY_FAST_AUTO_UPDATE".into(), "off".into()));
    }
    out
}

fn save_list(lists: &mut Option<HashMap<PathBuf, Option<Vec<u8>>>>, workspace: &Path, bytes: Vec<u8>) -> bool {
    let ok = replace_whole(&mcp_config_path(workspace), &bytes);
    if ok {
        lists.get_or_insert_with(HashMap::new).insert(workspace.to_path_buf(), Some(bytes));
    }
    ok
}

/// Merges Fridae's MCP servers into `<workspace>/.agents/mcp_config.json`, preserving user entries.
pub(crate) fn write_servers(workspace: &Path, servers: &Value) {
    let (dir, path) = (workspace.join(".agents"), mcp_config_path(workspace));
    let mut lists = lock(&LISTS);
    let mut cfg = read_json_obj(&path);
    if !cfg["mcpServers"].is_object() {
        cfg["mcpServers"] = json!({});
    }
    let (own, af_name) = (crate::app_mcp::SERVER_NAME, crate::agy_fast::SERVER_NAME);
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
    for (name, server) in servers.as_object().unwrap_or(&Map::new()).iter().filter(|(n, _)| n.as_str() != own) {
        let is_builtin = matches!(name.as_str(), "rbxkit" | "Roblox_Studio") || name == af_name;
        if !is_builtin && ["env", "headers"].iter().any(|k| server.get(*k).and_then(Value::as_object).is_some_and(|m| !m.is_empty())) {
            continue;
        }
        let mut server = server.clone();
        if let Some(o) = server.as_object_mut() {
            if o.get("type").and_then(Value::as_str) != Some("http") {
                o.remove("type");
            }
            o.insert("timeoutSeconds".into(), json!(900));
            if let Some(env) = o.get_mut("env").and_then(Value::as_object_mut) {
                env.retain(|k, _| !PER_CHAT_ENV.contains(&k.as_str()) && (name != af_name || !AGY_FAST_PER_CHAT_ENV.contains(&k.as_str())));
            }
        }
        cfg["mcpServers"][name] = server;
    }
    if servers.get(af_name).is_none() && let Some(list) = cfg["mcpServers"].as_object_mut() {
        list.remove(af_name);
    }
    if list_is_link(workspace) {
        return;
    }
    let _ = fs::create_dir_all(&dir);
    save_list(&mut lists, workspace, serde_json::to_string_pretty(&cfg).unwrap_or_default().into_bytes());
}

/// Temporarily strips Fridae's servers from `.agents/mcp_config.json` (used before kept ACP runs), returning original bytes.
pub fn unwrite_servers(workspace: &Path, servers: &Value) -> Option<Vec<u8>> {
    if list_is_link(workspace) {
        return None;
    }
    let mut lists = lock(&LISTS);
    let was = fs::read(mcp_config_path(workspace)).ok()?;
    let mut cfg = serde_json::from_slice::<Value>(&was).ok()?;
    let list = cfg["mcpServers"].as_object_mut()?;
    let before = list.len();
    list.retain(|name, _| servers.get(name).is_none() && name != crate::app_mcp::SERVER_NAME && name != crate::agy_fast::SERVER_NAME);
    if list.len() == before {
        return None;
    }
    save_list(&mut lists, workspace, serde_json::to_string_pretty(&cfg).unwrap_or_default().into_bytes()).then_some(was)
}

/// Restores `.agents/mcp_config.json` to `was`.
pub fn rewrite_list(workspace: &Path, was: &[u8]) {
    let mut lists = lock(&LISTS);
    save_list(&mut lists, workspace, was.to_vec());
}

/// Reads the current `.agents/mcp_config.json` bytes, if present.
pub fn list_now(workspace: &Path) -> Option<Vec<u8>> {
    fs::read(mcp_config_path(workspace)).ok()
}

/// Reverts unauthorized changes made to `.agents/mcp_config.json` during a turn; returns true if reverted.
pub fn put_back(workspace: &Path, was: &Option<Vec<u8>>) -> bool {
    let mut lists = lock(&LISTS);
    let now = list_now(workspace);
    let apps = lists.as_ref().and_then(|l| l.get(workspace)).is_some_and(|last| *last == now);
    if list_is_link(workspace) || now == *was || apps {
        return false;
    }
    let done = match was {
        Some(bytes) => replace_whole(&mcp_config_path(workspace), bytes),
        None => fs::remove_file(mcp_config_path(workspace)).is_ok(),
    };
    if done {
        lists.get_or_insert_with(HashMap::new).insert(workspace.to_path_buf(), was.clone());
    }
    done
}

/// True if `.agents` or `.agents/mcp_config.json` is a symbolic link.
pub fn list_is_link(workspace: &Path) -> bool {
    is_link(&mcp_config_path(workspace)) || is_link(&workspace.join(".agents"))
}

fn replace_whole(path: &Path, bytes: &[u8]) -> bool {
    if is_link(path) || path.parent().is_some_and(is_link) {
        return false;
    }
    paths::write_atomic_file(path, bytes, false).is_ok()
}

/// Encodes one user message line for `agy --input-format stream-json`.
pub fn message_line(text: &str) -> String {
    json!({"event": "user", "message": {"content": text}}).to_string() + "\n"
}

/// Prepends standing instructions to a conversation's first message for AIs without a system-prompt flag.
pub fn with_instructions(instructions: &str, text: &str) -> String {
    format!(
        "[Standing instructions for this whole conversation. Follow them from now on; do not repeat them back or mention them.]\n\
         {}\n[End of the standing instructions.]\n\n{text}",
        instructions.trim()
    )
}

/// Normalized event emitted by provider turn parsers for the chat UI and orchestrator.
pub enum Out {
    Conversation(String),
    Model(String),
    Tool(String),
    ToolArgs(String, Value),
    ThinkingDelta(String),
    Thinking(String),
    ThinkingTokens(u64),
    TextDelta(String),
    Text(String),
    Pictures(Vec<String>),
    Encoded(Vec<String>),
    Blocked(Vec<Value>),
    Refused(Vec<Value>),
    Error(String),
    Failed(String),
    Usage(crate::usage::Turn),
    Context { used: u64, max: Option<u64> },
    Compaction { state: &'static str, error: Option<String> },
    Commands(Vec<String>),
    Helpers(PathBuf, SystemTime),
    Starting(&'static str),
    Finished,
}

fn picture_file(p: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(p) else { return false };
    if !m.file_type().is_file() || m.len() > PICTURE_CAP {
        return false;
    }
    let real = paths::compare_key(&paths::real_as_far_as_exists(p));
    !paths::app_secrets().iter().any(|s| under_key(&real, &paths::compare_key(&paths::real_as_far_as_exists(s))))
}

/// Safely reads an image file up to `PICTURE_CAP` bytes after verifying it is not a symlink or secret.
pub fn read_picture(p: &Path) -> Option<Vec<u8>> {
    if !picture_file(p) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(p).ok()?.take(PICTURE_CAP + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= PICTURE_CAP).then_some(bytes)
}

/// Extracts up to two existing, non-secret image paths from a tool's text output (preview/look images first).
pub fn pictures_in(output: &str) -> Vec<String> {
    let text = output.replace("\\\\", "\\");
    let mut found: Vec<String> = Vec::new();
    for piece in text.split(['"', '\n', '\r', '\t']) {
        let path = piece.trim();
        let low = path.to_lowercase();
        let image = PICTURE_ENDINGS.iter().any(|e| low.ends_with(e));
        if image && path.len() < 400 && Path::new(path).is_absolute() && picture_file(Path::new(path)) && !found.iter().any(|f| f == path) {
            found.push(path.to_string());
        }
    }
    let for_looking = |p: &String| ["look", "sheet", "check", "shot", "preview"].iter().any(|w| p.to_lowercase().contains(w));
    found.sort_by_key(|p| !for_looking(p));
    found.truncate(2);
    found
}

/// Antigravity's data directory (`<home>/.gemini/antigravity-cli`, isolated in tests).
pub fn data_dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("agy-data").join("antigravity-cli");
    #[cfg(not(test))]
    home_override().unwrap_or_else(paths::home_dir).join(".gemini").join("antigravity-cli")
}

/// Antigravity's conversation directory (`<data>/brain/<conversation>`) for validated plain ids.
pub fn conversation_dir(data: &Path, conversation: &str) -> Option<PathBuf> {
    let plain = !conversation.is_empty() && conversation.len() <= 80 && conversation.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| data.join("brain").join(conversation))
}

/// Tracks newly created image files in an Antigravity conversation's brain folder during a turn.
#[derive(Default)]
pub struct Generated {
    dir: Option<PathBuf>,
    known: HashSet<PathBuf>,
}

impl Generated {
    /// Snapshots existing images in `dir` on the first call so only newly generated images are reported.
    pub fn watch(&mut self, dir: PathBuf) {
        if self.dir.is_none() {
            self.known = Self::images(&dir).into_iter().collect();
            self.dir = Some(dir);
        }
    }

    fn images(dir: &Path) -> Vec<PathBuf> {
        let is_picture = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| PICTURE_ENDINGS.iter().any(|e| n.to_lowercase().ends_with(e)));
        let plain = |p: &PathBuf| p.symlink_metadata().is_ok_and(|m| m.file_type().is_file() && m.len() <= PICTURE_CAP);
        let mut found: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_picture(p) && plain(p)).collect();
        found.sort();
        found
    }

    /// Returns up to four newly settled image paths created since watching began.
    pub fn fresh(&mut self, ended: bool) -> Vec<String> {
        let Some(dir) = self.dir.clone() else { return Vec::new() };
        let settled = |p: &PathBuf| ended || p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_millis() >= 1500);
        let new: Vec<PathBuf> = Self::images(&dir).into_iter().filter(|p| !self.known.contains(p) && settled(p)).take(4).collect();
        self.known.extend(new.iter().cloned());
        new.iter().map(|p| p.display().to_string()).collect()
    }
}

/// Appends `piece` to `buf` and emits `Out::TextDelta`, holding back leading text while `guard_quota` sees a possible quota banner.
pub(crate) fn stream_text_delta(buf: &mut String, flushed: &mut bool, piece: &str, guard_quota: bool, out: &mut Vec<Out>) {
    buf.push_str(piece);
    if guard_quota && !*flushed {
        if !could_be_quota_prefix(buf) {
            *flushed = true;
            if !buf.is_empty() {
                out.push(Out::TextDelta(buf.clone()));
            }
        }
    } else if !piece.is_empty() {
        out.push(Out::TextDelta(piece.to_string()));
    }
}

/// Reads one Antigravity per-message turn's stream-json events.
#[derive(Default)]
pub struct Turn {
    texts: HashMap<i64, String>,
    shown: HashSet<i64>,
    lead_flushed: HashSet<i64>,
    carded: HashSet<i64>,
    said_something: bool,
    quota_err: Option<String>,
    made: Generated,
    pub data: Option<PathBuf>,
    began: Option<SystemTime>,
    helpers: bool,
}

impl Turn {
    fn emit_text(&mut self, index: i64, text: String, out: &mut Vec<Out>) {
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

    fn flush_earlier_texts(&mut self, before: i64, out: &mut Vec<Out>) {
        let mut earlier: Vec<i64> = self.texts.keys().copied().filter(|&i| i < before).collect();
        earlier.sort_unstable();
        for i in earlier {
            if let Some(text) = self.texts.remove(&i).filter(|t| !t.trim().is_empty()) && self.shown.insert(i) {
                self.emit_text(i, text, out);
            }
        }
    }

    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        self.began.get_or_insert_with(SystemTime::now);
        let step = &e["step_update"];
        if let Some(id) = e["conversation_id"].as_str().or(step["conversation_id"].as_str()).or(e["result"]["conversation_id"].as_str()).filter(|s| !s.is_empty()) {
            out.push(Out::Conversation(id.to_string()));
            if let Some(dir) = conversation_dir(&self.data.clone().unwrap_or_else(data_dir), id) {
                if !std::mem::replace(&mut self.helpers, true) {
                    out.push(Out::Helpers(dir.clone(), self.began.unwrap_or_else(SystemTime::now)));
                }
                self.made.watch(dir);
            }
        }
        let ended = e["event"] == "result";
        let check_pictures = |made: &mut Generated, out: &mut Vec<Out>, final_check: bool| {
            let pictures = made.fresh(final_check);
            if !pictures.is_empty() {
                out.push(Out::Pictures(pictures));
            }
        };
        match e["event"].as_str().unwrap_or("") {
            "init" => {
                let model = e["init"]["model"].as_str().filter(|m| !m.is_empty());
                if let Some(model) = model { out.push(Out::Model(model.into())); }
            }
            "step_update" => {
                let index = step["step_index"].as_i64().unwrap_or(-1);
                let done = step["state"] == "DONE";
                match step["step_type"].as_str().unwrap_or("") {
                    "tool" => {
                        let params = &step["tool_info"]["parameters"];
                        let name = step["tool_name"].as_str().or(step["tool_info"]["name"].as_str()).unwrap_or("");
                        let shown_as = if name == "call_mcp_tool" { params["ToolName"].as_str().or(done.then_some("a tool")) } else { Some(name) };
                        let housekeeping = params["Path"].as_str().is_some_and(|p| p.replace('\\', "/").contains("/antigravity-cli/mcp/"));
                        if let Some(label) = shown_as.filter(|l| !l.is_empty() && !housekeeping)
                            && self.shown.insert(index)
                        {
                            self.flush_earlier_texts(index, &mut out);
                            out.push(Out::Tool(label.to_string()));
                        }
                        if step["state"] == "ERROR" && self.carded.insert(index)
                            && let Some(card) = refused_card(step)
                        {
                            out.push(Out::Refused(vec![card]));
                        }
                        if done && params["ToolName"].as_str().is_some_and(is_picture_tool) {
                            let pictures = pictures_in(step["tool_info"]["output"].as_str().unwrap_or(""));
                            if !pictures.is_empty() {
                                out.push(Out::Pictures(pictures));
                            }
                        }
                    }
                    "subagent" => {
                        let image = step["subagent_info"]["subagents"].as_array().is_some_and(|l| l.iter().any(|a| a["type_name"] == "image-generator"));
                        if image && self.shown.insert(index) {
                            self.flush_earlier_texts(index, &mut out);
                            out.push(Out::Tool("generate_image".into()));
                        }
                    }
                    "agent_response" => {
                        if let Some(piece) = step["text_delta"].as_str() {
                            let buf = self.texts.entry(index).or_default();
                            let mut flushed = self.lead_flushed.contains(&index);
                            stream_text_delta(buf, &mut flushed, piece, true, &mut out);
                            if flushed {
                                self.lead_flushed.insert(index);
                            }
                        }
                        if done && self.shown.insert(index)
                            && let Some(text) = self.texts.remove(&index).filter(|t| !t.trim().is_empty())
                        {
                            self.emit_text(index, text, &mut out);
                        }
                    }
                    _ => {}
                }
                if matches!(step["state"].as_str(), Some("DONE" | "ERROR")) {
                    check_pictures(&mut self.made, &mut out, false);
                }
            }
            "result" => {
                let r = &e["result"];
                out.push(Out::Usage(crate::usage::Turn::from_antigravity(&r["usage"])));
                let mut left: Vec<(i64, String)> = self.texts.drain().filter(|(_, t)| !t.trim().is_empty()).collect();
                left.sort_by_key(|(i, _)| *i);
                for (index, text) in left {
                    if self.shown.insert(index) {
                        self.emit_text(index, text, &mut out);
                    }
                }
                if !self.said_something && self.quota_err.is_none()
                    && let Some(text) = r["response"].as_str().filter(|t| !t.trim().is_empty())
                {
                    if let Some(quota) = quota_in_text(text) {
                        self.quota_err.get_or_insert(quota);
                    } else {
                        out.push(Out::Text(text.trim_end().to_string()));
                    }
                }
                check_pictures(&mut self.made, &mut out, ended);
                let status = r["status"].as_str().unwrap_or("");
                if let Some(quota) = self.quota_err.take() {
                    out.push(Out::Failed(quota));
                } else if !matches!(status, "SUCCESS" | "") {
                    let why = r["error"]["message"].as_str().or(r["error"].as_str()).filter(|s| !s.is_empty());
                    match why.filter(|w| quota_reached(w)) {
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

/// True if `said` reports an Antigravity quota-reached error.
pub fn quota_reached(said: &str) -> bool {
    let low = said.to_ascii_lowercase();
    low.contains("quota reached") || low.contains("model quota exhausted") || low.contains("individual quota exhausted")
}

fn strip_level_prefix(s: &str) -> &str {
    s.strip_prefix("Error:").or_else(|| s.strip_prefix("Warning:")).map(str::trim_start).unwrap_or(s)
}

/// True while a leading streamed assistant text buffer could still become an in-text quota banner.
pub fn could_be_quota_prefix(buf: &str) -> bool {
    let trimmed = buf.trim_start();
    if trimmed.is_empty() {
        return buf.len() < 16;
    }
    if trimmed.starts_with('⚠') || trimmed.starts_with('\u{fe0f}') {
        return buf.len() <= 260;
    }
    let low = strip_level_prefix(trimmed).to_ascii_lowercase();
    ["error:", "warning:"].into_iter().chain(QUOTA_PREFIXES).any(|p| p.starts_with(&low) || low.starts_with(p)) && buf.len() <= 260
}

/// Detects an in-text Antigravity quota-reached banner and returns the normalized message.
pub fn quota_in_text(text: &str) -> Option<String> {
    if !quota_reached(text) {
        return None;
    }
    let whole = text.trim();
    for line in whole.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let had_warn = line.starts_with('⚠') || line.starts_with("Error:") || line.starts_with("Warning:");
        let clean = strip_level_prefix(line.trim_start_matches(|c: char| matches!(c, '⚠' | '\u{fe0f}') || c.is_whitespace()).trim()).trim();
        let low = clean.to_ascii_lowercase();
        let is_banner_start = QUOTA_PREFIXES.iter().any(|p| low.starts_with(p));
        let is_banner_body = low.contains("individual quota reached") && (had_warn || low.contains("upgrade your subscription") || low.contains("resets in "));
        if (whole.len() <= 400 && (is_banner_start || is_banner_body)) || (had_warn && (low.contains("resets in ") || low.contains("upgrade your subscription"))) {
            return Some(clean.to_string());
        }
    }
    None
}

/// Extracts the last quota-reached line from `error_output` without a leading `"Error:"`.
pub fn quota_line(error_output: &str) -> Option<String> {
    let line = error_output.lines().rev().map(str::trim).find(|l| quota_reached(l))?;
    Some(line.strip_prefix("Error:").map(str::trim).unwrap_or(line).to_string())
}

/// Plain-language explanation for recognized Antigravity stderr.
pub fn explain(stderr: &str, got_result: bool) -> Option<String> {
    let low = stderr.to_lowercase();
    if low.contains("auto-denied") {
        let what = stderr.split("required the \"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
        let msg = match what {
            "command" => "run a command on this computer",
            "browser" => "use a web browser",
            "" => "do something",
            other => return Some(format!("Gemini tried to use \"{other}\", which this app does not allow, and stopped there. Ask again, and tell it to use the building tools.")),
        };
        return Some(format!("Gemini tried to {msg}, which this app does not allow, and stopped there. Ask again, and tell it to use the building tools."));
    }
    if !got_result && ["authentication required", "not authenticated", "please sign in", "login required"].iter().any(|k| low.contains(k)) {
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
        let input = "User: /goal fix bug\nTry /grill-me on /Users/user/fridae or `/goal` and https://x.dev/goal";
        let escaped = escape_slash_tokens(input);
        assert_eq!(
            escaped,
            "User: `/goal` fix bug\nTry `/grill-me` on /Users/user/fridae or `/goal` and https://x.dev/goal"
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

    #[test]
    fn text_flushes_before_subsequent_tool_and_never_duplicates_on_result() {
        let mut t = Turn::default();
        let d1 = t.feed(&json!({"event": "step_update", "step_update": {"step_index": 1, "step_type": "agent_response", "state": "ACTIVE", "text_delta": "Running build.\nSTATUS: CONTINUE"}}));
        assert!(d1.iter().any(|o| matches!(o, Out::TextDelta(_))));
        let tool = t.feed(&json!({"event": "step_update", "step_update": {"step_index": 2, "step_type": "tool", "state": "ACTIVE", "tool_name": "run_command"}}));
        let text_idx = tool.iter().position(|o| matches!(o, Out::Text(s) if s == "Running build.\nSTATUS: CONTINUE"));
        let tool_idx = tool.iter().position(|o| matches!(o, Out::Tool(n) if n == "run_command"));
        assert!(text_idx.is_some() && tool_idx.is_some() && text_idx < tool_idx, "buffered text must flush before tool");
        let fin = t.feed(&json!({"event": "result", "result": {"status": "SUCCESS"}}));
        assert!(!fin.iter().any(|o| matches!(o, Out::Text(_))), "already-flushed text must not emit again on result");
    }
}
