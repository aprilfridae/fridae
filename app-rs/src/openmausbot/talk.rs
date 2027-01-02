//! What is said between fridae and OpenMausBot, as its owner on this machine. A Bot's chat in fridae is one conversation there, its
//! main one. What the bot says and does comes over one connection for all of them.
use crate::antigravity::Out;
use crate::bots::{Came, grok::Heard};
use super::{accounts, apps, desk, follow, routines};
use crate::manager;
use crate::prelude::*;

const NAME: &str = "OpenMausBot";
pub const CHIEF: &str = "Chief of Staff";
const GONE: &str = "This Bot is not there any more.";
const SILENT: &str = "The Bots' engine did not answer. Try again.";

fn web(limit: u64) -> ureq::Agent { rc::http_client(limit).proxy(None).max_redirects(0).build().new_agent() }
pub(super) fn healthy(port: u16) -> bool { ask_at(port, "GET", "/api/health", None, 2).is_ok_and(|v| v["app"] == "openmausbot") }

/// One call. An error is what it said, for the user.
fn ask_at(port: u16, method: &str, path: &str, body: Option<&Value>, limit: u64) -> Result<Value> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let w = web(limit);
    let none = json!({});
    let r = match method {
        "GET" => w.get(url).call(),
        "DELETE" => w.delete(url).call(),
        "PATCH" => w.patch(url).send_json(body.unwrap_or(&none)),
        _ => w.post(url).send_json(body.unwrap_or(&none)),
    }.map_err(|_| SILENT.to_string())?;
    let status = r.status().as_u16();
    let v: Value = serde_json::from_reader(r.into_body().into_reader().take(64 << 20)).unwrap_or_default();
    if (200..300).contains(&status) { return Ok(v); }
    if status == 404 { bail!("{GONE}"); }
    Err(clamp_chars(v.str("error").unwrap_or("The Bots' engine refused that."), 300))
}
/// What the user decides for a Bot. The engine takes less caution from nobody on this machine while a Bot works (it may be that Bot),
/// but for its owner's own page, and that is what this is.
pub(super) fn ask_as_owner(path: &str, body: &Value) -> Result<Value> {
    let port = super::port().ok_or_else(super::why_not)?;
    let r = web(30).patch(format!("http://127.0.0.1:{port}{path}")).header("Origin", format!("http://127.0.0.1:{port}")).send_json(body).map_err(|_| "The Bots' engine did not answer. Try again.".to_string())?;
    let ok = r.status().is_success();
    let v: Value = serde_json::from_reader(r.into_body().into_reader().take(64 << 20)).unwrap_or_default();
    if ok { Ok(v) } else { Err(clamp_chars(v.str("error").unwrap_or("The Bots' engine refused that."), 300)) }
}
pub(super) fn ask(method: &str, path: &str, body: Option<Value>) -> Result<Value> { ask_at(super::port().ok_or_else(super::why_not)?, method, path, body.as_ref(), 30) }
/// Something to do that it takes its time for.
pub(super) fn ask_with(path: &str, body: &Value, limit: u64) -> Result<Value> { ask_at(super::port().ok_or_else(super::why_not)?, "POST", path, Some(body), limit) }
/// Something that it takes its time for.
pub(super) fn ask_long(path: &str, limit: u64) -> Result<Value> { ask_at(super::port().ok_or_else(super::why_not)?, "POST", path, None, limit) }

// ------------------------------------------------------------------------------------------------------- who is there

/// One of its bots: its id, and its main conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Bot { pub id: String, pub thread: String }
fn bot_of(v: &Value) -> Option<Bot> {
    let id = v.str("id").nonempty().filter(|i| i.is_plain("-_"))?;
    let thread = v.str("mainThreadId").nonempty().or_else(|| v.str("threadId").nonempty()).filter(|t| t.is_plain("-_"))?;
    Some(Bot { id: id.into(), thread: thread.into() })
}
pub(super) fn all() -> Result<Vec<Value>> { Ok(ask("GET", "/api/bots", None)?["bots"].as_array().cloned().unwrap_or_default()) }

