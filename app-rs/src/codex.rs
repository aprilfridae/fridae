//! ChatGPT via OpenAI's headless `codex exec` CLI (`--json`,
//! `--dangerously-bypass-approvals-and-sandbox` in Full auto / Studio).
//!
//! Tool servers and Fridae's toolbox are passed per-turn via `-c` overrides rather than workspace files.

use std::io::{Seek, SeekFrom};

use crate::prelude::*;
use crate::catalog::{Catalog, Efforts, Models};

#[cfg(test)]
use crate::catalog::{BINARY_CHECK_SECS, REFRESH_TTL_SECS, refresh_due};
use crate::{
    antigravity::{Out, pictures_in},
    live::{is_http_server, is_link, is_picture_tool, push_tool_out, run_captured},
};

const BEGIN: &str = "# fridae-studios:begin (written by Fridae Studios; edit outside these two lines)";
const END: &str = "# fridae-studios:end";
const BUILTIN_SERVERS: [&str; 5] = ["rbxkit", "Roblox_Studio", "agy_fast", "fridae", "fridae-direct"];

static CATALOG: Catalog = Catalog::new(paths::find_codex);

/// Parses `codex debug models` JSON into priority-ordered `(slug, display_name)` pairs and per-model effort lists.
pub fn parse_catalog(raw: &str) -> (Models, Efforts) {
    let Some(d) = parse_json(raw) else { return Default::default() };
    let mut list: Vec<(i64, String, String, Vec<String>)> = d.items("models")
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let slug = m.str("slug")?.to_string();
            let name = m.str("display_name")?.to_string();
            let priority = m["priority"].as_i64().unwrap_or(99);
            let mut efforts = Vec::new();
            for lvl in m.items("supported_reasoning_levels") {
                if let Some(e) = lvl.str("effort")
                    && agents::ALL_EFFORTS.contains(&e)
                    && !efforts.iter().any(|x| x == e)
                {
                    efforts.push(e.to_string());
                }
            }
            Some((priority, slug, name, efforts))
        })
        .collect();
    list.sort_by_key(|m| m.0);
    let mut models = Vec::with_capacity(list.len());
    let mut efforts = BTreeMap::new();
    for (_, id, name, ef) in list {
        if !ef.is_empty() {
            efforts.insert(id.clone(), ef);
        }
        models.push((id, name));
    }
    (models, efforts)
}

/// Parses `codex debug models` JSON into `(slug, display_name)` pairs ordered by priority.
#[cfg(test)]
pub fn parse_models(raw: &str) -> Vec<(String, String)> {
    parse_catalog(raw).0
}

/// Fetches Codex's model catalog (`codex debug models`) in the background (with backoff via `refresh_models`).
pub fn load_models() {
    if !CATALOG.begin() { return; }
    thread::spawn(|| CATALOG.ask(|exe| {
        let probe_with = |account: Option<&str>| {
            let mut cmd = Command::new(&exe);
            cmd.args(["debug", "models"]);
            paths::child_env(&mut cmd, "chatgpt");
            if !accounts::env_of(&mut cmd, "chatgpt", account) { return Default::default(); }
            run_captured(&mut cmd, secs(60), false).map(|(out, _)| parse_catalog(&out)).unwrap_or_default()
        };
        let first = if crate::signin::known_out("chatgpt") { Default::default() } else { probe_with(None) };
        if !first.0.is_empty() { return first; }
        for name in accounts::list("chatgpt") {
            if accounts::ready("chatgpt", &name) {
                let got = probe_with(Some(&name));
                if !got.0.is_empty() { return got; }
            }
        }
        if crate::signin::known_out("chatgpt") { probe_with(None) } else { first }
    }));
}

/// Refreshes Codex's model catalog, when that is due.
pub fn refresh_models() {
    if CATALOG.due() { load_models(); }
}

/// Models Codex offers as `(id, name)`, best first (empty until loaded).
pub fn models() -> Models { CATALOG.models() }

/// Supported reasoning efforts per Codex model slug (only models whose catalog lists efforts).
pub fn model_efforts() -> Efforts { CATALOG.with(|_, efforts| efforts.clone()) }

/// Supported reasoning efforts for `model` (or the default Codex model when `None`), if known from the catalog.
pub fn efforts_for(model: Option<&str>) -> Option<Vec<String>> {
    CATALOG.with(|models, efforts| efforts.get(model.or_else(|| default_of(models))?).cloned())
}

/// Union of reasoning efforts supported across loaded Codex models (in canonical order), falling back to base efforts.
pub fn all_efforts() -> Vec<String> {
    let known: Vec<String> = CATALOG.with(|_, efforts| {
        agents::ALL_EFFORTS.iter().filter(|e| efforts.values().any(|list| list.iter().any(|x| x == **e))).map(|e| (*e).to_string()).collect()
    });
    if known.is_empty() { agents::EFFORTS.map(str::to_string).to_vec() } else { known }
}

fn default_of(models: &Models) -> Option<&str> {
    models.iter().find(|(id, _)| id.contains("astra")).or(models.first()).map(|(id, _)| id.as_str())
}

/// Default ChatGPT model: newest Astra, else first listed.
pub fn default_model() -> Option<String> { CATALOG.with(|models, _| default_of(models).owned()) }

