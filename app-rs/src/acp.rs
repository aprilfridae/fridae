//! Agent Client Protocol (ACP, JSON-RPC 2.0 over stdio, protocol v1) client for kept-open processes (`agy acp`, `cursor-agent acp`).
//!
//! Handles initialize/session lifecycle, permission gating (`decide`), turn update translation (`Turn`), and cancellation.

use std::{collections::{HashMap, HashSet}, path::{Component, Path, PathBuf}, sync::{Arc, Mutex, Weak, mpsc}, time::{Duration, Instant, SystemTime}};

use serde_json::{Value, json};

use crate::{antigravity::{self, Out}, live::{Line, Live, flush_thought, lock, push_blocked, push_tool_out, push_unique, under_key}, opencode, paths, store_util::clamp_chars, usage};

/// ACP protocol version supported by Fridae.
pub const PROTOCOL: u64 = 1;
/// Whether Fridae auto-approves allowed shell commands in Ask me for Gemini ACP.
pub const COMMANDS_BY_APP: bool = false;
/// Whether `agy acp` prompts before out-of-workspace reads (gating web fetches).
pub const READS_ASKED: bool = true;
/// Compaction slash commands and fallback notice.
pub const COMPACT: &str = "/compact";
pub const CURSOR_COMPACT: &str = "/compress";
pub const NO_COMPACT: &str = "This AI can't compact its chat.";

const WRITERS: &[&str] = &["write_file"];
const READERS: &[&str] = &["read_file"];
const OWN_FOLDER_ONLY: &[&str] = &["generate_image"];
const STOPPED_THERE: &str = "Gemini stopped there.";
const TOOLBOX_TIMEOUT_SECONDS: u64 = 3900;
const COMMANDS_WAIT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 3000 });
const RESUME_AGAIN: Duration = Duration::from_millis(if cfg!(test) { 150 } else { 1000 });
const GEMINI_RENEWED: &str = "Gemini could not find this chat's earlier conversation, so it started a new one, which was handed the chat so far as text (the user's messages and Gemini's replies, without tool steps).";
const LOST_CONVERSATION: &str = "Gemini could not find this chat's earlier conversation, so it started a new one and does not remember the chat so far. Tell it again what matters.";
const CURSOR_RENEWED: &str = "Cursor could not find this chat's earlier conversation, so it started a new one, which was handed the chat so far as text (the user's messages and Cursor's replies, without tool steps).";
const CURSOR_LOST: &str = "Cursor could not find this chat's earlier conversation, so it started a new one and does not remember the chat so far. Tell it again what matters.";

/// Which ACP agent backs a kept process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Agent {
    #[default]
    Agy,
    Cursor,
}

// ------------------------------------------------------------------ the gate

/// Per-turn permission policy for ACP `session/request_permission` decisions.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub full: bool,
    pub agent_id: String,
    pub servers: Vec<String>,
    pub writes: Vec<PathBuf>,
    pub reads: Vec<PathBuf>,
    pub protected: Vec<PathBuf>,
    pub hidden_in: Vec<PathBuf>,
    pub secrets: Vec<PathBuf>,
    pub agent_dir: PathBuf,
    pub images: bool,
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

fn never_written(p: &Path, rules: &Rules, holding: bool) -> bool {
    let lp = low(p);
    let places: Vec<String> = rules.protected.iter().map(|q| low(&paths::real_as_far_as_exists(q))).collect();
    if places.iter().any(|q| under(&lp, q) || (holding && under(q, &lp))) { return true; }
    rules.hidden_in.iter().any(|h| {
        let lh = low(&paths::real_as_far_as_exists(h));
        if lh.is_empty() { return false; }
        if holding && under(&lh, &lp) { return true; }
        match Path::new(&lp).strip_prefix(&lh).ok().and_then(|rest| rest.components().next()) {
            Some(Component::Normal(first)) => first.to_string_lossy().starts_with('.') || first == "library",
            _ => false,
        }
    })
}

fn ask_me_never(p: &Path) -> Option<&'static str> {
    p.components().find_map(|c| {
        let name = c.as_os_str().to_string_lossy().to_lowercase();
        paths::ASK_ME_NEVER_UNDER.iter().copied().find(|n| *n == name)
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
    for l in tool["locations"].as_array().into_iter().flatten() {
        texts.push(l["path"].as_str().ok_or(())?.to_string());
    }
    for c in tool["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "diff") {
        texts.push(c["path"].as_str().ok_or(())?.to_string());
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
    let t = tool["title"].as_str().filter(|t| !t.trim().is_empty()).or(tool["name"].as_str()).unwrap_or("something");
    opencode::visible(&clamp_chars(t, 120))
}

fn server_tool<'a>(name: &'a str, servers: &'a [String]) -> Option<(&'a str, &'a str)> {
    let rest = name.strip_prefix("mcp_")?;
    let mut by_len: Vec<&String> = servers.iter().collect();
    by_len.sort_by_key(|s| std::cmp::Reverse(s.len()));
    by_len
        .into_iter()
        .find_map(|s| rest.strip_prefix(s.as_str()).and_then(|t| t.strip_prefix('_')).filter(|t| !t.is_empty()).map(|t| (s.as_str(), t)))
        .filter(|(server, tool)| *server != "rbxkit" || tool.starts_with("rbx_"))
}

fn once_card(agent_id: &str, text: &str, reason: &str) -> Out {
    let no = opencode::not_offered(text);
    let card = vec![json!({"command": text, "shown": opencode::visible(text), "reason": reason, "once": no.is_none(), "no_once": no})];
    opencode::note_refused(agent_id, &card);
    Out::Refused(card)
}

fn lookup_text(tool: &Value) -> String {
    let raw = &tool["rawInput"];
    let what = ["Url", "url", "query", "Query"].iter().find_map(|k| raw[*k].as_str()).map(str::to_string).unwrap_or_else(|| raw.to_string());
    format!("web lookup: {}", clamp_chars(&what, 250))
}

/// Evaluates an ACP `session/request_permission` `toolCall` against `rules` and `allowed` programs.
pub fn decide(tool: &Value, rules: &Rules, session: &str, allowed: &[String]) -> Verdict {
    let nope = |m: String| Verdict::refuse(format!("{m} {STOPPED_THERE}"));
    if !tool.is_object() || tool["toolCallId"].as_str().is_none_or(str::is_empty) {
        return nope("Gemini asked to do something Fridae could not read, so it was refused.".into());
    }
    let (what, name, kind, raw) = (shown(tool), tool["name"].as_str().unwrap_or(""), tool["kind"].as_str().unwrap_or(""), &tool["rawInput"]);
    if !(raw.is_object() || raw.is_null()) {
        return nope(format!("Gemini asked to use \"{what}\" in a way Fridae could not read, so it was refused."));
    }
    if kind == "switch_mode" {
        return nope(format!("Gemini asked to change how it asks before its steps (\"{what}\"), which Fridae never lets it, so it was refused."));
    }
    if let Some((server, t)) = server_tool(name, &rules.servers) {
        if let Some(code) = opencode::RUNS_CODE.iter().find(|c| server == "rbxkit" && t == **c).filter(|c| !rules.full && !allowed.iter().any(|a| a == **c)) {
            return Verdict {
                allow: false,
                outs: vec![Out::Blocked(vec![opencode::code_tool_card(code)])],
                note: Some(format!("[Fridae did not run {code} in your last turn, and the turn ended there: it runs code, as a command does, and the user has not allowed it. The user was shown it and may allow it. Do not try it another way.]")),
            };
        }
        return Verdict::allow();
    }
    if (OWN_FOLDER_ONLY.contains(&name) || (name == "invoke_subagent" && raw["TypeName"] == "image-generator")) && !rules.images {
        return nope("Gemini asked to generate an image, which you have switched off for agents in Setup, Images (\"Agents may generate images with Gemini\"), so it was refused.".into());
    }
    let command = raw["CommandLine"].as_str();
    let is_command = command.is_some() || kind == "execute" || name == "run_command";
    let writes = matches!(kind, "edit" | "delete" | "move") || WRITERS.contains(&name);
    let reads = !writes && (matches!(kind, "read" | "search") || READERS.contains(&name));
    let named = named_paths(tool, rules.full.then(|| rules.writes.first().map(PathBuf::as_path)).flatten());
    let scratch = rules.agent_dir.join("brain").join(session);
    let own_scratch = |p: &Path| !session.is_empty() && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && inside(p, &scratch);
    let own = |p: &Path| !own_scratch(p) && never_written(p, rules, true);
    let secret = |p: &Path| {
        let lp = low(p);
        !own_scratch(p) && rules.secrets.iter().map(|q| low(&paths::real_as_far_as_exists(q))).any(|q| under(&lp, &q) || (kind == "search" && under(&q, &lp)))
    };
    if let Ok(found) = &named && let Some(p) = found.iter().find(|p| secret(p)) {
        return nope(format!("Gemini tried to use {}, where Fridae keeps a sign-in or a key, which no AI may read or change, so it was refused.", p.display()));
    }
    if is_command {
        if rules.full { return Verdict::allow(); }
        let Some(command) = command.filter(|c| !c.trim().is_empty()) else {
            return nope(format!("Gemini asked to run a command Fridae could not read (\"{what}\"), so it was refused."));
        };
        let request = [command.to_string()];
        if opencode::take_once(&rules.agent_id, "shell", &request, if COMMANDS_BY_APP { allowed } else { &[] }) {
            return Verdict::allow();
        }
        let d = opencode::decide("shell", &request, allowed);
        if d.once && COMMANDS_BY_APP { return Verdict::allow(); }
        let mut outs = Vec::new();
        if d.once {
            outs.push(once_card(&rules.agent_id, command, "Fridae cannot check how Gemini's own shell would run it, so on Gemini every command is asked about, also for programs you have allowed."));
        }
        if !d.blocked.is_empty() { outs.push(Out::Blocked(d.blocked)); }
        if !d.refused.is_empty() {
            opencode::note_refused(&rules.agent_id, &d.refused);
            outs.push(Out::Refused(d.refused));
        }
        if outs.is_empty() {
            outs.push(Out::Error(format!("Gemini tried to run a command that is not allowed here (\"{what}\"). {STOPPED_THERE}")));
        }
        return Verdict {
            allow: false,
            outs,
            note: Some(format!("[Fridae did not run this command of your last turn, and the turn ended there: {}. The user was shown it and may allow it. Do not try it another way.]", clamp_chars(command, 300))),
        };
    }
    let Ok(paths) = named else {
        return nope(format!("Gemini asked to use \"{what}\" on a path Fridae could not check, so it was refused."));
    };
    if rules.full && reads { return Verdict::allow(); }
    if writes && paths.is_empty() {
        return nope(format!("Gemini asked to change a file without saying which (\"{what}\"), so it was refused."));
    }
    if (rules.full || writes) && let Some(p) = paths.iter().find(|p| own(p)) {
        return nope(format!("Gemini tried to write {}, which no AI's file tools may change (Fridae's own files, hidden files in your home folder), so it was refused.", p.display()));
    }
    if rules.full { return Verdict::allow(); }
    if writes {
        if let Some((p, n)) = paths.iter().filter(|p| !own_scratch(p)).find_map(|p| ask_me_never(p).map(|n| (p, n))) {
            return nope(format!("Gemini tried to write {}, inside a {n} folder, which no file tool may change in Ask me (what is written there can run when an allowed program does), so it was refused.", p.display()));
        }
        return match paths.iter().find(|p| !(rules.writes.iter().any(|d| inside(p, d)) || own_scratch(p))) {
            Some(p) => Verdict::refuse(format!("Gemini tried to write {}, which is outside this chat's folder, so it was refused. {STOPPED_THERE} In Ask me it writes only in the chat's own folder or its game.", p.display())),
            None => Verdict::allow(),
        };
    }
    if reads {
        let may = |p: &Path| (rules.writes.iter().chain(&rules.reads).any(|d| inside(p, d)) && !never_written(p, rules, false)) || own_scratch(p);
        if paths.is_empty() {
            return nope(format!("Gemini asked to read something without saying where (\"{what}\"), so it was refused."));
        }
        return match paths.iter().find(|p| !may(p)) {
            Some(p) => nope(format!("Gemini tried to read {}, which is outside this chat's folders, so it was refused.", p.display())),
            None => Verdict::allow(),
        };
    }
    if kind == "fetch" && paths.is_empty() {
        if READS_ASKED { return Verdict::allow(); }
        let text = lookup_text(tool);
        if opencode::take_exact(&rules.agent_id, &text) { return Verdict::allow(); }
        let card = once_card(&rules.agent_id, &text, "on this connection Gemini can read files anywhere on this computer without asking, so what it sends to the web is asked about each time.");
        return Verdict { allow: false, outs: vec![card], note: Some("[Fridae did not let your last turn look something up on the web, and the turn ended there. The user was shown it and may allow it.]".into()) };
    }
    let plain_name = matches!(&raw["ImageName"], Value::Null) || raw["ImageName"].as_str().is_some_and(|n| !n.contains(['/', '\\']) && !n.contains(".."));
    if OWN_FOLDER_ONLY.contains(&name) && plain_name && paths.iter().all(|p| own_scratch(p)) { return Verdict::allow(); }
    Verdict::refuse(format!("Gemini asked to use \"{what}\", which Fridae does not let it do in Ask me, so it was refused. {STOPPED_THERE} Ask again, and tell it to use the building tools."))
}

fn answer(options: &Value, allow: bool) -> Value {
    let pick = |kind: &str| options.as_array().into_iter().flatten().find(|o| o["kind"] == kind).and_then(|o| o["optionId"].as_str()).map(str::to_string);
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
    let update = m["params"]["update"]["sessionUpdate"].as_str().unwrap_or("");
    m["method"] == "session/request_permission" || (m["method"] == "session/update" && matches!(update, "tool_call" | "agent_message_chunk" | "agent_thought_chunk"))
}

fn config_value_in<'a>(options: &'a Value, id: &str) -> Option<&'a str> { options.as_array()?.iter().find(|o| o["id"] == id)?.get("currentValue")?.as_str() }