/// What a project's Bot is there. It works in the project's folder, and runs what it needs without asking first, as a chat does on
/// Full auto: that is how the engine makes them.
fn part(m: &manager::Manager) -> Value {
    json!({"name": m.bot.name, "description": m.role, "cwd": manager::folder(&m.project), "soul": format!("{}\n\n{}\n\nYour project's id in fridae's tools is `{}`.", include_str!("../text/openmausbot.txt").trim(), if m.no_computer { include_str!("../text/openmausbot_no_computer.txt") } else { include_str!("../text/openmausbot_computer.txt") }.trim(), manager::seat_id(&m.seat()))})
}
/// Whether this Bot may have a computer (`desk.rs` gives them out).
pub(super) fn has_desk(id: &str) -> bool { all().is_ok_and(|all| all.iter().any(|b| b["id"] == id && b["computer"] == "browser")) }
pub(super) fn busy(id: &str) -> bool { all().is_ok_and(|all| all.iter().any(|b| b["id"] == id && b["tasks"].as_array().into_iter().flatten().any(|t| t["busy"] == true))) }
/// A conversation in which the Bot picked its computer keeps it, and would start it again for every word. So once the computer is off it
/// is let go of: of one Bot, or of all.
pub(super) fn let_go_of_computers(bot: Option<&str>) {
    for b in all().unwrap_or_default().iter().filter(|b| bot.is_none_or(|id| b["id"] == id)) {
        for t in b["tasks"].as_array().into_iter().flatten().filter(|t| t["surface"] == "vm" && t["busy"] != true) { let _ = ask("PATCH", &format!("/api/bots/{}/tasks/{}", b.text("id"), t.text("threadId")), Some(json!({"surface": null}))); }
    }
}
/// A project's Bot, made when there is none, and told when its name, its work or its folder changed.
pub fn ensure(seat: &str) -> Result<Bot> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let m = manager::of_project(seat).ok_or("This project has no Bot.")?;
    let (what, had) = (part(&m), if m.bot.agent.is_empty() { None } else { all()?.into_iter().find(|b| b["id"] == m.bot.agent.as_str()) });
    let told = crate::bots::hash(&what.to_string());
    if let Some(b) = had {
        if m.bot.told != told { ask("PATCH", &format!("/api/bots/{}", m.bot.agent), Some(what))?; manager::bot_lives(seat, &m.bot.agent, &told); }
        return bot_of(&b).ok_or_else(|| GONE.into());
    }
    manager::bot_is(seat, manager::MAKING, "");
    let made = ask("POST", "/api/bots", Some(json!({"name": what["name"], "settings": {"cwd": what["cwd"], "description": what["description"], "soul": what["soul"]}}))).and_then(|v| bot_of(&v["bot"]).ok_or_else(|| "The Bot could not be made.".into()));
    match made {
        Ok(b) => { manager::bot_lives(seat, &b.id, &told); apps::hold(); desk::again(); Ok(b) }
        Err(e) => { manager::bot_is(seat, manager::FAILED, &e); Err(e) }
    }
}
/// The one above them all, who knows each of them and hands work on. OpenMausBot has at most one.
pub fn chief() -> Result<Bot> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    if let Some(had) = all()?.iter().find(|b| b["chiefOfStaff"] == true) && let Some(b) = bot_of(had) {
        // (a new engine comes with one, by its own name)
        if had["name"] == "MausBot" || had["soulHash"] != paths::sha256(chiefs()).as_str() { let _ = ask("PATCH", &format!("/api/bots/{}", b.id), Some(json!({"name": CHIEF, "soul": chiefs()}))); }
        return Ok(b);
    }
    let b = bot_of(&ask("POST", "/api/bots", Some(json!({"name": CHIEF})))?["bot"]).ok_or("The Chief of Staff could not be made.")?;
    ask("PATCH", &format!("/api/bots/{}", b.id), Some(json!({"chiefOfStaff": true, "soul": chiefs()})))?;
    apps::hold();
    Ok(b)
}
fn chiefs() -> &'static str { include_str!("../text/openmausbot_chief.txt").trim() }
/// fridae's own tools for all of them: to put chats to work, for routines, pull requests and projects. The key is new each time.
fn lend_tools() -> Result {
    const NAME: &str = "fridae";
    let key = crate::bots::engine_key()?;
    if ask("GET", "/api/mcp/servers", None)?["servers"].as_array().is_some_and(|all| all.iter().any(|s| s["name"] == NAME)) { ask("DELETE", &format!("/api/mcp/servers/{NAME}"), None)?; }
    ask("POST", "/api/mcp/servers", Some(json!({"name": NAME, "url": format!("http://127.0.0.1:{}/bot/mcp", crate::bots::door::port()), "headers": {"Authorization": format!("Bearer {key}")}})))?;
    ask("PATCH", &format!("/api/mcp/servers/{NAME}"), Some(json!({"enabled": true}))).map(|_| ())
}
/// It is deleted there, with its conversations and its computer. That may have to wait, for the engine to run or for what the Bot is
/// at to end, so it is on a list until it is done.
pub fn delete(id: &str) -> Result {
    if id.is_empty() || !id.is_plain("-_") { return Ok(()); }
    going(|all| if !all.iter().any(|x| x == id) { all.push(id.into()) });
    end(id)
}
/// The Bots that are to go. Returns them as they are after `f`.
fn going(f: impl FnOnce(&mut Vec<String>)) -> Vec<String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let file = super::dir().join("going.json");
    let had: Vec<String> = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut now = had.clone();
    f(&mut now);
    if now != had && let Err(e) = paths::write_atomic_file(&file, json!(now).to_string().as_bytes(), true) { eprintln!("[openmausbot] {e}"); }
    now
}
fn end(id: &str) -> Result {
    desk::forget(id);
    let mut last = Ok(());
    for _ in 0..5 {
        // (nothing of it goes on: it is not deleted while it works)
        if let Some(row) = all()?.iter().find(|b| b["id"] == id) { for t in row["tasks"].as_array().into_iter().flatten().filter(|t| t["busy"] == true) { let _ = ask("POST", &format!("/api/bots/{id}/interrupt"), Some(json!({"threadId": t["threadId"]}))); } }
        last = match ask("DELETE", &format!("/api/bots/{id}"), None) { Err(e) if e != GONE => Err(e), _ => { going(|all| all.retain(|x| x != id)); desk::again(); return Ok(()); } };
        sleep(secs(2));
    }
    last
}

// -------------------------------------------------------------------------------------------------- what it runs on

/// What the user picked under the message box, as in any other chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick { pub ai: String, pub model: Option<String>, pub effort: Option<String>, /** the account of that AI, "" for the user's own; None when nobody picked one (`accounts`) */ pub account: Option<String> }