/// A manager can launch before the background catalog arrives. Keep an explicit GPT slug
/// then, but defer to the provider's list once available, as for Claude's full model IDs.
fn resolve_model(models: &Models, asked: Option<&str>) -> Option<String> {
    if models.is_empty() {
        return asked.filter(|id| id.len() <= 120 && id.strip_prefix("gpt-").is_some_and(|s| !s.is_empty() && s.is_plain("-._"))).owned();
    }
    asked.filter(|id| models.iter().any(|(slug, _)| slug == id)).owned().or_else(|| default_of(models).owned())
}

pub fn pick_model(asked: Option<&str>) -> Option<String> {
    CATALOG.with(|models, _| resolve_model(models, asked))
}

#[test]
fn explicit_gpt_model_survives_a_cold_catalog_but_not_a_known_mismatch() {
    let astra = Some("gpt-6.3-astra");
    assert_eq!(resolve_model(&vec![], astra).as_deref(), astra);
    for invalid in [None, Some("--flag"), Some("gpt-"), Some("gpt-bad name")] {
        assert_eq!(resolve_model(&vec![], invalid), None);
    }
    let list = vec![("gpt-6.2-astra".into(), "Astra".into())];
    assert_eq!(resolve_model(&list, astra).as_deref(), Some("gpt-6.2-astra"));
}

/// What a step of Codex's own tools is called in the chat, and what it was given. `codex exec` and the app server name
/// the same steps in their own way.
pub(crate) fn own_tool(kind: &str, item: &Value) -> Option<(&'static str, Option<Value>)> {
    let given = |of: &Value, key: &str| of.str(key).nonblank().map(|v| json!({key: v}));
    Some(match kind {
        "command_execution" | "commandExecution" => ("run_command", given(item, "command")),
        "file_change" | "fileChange" => ("Edit", given(&item["changes"][0], "path")),
        "web_search" | "webSearch" => ("WebSearch", given(item, "query")),
        "imageView" => ("Read", given(item, "path")),
        _ => return None,
    })
}

/// Shared by the kept app-server and the one-shot exec fallback, including resumes.
fn configure_chat(cmd: &mut Command, servers: &Value, toolbox: Option<&crate::app_mcp::Wire>, manager: Option<&Limits>) {
    // Fridae schedules continuations. A native goal can start a turn while Live
    // is idle and trigger cleanup just as Fridae reuses the process.
    // For managers, limit() already disables goals when Codex supports them.
    if manager.is_none() {
        cmd.args(["-c", "features.goals=false"]);
    }
    let (overrides, extra_env) = server_overrides(servers);
    for o in overrides {
        cmd.args(["-c", &o]);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    if let Some(w) = toolbox {
        for o in toolbox_overrides(w) {
            cmd.args(["-c", &o]);
        }
        cmd.env("FRIDAE_MCP_KEY", &w.raw);
    }
}

/// Builds the `codex exec` (or `codex exec resume`) command for one turn in `workspace` with per-turn `-c` MCP overrides.
///
/// Runs with `--dangerously-bypass-approvals-and-sandbox` (Full auto, the only mode), but for a project's `manager`, which
/// has no hands of its own (`limit`). Options always precede positional `[SESSION_ID]` and `-` (stdin prompt).
#[allow(clippy::too_many_arguments)]
pub fn command(
    exe: &Path,
    workspace: &Path,
    servers: &Value,
    thread: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    toolbox: Option<&crate::app_mcp::Wire>,
    images: &[PathBuf],
    manager: Option<&Limits>,
) -> Command {
    unwrite_servers(workspace);
    let mut cmd = Command::new(exe);
    cmd.arg("exec");
    if thread.is_some() {
        cmd.arg("resume");
    }
    cmd.args(["--json", "--skip-git-repo-check"]);
    match manager {
        // (the user's own tool servers are in those settings: left out whole when they could not be turned off by name)
        Some(l) => if !limit(&mut cmd, exe, workspace, servers, l.home) { cmd.arg("--ignore-user-config"); },
        None => { cmd.arg("--dangerously-bypass-approvals-and-sandbox"); }
    }
    if let Some(model) = model {
        cmd.args(["--model", model]);
    }
    if let Some(e) = effort {
        cmd.args(["-c", &format!("model_reasoning_effort={}", quoted(e))]);
    }
    for img in images {
        cmd.arg("-i").arg(img);
    }
    configure_chat(&mut cmd, servers, toolbox, manager);
    if let Some(id) = thread {
        cmd.arg(id);
    }
    cmd.arg("-").current_dir(workspace);
    cmd
}

/// Builds the kept-open `codex app-server --stdio` command with per-process `-c` MCP and toolbox overrides.
///
/// Model, effort, and per-turn sandbox/approval policies are passed on `thread/start` / `turn/start` so switching
/// model or effort mid-chat reuses the warm process without respawning, and mid-turn steering goes over `turn/steer`.
pub fn app_server_command(
    exe: &Path,
    workspace: &Path,
    servers: &Value,
    toolbox: Option<&crate::app_mcp::Wire>,
    manager: Option<&Limits>,
) -> io::Result<Command> {
    unwrite_servers(workspace);
    let mut cmd = Command::new(exe);
    cmd.args(["app-server", "--stdio"]);
    match manager {
        // (it cannot be told to leave the user's settings out, so the message goes to a run of its own: `command`)
        Some(l) => if !limit(&mut cmd, exe, workspace, servers, l.home) { return Err(io::Error::other("Codex did not say which tool servers its settings have.")); },
        None => { cmd.args(["-c", "sandbox_mode=\"danger-full-access\""]); }
    }
    configure_chat(&mut cmd, servers, toolbox, manager);
    cmd.current_dir(workspace);
    Ok(cmd)
}

/// That a run is a project's manager's, and the Codex folder it has when that is another account's.
pub struct Limits<'a> { pub home: Option<&'a Path> }

