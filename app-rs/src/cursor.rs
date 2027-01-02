//! Cursor Agent headless CLI (`cursor-agent -p --output-format stream-json`).
//!
//! Runs in an isolated per-chat workspace (`work/cursor/chats/<chat>`) with app-owned `CURSOR_CONFIG_DIR` /
//! `CURSOR_DATA_DIR`, rebuilt allowlist/deny rules (`cli-config.json`), and disabled user MCP servers.

use crate::prelude::*;
use crate::{
    antigravity::Out,
    catalog::{Catalog, Efforts, Models},
    live::{
        app_data_dir, debug_path, flush_thought, is_picture_tool, push_tool_out, push_unique,
        read_json_obj, run_captured,
    },
    store_util::{atomic_write_json_pretty, dashed},
};

static CATALOG: Catalog = Catalog::new(paths::find_cursor);

const MODELS_WAIT: Duration = secs(60);

/// Default Cursor model (`auto`).
pub const DEFAULT_MODEL: &str = "auto";
/// Notice shown beside Cursor in Setup's Experts table.
pub const EXPERT_GAP: &str = "On Cursor, an expert's file tools can also write into temp folders, which Claude's cannot, and a program you allowed may send its output into any file. Everything else follows the same rules.";
/// Message shown when Cursor is not signed in.
pub const SIGNED_OUT: &str = "Cursor is not signed in. Sign in, then send your message again.";

/// Fields preserved from Cursor's `cli-config.json` across turn rebuilds.
const KEPT: [&str; 11] = [
    "model", "selectedModel", "modelParameters", "modelSelectionHistory", "hasChangedDefaultModel", "exploreSubagentModel",
    "privacyCache", "authInfo", "serverConfigCache", "autoReviewAvailabilityCache", "network",
];
/// Non-secret app env vars forwarded to Cursor-spawned MCP servers.
const PASSED: [&str; 9] = ["RBXKIT_WORK", "RBXKIT_BLENDER", "RBXKIT_STUDIO_MCP", "RBXKIT_STUDIO_ID", "FRIDAE_AGY", "LOCALAPPDATA", "APPDATA", "USERPROFILE", "TMPDIR"];

/// Queries `cursor-agent models` in the background (with exponential backoff via `refresh_models`).
pub fn load_models() {
    if !CATALOG.begin() { return; }
    thread::spawn(|| CATALOG.ask(|exe| {
        let mut cmd = Command::new(exe);
        cmd.arg("models");
        environment(&mut cmd);
        (run_captured(&mut cmd, MODELS_WAIT, false).map(|(out, _)| parse_models(&out)).unwrap_or_default(), Efforts::new())
    }));
}

/// Retries `load_models` with exponential backoff while the model list is empty.
pub fn refresh_models() {
    if CATALOG.missing() { load_models(); }
}

/// Parses `"id - Name"` lines from `cursor-agent models`, stripping `(current, default)` suffixes.
pub fn parse_models(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|l| l.split_once(" - ")).map(|(id, name)| {
        let name = name.trim();
        let name = match name.rfind(" (") {
            Some(at) if name.ends_with(')') && ["current", "default"].iter().any(|w| name[at..].contains(w)) => &name[..at],
            _ => name,
        };
        (id.trim().to_string(), name.trim().to_string())
    }).filter(|(id, name)| !id.is_empty() && !id.contains(char::is_whitespace) && !name.is_empty()).collect()
}

/// Models Cursor offers as `(id, name)` (empty until loaded).
pub fn models() -> Models { CATALOG.models() }

/// Default Cursor model: Auto unless the loaded list excludes it.
pub fn default_model() -> Option<String> {
    default_of(&models())
}

/// Selects `chosen` if valid and listed (or list not loaded), else the default.
pub fn pick_model(chosen: Option<&str>) -> Option<String> {
    pick_from(&models(), chosen)
}

fn pick_from(list: &[(String, String)], chosen: Option<&str>) -> Option<String> {
    match chosen.filter(|m| !m.is_empty() && crate::expert_ai::model_id_ok(m)) {
        Some(m) if list.is_empty() || list.iter().any(|(id, _)| id == m) => Some(m.to_string()),
        _ => default_of(list),
    }
}

fn default_of(list: &[(String, String)]) -> Option<String> {
    if list.is_empty() || list.iter().any(|(id, _)| id == DEFAULT_MODEL) { Some(DEFAULT_MODEL.to_string()) } else { list.first().map(|(id, _)| id.clone()) }
}

fn store() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("cursor-store");
    #[allow(unreachable_code)]
    app_data_dir(&paths::home_dir(), env::var_os("XDG_DATA_HOME"), "cursor")
}

pub fn config_dir() -> PathBuf {
    store().join("config")
}

pub fn data_dir() -> PathBuf {
    store().join("data")
}

/// Per-chat Cursor workspace directory.
pub fn workspace(agent_id: &str) -> PathBuf {
    paths::work("cursor").join("chats").join(agent_id)
}

fn plain_session(session: &str) -> bool {
    !session.is_empty() && !session.contains(['/', '\\', '.'])
}

/// True if Cursor has a saved chat (either per-message `chats/*/<id>` or ACP `acp-sessions/<id>/store.db`).
pub fn chat_saved_for(session: &str, profile: Option<&Path>) -> bool {
    let config = profile.map_or_else(config_dir, |dir| dir.join("config"));
    chat_saved_in(&config, session) || chat_saved_in(&for_manager(&config), session)
}

fn chat_saved_in(config: &Path, session: &str) -> bool {
    plain_session(session)
        && (fs::read_dir(config.join("chats")).into_iter().flatten().flatten().any(|d| d.path().join(session).is_dir())
            || config.join("acp-sessions").join(session).join("store.db").is_file())
}

/// True if `session` was made by a kept ACP process (`acp-sessions/<id>`), as chats once had here.
pub fn kept_chat_in(config: &Path, session: &str) -> bool {
    plain_session(session) && config.join("acp-sessions").join(session).is_dir()
}

fn home_override() -> Option<PathBuf> {
    debug_path("FRIDAE_CURSOR_HOME")
}

fn cursor_home() -> PathBuf {
    home_override().unwrap_or_else(paths::home_dir)
}

/// Configures isolated `CURSOR_CONFIG_DIR` / `CURSOR_DATA_DIR` and clean child environment.
pub fn environment(cmd: &mut Command) {
    paths::child_env(cmd, "cursor");
    cmd.env("CURSOR_CONFIG_DIR", config_dir()).env("CURSOR_DATA_DIR", data_dir());
    if let Some(h) = home_override() {
        cmd.env("HOME", h);
    }
}

/// Keep sign-in, status and both turn transports on the same isolated Cursor profile.
/// An ambient API key must never override the selected account.
pub fn profile_env(cmd: &mut Command, dir: &Path) {
    set_folders(cmd, &folders_for(Some(dir)));
}

/// Where Cursor keeps a sign-in in a file on a system: the variable that says which folder, that folder's name for an account, and
/// Cursor's own in it (2026.12.29). `CURSOR_CONFIG_DIR` has no say in that.
fn sign_in_place(system: &str) -> (&'static str, &'static str, &'static str) {
    match system { "windows" => ("APPDATA", "appdata", "Cursor"), "macos" => ("HOME", "home", ".cursor"), _ => ("XDG_CONFIG_HOME", "xdg", "cursor") }
}

/// An added account has a sign-in of its own, in its folder. Left alone, Cursor has one for the user: in the keychain of a Mac, a
/// protected file on Windows, the keyring of a Linux desktop or a file. What else the programs it runs look for in that folder (git's
/// and gh's settings, keys) is the user's, by links.
fn own_sign_in(cmd: &mut Command, account: &Path, system: &str) {
    let (var, folder, cursors) = sign_in_place(system);
    let at = account.join("config").join(folder);
    let _ = rc::ensure_private_dir(&at);
    let users = match system { "windows" => env::var_os(var).map(PathBuf::from), "macos" => Some(cursor_home()), _ => Some(accounts::said_or_home(var, ".config")) };
    if let Some(users) = users.filter(|u| *u != at) { accounts::link_all(&at, &users, cursors); }
    cmd.env("AGENT_CLI_CREDENTIAL_STORE", "file").env(var, at);
}