/// What fridae's AIs are called there, the likelier one first.
fn names(ai: &str) -> &'static [&'static str] {
    match ai { "claude" => &["claude"], "chatgpt" => &["codex", "chatgpt"], "gemini" => &["antigravity"], "opencode" => &["opencodeGo"], "cursor" => &["cursor"], _ => &[] }
}
/// A model there by what it is called here: as it is, or the first of its family ("opus"), which is the newest.
fn model_of(options: &[&str], want: &str) -> Option<String> {
    let want = want.to_lowercase();
    options.iter().find(|o| o.eq_ignore_ascii_case(&want)).or_else(|| options.iter().find(|o| { let o = o.to_lowercase(); !want.contains(['-', '/', '.']) && o.split(['-', '/']).any(|p| p == want) })).map(|o| o.to_string())
}
/// agy and Cursor have a model's level in its name ("gemini-4-neon-high"). The engine lists the model, and the level apart from it.
/// (Cursor also lists some with what they are set to: "gpt-5.3[fast=true]".)
fn thinking(options: &[Value], want: &str) -> Option<(String, Option<String>)> {
    options.iter().filter_map(|o| {
        let id = o.str("id")?;
        let rest = want.strip_prefix(id.split('[').next()?)?;
        if rest.is_empty() { return Some((id.to_string(), None)); }
        let (level, levels) = (rest.strip_prefix('-')?, o["variants"].as_array().into_iter().flatten().filter_map(|v| v.str("id")).collect::<Vec<_>>());
        (if levels.is_empty() { ["low", "medium", "high"].contains(&level) } else { levels.contains(&level) }).then(|| (id.to_string(), Some(level.to_string())))
    }).max_by_key(|(id, _)| id.split('[').next().map_or(0, str::len))
}
/// What the engine is to be told. None: as it is. An error names what it can't do. `on`: the engine's account for the one that was
/// picked, and no other will do.
fn selection(all: &Value, now: &Value, p: &Pick, on: Option<&str>) -> Result<Option<Value>> {
    let label = accounts::label(&p.ai);
    let there = |n: &str| all["instances"].as_array().into_iter().flatten().find(|i| i["instanceId"] == *n && i["snapshot"]["state"] == "available");
    let Some(i) = on.map_or_else(|| names(&p.ai).iter().find_map(|n| there(n)), there) else {
        if on.is_none() && p.ai == "cursor" { bail!("No Cursor account is picked for this Bot. Pick one under the message box, beside the models."); }
        bail!("Bots can't use {label} on this server yet. Pick another AI under the message box.")
    };
    if on.is_some() && i["snapshot"]["authenticated"] == false { bail!("The {label} account picked for this Bot isn't accepted any more. Sign it in again under Settings, Connections, or pick another one under the message box."); }
    // (the engine's own account, which nobody can sign in to from fridae: it lists no more than a sample)
    if on.is_none() && p.ai == accounts::ANTIGRAVITY && i["snapshot"]["authenticated"] == false { bail!("No Antigravity account is picked for this Bot. Pick one under the message box, beside the models."); }
    let listed = i["models"]["options"].as_array().map_or(&[][..], Vec::as_slice);
    let options: Vec<&str> = listed.iter().filter_map(|o| o.str("id")).collect();
    let same = now["instanceId"] == i["instanceId"];
    let (model, level) = match p.model.as_deref().filter(|m| !m.is_empty() && *m != "auto") {
        Some(m) => model_of(&options, m).map(|m| (m, None)).or_else(|| thinking(listed, m).filter(|_| p.ai == accounts::ANTIGRAVITY || p.ai == "cursor")).ok_or_else(|| format!("Bots can't use the model {m}. Pick another one under the message box."))?,
        None if same => (now.text("model").into(), now.str("variant").owned()),
        None => (i["models"].text("default").into(), None),
    };
    let mut to = json!({"instanceId": i["instanceId"], "model": model});
    // (the engine takes a level or an effort, never both)
    if let Some(level) = level { to["variant"] = json!(level); return Ok((to != *now).then_some(to)); }
    let efforts = i["capabilities"]["effortLevels"].as_array().cloned().unwrap_or_default();
    if let Some(e) = p.effort.as_deref().filter(|e| efforts.iter().any(|x| x == e)) { to["effort"] = json!(e); } else if same && now["effort"].is_string() { to["effort"] = now["effort"].clone(); }
    Ok((to != *now).then_some(to))
}
/// A Bot runs on what the user picked, from this message on. False: it was stopped before that.
pub fn use_model(b: &Bot, p: &Pick, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard)) -> Result<bool> {
    let row = || -> Result<Value> { Ok(all()?.into_iter().find(|x| x["id"] == b.id.as_str()).ok_or(GONE)?) };
    let on = p.account.as_ref().map(|a| accounts::instance(&p.ai, a)).transpose()?;
    let mut now: Value = row()?;
    // (one that is at work keeps what it runs on until it is done: the message waits for that, and the next one changes it. But what
    // the user says never goes to another account than the one they picked)
    if now["busy"] == true && on.as_deref().is_none_or(|on| now["modelSelection"]["instanceId"] == on) { return Ok(true); }
    if now["busy"] == true { hear(Heard::Doing("Finishing what it is at, then it goes on with the account you picked".into())); }
    while now["busy"] == true {
        if over() { return Ok(false); }
        sleep(millis(500));
        now = row()?;
    }
    let now = now["modelSelection"].clone();
    let to = selection(&ask("GET", "/api/instances", None)?, &now, p, on.as_deref()).or_else(|_| {
        // (its list may be from before a sign-in, so it is made anew once)
        for n in on.as_deref().map_or_else(|| names(&p.ai).to_vec(), |on| vec![on]) { let _ = ask_long(&format!("/api/instances/{n}/refresh-models"), 60); }
        selection(&ask("GET", "/api/instances", None)?, &now, p, on.as_deref())
    })?;
    if let Some(to) = to { ask("PATCH", &format!("/api/bots/{}", b.id), Some(json!({"modelSelection": to})))?; }
    // (what the engine says it runs on, and not what it was told)
    if let Some(on) = on && row()?["modelSelection"]["instanceId"] != on.as_str() { bail!("The Bot could not be moved to the account you picked, so nothing was sent. Try again."); }
    Ok(true)
}

// --------------------------------------------------------------------------------------------------- what comes in

/// What a turn of fridae's hears from the connection.
enum News { Event(Value), /** a widget to show */ Widget(Value), /** it broke off, and something may be missing */ Cut }
/// What the engine waits to hear: which question it is there, whose and in which conversation. The card in fridae carries it, so it
/// is known after a new start too.
#[derive(Clone, Debug, PartialEq)]
struct Asked { id: String, what: What, bot: String, thread: String }
#[derive(Clone, Copy, Debug, PartialEq)]
enum What { Question, Leave, /** something only a person can do on the Bot's screen */ Hand }
impl What { fn of(kind: &str) -> What { match kind { "question" => What::Question, "hand" => What::Hand, _ => What::Leave } } }

#[derive(Default)]
struct Hub {
    gen_: u64,
    /// the turns that are open in fridae, by conversation
    open: HashMap<String, mpsc::Sender<News>>,
    /// what a bot says while none is: the clock, or another bot, set it to work
    loose: HashMap<String, Vec<String>>,
    /// what else was asked while a card was open: by chat, each with the Bot that asked
    later: HashMap<String, VecDeque<(String, Value)>>,
    /// the conversations that had a turn since fridae started
    known: HashSet<String>,
}
static HUB: LazyLock<Mutex<Hub>> = LazyLock::new(Mutex::default);

