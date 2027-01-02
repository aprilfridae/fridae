//! Agent Client Protocol (ACP, JSON-RPC 2.0 over stdio, protocol v1) client for Gemini's kept-open process (`agy acp`).
//!
//! Handles initialize/session lifecycle, permission gating (`decide`), turn update translation (`Turn`), and cancellation.

use std::{path::Component, sync::Weak};

use crate::prelude::*;
use crate::{
    antigravity::{self, Out},
    live::{Line, Live, flush_thought, push_tool_out, push_unique, under_key},
    opencode, usage,
};

/// ACP protocol version supported by Fridae.
pub const PROTOCOL: u64 = 1;
/// Compaction slash command and fallback notice.
pub const COMPACT: &str = "/compact";
pub const NO_COMPACT: &str = "This AI can't compact its chat.";

const WRITERS: &[&str] = &["write_file"];
const READERS: &[&str] = &["read_file"];
const STOPPED_THERE: &str = "Gemini stopped there.";
const TOOLBOX_TIMEOUT_SECONDS: u64 = 3900;
const COMMANDS_WAIT: Duration = millis(if cfg!(test) { 300 } else { 3000 });
const RESUME_AGAIN: Duration = millis(if cfg!(test) { 150 } else { 1000 });
const GEMINI_RENEWED: &str = "Gemini could not find this chat's earlier conversation, so it started a new one, which was handed the chat so far as text (the user's messages and Gemini's replies, without tool steps).";
const LOST_CONVERSATION: &str = "Gemini could not find this chat's earlier conversation, so it started a new one and does not remember the chat so far. Tell it again what matters.";
// ------------------------------------------------------------------ the gate

/// Per-turn permission policy for ACP `session/request_permission` decisions.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub agent_id: String,
    pub servers: Vec<String>,
    pub workspace: PathBuf,
    pub protected: Vec<PathBuf>,
    pub hidden_in: Vec<PathBuf>,
    pub secrets: Vec<PathBuf>,
    pub agent_dir: PathBuf,
    pub images: bool,
    /// a project's manager's: it reads and uses our tools, and nothing else (`manager::lock`)
    pub manager: bool,
}

/// Gate verdict for one permission request: decision, chat outputs, and optional next-turn note.
pub struct Verdict {
    pub allow: bool,
    pub outs: Vec<Out>,
    pub note: Option<String>,
}

impl Verdict {
    fn allow() -> Self {
        Self { allow: true, outs: Vec::new(), note: None }
    }

    fn refuse(why: String) -> Self {
        let note = Some(format!("[Fridae refused a step of your last turn and the turn ended there: {why}]"));
        Self { allow: false, outs: vec![Out::Error(why)], note }
    }
}

/// Resolves `path` to an absolute real path (following existing symlinks and `..` when `base` is given).
fn resolve(path: &str, base: Option<&Path>) -> Option<PathBuf> {
    if path.contains('\0') || path.is_empty() { return None; }
    let path = match path.get(..7).filter(|p| p.eq_ignore_ascii_case("file://")).map(|_| &path[7..]) {
        Some(rest) if rest.contains('%') || !rest.starts_with('/') => return None,
        Some(rest) if drive_after_slash(rest) => &rest[1..],
        Some(rest) => rest,
        None => path,
    };
    let home_rest = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\").filter(|_| cfg!(windows)));
    let mut p = match home_rest {
        Some(rest) => paths::home_dir().join(rest),
        None if path == "~" => paths::home_dir(),
        None if path.starts_with('~') => return None,
        None => PathBuf::from(path),
    };
    if !p.is_absolute() { p = base?.join(p); }
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        base?;
        let mut flat = PathBuf::new();
        for c in p.components() {
            match c {
                Component::ParentDir => {
                    flat = paths::real_as_far_as_exists(&flat);
                    flat.pop();
                }
                other => flat.push(other),
            }
        }
        p = flat;
    }
    Some(paths::real_as_far_as_exists(&p))
}

fn drive_after_slash(rest: &str) -> bool {
    let b = rest.as_bytes();
    b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' && (b.len() == 3 || b[3] == b'/' || b[3] == b'\\')
}

fn inside(p: &Path, dir: &Path) -> bool {
    let dir = paths::real_as_far_as_exists(dir);
    if dir.as_os_str().is_empty() { return false; }
    if cfg!(windows) { under(&low(p), &low(&dir)) } else { p.starts_with(&dir) }
}

fn low(p: &Path) -> String { paths::compare_key(p) }
fn under(p: &str, q: &str) -> bool { under_key(p, q) }

/// Whether `p` is a protected place, lies in one or holds one.
fn never_written(p: &Path, rules: &Rules) -> bool {
    let lp = low(p);
    let places: Vec<String> = rules.protected.iter().map(|q| low(&paths::real_as_far_as_exists(q))).collect();
    if places.iter().any(|q| under(&lp, q) || under(q, &lp)) { return true; }
    rules.hidden_in.iter().any(|h| {
        let lh = low(&paths::real_as_far_as_exists(h));
        if lh.is_empty() { return false; }
        if under(&lh, &lp) { return true; }
        match Path::new(&lp).strip_prefix(&lh).ok().and_then(|rest| rest.components().next()) {
            Some(Component::Normal(first)) => first.to_string_lossy().starts_with('.') || first == "library",
            _ => false,
        }
    })
}

fn path_like(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/') || s.starts_with('~') || s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("file://")) || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
}

fn content_key(key: &str) -> bool {
    let k = key.to_lowercase();
    ["content", "text", "chunk", "code", "summary", "description", "instruction", "query", "pattern", "commandline"].iter().any(|w| k.contains(w))
}

fn path_key(key: &str) -> bool {
    let k = key.to_lowercase();
    if ["destination", "dest", "target", "source", "src", "from", "to"].iter().any(|w| k == *w || k.ends_with(&format!("_{w}"))) {
        return true;
    }
    ["Path", "Paths", "File", "Files", "Dir", "Directory", "Folder", "Uri", "Destination", "Target", "Source", "To", "From", "Dest", "Src"].iter().any(|w| {
        let l = w.to_lowercase();
        key.ends_with(w) || k == l || k.ends_with(&format!("_{l}"))
    })
}

fn named_paths(tool: &Value, base: Option<&Path>) -> Result<Vec<PathBuf>, ()> {
    let mut texts: Vec<String> = Vec::new();
    for l in tool.items("locations") {
        texts.push(l.str("path").ok_or(())?.to_string());
    }
    for c in tool.items("content").filter(|c| c["type"] == "diff") {
        texts.push(c.str("path").ok_or(())?.to_string());
    }
    fn walk(v: &Value, key: &str, depth: usize, out: &mut Vec<String>) -> Result<(), ()> {
        match v {
            Value::String(s) if path_key(key) => {
                if !s.is_empty() { out.push(s.clone()); }
            }
            Value::String(s) if !content_key(key) && path_like(s) => out.push(s.clone()),
            Value::Array(items) if depth < 4 => {
                for i in items {
                    walk(i, key, depth + 1, out)?;
                }
            }
            Value::Object(map) if depth < 4 => {
                for (k, v) in map {
                    walk(v, k, depth + 1, out)?;
                }
            }
            Value::Number(_) | Value::Bool(_) if path_key(key) => return Err(()),
            Value::Array(_) | Value::Object(_) => return Err(()),
            _ => {}
        }
        Ok(())
    }
    walk(&tool["rawInput"], "", 0, &mut texts)?;
    let mut out = Vec::new();
    for t in texts {
        if t.starts_with("http://") || t.starts_with("https://") {
            continue;
        }
        push_unique(&mut out, resolve(&t, base).ok_or(())?);
    }
    Ok(out)
}

fn shown(tool: &Value) -> String {
    let t = tool.str("title").nonblank().or(tool.str("name")).unwrap_or("something");
    opencode::visible(&clamp_chars(t, 120))
}

fn server_tool<'a>(name: &'a str, servers: &'a [String]) -> Option<(&'a str, &'a str)> {
    let rest = name.strip_prefix("mcp_")?;
    let mut by_len: Vec<&String> = servers.iter().collect();
    by_len.sort_by_key(|s| std::cmp::Reverse(s.len()));
    by_len
        .into_iter()
        .find_map(|s| rest.strip_prefix(s.as_str()).and_then(|t| t.strip_prefix('_')).nonempty().map(|t| (s.as_str(), t)))
        .filter(|(server, tool)| *server != "rbxkit" || tool.starts_with("rbx_"))
}

/// The tool server that `call_mcp_tool` goes to: how agy calls the tools it looks up first.
fn called_server<'a>(name: &str, raw: &'a Value) -> Option<&'a str> { raw.str("ServerName").filter(|_| name == "call_mcp_tool") }

/// Evaluates an ACP `session/request_permission` `toolCall` against `rules`.
pub fn decide(tool: &Value, rules: &Rules, session: &str) -> Verdict {
    let nope = |m: String| Verdict::refuse(format!("{m} {STOPPED_THERE}"));
    if !tool.is_object() || tool.str("toolCallId").is_none_or(str::is_empty) {
        return nope("Gemini asked to do something Fridae could not read, so it was refused.".into());
    }
    let (what, name, kind, raw) = (shown(tool), tool.text("name"), tool.text("kind"), &tool["rawInput"]);
    if !(raw.is_object() || raw.is_null()) {
        return nope(format!("Gemini asked to use \"{what}\" in a way Fridae could not read, so it was refused."));
    }
    if kind == "switch_mode" {
        return nope(format!("Gemini asked to change how it asks before its steps (\"{what}\"), which Fridae never lets it, so it was refused."));
    }
    if server_tool(name, &rules.servers).is_some() { return Verdict::allow(); }
    if (name == "generate_image" || (name == "invoke_subagent" && raw["TypeName"] == "image-generator")) && !rules.images {
        return nope("Gemini asked to generate an image, which you have switched off for agents in Setup, Images (\"Agents may generate images with Gemini\"), so it was refused.".into());
    }
    let writes = matches!(kind, "edit" | "delete" | "move") || WRITERS.contains(&name);
    let reads = !writes && (matches!(kind, "read" | "search") || READERS.contains(&name));
    let named = named_paths(tool, Some(&rules.workspace));
    let scratch = rules.agent_dir.join("brain").join(session);
    let own_scratch = |p: &Path| !session.is_empty() && session.is_plain("-") && inside(p, &scratch);
    let own = |p: &Path| !own_scratch(p) && never_written(p, rules);
    let secret = |p: &Path| {
        let lp = low(p);
        !own_scratch(p) && rules.secrets.iter().map(|q| low(&paths::real_as_far_as_exists(q))).any(|q| under(&lp, &q) || (kind == "search" && under(&q, &lp)))
    };
    if let Ok(found) = &named && let Some(p) = found.iter().find(|p| secret(p)) {
        return nope(format!("Gemini tried to use {}, where Fridae keeps a sign-in or a key, which no AI may read or change, so it was refused.", p.display()));
    }
    if rules.manager {
        let looks = reads || (!writes && kind == "fetch");
        return if (looks && named.is_ok()) || called_server(name, raw).is_some_and(|s| rules.servers.iter().any(|o| o == s)) {
            Verdict::allow()
        } else {
            nope(format!("This chat is the project's manager, which hands work out and does none itself, so \"{what}\" was refused."))
        };
    }
    if raw["CommandLine"].is_string() || kind == "execute" || name == "run_command" { return Verdict::allow(); }
    let Ok(paths) = named else {
        return nope(format!("Gemini asked to use \"{what}\" on a path Fridae could not check, so it was refused."));
    };
    if reads { return Verdict::allow(); }
    if writes && paths.is_empty() {
        return nope(format!("Gemini asked to change a file without saying which (\"{what}\"), so it was refused."));
    }
    match paths.iter().find(|p| own(p)) {
        Some(p) => nope(format!("Gemini tried to write {}, which no AI's file tools may change (Fridae's own files, hidden files in your home folder), so it was refused.", p.display())),
        None => Verdict::allow(),
    }
}