/// What a project's manager has not got on Codex: a shell, helpers, pictures, a browser, goals to work
/// towards on its own, and the user's apps and plugins.
/// `code_mode_host` stays on: Codex calls every tool through it, Fridae's too. It keeps its patch tool whatever is asked;
/// the read-only sandbox refuses what that writes.
const MANAGER_OFF: [&str; 13] = ["shell_tool", "unified_exec", "view_image", "image_generation", "multi_agent", "multi_agent_v2", "apps", "plugins", "browser_use", "browser_use_external", "in_app_browser", "computer_use", "goals"];

/// What Codex says about itself, for `limit`. None when it did not answer, or not well.
fn ask(exe: &Path, folder: &Path, home: Option<&Path>, words: &[&str]) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.args(words).current_dir(folder);
    paths::child_env(&mut cmd, "chatgpt");
    if let Some(dir) = home { accounts::codex_home(&mut cmd, dir); }
    run_captured(&mut cmd, secs(10), false).filter(|(_, well)| *well).map(|(said, _)| said)
}

/// The features in `codex features list`. None when that is not what was said.
fn features_in(said: &str) -> Option<HashSet<&str>> {
    let names: HashSet<&str> = said.lines().filter_map(|l| l.split_whitespace().next()).collect();
    names.contains("shell_tool").then_some(names)
}

/// The tool servers in `codex mcp list --json` that are not `ours`: from the user's own Codex settings, or the project's.
/// None when it is no such list.
fn theirs_in(said: &str, ours: &Value) -> Option<Vec<String>> {
    let all = said.find('[').and_then(|at| parse_json(&said[at..]))?;
    Some(all.as_array()?.iter().filter_map(|s| s.str("name")).filter(|n| plain_key(n) && ours.get(*n).is_none()).map(str::to_string).collect())
}

/// Takes from a run what a project's manager must not have (`manager::lock`). `home`: another account's Codex folder.
/// False when it is not known which tool servers the user's own settings add: then they are not turned off.
#[must_use]
fn limit(cmd: &mut Command, exe: &Path, workspace: &Path, servers: &Value, home: Option<&Path>) -> bool {
    cmd.args(["-c", "sandbox_mode=\"read-only\"", "-c", "approval_policy=\"never\"", "-c", "web_search=\"disabled\"", "-c", "agents.enabled=false"]);
    let (features, theirs) = thread::scope(|s| {
        let features = s.spawn(|| ask(exe, workspace, home, &["features", "list"]));
        (features.join().ok().flatten(), ask(exe, workspace, home, &["mcp", "list", "--json"]))
    });
    // (Codex does not start when it is told to turn off a feature it has never heard of)
    let known = features.as_deref().and_then(features_in);
    for f in MANAGER_OFF.iter().filter(|f| known.as_ref().is_none_or(|k| k.contains(**f))) {
        cmd.args(["--disable", f]);
    }
    // (nor with a server that is only said to be off, should the settings it is in not count after all: so it is given whole)
    let theirs = theirs.and_then(|t| theirs_in(&t, servers));
    for n in theirs.iter().flatten() {
        cmd.args(["-c", &format!("mcp_servers.{n}={{command=\"false\",enabled=false}}")]);
    }
    theirs.is_some()
}

/// What a side run (`/btw`) turns off: Codex keeps some built-in tools whatever is asked, so what holds it is the
/// read-only sandbox with no approvals, no shell, no web search, and none of the user's own MCP servers or hooks.
const ASIDE_OFF: [&str; 10] = ["shell_tool", "code_mode_host", "image_generation", "browser_use", "computer_use", "apps", "plugins", "multi_agent", "goals", "hooks"];

/// A side run, like Codex's own `/side`: an ephemeral fork of the chat's `thread` (nothing saved, the chat itself
/// untouched), or a new ephemeral run given the chat as text when there is none. It reads its prompt on stdin.
pub fn aside_command(exe: &Path, folder: &Path, thread: Option<&str>, model: Option<&str>) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("exec");
    if let Some(id) = thread {
        cmd.args(["fork", id]);
    }
    cmd.args(["--json", "--skip-git-repo-check", "--ephemeral", "--ignore-user-config"]);
    // (`exec fork` takes no `--sandbox`: the setting itself, for both)
    cmd.args(["-c", "sandbox_mode=\"read-only\"", "-c", "approval_policy=\"never\"", "-c", "web_search=\"disabled\""]);
    for f in ASIDE_OFF {
        cmd.args(["--disable", f]);
    }
    if let Some(model) = model {
        cmd.args(["--model", model]);
    }
    cmd.arg("-").current_dir(folder);
    cmd
}