pub(super) fn came_on(port: u16) {
    thread::spawn(accounts::came_on);
    let gen_ = { let mut h = lock(&HUB); h.gen_ += 1; h.gen_ };
    crate::bots::engine_is_on();
    // (before anything else: no Bot may use an app that it was not given)
    apps::hold();
    thread::spawn(move || while runs(gen_) { apps::hold(); for id in going(|_| ()) { let _ = end(&id); } routines::refresh(); for _ in 0..60 { if !runs(gen_) { return; } sleep(secs(1)); } });
    thread::spawn(|| if let Err(e) = lend_tools() { eprintln!("[openmausbot] fridae's tools: {e}"); });
    thread::spawn(|| { sleep(secs(20)); follow::catch_up(); });
    desk::tend(gen_);
    thread::spawn(move || while lock(&HUB).gen_ == gen_ && !agents::shutting() {
        if let Err(e) = listen(port, gen_) && lock(&HUB).gen_ == gen_ { eprintln!("[openmausbot] events: {e}"); }
        for to in lock(&HUB).open.values() { let _ = to.send(News::Cut); }
        sleep(millis(500));
    });
}
pub(super) fn runs(gen_: u64) -> bool { lock(&HUB).gen_ == gen_ && !agents::shutting() }
pub(super) fn went_off() {
    let mut h = lock(&HUB);
    h.gen_ += 1;
    (h.loose, h.later) = Default::default();
    for to in h.open.values() { let _ = to.send(News::Cut); }
}

fn listen(port: u16, gen_: u64) -> Result {
    let w = rc::http_client(30).proxy(None).timeout_global(None).timeout_connect(Some(secs(5))).build().new_agent();
    let r = w.get(format!("http://127.0.0.1:{port}/api/events")).header("Accept", "text/event-stream").call().str_err()?;
    if r.status() != 200 { bail!("status {}", r.status()); }
    let mut lines = io::BufReader::new(r.into_body().into_reader());
    let mut line = Vec::new();
    loop {
        line.clear();
        if io::BufRead::read_until(&mut lines, b'\n', &mut line).str_err()? == 0 { return Ok(()); }
        if lock(&HUB).gen_ != gen_ { return Ok(()); }
        let Some(v) = line.strip_prefix(b"data:").and_then(|d| serde_json::from_slice::<Value>(d).ok()) else { continue };
        match v.text("kind") {
            "runtime" => take(v["event"].clone()),
            // what came of a routine of its own is said in the Bot's conversation, by nobody's turn
            "message" if v["message"]["automation"].is_object() => { routines::again(); if let Some(w) = of_routine(&v["message"]) { shown(v.text("threadId"), w, true); } }
            "message" if hand_needed(&v["message"]) => take(json!({"type": "request.opened", "requestType": "hand", "requestId": v["message"]["id"], "threadId": v["threadId"], "card": v["message"]["signIn"]})),
            // (one that another Bot made, or whose settings changed)
            k if k.starts_with("bot") && !matches!(k, "bot.queued" | "bot.deleted") => apps::hold_soon(),
            // it wants to send or delete something in an app, and waits for a yes
            "message" if apps::to_allow(&v["message"]) => take(json!({"type": "request.opened", "requestType": "app", "requestId": v["message"]["card"]["requestId"], "threadId": v["threadId"], "card": v["message"]["card"]})),
            "message" if apps::wanted(&v["message"]).is_some() => if let Some(w) = apps::asked_for(v.text("threadId"), &v["message"]) { let thread = v.text("threadId").to_string(); thread::spawn(move || tell(&thread, true, |a, _, who| a.said_event(who, w))); },
            k @ ("message" | "message.patch") => if let Some(w) = widget(v.text("threadId"), &v["message"]) { shown(v.text("threadId"), w, k == "message"); },
            _ => {}
        }
    }
}

/// Whether the Bot begins to use this tool of the engine's (any of that kind with ""). Most models call one by its name. Those on OpenCode
/// write a line of code that does, `tools.agents.select_computer({…})`, which comes a moment after the start.
fn calls(e: &Value, kind: &str, tool: &str) -> bool {
    matches!(e.text("type"), "item.started" | "item.updated") && (e.text("title").starts_with(&format!("mcp__{kind}__{tool}")) || (e.text("title") == "execute" && e.text("input").contains(&format!("tools.{kind}.{tool}"))))
}
fn take(e: Value) {
    let thread = e.text("threadId").to_string();
    if calls(&e, "computer", "") { desk::used(&thread); }
    if calls(&e, "agents", "trigger") || calls(&e, "agents", "schedule_routine") || calls(&e, "agents", "manage_routine") { routines::again(); }
    let mut h = lock(&HUB);
    if let Some(to) = h.open.get(&thread) { if to.send(News::Event(e.clone())).is_ok() { return; } h.open.remove(&thread); }
    match e.text("type") {
        "item.completed" if e["itemType"] == "assistant_text" => h.loose.entry(thread).or_default().push(e.text("text").into()),
        "turn.completed" => { let said = h.loose.remove(&thread).unwrap_or_default().join("\n\n"); drop(h); if !said.trim().is_empty() { thread::spawn(move || tell(&thread, false, |a, _, who| a.said_by(who, &said))); } }
        // (one from work that the Chief of Staff handed on comes here too: nobody else would hear of it)
        "request.opened" => { drop(h); thread::spawn(move || tell(&thread, true, |a, bot, _| put(a, bot, &e))); }
        _ => {}
    }
}
/// What a routine found, under its name.
fn of_routine(m: &Value) -> Option<Value> {
    let said = m.str("text").filter(|t| !t.trim().is_empty() && m["role"] == "bot")?;
    Some(json!({"text": format!("**{}**\n\n{said}", m["automation"].str("name").nonempty().unwrap_or("Routine"))}))
}
/// The Bot asks for a person's hand on its screen: a sign-in, a captcha, a payment.
fn hand_needed(m: &Value) -> bool { let c = &m["signIn"]; m["role"] == "bot" && c.is_object() && !["done", "cancelled", "superseded", "answeredInChat", "expired", "stopped"].iter().any(|k| c[*k] == true) }
/// A widget in a Bot's message, as fridae's page draws it (`ui/src/chat/BotWidget.tsx`). `text` says it in words, for where nothing
/// can be drawn.
fn widget(thread: &str, m: &Value) -> Option<Value> {
    let w = &m["widget"];
    if m["role"] != "bot" || w["v"] != 1 || !w["root"].is_object() || serde_json::to_vec(w).ok()?.len() > 200_000 { return None; }
    Some(json!({"text": m["text"], "widget": {"id": m["id"], "thread": thread, "root": w["root"], "rev": w["rev"].as_u64().unwrap_or(0), "settled": w["settled"]}}))
}
/// What changes one that is there. (An event has an `id` of its own.)
fn changed(w: &Value) -> Value { json!({"wid": w["id"], "root": w["root"], "rev": w["rev"], "settled": w["settled"]}) }
/// A new one is part of what the Bot says. One that changed (it was answered, or the Bot drew it anew) changes where it stands.
fn shown(thread: &str, w: Value, new: bool) {
    if new && let Some(to) = lock(&HUB).open.get(thread) && to.send(News::Widget(w.clone())).is_ok() { return; }
    let thread = thread.to_string();
    thread::spawn(move || tell(&thread, false, |a, _, who| if new { a.said_event(who, w) } else { a.put("widget", changed(&w["widget"])) }));
}
/// Whose conversation it is: the main one of a Bot, or with `aside` any of its others, in which it works for the Chief of Staff.
fn whose<'a>(bots: &'a [Value], thread: &str, aside: bool) -> Option<&'a Value> {
    bots.iter().find(|b| bot_of(b).is_some_and(|b| b.thread == thread) || (aside && b["tasks"].as_array().into_iter().flatten().any(|t| t["threadId"] == thread)))
}
pub(super) fn owner(thread: &str) -> Option<String> { whose(&all().ok()?, thread, true).map(|b| b.text("id").to_string()) }
/// The chat in fridae that a conversation there is, the Bot's id and what it is called.
fn tell(thread: &str, aside: bool, f: impl FnOnce(&Arc<agents::Agent>, &str, &str)) {
    let Ok(bots) = all() else { return };
    let Some(row) = whose(&bots, thread, aside) else { return };
    let chat = if row["chiefOfStaff"] == true { crate::bots::engine_chat() } else { manager::who_lives(row.text("id")).map(|(chat, _)| chat) };
    if let Some(a) = chat.and_then(|c| agents::get(&c).or_else(|| agents::open_chat(&c))) { f(&a, row.text("id"), row.text("name")); }
}