fn set_folders(cmd: &mut Command, dirs: &Folders) {
    environment(cmd);
    if dirs.1 != data_dir() {
        cmd.env_remove("CURSOR_API_KEY");
        if let Some(account) = dirs.1.parent() { own_sign_in(cmd, account, env::consts::OS); }
    }
    cmd.env("CURSOR_CONFIG_DIR", &dirs.0).env("CURSOR_DATA_DIR", &dirs.1);
}

fn user_servers(home: &Path) -> Vec<String> {
    fs::read_to_string(home.join(".cursor").join("mcp.json")).map(|s| server_names(&s)).unwrap_or_default()
}

fn server_names(text: &str) -> Vec<String> {
    parse_json(&loose_json(text)).and_then(|v| v["mcpServers"].as_object().map(|o| o.keys().cloned().collect())).unwrap_or_default()
}

fn skip_comment(chars: &[char], mut i: usize) -> Option<usize> {
    match (chars.get(i), chars.get(i + 1)) {
        (Some('/'), Some('/')) => {
            while i < chars.len() && chars[i] != '\n' { i += 1; }
            Some(i)
        }
        (Some('/'), Some('*')) => {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') { i += 1; }
            Some((i + 2).min(chars.len()))
        }
        _ => None,
    }
}

/// Strips JSONC comments and trailing commas outside string literals.
pub(crate) fn loose_json(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut i, mut in_str) = (String::with_capacity(text.len()), 0, false);
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if c == '"' {
                in_str = false;
            }
        } else if let Some(next) = skip_comment(&chars, i) {
            i = next;
            continue;
        } else if c == ',' && matches!(next_significant(&chars, i + 1), Some('}' | ']')) {
        } else {
            in_str = c == '"';
            out.push(c);
        }
        i += 1;
    }
    out
}

fn next_significant(chars: &[char], mut i: usize) -> Option<char> {
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
        } else if let Some(next) = skip_comment(chars, i) {
            i = next;
        } else {
            return Some(chars[i]);
        }
    }
    None
}

fn as_pattern(path: &Path) -> String {
    path.shown().chars().map(|c| if matches!(c, '[' | ']' | '{' | '}' | '*' | '?') { '?' } else { c }).collect()
}

/// Builds Cursor allow/deny permission rules for our servers, allowed programs, denied user servers, and protected paths.
pub fn permissions(servers: &Value, allowed: &[String], theirs: &[String], protect: &[String]) -> Value {
    let ours: Vec<&String> = servers.as_object().map(|o| o.keys().collect()).unwrap_or_default();
    let mut allow: Vec<String> = ours.iter().map(|n| format!("Mcp({n}:*)")).chain(allowed.iter().map(|p| format!("Shell({p})"))).collect();
    allow.push("WebFetch(*)".to_string());
    let mut deny: Vec<String> = Vec::new();
    for name in theirs.iter().filter(|n| !ours.contains(n)) {
        push_unique(&mut deny, format!("Mcp({name}:*)"));
    }
    if !ours.iter().any(|n| n.to_lowercase().contains("studio")) {
        deny.push("Mcp(*studio*:*)".to_string());
    }
    if ours.iter().any(|n| *n == crate::agy_fast::SERVER_NAME) {
        let s = crate::agy_fast::SERVER_NAME;
        deny.extend([format!("Mcp({s}:apply_edits)"), format!("Mcp({s}:run_checks)")]);
    }
    deny.push("Write(**/.cursor/**)".to_string());
    for p in protect {
        deny.extend([format!("Write({p})"), format!("Write({p}/**)")]);
    }
    json!({"allow": allow, "deny": deny})
}

/// The rules of a project's manager: it reads, looks things up and uses our tools. (Cursor's Delete goes by Write, and a
/// helper it starts by the same rules.)
fn manager_permissions(servers: &Value, theirs: &[String]) -> Value {
    let mut rules = permissions(servers, &[], theirs, &[]);
    if let Some(deny) = rules["deny"].as_array_mut() { deny.extend(["Shell(*)", "Write(**)", "Write(/**)"].map(|r| json!(r))); }
    rules
}

fn protected(home: &Path) -> Vec<String> {
    let mut list: Vec<String> = [config_dir(), for_manager(&config_dir()), data_dir()].iter().map(|p| as_pattern(p)).collect();
    list.extend(paths::app_protected().iter().map(|(p, _)| as_pattern(p)));
    if !home.as_os_str().is_empty() {
        let h = as_pattern(home);
        list.extend([format!("{h}/.*"), format!("{h}/Library")]);
    }
    list
}

fn build_config(old_path: &Path, permissions: &Value, auto_web: bool, sandbox_mode: &str) -> Value {
    let old = read_json_obj(old_path);
    let mut cfg = json!({"version": 1});
    for k in KEPT {
        if let Some(v) = old.get(k) {
            cfg[k] = v.clone();
        }
    }
    cfg["permissions"] = permissions.clone();
    cfg["approvalMode"] = json!("allowlist");
    cfg["autoAcceptWebSearch"] = json!(auto_web);
    cfg["sandbox"] = json!({"mode": sandbox_mode});
    cfg
}

/// `from`: the folder whose sign-in and models it takes over.
fn write_config(dir: &Path, from: &Path, permissions: &Value) -> Result {
    let cfg = build_config(&from.join("cli-config.json"), permissions, true, "disabled");
    let written = atomic_write_json_pretty(&dir.join("cli-config.json"), &cfg, false);
    if dir != from { copy_sign_in(from, dir); }
    written
}

/// The account's sign-in for a run with a config folder of its own, where it is kept in a file.
fn copy_sign_in(from: &Path, to: &Path) {
    let (src, dst) = (from.join("auth.json"), to.join("auth.json"));
    if src.is_file() {
        let _ = fs::copy(&src, &dst);
        paths::set_mode(&dst, 0o600);
    }
}

fn passed_env() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = PASSED.iter().filter_map(|k| env::var(k).ok().nonempty().map(|v| (k.to_string(), v))).collect();
    if home_override().is_some() {
        list.push(("HOME".to_string(), paths::home_dir().shown()));
    }
    list
}

/// Formats our MCP servers for `.cursor/mcp.json`, merging `extra` env vars (server-owned keys win except `HOME`).
pub fn servers_file(servers: &Value, extra: &[(String, String)]) -> Value {
    let mut out = Map::new();
    for (name, server) in servers.as_object().unwrap_or(&Map::new()) {
        let mut server = server.clone();
        if let Some(o) = server.as_object_mut() {
            o.remove("type");
            if !extra.is_empty() {
                if !o.get("env").is_some_and(Value::is_object) {
                    o.set("env", json!({}));
                }
                for (k, v) in extra {
                    if o["env"].get(k).is_none() || k == "HOME" {
                        o["env"][k] = json!(v);
                    }
                }
            }
        }
        out.insert(name.clone(), server);
    }
    json!({"mcpServers": out})
}

fn write_workspace(workspace: &Path, servers: &Value) -> Result {
    let dir = workspace.join(".cursor");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(workspace.join(".git"));
    fs::write(dir.join("mcp.json"), serde_json::to_string_pretty(&servers_file(servers, &passed_env())).unwrap_or_default()).str_err()
}

fn project_slug(path: &Path) -> String {
    dashed(&path.canonicalize().unwrap_or_else(|_| path.to_path_buf()).shown())
}

fn write_disabled(data: &Path, workspace: &Path, users: &[String], ours: &Value) -> Result {
    let names: Vec<&String> = users.iter().filter(|n| ours.get(n.as_str()).is_none()).collect();
    let dir = data.join("projects").join(project_slug(workspace));
    let _ = fs::create_dir_all(&dir);
    fs::write(dir.join("mcp-disabled.json"), serde_json::to_string_pretty(&names).unwrap_or_default()).str_err()
}