fn reported_model(r: &Value) -> Option<&str> {
    config_value_in(&r["configOptions"], "model").or_else(|| r["models"]["currentModelId"].as_str()).filter(|m| !m.is_empty())
}
fn mode_in(options: &Value) -> Option<&str> { config_value_in(options, "mode") }

/// Translates one ACP turn's `session/update` notifications into normalized `Out` events.
#[derive(Default)]
pub struct Turn {
    agent: Agent,
    full: bool,
    kinds: HashMap<String, String>,
    commands: HashMap<String, String>,
    named: HashSet<String>,
    tools: HashMap<String, String>,
    blocked: Vec<Value>,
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
}

impl Turn {
    #[cfg(test)]
    pub fn new(servers: &[String], pictures: Option<&Path>) -> Turn { Turn::of(Agent::Agy, false, servers, pictures) }
    pub fn of(agent: Agent, full: bool, servers: &[String], pictures: Option<&Path>) -> Turn {
        Turn { agent, full, servers: servers.to_vec(), pictures: pictures.map(Path::to_path_buf), ..Default::default() }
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
        let Some(text) = self.pictures.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) else { return Vec::new() };
        let lines: Vec<&str> = text.lines().collect();
        let fresh = lines.get(self.pictures_seen..).unwrap_or(&[]);
        self.pictures_seen = lines.len();
        let named: Vec<String> = fresh.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .flat_map(|v| v["images"].as_array().cloned().unwrap_or_default())
            .filter_map(|p| p.as_str().map(str::to_string)).collect();
        antigravity::pictures_in(&named.join("\n"))
    }

    fn track_tool_status(&mut self, id: &str, status: &str, our_tool: Option<&str>, check_generated: bool, out: &mut Vec<Out>) {
        match status {
            "completed" | "failed" => {
                self.open.remove(id);
                self.long.remove(id);
                if our_tool.is_some_and(|t| t.starts_with("rbx_")) {
                    let pictures = self.new_pictures();
                    if !pictures.is_empty() && status == "completed" { out.push(Out::Pictures(pictures)); }
                }
                if check_generated { self.generated(false, out); }
            }
            _ => {
                self.open.insert(id.to_string());
                if our_tool.is_some_and(paths::waits_long) { self.long.insert(id.to_string()); }
            }
        }
    }

    fn flush_text(&mut self, out: &mut Vec<Out>) {
        let text = std::mem::take(&mut self.text);
        let flushed_before = std::mem::replace(&mut self.lead_flushed, false);
        if text.trim().is_empty() { return; }
        if self.agent == Agent::Agy
            && let Some(quota) = antigravity::quota_in_text(&text)
        {
            self.quota_err.get_or_insert(quota);
            return;
        }
        if !flushed_before && self.agent == Agent::Agy { out.push(Out::TextDelta(text.clone())); }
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
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                if let Some(piece) = u["content"]["text"].as_str().filter(|_| u["content"]["type"] == "text") {
                    flush_thought(&mut self.thought_buf, &mut out);
                    self.began = true;
                    antigravity::stream_text_delta(&mut self.text, &mut self.lead_flushed, piece, self.agent == Agent::Agy, &mut out);
                }
            }
            "agent_thought_chunk" => {
                let first = !std::mem::replace(&mut self.thought, true);
                let piece = u["content"]["text"].as_str().or_else(|| u["content"].as_str()).filter(|s| !s.is_empty());
                if self.agent == Agent::Cursor {
                    self.flush(&mut out);
                } else {
                    if !self.text.is_empty() {
                        self.flush_text(&mut out);
                    }
                    if first && piece.is_none() {
                        out.push(Out::Starting("thinking"));
                    }
                }
                if let Some(p) = piece {
                    self.thought_buf.push_str(p);
                    out.push(Out::ThinkingDelta(p.to_string()));
                }
            }
            "tool_call" | "tool_call_update" if self.agent == Agent::Cursor => self.cursor_tool(u, &mut out),
            "current_mode_update" if self.agent == Agent::Cursor => {}
            "tool_call" | "tool_call_update" => {
                let Some(id) = u["toolCallId"].as_str().filter(|s| !s.is_empty()) else { return out };
                self.began = true;
                let name = u["name"].as_str().filter(|n| !n.is_empty()).or(u["title"].as_str()).unwrap_or("");
                let servers = self.servers.clone();
                let ours = server_tool(name, &servers);
                if self.seen.insert(id.to_string()) {
                    self.flush(&mut out);
                    let housekeeping = u["rawInput"]["Path"].as_str().or(u["locations"][0]["path"].as_str()).is_some_and(|p| p.replace('\\', "/").contains("/antigravity-cli/mcp/"));
                    let image = name == "invoke_subagent" && u["rawInput"]["TypeName"] == "image-generator";
                    match ours {
                        Some((server, tool)) => out.push(Out::ToolArgs(format!("mcp__{server}__{tool}"), u["rawInput"].clone())),
                        None if image => out.push(Out::Tool("generate_image".into())),
                        None if !name.is_empty() && !housekeeping => push_tool_out(&mut out, name.to_string(), tool_detail(&u["rawInput"], u["title"].as_str(), name)),
                        None => {}
                    }
                }
                self.track_tool_status(id, u["status"].as_str().unwrap_or(""), ours.map(|(_, t)| t), true, &mut out);
            }
            "usage_update" => {
                if let Some(used) = u["used"].as_u64() {
                    out.push(Out::Context { used, max: u["size"].as_u64().filter(|n| *n > 0) });
                }
                self.generated(false, &mut out);
            }
            "compaction_update" => {
                self.compacted = true;
                let (state, error) = match u["status"].as_str().unwrap_or("") {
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
                if self.agent != Agent::Cursor && mode_in(&u["configOptions"]).is_some_and(|m| m != "default") {
                    self.mode_lost = true;
                }
                if let Some(model) = reported_model(u) { out.push(Out::Model(model.into())); }
            }
            "current_mode_update" if u["currentModeId"].as_str().is_some_and(|m| m != "default") => self.mode_lost = true,
            _ => {}
        }
        out
    }

    fn cursor_tool(&mut self, u: &Value, out: &mut Vec<Out>) {
        let Some(id) = u["toolCallId"].as_str().filter(|s| !s.is_empty()) else { return };
        self.began = true;
        if self.seen.insert(id.to_string()) { self.flush(out); }
        if let Some(k) = u["kind"].as_str().filter(|k| !k.is_empty()) { self.kinds.insert(id.to_string(), k.to_string()); }
        let raw = &u["rawInput"];
        if let Some(c) = raw["command"].as_str().filter(|c| !c.trim().is_empty()) {
            self.commands.insert(id.to_string(), c.to_string());
        }
        if let Some(tool) = raw["toolName"].as_str().filter(|t| !t.is_empty()) {
            let server = raw["providerIdentifier"].as_str().or(raw["serverIdentifier"].as_str()).unwrap_or("");
            self.tools.insert(id.to_string(), if server.is_empty() { tool.to_string() } else { format!("mcp__{server}__{tool}") });
        }
        let ours = self.tools.get(id).and_then(|n| n.strip_prefix("mcp__")).and_then(|n| n.split_once("__")).filter(|(server, _)| self.servers.iter().any(|s| s == server)).map(|(_, tool)| tool.to_string());
        if !self.named.contains(id) {
            if let Some(name) = self.tools.get(id) {
                self.named.insert(id.to_string());
                out.push(Out::ToolArgs(name.clone(), raw["args"].clone()));
            } else if let Some(label) = match self.kinds.get(id).map(String::as_str).unwrap_or("") {
                "execute" => Some("run_command"),
                "edit" => Some("Edit"),
                "delete" => Some("Delete"),
                "move" => Some("Move"),
                "read" => Some("Read"),
                "search" => Some("Grep"),
                "fetch" => Some("WebFetch"),
                _ => None,
            } {
                self.named.insert(id.to_string());
                push_tool_out(out, label.into(), tool_detail(raw, u["title"].as_str(), ""));
            }
        }
        self.track_tool_status(id, u["status"].as_str().unwrap_or(""), ours.as_deref(), false, out);
    }

    fn cursor_request(&mut self, tool: &Value) -> Verdict {
        let id = tool["toolCallId"].as_str().unwrap_or("");
        let kind = tool["kind"].as_str().or(self.kinds.get(id).map(String::as_str)).unwrap_or("");
        if kind == "execute" && !self.full {
            let titled = tool["title"].as_str().map(str::trim).and_then(|t| t.strip_prefix('`')).and_then(|t| t.strip_suffix('`')).map(str::to_string);
            let command = self.commands.get(id).cloned().or(titled).unwrap_or_default();
            let missing: Vec<String> = tool["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["content"]["text"].as_str()?.trim().strip_prefix("Not in allowlist:"))
                .flat_map(|list| list.split(',').filter_map(paths::program_name))
                .collect();
            if !command.is_empty() {
                for name in if missing.is_empty() { paths::program_name(&command).into_iter().collect() } else { missing } {
                    push_blocked(&mut self.blocked, &name, &command);
                }
            }
        }
        self.refused = true;
        self.began = true;
        Verdict { allow: false, outs: Vec::new(), note: None }
    }

    /// Translates the final `session/prompt` response into usage, error/stop events, and `Out::Finished`.
    pub fn finish(&mut self, answer: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        self.flush(&mut out);
        let cursor = self.agent == Agent::Cursor;
        let label = if cursor { "Cursor" } else { "Gemini" };
        if cursor && !self.blocked.is_empty() { out.push(Out::Blocked(std::mem::take(&mut self.blocked))); }
        if let Some(e) = answer.get("error") {
            let said = said_in(e);
            let msg = if signed_out(e) {
                (if cursor { crate::cursor::SIGNED_OUT } else { antigravity::SIGNED_OUT }).to_string()
            } else if said.is_empty() {
                format!("{label} could not run this message.")
            } else {
                format!("{label} could not run this message: {said}")
            };
            out.extend([Out::Failed(msg), Out::Finished]);
            return out;
        }
        if !cursor && let Some(quota) = self.quota_err.take() {
            out.extend([Out::Failed(quota), Out::Finished]);
            return out;
        }
        let r = &answer["result"];
        if cursor {
            if self.began || self.thought { out.push(Out::Usage(usage::Turn::not_reported())); }
        } else {
            self.generated(true, &mut out);
            if r["usage"].is_object() { out.push(Out::Usage(usage::Turn::from_agy_acp(&r["usage"]))); }
        }
        match r["stopReason"].as_str().unwrap_or("") {
            "end_turn" => {
                let empty = !self.said && !self.compacted && self.seen.is_empty() && (cursor || (!self.refused && !self.generated_pics));
                if empty {
                    out.push(Out::Error(format!("{label} ended this turn without saying anything.")));
                }
            }
            "cancelled" => {}
            "refusal" => out.push(Out::Failed(format!("{label} refused this message: its usage limit was reached, or it would not answer. Try again once the limit resets."))),
            other => out.push(Out::Error(format!("{label} stopped: {}.", if other.is_empty() { "no reason given" } else { other }))),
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
    e.as_str().or(e["message"].as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn command_names(u: &Value) -> Vec<String> {
    u["availableCommands"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).map(|n| n.trim_start_matches('/').to_string()).collect()
}

fn signed_out(error: &Value) -> bool {
    let m = format!("{} {}", error["message"].as_str().unwrap_or(""), error["data"]["message"].as_str().unwrap_or("")).to_lowercase();
    ["authentication required", "not authenticated", "please sign in", "login required", "not logged in", "agent login"].iter().any(|k| m.contains(k))
}

fn said_in(error: &Value) -> String {
    error["data"]["message"].as_str().filter(|m| !m.trim().is_empty()).or(error["message"].as_str()).unwrap_or("").trim().to_string()
}

// ------------------------------------------------------------------ the client

/// Launch/turn specification for a kept ACP process.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub agent: Agent,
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
    let exe = paths::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let mut env = vec![json!({"name": "FRIDAE_MCP_ENDPOINT", "value": w.url}), json!({"name": "FRIDAE_MCP_AUTHORIZATION", "value": w.authorization()})];
    if w.deferred {
        env.push(json!({"name": "FRIDAE_MCP_TOOL_EXPOSURE", "value": "deferred-proxy"}));
    }
    json!({"name": crate::app_mcp::SERVER_NAME, "command": exe, "args": ["--mcp-bridge"], "env": env, "timeoutSeconds": TOOLBOX_TIMEOUT_SECONDS})
}

fn first_prompt(text: &str, toolbox: Option<&crate::app_mcp::Wire>, fresh: bool) -> String {
    match toolbox {
        Some(w) if fresh => crate::app_mcp::instructions::prompt_prefix_for(text, w.deferred),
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
            let url = s["url"].as_str().filter(|u| !u.is_empty())?;
            let headers: Vec<Value> = s["headers"].as_object().into_iter().flatten()
                .filter_map(|(k, v)| v.as_str().map(|val| json!({"name": k, "value": val})))
                .collect();
            return Some(json!({"type": "http", "name": name, "url": url, "headers": headers}));
        }
        let env: Vec<Value> = s["env"].as_object().into_iter().flatten().map(|(k, v)| json!({"name": k, "value": v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())})).collect();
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
    fn activity(&mut self, long_tool: bool, tool_open: bool);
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

fn rpc_req(id: u32, method: &str, params: Value) -> Value {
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
#[cfg_attr(test, allow(dead_code))]
pub fn initialize_standby(live: &Arc<Live>) -> bool {
    let rx = live.lines();
    let id = live.next_request();
    if live.write(&rpc_req(id, "initialize", hello_params())).is_err() { return false; }
    let until = Instant::now() + Duration::from_secs(15);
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
    agent: Agent,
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
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut saw_replay = false;
        loop {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else { return Err(CallError::Closed) };
            let wait = if method == "session/load" && saw_replay { left.min(Duration::from_secs(2)) } else { left };
            let line = match rx.recv_timeout(wait) {
                Ok(l) => l,
                Err(mpsc::RecvTimeoutError::Timeout) if method == "session/load" && saw_replay => return Ok(json!({})),
                Err(_) => return Err(CallError::Closed),
            };
            let Some(m) = parse_rpc(line) else { continue };
            self.host.activity(false, false);
            if m["method"].is_string() {
                if !m["id"].is_null() {
                    self.refuse_request(&m);
                } else if m["params"]["update"]["sessionUpdate"] == "available_commands_update" {
                    self.commands = Some(command_names(&m["params"]["update"]));
                } else if self.agent == Agent::Agy && mode_in(&m["params"]["update"]["configOptions"]).is_some_and(|mode| mode != "default") && method == "session/set_config_option" {
                    return Err(CallError::Closed);
                } else if method == "session/load" && m["method"] == "session/update" {
                    saw_replay = true;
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

    fn mode_ok(&self, settled: &Value) -> bool {
        self.agent == Agent::Cursor || !mode_in(&settled["configOptions"]).is_some_and(|m| m != "default")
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
    error["message"].as_str().is_some_and(|m| m.contains("Failed to read session"))
}

fn cursor_lost(error: &Value) -> bool {
    let said = said_in(error).to_lowercase();
    said.contains("session") && said.contains("not found")
}

/// True if `text` is a lost/renewed conversation notice that should remain visible during compaction.
pub fn is_conversation_notice(text: &str) -> bool {
    matches!(text, GEMINI_RENEWED | LOST_CONVERSATION | CURSOR_RENEWED | CURSOR_LOST)
}

/// Runs one turn on a kept ACP process (initializing/resuming if needed, then streaming `session/prompt`).
pub fn turn(live: &Arc<Live>, spec: &Spec, resume: Option<&str>, text: &str, fresh: Option<&str>, host: &mut dyn Host) -> End {
    let mut text = text;
    let rx = live.lines();
    let cursor = spec.agent == Agent::Cursor;
    let mut c = Client { live, host, agent: spec.agent, commands: None };
    let gone = |c: &mut Client, unfit: bool| {
        c.host.end();
        End { ended: true, unfit, background: false }
    };
    let known = live.state().and_then(|s| s.downcast::<Session>().ok());
    let pre_init = known.is_none().then(|| live.state().and_then(|s| s.downcast::<PreInit>().ok()).map(|p| (p.0, p.1))).flatten();
    let new_session = known.is_none();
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
                    if config_id == "model" { *lock(&s.reported_model) = reported_model(&settled).map(str::to_string); }
                    need_mode_check = true;
                }
            }
            if need_mode_check && !c.mode_ok(&settled) { return gone(&mut c, false); }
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
                    let mut tried = c.call(&rx, if cursor { "session/load" } else { "session/resume" }, place(Some(id)));
                    if !cursor && matches!(&tried, Err(CallError::Rpc(e)) if !signed_out(e)) {
                        std::thread::sleep(RESUME_AGAIN);
                        tried = c.call(&rx, "session/resume", place(Some(id)));
                    }
                    match tried {
                        Err(CallError::Rpc(e)) if if cursor { cursor_lost(&e) } else { lost_session(&e) } => {
                            let (renewed, lost) = if cursor { (CURSOR_RENEWED, CURSOR_LOST) } else { (GEMINI_RENEWED, LOST_CONVERSATION) };
                            c.host.out(Out::Error(if let Some(first) = fresh { text = first; renewed } else { lost }.into()));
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
                Ok(r) => match r["sessionId"].as_str().filter(|s| !s.is_empty()).map(str::to_string) {
                    Some(id) => {
                        c.host.heard();
                        let init_model = reported_model(&r).map(str::to_string);
                        let init_thought = config_value_in(&r["configOptions"], "thought_level").map(str::to_string);
                        (id, r, init_model, init_thought)
                    }
                    None => return gone(&mut c, false),
                },
                Err(CallError::Rpc(e)) if signed_out(&e) => {
                    c.host.heard();
                    c.out_all(vec![Out::Failed(if cursor { crate::cursor::SIGNED_OUT } else { antigravity::SIGNED_OUT }.into()), Out::Finished]);
                    return gone(&mut c, false);
                }
                Err(_) => return gone(&mut c, false),
            };
            if !cursor && c.call(&rx, "session/set_mode", json!({"sessionId": id, "modeId": "default"})).is_err() {
                return gone(&mut c, false);
            }
            let mut effective_model = init_model.clone();
            for (want, init_val, config_id) in [(&spec.model, &init_model, "model"), (&spec.effort, &init_thought, "thought_level")] {
                if let Some(val) = want && (cursor || init_val.as_deref() != Some(val.as_str()))
                    && let Err(unfit) = c.set_config(&rx, &id, config_id, val, &mut settled)
                {
                    return gone(&mut c, unfit);
                }
                if let Some(model) = reported_model(&settled) { effective_model = Some(model.to_string()); }
                else if config_id == "model" && want.is_some() && want != init_val { effective_model = None; }
            }
            if !c.mode_ok(&settled) { return gone(&mut c, false); }
            let s = Arc::new(Session {
                id, can_close, commands: Mutex::new(c.commands.take()),
                model: Mutex::new(spec.model.clone()), effort: Mutex::new(spec.effort.clone()),
                reported_model: Mutex::new(effective_model),
            });
            live.set_state(s.clone());
            let (weak, sid): (Weak<Live>, String) = (Arc::downgrade(live), s.id.clone());
            live.set_stopper(Box::new(move || weak.upgrade().is_some_and(|l| l.write(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": sid}})).is_ok())));
            s
        }
    };
    c.host.out(Out::Conversation(session.id.clone()));
    let cmds = lock(&session.commands).clone();
    if let Some(list) = cmds { c.host.out(Out::Commands(list)); }
    if let Some(m) = lock(&session.reported_model).clone() {
        c.host.out(Out::Model(if cursor { crate::cursor::kept_model_name(&m) } else { m }));
    }
    if text.trim() == COMPACT && !cursor {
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
    let is_compact = text.trim() == if cursor { CURSOR_COMPACT } else { COMPACT };
    let began = SystemTime::now();
    let prompt = live.next_request();
    let text = first_prompt(text, spec.toolbox.as_ref(), new_session);
    if !c.send(&rpc_req(prompt, "session/prompt", json!({"sessionId": session.id, "prompt": [{"type": "text", "text": text}]}))) {
        return gone(&mut c, false);
    }
    let mut t = Turn::of(spec.agent, spec.rules.full, &spec.rules.servers, spec.pictures.as_deref());
    t.compacted = is_compact;
    if let Some(dir) = antigravity::conversation_dir(&spec.rules.agent_dir, &session.id).filter(|_| !cursor) {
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
            let v = if cursor { t.cursor_request(&p["toolCall"]) } else { decide(&p["toolCall"], &spec.rules, &session.id, &paths::allowed_commands()) };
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
            if matches!(u["sessionUpdate"].as_str().unwrap_or(""), "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "compaction_update" | "compaction_summary_chunk") || u["used"].as_u64().is_some_and(|n| n > 0) {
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
        c.host.activity(t.long_open(), t.tool_open());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(full: bool) -> (Rules, PathBuf) {
        let root = paths::test_dir("acp-gate");
        for d in ["ws/sub", "ws/.git/hooks", "ws/nested/.git", "kit", "work/chats", "home/.ssh", "home/Library", "home/games", "gemini/antigravity-cli/brain/s-1", "attachments"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("kit/config.json"), "{}").unwrap();
        let r = Rules {
            full,
            agent_id: "gate-chat".into(),
            servers: vec!["rbxkit".into(), "Roblox_Studio".into()],
            writes: vec![root.join("ws")],
            reads: vec![root.join("kit"), root.join("attachments")],
            protected: vec![root.join("kit/config.json"), root.join("work/chats"), root.join("work/usage.jsonl"), root.join("ws/.agents/mcp_config.json")],
            hidden_in: vec![root.join("home")],
            secrets: vec![root.join("support/github"), root.join("support/settings.json")],
            agent_dir: root.join("gemini/antigravity-cli"),
            images: true,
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

    /// agy's file read, as recorded.
    fn read(path: &Path) -> Value {
        call("read_file", "read", json!({"Path": path}), &[path])
    }

    fn said(v: &Verdict) -> String {
        v.outs.iter().map(|o| match o {
            Out::Error(t) => t.clone(),
            Out::Blocked(c) => format!("blocked {}", Value::Array(c.clone())),
            Out::Refused(c) => format!("refused {}", Value::Array(c.clone())),
            _ => String::new(),
        }).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_place_that_holds_a_sign_in_is_never_read_in_any_mode() {
        for full in [false, true] {
            let (mut r, root) = rules(full);
            std::fs::create_dir_all(root.join("support/github")).unwrap();
            std::fs::write(root.join("support/github/token"), "gho_x").unwrap();
            // the gate is the same whatever the chat's folders: even one that holds the sign-in's folder
            r.reads.push(root.join("support"));
            let token = root.join("support/github/token");
            for tool in [read(&token), call("grep_search", "search", json!({"SearchPath": root.join("support/github")}), &[]), write(&token), call("view_file", "other", json!({"AbsolutePath": token}), &[])] {
                let v = decide(&tool, &r, "s-1", &[]);
                assert!(!v.allow && said(&v).contains("sign-in or a key"), "full {full}: {tool}: {}", said(&v));
            }
            // in any case of letters, and a secret file (as the settings with the Gemini key) too
            let upper = PathBuf::from(token.display().to_string().replace("github/token", "GITHUB/TOKEN"));
            assert!(!decide(&read(&upper), &r, "s-1", &[]).allow);
            assert!(!decide(&read(&root.join("support/settings.json")), &r, "s-1", &[]).allow);
            // a search over a folder that holds it, and a neighbour that is no secret
            assert!(!decide(&call("grep_search", "search", json!({"SearchPath": root.join("support")}), &[]), &r, "s-1", &[]).allow);
            assert!(decide(&read(&root.join("kit/readme.md")), &r, "s-1", &[]).allow, "full {full}");
        }
    }

    #[test]
    fn ask_me_lets_through_the_apps_tools_and_writes_in_the_workspace_only() {
        let (r, root) = rules(false);
        let ok = |t: &Value| decide(t, &r, "s-1", &[]).allow;
        // the app's own tool servers, by agy's names for their tools (both recorded)
        assert!(ok(&call("mcp_rbxkit_rbx_board", "other", json!({"action": "list"}), &[])));
        assert!(ok(&call("mcp_Roblox_Studio_get_studio_state", "other", json!({}), &[])));
        // another server's tool (one of the user's own in agy's settings), and one whose name only starts like the app's
        for other in ["mcp_other_do", "mcp_rbxkit_x_do", "mcp_rbxkit_extra_rbx_board", "mcp_Roblox_tool"] {
            let v = decide(&call(other, "other", json!({}), &[]), &r, "s-1", &[]);
            assert!(!v.allow && said(&v).contains("does not let it do in Ask me"), "{other}: {}", said(&v));
        }
        // a write inside the workspace, a new file in a folder of it; content that starts like a path is no path
        assert!(ok(&write(&root.join("ws/note.txt"))));
        assert!(ok(&write(&root.join("ws/sub/deep/new.lua"))));
        // outside it: the kit, the home folder, another chat's folder
        for p in ["kit/readme.md", "other/x.txt", "ws-other/x.txt", "home/games/x.txt"] {
            let v = decide(&write(&root.join(p)), &r, "s-1", &[]);
            assert!(!v.allow && said(&v).contains("outside this chat's folder"), "{p}: {}", said(&v));
            assert!(v.note.is_some_and(|n| n.contains("refused")), "the agent is told with the next message");
        }
        // its own scratch folder for this conversation, and no other conversation's
        assert!(ok(&write(&root.join("gemini/antigravity-cli/brain/s-1/task.md"))));
        assert!(!ok(&write(&root.join("gemini/antigravity-cli/brain/s-2/task.md"))));
        assert!(!ok(&write(&root.join("gemini/antigravity-cli/settings.json"))));
        // anything else the app does not know, and a change of the mode in which every step asks
        assert!(!ok(&call("browser_subagent", "other", json!({"Task": "open a page"}), &[])));
        assert!(!ok(&call("command_status", "other", json!({"CommandId": "c1"}), &[])), "a name no recording has");
    }

    #[test]
    fn its_own_image_tool_is_let_through_and_only_into_its_own_folder_for_the_conversation() {
        let (r, root) = rules(false);
        let ok = |t: &Value| decide(t, &r, "s-1", &[]).allow;
        // as agy's image helper calls it (read in the helper's own transcript): a prompt, a shape, a name, no path
        let asked = json!({"AspectRatio": "1:1", "ImageName": "grey_skipping_stone", "Prompt": "A clean studio photograph of a skipping stone."});
        assert!(ok(&call("generate_image", "other", asked.clone(), &[])));
        // should a version say where the picture goes: its folder for this conversation, and nowhere else
        let own = root.join("gemini/antigravity-cli/brain/s-1/grey_skipping_stone_1.jpg");
        assert!(ok(&call("generate_image", "other", asked.clone(), &[&own])));
        for p in ["gemini/antigravity-cli/brain/s-2/x.jpg", "home/games/x.jpg", "ws/x.jpg", "kit/config.json"] {
            let v = decide(&call("generate_image", "other", asked.clone(), &[&root.join(p)]), &r, "s-1", &[]);
            assert!(!v.allow && said(&v).contains("does not let it do in Ask me"), "{p}: {}", said(&v));
        }
        // as a write it is judged as any write is; a path the app cannot read is refused
        assert!(!ok(&call("generate_image", "edit", asked.clone(), &[&root.join("home/games/x.jpg")])));
        assert!(!ok(&call("generate_image", "other", json!({"Prompt": "x", "Path": "../x.jpg"}), &[])));
        // the picture's name is a plain name: one that would leave the folder is refused
        for bad in [json!("../../x"), json!("a/b"), json!("a\\b"), json!(".."), json!(7), json!(["x"])] {
            assert!(!ok(&call("generate_image", "other", json!({"Prompt": "x", "ImageName": bad}), &[])), "{bad}");
        }
        // only that tool: another of its own that the app does not know stays refused
        assert!(!ok(&call("generate_video", "other", json!({"Prompt": "a cat"}), &[])));
        // Full auto lets it through as before
        let (mut full, _) = rules(true);
        assert!(decide(&call("generate_image", "other", asked.clone(), &[]), &full, "s-1", &[]).allow);
        // the user switched image generation off for agents: refused in Ask me and in Full auto, the tool and the
        // helper agy runs it in (as recorded, `acp-image.wire`), and the chat is told why
        let helper = json!({"Model": "inherit", "Prompt": "Generate an image: a single red apple.", "Role": "Image Generator", "TypeName": "image-generator"});
        let mut ask_me = r.clone();
        ask_me.images = false;
        full.images = false;
        for rules in [&ask_me, &full] {
            for tool in [call("generate_image", "other", asked.clone(), &[]), call("invoke_subagent", "other", helper.clone(), &[])] {
                let v = decide(&tool, rules, "s-1", &[]);
                assert!(!v.allow && said(&v).contains("switched off for agents in Setup"), "{}", said(&v));
            }
        }
        // with the switch on, another kind of helper is judged as before (Full auto lets it through)
        full.images = true;
        assert!(decide(&call("invoke_subagent", "other", helper, &[]), &full, "s-1", &[]).allow);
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
    fn a_read_agy_asks_about_passes_only_in_the_chats_folders_and_never_for_the_apps_own_files() {
        // measured: agy asks before reading a file outside its workspace (`acp-read-outside.wire`), not inside it
        let (mut r, root) = rules(false);
        let ok = |r: &Rules, p: &str| decide(&read(&root.join(p)), r, "s-1", &[]).allow;
        for p in ["ws/a.lua", "kit/guide.md", "attachments/a.png", "gemini/antigravity-cli/brain/s-1/plan.md"] {
            assert!(ok(&r, p), "{p}");
        }
        for p in ["elsewhere/secret.txt", "home/.ssh/id_rsa", "work/chats/c2.json", "gemini/antigravity-cli/brain/s-2/plan.md"] {
            let v = decide(&read(&root.join(p)), &r, "s-1", &[]);
            assert!(!v.allow && said(&v).contains("outside this chat's folders"), "{p}: {}", said(&v));
        }
        // the app's settings in a folder the chat may read (running from source the kit holds them), another chat's
        // saved state were the work folder readable, in any case of letters
        assert!(!ok(&r, "kit/config.json") && !ok(&r, "kit/CONFIG.JSON"));
        r.reads.push(root.join("work"));
        assert!(!ok(&r, "work/chats/c2.json") && !ok(&r, "work/CHATS/c2.json") && !ok(&r, "work/usage.jsonl"));
        assert!(ok(&r, "work/notes.md"));
        assert!(!decide(&call("read_file", "read", json!({}), &[]), &r, "s-1", &[]).allow, "a read that does not say where");
        // a search of the web names no file and is not the app's to stop (measured: agy does not ask); were it to
        // ask as a fetch, it passes where reads are kept to the chat's folders
        assert_eq!(decide(&call("some_fetch", "fetch", json!({"Url": "https://example.com/a"}), &[]), &r, "s-1", &[]).allow, READS_ASKED);
    }

    #[test]
    fn nothing_is_written_under_a_git_folder_in_ask_me() {
        let (r, root) = rules(false);
        // a hook, an alias or a pager written there would run when an allowed `git` runs
        for p in ["ws/.git/config", "ws/.git/hooks/pre-commit", "ws/nested/.git/config", "ws/.GIT/config", "ws/sub/.Git/hooks/post-checkout", "ws/.git"] {
            let v = decide(&write(&root.join(p)), &r, "s-1", &["git".to_string()]);
            assert!(!v.allow && said(&v).contains(".git folder"), "{p}: {}", said(&v));
        }
        // by any tool that changes files: an edit, a delete, a move into it, a diff that names it
        assert!(!decide(&call("some_editor", "edit", json!({"TargetFile": root.join("ws/.git/config")}), &[]), &r, "s-1", &[]).allow);
        assert!(!decide(&call("remove", "delete", json!({}), &[&root.join("ws/.git/hooks")]), &r, "s-1", &[]).allow);
        assert!(!decide(&call("rename", "move", json!({"Path": root.join("ws/a.txt"), "NewPath": root.join("ws/.git/hooks/pre-push")}), &[]), &r, "s-1", &[]).allow);
        let mut by_diff = call("some_editor", "edit", json!({}), &[&root.join("ws/a.txt")]);
        by_diff["content"] = json!([{"type": "diff", "path": root.join("ws/.git/config"), "newText": "[core]\n\tfsmonitor = x"}]);
        assert!(!decide(&by_diff, &r, "s-1", &[]).allow);
        // a file that only has git in its name is not a git folder
        assert!(decide(&write(&root.join("ws/.gitignore")), &r, "s-1", &[]).allow);
        assert!(decide(&write(&root.join("ws/git/notes.md")), &r, "s-1", &[]).allow);
        // Full auto: as OpenCode's Full auto, and any command runs there anyway
        let (full, _) = rules(true);
        assert!(decide(&write(&root.join("ws/.git/config")), &full, "s-1", &[]).allow);
    }

    #[test]
    fn a_path_that_cannot_be_judged_and_a_request_that_cannot_be_read_are_refused() {
        for full in [false, true] {
            let (r, root) = rules(full);
            let no = |t: &Value| !decide(t, &r, "s-1", &["git".to_string()]).allow;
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
        }
        // Ask me: a relative path and any `..` cannot be judged (the folder agy works in is its own to say)
        let (ask, root) = rules(false);
        assert!(!decide(&call("write_file", "edit", json!({"Path": "note.txt"}), &[]), &ask, "s-1", &[]).allow);
        assert!(!decide(&write(&root.join("ws/sub/../note.txt")), &ask, "s-1", &[]).allow);
        // Full auto: taken from the workspace and worked out, so a turn does not end on it; and an argument that only
        // sounds like a path (`profile`) is not one
        let (full, _) = rules(true);
        assert!(decide(&call("write_file", "edit", json!({"Path": "note.txt"}), &[]), &full, "s-1", &[]).allow);
        assert!(decide(&write(&root.join("ws/sub/../note.txt")), &full, "s-1", &[]).allow);
        assert!(!decide(&call("write_file", "edit", json!({"Path": "../kit/config.json"}), &[]), &full, "s-1", &[]).allow);
        assert!(decide(&call("tune", "other", json!({"profile": "fast", "Profile": "x/y"}), &[]), &full, "s-1", &[]).allow);
    }

    #[test]
    fn what_no_file_tool_may_write_is_refused_in_any_case_of_letters_in_full_auto_too() {
        for full in [false, true] {
            let (mut r, root) = rules(full);
            // even were these folders the chat may write in
            for d in ["kit", "work", "home"] {
                r.writes.push(root.join(d));
            }
            for p in ["kit/config.json", "kit/CONFIG.JSON", "kit/Config.Json", "work/chats/c1.json", "work/CHATS/c1.json", "work/usage.jsonl", "work/USAGE.JSONL", "ws/.agents/mcp_config.json",
                      "home/.zshenv", "home/.ssh/authorized_keys", "home/.config/x/y.toml", "home/Library/LaunchAgents/a.plist", "home/LIBRARY/x"] {
                let v = decide(&write(&root.join(p)), &r, "s-1", &[]);
                assert!(!v.allow && said(&v).contains("no AI's file tools may change"), "{full} {p}: {}", said(&v));
            }
            // by any tool that changes files, and when only a `diff` names the file
            assert!(!decide(&call("some_editor", "edit", json!({"TargetFile": root.join("kit/CONFIG.json")}), &[]), &r, "s-1", &[]).allow);
            let mut by_diff = call("some_editor", "edit", json!({}), &[&root.join("ws/a.txt")]);
            by_diff["content"] = json!([{"type": "diff", "path": root.join("work/chats/c2.json"), "newText": "x"}]);
            assert!(!decide(&by_diff, &r, "s-1", &[]).allow);
            // a place that holds one of them: a delete or a move takes what is inside with it
            for p in ["work", "kit", "ws/.agents", "home"] {
                assert!(!decide(&call("remove", "delete", json!({}), &[&root.join(p)]), &r, "s-1", &[]).allow, "{full} {p}");
            }
            assert!(!decide(&call("rename", "move", json!({"Path": root.join("ws/x"), "NewPath": root.join("ws/.agents")}), &[]), &r, "s-1", &[]).allow);
            // a file beside them is not theirs; a folder in the home folder that is not hidden is not either
            assert!(decide(&write(&root.join("kit/notes.md")), &r, "s-1", &[]).allow);
            assert!(decide(&write(&root.join("home/games/a.lua")), &r, "s-1", &[]).allow);
            // its own scratch folder for the conversation is its own, wherever its data folder lies
            r.agent_dir = root.join("home/.gemini/antigravity-cli");
            assert!(decide(&write(&root.join("home/.gemini/antigravity-cli/brain/s-1/task.md")), &r, "s-1", &[]).allow);
            assert!(!decide(&write(&root.join("home/.gemini/antigravity-cli/settings.json")), &r, "s-1", &[]).allow);
        }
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
        assert_eq!(paths::ASK_ME_NEVER_UNDER, [".git"]);
        assert!(!paths::never_written(Path::new(""), &[]).iter().any(|p| matches!(p, paths::NoWrite::HiddenIn(_))), "no home: no home rules");
    }

    #[test]
    fn the_tools_that_run_code_need_the_users_word_in_ask_me_as_a_command_does() {
        let (ask, _) = rules(false);
        for t in ["mcp_rbxkit_rbx_texture", "mcp_rbxkit_rbx_blender"] {
            let v = decide(&call(t, "other", json!({"code": "import os"}), &[]), &ask, "s-1", &["git".to_string()]);
            assert!(!v.allow && said(&v).contains("blocked") && v.note.is_some(), "{t}: {}", said(&v));
        }
        assert!(decide(&call("mcp_rbxkit_rbx_texture", "other", json!({}), &[]), &ask, "s-1", &["rbx_texture".to_string()]).allow, "allowed by name");
        let (full, _) = rules(true);
        assert!(decide(&call("mcp_rbxkit_rbx_blender", "other", json!({}), &[]), &full, "s-1", &[]).allow, "Full auto: as commands");
    }

    #[test]
    fn a_read_with_an_argument_that_cannot_be_judged_is_refused_in_full_auto_too() {
        let (r, root) = rules(true);
        std::fs::create_dir_all(root.join("support/github")).unwrap();
        let token = root.join("support/github/token");
        // a secret beside arguments nested too deep to read, or a path argument that is a number
        let deep = call("read_file", "read", json!({"Path": token, "extra": [[[[{"a": 1}]]]]}), &[]);
        assert!(!decide(&deep, &r, "s-1", &[]).allow);
        let odd = call("read_file", "read", json!({"Path": token, "OtherPath": 7}), &[]);
        assert!(!decide(&odd, &r, "s-1", &[]).allow);
    }

    #[test]
    #[cfg(unix)]
    fn a_link_then_dotdot_bare_home_file_addresses_and_move_targets_are_all_judged() {
        for full in [false, true] {
            let (mut r, root) = rules(full);
            r.secrets.push(paths::home_dir());
            // `<ws>/link/..` is the folder that holds where the link points, not the workspace
            std::fs::create_dir_all(root.join("kit/inner")).unwrap();
            let _ = std::fs::remove_file(root.join("ws/link"));
            std::os::unix::fs::symlink(root.join("kit/inner"), root.join("ws/link")).unwrap();
            let through = PathBuf::from(format!("{}/ws/link/../config.json", root.display()));
            assert!(!decide(&write(&through), &r, "s-1", &[]).allow, "full {full}");
            // the bare home folder and a file address of it are the home folder
            assert!(!decide(&call("list_dir", "read", json!({"Path": "~"}), &[]), &r, "s-1", &[]).allow, "full {full}");
            let addr = format!("file://{}", paths::home_dir().join(".ssh/id").display());
            assert!(!decide(&call("view", "read", json!({"Uri": addr}), &[]), &r, "s-1", &[]).allow, "full {full}");
            r.secrets.pop();
            // where a move goes, under names that do not say path
            let to = root.join("kit/config.json");
            assert!(!decide(&call("mover", "move", json!({"Path": root.join("ws/a"), "destination": to}), &[]), &r, "s-1", &[]).allow, "full {full}");
            assert!(!decide(&call("mover", "move", json!({"from": root.join("ws/a"), "to": to}), &[]), &r, "s-1", &[]).allow, "full {full}");
        }
        // Full auto: a relative destination is taken from the workspace and judged there
        let (r, _) = rules(true);
        assert!(!decide(&call("mover", "move", json!({"Path": "a", "Target": "../kit/config.json"}), &[]), &r, "s-1", &[]).allow);
        assert!(decide(&call("mover", "move", json!({"Path": "a", "Target": "b"}), &[]), &r, "s-1", &[]).allow);
    }

    #[test]
    fn another_users_home_capital_file_addresses_drive_addresses_and_camel_case_targets_are_judged() {
        for full in [false, true] {
            let (r, root) = rules(full);
            let refused = |t: &Value| !decide(t, &r, "s-1", &[]).allow;
            // `~ann/...` is another user's home, never a name in the workspace; nothing after `~` but `/` is judged
            assert!(resolve("~root/.ssh/id_rsa", Some(&root.join("ws"))).is_none(), "full {full}");
            assert!(resolve("~\\.ssh\\id", Some(&root.join("ws"))).is_none() || cfg!(windows), "full {full}");
            assert!(refused(&call("view", "read", json!({"Path": "~root/.ssh/id_rsa"}), &[])), "full {full}");
            // a file address in capitals is a file address
            let kit = root.join("kit/config.json");
            let kit_str = kit.display().to_string();
            let slash = if kit_str.starts_with('/') { "" } else { "/" };
            for scheme in ["FILE://", "File://", "file://"] {
                let addr = format!("{scheme}{slash}{kit_str}");
                assert_eq!(resolve(&addr, None), Some(paths::real_as_far_as_exists(&kit)), "{scheme}");
                assert!(refused(&call("editor", "edit", json!({"Uri": addr}), &[])), "full {full}: {scheme}");
            }
            // where a move goes, by agy's own kind of name
            for key in ["MoveTo", "CopyFrom", "FileDest", "ImageSrc"] {
                assert!(path_key(key), "{key}");
                assert!(refused(&call("mover", "move", json!({"Path": root.join("ws/a"), key: kit}), &[])), "full {full}: {key}");
            }
            assert!(!path_key("Proto") && !path_key("Count"), "only a whole word at the end");
        }
        // a Windows drive in a file address loses the `/` before it
        assert!(drive_after_slash("/C:/Users/x") && drive_after_slash("/c:\\x") && !drive_after_slash("/Users/x") && !drive_after_slash("/C"));
        if cfg!(windows) {
            assert_eq!(resolve("file:///C:/Windows/win.ini", None).map(|p| p.is_absolute()), Some(true));
        }
    }

    #[test]
    fn full_auto_lets_everything_else_through() {
        let (r, root) = rules(true);
        let ok = |t: &Value| decide(t, &r, "s-1", &[]).allow;
        assert!(ok(&write(&root.join("elsewhere/x.txt"))), "outside the workspace");
        assert!(ok(&command("rm -rf build && ./tool $(date)")), "any command, as before");
        assert!(ok(&call("browser_subagent", "other", json!({"Task": "open a page"}), &[])));
        assert!(ok(&read(&root.join("kit/config.json"))), "reading is not writing");
        assert!(ok(&call("mcp_rbxkit_rbx_project", "other", json!({}), &[])));
    }

    #[test]
    fn ask_me_runs_no_command_by_itself_and_shows_a_card_for_each() {
        // measured: agy runs a command through zsh, which reads the user's `.zshenv` first, whatever SHELL says; the
        // app's check is written for `/bin/sh`, so it approves nothing here by itself
        assert!(!COMMANDS_BY_APP);
        let (r, _) = rules(false);
        let git = vec!["git".to_string()];
        // an allowed program, written plainly: asked about, with the offer to run that command once
        let v = decide(&command("git status"), &r, "s-1", &git);
        assert!(!v.allow && matches!(&v.outs[..], [Out::Refused(c)] if c[0]["command"] == "git status" && c[0]["once"] == true && c[0]["reason"].as_str().unwrap().contains("every command is asked about")), "{}", said(&v));
        assert!(v.note.is_some_and(|n| n.contains("git status")));
        // a program the user has not allowed: the card that offers to allow it
        let v = decide(&command("touch denied.txt"), &r, "s-1", &git);
        assert!(!v.allow && matches!(&v.outs[..], [Out::Blocked(c)] if c[0]["name"] == "touch" && c[0]["command"] == "touch denied.txt"), "{}", said(&v));
        // an allowed program in a form the strict check refuses: the card that says why
        for bad in ["./git status", "git status > out.txt", "git log $(whoami)", "FOO=1 git status", "git status; rm -rf x", "git -c core.pager=less log"] {
            let v = decide(&command(bad), &r, "s-1", &git);
            assert!(!v.allow && v.outs.iter().any(|o| matches!(o, Out::Refused(_) | Out::Blocked(_))), "{bad}: {}", said(&v));
        }
        // a program that reads other programs' settings never runs, and is not offered
        let v = decide(&command("ps eww"), &r, "s-1", &["ps".to_string()]);
        assert!(!v.allow && matches!(&v.outs[..], [Out::Refused(c)] if c[0]["once"] == false), "{}", said(&v));
        // a command that cannot be read
        assert!(!decide(&call("run_command", "execute", json!({}), &[]), &r, "s-1", &git).allow);
        assert!(!decide(&call("run_command", "execute", json!({"CommandLine": "  "}), &[]), &r, "s-1", &git).allow);
        // "Run it once": the exact command a card of this chat showed, one time, also for an allowed program
        for cmd in ["./git status", "git log"] {
            assert!(!decide(&command(cmd), &r, "s-1", &git).allow);
            assert!(opencode::approve_once("gate-chat", cmd), "{cmd}");
            assert!(decide(&command(cmd), &r, "s-1", &git).allow, "{cmd}");
            assert!(!decide(&command(cmd), &r, "s-1", &git).allow, "{cmd}: used up");
        }
        assert!(!opencode::approve_once("gate-chat", "rm -rf x"), "never shown");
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
    fn cursors_tool_calls_are_named_once_they_can_be_and_its_tools_pictures_come_from_the_notes() {
        let dir = paths::test_dir("acp-cursor-pictures");
        std::fs::create_dir_all(&dir).unwrap();
        let (png, notes) = (dir.join("_check.png"), dir.join("c1.jsonl"));
        std::fs::write(&png, b"png").unwrap();
        let servers = vec!["rbxkit".to_string(), "Roblox_Studio".to_string()];
        let mut t = Turn::of(Agent::Cursor, false, &servers, Some(&notes));
        assert!(t.feed(&v(CURSOR_MCP[0])).is_empty(), "\"MCP: tool\" says nothing yet");
        assert!(t.tool_open() && !t.long_open());
        let named = t.feed(&v(CURSOR_MCP[1]));
        assert!(matches!(&named[..], [Out::ToolArgs(n, a)] if n == "mcp__rbxkit__rbx_texture" && a["folder"] == "exp2"), "as a process per message names it, with what it was asked");
        assert!(t.long_open(), "a texture may wait for the user: the stall guard does not count the quiet");
        assert!(t.feed(&v(CURSOR_MCP[2])).is_empty(), "shown once");
        std::fs::write(&notes, format!("{}\n", json!({"images": [png]}))).unwrap();
        let done = t.feed(&v(CURSOR_MCP[3]));
        assert!(matches!(&done[..], [Out::Pictures(p)] if p == &[png.display().to_string()]), "the result is not in the stream: the tool server's notes are");
        assert!(!t.tool_open() && !t.long_open());
        // a command and a file edit, by Claude Code's names for them, carrying command/path details
        assert!(matches!(&t.feed(&v(CURSOR_COMMAND))[..], [Out::ToolArgs(n, a)] if n == "run_command" && a["command"] == "touch /fridae-probe-am.txt"));
        assert!(matches!(&t.feed(&v(CURSOR_EDIT[0]))[..], [Out::ToolArgs(n, a)] if n == "Edit" && a["title"] == "Edit File"));
        assert!(t.feed(&v(CURSOR_EDIT[1])).is_empty());
        // another server's tool is shown under its own name and its pictures are not ours to show
        let other = CURSOR_MCP[1].replace("rbxkit", "notion").replace("rbx_texture", "draw");
        let mut t = Turn::of(Agent::Cursor, false, &servers, Some(&notes));
        t.feed(&v(CURSOR_MCP[0]));
        assert!(matches!(&t.feed(&v(&other))[..], [Out::ToolArgs(n, _)] if n == "mcp__notion__draw"));
        std::fs::write(&notes, format!("{}\n", json!({"images": [png]}))).unwrap();
        assert!(t.feed(&v(CURSOR_MCP[3])).is_empty());
        // a change of mode is nothing to Cursor's turn (agy's is ended for it)
        t.feed(&json!({"sessionUpdate": "current_mode_update", "currentModeId": "ask"}));
        assert!(!t.mode_lost);
    }

    #[test]
    fn cursors_requests_are_all_refused_and_a_program_gets_its_card_at_the_turns_end() {
        let mut t = Turn::of(Agent::Cursor, false, &["rbxkit".to_string()], None);
        t.feed(&v(CURSOR_COMMAND));
        let verdict = t.cursor_request(&v(CURSOR_ASKS_COMMAND));
        assert!(!verdict.allow && verdict.outs.is_empty() && verdict.note.is_none(), "refused; the model is told by Cursor and carries on");
        assert_eq!(answer(&v(CURSOR_OPTIONS), false), json!({"outcome": {"outcome": "selected", "optionId": "reject-once"}}));
        assert_eq!(answer(&v(CURSOR_OPTIONS), true)["outcome"]["optionId"], "allow-once", "never \"always\", were the app ever to say yes");
        // the same program again, and a write outside the workspace: one card entry, none for the write
        t.cursor_request(&v(CURSOR_ASKS_COMMAND));
        t.feed(&v(CURSOR_EDIT[0]));
        t.feed(&v(CURSOR_EDIT[1]));
        assert!(!t.cursor_request(&v(CURSOR_ASKS_WRITE)).allow);
        // a request the app cannot read is refused like any other
        assert!(!t.cursor_request(&json!({})).allow && !t.cursor_request(&json!("x")).allow);
        let end = t.finish(&json!({"jsonrpc": "2.0", "id": 4, "result": {"stopReason": "end_turn"}}));
        let Some(Out::Blocked(card)) = end.iter().find(|o| matches!(o, Out::Blocked(_))) else { panic!("the card") };
        assert_eq!(card, &[json!({"name": "touch", "command": "touch /fridae-probe-am.txt"})]);
        // the prompt's answer is `{stopReason}` alone: the turn is noted as one whose usage was not reported
        assert!(end.iter().any(|o| matches!(o, Out::Usage(u) if u.unreported && u.total() == 0)));
        assert!(matches!(end.last(), Some(Out::Finished)));
        assert!(!end.iter().any(|o| matches!(o, Out::Error(_) | Out::Failed(_))));
        // a compound command with an allowed program in it (recorded with `git` allowed): the card names what Cursor
        // says is missing, each once, not the command's first word; a path to a program is named by the program
        let mut t = Turn::of(Agent::Cursor, false, &[], None);
        let asks = |command: &str, missing: &str| json!({"toolCallId": command, "title": format!("`{command}`"), "kind": "execute", "status": "pending", "content": [{"type": "content", "content": {"type": "text", "text": format!("Not in allowlist: {missing}")}}]});
        t.cursor_request(&asks("git --version; curl -sS -m 5 -o /dev/null https://example.com", "curl"));
        t.cursor_request(&asks("git --version | cat", "cat"));
        t.cursor_request(&asks("git --version && ./git", "./git"));
        t.cursor_request(&asks("ls -la && ./git", "./git, ls -la"));
        let Some(Out::Blocked(card)) = t.finish(&json!({"result": {"stopReason": "end_turn"}})).into_iter().find(|o| matches!(o, Out::Blocked(_))) else { panic!("the card") };
        assert_eq!(card.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["curl", "cat", "git", "ls"]);
        assert_eq!(card[0]["command"], "git --version; curl -sS -m 5 -o /dev/null https://example.com");
        // a title that is no command between backquotes names no program
        let mut t = Turn::of(Agent::Cursor, false, &[], None);
        t.cursor_request(&json!({"toolCallId": "x", "title": "Run command", "kind": "execute"}));
        assert!(!t.finish(&json!({"result": {"stopReason": "end_turn"}})).iter().any(|o| matches!(o, Out::Blocked(_))));
        // without the earlier `tool_call`, the command is read from the request's title
        let mut t = Turn::of(Agent::Cursor, false, &[], None);
        t.cursor_request(&v(CURSOR_ASKS_COMMAND));
        assert!(matches!(&t.finish(&json!({"result": {"stopReason": "cancelled"}}))[..], [Out::Blocked(c), Out::Usage(_), Out::Finished] if c[0]["command"] == "touch /fridae-probe-am.txt"));
    }

    #[test]
    fn cursors_turn_endings_and_errors_are_said_in_its_name() {
        let end = |answer: Value| Turn::of(Agent::Cursor, false, &[], None).finish(&answer);
        // (a turn Cursor never started on, such as one stopped at once, is no turn whose usage went unreported)
        assert!(matches!(&end(json!({"result": {"stopReason": "end_turn"}}))[..], [Out::Error(e), Out::Finished] if e == "Cursor ended this turn without saying anything."));
        assert!(matches!(&end(json!({"result": {"stopReason": "max_turn_requests"}}))[..], [Out::Error(e), Out::Finished] if e == "Cursor stopped: max_turn_requests."));
        assert!(matches!(&end(json!({"result": {"stopReason": "cancelled"}}))[..], [Out::Finished]));
        // one it thought about and was stopped in flushes Thinking and reports unreported usage
        let mut thought = Turn::of(Agent::Cursor, false, &[], None);
        assert!(matches!(&thought.feed(&json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "The"}}))[..], [Out::ThinkingDelta(s)] if s == "The"));
        assert!(matches!(&thought.finish(&json!({"result": {"stopReason": "cancelled"}}))[..], [Out::Thinking(t), Out::Usage(u), Out::Finished] if t == "The" && u.unreported));
        // an error's words are in `data.message` (measured: `message` is only "Invalid params")
        let failed = end(json!({"error": {"code": -32602, "message": "Invalid params", "data": {"message": "Invalid model value: auto"}}}));
        assert!(matches!(&failed[..], [Out::Failed(e), Out::Finished] if e == "Cursor could not run this message: Invalid model value: auto"));
        let out = end(json!({"error": {"code": -32000, "message": "Authentication required. Please run 'agent login' first."}}));
        assert!(matches!(&out[..], [Out::Failed(e), Out::Finished] if e == crate::cursor::SIGNED_OUT));
        // the answer to a load of a session Cursor does not have (recorded)
        let lost = v(r#"{"code": -32602, "message": "Invalid params", "data": {"message": "Session \"11111111-2222-3333-4444-555555555555\" not found"}}"#);
        assert!(cursor_lost(&lost) && !signed_out(&lost));
        assert!(!cursor_lost(&json!({"code": -32602, "message": "Invalid params", "data": {"message": "Invalid model value: auto"}})));
        // a line of the history played back by a load, with no turn on the process, would be work nobody asked for
        assert!(stray(br#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"tool_call","toolCallId":"replay-0-3","title":"Find","kind":"search","status":"pending"}}}"#));
        assert!(!stray(br#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"session_info_update","title":"Permissions Test Steps"}}}"#));
    }

    #[test]
    fn acp_http_when_advertised_else_bridge() {
        let gemini = crate::app_mcp::Wire { url: "http://127.0.0.1:5/mcp".into(), raw: "k-acp".into(), deferred: true };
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
        let w = crate::app_mcp::Wire { url: "u".into(), raw: "k".into(), deferred: true };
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
        let mut t = Turn::of(Agent::Agy, false, &[], None);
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
        let mut t = Turn::of(Agent::Agy, false, &[], None);
        t.feed(&json!({"sessionUpdate": "compaction_update", "status": "completed"}));
        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Gemini with compaction_summary_chunk
        let mut t = Turn::of(Agent::Agy, false, &[], None);
        t.feed(&json!({"sessionUpdate": "compaction_summary_chunk"}));
        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Gemini silent compaction (no compaction_update, only usage_update)
        let mut t = Turn::of(Agent::Agy, false, &[], None);
        t.compacted = true;
        t.feed(&json!({"sessionUpdate": "usage_update", "used": 45_000, "size": 1_048_576}));
        let fin = t.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Cursor with compaction_update and silent compaction
        let mut tc = Turn::of(Agent::Cursor, false, &[], None);
        tc.feed(&json!({"sessionUpdate": "compaction_update", "status": "completed"}));
        let fin = tc.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        let mut tc_silent = Turn::of(Agent::Cursor, false, &[], None);
        tc_silent.compacted = true;
        let fin = tc_silent.finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(errs(&fin).is_empty(), "{:?}", errs(&fin));

        // Normal empty turns still report the empty-turn error
        let agy_empty = Turn::of(Agent::Agy, false, &[], None).finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(agy_empty.iter().any(|o| matches!(o, Out::Error(e) if e == "Gemini ended this turn without saying anything.")));
        let cur_empty = Turn::of(Agent::Cursor, false, &[], None).finish(&json!({"result": {"stopReason": "end_turn"}}));
        assert!(cur_empty.iter().any(|o| matches!(o, Out::Error(e) if e == "Cursor ended this turn without saying anything.")));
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
    fn agy_turn_emits_out_helpers_and_cursor_turn_does_not() {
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

        let run_once = |agent: Agent| {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg(&script);
            let live = Live::start_as(cmd, "k".into(), "test", stray).unwrap();
            let mut r = rules(true).0;
            r.agent_dir = agy_dir.clone();
            let spec = Spec {
                agent,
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

        let agy_outs = run_once(Agent::Agy);
        assert!(
            agy_outs.iter().any(|o| matches!(o, Out::Helpers(p, _) if *p == agy_dir.join("brain").join("S-HELP"))),
            "Gemini ACP turns must start watching the subagent directory"
        );
        let cursor_outs = run_once(Agent::Cursor);
        assert!(
            !cursor_outs.iter().any(|o| matches!(o, Out::Helpers(..))),
            "Cursor ACP turns must not start agy helper watcher"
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