// ----------------------------------------------------------------------------------------------------- its questions

const YES: &str = "Allow";
const NO: &str = "Don't allow";
const DONE: &str = "Done";
const NOT_NOW: &str = "Not now";

/// What the user is asked to do on the Bot's screen, and how.
fn hand(card: &Value) -> (String, String) {
    let (site, step) = (card.text("site"), crate::store_util::flat_ws(card.text("instruction")));
    let question = if !step.is_empty() { step } else { format!("Sign in to {site} for me?") };
    let reason = crate::store_util::flat_ws(card.text("reason"));
    (clamp_chars(&question, crate::app_mcp::tools::ask::QUESTION_MOST), format!("{}{}Take control of my screen and do it there. What you type there doesn't go through this chat.", clamp_chars(&reason, 240), if reason.is_empty() { "" } else { " " }))
}

/// Its question as fridae's own card. The answer is the user's next message, as with any other AI. One at a time: what is asked while
/// a card is open waits for that.
fn put(a: &Arc<agents::Agent>, bot: &str, e: &Value) {
    let what = What::of(e.text("requestType"));
    let leave = what == What::Leave;
    let words = crate::store_util::flat_ws(e.text("summary"));
    let (question, why) = if what == What::Hand { hand(&e["card"]) } else if e["requestType"] == "app" { apps::to_decide(&e["card"]) } else if leave { (format!("May it use {}?", e.str("tool").nonempty().unwrap_or("this")), clamp_chars(&words, 240)) } else { (clamp_chars(&words, crate::app_mcp::tools::ask::QUESTION_MOST), String::new()) };
    let choices: Vec<Value> = if what == What::Hand { vec![json!({"label": DONE}), json!({"label": NOT_NOW})] } else if leave { vec![json!({"label": YES}), json!({"label": NO})] } else { e["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|c| !c.trim().is_empty()).map(|c| json!({"label": clamp_chars(&crate::store_util::flat_ws(c), 80)})).take(4).collect() };
    let card = json!({"card": format!("q{}", paths::random_hex(4)), "question": question, "why": why, "options": choices, "other": true, "plain": what != What::Question, "hand": what == What::Hand,
        "ask": {"id": e["requestId"], "what": e["requestType"], "bot": bot, "thread": e["threadId"]}, "state": "open", "asked": paths::now_secs()});
    if a.put_question(card).is_err() { lock(&HUB).later.entry(a.id.clone()).or_default().push_back((bot.into(), e.clone())); }
}
/// The next of those that waited. The conversation it is from.
fn put_next(a: &Arc<agents::Agent>) -> Option<String> {
    let (bot, e) = lock(&HUB).later.get_mut(&a.id)?.pop_front()?;
    put(a, &bot, &e);
    Some(e.text("threadId").into())
}
fn asked(card: &Value) -> Option<Asked> {
    let v = &card["ask"];
    let plain = |k: &str| v.str(k).nonempty().filter(|i| i.is_plain("-_")).map(str::to_string);
    Some(Asked { id: plain("id")?, what: What::of(v.text("what")), bot: plain("bot")?, thread: plain("thread")? })
}
/// The question that a message answers, with its card: the user answered the card, and the Bot has not heard of it. Any other message
/// (a job's report, one that waited in the queue) answers nothing, whatever is open.
fn answers(card: &Value, text: &str) -> Option<(Asked, String)> {
    if card["state"] == "open" || card["told"] == true || ["[Jobs] ", "[Routine] "].iter().any(|w| text.starts_with(w)) { return None; }
    Some((asked(card)?, card.text("card").into()))
}
/// The answer goes to the Bot. False when what was asked is not waiting any more: then the user's words are just a message.
fn answer(q: &Asked, text: &str) -> bool {
    if q.what != What::Hand {
        let mut v = answer_to(q, text);
        v["threadId"] = json!(q.thread);
        return ask("POST", &format!("/api/bots/{}/respond", q.bot), Some(v)).is_ok_and(|r| r["outcome"] != "unavailable");
    }
    desk::hands_off(&q.bot);
    let (done, note) = hand_done(text);
    let mut v = json!({"threadId": q.thread});
    if !note.is_empty() { v["note"] = json!(note); }
    ask("POST", &format!("/api/bots/{}/sign-in-cards/{}/{}", q.bot, q.id, if done { "done" } else { "cancel" }), Some(v)).is_ok()
}
/// Whether the user did what the Bot asked of them, and what they said with it.
fn hand_done(text: &str) -> (bool, &str) {
    let said = text.trim();
    let Some(given) = said.strip_prefix("Answer: ") else { return (false, said) };
    let (first, more) = given.split_once("\n\n").unwrap_or((given, ""));
    if first == DONE { (true, more) } else { (false, if first == NOT_NOW { more } else { given }) }
}
/// What the user said, as the answer to what was asked.
fn answer_to(q: &Asked, text: &str) -> Value {
    let said = text.trim();
    let given = said.strip_prefix("Answer: ").unwrap_or(said);
    let put_off = said.starts_with("Not right now: ");
    let (first, more) = given.split_once("\n\n").unwrap_or((given, ""));
    if q.what == What::Question { return json!({"requestId": q.id, "behavior": "answer", "message": if put_off { "Not right now. Go on as you think best." } else { given }}); }
    if first == YES { return json!({"requestId": q.id, "behavior": "allow"}); }
    // (whatever else it is, it is no yes)
    let why = if first == NO { more } else if put_off { "" } else { given };
    let mut v = json!({"requestId": q.id, "behavior": "deny"});
    if !why.is_empty() { v["message"] = json!(why); }
    v
}

// ------------------------------------------------------------------------------------------------- a widget's button

/// What was pressed, until the turn that takes it along: by chat, with the words that go as the user's message.
static PRESSED: Mutex<Vec<(String, String, Value)>> = Mutex::new(Vec::new());

/// The user pressed a button of a widget, or sent its form: `{chat, id, ref, rev, values, other, text}`. It goes as a message of
/// theirs, which the chat shows, and the Bot is told which button it was.
pub fn press(body: &Value) -> Value {
    if body.text("action") == "routine" { return routines::act(body); }
    let (chat, text) = (body.text("chat"), clamp_chars(body.text("text").trim(), 4000));
    let Some(a) = agents::get(chat) else { return err_json("That chat is gone.") };
    if body.text("action") != "press" || text.is_empty() || crate::bots::runs_chat(chat).is_none() { return err_json("That can't be sent from here."); }
    let mut action = json!({"messageId": body["id"], "ref": body["ref"], "rev": body["rev"]});
    for k in ["values", "other"] { if body[k].as_object().is_some_and(|o| !o.is_empty()) { action[k] = body[k].clone(); } }
    { let mut all = lock(&PRESSED); all.retain(|p| !(p.0 == chat && p.2["messageId"] == body["id"])); all.push((chat.into(), text.clone(), action)); }
    match crate::app_mcp::tools::ask::send_as_you(&a, &text) {
        Ok(()) => json!({"ok": true}),
        Err(e) => { lock(&PRESSED).retain(|p| !(p.0 == chat && p.2["messageId"] == body["id"])); err_json(e) }
    }
}
/// The press that a message is. (Any other message leaves it: that one waits in the queue.)
fn pressed(chat: &str, text: &str) -> Option<Value> {
    let mut all = lock(&PRESSED);
    let i = all.iter().position(|(c, words, _)| c == chat && text.starts_with(words.as_str()))?;
    Some(all.remove(i).2)
}

// ---------------------------------------------------------------------------------------------------------- a turn

/// An open turn's place in the hub, given up with it.
struct Seat(String);
impl Drop for Seat { fn drop(&mut self) { lock(&HUB).open.remove(&self.0); } }

/// One turn of a Bot's chat: the message goes out, and what the Bot says and does comes in as it happens. It is over when the Bot
/// is done, or when it asks something: then the next message is the answer, and the Bot goes on where it was.
pub fn turn(b: &Bot, chat: &str, text: &str, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard)) -> Result<Came> {
    let a = agents::get(chat).ok_or("That chat is gone.")?;
    let (to, news) = mpsc::channel();
    // (before it goes out: the first word may be faster than the way back)
    let (before, first_time) = { let mut h = lock(&HUB); h.open.insert(b.thread.clone(), to); (h.loose.remove(&b.thread), h.known.insert(b.thread.clone())) };
    let seat = Seat(b.thread.clone());
    desk::knows(b);
    // (what it had begun to say by itself, and goes on with here)
    if let Some(said) = before.map(|all| all.join("\n\n")).filter(|t| !t.trim().is_empty()) { hear(Heard::Said(json!({"text": said}))); }
    let mut hand = None;
    let came = take_turn(b, &a, text, first_time, &news, &mut hand, over, hear);
    if let Some(e) = hand { put(&a, &b.id, &e); }
    drop(seat);
    // (what came in between is not lost: it goes the way of what a Bot says by itself)
    if !matches!(came, Ok(Came::Stopped)) { for n in news.try_iter() { match n { News::Event(e) => take(e), News::Widget(w) => shown(&b.thread, w, true), News::Cut => {} } } }
    came
}
/// `hand`: what the Bot needs a person for on its screen. It has a last word to say after that, so the card comes when it is done.
#[allow(clippy::too_many_arguments)]
fn take_turn(b: &Bot, a: &Arc<agents::Agent>, text: &str, first_time: bool, news: &mpsc::Receiver<News>, hand: &mut Option<Value>, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard)) -> Result<Came> {
    let nothing = || Ok(Came::Told(String::new()));
    if !text.starts_with("[Jobs] ") { follow::heard_user(); }
    let button = pressed(&a.id, text);
    let answered = if button.is_none() { answers_card(b, a, text) } else { None };
    if answered == Some(Then::Nothing) { return nothing(); }
    // (it is at something else already: that ends first)
    let mut first = false;
    if answered.is_none() {
        // one that was made anew, for a chat that is older than it, knows nothing of what was said there
        let text = if first_time && unheard(b) { a.said_so_far(&crate::bots::name_in(&a.id)) + text } else { text.to_string() };
        first = say(b, &format!("fridae-{}", rc::random_hex(12)), &text, button)?["queued"] == true;
        if first && a.open_question().and_then(|c| asked(&c)).is_some_and(|q| q.thread == b.thread && q.what != What::Hand) {
            a.said_by("fridae", "The Bot reads this once its question above is answered.");
            return nothing();
        }
    }
    listen_to(b, a, first, true, news, hand, over, hear)
}
/// What is heard of the Bot after an answer to its question: it goes on, or it waits for another answer or works for somebody else.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then { GoesOn, Nothing }
/// The message, when it is the answer to what the Bot asked. None: it is a message like any other.
fn answers_card(b: &Bot, a: &Arc<agents::Agent>, text: &str) -> Option<Then> {
    let (q, card) = a.last_question().and_then(|c| answers(&c, text))?;
    let taken = answer(&q, text);
    a.question_told(&card);
    let next = put_next(a);
    if !taken { return None; }
    if q.thread != b.thread {
        a.said_by("fridae", "Passed on. The Bot goes on with it, and what comes of it goes to whoever asked for it.");
        return Some(Then::Nothing);
    }
    // (it waits for that one too)
    Some(if next.is_some_and(|t| t == b.thread) { Then::Nothing } else { Then::GoesOn })
}
/// The user's words go to the Bot. While it works they reach it at its next step, or wait there until it is done, as its AI allows.
/// The engine knows a message by `id`: one whose receipt got lost is sent again and still counts once.
fn say(b: &Bot, id: &str, text: &str, button: Option<Value>) -> Result<Value> {
    let (path, mut m) = (format!("/api/bots/{}/messages", b.id), json!({"text": text, "sendId": id, "threadId": b.thread}));
    if let Some(w) = button { m["widgetAction"] = w; }
    ask("POST", &path, Some(m.clone())).or_else(|e| if e == SILENT { ask("POST", &path, Some(m)) } else { Err(e) })
}
/// What a conversation says and does, until the Bot is done there or asks something. `first`: something else is done there before.
/// `talks`: it is the one with the user, and what they say meanwhile goes to the Bot while it works.
#[allow(clippy::too_many_arguments)]
fn listen_to(b: &Bot, a: &Arc<agents::Agent>, mut first: bool, talks: bool, news: &mpsc::Receiver<News>, hand: &mut Option<Value>, over: &dyn Fn() -> bool, hear: &mut dyn FnMut(Heard)) -> Result<Came> {
    let (mut said, mut ended): (Vec<String>, Option<Instant>) = (vec![], None);
    // (when the last word came, and how often it was seen doing nothing since)
    let (mut heard, mut idle) = (Instant::now(), 0);
    // (it picked its computer: the engine ends the turn for that, turns it on, and goes on by itself)
    let (mut switching, mut patience) = (false, millis(1500));
    // (the user said more: the engine may end the turn for it, and answers in the one after. And what it would not take, for its own turn)
    let (mut more, mut failed, mut refused) = (false, false, Vec::new());
    let all_of = |said: &[String]| Ok(Came::Told(said.join("\n\n")));
    loop {
        if over() {
            if !agents::shutting() { let _ = ask("POST", &format!("/api/bots/{}/interrupt", b.id), Some(json!({"threadId": b.thread}))); }
            return Ok(Came::Stopped);
        }
        if talks && let Some((id, text)) = a.next_steer(&refused) {
            follow::heard_user();
            let button = pressed(&a.id, &text);
            if button.is_some() || answers_card(b, a, &text).is_none() {
                if let Err(e) = say(b, &id, &text, button) {
                    eprintln!("[openmausbot] a message while it works: {e}");
                    refused.push(id);
                    continue;
                }
                (more, ended) = (true, ended.map(|_| Instant::now()));
            }
            a.steer_told(&id);
            continue;
        }
        // (what waited behind that turn has one of its own, which takes a moment to start)
        if ended.is_some_and(|t| t.elapsed() > patience) {
            if !at_work(b)? { return if failed { Err(trouble(b)) } else { all_of(&said) }; }
            ended = Some(Instant::now());
        }
        let e = match news.recv_timeout(millis(200)) {
            Ok(News::Event(e)) => e,
            Ok(News::Widget(w)) => { said.push(w.text("text").into()); hear(Heard::Said(w)); continue }
            Ok(News::Cut) => { if !at_work(b)? { return if said.is_empty() { Err("The Bot's answer got lost on the way. Ask it again.".into()) } else { all_of(&said) }; } continue }
            // a turn that never got going says nothing at all
            Err(_) => {
                if ended.is_some() || heard.elapsed() < secs(4) { continue; }
                heard = Instant::now();
                idle = if at_work(b)? { 0 } else { idle + 1 };
                if idle < 2 { continue; }
                return if said.is_empty() { Err(trouble(b)) } else { all_of(&said) };
            }
        };
        (heard, idle) = (Instant::now(), 0);
        match e.text("type") {
            "turn.started" => (ended, patience, failed) = (None, millis(1500), false),
            "turn.completed" if e["ok"] == true && switching => {
                hear(Heard::Doing("Turning on its computer".into()));
                (switching, patience, ended) = (false, secs(20), Some(Instant::now()));
            }
            "turn.completed" if more => (ended, patience, failed) = (Some(Instant::now()), millis(1500), e["ok"] != true && e["stopReason"] != "interrupted"),
            "turn.completed" if e["ok"] == true && first => { first = false; ended = Some(Instant::now()); }
            "turn.completed" => {
                if e["ok"] != true && e["stopReason"] != "interrupted" { return Err(trouble(b)); }
                return all_of(&said);
            }
            "request.opened" if e["requestType"] == "hand" && hand.is_none() => *hand = Some(e),
            "request.opened" => { put(a, &b.id, &e); return all_of(&said); }
            _ => {
                if calls(&e, "agents", "select_computer") && e.text("input").contains("surface") { switching = true; }
                for out in outs(&e) { if let Out::Text(t) = &out { said.push(t.clone()); } hear(Heard::Out(out)); }
            }
        }
    }
}
/// Something a chat of its project needs done in a browser. The Bot does it in a conversation of its own, so it stays free for the user
/// in its chat, where a line says what it is at and where its questions are asked. What it says last is the answer.
pub fn errand(seat: &str, who: &str, title: &str, task: &str, over: &dyn Fn() -> bool) -> Result<String> {
    const MOST: Duration = secs(12 * 3600);
    let main = ensure(seat)?;
    let m = manager::of_project(seat).ok_or("This project has no Bot.")?;
    let a = agents::get(&m.chat).or_else(|| agents::open_chat(&m.chat)).ok_or("The Bot's chat is gone.")?;
    let (who, title) = (crate::store_util::flat_ws(who), crate::store_util::flat_ws(title));
    let made = ask("POST", &format!("/api/bots/{}/tasks", main.id), Some(json!({"title": clamp_chars(&title, 80), "select": false})))?;
    let thread = made["task"].str("threadId").nonempty().filter(|t| t.is_plain("-_")).ok_or("The Bot could not begin.")?;
    let b = Bot { id: main.id, thread: thread.into() };
    let (to, news) = mpsc::channel();
    lock(&HUB).open.insert(b.thread.clone(), to);
    let _seat = Seat(b.thread.clone());
    desk::knows(&b);
    a.said_by("fridae", &format!("**{title}** is being done for the chat \"{who}\"."));
    let words = format!("From the app, not from the user. The chat \"{who}\" of your project needs this and has no browser. Do it yourself, now, on your computer: it is not for another chat. What is open there may be from something else you did, so begin on a fresh page. What you say last goes to that chat, so end with the result: the facts, links and exact values it asked for, or plainly what did not work. Never write a password or a key there: say where it is.\n\n{task}");
    ask("POST", &format!("/api/bots/{}/messages", b.id), Some(json!({"text": words, "threadId": b.thread})))?;
    let (end, mut last, mut spoke) = (Instant::now() + MOST, String::new(), false);
    loop {
        let mut hand = None;
        let over = || over() || Instant::now() > end;
        let came = listen_to(&b, &a, false, false, &news, &mut hand, &over, &mut |h| if let Heard::Out(Out::Text(t)) = h && !t.trim().is_empty() { last = t; });
        let waits = hand.is_some();
        if let Some(e) = hand { put(&a, &b.id, &e); }
        match came {
            // (it was done before, and only looked busy for a moment more)
            Err(_) if spoke && !at_work(&b)? => break,
            Err(e) => { a.said_by("fridae", &format!("**{title}** did not work out. {e}")); return Err(e); }
            Ok(Came::Stopped) => { a.said_by("fridae", &format!("**{title}** was stopped.")); bail!("It was stopped."); }
            Ok(_) => {}
        }
        // (the engine goes on by itself once the user did their part: until then nothing happens there)
        if waits { while !over() { match news.recv_timeout(secs(1)) { Ok(News::Event(e)) if e["type"] == "turn.started" => break, Err(mpsc::RecvTimeoutError::Disconnected) => break, _ => {} } } continue; }
        sleep(millis(1500));
        if at_work(&b)? { spoke = true; continue; }
        break;
    }
    if last.trim().is_empty() { bail!("The Bot said nothing of what came of it."); }
    a.said_by("fridae", &format!("**{title}** is done. The chat \"{who}\" has the answer: {}", clamp_chars(&crate::store_util::flat_ws(&last), 300)));
    Ok(last)
}
/// Whether nobody has spoken to it yet.
fn unheard(b: &Bot) -> bool { ask("GET", &format!("/api/threads/{}/messages", b.thread), None).is_ok_and(|v| v["messages"].as_array().is_some_and(|all| all.iter().all(|m| m["role"] != "user"))) }
fn at_work(b: &Bot) -> Result<bool> {
    // (the engine itself went: it takes its turns with it)
    for _ in 0..3 { if let Ok(all) = all() { return Ok(all.iter().any(|x| x["id"] == b.id.as_str() && x["tasks"].as_array().into_iter().flatten().any(|t| t["threadId"] == b.thread.as_str() && t["busy"] == true))); } sleep(millis(500)); }
    bail!("The Bots' engine stopped while the Bot was working. It starts again by itself. Ask the Bot again in a moment.")
}
/// Why a turn did not end well, in the engine's own words: they are in the conversation there.
fn trouble(b: &Bot) -> String {
    let said = ask("GET", &format!("/api/threads/{}/messages", b.thread), None).ok().and_then(|v| why_in(v["messages"].as_array()?));
    said.unwrap_or_else(|| "The Bot stopped before it was done. Ask it again.".into())
}
fn why_in(messages: &[Value]) -> Option<String> {
    let why = |m: &Value| match m.text("kind") {
        "error" | "notice" => m.str("text").nonempty().or_else(|| m["error"].str("message").nonempty()).map(str::to_string),
        // (what went wrong before the Bot's first word is written as a step of its)
        "activity" => [m.text("text"), m["tool"].text("name")].iter().find_map(|t| t.strip_prefix("error: ")).map(|t| if t.contains("Local VM") { "The Bot's computer isn't ready. It may be getting an update, which takes a minute or two. Ask it again then.".into() } else { t.to_string() }),
        _ => None,
    };
    messages.iter().rev().take_while(|m| m["role"] != "user").find_map(why).map(|t| clamp_chars(&t, 500))
}