/// CLI arguments for one headless Cursor turn (prompt read from stdin).
pub fn args(workspace: &Path, kit: &Path, project: Option<&str>, session: Option<&str>, model: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = ["-p", "--output-format", "stream-json", "--trust", "--approve-mcps", "--workspace"].map(str::to_string).to_vec();
    a.extend([workspace.shown(), "--add-dir".to_string(), kit.shown()]);
    for (flag, val) in [("--add-dir", project), ("--model", model), ("--resume", session)] {
        if let Some(v) = val.nonempty() {
            a.extend([flag.to_string(), v.to_string()]);
        }
    }
    a.extend(["--sandbox", "enabled"].map(str::to_string));
    a
}

/// Current effective Cursor permission rules (including secret-read denies).
pub fn rules_now(servers: &Value, manager: bool) -> Value {
    let home = cursor_home();
    let theirs = user_servers(&home);
    let mut rules = if manager { manager_permissions(servers, &theirs) } else { permissions(servers, &paths::allowed_commands(), &theirs, &protected(&home)) };
    deny_reads(&mut rules, &paths::app_secrets());
    rules
}

fn deny_reads(rules: &mut Value, secrets: &[PathBuf]) {
    let Some(deny) = rules["deny"].as_array_mut() else { return };
    for p in secrets {
        let p = as_pattern(p);
        deny.extend([json!(format!("Read({p})")), json!(format!("Read({p}/**)"))]);
    }
}

/// Writes the chat's workspace `.cursor/mcp.json`, rebuilt `cli-config.json`, and `mcp-disabled.json`. An error only for a
/// project's manager, whose limits they are; another chat goes on with what is there.
pub fn prepare(workspace: &Path, servers: &Value, dirs: &Folders) -> Result {
    let manager = dirs.0.file_name().is_some_and(|n| n == MANAGER_CONFIG);
    let from = if manager { dirs.0.with_file_name("config") } else { dirs.0.clone() };
    let all = [
        write_workspace(workspace, servers),
        write_config(&dirs.0, &from, &rules_now(servers, manager)),
        write_disabled(&dirs.1, workspace, &user_servers(&dirs.2), servers),
    ];
    if manager { all.into_iter().collect() } else { Ok(()) }
}

/// Prepares config/workspace and builds the `cursor-agent` command for one message.
#[allow(clippy::too_many_arguments)]
pub fn command(exe: &Path, workspace: &Path, servers: &Value, session: Option<&str>, model: Option<&str>, project: Option<&str>, kit: &Path, dirs: &Folders) -> Result<Command> {
    prepare(workspace, servers, dirs)?;
    let mut cmd = Command::new(exe);
    cmd.args(args(workspace, kit, project, session, model));
    set_folders(&mut cmd, dirs);
    cmd.current_dir(workspace);
    Ok(cmd)
}

/// Builds a tool-free sandboxed `cursor-agent` run with a temporary `CURSOR_CONFIG_DIR` cleaned up on drop.
#[cfg(test)]
pub fn aside_command(exe: &Path, workspace: &Path, model: Option<&str>) -> (Command, paths::Passing) {
    aside_command_for(exe, workspace, model, None)
}

pub fn aside_command_for(exe: &Path, workspace: &Path, model: Option<&str>, profile: Option<&Path>) -> (Command, paths::Passing) {
    let dirs = folders_for(profile);
    let aside = paths::Passing(store().join("asides").join(paths::random_hex(6)));
    let _ = write_workspace(workspace, &json!({}));
    let _ = write_disabled(&dirs.1, workspace, &user_servers(&dirs.2), &json!({}));
    let cfg = build_config(&dirs.0.join("cli-config.json"), &aside_permissions(), false, "enabled");
    let _ = atomic_write_json_pretty(&aside.0.join("cli-config.json"), &cfg, false);
    copy_sign_in(&dirs.0, &aside.0);
    let mut cmd = Command::new(exe);
    cmd.args(["-p", "--output-format", "stream-json", "--trust", "--workspace"]).arg(workspace);
    if let Some(m) = model.nonempty() {
        cmd.args(["--model", m]);
    }
    cmd.args(["--sandbox", "enabled"]);
    set_folders(&mut cmd, &dirs);
    cmd.env("CURSOR_CONFIG_DIR", &aside.0).current_dir(workspace);
    (cmd, aside)
}

fn aside_permissions() -> Value {
    json!({"allow": [], "deny": ["Read(**)", "Read(/**)", "Write(**)", "Write(/**)", "Shell(*)", "WebFetch(*)", "Mcp(*:*)"]})
}

/// Cursor's `(config_dir, data_dir, home)` folders for launch-key invalidation.
pub type Folders = (PathBuf, PathBuf, PathBuf);

/// The rules are in a file of the config folder, which every chat on an account shares. So a project's managers have one of
/// their own beside it (`manager::lock`). Their conversations are kept in it too.
const MANAGER_CONFIG: &str = "config-manager";
fn for_manager(config: &Path) -> PathBuf { config.with_file_name(MANAGER_CONFIG) }
pub fn manager_folders(dirs: Folders) -> Folders { (for_manager(&dirs.0), dirs.1, dirs.2) }
/// The config folder that has a conversation, the usual one when none has.
pub fn config_with(session: &str) -> PathBuf {
    Some(for_manager(&config_dir())).filter(|d| chat_saved_in(d, session)).unwrap_or_else(config_dir)
}

pub fn folders_for(profile: Option<&Path>) -> Folders {
    match profile {
        Some(dir) => (dir.join("config"), dir.join("data"), cursor_home()),
        None => (config_dir(), data_dir(), cursor_home()),
    }
}

/// Standing instructions tailored for Cursor's workspace and allowlist rules.
pub fn instructions(project: Option<&str>, allowed: &[String]) -> String {
    let game = match project.nonempty() {
        Some(p) => format!(" The project's folder is added to your workspace: read and write the project's files (PROJECT.md included) by their full paths under {p}."),
        None => String::new(),
    };
    let programs = if allowed.is_empty() { "none yet".to_string() } else { allowed.join(", ") };
    include_str!("text/cursor.txt").replace("{game}", &game).replace("{programs}", &programs)
}

fn err_text(e: &Value, primary: &str, fallback: &str) -> String {
    [e[primary].as_str(), e["error"].str("message"), e.str("error")]
        .into_iter().flatten().find(|s| !s.trim().is_empty()).unwrap_or(fallback).to_string()
}

fn step(e: &Value) -> Option<(&str, &Value)> {
    e["tool_call"].as_object()?.iter().find(|(k, _)| k.ends_with("ToolCall")).map(|(k, v)| (k.as_str(), v))
}

/// Reads one Cursor per-message turn's stream-json events.
#[derive(Default)]
pub struct Turn {
    model: Option<String>,
    said_something: bool,
    thought_buf: String,
    shown: HashSet<String>,
}

