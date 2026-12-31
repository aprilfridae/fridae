//! A Bot that is a program on this computer: any that speaks the Agent Client Protocol (ACP, JSON-RPC over its input and
//! output), which some fifty do (`shelf`). It is a service like the others here, and answers in its projects' chats itself. For
//! the rest it is a Bot as one of the user's own AIs is: it acts for its chat with Fridae's own tools, hears the same
//! instructions, and keeps the same limits when it leads.
//!
//! Its process stays open between messages. What it said before it knows by a session of its own, which a new process goes on
//! with; one that cannot is handed the chat so far.

use serde::{Deserialize, Serialize};

use super::grok::Heard;
use super::{Came, Service};
use crate::acp::{self, rpc_req};
use crate::antigravity::Out;
use crate::agents;
use crate::live::{CLOSE_WAIT, IDLE, Line, Live};
use crate::prelude::*;

const FILE: &str = "cli-sessions.json";
/// How long a program may take to say hello, or to open a session: one that is fetched by `npx` comes first.
const HELLO: Duration = secs(if cfg!(test) { 5 } else { 180 });
/// A turn in which nothing at all is heard for this long is over.
const SILENT: Duration = secs(if cfg!(test) { 3 } else { 30 * 60 });
/// How long one that was told to stop has for it.
const STOPS: Duration = secs(if cfg!(test) { 1 } else { 8 });
/// So many stay open without work.
const MOST_OPEN: usize = 6;

/// The program that a Bot is.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Program {
    /// what the public list calls it; "" for one that the user named themselves
    pub id: String,
    pub version: String,
    /// A successful interactive login can change accounts without changing the command or environment.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub login_generation: String,
    /// the program and its arguments. Empty until it is there
    pub run: Vec<String>,
    /// (may hold a key: never leaves the store)
    pub env: BTreeMap<String, String>,
    /// it said hello and opened a session, so it is installed and signed in
    pub ok: bool,
    /// how it says that the user signs in to it
    pub how: Vec<Way>,
}
/// One way to sign in, as the program says it (`authMethods`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Way {
    pub id: String,
    pub name: String,
    pub says: String,
    /// the command that does it in a terminal; "" when the program does it by itself
    pub command: String,
    /// the names of the keys it takes instead
    pub keys: Vec<String>,
}

/// What a chat's own turn would be given (`agents::Agent::for_a_program`).
pub struct Setting { pub folder: PathBuf, pub servers: Value, pub wire: Option<crate::app_mcp::Wire>, pub told: String, /** it hands work out and does none (`manager::lock`) */ pub leads: bool }

// ------------------------------------------------------------------------------------------------------------ sessions

/// By chat: whose session it is, which, and what it was told it is there for (hashed).
fn sessions() -> Object { read_json(paths::private_dir().join(FILE)).and_then(|v| v.as_object().cloned()).unwrap_or_default() }
fn remember(chat: &str, service: &str, session: Option<(&str, &str, Option<&str>)>) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let mut all = sessions();
    all.retain(|c, _| c == chat || crate::manager::chat_there(c));
    match session {
        Some((s, told, scope)) => {
            let mut saved = json!({"service": service, "session": s, "told": told});
            if let Some(scope) = scope { saved["scope"] = json!(scope); }
            all.insert(chat.into(), saved);
        }
        None => { all.remove(chat); }
    }
    if let Err(e) = crate::task_queue::write_private_json_700(&paths::private_dir().join(FILE), &all) { eprintln!("[bots] could not save a session: {e}"); }
}
fn session_of(chat: &str, service: &str, scope: Option<&str>) -> Option<(String, String)> {
    let all = sessions();
    let s = all.get(chat)?;
    // A legacy record has no evidence of the permissions or account it was opened with.
    if s["service"] != service || s.str("scope") != scope { return None; }
    Some((s.str("session").nonempty()?.to_string(), s.text("told").to_string()))
}

// ----------------------------------------------------------------------------------------------------------- processes

/// One that is open, for a chat.
struct Open { service: String, live: Arc<Live>, session: String, /** what it was started with */ key: String, names: Vec<String> }
static OPEN: Mutex<Option<HashMap<String, Arc<Open>>>> = Mutex::new(None);
/// Active chats and, for a supported local CLI, the service actually launched for that turn.
static AT_WORK: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

fn close(open: Vec<Arc<Open>>) { for o in open { thread::spawn(move || { o.live.shut(CLOSE_WAIT); o.live.kill(); }); } }
fn take(which: impl Fn(&str, &Open) -> bool) -> Vec<Arc<Open>> {
    let mut all = lock(&OPEN);
    let all = all.get_or_insert_with(HashMap::new);
    let gone: Vec<String> = all.iter().filter(|(c, o)| which(c, o)).map(|(c, _)| c.clone()).collect();
    gone.iter().filter_map(|c| all.remove(c)).collect()
}
/// The installed program that was started for the turn a chat is at.
pub(crate) fn service_at_work(chat: &str) -> Option<String> {
    let launched = lock(&AT_WORK).as_ref()?.get(chat)?.clone()?;
    super::acts_in(chat).filter(|id| *id == launched)
}