/// An event in the words of fridae's own AIs, so a Bot's turn looks like any other.
fn outs(e: &Value) -> Vec<Out> {
    let thinks = |k: &str| k.contains("reasoning") || k.contains("thinking");
    match e.text("type") {
        "session.started" => e.str("model").nonempty().map(|m| Out::Model(if m.starts_with("claude-") { agents::pretty_model(m) } else { m.into() })).into_iter().collect(),
        "content.delta" if e["streamKind"] == "assistant_text" => vec![Out::TextDelta(e.text("delta").into())],
        "content.delta" if thinks(e.text("streamKind")) => vec![Out::ThinkingDelta(e.text("delta").into())],
        "item.completed" if e["itemType"] == "assistant_text" => vec![Out::Text(e.text("text").into())],
        "item.completed" if thinks(e.text("itemType")) => vec![Out::Thinking(e.text("text").into())],
        // (its question and its widget are there to see)
        "item.started" if e["itemType"] == "tool" && !["__ask_user", "__show_widget", "__select_computer"].iter().any(|t| e.text("title").ends_with(t)) => vec![Out::ToolArgs(e.text("title").into(), serde_json::from_str(e.text("input")).unwrap_or(Value::Null))],
        "thread.token-usage.updated" => e["contextTokens"].as_u64().filter(|n| *n > 0).map(|used| Out::Context { used, max: None }).into_iter().collect(),
        _ => vec![],
    }
}

#[cfg(test)]
#[path = "talk_tests.rs"]
mod tests;

/// What the service is called where fridae lists them.
pub const fn name() -> &'static str { NAME }