/// A side run's answer: its final message (commentary such as "I'll check…" left out), and what it used.
pub fn aside_reply(printed: &str) -> Result<(String, crate::usage::Turn)> {
    let (mut last, mut fin, mut used, mut failed) = (None, None, crate::usage::Turn::default(), None);
    for e in printed.lines().filter_map(|l| parse_json(l)) {
        let item = &e["item"];
        match e.text("type") {
            "item.completed" if item["type"] == "agent_message" => {
                if let Some(t) = item.str("text").nonblank() {
                    if item["phase"] == "final_answer" {
                        fin = Some(t.to_string());
                    }
                    last = Some(t.to_string());
                }
            }
            "turn.completed" => used = crate::usage::Turn::from_codex(&e["usage"]),
            "turn.failed" | "error" => failed = e["error"].str("message").or(e.str("message")).owned(),
            _ => {}
        }
    }
    match fin.or(last) {
        Some(t) => Ok((t, used)),
        None => Err(failed.unwrap_or_else(|| "ChatGPT answered with nothing.".into())),
    }
}

/// Fridae's toolbox overrides (`fridae` + `fridae-direct`) with bearer token passed via `FRIDAE_MCP_KEY`.
fn toolbox_overrides(w: &crate::app_mcp::Wire) -> Vec<String> {
    let qurl = quoted(&w.url);
    let mut out = Vec::new();
    for (name, tools) in [("fridae", "disabled_tools"), ("fridae-direct", "enabled_tools")] {
        out.extend([
            format!("mcp_servers.{name}.url={qurl}"),
            format!("mcp_servers.{name}.bearer_token_env_var=\"FRIDAE_MCP_KEY\""),
            format!("mcp_servers.{name}.tool_timeout_sec=3900"),
            format!("mcp_servers.{name}.{tools}=[\"chat_wait\"]"),
            format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""),
        ]);
    }
    out.push("mcp_servers.fridae-direct.omit_tools_from=[\"code_mode\",\"deferred\"]".to_string());
    out.push(format!("developer_instructions={}", quoted(crate::app_mcp::instructions::system_text(w.manager).trim())));
    out
}

/// Formats `s` as a TOML basic string (identical to JSON string quoting).
fn quoted(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

fn plain_key(name: &str) -> bool {
    !name.is_empty() && name.is_plain("_-")
}

/// Converts MCP server specs into per-turn `-c mcp_servers.<name>.*` overrides and secret env pairs.
fn server_overrides(servers: &Value) -> (Vec<String>, Vec<(String, String)>) {
    let (mut out, mut extra_env, mut hdr_idx) = (Vec::new(), Vec::new(), 0usize);
    for (name, server) in servers.as_object().unwrap_or(&Map::new()).iter().filter(|(n, _)| plain_key(n)) {
        if is_http_server(server) {
            let Some(url) = server.str("url").nonempty() else { continue };
            out.push(format!("mcp_servers.{name}.url={}", quoted(url)));
            let mut env_hdr_pairs = Vec::new();
            for (hk, hv) in server["headers"].as_object().into_iter().flatten() {
                if let Some(val) = hv.as_str() {
                    hdr_idx += 1;
                    let env_key = format!("FRIDAE_MCP_HDR_{hdr_idx}");
                    env_hdr_pairs.push(format!("{} = {}", quoted(hk), quoted(&env_key)));
                    extra_env.push((env_key, val.to_string()));
                }
            }
            if !env_hdr_pairs.is_empty() {
                out.push(format!("mcp_servers.{name}.env_http_headers={{{}}}", env_hdr_pairs.join(", ")));
            }
        } else {
            let args: Vec<String> = server.items("args").filter_map(Value::as_str).map(quoted).collect();
            out.extend([
                format!("mcp_servers.{name}.command={}", quoted(server.text("command"))),
                format!("mcp_servers.{name}.args=[{}]", args.join(",")),
                format!("mcp_servers.{name}.startup_timeout_sec=30"),
            ]);
            if BUILTIN_SERVERS.contains(&name.as_str()) {
                let env: Vec<String> = server["env"].as_object().into_iter().flatten().map(|(k, v)| format!("{} = {}", quoted(k), quoted(v.as_str().unwrap_or("")))).collect();
                out.push(format!("mcp_servers.{name}.env={{{}}}", env.join(", ")));
            } else {
                let mut keys = Vec::new();
                for (k, val) in server["env"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k, v.as_str()?))) {
                    keys.push(quoted(k));
                    extra_env.push((k.clone(), val.to_string()));
                }
                if !keys.is_empty() {
                    out.push(format!("mcp_servers.{name}.env_vars=[{}]", keys.join(",")));
                }
            }
        }
        out.extend([
            format!("mcp_servers.{name}.tool_timeout_sec=900"),
            format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""),
        ]);
    }
    (out, extra_env)
}

/// Removes any legacy Fridae block from `<workspace>/.codex/config.toml` (never follows symlinks).
fn unwrite_servers(workspace: &Path) {
    let dir = workspace.join(".codex");
    let path = dir.join("config.toml");
    if is_link(&path) || is_link(&dir) {
        return;
    }
    if let Ok(old) = fs::read_to_string(&path)
        && let Some(new) = without_block(&old)
    {
        let _ = fs::write(path, new);
    }
}

fn without_block(old: &str) -> Option<String> {
    let a = old.find(BEGIN)?;
    let b = a + old[a..].find(END)?;
    let rest = format!("{}{}", &old[..a], &old[b + END.len()..]);
    Some(if rest.trim().is_empty() { String::new() } else { rest.trim().to_string() + "\n" })
}