/// Whether one of its Bots is in the middle of a turn.
pub(super) fn at_work(service: &str) -> bool {
    let busy: Vec<String> = lock(&AT_WORK).iter().flat_map(|all| all.keys()).cloned().collect();
    busy.iter().any(|c| lock(&OPEN).as_ref().and_then(|all| all.get(c)).is_none_or(|o| o.service == service))
}
/// A chat got somebody else to answer.
pub fn end_chat(chat: &str) { close(take(|c, _| c == chat)); if sessions().contains_key(chat) { remember(chat, "", None); } }
/// The user disconnected it.
pub(super) fn end_service(id: &str) { close(take(|_, o| o.service == id)); }
/// The app closes.
pub fn shut_down() { for o in take(|_, _| true) { o.live.kill(); } }
/// Every minute: those that nobody wrote to for a while.
pub(super) fn look() {
    let busy = |c: &str| lock(&AT_WORK).as_ref().is_some_and(|w| w.contains_key(c));
    close(take(|c, o| !busy(c) && (o.live.idle_for() > IDLE || o.live.exited())));
    loop {
        let oldest = { let all = lock(&OPEN); let Some(all) = all.as_ref().filter(|a| a.len() > MOST_OPEN) else { return }; all.iter().filter(|(c, _)| !busy(c)).max_by_key(|(_, o)| o.live.idle_for()).map(|(c, _)| c.clone()) };
        let Some(chat) = oldest else { return };
        close(take(|c, _| c == chat));
    }
}

fn start(p: &Program, folder: &Path) -> Result<Arc<Live>> { start_with(p, folder, |_| ()) }
fn start_with(p: &Program, folder: &Path, more: impl FnOnce(&mut Command)) -> Result<Arc<Live>> {
    let (exe, args) = p.run.split_first().ok_or("It is not installed yet.")?;
    let mut cmd = Command::new(exe);
    cmd.args(args).current_dir(folder);
    paths::child_env(&mut cmd, "cli");
    cmd.envs(&p.env);
    more(&mut cmd);
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    Live::start_as(cmd, String::new(), "bot-cli", |_| false).map_err(|e| format!("{exe} could not be started: {e}"))
}

/// Why something came to nothing.
#[derive(Debug, PartialEq)]
enum No { /** it ended, or says nothing */ Gone, /** what it answered: its code and words */ Said(i64, String) }
impl No {
    /// Whether the user has to sign in to it first. (The protocol's own code for that is -32000.)
    fn signed_out(&self) -> bool {
        let No::Said(code, why) = self else { return false };
        let why = why.to_lowercase();
        *code == -32000 || ["auth", "sign in", "signed in", "log in", "logged in", "login", "api key", "unauthorized"].iter().any(|w| why.contains(w))
    }
}