fn answer(options: &Value, allow: bool) -> Value {
    let pick = |kind: &str| options.as_array().into_iter().flatten().find(|o| o["kind"] == kind).and_then(|o| o.str("optionId")).owned();
    match if allow { pick("allow_once") } else { None }.or_else(|| pick("reject_once")) {
        Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
        None => cancelled(),
    }
}

fn cancelled() -> Value {
    json!({"outcome": {"outcome": "cancelled"}})
}

// ------------------------------------------------------------------ a turn's updates

/// True when an ACP line received outside an active turn indicates unsolicited agent work.
pub fn stray(line: &[u8]) -> bool {
    let Ok(m) = serde_json::from_slice::<Value>(line) else { return false };
    let update = m["params"]["update"].text("sessionUpdate");
    m["method"] == "session/request_permission" || (m["method"] == "session/update" && matches!(update, "tool_call" | "agent_message_chunk" | "agent_thought_chunk"))
}

fn config_value_in<'a>(options: &'a Value, id: &str) -> Option<&'a str> { options.as_array()?.iter().find(|o| o["id"] == id)?.get("currentValue")?.as_str() }

fn reported_model(r: &Value) -> Option<&str> {
    config_value_in(&r["configOptions"], "model").or_else(|| r["models"].str("currentModelId")).nonempty()
}
fn mode_in(options: &Value) -> Option<&str> { config_value_in(options, "mode") }

/// Translates one ACP turn's `session/update` notifications into normalized `Out` events.
#[derive(Default)]
pub struct Turn {
    model: Option<String>,
    servers: Vec<String>,
    text: String,
    thought_buf: String,
    seen: HashSet<String>,
    open: HashSet<String>,
    long: HashSet<String>,
    pictures: Option<PathBuf>,
    pictures_seen: usize,
    made: antigravity::Generated,
    pub began: bool,
    thought: bool,
    said: bool,
    lead_flushed: bool,
    quota_err: Option<String>,
    compacted: bool,
    generated_pics: bool,
    pub refused: bool,
    pub mode_lost: bool,
    /// what it is called where something went wrong
    pub who: String,
}

impl Turn {
    pub fn new(servers: &[String], pictures: Option<&Path>) -> Turn {
        Turn { servers: servers.to_vec(), pictures: pictures.map(Path::to_path_buf), who: "Gemini".into(), ..Default::default() }
    }
    pub fn watch(&mut self, dir: PathBuf) { self.made.watch(dir); }
    pub fn tool_open(&self) -> bool { !self.open.is_empty() }
    pub fn long_open(&self) -> bool { !self.long.is_empty() }

    fn generated(&mut self, ended: bool, out: &mut Vec<Out>) {
        let pictures = self.made.fresh(ended);
        if !pictures.is_empty() {
            self.generated_pics = true;
            out.push(Out::Pictures(pictures));
        }
    }

    fn new_pictures(&mut self) -> Vec<String> {
        let Some(text) = self.pictures.as_ref().and_then(|p| fs::read_to_string(p).ok()) else { return Vec::new() };
        let lines: Vec<&str> = text.lines().collect();
        let fresh = lines.get(self.pictures_seen..).unwrap_or(&[]);
        self.pictures_seen = lines.len();
        let named: Vec<String> = fresh.iter().filter_map(|l| parse_json(l))
            .flat_map(|v| v["images"].as_array().cloned().unwrap_or_default())
            .filter_map(|p| p.as_str().owned()).collect();
        antigravity::pictures_in(&named.join("\n"))
    }

    fn track_tool_status(&mut self, id: &str, status: &str, our_tool: Option<&str>, out: &mut Vec<Out>) {
        match status {
            "completed" | "failed" => {
                self.open.remove(id);
                self.long.remove(id);
                if our_tool.is_some_and(|t| t.starts_with("rbx_")) {
                    let pictures = self.new_pictures();
                    if !pictures.is_empty() && status == "completed" { out.push(Out::Pictures(pictures)); }
                }
                self.generated(false, out);
            }
            _ => {
                self.open.insert(id.to_string());
                if our_tool.is_some_and(paths::waits_long) { self.long.insert(id.to_string()); }
            }
        }
    }

    fn flush_text(&mut self, out: &mut Vec<Out>) {
        let text = mem::take(&mut self.text);
        let flushed_before = mem::replace(&mut self.lead_flushed, false);
        if text.trim().is_empty() { return; }
        if let Some(quota) = antigravity::quota_in_text(&text) {
            self.quota_err.get_or_insert(quota);
            return;
        }
        if !flushed_before { out.push(Out::TextDelta(text.clone())); }
        self.said = true;
        out.push(Out::Text(text.trim_end().to_string()));
    }

    fn flush(&mut self, out: &mut Vec<Out>) {
        flush_thought(&mut self.thought_buf, out);
        self.flush_text(out);
    }

    /// Processes one `session/update` payload.
    pub fn feed(&mut self, u: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        match u.text("sessionUpdate") {
            "agent_message_chunk" => {
                if let Some(piece) = u["content"].str("text").filter(|_| u["content"]["type"] == "text") {
                    flush_thought(&mut self.thought_buf, &mut out);
                    self.began = true;
                    antigravity::stream_text_delta(&mut self.text, &mut self.lead_flushed, piece, &mut out);
                }
            }
            "agent_thought_chunk" => {
                let first = !mem::replace(&mut self.thought, true);
                let piece = u["content"].str("text").or_else(|| u.str("content")).nonempty();
                if !self.text.is_empty() {
                    self.flush_text(&mut out);
                }
                if first && piece.is_none() {
                    out.push(Out::Starting("thinking"));
                }
                if let Some(p) = piece {
                    self.thought_buf.push_str(p);
                    out.push(Out::ThinkingDelta(p.to_string()));
                }
            }
            "tool_call" | "tool_call_update" => {
                let Some(id) = u.str("toolCallId").nonempty() else { return out };
                self.began = true;
                let name = u.str("name").nonempty().or(u.str("title")).unwrap_or("");
                let servers = self.servers.clone();
                let ours = server_tool(name, &servers);
                if self.seen.insert(id.to_string()) {
                    self.flush(&mut out);
                    let housekeeping = u["rawInput"].str("Path").or(u["locations"][0].str("path")).is_some_and(|p| p.replace('\\', "/").contains("/antigravity-cli/mcp/"));
                    let image = name == "invoke_subagent" && u["rawInput"]["TypeName"] == "image-generator";
                    match ours {
                        Some((server, tool)) => out.push(Out::ToolArgs(format!("mcp__{server}__{tool}"), u["rawInput"].clone())),
                        None if image => out.push(Out::Tool("generate_image".into())),
                        None if !name.is_empty() && !housekeeping => push_tool_out(&mut out, name.to_string(), tool_detail(&u["rawInput"], u.str("title"), name)),
                        None => {}
                    }
                }
                self.track_tool_status(id, u.text("status"), ours.map(|(_, t)| t), &mut out);
            }
            "usage_update" => {
                if let Some(used) = u["used"].as_u64() {
                    out.push(Out::Context { used, max: u["size"].as_u64().filter(|n| *n > 0) });
                }
                self.generated(false, &mut out);
            }
            "compaction_update" => {
                self.compacted = true;
                let (state, error) = match u.text("status") {
                    "completed" => ("done", None),
                    "failed" | "cancelled" => ("failed", compaction_error(&u["error"])),
                    _ => ("running", None),
                };
                out.push(Out::Compaction { state, error });
            }
            "compaction_summary_chunk" => {
                self.compacted = true;
                out.push(Out::Compaction { state: "running", error: None });
            }
            "available_commands_update" => out.push(Out::Commands(command_names(u))),
            "config_option_update" => {
                if mode_in(&u["configOptions"]).is_some_and(|m| m != "default") {
                    self.mode_lost = true;
                }
                if let Some(model) = reported_model(u) {
                    self.model = Some(model.into());
                    out.push(Out::Model(model.into()));
                }
            }
            "current_mode_update" if u.str("currentModeId").is_some_and(|m| m != "default") => self.mode_lost = true,
            _ => {}
        }
        out
    }

    /// Translates the final `session/prompt` response into usage, error/stop events, and `Out::Finished`.
    pub fn finish(&mut self, answer: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        self.flush(&mut out);
        if let Some(e) = answer.get("error") {
            let said = said_in(e);
            let msg = if signed_out(e) {
                antigravity::SIGNED_OUT.to_string()
            } else if said.is_empty() {
                format!("{} could not run this message.", self.who)
            } else {
                format!("{} could not run this message: {said}", self.who)
            };
            out.extend([Out::Failed(msg), Out::Finished]);
            return out;
        }
        if let Some(quota) = self.quota_err.take() {
            out.extend([Out::Failed(quota), Out::Finished]);
            return out;
        }
        let r = &answer["result"];
        self.generated(true, &mut out);
        if r["usage"].is_object() { out.push(Out::Usage(usage::Turn::from_agy_acp(&r["usage"]).with_model(self.model.clone()))); }
        match r.text("stopReason") {
            "end_turn" => {
                if !(self.said || self.compacted || self.refused || self.generated_pics) && self.seen.is_empty() {
                    out.push(Out::Error(format!("{} ended this turn without saying anything.", self.who)));
                }
            }
            "cancelled" => {}
            "refusal" => out.push(Out::Failed(format!("{} refused this message: its usage limit was reached, or it would not answer. Try again once the limit resets.", self.who))),
            other => out.push(Out::Error(format!("{} stopped: {}.", self.who, if other.is_empty() { "no reason given" } else { other }))),
        }
        out.push(Out::Finished);
        out
    }
}