/// Reads one Codex turn's JSONL events.
#[derive(Default)]
pub struct Turn {
    shown: HashSet<String>,
}

fn reported_model(log: &str, started: f64, turn: Option<&str>) -> Option<String> {
    log.lines().rev().filter_map(|line| parse_json(line)).find_map(|v| {
        if v["type"] != "token_usage_record" || crate::limits::iso_secs(v.str("timestamp")?)? < started { return None; }
        if turn.is_some_and(|id| v["payload"].str("turn_id") != Some(id)) { return None; }
        v["payload"].str("model").filter(|m| crate::expert_ai::model_id_ok(m)).owned()
    })
}

pub fn model_used(session: &str, started: f64, turn: Option<&str>, codex_home: Option<&Path>) -> Option<String> {
    let mut file = fs::File::open(crate::carry::codex_rollout(session, codex_home)?).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(4 * 1024 * 1024);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(4 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
    reported_model(&String::from_utf8_lossy(&bytes), started, turn)
}

impl Turn {
    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        let item = &e["item"];
        match e.text("type") {
            "thread.started" => {
                if let Some(id) = e.str("thread_id").nonempty() {
                    out.push(Out::Conversation(id.to_string()));
                }
            }
            kind @ ("item.started" | "item.completed") => {
                let id = item.text("id").to_string();
                let done = kind == "item.completed";
                let mut tool_args: Option<Value> = None;
                let tool = match item.text("type") {
                    "reasoning" if done => {
                        let th = item.owned("text").or_else(|| {
                            let joined = item["summary"].as_array()?.iter().filter_map(|s| s.as_str().or_else(|| s.str("text"))).joined("\n");
                            (!joined.trim().is_empty()).then_some(joined)
                        }).unwrap_or_default();
                        if !th.trim().is_empty() {
                            out.push(Out::Thinking(th.trim_end().to_string()));
                        }
                        None
                    }
                    "agent_message" if done => {
                        if let Some(text) = item.str("text").nonblank() {
                            out.push(Out::Text(text.to_string()));
                        }
                        None
                    }
                    "mcp_tool_call" => {
                        let tool = item.str("tool").or(item.str("name")).unwrap_or("a tool");
                        if let Some(server) = item.str("server").filter(|s| matches!(*s, "fridae" | "fridae-direct")) {
                            if self.shown.insert(id) {
                                out.push(Out::Tool(format!("{server}.{tool}")));
                            }
                            return out;
                        }
                        if item["arguments"].as_object().is_some_and(|o| !o.is_empty()) {
                            tool_args = Some(item["arguments"].clone());
                        }
                        if done && is_picture_tool(tool) {
                            let pictures = pictures_in(&item["result"].to_string());
                            if !pictures.is_empty() {
                                out.push(Out::Pictures(pictures));
                            }
                        }
                        Some(tool.to_string())
                    }
                    kind => own_tool(kind, item).map(|(name, args)| {
                        tool_args = args;
                        name.to_string()
                    }),
                };
                if let Some(name) = tool.filter(|_| self.shown.insert(id)) {
                    push_tool_out(&mut out, name, tool_args);
                }
            }
            "turn.completed" => {
                out.push(Out::Usage(crate::usage::Turn::from_codex(&e["usage"])));
                out.push(Out::Finished);
            }
            "turn.failed" | "error" => {
                let why = e["error"].str("message").or(e.str("message")).nonempty().unwrap_or("ChatGPT stopped with an error.");
                out.push(Out::Error(why.to_string()));
                out.push(Out::Finished);
            }
            _ => {}
        }
        out
    }
}

/// Message shown when ChatGPT is not signed in.
pub const SIGNED_OUT: &str = "ChatGPT is not signed in. Sign in, then send your message again.";

/// Whether a turn's error is Codex's or OpenAI's way of saying that nobody is signed in, or no longer.
pub fn signed_out(said: &str) -> bool {
    let low = said.to_lowercase();
    ["not logged in", "codex login", "status 401", "log out and sign in again", "token_expired", "token_invalidated", "refresh token was"].iter().any(|k| low.contains(k))
}