impl Turn {
    pub fn feed(&mut self, e: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        match e.text("type") {
            "system" if e["subtype"] == "init" => {
                if let Some(id) = e.str("session_id").nonempty() {
                    out.push(Out::Conversation(id.to_string()));
                }
                let model = e.filled("model").unwrap_or("Auto");
                if !crate::pricing::is_placeholder_model(model) {
                    self.model = Some(model.to_string());
                }
                out.push(Out::Model(if model.eq_ignore_ascii_case("auto") { "Cursor (Auto)".to_string() } else { model.to_string() }));
            }
            "thinking" => {
                if e["subtype"] == "completed" {
                    let done = if !self.thought_buf.trim().is_empty() { mem::take(&mut self.thought_buf) } else { e.text("text").to_string() };
                    if !done.trim().is_empty() {
                        out.push(Out::Thinking(done.trim_end().to_string()));
                    }
                } else if let Some(piece) = e.str("text").nonempty() {
                    self.thought_buf.push_str(piece);
                    out.push(Out::ThinkingDelta(piece.to_string()));
                }
            }
            "assistant" => {
                if let Some(model) = e["message"].str("model").or_else(|| e.str("model")).nonempty() {
                    if !crate::pricing::is_placeholder_model(model) {
                        self.model = Some(model.to_string());
                    }
                    out.push(Out::Model(model.into()));
                }
                for b in e["message"].items("content") {
                    match b.text("type") {
                        "thinking" => {
                            if let Some(t) = b.str("thinking").or_else(|| b.str("text")).nonblank() {
                                self.thought_buf.clear();
                                out.push(Out::Thinking(t.trim_end().to_string()));
                            }
                        }
                        "text" => {
                            if let Some(t) = b.str("text").nonblank() {
                                flush_thought(&mut self.thought_buf, &mut out);
                                self.said_something = true;
                                out.push(Out::Text(t.trim_end().to_string()));
                            }
                        }
                        _ => {}
                    }
                }
            }
            "tool_call" => {
                flush_thought(&mut self.thought_buf, &mut out);
                let Some((kind, body)) = step(e) else { return out };
                let id = e.str("call_id").nonempty().or(body.str("toolCallId")).or(e["tool_call"].str("toolCallId")).unwrap_or("").to_string();
                let args = &body["args"];
                let name = match kind {
                    "getMcpToolsToolCall" | "updateTodosToolCall" | "readTodosToolCall" | "readLintsToolCall" | "createPlanToolCall" | "createGoalToolCall" | "updateGoalToolCall" | "awaitToolCall" | "partialToolCall" => None,
                    "mcpToolCall" => {
                        let server = args.str("serverIdentifier").or(args.str("providerIdentifier")).unwrap_or("");
                        let tool = args.str("toolName").unwrap_or("a tool");
                        Some(if server.is_empty() { tool.to_string() } else { format!("mcp__{server}__{tool}") })
                    }
                    "shellToolCall" | "writeShellStdinToolCall" => Some("run_command".into()),
                    "editToolCall" => Some("Edit".into()),
                    "writeToolCall" => Some("Write".into()),
                    "readToolCall" => Some("Read".into()),
                    "deleteToolCall" => Some("Delete".into()),
                    "globToolCall" => Some("Glob".into()),
                    "grepToolCall" | "semSearchToolCall" => Some("Grep".into()),
                    "lsToolCall" => Some("list_dir".into()),
                    "webSearchToolCall" => Some("WebSearch".into()),
                    "webFetchToolCall" => Some("WebFetch".into()),
                    "taskToolCall" => Some("Task".into()),
                    other => Some(other.trim_end_matches("ToolCall").to_string()),
                };
                let first = if id.is_empty() { e["subtype"] != "completed" } else { self.shown.insert(id) };
                if let Some(name) = name.filter(|_| first) {
                    let tool_args = if kind == "mcpToolCall" {
                        Some(args["args"].clone())
                    } else {
                        args.as_object().is_some_and(|o| !o.is_empty()).then(|| args.clone())
                    };
                    push_tool_out(&mut out, name, tool_args);
                }
                if e["subtype"] != "completed" {
                    return out;
                }
                let result = &body["result"];
                match kind {
                    "mcpToolCall" if is_picture_tool(args.text("toolName")) => {
                        let pictures: Vec<String> = result["success"].items("content").filter_map(|c| c["image"].str("data")).nonempty().take(4).owned().collect();
                        if !pictures.is_empty() {
                            out.push(Out::Encoded(pictures));
                        }
                    }
                    _ => {}
                }
            }
            "result" => {
                flush_thought(&mut self.thought_buf, &mut out);
                out.push(Out::Usage(crate::usage::Turn::from_cursor(&e["usage"]).with_model(self.model.clone())));
                let failed = e["is_error"] == true || e.str("subtype").is_some_and(|s| s != "success");
                if !failed && !self.said_something
                    && let Some(text) = e.str("result").nonblank()
                {
                    out.push(Out::Text(text.trim_end().to_string()));
                }
                if failed {
                    out.push(Out::Failed(err_text(e, "result", "Cursor stopped with an error.")));
                }
                out.push(Out::Finished);
            }
            "error" => {
                let msg = err_text(e, "message", "Cursor reported an error.");
                out.push(if quota_reached(&msg) { Out::Failed(msg) } else { Out::Error(msg) });
            }
            _ => {}
        }
        out
    }
}

/// Only explicit plan exhaustion warrants resending work to a different account.
/// ACP also uses a generic refusal stop for non-quota refusals.
pub fn quota_reached(message: &str) -> bool {
    let low = message.to_ascii_lowercase();
    if ["or it would not answer", "rate limit", "rate_limit", "disk quota", "storage quota", "spending limit", "spend limit"]
        .iter().any(|s| low.contains(s))
    {
        return false;
    }
    ["usage limit", "usage_limit", "quota", "premium requests", "fast requests"].iter().any(|s| low.contains(s))
        && ["hit", "reached", "exceeded", "exhausted", "used up", "out of", "run out"].iter().any(|s| low.contains(s))
}

pub fn quota_line(stderr: &str) -> Option<String> {
    stderr.lines().map(str::trim).find(|line| quota_reached(line)).owned()
}