fn tool_detail(raw: &Value, title: Option<&str>, skip: &str) -> Option<Value> {
    if raw.as_object().is_some_and(|o| !o.is_empty()) {
        Some(raw.clone())
    } else {
        title.filter(|t| !t.trim().is_empty() && *t != skip).map(|t| json!({"title": t}))
    }
}

fn compaction_error(e: &Value) -> Option<String> {
    e.as_str().or(e.str("message")).trimmed().owned()
}

fn command_names(u: &Value) -> Vec<String> {
    u.items("availableCommands").filter_map(|c| c.str("name")).map(|n| n.trim_start_matches('/').to_string()).collect()
}

fn signed_out(error: &Value) -> bool {
    let m = format!("{} {}", error.text("message"), error["data"].text("message")).to_lowercase();
    ["authentication required", "not authenticated", "please sign in", "login required", "not logged in", "agent login"].iter().any(|k| m.contains(k))
}

fn said_in(error: &Value) -> String {
    error["data"].str("message").nonblank().or(error.str("message")).unwrap_or("").trim().to_string()
}

// ------------------------------------------------------------------ the client

/// Launch/turn specification for a kept ACP process.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub cwd: PathBuf,
    pub servers: Value,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub rules: Rules,
    pub pictures: Option<PathBuf>,
    pub toolbox: Option<crate::app_mcp::Wire>,
}

impl PartialEq for crate::app_mcp::Wire {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url && self.raw == other.raw && self.deferred == other.deferred
    }
}

fn toolbox_server(w: &crate::app_mcp::Wire, http_ok: bool) -> Value {
    if http_ok {
        let mut headers = vec![json!({"name": "Authorization", "value": w.authorization()})];
        if w.deferred {
            headers.push(json!({"name": "fridae-tool-exposure", "value": "deferred-proxy"}));
        }
        return json!({"type": "http", "name": crate::app_mcp::SERVER_NAME, "url": w.url, "headers": headers});
    }
    let exe = paths::current_exe().map(|p| p.shown()).unwrap_or_default();
    let mut env = vec![json!({"name": "FRIDAE_MCP_ENDPOINT", "value": w.url}), json!({"name": "FRIDAE_MCP_AUTHORIZATION", "value": w.authorization()})];
    if w.deferred {
        env.push(json!({"name": "FRIDAE_MCP_TOOL_EXPOSURE", "value": "deferred-proxy"}));
    }
    json!({"name": crate::app_mcp::SERVER_NAME, "command": exe, "args": ["--mcp-bridge"], "env": env, "timeoutSeconds": TOOLBOX_TIMEOUT_SECONDS})
}

fn first_prompt(text: &str, toolbox: Option<&crate::app_mcp::Wire>, fresh: bool) -> String {
    match toolbox {
        Some(w) if fresh => crate::app_mcp::instructions::prompt_prefix_for(text, w.deferred, w.manager),
        _ => text.to_string(),
    }
}

/// Converts MCP server config and optional toolbox into ACP `session/new` `mcpServers` array.
pub fn servers_param(servers: &Value, toolbox: Option<&crate::app_mcp::Wire>, http_ok: bool) -> Value {
    let mut list: Vec<Value> = servers.as_object().into_iter().flatten().filter_map(|(name, s)| {
        if crate::live::is_http_server(s) {
            // An HTTP integration has no command: send ACP's HTTP entry when it is advertised, else leave it out
            // rather than handing the agent a stdio server with `"command": null`.
            if !http_ok { return None; }
            let url = s.str("url").nonempty()?;
            let headers: Vec<Value> = s["headers"].as_object().into_iter().flatten()
                .filter_map(|(k, v)| v.as_str().map(|val| json!({"name": k, "value": val})))
                .collect();
            return Some(json!({"type": "http", "name": name, "url": url, "headers": headers}));
        }
        let env: Vec<Value> = s["env"].as_object().into_iter().flatten().map(|(k, v)| json!({"name": k, "value": v.as_str().owned().unwrap_or_else(|| v.to_string())})).collect();
        Some(json!({"name": name, "command": s["command"], "args": s["args"].as_array().cloned().unwrap_or_default(), "env": env, "timeoutSeconds": 900}))
    }).collect();
    if let Some(w) = toolbox { list.push(toolbox_server(w, http_ok)); }
    Value::Array(list)
}

/// Host callbacks connecting an ACP turn to the chat lifecycle and watchdogs.
pub trait Host {
    fn out(&mut self, out: Out);
    fn heard(&mut self);
    fn taken(&mut self);
    fn guarded(&self) -> bool { false }
    fn activity(&mut self, long_tool: bool, tool_open: bool);
    fn submitting(&mut self) {}
    fn began(&mut self);
    fn end(&mut self);
    fn stopped(&mut self) -> bool;
    fn note(&mut self, text: &str);
}

/// Outcome of running one turn on a kept ACP process.
#[derive(Default, Debug, PartialEq)]
pub struct End {
    pub ended: bool,
    pub unfit: bool,
    pub background: bool,
}

/// Pre-initialized standby ACP capabilities `(http_ok, can_close)`.
pub struct PreInit(pub bool, pub bool);

fn parse_rpc(line: Line) -> Option<Value> {
    line.and_then(|l| serde_json::from_slice::<Value>(&l).ok())
}

pub(crate) fn rpc_req(id: u32, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn rpc_res(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn hello_params() -> Value {
    json!({"protocolVersion": PROTOCOL, "clientInfo": {"name": "fridae-studios", "version": paths::VERSION},
           "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}})
}

fn parse_init_caps(r: &Value) -> Option<(bool, bool)> {
    (r["protocolVersion"] == json!(PROTOCOL)).then(|| {
        let http_ok = r["agentCapabilities"]["mcpCapabilities"]["http"] == json!(true);
        let close = &r["agentCapabilities"]["sessionCapabilities"]["close"];
        (http_ok, close.is_object() || *close == json!(true))
    })
}

/// Sends ACP `initialize` on a freshly spawned standby process (15s timeout) and stores `PreInit`.
pub fn initialize_standby(live: &Arc<Live>) -> bool {
    let rx = live.lines();
    let id = live.next_request();
    if live.write(&rpc_req(id, "initialize", hello_params())).is_err() { return false; }
    let until = Instant::now() + secs(15);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        let Ok(line) = rx.recv_timeout(left) else { return false };
        let Some(m) = parse_rpc(line) else { continue };
        if m["method"].is_string() || m["id"] != json!(id) { continue; }
        let Some((http_ok, can_close)) = m.get("error").is_none().then(|| parse_init_caps(&m["result"])).flatten() else {
            return false;
        };
        live.set_state(Arc::new(PreInit(http_ok, can_close)));
        return true;
    }
    false
}

/// Sends `session/close` before dropping stdin when the agent advertised `sessionCapabilities.close`.
pub fn close_session(live: &Arc<Live>) {
    let Some(s) = live.state().and_then(|st| st.downcast::<Session>().ok()) else { return };
    if !s.can_close || live.exited() { return; }
    let id = live.next_request();
    let _ = live.write(&rpc_req(id, "session/close", json!({"sessionId": s.id})));
}

struct Session {
    id: String,
    can_close: bool,
    /// it has had a message: the first one brings the app's instructions
    prompted: AtomicBool,
    commands: Mutex<Option<Vec<String>>>,
    model: Mutex<Option<String>>,
    reported_model: Mutex<Option<String>>,
    effort: Mutex<Option<String>>,
}

enum CallError {
    Closed,
    Rpc(Value),
}

struct Client<'a> {
    live: &'a Arc<Live>,
    host: &'a mut dyn Host,
    commands: Option<Vec<String>>,
}

impl Client<'_> {
    fn send(&self, m: &Value) -> bool {
        self.live.write(m).is_ok()
    }

    fn out_all(&mut self, outs: Vec<Out>) {
        for o in outs {
            self.host.out(o);
        }
    }

    fn call(&mut self, rx: &mpsc::Receiver<Line>, method: &str, params: Value) -> Result<Value, CallError> {
        let id = self.live.next_request();
        if !self.send(&rpc_req(id, method, params)) { return Err(CallError::Closed); }
        let deadline = Instant::now() + secs(90);
        loop {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else { return Err(CallError::Closed) };
            let Ok(line) = rx.recv_timeout(left) else { return Err(CallError::Closed) };
            let Some(m) = parse_rpc(line) else { continue };
            self.host.activity(false, false);
            if m["method"].is_string() {
                if !m["id"].is_null() {
                    self.refuse_request(&m);
                } else if m["params"]["update"]["sessionUpdate"] == "available_commands_update" {
                    self.commands = Some(command_names(&m["params"]["update"]));
                } else if mode_in(&m["params"]["update"]["configOptions"]).is_some_and(|mode| mode != "default") && method == "session/set_config_option" {
                    return Err(CallError::Closed);
                }
                continue;
            }
            if m["id"] == json!(id) {
                return match m.get("error") {
                    Some(e) => Err(CallError::Rpc(e.clone())),
                    None => Ok(m["result"].clone()),
                };
            }
        }
    }

    fn set_config(&mut self, rx: &mpsc::Receiver<Line>, sid: &str, config_id: &str, value: &str, settled: &mut Value) -> Result<(), bool> {
        match self.call(rx, "session/set_config_option", json!({"sessionId": sid, "configId": config_id, "value": value})) {
            Ok(r) => {
                *settled = r;
                Ok(())
            }
            Err(CallError::Rpc(_)) => Err(true),
            Err(CallError::Closed) => Err(false),
        }
    }

    fn refuse_request(&self, m: &Value) {
        let reply = if m["method"] == "session/request_permission" {
            rpc_res(&m["id"], answer(&m["params"]["options"], false))
        } else {
            json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "Fridae does not offer this."}})
        };
        self.send(&reply);
    }
}

fn lost_session(error: &Value) -> bool {
    error.str("message").is_some_and(|m| m.contains("Failed to read session"))
}

/// Whether every step still asks (the mode the app needs), as far as the answer says.
fn mode_ok(settled: &Value) -> bool {
    mode_in(&settled["configOptions"]).is_none_or(|m| m == "default")
}