/// Plain-language explanation for recognized Codex startup stderr.
pub fn explain(stderr: &str) -> Option<&'static str> {
    let low = stderr.to_lowercase();
    ["not logged in", "codex login", "401", "unauthorized", "authentication"].iter().any(|k| low.contains(k))
        .then_some(SIGNED_OUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    #[test]
    fn runtime_model_ignores_previous_turns_and_configured_model() {
        let lines = [
            json!({"timestamp":"2026-12-10T21:00:01Z","type":"token_usage_record","payload":{"model":"gpt-old"}}),
            json!({"timestamp":"2026-12-10T21:00:03Z","type":"turn_context","payload":{"model":"gpt-selected"}}),
            json!({"timestamp":"2026-12-10T21:00:04Z","type":"token_usage_record","payload":{"model":"gpt-actual"}}),
        ].map(|event| event.to_string()).join("\n");
        let start = crate::limits::iso_secs("2026-12-10T21:00:02Z").unwrap();
        assert_eq!(reported_model(&lines, start, None).as_deref(), Some("gpt-actual"));
        assert_eq!(reported_model(&lines, start, Some("another-turn")), None);
        assert_eq!(reported_model(&lines, start + 3.0, None), None);
    }

    #[test]
    fn a_side_run_forks_the_thread_ephemerally_read_only_and_keeps_only_the_final_answer() {
        let args = |t: Option<&str>| aside_command(Path::new("/bin/codex"), Path::new("/tmp"), t, Some("gpt-x")).get_args().map(|a| a.to_string_lossy().to_string()).collect::<Vec<_>>();
        let forked = args(Some("th-1"));
        assert_eq!(&forked[..3], ["exec", "fork", "th-1"]);
        for want in ["--ephemeral", "--ignore-user-config", "sandbox_mode=\"read-only\"", "approval_policy=\"never\"", "shell_tool", "gpt-x"] {
            assert!(forked.iter().any(|a| a == want), "{want} in {forked:?}");
        }
        assert!(!forked.iter().any(|a| a.contains("workspace-write") || a.contains("danger")), "{forked:?}");
        assert_eq!(forked.last().unwrap(), "-");
        assert!(!args(None).iter().any(|a| a == "fork"));

        let printed = [
            json!({"type": "item.completed", "item": {"type": "error", "message": "Code Mode is unavailable"}}),
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "I'll check.", "phase": "commentary"}}),
            json!({"type": "item.completed", "item": {"type": "agent_message", "text": "It is adding a lock.", "phase": "final_answer"}}),
            json!({"type": "turn.completed", "usage": {"input_tokens": 10, "output_tokens": 3}}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        assert_eq!(aside_reply(&printed).unwrap().0, "It is adding a lock.");
        assert_eq!(aside_reply(&json!({"type": "turn.failed", "error": {"message": "no thread"}}).to_string()).err().as_deref(), Some("no thread"));
    }

    #[test]
    fn codex_overrides_on_the_command_line_not_in_the_project() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-ws-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let w = crate::app_mcp::Wire { url: "http://127.0.0.1:5/mcp".into(), raw: "k-codex-raw".into(), deferred: false, manager: false };
        let servers = json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}});
        let cmd = command(Path::new("/bin/codex"), &ws, &servers, None, None, None, Some(&w), &[], None);
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert!(!args.iter().any(|a| a == "--trust"));
        for want in [
            "mcp_servers.fridae.url=\"http://127.0.0.1:5/mcp\"",
            "mcp_servers.fridae.bearer_token_env_var=\"FRIDAE_MCP_KEY\"",
            "mcp_servers.fridae.tool_timeout_sec=3900",
            "mcp_servers.fridae.disabled_tools=[\"chat_wait\"]",
            "mcp_servers.fridae-direct.url=\"http://127.0.0.1:5/mcp\"",
            "mcp_servers.fridae-direct.bearer_token_env_var=\"FRIDAE_MCP_KEY\"",
            "mcp_servers.fridae-direct.tool_timeout_sec=3900",
            "mcp_servers.fridae-direct.enabled_tools=[\"chat_wait\"]",
            "mcp_servers.fridae-direct.omit_tools_from=[\"code_mode\",\"deferred\"]",
            "mcp_servers.fridae.default_tools_approval_mode=\"approve\"",
        ] {
            let at = args.iter().position(|a| a == want).unwrap_or_else(|| panic!("{want} in {args:?}"));
            assert_eq!(args[at - 1], "-c");
        }
        assert!(!args.iter().any(|a| a == "--sandbox"), "{args:?}");
        assert!(args.iter().any(|a| a.starts_with("developer_instructions=") && a.contains("Ordinary coding tasks need no Fridae tools.")));
        assert!(!args.iter().any(|a| a.contains("k-codex-raw")), "the key is never an argument");
        let env: Vec<(String, Option<String>)> = cmd.get_envs().map(|(k, v)| (k.to_string_lossy().to_string(), v.map(|v| v.to_string_lossy().to_string()))).collect();
        assert!(env.contains(&("FRIDAE_MCP_KEY".to_string(), Some("k-codex-raw".to_string()))));
        assert!(!ws.join(".codex").join("config.toml").exists(), "nothing is written in the workspace");
        assert!(args.iter().any(|a| a == "mcp_servers.rbxkit.command=\"python3\""), "{args:?}");
        // without the toolbox: none of it
        let cmd = command(Path::new("/bin/codex"), &ws, &servers, None, None, None, None, &[], None);
        assert!(!cmd.get_args().any(|a| a.to_string_lossy().contains("fridae")));
        assert!(!cmd.get_envs().any(|(k, _)| k == "FRIDAE_MCP_KEY"));
        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn resume_and_full_auto_and_images_order_options_before_session_id() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-resume-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let img = ws.join("shot.png");
        let cmd = command(Path::new("/bin/codex"), &ws, &json!({}), Some("sess-42"), Some("gpt-6.2-sol"), Some("high"), None, std::slice::from_ref(&img), None);
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert!(!args.iter().any(|a| a == "--trust"));
        assert_eq!(&args[..2], ["exec", "resume"]);
        assert!(args.contains(&"--dangerously-bypass-approvals-and-sandbox".to_string()), "{args:?}");
        assert!(!args.contains(&"--sandbox".to_string()), "exec resume rejects --sandbox: {args:?}");
        assert!(!args.iter().any(|a| a.contains("sandbox_mode")), "full auto bypasses sandbox: {args:?}");
        let img_at = args.iter().position(|a| a == "-i").expect("-i flag");
        assert_eq!(args[img_at + 1], img.to_string_lossy());
        assert_eq!(&args[args.len() - 2..], ["sess-42", "-"], "session id and stdin dash come last: {args:?}");
        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn parse_models_filters_and_sorts_by_priority() {
        let raw = r#"{"models":[
            {"slug":"gpt-hidden","display_name":"Hidden","visibility":"hide","priority":0,"supported_reasoning_levels":[{"effort":"persistent"}]},
            {"slug":"gpt-6.2-astra","display_name":"GPT-6.2-Astra","visibility":"list","priority":2,"supported_reasoning_levels":[{"effort":"low"},{"effort":"ultra"}]},
            {"slug":"gpt-6.3-astra","display_name":"GPT-6.3-Astra","visibility":"list","priority":1,"supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"},{"effort":"high"},{"effort":"xhigh"},{"effort":"max"},{"effort":"ultra"},{"effort":"persistent"},{"effort":"unknown_tier"}]}
        ]}"#;
        let (models, efforts) = parse_catalog(raw);
        assert_eq!(models, vec![("gpt-6.3-astra".into(), "GPT-6.3-Astra".into()), ("gpt-6.2-astra".into(), "GPT-6.2-Astra".into())]);
        assert_eq!(parse_models(raw), models);
        assert_eq!(efforts.get("gpt-6.3-astra").unwrap(), &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
        assert_eq!(efforts.get("gpt-6.2-astra").unwrap(), &["low", "ultra"]);
        assert!(!efforts.contains_key("gpt-hidden"));
    }

    #[test]
    fn refresh_due_handles_backoff_ttl_and_binary_upgrades() {
        assert!(refresh_due(true, None, 0, false));
        assert!(!refresh_due(true, Some(1), 1, false));
        assert!(refresh_due(true, Some(crate::live::backoff_secs(1)), 1, false));
        // Loaded catalog stays fresh until TTL unless the codex binary changed
        assert!(!refresh_due(false, Some(60), 0, false));
        assert!(!refresh_due(false, Some(10), 0, true), "respects binary check cooldown");
        assert!(refresh_due(false, Some(BINARY_CHECK_SECS), 0, true), "reloads after codex update");
        assert!(refresh_due(false, Some(REFRESH_TTL_SECS), 0, false), "reloads after TTL even without binary change");
    }

    #[test]
    fn our_servers_go_on_the_command_line_quoted_and_the_old_block_comes_out() {
        let servers = json!({"rbxkit": {"command": "py", "args": ["m.py"], "env": {"RBXKIT_AGENT_ID": "c1", "A\"] x = 1 #": "v\"\n[x]"}}, "bad.name]": {"command": "x"}});
        let (o, _) = server_overrides(&servers);
        assert!(!o.iter().any(|l| l.contains("bad.name")), "a name that is no plain key is left out: {o:?}");
        let env = o.iter().find(|l| l.starts_with("mcp_servers.rbxkit.env=")).unwrap();
        assert!(env.contains(r#""RBXKIT_AGENT_ID" = "c1""#) && env.contains(r#""A\"] x = 1 #" = "v\"\n[x]""#) && env.ends_with('}'), "every key and value quoted: {env}");
        assert!(!o.iter().any(|l| l.contains("disabled_tools")), "every chat runs Full auto: the app's tools that run code are on: {o:?}");
        // the end marker is looked for after the start: one written above it by hand does not make a second block
        let old = format!("{END}\nmodel = \"x\"\n{BEGIN}\n[mcp_servers.rbxkit]\n{END}\n");
        assert_eq!(without_block(&old).unwrap(), format!("{END}\nmodel = \"x\"\n"));
        assert_eq!(without_block("model = 1\n"), None);
    }

    #[test]
    fn a_toolbox_call_is_named_by_its_server() {
        let mut t = Turn::default();
        let out = t.feed(&json!({"type": "item.started", "item": {"id": "i1", "type": "mcp_tool_call", "server": "fridae", "tool": "chat_launch"}}));
        assert!(out.iter().any(|o| matches!(o, Out::Tool(n) if n == "fridae.chat_launch")), "{}", out.len());
        let out = t.feed(&json!({"type": "item.started", "item": {"id": "i2", "type": "mcp_tool_call", "server": "rbxkit", "tool": "rbx_team"}}));
        assert!(out.iter().any(|o| matches!(o, Out::Tool(n) if n == "rbx_team")));
    }

    #[test]
    fn fridae_owns_goal_continuations_even_on_resume_and_fallback() {
        let ws = std::env::temp_dir().join(format!("fridae-goal-{}", std::process::id()));
        let exe = Path::new("codex");
        let servers = json!({});
        for cmd in [
            app_server_command(exe, &ws, &servers, None, None).unwrap(),
            command(exe, &ws, &servers, None, None, None, None, &[], None),
            command(exe, &ws, &servers, Some("thread"), None, None, None, &[], None),
        ] {
            let args: Vec<_> = cmd.get_args().collect();
            assert!(args.windows(2).any(|a| a[0] == "-c" && a[1] == "features.goals=false"), "{args:?}");
        }
    }

    #[test]
    fn a_managers_codex_has_no_shell_no_writing_and_no_helpers() {
        let ws = paths::test_dir("codex-manager");
        fs::create_dir_all(&ws).unwrap();
        let limits = Limits { home: None };
        let servers = json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}});
        let exec = command(Path::new("/bin/codex"), &ws, &servers, Some("sess-42"), None, None, None, &[], Some(&limits));
        {
            let cmd = exec;
            let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
            assert!(!args.iter().any(|a| a.contains("bypass") || a.contains("danger")), "{args:?}");
            for c in ["sandbox_mode=\"read-only\"", "approval_policy=\"never\"", "web_search=\"disabled\"", "agents.enabled=false"] {
                let at = args.iter().position(|a| a == c).unwrap_or_else(|| panic!("{c}: {args:?}"));
                assert_eq!(args[at - 1], "-c");
            }
            let off: Vec<&str> = args.iter().zip(args.iter().skip(1)).filter(|(a, _)| *a == "--disable").map(|(_, f)| f.as_str()).collect();
            assert_eq!(off, MANAGER_OFF);
            assert!(!off.contains(&"code_mode_host"), "every tool of ours is called through it");
            assert!(args.contains(&"mcp_servers.rbxkit.command=\"python3\"".to_string()));
        }
        // only what this Codex knows is named to it, and the tool servers of the user's own settings are turned off
        assert_eq!(features_in("shell_tool   stable  true\napps  stable true\n").unwrap(), HashSet::from(["shell_tool", "apps"]));
        assert!(features_in("Error: no such command").is_none());
        let said = r#"WARNING: something