/// Plain-language explanation for recognized Cursor startup stderr.
pub fn explain(stderr: &str, got_result: bool) -> Option<String> {
    if got_result {
        return None;
    }
    let low = stderr.to_lowercase();
    if ["authentication required", "not logged in", "agent login", "unauthorized"].iter().any(|k| low.contains(k)) {
        return Some(SIGNED_OUT.to_string());
    }
    if low.contains("cannot use this model") {
        return Some("Cursor does not offer the chosen model to this account. Pick another model in the message box (Auto always works), then send your message again.".to_string());
    }
    if ["usage limit", "rate limit", "quota"].iter().any(|k| low.contains(k)) {
        let line = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        return Some(format!("Cursor refused the turn: {line}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On each system, whichever this runs on.
    #[test]
    fn two_cursor_accounts_never_share_a_sign_in_and_the_users_own_is_left_alone() {
        for (system, var, file) in [("linux", "XDG_CONFIG_HOME", "config/xdg/cursor/auth.json"), ("macos", "HOME", "config/home/.cursor/auth.json"), ("windows", "APPDATA", "config/appdata/Cursor/auth.json")] {
            let signed = |name: &str| {
                let (mut cmd, account) = (Command::new("cursor-agent"), paths::test_dir(&format!("cursor-two-{system}-{name}")));
                own_sign_in(&mut cmd, &account, system);
                let at = |k: &str| cmd.get_envs().find(|(n, _)| *n == k).and_then(|(_, v)| v).map(PathBuf::from);
                assert_eq!(at("AGENT_CLI_CREDENTIAL_STORE"), Some("file".into()), "{system}");
                let it = at(var).unwrap().join(sign_in_place(system).2).join("auth.json");
                assert_eq!(it, account.join(file), "{system}");
                // (with the account's folder, and so out of a chat's reach and gone with the account)
                assert!(it.starts_with(account.join("config")) && !it.parent().unwrap().exists(), "{system}: nothing of the user's own is in its place");
                it
            };
            assert_ne!(signed("a"), signed("b"), "{system}");
        }
        let mut own = Command::new("cursor-agent");
        environment(&mut own);
        assert!(!own.get_envs().any(|(k, _)| k == "AGENT_CLI_CREDENTIAL_STORE" || k == "APPDATA" || k == "XDG_CONFIG_HOME"));
    }

    #[test]
    fn an_added_cursor_account_is_used_for_signin_and_streaming() {
        let profile = paths::test_dir("cursor-extra");
        let ws = paths::test_dir("cursor-extra-chat");
        let exe = Path::new("cursor-agent");
        let dirs = folders_for(Some(&profile));
        assert_ne!(dirs, folders_for(None));
        let mut signin = Command::new(exe);
        profile_env(&mut signin, &profile);
        let stream = command(exe, &ws, &json!({}), None, Some("auto"), None, &ws, &dirs).unwrap();
        for cmd in [signin, stream] {
            let path = |name: &str| cmd.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| v).map(PathBuf::from);
            assert_eq!(path("CURSOR_CONFIG_DIR"), Some(profile.join("config")));
            assert_eq!(path("CURSOR_DATA_DIR"), Some(profile.join("data")));
            assert!(cmd.get_envs().any(|(k, v)| k == "CURSOR_API_KEY" && v.is_none()));
            let (var, folder, _) = sign_in_place(env::consts::OS);
            assert_eq!(path(var), Some(profile.join("config").join(folder)), "its sign-in is not the one of the user's own account");
            assert_eq!(path("AGENT_CLI_CREDENTIAL_STORE"), Some("file".into()), "nor one that all accounts share");
        }
        assert!(dirs.0.join("cli-config.json").is_file());
        assert!(dirs.1.join("projects").join(project_slug(&ws)).join("mcp-disabled.json").is_file());
        let saved = dirs.0.join("acp-sessions/cursor-extra-session");
        fs::create_dir_all(&saved).unwrap();
        fs::write(saved.join("store.db"), []).unwrap();
        assert!(chat_saved_for("cursor-extra-session", Some(&profile)));
        assert!(!chat_saved_for("cursor-extra-session", None));
        let (aside_cmd, aside) = aside_command_for(exe, &ws, Some("auto"), Some(&profile));
        let aside_path = |name: &str| aside_cmd.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| v).map(PathBuf::from);
        assert_eq!(aside_path("CURSOR_CONFIG_DIR"), Some(aside.0.clone()), "aside keeps sandboxed config dir");
        assert_eq!(aside_path("CURSOR_DATA_DIR"), Some(profile.join("data")), "aside uses added profile data dir");
        assert!(aside_cmd.get_envs().any(|(k, v)| k == "CURSOR_API_KEY" && v.is_none()), "aside strips ambient api key");
    }

    #[test]
    fn cursor_quota_errors_fail_the_turn_but_rate_limits_and_refusals_do_not_roll() {
        let e = json!({"type":"error","error":{"message":"You’ve reached your monthly usage limit."}});
        assert!(matches!(&Turn::default().feed(&e)[..], [Out::Failed(m)] if quota_reached(m)));
        let result = json!({"type":"result","subtype":"error","result":"","error":{"message":"Cursor: quota exceeded"}});
        assert!(Turn::default().feed(&result).iter().any(|o| matches!(o, Out::Failed(m) if quota_reached(m))));
        assert_eq!(quota_line("warning\nCursor: quota exceeded\n"), Some("Cursor: quota exceeded".into()));
        for text in ["429 rate limit", "Cursor refused this message: its usage limit was reached, or it would not answer.", "cannot use this model", "disk quota exceeded"] {
            assert!(!quota_reached(text), "{text}");
        }
    }

    #[test]
    fn a_run_without_tools_has_a_settings_folder_of_its_own_and_never_writes_the_apps() {
        let cfg = config_dir();
        fs::create_dir_all(&cfg).unwrap();
        let before = r#"{"version": 1, "authInfo": {"x": 1}, "permissions": {"allow": ["Mcp(rbxkit:*)", "Shell(git)"]}}"#;
        fs::write(cfg.join("cli-config.json"), before).unwrap();
        let ws = paths::test_dir("cursor-aside-ws");
        let (cmd, aside) = aside_command(Path::new("/bin/cursor-agent"), &ws, Some("auto"));
        assert_eq!(fs::read_to_string(cfg.join("cli-config.json")).unwrap(), before, "the app's settings, which every chat reads, are as they were");
        let own = cmd.get_envs().find(|(k, _)| *k == "CURSOR_CONFIG_DIR").and_then(|(_, v)| v).map(PathBuf::from).unwrap();
        assert_ne!(own, cfg);
        let written: Value = serde_json::from_str(&fs::read_to_string(own.join("cli-config.json")).unwrap()).unwrap();
        assert_eq!(written["permissions"]["allow"], json!([]));
        for rule in ["Read(**)", "Write(**)", "Shell(*)", "WebFetch(*)", "Mcp(*:*)"] {
            assert!(written["permissions"]["deny"].as_array().unwrap().iter().any(|r| r == rule), "{rule}");
        }
        assert_eq!((written["autoAcceptWebSearch"].clone(), written["sandbox"]["mode"].clone(), written["authInfo"].clone()), (json!(false), json!("enabled"), json!({"x": 1})));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert!(!args.iter().any(|a| a == "--approve-mcps" || a == "--add-dir" || a == "--force"), "{args:?}");
        drop(aside);
        assert!(!own.exists(), "removed with the run");
    }

    /// Real lines from cursor-agent 2026.11.22 (long texts and picture data shortened).
    const INIT: &str = r#"{"type":"system","subtype":"init","apiKeySource":"login","cwd":"/tmp/ws","session_id":"ff455855-e83e-4480-9d3c-b80cfc773520","model":"Auto","permissionMode":"default"}"#;
    const THINKING: &str = r#"{"type":"thinking","subtype":"delta","text":" user just said \"hi\" - a simple greeting.","session_id":"00000000-0000-0000-0000-000000000000","timestamp_ms":1795343926523}"#;
    const SAY: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"I'll call `rbx_vault` and run that shell echo in parallel, then reply in one short sentence."}]},"session_id":"ff455855-e83e-4480-9d3c-b80cfc773520","model_call_id":"5b0de173-4928-4e3c-8731-d934db95979d-0-xwld","timestamp_ms":1795343700410}"#;
    const DESCRIBE: &str = r#"{"type":"tool_call","subtype":"started","call_id":"call-a6c2-0\nfc_4796_0","tool_call":{"getMcpToolsToolCall":{"args":{"server":"rbxkit","toolName":"rbx_vault","toolCallId":"call-a6c2-0\nfc_4796_0"}},"hookAdditionalContexts":[],"toolCallId":"call-a6c2-0\nfc_4796_0","startedAtMs":"1795343700390"},"model_call_id":"5b0d-0-xwld","session_id":"ff455855-e83e-4480-9d3c-b80cfc773520","timestamp_ms":1795343700411}"#;
    const MCP_START: &str = r#"{"type":"tool_call","subtype":"started","call_id":"call-4ff8-2\nfc_80cf_0","tool_call":{"mcpToolCall":{"args":{"name":"rbxkit-rbx_vault","args":{"action":"search","query":"datastore retry","k":1},"toolCallId":"call-4ff8-2\nfc_80cf_0","providerIdentifier":"rbxkit","toolName":"rbx_vault","smartModeApprovalOnly":false,"skipApproval":false,"serverIdentifier":"rbxkit","symbolicPathArguments":[],"argumentsRepaired":false,"refuseSavedSecrets":false},"description":"Search vault for datastore retry guidance"},"hookAdditionalContexts":[],"toolCallId":"call-4ff8-2\nfc_80cf_0","startedAtMs":"1795343702340"},"session_id":"ff455855-e83e-4480-9d3c-b80cfc773520"}"#;
    const MCP_DONE: &str = r#"{"type":"tool_call","subtype":"completed","call_id":"call-4ff8-2\nfc_80cf_0","tool_call":{"mcpToolCall":{"args":{"name":"rbxkit-rbx_vault","args":{"action":"search","query":"datastore retry","k":1},"providerIdentifier":"rbxkit","toolName":"rbx_vault","serverIdentifier":"rbxkit"},"result":{"success":{"content":[{"text":{"text":"Results for \"datastore retry\" (vault, guides, team, yours):\n1. [vault] Error Handling and Retries  (note, 16 KB)"}}],"isError":false}}}},"session_id":"ff455855-e83e-4480-9d3c-b80cfc773520"}"#;
    const PICTURES: &str = r#"{"type":"tool_call","subtype":"completed","call_id":"call-7fa2-15\nfc_27a3_0","tool_call":{"mcpToolCall":{"args":{"name":"rbxkit-rbx_texture","args":{"no_preview":true,"folder":"exp2","code":"x, y = rbx.tex_coords(64)"},"providerIdentifier":"rbxkit","toolName":"rbx_texture","serverIdentifier":"rbxkit"},"result":{"success":{"content":[{"text":{"text":"{\n \"look_at\": \"/tmp/work/vfx/exp2/_check.png\"\n}"}},{"image":{"data":"iVBORw0KGgoAAAANSUhEUgAAAYAAAAGWCAIAAAD+","mimeType":"image/png"}},{"image":{"data":"iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAYAAACq","mimeType":"image/png"}}],"isError":false,"systemReminders":[]}},"description":"Draw 64x64 soft glow"},"hookAdditionalContexts":[],"toolCallId":"call-7fa2-15\nfc_27a3_0"},"session_id":"ff455855"}"#;
    const SHELL_REFUSED: &str = r#"{"type":"tool_call","subtype":"completed","call_id":"call-4ff8-3\nfc_80cf_1","tool_call":{"shellToolCall":{"args":{"command":"echo hello-from-shell","workingDirectory":"","timeout":30000,"simpleCommands":["echo"]},"result":{"rejected":{"command":"echo hello-from-shell","workingDirectory":"/tmp/ws","reason":"","isReadonly":false}}}},"session_id":"ff455855"}"#;
    const EDIT_DENIED: &str = r#"{"type":"tool_call","subtype":"completed","call_id":"call-e","tool_call":{"editToolCall":{"args":{"path":"/tmp/outside/denied/e.txt","streamContent":"e"},"result":{"writePermissionDenied":{"path":"/tmp/outside/denied/e.txt","error":"Write permission denied: /tmp/outside/denied/e.txt: Blocked by permissions configuration","isReadonly":false}}}},"session_id":"ff455855"}"#;
    const RESULT: &str = r#"{"type":"result","subtype":"success","duration_ms":11395,"duration_api_ms":11395,"is_error":false,"result":"I'll call `rbx_vault` and run that shell echo in parallel, then reply in one short sentence.Called `rbx_vault`.","session_id":"ff455855-e83e-4480-9d3c-b80cfc773520","request_id":"5b0de173-4928-4e3c-8731-d934db95979d","usage":{"inputTokens":13200,"outputTokens":428,"cacheReadTokens":51840,"cacheWriteTokens":0,"reasoningTokens":199}}"#;

    fn feed(t: &mut Turn, line: &str) -> Vec<Out> {
        t.feed(&serde_json::from_str(line).unwrap())
    }

    #[test]
    fn a_turn_reads_like_the_chat_shows_it() {
        let mut t = Turn::default();
        let init = feed(&mut t, INIT);
        assert!(matches!(&init[0], Out::Conversation(id) if id == "ff455855-e83e-4480-9d3c-b80cfc773520"));
        assert!(matches!(&init[1], Out::Model(m) if m == "Cursor (Auto)"));
        let think_out = feed(&mut t, THINKING);
        assert!(matches!(&think_out[..], [Out::ThinkingDelta(s)] if s.contains("simple greeting")));
        let say_out = feed(&mut t, SAY);
        assert!(matches!(&say_out[0], Out::Thinking(_)));
        assert!(matches!(&say_out[1], Out::Text(s) if s.starts_with("I'll call")));
        assert!(feed(&mut t, DESCRIBE).is_empty(), "reading a tool's description is housekeeping");
        let start = feed(&mut t, MCP_START);
        assert!(matches!(&start[..], [Out::ToolArgs(n, a)] if n == "mcp__rbxkit__rbx_vault" && a["action"] == "search"), "a server's tool comes with what it was asked");
        assert!(feed(&mut t, MCP_DONE).is_empty(), "announced once; a text result has no pictures");
        let end = feed(&mut t, RESULT);
        let Out::Usage(u) = &end[0] else { panic!("usage first") };
        assert_eq!((u.input, u.output, u.cache_read, u.cache_write), (13200, 428, 51840, 0));
        assert!(!end.iter().any(|o| matches!(o, Out::Text(_))), "the result repeats what was already shown");
        assert!(!end.iter().any(|o| matches!(o, Out::Failed(_))));
        assert!(matches!(end.last(), Some(Out::Finished)));
    }

    #[test]
    fn pictures_from_our_tools_are_shown() {
        let mut t = Turn::default();
        let out = feed(&mut t, PICTURES);
        assert!(matches!(&out[0], Out::ToolArgs(n, _) if n == "mcp__rbxkit__rbx_texture"));
        let Some(Out::Encoded(p)) = out.get(1) else { panic!("pictures expected") };
        assert_eq!(p.len(), 2);
        assert!(p[0].starts_with("iVBORw0KGgo"));
        // another server's pictures are not ours to show
        let other = PICTURES.replace("rbx_texture", "draw_thing");
        assert!(!feed(&mut Turn::default(), &other).iter().any(|o| matches!(o, Out::Encoded(_))));
    }

    #[test]
    fn a_refused_step_is_named_and_asks_the_user_nothing() {
        let mut t = Turn::default();
        let out = feed(&mut t, SHELL_REFUSED);
        assert!(matches!(&out[..], [Out::Tool(n) | Out::ToolArgs(n, _)] if n == "run_command"));
        assert!(feed(&mut t, &SHELL_REFUSED.replace("call-4ff8-3", "call-again")).len() == 1);
        assert!(feed(&mut t, EDIT_DENIED).iter().all(|o| matches!(o, Out::Tool(n) | Out::ToolArgs(n, _) if n == "Edit")));
        assert!(matches!(&feed(&mut t, RESULT)[..], [.., Out::Finished]));
    }

    #[test]
    fn a_failed_result_counts_as_failed_and_an_unsaid_result_is_shown() {
        let failed = r#"{"type":"result","subtype":"error","is_error":true,"result":"You have hit your usage limit.","session_id":"s","usage":{}}"#;
        let out = feed(&mut Turn::default(), failed);
        assert!(out.iter().any(|o| matches!(o, Out::Failed(m) if m.contains("usage limit"))));
        assert!(!out.iter().any(|o| matches!(o, Out::Text(_))));
        let out = feed(&mut Turn::default(), RESULT);
        assert!(out.iter().any(|o| matches!(o, Out::Text(m) if m.ends_with("Called `rbx_vault`."))), "nothing was said, so the result is");
    }

    #[test]
    fn the_model_list_reads_from_its_lines() {
        let text = "Available models\n\nauto - Auto (current, default)\ngpt-5.3-codex-low - Codex 5.3 Low\nclaude-opus-5-5-high - Claude Opus 5.5 High\nnot a model line\n - nameless\n";
        let list = parse_models(text);
        assert_eq!(list[0], ("auto".to_string(), "Auto".to_string()));
        assert_eq!(list[1], ("gpt-5.3-codex-low".to_string(), "Codex 5.3 Low".to_string()));
        assert_eq!(list.len(), 3);
        assert_eq!(default_of(&list).as_deref(), Some("auto"));
        assert_eq!(default_of(&[]).as_deref(), Some("auto"), "Auto before the list arrives");
        assert_eq!(default_of(&list[1..]).as_deref(), Some("gpt-5.3-codex-low"));
    }

    #[test]
    fn the_command_line_carries_the_folders_model_and_session() {
        let a = args(Path::new("/w/cursor/chats/c1"), Path::new("/kit"), Some("/games/Odd One In é"), Some("abc"), Some("auto"));
        let s = a.join(" ");
        assert!(s.starts_with("-p --output-format stream-json --trust --approve-mcps --workspace /w/cursor/chats/c1"));
        assert!(s.contains("--add-dir /kit --add-dir /games/Odd One In é --model auto --resume abc"));
        assert!(!a.contains(&"--force".to_string()));
        let bare = args(Path::new("/w"), Path::new("/kit"), None, None, None);
        assert_eq!(bare.iter().filter(|x| *x == "--add-dir").count(), 1, "no game, only the kit");
        assert!(!bare.contains(&"--resume".to_string()) && !bare.contains(&"--model".to_string()));
        assert!(!bare.contains(&"--force".to_string()), "the allow list is kept");
        assert_eq!(bare[bare.len() - 2..], ["--sandbox", "enabled"], "other commands run in Cursor's sandbox");
    }

    #[test]
    fn other_steps_are_named_and_its_bookkeeping_is_hidden() {
        let step = |kind: &str, id: &str| format!(r#"{{"type":"tool_call","subtype":"started","call_id":"{id}","tool_call":{{"{kind}":{{"args":{{}}}}}}}}"#);
        let mut t = Turn::default();
        for (kind, name) in [("globToolCall", "Glob"), ("grepToolCall", "Grep"), ("lsToolCall", "list_dir"), ("deleteToolCall", "Delete"), ("webSearchToolCall", "WebSearch")] {
            assert!(matches!(&feed(&mut t, &step(kind, kind))[..], [Out::Tool(n)] if n == name), "{kind}");
        }
        for kind in ["updateTodosToolCall", "readTodosToolCall", "readLintsToolCall", "createPlanToolCall"] {
            assert!(feed(&mut t, &step(kind, kind)).is_empty(), "{kind}");
        }
        // no call_id: the id inside the step is used, so a step is still announced once
        let inner = r#"{"type":"tool_call","subtype":"started","tool_call":{"readToolCall":{"args":{}},"toolCallId":"r1"}}"#;
        assert_eq!(feed(&mut t, inner).len(), 1);
        assert!(feed(&mut t, &inner.replace("started", "completed")).is_empty());
        let err = feed(&mut t, r#"{"type":"error","message":"Connection lost"}"#);
        assert!(matches!(&err[..], [Out::Error(m)] if m == "Connection lost"), "shown, not a failed turn by itself");
        // a step with no id anywhere: announced when it starts, not again when it completes
        let bare = r#"{"type":"tool_call","subtype":"started","tool_call":{"globToolCall":{"args":{}}}}"#;
        assert_eq!(feed(&mut t, bare).len(), 1);
        assert!(feed(&mut t, &bare.replace("started", "completed")).is_empty());
    }

    #[test]
    fn the_users_own_servers_are_disabled_for_the_chat() {
        assert_eq!(project_slug(Path::new("/no/such/Fridae Studios/work/cursor/chats/c1")), "no-such-Fridae-Studios-work-cursor-chats-c1");
        let ws = paths::test_dir("cursor-disabled");
        let _ = write_disabled(&data_dir(), &ws, &["github".into(), "rbxkit".into()], &json!({"rbxkit": {}}));
        let file = data_dir().join("projects").join(project_slug(&ws)).join("mcp-disabled.json");
        let names: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(names, json!(["github"]), "ours stay on");
    }

    #[test]
    fn a_model_the_list_lacks_falls_back_to_the_default() {
        let list = vec![("auto".to_string(), "Auto".to_string()), ("gpt-5.3".to_string(), "GPT".to_string())];
        assert_eq!(pick_from(&list, Some("gpt-5.3")).as_deref(), Some("gpt-5.3"));
        assert_eq!(pick_from(&list, Some("gone-model")).as_deref(), Some("auto"));
        assert_eq!(pick_from(&list, None).as_deref(), Some("auto"));
        assert_eq!(pick_from(&[], Some("gpt-5.3")).as_deref(), Some("gpt-5.3"), "before the list arrives, Cursor itself checks");
        assert_ne!(pick_from(&[], Some("--yolo")).as_deref(), Some("--yolo"), "never an option on the command line");
    }

    #[test]
    fn a_saved_chat_is_found_by_its_id() {
        let cfg = crate::paths::test_dir("cursor-saved");
        let _ = fs::remove_dir_all(&cfg);
        fs::create_dir_all(cfg.join("chats").join("hash1").join("abc-123")).unwrap();
        assert!(chat_saved_in(&cfg, "abc-123"));
        assert!(!chat_saved_in(&cfg, "gone"));
        assert!(!chat_saved_in(&cfg, ""));
        assert!(!chat_saved_in(&cfg, "../hash1"));
        assert!(!chat_saved_in(&cfg, "..") && !chat_saved_in(&cfg, "."), "never the store's own folders");
        let _ = fs::remove_dir_all(&cfg);
    }

    #[test]
    fn the_users_cursor_servers_are_read_as_cursor_reads_them() {
        let text = "{\n  // mine\n  \"mcpServers\": {\n    \"notion\": {\"url\": \"https://x.example/a//b\"}, /* off */\n    \"git\": {\"command\": \"g\",},\n  },\n}";
        let mut names = server_names(text);
        names.sort();
        assert_eq!(names, ["git", "notion"]);
        assert!(server_names("not json").is_empty());
        // a trailing comma with a comment after it, before the closing bracket
        let text = "{\"mcpServers\": {\"notion\": {\"url\": \"u\"}, // off for now\n  /* and this */ }, }";
        assert_eq!(server_names(text), ["notion"]);
    }

    #[test]
    fn cursor_may_not_read_where_a_sign_in_or_a_key_is_kept() {
        let mut p = permissions(&json!({}), &[], &[], &[]);
        deny_reads(&mut p, &[PathBuf::from("/s/Fridae Studios/github"), PathBuf::from("/kit/config.json")]);
        let deny: Vec<&str> = p["deny"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for r in ["Read(/s/Fridae Studios/github)", "Read(/s/Fridae Studios/github/**)", "Read(/kit/config.json)", "Read(/kit/config.json/**)"] {
            assert!(deny.contains(&r), "{r}: {deny:?}");
        }
        // the rules Cursor gets each turn carry every secret, the GitHub sign-in among them
        let now = rules_now(&json!({}), false);
        let deny: Vec<&str> = now["deny"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let github = as_pattern(&crate::github::folder());
        let priv_dir = as_pattern(&paths::private_dir());
        assert!(deny.contains(&format!("Read({github}/**)").as_str()), "{deny:?}");
        let hook = as_pattern(&paths::private_dir().join("server-hooks.json"));
        assert!(deny.contains(&format!("Read({priv_dir}/**)").as_str()) || deny.contains(&format!("Read({hook})").as_str()), "{deny:?}");
        assert!(deny.contains(&format!("Write({priv_dir}/**)").as_str()), "{deny:?}");
        assert!(paths::app_secrets().iter().all(|s| deny.contains(&format!("Read({})", as_pattern(s)).as_str())));
    }

    #[test]
    fn paths_with_glob_characters_still_match_themselves() {
        assert_eq!(as_pattern(Path::new("/Users/Ann [Work]/Lib*")), "/Users/Ann ?Work?/Lib?");
        let list = protected(Path::new("/h/{a}"));
        assert!(list.contains(&"/h/?a?/.*".to_string()), "every hidden name, the folder's own glob characters made ?");
        assert!(list.contains(&"/h/?a?/Library".to_string()));
        assert!(list.iter().any(|p| p.ends_with("processes.json")) && list.iter().any(|p| p.ends_with("agent-tools")), "the app's own files");
        let p = permissions(&json!({}), &[], &[], &list);
        assert!(p["deny"].as_array().unwrap().contains(&json!("Write(/h/?a?/.*)")));
    }

    #[test]
    fn permissions_allow_ours_and_deny_the_rest() {
        let servers = json!({"rbxkit": {"type": "stdio", "command": "py"}, "Roblox_Studio": {"type": "stdio", "command": "studio"}});
        let p = permissions(&servers, &["git".into()], &["rbxkit".into(), "notion".into(), "notion".into()], &["/w/cursor/config".to_string()]);
        let allow: Vec<&str> = p["allow"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let deny: Vec<&str> = p["deny"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(allow.contains(&"Mcp(rbxkit:*)") && allow.contains(&"Mcp(Roblox_Studio:*)") && allow.contains(&"Shell(git)"));
        assert_eq!(deny.iter().filter(|d| **d == "Mcp(notion:*)").count(), 1, "the user's own servers are denied once");
        assert!(!deny.contains(&"Mcp(rbxkit:*)"), "ours replaces theirs of the same name, so it is never denied");
        assert!(!deny.iter().any(|d| d.contains("studio")), "Studio is on: nothing named like it is denied");
        assert!(deny.contains(&"Write(**/.cursor/**)") && deny.contains(&"Write(/w/cursor/config/**)"));
        assert!(!allow.iter().any(|a| a.starts_with("Shell(*") || a.starts_with("Write")), "no blanket allow");
        assert!(allow.contains(&"WebFetch(*)"), "web pages, as Claude Code may fetch them");
        // every chat runs Full auto: the app's tools that run code are not denied
        assert!(!deny.iter().any(|d| d.starts_with("Mcp(rbxkit:rbx_")), "{deny:?}");
    }

    #[test]
    fn a_managers_rules_are_in_a_folder_of_its_own() {
        let root = paths::test_dir("cursor-manager");
        let _ = fs::remove_dir_all(&root);
        let dirs: Folders = (root.join("config"), root.join("data"), root.join("home"));
        fs::create_dir_all(&dirs.0).unwrap();
        fs::write(dirs.0.join("cli-config.json"), r#"{"version": 1, "authInfo": {"id": 7}}"#).unwrap();
        fs::write(dirs.0.join("auth.json"), "key").unwrap();
        let its = manager_folders(dirs.clone());
        assert_eq!((&its.0, &its.1), (&root.join("config-manager"), &dirs.1));
        let servers = json!({"rbxkit": {"command": "py"}, "fridae": {"command": "f"}});
        prepare(&root.join("ws"), &servers, &its).unwrap();
        let cfg = read_json_obj(&its.0.join("cli-config.json"));
        let texts = |k: &str| -> Vec<String> { cfg["permissions"][k].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect() };
        assert_eq!(texts("allow"), ["Mcp(fridae:*)", "Mcp(rbxkit:*)", "WebFetch(*)"], "not the programs the user allowed");
        for d in ["Shell(*)", "Write(**)", "Write(/**)"] { assert!(texts("deny").contains(&d.to_string()), "{d}"); }
        assert!(texts("deny").iter().any(|d| d.starts_with("Read(")), "nor a sign-in");
        assert_eq!((cfg["authInfo"]["id"].as_i64(), fs::read_to_string(its.0.join("auth.json")).unwrap().as_str()), (Some(7), "key"), "signed in as the account is");
        // the other chats' rules are as they were, and its conversation is found where it is
        assert!(read_json_obj(&dirs.0.join("cli-config.json")).get("permissions").is_none());
        prepare(&root.join("ws"), &servers, &dirs).unwrap();
        assert!(!read_json_obj(&dirs.0.join("cli-config.json"))["permissions"]["deny"].as_array().unwrap().contains(&json!("Shell(*)")));
        fs::create_dir_all(its.0.join("chats/w/s-m")).unwrap();
        assert!(chat_saved_for("s-m", Some(&root)) && !chat_saved_for("s-x", Some(&root)));
        // where its rules cannot be written it is not started; another chat goes on as before
        fs::write(root.join("file"), "").unwrap();
        for bad in [(root.join("file/config-manager"), dirs.1.clone(), dirs.2.clone()), (its.0.clone(), root.join("file/data"), dirs.2.clone())] {
            assert!(command(Path::new("/bin/cursor-agent"), &root.join("ws"), &servers, None, None, None, &root, &bad).is_err(), "{bad:?}");
        }
        assert!(command(Path::new("/bin/cursor-agent"), &root.join("file/ws"), &servers, None, None, None, &root, &its).is_err());
        assert!(command(Path::new("/bin/cursor-agent"), &root.join("file/ws"), &servers, None, None, None, &root, &dirs).is_ok());
        // on the user's own account a key in the environment still counts, as it does for the other chats
        let (mut own, mut added) = (Command::new("x"), Command::new("x"));
        set_folders(&mut own, &manager_folders(folders_for(None)));
        set_folders(&mut added, &its);
        let dropped = |c: &Command| c.get_envs().any(|(k, v)| k == "CURSOR_API_KEY" && v.is_none());
        assert!(dropped(&added));
        assert_eq!(dropped(&own), { let mut c = Command::new("x"); environment(&mut c); dropped(&c) });
    }

    #[test]
    fn no_studio_keeps_every_studio_server_away() {
        // FRIDAE_NO_STUDIO: the agent's servers have no Studio, and Cursor must not reach one set up elsewhere
        let servers = crate::agents::test_servers(true);
        assert!(servers.get("Roblox_Studio").is_none());
        let file = servers_file(&servers, &[]);
        assert_eq!(file["mcpServers"]["rbxkit"]["env"]["FRIDAE_NO_STUDIO"], "1");
        assert!(file["mcpServers"].get("Roblox_Studio").is_none());
        assert!(file["mcpServers"]["rbxkit"].get("type").is_none());
        let p = permissions(&servers, &[], &["Roblox_Studio".into()], &[]);
        let deny: Vec<&str> = p["deny"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(deny.contains(&"Mcp(Roblox_Studio:*)") && deny.contains(&"Mcp(*studio*:*)"), "Cursor matches server names in any case");
        assert!(!p["allow"].as_array().unwrap().iter().any(|a| a.as_str().unwrap().to_lowercase().contains("studio")));
    }

    #[test]
    fn files_are_written_in_the_apps_folders_only() {
        let dir = std::env::temp_dir().join("fridae-tests").join(format!("cursor-{}", std::process::id())).join("Odd é");
        let ws = dir.join("chats").join("c1");
        let _ = write_workspace(&ws, &json!({"rbxkit": {"type": "stdio", "command": "py", "args": ["mcp.py"], "env": {"RBXKIT_AGENT_ID": "c1"}}}));
        let file: Value = serde_json::from_str(&fs::read_to_string(ws.join(".cursor").join("mcp.json")).unwrap()).unwrap();
        assert_eq!(file["mcpServers"]["rbxkit"]["args"][0], "mcp.py");
        assert!(ws.join(".git").is_dir(), "the workspace is its own project top");
        let cfg = dir.join("config");
        fs::create_dir_all(&cfg).unwrap();
        fs::write(cfg.join("cli-config.json"), r#"{"version": 1, "model": {"modelId": "default"}, "sandbox": {"networkAccess": "x"}, "permissions": {"allow": ["Shell(*)"]}, "maxMode": true, "attribution": {}}"#).unwrap();
        write_config(&cfg, &cfg, &json!({"allow": ["Mcp(rbxkit:*)"], "deny": []})).unwrap();
        let back: Value = serde_json::from_str(&fs::read_to_string(cfg.join("cli-config.json")).unwrap()).unwrap();
        assert_eq!(back["permissions"]["allow"], json!(["Mcp(rbxkit:*)"]), "the app's permissions replace any others");
        assert_eq!(back["model"]["modelId"], "default", "what Cursor keeps there stays");
        assert_eq!(back["sandbox"], json!({"mode": "disabled"}), "nothing a turn wrote into the sandbox settings lasts");
        assert!(back.get("maxMode").is_none() && back.get("attribution").is_none(), "only what Cursor itself keeps is kept");
        assert_eq!(back["approvalMode"], "allowlist");
        assert_eq!(back["autoAcceptWebSearch"], true);
        assert_eq!(fs::read_dir(&cfg).unwrap().count(), 1, "no temporary file left behind");
        // the app's settings reach the servers (Cursor passes them only HOME and PATH); the entry's own values win
        let extra = [("RBXKIT_WORK".to_string(), "/scratch/work".to_string()), ("HOME".to_string(), "/scratch/home".to_string()), ("RBXKIT_AGENT_ID".to_string(), "x".to_string())];
        let pinned = servers_file(&json!({"rbxkit": {"command": "py", "env": {"RBXKIT_AGENT_ID": "c1"}}}), &extra);
        let env = &pinned["mcpServers"]["rbxkit"]["env"];
        assert_eq!((env["HOME"].as_str(), env["RBXKIT_WORK"].as_str(), env["RBXKIT_AGENT_ID"].as_str()), (Some("/scratch/home"), Some("/scratch/work"), Some("c1")));
        assert!(!PASSED.iter().any(|k| k.contains("KEY") || k.contains("TOKEN")), "no secrets go in the file");
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn stderr_is_explained() {
        let out = "Error: Authentication required. Please run 'agent login' first, or set CURSOR_API_KEY environment variable.";
        assert_eq!(explain(out, false).as_deref(), Some("Cursor is not signed in. Sign in, then send your message again."));
        assert!(explain(out, true).is_none(), "a turn that answered is not explained by stderr");
        assert!(explain("Cannot use this model: nonsense-model. Available models: auto, gpt-5.2", false).unwrap().contains("Auto always works"));
        assert!(explain("something else", false).is_none());
    }
}