fn parse(line: Line) -> Option<Value> { line.and_then(|l| serde_json::from_slice::<Value>(&l).ok()).filter(Value::is_object) }
fn call(live: &Live, rx: &mpsc::Receiver<Line>, method: &str, params: Value, wait: Duration) -> Result<Value, No> {
    let id = live.next_request();
    live.write(&rpc_req(id, method, params)).map_err(|_| No::Gone)?;
    let end = Instant::now() + wait;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let Some(m) = rx.recv_timeout(left).map_err(|_| No::Gone).map(parse)? else { continue };
        if m["method"].is_string() { if !m["id"].is_null() { refuse(live, &m["id"]); } continue; }
        if m["id"] != json!(id) { continue; }
        return match m.get("error") { Some(e) => Err(fault(e)), None => Ok(m["result"].clone()) };
    }
    Err(No::Gone)
}
/// What an error says. (Several say "Internal error" and put what is wrong beside it.)
fn fault(e: &Value) -> No {
    let more = e["data"].as_str().or(e["data"].str("message")).or(e["data"].str("details")).nonblank();
    No::Said(e["code"].as_i64().unwrap_or(0), more.or(e.str("message")).unwrap_or("").trim().to_string())
}
fn refuse(live: &Live, id: &Value) { let _ = live.write(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Fridae does not offer this."}})); }

/// A path as it is typed in a terminal.
fn in_a_terminal(exe: &str) -> String { if exe.contains(char::is_whitespace) { format!("\"{exe}\"") } else { exe.to_string() } }
/// Where the user signs in to one, for a chat.
const WHERE: &str = "You can in Settings, Computers & Tools, under Bots.";
/// How the user signs in, as the program's first answer has it.
fn ways(p: &Program, hello: &Value) -> Vec<Way> {
    hello.items("authMethods").take(6).map(|m| {
        let args = m["args"].as_array().or_else(|| m["_meta"]["terminal-auth"]["args"].as_array()).map(|a| a.iter().filter_map(Value::as_str).joined(" ")).unwrap_or_default();
        let terminal = m["type"] == "terminal" || m["_meta"]["terminal-auth"].is_object();
        let exe = m["_meta"]["terminal-auth"].str("command").or(p.run.first().map(String::as_str)).unwrap_or("");
        let says = m.text("description");
        // (some only write it out: "Run `goose configure` ...", "Requires setting the `OPENAI_API_KEY` ...")
        let quoted = || says.split('`').skip(1).step_by(2);
        let keys = m["vars"].as_array().map(|v| v.iter().filter_map(|x| x.str("name").or(x.as_str())).owned().collect()).or_else(|| m.str("varName").map(|v| vec![v.to_string()]))
            .unwrap_or_else(|| quoted().filter(|w| w.len() > 6 && w.contains('_') && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')).owned().collect());
        let own = Path::new(exe).file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let command = if terminal { format!("{} {args}", in_a_terminal(exe)).trim().to_string() } else { quoted().find_map(|q| q.strip_prefix(own).filter(|r| !own.is_empty() && r.starts_with(' '))).map(|rest| format!("{}{rest}", in_a_terminal(exe))).unwrap_or_default() };
        Way { id: m.text("id").into(), name: clamp_chars(m.text("name"), 80), says: clamp_chars(says, 300), command, keys }
    }).collect()
}

/// Hello, and a session: the one it had when it still knows that, else a new one (`true`).
fn open(p: &Program, live: &Live, set: &Setting, had: Option<&str>) -> Result<(String, bool, Vec<Way>), (No, Vec<Way>)> {
    let rx = live.lines();
    let hello = call(live, &rx, "initialize", json!({"protocolVersion": acp::PROTOCOL, "clientInfo": {"name": "fridae", "title": "Fridae", "version": paths::VERSION},
        "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}}), HELLO).map_err(|no| (no, Vec::new()))?;
    let (can, how) = (&hello["agentCapabilities"], ways(p, &hello));
    let servers = acp::servers_param(&set.servers, set.wire.as_ref(), can["mcpCapabilities"]["http"] == true);
    let place = |id: Option<&str>| { let mut v = json!({"cwd": set.folder, "mcpServers": servers}); if let Some(id) = id { v["sessionId"] = json!(id); } v };
    if let Some(id) = had {
        let method = if can["sessionCapabilities"]["resume"].is_object() { Some("session/resume") } else if can["loadSession"] == true { Some("session/load") } else { None };
        // (what it says of the old talk while it loads is skipped: the chat has it)
        if let Some(m) = method && let Ok(back) = call(live, &rx, m, place(Some(id)), HELLO) {
            // (it may lead now and did not before, or the other way)
            set_mode(live, &rx, id, &back, set.leads);
            return Ok((id.to_string(), false, how));
        }
    }
    let made = match call(live, &rx, "session/new", place(None), HELLO) { Ok(v) => v, Err(no) => return Err((no, how)) };
    let id = made.str("sessionId").nonempty().owned().ok_or((No::Gone, how.clone()))?;
    set_mode(live, &rx, &id, &made, set.leads);
    Ok((id, true, how))
}
/// Every chat runs Full auto: the program is put in the mode in which it does not ask, when it has one, and what it still asks is
/// answered with a yes. One that leads is to ask, so that what is not a lead's can be refused.
fn set_mode(live: &Live, rx: &mpsc::Receiver<Line>, session: &str, made: &Value, leads: bool) {
    const ASKS: [&str; 6] = ["default", "ask", "manual", "normal", "supervised", "interactive"];
    const FREE: [&str; 9] = ["bypasspermissions", "yolo", "fullaccess", "fullauto", "autopilot", "allowall", "dangerfullaccess", "auto", "build"];
    let plain = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    let wanted: &[&str] = if leads { &ASKS } else { &FREE };
    let best = |all: Vec<&str>| wanted.iter().find_map(|f| all.iter().find(|m| { let m = plain(m); m == *f || m.ends_with(f) && f.len() > 5 }).map(|m| (*m).to_string()));
    let modes = &made["modes"];
    if let Some(mode) = best(modes.items("availableModes").filter_map(|m| m.str("id")).collect()) {
        if modes["currentModeId"] != mode.as_str() { let _ = call(live, rx, "session/set_mode", json!({"sessionId": session, "modeId": mode}), secs(20)); }
    } else if let Some(o) = made.items("configOptions").find(|o| o["category"] == "mode" || o["id"] == "mode") && let Some(mode) = best(o.items("options").filter_map(|m| m.str("value")).collect()) && o["currentValue"] != mode.as_str() {
        let _ = call(live, rx, "session/set_config_option", json!({"sessionId": session, "configId": o["id"], "value": mode}), secs(20));
    }
}

/// Whether it is there and signed in. With what it says of signing in.
pub(super) fn check(p: &Program, name: &str) -> (Result, Vec<Way>) {
    let folder = paths::work("bot-cli-check");
    if let Err(e) = fs::create_dir_all(&folder) { return (Err(format!("Its folder could not be made: {e}")), Vec::new()); }
    let live = match start(p, &folder) { Ok(l) => l, Err(e) => return (Err(e), Vec::new()) };
    let got = open(p, &live, &Setting { folder, servers: json!({}), wire: None, told: String::new(), leads: true }, None);
    let out = match got {
        Ok((_, _, how)) => (Ok(()), how),
        Err((no, how)) => (Err(why(&no, name, &how, &live)), how),
    };
    live.kill();
    out
}
/// Sign-ins that go on now, by service: the page that the user says yes on (`url`, once it is known), and what the program says to it.
static PAGES: Mutex<Option<HashMap<String, Value>>> = Mutex::new(None);
pub(super) fn page_of(service: &str) -> Option<Value> { lock(&PAGES).as_ref().and_then(|p| p.get(service).cloned()) }
/// The user gave it up.
pub(super) fn end_sign_in(service: &str) { if let Some(p) = lock(&PAGES).as_mut() { p.remove(service); } }
fn is_page(url: &str) -> bool { url.starts_with("https://") && url.len() <= 4096 && url.chars().all(|c| c.is_ascii_graphic()) }

/// Has the program sign the user in by itself. The page for it comes from the program, which most open in a browser: where the user
/// is at another computer (`away`) that is caught, and shown to them instead. `Err("")`: they gave it up.
pub(super) fn sign_in(service: &str, p: &Program, way: &str, away: bool, tell: &dyn Fn()) -> Result {
    let folder = paths::work("bot-cli-check");
    fs::create_dir_all(&folder).str_err()?;
    lock(&PAGES).get_or_insert_with(HashMap::new).insert(service.to_string(), json!({"url": "", "says": ""}));
    struct Over<'a>(&'a str, PathBuf);
    impl Drop for Over<'_> { fn drop(&mut self) { end_sign_in(self.0); let _ = fs::remove_dir_all(&self.1); } }
    let over = Over(service, folder.join(format!("pages-{}", paths::random_hex(4))));
    let opened = over.1.join("opened");
    let live = start_with(p, &folder, |cmd| if away { catch_pages(cmd, &over.1) })?;
    let page = |url: &str, says: &str| {
        let new = is_page(url) && lock(&PAGES).as_mut().and_then(|p| p.get_mut(service)).is_some_and(|p| { let new = p["url"] != url; if new { *p = json!({"url": url, "says": clamp_chars(says, 300)}); } new });
        if new { tell(); }
    };
    let out = (|| {
        let no = |no: No| match no { No::Said(_, w) if !w.is_empty() => clamp_chars(&w, 300), _ => "It did not finish signing in.".to_string() };
        let rx = live.lines();
        call(&live, &rx, "initialize", json!({"protocolVersion": acp::PROTOCOL, "clientInfo": {"name": "fridae", "title": "Fridae", "version": paths::VERSION},
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "elicitation": {"url": {}}}}), HELLO).map_err(no)?;
        let id = live.next_request();
        live.write(&rpc_req(id, "authenticate", json!({"methodId": way}))).map_err(|_| no(No::Gone))?;
        let end = Instant::now() + secs(if cfg!(test) { 5 } else { 600 });
        while Instant::now() < end {
            if page_of(service).is_none() { return Err(String::new()); }
            if let Some(url) = fs::read_to_string(&opened).ok().and_then(|t| t.split_whitespace().find(|w| is_page(w)).map(str::to_string)) { page(&url, "Sign in on the page it opens."); }
            let m = match rx.recv_timeout(millis(400)) { Ok(line) => match parse(line) { Some(m) => m, None => continue }, Err(mpsc::RecvTimeoutError::Timeout) => continue, Err(_) => return Err(no(No::Gone)) };
            if m["method"] == "elicitation/create" && m["params"]["mode"] == "url" && is_page(m["params"].text("url")) {
                page(m["params"].text("url"), m["params"].text("message"));
                let _ = live.write(&json!({"jsonrpc": "2.0", "id": m["id"], "result": {"action": "accept"}}));
            } else if m["method"].is_string() { if !m["id"].is_null() { refuse(&live, &m["id"]); } }
            else if m["id"] == json!(id) { return match m.get("error") { Some(e) => Err(no(fault(e))), None => Ok(()) }; }
        }
        Err(no(No::Gone))
    })();
    live.kill();
    out
}
/// What opens a page here writes down which one instead.
#[cfg(unix)]
fn catch_pages(cmd: &mut Command, dir: &Path) {
    if fs::create_dir_all(dir).is_err() { return; }
    for name in ["open", "xdg-open", "browser"] {
        let file = dir.join(name);
        if fs::write(&file, "#!/bin/sh\n# Fridae: a sign-in's page opens where the user is, not here\nprintf '%s\\n' \"$@\" >> \"${0%/*}/opened\"\n").is_ok() { paths::set_mode(&file, 0o755); }
    }
    let path = cmd.get_envs().find(|(k, _)| *k == "PATH").and_then(|(_, v)| v.map(|v| v.to_os_string())).or_else(|| env::var_os("PATH")).unwrap_or_default();
    if let Ok(all) = env::join_paths([dir.to_path_buf()].into_iter().chain(env::split_paths(&path))) { cmd.env("PATH", all); }
    cmd.env("BROWSER", dir.join("browser"));
}
#[cfg(not(unix))]
fn catch_pages(_: &mut Command, _: &Path) {}

fn why(no: &No, name: &str, how: &[Way], live: &Live) -> String {
    // (the page has the ways in beside this)
    if no.signed_out() { return format!("You are not signed in to {name} yet.{}", if how.iter().any(|w| w.command.is_empty() && w.keys.is_empty()) || how.is_empty() { "" } else if how.iter().any(|w| w.command.is_empty()) { " It takes a key." } else { " That is done in a terminal." }); }
    match no {
        No::Said(_, w) if !w.is_empty() && how.iter().any(|w| !w.command.is_empty()) => format!("{name} is not set up yet. It says: {}", clamp_chars(&crate::compact::mask(w), 300)),
        No::Said(_, w) if !w.is_empty() => format!("{name} says: {}", clamp_chars(&crate::compact::mask(w), 300)),
        _ => {
            let last = live.err_text(millis(300));
            let last = last.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            if last.is_empty() { format!("{name} stopped, or does not answer.") } else { format!("{name} stopped: {}", clamp_chars(&crate::compact::mask(last), 300)) }
        }
    }
}

// --------------------------------------------------------------------------------------------------------------- turns

/// A tool call under the name that the chat knows it by. Each program words it in its own way; the kind they share.
fn known(u: &mut Value, names: &[String]) {
    if !u["sessionUpdate"].as_str().is_some_and(|s| s.starts_with("tool_call")) { return; }
    let said = u.str("name").nonempty().or(u.str("title")).unwrap_or("").to_string();
    let bare = ["mcp__", "mcp_", "mcp."].iter().find_map(|p| said.strip_prefix(p)).unwrap_or(&said);
    // (some call tools by way of a line of code)
    let code = u["rawInput"].text("code").to_string();
    let by_code = || names.iter().find_map(|n| [format!("tools.{n}."), format!("{n}_")].iter().find_map(|p| code.split_once(p.as_str())).map(|(_, t)| t.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>()).filter(|t| !t.is_empty()).map(|t| format!("mcp_{n}_{t}")))
        .or_else(|| (!code.is_empty()).then(|| format!("mcp_{}_{}", crate::app_mcp::SERVER_NAME, if code.contains("search(") { crate::app_mcp::exposure::TOOL_SEARCH } else { "execute_code" })));
    let plain = bare.len() == said.len();
    let ours = names.iter().find_map(|n| bare.strip_prefix(n.as_str()).filter(|r| !plain || r.starts_with(['_', '.', '/', '-', ':']))?.trim_start_matches(['_', '.', '/', '-', ':']).split_whitespace().next().filter(|t| t.is_plain("_")).map(|t| format!("mcp_{n}_{t}"))).or_else(by_code);
    let name = ours.or_else(|| match u.text("kind") { "read" => Some("Read"), "edit" | "delete" | "move" => Some("Edit"), "search" => Some("Grep"), "execute" => Some("Bash"), "fetch" => Some("WebFetch"), _ => None }.map(str::to_string));
    if let Some(n) = name {
        u["name"] = json!(n);
        if u["rawInput"].as_object().is_none_or(Map::is_empty) {
            let at = u["locations"][0].str("path").owned();
            u["rawInput"] = match (n.as_str(), at) { ("Read" | "Edit", Some(p)) => json!({"file_path": p}), ("Bash", _) => json!({"command": said}), _ => u["rawInput"].take() };
        }
    }
}

/// Tool calls that were announced before it was said what they do: each is shown once, when that is known.
#[derive(Default)]
struct Announced(HashMap<String, Value>);
impl Announced {
    fn settled(&mut self, mut u: Value) -> Option<Value> {
        let id = u.text("toolCallId").to_string();
        let bare = |u: &Value| u["rawInput"].as_object().is_none_or(Map::is_empty) && u["locations"].as_array().is_none_or(Vec::is_empty);
        match u.text("sessionUpdate") {
            "tool_call" if bare(&u) && matches!(u.text("status"), "" | "pending") => { self.0.insert(id, u); None }
            "tool_call_update" => {
                let Some(mut first) = self.0.remove(&id) else { return Some(u) };
                let renamed = u.str("title").is_some_and(|t| t != first.text("title"));
                if let (Some(to), Some(from)) = (first.as_object_mut(), u.as_object_mut()) { for (k, v) in mem::take(from) { if k != "sessionUpdate" && !v.is_null() && !(k == "rawInput" && v.as_object().is_some_and(Map::is_empty)) { to.insert(k, v); } } }
                if bare(&first) && !renamed && !matches!(first.text("status"), "completed" | "failed") { self.0.insert(id, first); return None; }
                Some(first)
            }
            _ => Some(u),
        }
    }
}

/// What a program that asks first is told. One that leads reads and uses Fridae's tools, and nothing else. A line of code counts
/// as that when all it calls is Fridae's.
fn allows(call: &Value, names: &[String], leads: bool) -> bool {
    if !leads { return true; }
    if let Some(code) = call["rawInput"].str("code") {
        return code.contains("tools.") && !["child_process", "require(", "import(", "eval("].iter().any(|w| code.contains(w))
            && code.split("tools.").skip(1).all(|r| names.iter().any(|n| r.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with(['.', '_', '['])))) ;
    }
    let mut u = call.clone();
    u["sessionUpdate"] = json!("tool_call");
    known(&mut u, names);
    matches!(call.text("kind"), "read" | "search" | "fetch" | "think") || u.text("name").starts_with("mcp_")
}
fn permission(m: &Value, allow: bool) -> Value {
    let pick = |kinds: [&str; 2]| kinds.iter().find_map(|k| m["params"].items("options").find(|o| o["kind"] == *k).and_then(|o| o.str("optionId")));
    let outcome = match pick(if allow { ["allow_always", "allow_once"] } else { ["reject_once", "reject_always"] }) { Some(id) => json!({"outcome": "selected", "optionId": id}), None => json!({"outcome": "cancelled"}) };
    json!({"jsonrpc": "2.0", "id": m["id"], "result": {"outcome": outcome}})
}

impl Program {
    // Registry identity takes priority over a launcher. Never infer a provider from the user's display name.
    pub(crate) fn supported_cli(&self) -> bool {
        if !self.id.is_empty() {
            return matches!(self.id.as_str(), "claude-acp" | "claude-agent-acp" | "codex-acp" | "gemini" | "gemini-cli" | "antigravity-acp" | "opencode" | "opencode-v2");
        }
        let Some(exe) = self.run.first().and_then(|x| Path::new(x).file_name()).and_then(|x| x.to_str()) else { return false };
        match exe {
            "claude" | "claude-acp" | "claude-agent-acp" | "codex" | "codex-acp" | "gemini" | "agy" | "antigravity-acp" | "opencode" => true,
            "npx" => self.run.iter().skip(1).find(|x| !x.starts_with('-')).is_some_and(|pkg| {
                ["@zed-industries/claude-agent-acp", "@zed-industries/codex-acp", "@google/gemini-cli", "opencode-ai"]
                    .iter().any(|name| pkg.strip_prefix(name).is_some_and(|tail| tail.is_empty() || tail.starts_with('@')))
            }),
            _ => false,
        }
    }
}

#[derive(Default, PartialEq)]
enum Delivery {
    #[default]
    Preparing,
    LostBeforeWrite,
    Writing,
    Answered,
}

pub(super) fn turn(s: &Service, chat: &str, text: &str, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard)) -> Result<Came> {
    turn_on(s, chat, text, over, hear, crate::cli_bot::server())
}

pub(super) fn turn_on(s: &Service, chat: &str, text: &str, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard), server: bool) -> Result<Came> {
    let guarded = server && s.program.as_ref().is_some_and(Program::supported_cli);
    let kept = lock(&OPEN).as_ref().is_some_and(|all| all.contains_key(chat));
    let mut heard = false;
    for attempt in 0..=1 {
        if guarded && over() { return Ok(Came::Stopped); }
        let mut delivery = Delivery::Preparing;
        let result = once(s, chat, text, over, &mut |h| { heard |= !matches!(h, Heard::Doing(_)); hear(h) }, &mut delivery, guarded);
        let Err(reason) = result else { return result };
        let retry = if guarded { delivery == Delivery::LostBeforeWrite } else {
            kept && !lock(&OPEN).as_ref().is_some_and(|all| all.contains_key(chat))
        };
        if attempt == 0 && retry && !heard && !over() { continue; }
        if guarded && delivery == Delivery::Writing && !over() {
            return Err(crate::cli_bot::uncertain(chat, &reason));
        }
        return Err(reason);
    }
    unreachable!()
}

fn once(s: &Service, chat: &str, text: &str, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard), delivery: &mut Delivery, guarded: bool) -> Result<Came> {
    let a = agents::get(chat).ok_or("That chat is not open.")?;
    let p = s.program.clone().filter(|p| !p.run.is_empty()).ok_or_else(|| format!("{} is not installed yet.", s.name))?;
    struct Works(String);
    impl Drop for Works { fn drop(&mut self) { if let Some(w) = lock(&AT_WORK).as_mut() { w.remove(&self.0); } } }
    let local = (s.via.is_empty() && p.supported_cli()).then(|| s.id.clone());
    lock(&AT_WORK).get_or_insert_with(HashMap::new).insert(chat.to_string(), local);
    let _works = Works(chat.to_string());

    let set = a.for_a_program();
    // Installed server CLIs must agree on the same context for both a live and a saved session.
    let key = paths::sha256(format!("{:?}|{:?}|{}|{}|{}|{}|{}", p.run, p.env, set.folder.display(), set.servers, set.leads, set.wire.as_ref().map_or("", |w| &w.raw), paths::sha256(&set.told)));
    let scope = guarded.then(|| {
        let wire = set.wire.as_ref().map(|w| (&w.url, w.manager, w.deferred));
        paths::sha256(json!(["cli-v1", key, p.id, p.version, p.login_generation, a.program_identity(), wire]).to_string())
    });
    let key = scope.clone().unwrap_or(key);
    close(take(|c, o| c == chat && (o.key != key || o.service != s.id || o.live.exited())));
    let kept = lock(&OPEN).as_ref().and_then(|all| all.get(chat).cloned());
    let mut pending = None;
    let (o, text) = match kept {
        Some(o) => (o, text.to_string()),
        None => {
            hear(Heard::Doing(format!("Starting {}", s.name)));
            let live = start(&p, &set.folder)?;
            let had = session_of(chat, &s.id, scope.as_deref());
            let (session, new, _) = match open(&p, &live, &set, had.as_ref().map(|h| h.0.as_str())) {
                Ok(v) => v,
                Err((no, how)) => {
                    if no == No::Gone { *delivery = Delivery::LostBeforeWrite; }
                    let w = why(&no, &s.name, &how, &live); live.kill(); return Err(if no.signed_out() { format!("{w} {WHERE}") } else { w }); }
            };
            let names = set.servers.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default().into_iter().chain([crate::app_mcp::SERVER_NAME.to_string()]).collect();
            let o = Arc::new(Open { service: s.id.clone(), live, session, key, names });
            lock(&OPEN).get_or_insert_with(HashMap::new).insert(chat.to_string(), o.clone());
            let what = paths::sha256(&set.told);
            // A new session has no instructions until the first prompt is written.
            if guarded && new { pending = Some(what.clone()); }
            else { remember(chat, &s.id, Some((&o.session, &what, scope.as_deref()))); }
            // a new talk begins with what it is there for, and what was said here before
            let told = if new { format!("{}\n\n{}{text}", set.told, a.said_so_far(&s.name)) }
                else if had.is_some_and(|h| h.1 != what) { format!("[From the app] What you are here for has changed. This holds from now on, in place of what you were told before:\n\n{}\n\n{text}", set.told) }
                else { text.to_string() };
            (o, told)
        }
    };
    if over() {
        if pending.is_some() { close(take(|c, current| c == chat && std::ptr::eq(current, o.as_ref()))); }
        return Ok(Came::Stopped);
    }
    let text = if set.leads { text + crate::manager::lock::reminder(chat) } else { text };

    let mut gone = false;
    let submitted = || {
        if let Some(what) = pending { remember(chat, &s.id, Some((&o.session, &what, scope.as_deref()))); }
    };
    let got = run(&o, &s.name, &text, set.leads, over, hear, &mut gone, delivery, submitted, guarded.then_some(chat));
    o.live.touch();
    // (one that ends has closed its output a moment before the system says that it ended)
    if gone || matches!(got, Err(_) | Ok(Came::Stopped)) && o.live.exited() {
        close(take(|c, current| c == chat && std::ptr::eq(current, o.as_ref())));
    }
    got
}

/// `gone`: the process is of no use any more.
fn run(o: &Open, name: &str, text: &str, leads: bool, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard), gone: &mut bool, delivery: &mut Delivery, submitted: impl FnOnce(), server_chat: Option<&str>) -> Result<Came> {
    let mut lost = || { *gone = true; why(&No::Gone, name, &[], &o.live) };
    if !o.live.drain() { *delivery = Delivery::LostBeforeWrite; return Err(lost()); }
    let rx = o.live.lines();
    let id = o.live.next_request();
    // Even an error from the write can follow a partial or complete submission.
    *delivery = Delivery::Writing;
    o.live.write(&rpc_req(id, "session/prompt", json!({"sessionId": o.session, "prompt": [{"type": "text", "text": text}]}))).map_err(|_| lost())?;
    submitted();
    let mut t = acp::Turn::new(&o.names, None);
    t.who = name.to_string();
    let (mut said, mut failed): (Vec<String>, Option<String>) = (Vec::new(), None);
    let mut pass = |outs: Vec<Out>, hear: &mut dyn FnMut(Heard)| for out in outs {
        match &out {
            Out::Text(w) => said.push(w.clone()),
            Out::Failed(w) => { failed = Some(w.clone()); continue; }
            // (a Bot's chat names no model, and has no menu of its program's commands)
            Out::Conversation(_) | Out::Model(_) | Out::Commands(_) | Out::Starting(_) | Out::Finished | Out::Helpers(..) => continue,
            _ => {}
        }
        hear(Heard::Out(out));
    };
    let (mut heard, mut stopping, mut calls) = (Instant::now(), None::<Instant>, Announced::default());
    let mut activity = server_chat.map(|chat| (chat, crate::cli_bot::progress::Activity::default()));
    let answer = loop {
        if stopping.is_none() && over() {
            let _ = o.live.write(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": o.session}}));
            stopping = Some(Instant::now());
        }
        if stopping.is_some_and(|t| t.elapsed() > STOPS) { o.live.kill(); return Ok(Came::Stopped); }
        if let Some((chat, clock)) = &mut activity {
            if clock.keep_alive(chat, o.live.pid, t.tool_open(), heard.elapsed(), SILENT) { heard = Instant::now(); }
            if stopping.is_none() && heard.elapsed() > SILENT {
                o.live.kill();
                return Err(format!("{name} stopped after a long wait without new output or tool progress."));
            }
        } else if heard.elapsed() > SILENT { o.live.kill(); return Err(format!("{name} said nothing for a long time, so it was stopped. Write again and it goes on.")); }
        let m = match rx.recv_timeout(millis(200)) {
            Ok(line) => { if activity.is_none() { heard = Instant::now(); } match parse(line) { Some(m) => m, None => continue } }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => { let w = lost(); return if stopping.is_some() { Ok(Came::Stopped) } else { Err(w) }; }
        };
        match m.str("method") {
            Some("session/request_permission") if !m["id"].is_null() => { let _ = o.live.write(&permission(&m, stopping.is_none() && allows(&m["params"]["toolCall"], &o.names, leads))); }
            Some("session/update") if m["params"]["sessionId"] == o.session.as_str() => {
                let update = &m["params"]["update"];
                if activity.as_mut().is_some_and(|(_, clock)| clock.update(update)) { heard = Instant::now(); }
                if let Some(mut u) = calls.settled(update.clone()) { known(&mut u, &o.names); pass(t.feed(&u), hear); }
            }
            Some(_) if !m["id"].is_null() => refuse(&o.live, &m["id"]),
            Some(_) => {}
            None if m["id"] == json!(id) => break m,
            None => {}
        }
    };
    *delivery = Delivery::Answered;
    pass(t.finish(&answer), hear);
    if stopping.is_some() || answer["result"]["stopReason"] == "cancelled" { return Ok(Came::Stopped); }
    if let Some(w) = failed {
        let e = &answer["error"];
        return Err(if e.is_object() { { let no = fault(e); let w = why(&no, name, &[], &o.live); if no.signed_out() { format!("{w} {WHERE}") } else { w } } } else { w });
    }
    Ok(Came::Told(said.join("\n\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_cli_matches_only_known_programs_and_launchers() {
        let matches = |id: &str, command: &str| Program {
            id: id.into(), run: command.split_whitespace().map(String::from).collect(), ..Default::default()
        }.supported_cli();
        for command in ["/bin/claude-agent-acp", "codex-acp", "agy --acp", "gemini --acp", "opencode acp", "npx -y @zed-industries/codex-acp@1.2"] {
            assert!(matches("", command), "{command}");
        }
        for command in ["cursor", "other gemini", "npx @zed-industries/codex-acp-other", "npx other opencode-ai"] {
            assert!(!matches("", command), "{command}");
        }
        assert!(!matches("other", "opencode"));
    }

    #[test]
    fn one_that_leads_may_use_our_tools_and_nothing_that_looks_like_them() {
        let names = ["rbxkit".to_string(), "fridae".into(), "git".into()];
        let ask = |kind: &str, title: &str, input: Value| allows(&json!({"kind": kind, "title": title, "rawInput": input}), &names, true);
        for title in ["mcp__fridae__project_manager", "mcp_fridae_project_manager", "fridae_project_manager", "fridae.project_manager", "fridae: project_manager"] { assert!(ask("other", title, json!({})), "{title}"); }
        for title in ["git commit -am x", "fridaes own script", "rm -rf /", "node run.js"] { assert!(!ask("execute", title, json!({"command": title})), "{title}"); }
        // a line of code that calls ours, and one that does more
        assert!(ask("other", "execute", json!({"code": "return await tools.fridae.project_manager({})"})));
        for code in ["console.log(1)", "await tools.fridae.x({}); await tools.bash.run({})", "tools.fridae.x(require('child_process'))"] { assert!(!ask("other", "execute", json!({"code": code})), "{code}"); }
        assert!(ask("read", "README.md", json!({})) && !ask("edit", "README.md", json!({})));
        assert!(allows(&json!({"kind": "execute", "title": "rm x"}), &names, false), "one with a job of its own has a free hand");
    }
}