[{"name": "github", "enabled": true}, {"name": "rbxkit"}, {"name": "odd name"}]"#;
        assert_eq!(theirs_in(said, &servers).unwrap(), ["github"]);
        assert!(theirs_in("Error", &servers).is_none());
    }

    /// Codex is asked which tool servers the user's own settings have. Without an answer they cannot be turned off by name.
    #[cfg(unix)]
    #[test]
    fn a_managers_codex_that_does_not_say_its_servers_goes_without_the_users_settings() {
        use std::os::unix::fs::PermissionsExt;
        let ws = paths::test_dir("codex-manager-ask");
        fs::create_dir_all(&ws).unwrap();
        let codex = |name: &str, script: &str| { let p = ws.join(name); fs::write(&p, format!("#!/bin/sh\n{script}\n")).unwrap(); fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap(); p };
        let args = |cmd: &Command| -> Vec<String> { cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect() };
        let (servers, limits) = (json!({"rbxkit": {"command": "py"}}), Limits { home: None });
        let exec = |exe: &Path| args(&command(exe, &ws, &servers, Some("sess-42"), None, None, None, &[], Some(&limits)));
        let says = codex("says", r#"case "$1" in mcp) echo '[{"name": "github"}, {"name": "rbxkit"}]';; features) echo 'shell_tool stable true';; esac"#);
        let good = exec(&says);
        assert!(good.contains(&"mcp_servers.github={command=\"false\",enabled=false}".to_string()) && !good.contains(&"--ignore-user-config".to_string()), "{good:?}");
        assert_eq!(good.iter().filter(|a| *a == "--disable").count(), 1, "only a feature it knows: {good:?}");
        let kept = args(&app_server_command(&says, &ws, &servers, None, Some(&limits)).unwrap());
        assert!(!good.iter().chain(&kept).any(|a| a.starts_with("features.goals=")), "this manager's Codex does not know goals");
        assert!(kept.contains(&"sandbox_mode=\"read-only\"".to_string()) && kept.contains(&"mcp_servers.github={command=\"false\",enabled=false}".to_string()) && !kept.iter().any(|a| a.contains("danger")), "{kept:?}");
        for (name, script) in [("fails", "echo '[]'; exit 3"), ("babbles", "echo hello")] {
            let exe = codex(name, script);
            assert!(exec(&exe).contains(&"--ignore-user-config".to_string()), "{name}");
            assert!(app_server_command(&exe, &ws, &servers, None, Some(&limits)).is_err(), "{name}: the kept one has no such switch, so it is not started");
            assert!(app_server_command(&exe, &ws, &servers, None, None).is_ok(), "another chat asks nothing");
        }
    }

    #[test]
    fn app_server_command_passes_stdio_and_overrides() {
        let ws = std::env::temp_dir().join(format!("fridae-codex-as-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        fs::create_dir_all(&ws).unwrap();
        let w = crate::app_mcp::Wire { url: "http://127.0.0.1:9/mcp".into(), raw: "k-as-raw".into(), deferred: false, manager: false };
        let servers = json!({"rbxkit": {"command": "python3", "args": ["mcp.py"]}});
        let cmd = app_server_command(Path::new("/bin/codex"), &ws, &servers, Some(&w), None).unwrap();
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(&args[..2], ["app-server", "--stdio"]);
        assert!(args.contains(&"sandbox_mode=\"danger-full-access\"".to_string()), "{args:?}");
        assert!(args.contains(&"mcp_servers.fridae.url=\"http://127.0.0.1:9/mcp\"".to_string()), "{args:?}");
        assert!(args.contains(&"mcp_servers.rbxkit.command=\"python3\"".to_string()), "{args:?}");
        assert!(!args.iter().any(|a| a.contains("k-as-raw")), "secret never in argv");
        let _ = fs::remove_dir_all(&ws);
    }
}