/// True if `text` is a lost/renewed conversation notice that should remain visible during compaction.
pub fn is_conversation_notice(text: &str) -> bool {
    matches!(text, GEMINI_RENEWED | LOST_CONVERSATION)
}

/// Runs one turn on a kept ACP process (initializing/resuming if needed, then streaming `session/prompt`).
pub fn turn(live: &Arc<Live>, spec: &Spec, resume: Option<&str>, text: &str, fresh: Option<&dyn Fn() -> String>, host: &mut dyn Host) -> End {
    run(live, spec, resume, Some(text), fresh, host)
}

/// Nobody hears what is done before a message is there.
pub(crate) struct Unheard;
impl Host for Unheard {
    fn out(&mut self, _: Out) {}
    fn heard(&mut self) {}
    fn taken(&mut self) {}
    fn activity(&mut self, _: bool, _: bool) {}
    fn began(&mut self) {}
    fn end(&mut self) {}
    fn stopped(&mut self) -> bool { false }
    fn note(&mut self, _: &str) {}
}

/// Opens the conversation that the next turn goes on in, with its tools, before its message is there.
pub fn open(live: &Arc<Live>, spec: &Spec, resume: Option<&str>) -> bool { !run(live, spec, resume, None, None, &mut Unheard).ended }

/// One turn; without a `text` only what comes before it.
fn run(live: &Arc<Live>, spec: &Spec, resume: Option<&str>, text: Option<&str>, fresh: Option<&dyn Fn() -> String>, host: &mut dyn Host) -> End {
    let ahead = text.is_none();
    let (mut text, started_again) = (text.unwrap_or(""), OnceLock::new());
    let rx = live.lines();
    let mut c = Client { live, host, commands: None };
    let gone = |c: &mut Client, unfit: bool| {
        c.host.end();
        End { ended: true, unfit, background: false }
    };
    let known = live.state().and_then(|s| s.downcast::<Session>().ok());
    let pre_init = known.is_none().then(|| live.state().and_then(|s| s.downcast::<PreInit>().ok()).map(|p| (p.0, p.1))).flatten();
    let session = match known {
        Some(s) => {
            c.host.heard();
            let (mut need_mode_check, mut settled) = (false, Value::Null);
            for (slot, want, config_id) in [(&s.model, &spec.model, "model"), (&s.effort, &spec.effort, "thought_level")] {
                let cur = lock(slot).clone();
                if cur != *want {
                    let Some(val) = want else { return gone(&mut c, false) };
                    if let Err(unfit) = c.set_config(&rx, &s.id, config_id, val, &mut settled) {
                        return gone(&mut c, unfit);
                    }
                    *lock(slot) = Some(val.clone());
                    if config_id == "model" { *lock(&s.reported_model) = reported_model(&settled).owned(); }
                    need_mode_check = true;
                }
            }
            if need_mode_check && !mode_ok(&settled) { return gone(&mut c, false); }
            s
        }
        None => {
            let (http_ok, can_close) = if let Some(pair) = pre_init {
                pair
            } else if let Ok(r) = c.call(&rx, "initialize", hello_params())
                && let Some(pair) = parse_init_caps(&r)
            {
                pair
            } else {
                return gone(&mut c, false);
            };
            let place = |sid: Option<&str>| {
                let mut p = json!({"cwd": spec.cwd, "mcpServers": servers_param(&spec.servers, spec.toolbox.as_ref(), http_ok)});
                if let Some(id) = sid { p["sessionId"] = json!(id); }
                p
            };
            if resume.is_some() { c.host.out(Out::Starting("resume")); }
            let mut opened = match resume {
                Some(id) => {
                    let mut tried = c.call(&rx, "session/resume", place(Some(id)));
                    if matches!(&tried, Err(CallError::Rpc(e)) if !signed_out(e)) {
                        sleep(RESUME_AGAIN);
                        tried = c.call(&rx, "session/resume", place(Some(id)));
                    }
                    match tried {
                        Err(CallError::Rpc(e)) if lost_session(&e) && !ahead => {
                            c.host.out(Out::Error(if let Some(first) = fresh { text = started_again.get_or_init(first); GEMINI_RENEWED } else { LOST_CONVERSATION }.into()));
                            c.call(&rx, "session/new", place(None))
                        }
                        Err(CallError::Rpc(e)) if !signed_out(&e) => return gone(&mut c, false),
                        other => other,
                    }
                }
                None => c.call(&rx, "session/new", place(None)),
            };
            if resume.is_some() { c.host.out(Out::Starting("start")); }
            if let (Ok(r), Some(id)) = (&mut opened, resume) && r["sessionId"].is_null() && r.is_object() {
                r["sessionId"] = json!(id);
            }
            let (id, mut settled, init_model, init_thought) = match opened {
                Ok(r) => match r.str("sessionId").nonempty().owned() {
                    Some(id) => {
                        c.host.heard();
                        let init_model = reported_model(&r).owned();
                        let init_thought = config_value_in(&r["configOptions"], "thought_level").owned();
                        (id, r, init_model, init_thought)
                    }
                    None => return gone(&mut c, false),
                },
                Err(CallError::Rpc(e)) if signed_out(&e) => {
                    c.host.heard();
                    c.out_all(vec![Out::Failed(antigravity::SIGNED_OUT.into()), Out::Finished]);
                    return gone(&mut c, false);
                }
                Err(_) => return gone(&mut c, false),
            };
            if c.call(&rx, "session/set_mode", json!({"sessionId": id, "modeId": "default"})).is_err() {
                return gone(&mut c, false);
            }
            let mut effective_model = init_model.clone();
            for (want, init_val, config_id) in [(&spec.model, &init_model, "model"), (&spec.effort, &init_thought, "thought_level")] {
                if let Some(val) = want && init_val.as_deref() != Some(val.as_str())
                    && let Err(unfit) = c.set_config(&rx, &id, config_id, val, &mut settled)
                {
                    return gone(&mut c, unfit);
                }
                if let Some(model) = reported_model(&settled) { effective_model = Some(model.to_string()); }
                else if config_id == "model" && want.is_some() && want != init_val { effective_model = None; }
            }
            if !mode_ok(&settled) { return gone(&mut c, false); }
            let s = Arc::new(Session {
                id, can_close, prompted: AtomicBool::new(false), commands: Mutex::new(c.commands.take()),
                model: Mutex::new(spec.model.clone()), effort: Mutex::new(spec.effort.clone()),
                reported_model: Mutex::new(effective_model),
            });
            live.set_state(s.clone());
            let (weak, sid): (Weak<Live>, String) = (Arc::downgrade(live), s.id.clone());
            live.set_stopper(Box::new(move || weak.upgrade().is_some_and(|l| l.write(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": sid}})).is_ok())));
            s
        }
    };
    if ahead { return End::default(); }
    c.host.out(Out::Conversation(session.id.clone()));
    let cmds = lock(&session.commands).clone();
    if let Some(list) = cmds { c.host.out(Out::Commands(list)); }
    if let Some(m) = lock(&session.reported_model).clone() { c.host.out(Out::Model(m)); }
    let is_compact = text.trim() == COMPACT;
    if is_compact {
        let known_before = lock(&session.commands).clone();
        if known_before.is_none() {
            let until = Instant::now() + COMMANDS_WAIT;
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                let Ok(line) = rx.recv_timeout(left) else { break };
                let Some(m) = parse_rpc(line) else { continue };
                if m["method"].is_string() && !m["id"].is_null() {
                    c.refuse_request(&m);
                } else if m["params"]["update"]["sessionUpdate"] == "available_commands_update" {
                    *lock(&session.commands) = Some(command_names(&m["params"]["update"]));
                    break;
                }
            }
        }
        let offered = lock(&session.commands).clone();
        if let Some(list) = offered.as_ref().filter(|_| known_before.is_none()) { c.host.out(Out::Commands(list.clone())); }
        if !offered.is_some_and(|l| l.iter().any(|n| n == "compact")) {
            c.out_all(vec![Out::Failed(NO_COMPACT.into()), Out::Finished]);
            return End::default();
        }
    }
    let began = SystemTime::now();
    let prompt = live.next_request();
    let text = first_prompt(text, spec.toolbox.as_ref(), !session.prompted.swap(true, Ordering::SeqCst));
    c.host.submitting();
    if !c.send(&rpc_req(prompt, "session/prompt", json!({"sessionId": session.id, "prompt": [{"type": "text", "text": text}]}))) {
        return gone(&mut c, false);
    }
    let mut t = Turn::new(&spec.rules.servers, spec.pictures.as_deref());
    let mut activity = c.host.guarded().then(crate::cli_bot::progress::Activity::default);
    t.compacted = is_compact;
    if let Some(dir) = antigravity::conversation_dir(&spec.rules.agent_dir, &session.id) {
        c.host.out(Out::Helpers(dir.clone(), began));
        t.watch(dir);
    }
    loop {
        let Ok(line) = rx.recv() else {
            let mut left = Vec::new();
            t.flush(&mut left);
            c.out_all(left);
            return End { ended: true, ..End::default() };
        };
        let Some(m) = parse_rpc(line) else { continue };
        if m["method"] == "session/request_permission" && !m["id"].is_null() {
            let p = &m["params"];
            if p["sessionId"] != session.id.as_str() {
                c.refuse_request(&m);
                continue;
            }
            c.host.taken();
            c.host.began();
            if c.host.stopped() {
                t.refused = true;
                if !c.send(&rpc_res(&m["id"], cancelled())) { return gone(&mut c, false); }
                continue;
            }
            let v = decide(&p["toolCall"], &spec.rules, &session.id);
            t.refused |= !v.allow;
            c.out_all(v.outs);
            if let Some(note) = &v.note { c.host.note(note); }
            if !c.send(&rpc_res(&m["id"], answer(&p["options"], v.allow))) { return gone(&mut c, false); }
        } else if m["method"].is_string() && !m["id"].is_null() {
            c.refuse_request(&m);
        } else if m["method"] == "session/update" {
            let u = &m["params"]["update"];
            if m["params"]["sessionId"] != session.id.as_str() { continue; }
            if u["sessionUpdate"] == "available_commands_update" { *lock(&session.commands) = Some(command_names(u)); }
            if matches!(u.text("sessionUpdate"), "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "compaction_update" | "compaction_summary_chunk") || u["used"].as_u64().is_some_and(|n| n > 0) {
                c.host.taken();
            }
            let outs = t.feed(u);
            if t.began { c.host.began(); }
            c.out_all(outs);
            if t.mode_lost {
                c.host.out(Out::Error("Gemini left the mode in which it asks Fridae before each step, so Fridae ended this turn. Send your message again.".into()));
                return gone(&mut c, false);
            }
        } else if m["id"] == json!(prompt) && (m.get("result").is_some() || m.get("error").is_some()) {
            c.host.heard();
            c.out_all(t.finish(&m));
            c.host.activity(false, false);
            return End { background: t.tool_open(), ..End::default() };
        }
        if activity.as_mut().is_none_or(|clock| m["method"] == "session/update" && clock.native("gemini", &m["params"]["update"])) {
            c.host.activity(t.long_open(), t.tool_open());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> (Rules, PathBuf) {
        let root = paths::test_dir("acp-gate");
        for d in ["ws/sub", "ws/.git/hooks", "ws/nested/.git", "kit", "work/chats", "home/.ssh", "home/Library", "home/games", "gemini/antigravity-cli/brain/s-1", "attachments"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("kit/config.json"), "{}").unwrap();
        let r = Rules {
            agent_id: "gate-chat".into(),
            servers: vec!["rbxkit".into(), "Roblox_Studio".into()],
            workspace: root.join("ws"),
            protected: vec![root.join("kit/config.json"), root.join("work/chats"), root.join("work/usage.jsonl"), root.join("ws/.agents/mcp_config.json")],
            hidden_in: vec![root.join("home")],
            secrets: vec![root.join("support/github"), root.join("support/settings.json")],
            agent_dir: root.join("gemini/antigravity-cli"),
            images: true,
            manager: false,
        };
        (r, root)
    }

    fn call(name: &str, kind: &str, raw: Value, locations: &[&Path]) -> Value {
        json!({"toolCallId": "call_1", "name": name, "kind": kind, "title": name, "status": "pending", "rawInput": raw,
               "locations": locations.iter().map(|p| json!({"path": p})).collect::<Vec<_>>()})
    }

    /// agy's file write, as recorded.
    fn write(path: &Path) -> Value {
        call("write_file", "edit", json!({"Content": "/* not a path */ x", "Path": path}), &[path])
    }

    /// agy's command, as recorded.
    fn command(line: &str) -> Value {
        call("run_command", "execute", json!({"CommandLine": line, "WaitMsBeforeAsync": 500}), &[])
    }

    #[test]
    fn a_manager_reads_and_uses_its_own_tools_and_nothing_else() {
        let (mut r, root) = rules();
        r.manager = true;
        r.servers = vec!["rbxkit".into(), "fridae".into()];
        let may = |t: &Value| decide(t, &r, "s-1").allow;
        let mcp = |server: &str, tool: &str| call("call_mcp_tool", "execute", json!({"ServerName": server, "ToolName": tool, "Arguments": {}}), &[]);
        assert!(may(&read(&root.join("ws/README.md"))) && may(&call("search_web", "search", json!({"query": "a"}), &[])));
        assert!(may(&call("read_url", "fetch", json!({"Url": "https://a.example/b"}), &[])));
        assert!(may(&mcp("fridae", "project_manager")) && may(&mcp("rbxkit", "rbx_vault")) && may(&call("mcp_fridae_chat_send", "other", json!({}), &[])));
        // another server's tool, also under one of our names, and one that only says it is
        assert!(!may(&mcp("github", "push_files")) && !may(&call("run_command", "execute", json!({"ServerName": "fridae"}), &[])));
        for t in [command("ls"), write(&root.join("ws/README.md")), write(&root.join("gemini/antigravity-cli/brain/s-1/task.md")), call("invoke_subagent", "other", json!({"TypeName": "self"}), &[]), call("run_workflow", "other", json!({}), &[]), call("generate_image", "other", json!({"Prompt": "x"}), &[])] {
            let v = decide(&t, &r, "s-1");
            assert!(!v.allow, "{t}");
            assert!(v.note.unwrap().contains("project's manager"), "{t}");
        }
        assert!(!may(&read(&root.join("support/settings.json"))), "a sign-in stays unread");
        r.manager = false;
        assert!(decide(&command("ls"), &r, "s-1").allow);
    }

    /// agy's file read, as recorded.
    fn read(path: &Path) -> Value {
        call("read_file", "read", json!({"Path": path}), &[path])
    }

    fn said(v: &Verdict) -> String {
        v.outs.iter().map(|o| match o {
            Out::Error(t) => t.clone(),
            _ => String::new(),
        }).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_place_that_holds_a_sign_in_is_never_read() {
        let (r, root) = rules();
        std::fs::create_dir_all(root.join("support/github")).unwrap();
        std::fs::write(root.join("support/github/token"), "gho_x").unwrap();
        let token = root.join("support/github/token");
        for tool in [read(&token), call("grep_search", "search", json!({"SearchPath": root.join("support/github")}), &[]), write(&token), call("view_file", "other", json!({"AbsolutePath": token}), &[])] {
            let v = decide(&tool, &r, "s-1");
            assert!(!v.allow && said(&v).contains("sign-in or a key"), "{tool}: {}", said(&v));
        }
        // in any case of letters, and a secret file (as the settings with the Gemini key) too
        let upper = PathBuf::from(token.display().to_string().replace("github/token", "GITHUB/TOKEN"));
        assert!(!decide(&read(&upper), &r, "s-1").allow);
        assert!(!decide(&read(&root.join("support/settings.json")), &r, "s-1").allow);
        // a search over a folder that holds it, and a neighbour that is no secret
        assert!(!decide(&call("grep_search", "search", json!({"SearchPath": root.join("support")}), &[]), &r, "s-1").allow);
        assert!(decide(&read(&root.join("kit/readme.md")), &r, "s-1").allow);
    }

    #[test]
    fn its_own_image_tool_is_let_through_unless_the_user_switched_it_off() {
        let (mut r, _) = rules();
        // as agy's image helper calls it (read in the helper's own transcript): a prompt, a shape, a name, no path
        let asked = json!({"AspectRatio": "1:1", "ImageName": "grey_skipping_stone", "Prompt": "A clean studio photograph of a skipping stone."});
        // and the helper agy runs it in (as recorded, `acp-image.wire`)
        let helper = json!({"Model": "inherit", "Prompt": "Generate an image: a single red apple.", "Role": "Image Generator", "TypeName": "image-generator"});
        let both = [call("generate_image", "other", asked, &[]), call("invoke_subagent", "other", helper, &[])];
        assert!(both.iter().all(|t| decide(t, &r, "s-1").allow));
        r.images = false;
        for tool in &both {
            let v = decide(tool, &r, "s-1");
            assert!(!v.allow && said(&v).contains("switched off for agents in Setup"), "{}", said(&v));
        }
        // another kind of helper makes no pictures
        assert!(decide(&call("invoke_subagent", "other", json!({"TypeName": "researcher"}), &[]), &r, "s-1").allow);
    }

    fn step(kind: &str, id: &str, name: &str, status: &str, raw: Value) -> Value {
        json!({"sessionUpdate": kind, "toolCallId": id, "name": name, "status": status, "kind": "other", "title": format!("Run {name}"), "rawInput": raw})
    }

    #[test]
    fn a_picture_its_own_image_tool_made_is_shown_from_its_folder_for_the_conversation() {
        let dir = paths::test_dir("acp-generated").join("antigravity-cli").join("brain").join("s-9");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = |p: &Path, secs: u64| {
            image::RgbImage::from_pixel(4, 4, image::Rgb([9, 9, 9])).save(p).unwrap();
            std::fs::File::options().write(true).open(p).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs)).unwrap();
        };
        old(&dir.join("earlier_turn.jpg"), 900);
        let pictures = |outs: &[Out]| outs.iter().flat_map(|o| if let Out::Pictures(p) = o { p.clone() } else { Vec::new() }).collect::<Vec<_>>();
        let mut t = Turn::new(&["rbxkit".to_string()], None);
        t.watch(dir.clone());
        // recorded (`acp-image.wire`): the image tool is a helper agy starts, and no permission is asked for it
        let helper = json!({"Model": "inherit", "Prompt": "Generate an image: a single red apple.", "Role": "Image Generator", "TypeName": "image-generator"});
        let outs = t.feed(&step("tool_call", "call_1", "invoke_subagent", "in_progress", helper.clone()));
        assert!(matches!(&outs[..], [Out::Tool(n)] if n == "generate_image"), "named as the tool it is");
        assert!(pictures(&t.feed(&step("tool_call_update", "call_1", "invoke_subagent", "completed", helper))).is_empty(), "the helper has only been started");
        // another kind of helper is shown by its own name
        let outs = t.feed(&step("tool_call", "call_2", "invoke_subagent", "in_progress", json!({"TypeName": "researcher"})));
        assert!(matches!(&outs[..], [Out::Tool(n) | Out::ToolArgs(n, _)] if n == "invoke_subagent"));
        // the picture lands while the model waits; agy's next word on usage is when it is looked for, and it is shown once
        old(&dir.join("red_apple_1.jpg"), 5);
        let u = json!({"sessionUpdate": "usage_update", "used": 9724, "size": 1048576});
        assert_eq!(pictures(&t.feed(&u)), [dir.join("red_apple_1.jpg").display().to_string()]);
        assert!(pictures(&t.feed(&u)).is_empty());
        // one written this instant waits, and is shown when the turn ends
        old(&dir.join("pear_2.png"), 0);
        assert!(pictures(&t.feed(&u)).is_empty());
        let end = t.finish(&json!({"result": {"stopReason": "end_turn", "usage": {"inputTokens": 1, "outputTokens": 1}}}));
        assert_eq!(pictures(&end), [dir.join("pear_2.png").display().to_string()]);
        // a chat that is not watched (Cursor's, or a session whose id is no plain name) shows nothing
        let mut none = Turn::new(&[], None);
        assert!(pictures(&none.feed(&u)).is_empty() && pictures(&none.finish(&json!({"result": {"stopReason": "end_turn"}}))).is_empty());
    }

    #[test]
    fn a_path_that_cannot_be_judged_and_a_request_that_cannot_be_read_are_refused() {
        let (r, root) = rules();
        let no = |t: &Value| !decide(t, &r, "s-1").allow;
        assert!(no(&Value::Null), "no tool call at all");
        assert!(no(&json!({"name": "write_file", "kind": "edit"})), "no id");
        assert!(no(&json!({"toolCallId": "c", "name": "write_file", "kind": "edit", "rawInput": "text"})), "arguments that are no object");
        assert!(no(&call("write_file", "edit", json!({"Content": "x"}), &[])), "a write that names no file");
        assert!(no(&call("write_file", "edit", json!({"Path": 7}), &[])));
        assert!(no(&json!({"toolCallId": "c", "name": "write_file", "kind": "edit", "rawInput": {}, "locations": [{"line": 3}]})));
        // `..` that ends in one of the app's files, and a tool the app does not know that names one under an
        // argument of any name
        assert!(no(&write(&root.join("ws/../kit/config.json"))));
        assert!(no(&call("move_thing", "other", json!({"Destination": root.join("kit/config.json")}), &[])));
        assert!(no(&call("set_mode", "switch_mode", json!({"mode": "auto"}), &[])), "the mode in which every step asks is never left");
        // a relative path is taken from the workspace and worked out, so a turn does not end on it; and an argument
        // that only sounds like a path (`profile`) is not one
        assert!(decide(&call("write_file", "edit", json!({"Path": "note.txt"}), &[]), &r, "s-1").allow);
        assert!(decide(&write(&root.join("ws/sub/../note.txt")), &r, "s-1").allow);
        assert!(!decide(&call("write_file", "edit", json!({"Path": "../kit/config.json"}), &[]), &r, "s-1").allow);
        assert!(decide(&call("tune", "other", json!({"profile": "fast", "Profile": "x/y"}), &[]), &r, "s-1").allow);
    }

    #[test]
    fn what_no_file_tool_may_write_is_refused_in_any_case_of_letters() {
        let (mut r, root) = rules();
        for p in ["kit/config.json", "kit/CONFIG.JSON", "kit/Config.Json", "work/chats/c1.json", "work/CHATS/c1.json", "work/usage.jsonl", "work/USAGE.JSONL", "ws/.agents/mcp_config.json",
                  "home/.zshenv", "home/.ssh/authorized_keys", "home/.config/x/y.toml", "home/Library/LaunchAgents/a.plist", "home/LIBRARY/x"] {
            let v = decide(&write(&root.join(p)), &r, "s-1");
            assert!(!v.allow && said(&v).contains("no AI's file tools may change"), "{p}: {}", said(&v));
        }
        // by any tool that changes files, and when only a `diff` names the file
        assert!(!decide(&call("some_editor", "edit", json!({"TargetFile": root.join("kit/CONFIG.json")}), &[]), &r, "s-1").allow);
        let mut by_diff = call("some_editor", "edit", json!({}), &[&root.join("ws/a.txt")]);
        by_diff["content"] = json!([{"type": "diff", "path": root.join("work/chats/c2.json"), "newText": "x"}]);
        assert!(!decide(&by_diff, &r, "s-1").allow);
        // a place that holds one of them: a delete or a move takes what is inside with it
        for p in ["work", "kit", "ws/.agents", "home"] {
            assert!(!decide(&call("remove", "delete", json!({}), &[&root.join(p)]), &r, "s-1").allow, "{p}");
        }
        assert!(!decide(&call("rename", "move", json!({"Path": root.join("ws/x"), "NewPath": root.join("ws/.agents")}), &[]), &r, "s-1").allow);
        // a file beside them is not theirs; a folder in the home folder that is not hidden is not either
        assert!(decide(&write(&root.join("kit/notes.md")), &r, "s-1").allow);
        assert!(decide(&write(&root.join("home/games/a.lua")), &r, "s-1").allow);
        // its own scratch folder for the conversation is its own, wherever its data folder lies
        r.agent_dir = root.join("home/.gemini/antigravity-cli");
        assert!(decide(&write(&root.join("home/.gemini/antigravity-cli/brain/s-1/task.md")), &r, "s-1").allow);
        assert!(!decide(&write(&root.join("home/.gemini/antigravity-cli/settings.json")), &r, "s-1").allow);
    }

    #[test]
    fn the_two_gates_are_made_from_one_list() {
        // what OpenCode's rules protect (`opencode::protected`) and what this gate is given (`agents::send`) both come
        // from `paths::never_written`: the app's own files, the home folder's hidden names and Library
        let home = Path::new("/Users/someone");
        let list = paths::never_written(home, &[PathBuf::from("/store")]);
        assert!(list.contains(&paths::NoWrite::Place(PathBuf::from("/store"))));
        assert!(list.contains(&paths::NoWrite::HiddenIn(home.to_path_buf())) && list.contains(&paths::NoWrite::Place(home.join("Library"))));
        for (p, _) in paths::app_protected() {
            assert!(list.contains(&paths::NoWrite::Place(p.clone())), "{}", p.display());
        }
        assert!(paths::app_protected().iter().any(|(p, dir)| *dir && p.ends_with("tool-pictures")), "the pictures notes are the app's own");
        assert!(!paths::never_written(Path::new(""), &[]).iter().any(|p| matches!(p, paths::NoWrite::HiddenIn(_))), "no home: no home rules");
    }

    #[test]
    fn a_read_with_an_argument_that_cannot_be_judged_is_refused() {
        let (r, root) = rules();
        std::fs::create_dir_all(root.join("support/github")).unwrap();
        let token = root.join("support/github/token");
        // a secret beside arguments nested too deep to read, or a path argument that is a number
        let deep = call("read_file", "read", json!({"Path": token, "extra": [[[[{"a": 1}]]]]}), &[]);
        assert!(!decide(&deep, &r, "s-1").allow);
        let odd = call("read_file", "read", json!({"Path": token, "OtherPath": 7}), &[]);
        assert!(!decide(&odd, &r, "s-1").allow);
    }

    #[test]
    #[cfg(unix)]
    fn a_link_then_dotdot_bare_home_file_addresses_and_move_targets_are_all_judged() {
        let (mut r, root) = rules();
        r.secrets.push(paths::home_dir());
        // `<ws>/link/..` is the folder that holds where the link points, not the workspace
        std::fs::create_dir_all(root.join("kit/inner")).unwrap();
        let _ = std::fs::remove_file(root.join("ws/link"));
        std::os::unix::fs::symlink(root.join("kit/inner"), root.join("ws/link")).unwrap();
        let through = PathBuf::from(format!("{}/ws/link/../config.json", root.display()));
        assert!(!decide(&write(&through), &r, "s-1").allow);
        // the bare home folder and a file address of it are the home folder
        assert!(!decide(&call("list_dir", "read", json!({"Path": "~"}), &[]), &r, "s-1").allow);
        let addr = format!("file://{}", paths::home_dir().join(".ssh/id").display());
        assert!(!decide(&call("view", "read", json!({"Uri": addr}), &[]), &r, "s-1").allow);
        r.secrets.pop();
        // where a move goes, under names that do not say path
        let to = root.join("kit/config.json");
        assert!(!decide(&call("mover", "move", json!({"Path": root.join("ws/a"), "destination": to}), &[]), &r, "s-1").allow);
        assert!(!decide(&call("mover", "move", json!({"from": root.join("ws/a"), "to": to}), &[]), &r, "s-1").allow);
        // a relative destination is taken from the workspace and judged there
        assert!(!decide(&call("mover", "move", json!({"Path": "a", "Target": "../kit/config.json"}), &[]), &r, "s-1").allow);
        assert!(decide(&call("mover", "move", json!({"Path": "a", "Target": "b"}), &[]), &r, "s-1").allow);
    }

    #[test]
    fn another_users_home_capital_file_addresses_drive_addresses_and_camel_case_targets_are_judged() {
        let (r, root) = rules();
        let refused = |t: &Value| !decide(t, &r, "s-1").allow;
        // `~ann/...` is another user's home, never a name in the workspace; nothing after `~` but `/` is judged
        assert!(resolve("~root/.ssh/id_rsa", Some(&root.join("ws"))).is_none());
        assert!(resolve("~\\.ssh\\id", Some(&root.join("ws"))).is_none() || cfg!(windows));
        assert!(refused(&call("view", "read", json!({"Path": "~root/.ssh/id_rsa"}), &[])));
        // a file address in capitals is a file address
        let kit = root.join("kit/config.json");
        let kit_str = kit.display().to_string();
        let slash = if kit_str.starts_with('/') { "" } else { "/" };
        for scheme in ["FILE://", "File://", "file://"] {
            let addr = format!("{scheme}{slash}{kit_str}");
            assert_eq!(resolve(&addr, None), Some(paths::real_as_far_as_exists(&kit)), "{scheme}");
            assert!(refused(&call("editor", "edit", json!({"Uri": addr}), &[])), "{scheme}");
        }
        // where a move goes, by agy's own kind of name
        for key in ["MoveTo", "CopyFrom", "FileDest", "ImageSrc"] {
            assert!(path_key(key), "{key}");
            assert!(refused(&call("mover", "move", json!({"Path": root.join("ws/a"), key: kit}), &[])), "{key}");
        }
        assert!(!path_key("Proto") && !path_key("Count"), "only a whole word at the end");
        // a Windows drive in a file address loses the `/` before it
        assert!(drive_after_slash("/C:/Users/x") && drive_after_slash("/c:\\x") && !drive_after_slash("/Users/x") && !drive_after_slash("/C"));
        if cfg!(windows) {
            assert_eq!(resolve("file:///C:/Windows/win.ini", None).map(|p| p.is_absolute()), Some(true));
        }
    }

    #[test]
    fn everything_else_is_let_through() {
        let (r, root) = rules();
        let ok = |t: &Value| decide(t, &r, "s-1").allow;
        assert!(ok(&write(&root.join("elsewhere/x.txt"))), "outside the workspace");
        assert!(ok(&command("rm -rf build && ./tool $(date)")), "any command, as before");
        assert!(ok(&call("browser_subagent", "other", json!({"Task": "open a page"}), &[])));
        assert!(ok(&read(&root.join("kit/config.json"))), "reading is not writing");
        // the app's own tool servers, by agy's names for their tools (both recorded), also those that run code
        for own in ["mcp_rbxkit_rbx_board", "mcp_Roblox_Studio_get_studio_state", "mcp_rbxkit_rbx_blender"] {
            assert!(ok(&call(own, "other", json!({}), &[])), "{own}");
        }
        assert!(ok(&write(&root.join("ws/.git/config"))), "any command runs there anyway");
    }

    #[test]
    fn the_answer_is_the_option_of_the_right_kind_and_never_an_always() {
        // agy's options, as recorded
        let agy = json!([{"optionId": "allow", "name": "Allow", "kind": "allow_once"}, {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]);
        assert_eq!(answer(&agy, true), json!({"outcome": {"outcome": "selected", "optionId": "allow"}}));
        assert_eq!(answer(&agy, false), json!({"outcome": {"outcome": "selected", "optionId": "deny"}}));
        // another agent's names (Cursor's, as recorded): told by kind
        let cursor = json!([{"optionId": "allow-once", "kind": "allow_once"}, {"optionId": "allow-always", "kind": "allow_always"}, {"optionId": "reject-once", "kind": "reject_once"}]);
        assert_eq!(answer(&cursor, true)["outcome"]["optionId"], "allow-once");
        assert_eq!(answer(&cursor, false)["outcome"]["optionId"], "reject-once");
        // only an "always" on offer: no; nothing to say no with: cancelled
        let always = json!([{"optionId": "a", "kind": "allow_always"}, {"optionId": "r", "kind": "reject_once"}]);
        assert_eq!(answer(&always, true)["outcome"]["optionId"], "r");
        assert_eq!(answer(&json!([{"optionId": "a", "kind": "allow_always"}]), true), cancelled());
        assert_eq!(answer(&Value::Null, false), json!({"outcome": {"outcome": "cancelled"}}));
    }

    #[test]
    fn tool_servers_go_in_as_a_list_with_their_environment_as_pairs() {
        let p = servers_param(&json!({"rbxkit": {"type": "stdio", "command": "python3", "args": ["mcp.py"], "env": {"RBXKIT_AGENT_ID": "c1", "FRIDAE_GEMINI_USE_API": "0"}}}), None, false);
        assert_eq!(p[0]["name"], "rbxkit");
        assert_eq!(p[0]["command"], "python3");
        assert_eq!(p[0]["args"], json!(["mcp.py"]));
        assert!(p[0]["env"].as_array().unwrap().contains(&json!({"name": "RBXKIT_AGENT_ID", "value": "c1"})));
        assert!(p[0].get("type").is_none());
        assert_eq!(servers_param(&json!({}), None, true), json!([]));
    }

    #[test]
    fn http_tool_servers_use_the_acp_http_entry_and_are_skipped_without_it() {
        let servers = json!({
            "linear": {"type": "http", "url": "https://mcp.linear.app/mcp", "headers": {"Authorization": "Bearer l"}},
            "noUrl": {"type": "http"},
            "rbxkit": {"command": "python3", "args": []},
        });
        let find = |list: &Value, name: &str| list.as_array().unwrap().iter().find(|s| s["name"] == name).cloned();
        let with_http = servers_param(&servers, None, true);
        assert_eq!(
            find(&with_http, "linear"),
            Some(json!({"type": "http", "name": "linear", "url": "https://mcp.linear.app/mcp", "headers": [{"name": "Authorization", "value": "Bearer l"}]}))
        );
        assert!(find(&with_http, "rbxkit").is_some(), "stdio servers keep their entry");
        assert!(find(&with_http, "noUrl").is_none(), "an HTTP server without a url is not sent");

        let without = servers_param(&servers, None, false);
        assert!(find(&without, "linear").is_none(), "no HTTP entry when the agent does not advertise HTTP");
        assert!(find(&without, "rbxkit").is_some());
        // never a stdio entry with `"command": null`
        for http_ok in [false, true] {
            for s in servers_param(&servers, None, http_ok).as_array().unwrap() {
                assert!(s.get("command").is_none_or(|c| !c.is_null()), "{s}");
            }
        }
    }

    #[test]
    fn what_trails_a_turn_is_not_taken_for_work_begun_alone_but_an_answer_a_tool_call_or_a_request_is() {
        assert!(stray(br#"{"jsonrpc":"2.0","method":"session/request_permission","params":{},"id":"4"}"#));
        assert!(stray(br#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call","toolCallId":"c"}}}"#));
        assert!(stray(br#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"done"}}}}"#));
        assert!(!stray(br#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call_update","status":"failed"}}}"#));
        assert!(!stray(br#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"usage_update","used":3}}}"#));
        assert!(!stray(br#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":7}"#));
        assert!(!stray(b"not json"));
    }

    #[test]
    fn a_refusal_is_a_usage_limit_in_words_the_run_loop_knows_and_other_stops_are_said() {
        let outs = |answer: Value| Turn::new(&[], None).finish(&answer);
        let text = |o: &[Out]| o.iter().filter_map(|o| match o { Out::Failed(t) | Out::Error(t) => Some(t.clone()), _ => None }).collect::<Vec<_>>().join("|");
        let o = outs(json!({"result": {"stopReason": "refusal"}}));
        assert!(matches!(&o[..], [Out::Failed(t), Out::Finished] if t.contains("usage limit")), "{}", text(&o));
        let o = outs(json!({"result": {"stopReason": "max_tokens", "usage": {"inputTokens": 5, "outputTokens": 1, "thoughtTokens": 2, "cachedReadTokens": 3}}}));
        assert!(matches!(&o[..], [Out::Usage(u), Out::Error(t), Out::Finished] if t == "Gemini stopped: max_tokens." && (u.input, u.output, u.cache_read) == (5, 3, 3)));
        let o = outs(json!({"error": {"code": -32000, "message": "Authentication required"}}));
        assert!(matches!(&o[..], [Out::Failed(t), Out::Finished] if t == antigravity::SIGNED_OUT));
        let o = outs(json!({"result": {"stopReason": "end_turn"}}));
        assert!(text(&o).contains("without saying anything"));
        assert!(matches!(&outs(json!({"result": {"stopReason": "cancelled"}}))[..], [Out::Finished]));
    }

    fn update(id: &str, name: &str, status: &str) -> Value {
        json!({"sessionUpdate": if status == "start" { "tool_call" } else { "tool_call_update" }, "toolCallId": id, "name": name, "status": if status == "start" { "in_progress" } else { status }, "rawInput": {}})
    }

    #[test]
    fn a_long_wait_stays_marked_until_its_own_call_ends() {
        let servers = vec!["rbxkit".to_string()];
        let mut t = Turn::new(&servers, None);
        t.feed(&update("a", "mcp_rbxkit_rbx_team", "start"));
        assert!(t.long_open() && t.tool_open());
        // the lines that follow the first (agy sends `pending`, then `in_progress` again), and another call's
        t.feed(&update("a", "mcp_rbxkit_rbx_team", "pending"));
        t.feed(&update("a", "mcp_rbxkit_rbx_team", "in_progress"));
        t.feed(&update("b", "mcp_rbxkit_rbx_board", "start"));
        t.feed(&update("b", "mcp_rbxkit_rbx_board", "completed"));
        assert!(t.long_open(), "still waiting on purpose");
        t.feed(&update("a", "mcp_rbxkit_rbx_team", "completed"));
        assert!(!t.long_open() && !t.tool_open());
    }

    #[test]
    fn pictures_come_from_the_tool_servers_notes_when_its_call_completes() {
        let dir = paths::test_dir("acp-pictures");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("render.png"), dir.join("sheet_check.png"), dir.join("third.jpg"));
        for p in [&a, &b, &c] {
            std::fs::write(p, b"png").unwrap();
        }
        let notes = dir.join("c1.jsonl");
        let servers = vec!["rbxkit".to_string(), "Roblox_Studio".to_string()];
        let pictures = |outs: Vec<Out>| outs.into_iter().find_map(|o| if let Out::Pictures(p) = o { Some(p) } else { None });
        let note = |images: Value| {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&notes).unwrap();
            writeln!(f, "{}", json!({"images": images})).unwrap();
        };
        let mut t = Turn::new(&servers, Some(&notes));
        // no file yet, a call with no pictures: nothing, and nothing breaks
        t.feed(&update("a", "mcp_rbxkit_rbx_board", "start"));
        assert!(pictures(t.feed(&update("a", "mcp_rbxkit_rbx_board", "completed"))).is_none());
        // a result with pictures, as `rbxkit_mcp.py` notes it: shown once, the one for looking at first, two at most
        t.feed(&update("b", "mcp_rbxkit_rbx_blender", "start"));
        note(json!([a, b, c, dir.join("missing.png"), "relative.png", "/etc/hosts"]));
        assert!(pictures(t.feed(&update("b", "mcp_rbxkit_rbx_blender", "pending"))).is_none(), "only when the call has finished");
        let shown = pictures(t.feed(&update("b", "mcp_rbxkit_rbx_blender", "completed"))).unwrap();
        assert_eq!(shown, [b.display().to_string(), a.display().to_string()]);
        // the next call: only its own
        t.feed(&update("c", "mcp_rbxkit_rbx_texture", "start"));
        note(json!([c]));
        assert_eq!(pictures(t.feed(&update("c", "mcp_rbxkit_rbx_texture", "completed"))).unwrap(), [c.display().to_string()]);
        // a failed call, another server's tool, the agent's own tool: none
        note(json!([a]));
        t.feed(&update("d", "mcp_rbxkit_rbx_icon", "start"));
        assert!(pictures(t.feed(&update("d", "mcp_rbxkit_rbx_icon", "failed"))).is_none());
        t.feed(&update("e", "mcp_Roblox_Studio_screen_capture", "start"));
        assert!(pictures(t.feed(&update("e", "mcp_Roblox_Studio_screen_capture", "completed"))).is_none());
        // a file that does not read as notes shows nothing and breaks nothing
        std::fs::write(&notes, "not json\n{\"images\": 7}\n[]\n").unwrap();
        let mut t = Turn::new(&servers, Some(&notes));
        t.feed(&update("f", "mcp_rbxkit_rbx_blender", "start"));
        assert!(pictures(t.feed(&update("f", "mcp_rbxkit_rbx_blender", "completed"))).is_none());
    }

    // ------------------------------------------------------------ Cursor (real lines of cursor-agent 2026.11.22)

    /// A tool server's call as Cursor sends it: named only by the second line. The third is its end, with nothing of
    /// the tool's result (here a picture: the model saw it, the client is told `success`).
    const CURSOR_MCP: [&str; 4] = [
        r#"{"sessionUpdate": "tool_call", "toolCallId": "call-63602c4f-2\nfc_6418c086_0", "title": "MCP: tool", "kind": "other", "status": "pending", "rawInput": {}}"#,
        r#"{"sessionUpdate": "tool_call_update", "toolCallId": "call-63602c4f-2\nfc_6418c086_0", "title": "rbxkit: rbx_texture", "rawInput": {"providerIdentifier": "rbxkit", "toolName": "rbx_texture", "args": {"folder": "exp2"}}}"#,
        r#"{"sessionUpdate": "tool_call_update", "toolCallId": "call-63602c4f-2\nfc_6418c086_0", "status": "in_progress"}"#,
        r#"{"sessionUpdate": "tool_call_update", "toolCallId": "call-63602c4f-2\nfc_6418c086_0", "status": "completed", "rawOutput": {"success": true}}"#,
    ];
    const CURSOR_COMMAND: &str = r#"{"sessionUpdate": "tool_call", "toolCallId": "call-b2f33267-1\nfc_93834950_0", "title": "`touch /fridae-probe-am.txt`", "kind": "execute", "status": "pending", "rawInput": {"command": "touch /fridae-probe-am.txt"}}"#;
    /// The request for that command: no `rawInput`, the command in the title, why in `content`.
    const CURSOR_ASKS_COMMAND: &str = r#"{"toolCallId": "call-b2f33267-1\nfc_93834950_0", "title": "`touch /fridae-probe-am.txt`", "kind": "execute", "status": "pending", "content": [{"type": "content", "content": {"type": "text", "text": "Not in allowlist: touch"}}]}"#;
    const CURSOR_EDIT: [&str; 2] = [
        r#"{"sessionUpdate": "tool_call", "toolCallId": "call-fb152736-3\nfc_ec35938f_0", "title": "Edit File", "kind": "edit", "status": "pending", "rawInput": {}}"#,
        r#"{"sessionUpdate": "tool_call_update", "toolCallId": "call-fb152736-3\nfc_ec35938f_0", "title": "Edit `/fridae-probe-am2/x.txt`", "rawInput": {"path": "/fridae-probe-am2/x.txt"}, "locations": [{"path": "/fridae-probe-am2/x.txt"}]}"#,
    ];
    /// The request for a write outside the workspace folders.
    const CURSOR_ASKS_WRITE: &str = r#"{"toolCallId": "call-fb152736-3\nfc_ec35938f_0", "title": "Write /fridae-probe-am2/x.txt", "kind": "edit", "status": "pending", "content": [{"type": "diff", "path": "/fridae-probe-am2/x.txt", "oldText": null, "newText": "x"}]}"#;
    const CURSOR_OPTIONS: &str = r#"[{"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"}, {"optionId": "allow-always", "name": "Allow always", "kind": "allow_always"}, {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"}]"#;

    fn v(line: &str) -> Value {
        serde_json::from_str(line).unwrap()
    }

    #[test]
    fn acp_http_when_advertised_else_bridge() {
        let gemini = crate::app_mcp::Wire { url: "http://127.0.0.1:5/mcp".into(), raw: "k-acp".into(), deferred: true, manager: false };
        assert_eq!(
            servers_param(&json!({}), Some(&gemini), true),
            json!([{"type": "http", "name": "fridae", "url": "http://127.0.0.1:5/mcp", "headers": [{"name": "Authorization", "value": "Bearer k-acp"}, {"name": "fridae-tool-exposure", "value": "deferred-proxy"}]}])
        );
        let exe = crate::paths::current_exe().unwrap().display().to_string();
        let bridge = servers_param(&json!({"rbxkit": {"command": "python3", "args": []}}), Some(&gemini), false);
        assert_eq!(bridge[0]["name"], "rbxkit");
        assert_eq!(
            bridge[1],
            json!({"name": "fridae", "command": exe, "args": ["--mcp-bridge"], "timeoutSeconds": 3900,
                   "env": [{"name": "FRIDAE_MCP_ENDPOINT", "value": "http://127.0.0.1:5/mcp"}, {"name": "FRIDAE_MCP_AUTHORIZATION", "value": "Bearer k-acp"}, {"name": "FRIDAE_MCP_TOOL_EXPOSURE", "value": "deferred-proxy"}]})
        );
        // Cursor takes every tool: no exposure header, no exposure setting
        let cursor = crate::app_mcp::Wire { deferred: false, ..gemini.clone() };
        assert_eq!(servers_param(&json!({}), Some(&cursor), true)[0]["headers"], json!([{"name": "Authorization", "value": "Bearer k-acp"}]));
        let env = servers_param(&json!({}), Some(&cursor), false)[0]["env"].clone();
        assert_eq!(env.as_array().unwrap().len(), 2);
        assert!(!env.to_string().contains("FRIDAE_MCP_TOOL_EXPOSURE"));
        assert_eq!(servers_param(&json!({}), None, true), json!([]));
        // the key never shows in how a Spec is printed
        assert_eq!(format!("{:?}", Some(&gemini)), "Some([redacted])");
    }

    #[test]
    fn the_first_prompt_of_a_session_carries_the_toolbox_instructions() {
        let w = crate::app_mcp::Wire { url: "u".into(), raw: "k".into(), deferred: true, manager: false };
        let first = first_prompt("Rename it", Some(&w), true);
        assert!(first.starts_with("<fridae_toolbox_instructions>") && first.contains("Deferred Fridae tools") && first.ends_with("<user_request>\nRename it\n</user_request>"), "{first}");
        assert_eq!(first_prompt("Rename it", Some(&w), false), "Rename it", "a session that has them is not told again");
        assert_eq!(first_prompt("Rename it", None, true), "Rename it", "no toolbox, nothing about it");
        assert_eq!(first_prompt("/compact", Some(&w), true), "/compact");
        let cursor = crate::app_mcp::Wire { deferred: false, ..w };
        assert!(!first_prompt("x", Some(&cursor), true).contains("Deferred Fridae tools"));
    }

    #[test]
    fn gemini_thought_chunks_emit_thinking_and_in_text_quota_fails_turn() {
        let mut t = Turn::new(&[], None);
        let t1 = t.feed(&json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Checking workspace"}}));
        assert!(matches!(&t1[..], [Out::ThinkingDelta(s)] if s == "Checking workspace"));
        let t2 = t.feed(&json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": " still"}}));
        assert!(matches!(&t2[..], [Out::ThinkingDelta(s)] if s == " still"));

        let d1 = t.feed(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "\n⚠ Individual quota reached. "}}));
        let d2 = t.feed(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Resets in 2h6m48s."}}));
        assert!(matches!(&d1[..], [Out::Thinking(s)] if s == "Checking workspace still"), "thought flushes before first message chunk and quota banner stays suppressed");
        assert!(d2.is_empty(), "quota banner suppressed from deltas");

        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(fin.iter().any(|o| matches!(o, Out::Failed(s) if s.contains("Individual quota reached") && s.contains("2h6m48s"))));
        assert!(!fin.iter().any(|o| matches!(o, Out::Text(_))));
    }

    #[test]
    fn compaction_turns_do_not_emit_empty_turn_error() {
        let errs = |o: &[Out]| o.iter().filter_map(|x| match x { Out::Error(e) => Some(e.clone()), _ => None }).collect::<Vec<_>>();

        // Gemini with compaction_update
        let mut t = Turn::new(&[], None);
        t.feed(&json!({"sessionUpdate": "compaction_update", "status": "completed"}));
        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Gemini with compaction_summary_chunk
        let mut t = Turn::new(&[], None);
        t.feed(&json!({"sessionUpdate": "compaction_summary_chunk"}));
        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Gemini silent compaction (no compaction_update, only usage_update)
        let mut t = Turn::new(&[], None);
        t.compacted = true;
        t.feed(&json!({"sessionUpdate": "usage_update", "used": 45_000, "size": 1_048_576}));
        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Normal empty turns still report the empty-turn error
        let agy_empty = Turn::new(&[], None).finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(agy_empty.iter().any(|o| matches!(o, Out::Error(e) if e == "Gemini ended this turn without saying anything.")));
    }

    #[test]
    fn config_value_in_reads_mode_model_and_thought_level_to_skip_redundant_rpcs() {
        let opts = json!([
            {"id": "mode", "currentValue": "default"},
            {"id": "model", "currentValue": "gemini-3-pro"},
            {"id": "thought_level", "currentValue": "high"}
        ]);
        assert_eq!(config_value_in(&opts, "mode"), Some("default"));
        assert_eq!(config_value_in(&opts, "model"), Some("gemini-3-pro"));
        assert_eq!(config_value_in(&opts, "thought_level"), Some("high"));
        assert_eq!(config_value_in(&opts, "missing"), None);
    }

    #[cfg(unix)]
    #[test]
    fn agy_turn_emits_out_helpers() {
        use std::process::Command;

        struct RecHost(Vec<Out>);
        impl Host for RecHost {
            fn out(&mut self, out: Out) { self.0.push(out); }
            fn heard(&mut self) {}
            fn taken(&mut self) {}
            fn activity(&mut self, _long_tool: bool, _tool_open: bool) {}
            fn began(&mut self) {}
            fn end(&mut self) {}
            fn stopped(&mut self) -> bool { false }
            fn note(&mut self, _text: &str) {}
        }

        let dir = paths::test_dir("acp-helpers-emit");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("stub.sh");
        let body = r#"
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}";;
    *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"S-HELP\"}}";;
    *'"method":"session/set_mode"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";;
    *'"method":"session/prompt"'*)
      echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"S-HELP","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}'
      echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";;
  esac
done
"#;
        std::fs::write(&script, body).unwrap();
        let agy_dir = dir.join("agy-data");

        let outs = {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg(&script);
            let live = Live::start_as(cmd, "k".into(), "test", stray).unwrap();
            let mut r = rules().0;
            r.agent_dir = agy_dir.clone();
            let spec = Spec {
                cwd: dir.clone(),
                servers: json!({}),
                model: None,
                effort: None,
                rules: r,
                pictures: None,
                toolbox: None,
            };
            let mut host = RecHost(Vec::new());
            turn(&live, &spec, None, "hello", None, &mut host);
            live.close();
            host.0
        };
        assert!(
            outs.iter().any(|o| matches!(o, Out::Helpers(p, _) if *p == agy_dir.join("brain").join("S-HELP"))),
            "Gemini ACP turns must start watching the subagent directory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agy_thought_chunk_flushes_buffered_text_before_thinking_delta() {
        let mut t = Turn::new(&[], None);
        let d = t.feed(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Working on it.\nSTATUS: CONTINUE"}}));
        assert!(d.iter().any(|o| matches!(o, Out::TextDelta(_))));
        let th = t.feed(&json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Next thought"}}));
        let text_idx = th.iter().position(|o| matches!(o, Out::Text(s) if s == "Working on it.\nSTATUS: CONTINUE"));
        let think_idx = th.iter().position(|o| matches!(o, Out::ThinkingDelta(s) if s == "Next thought"));
        assert!(text_idx.is_some() && think_idx.is_some() && text_idx < think_idx, "text must flush before thinking delta");
        // Subsequent thought chunks keep accumulating without flushing the active thought buffer.
        let th2 = t.feed(&json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": " more"}}));
        assert!(matches!(&th2[..], [Out::ThinkingDelta(s)] if s == " more"));
        let fin = t.finish(&json!({"stopReason": "end_turn"}));
        assert!(!fin.iter().any(|o| matches!(o, Out::Text(_))), "already-flushed text must not emit again");
    }
}
