//! What is said between fridae and OpenMausBot, as its owner on this machine. A Bot's chat in fridae is one conversation there, its
//! main one. What the bot says and does comes over one connection for all of them.
use crate::antigravity::Out;
use crate::bots::{Came, grok::Heard};
use crate::manager;
use crate::prelude::*;

const NAME: &str = "OpenMausBot";
pub const CHIEF: &str = "Chief of Staff";
const GONE: &str = "This Bot is not there any more.";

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
    }.map_err(|_| "The Bots' engine did not answer. Try again.".to_string())?;
    let status = r.status().as_u16();
    let v: Value = serde_json::from_reader(r.into_body().into_reader().take(64 << 20)).unwrap_or_default();
    if (200..300).contains(&status) { return Ok(v); }
    if status == 404 { bail!("{GONE}"); }
    Err(clamp_chars(v.str("error").unwrap_or("The Bots' engine refused that."), 300))
}
fn ask(method: &str, path: &str, body: Option<Value>) -> Result<Value> { ask_at(super::port().ok_or_else(super::why_not)?, method, path, body.as_ref(), 30) }

// ------------------------------------------------------------------------------------------------------- who is there

/// One of its bots: its id, and its main conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Bot { pub id: String, pub thread: String }
fn bot_of(v: &Value) -> Option<Bot> {
    let id = v.str("id").nonempty().filter(|i| i.is_plain("-_"))?;
    let thread = v.str("mainThreadId").nonempty().or_else(|| v.str("threadId").nonempty()).filter(|t| t.is_plain("-_"))?;
    Some(Bot { id: id.into(), thread: thread.into() })
}
fn all() -> Result<Vec<Value>> { Ok(ask("GET", "/api/bots", None)?["bots"].as_array().cloned().unwrap_or_default()) }

/// What a project's Bot is there. It works in the project's folder, and asks about what the user would want to be asked about.
fn part(m: &manager::Manager) -> Value {
    json!({"name": m.bot.name, "description": m.role, "cwd": manager::folder(&m.project)})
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
    let made = ask("POST", "/api/bots", Some(json!({"name": what["name"], "settings": {"cwd": what["cwd"], "description": what["description"]}}))).and_then(|v| bot_of(&v["bot"]).ok_or_else(|| "The Bot could not be made.".into()));
    match made {
        Ok(b) => { manager::bot_lives(seat, &b.id, &told); Ok(b) }
        Err(e) => { manager::bot_is(seat, manager::FAILED, &e); Err(e) }
    }
}
/// The one above them all, who knows each of them and hands work on. OpenMausBot has at most one.
pub fn chief() -> Result<Bot> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    if let Some(had) = all()?.iter().find(|b| b["chiefOfStaff"] == true) && let Some(b) = bot_of(had) {
        // (a new engine comes with one, by its own name)
        if had["name"] == "MausBot" { let _ = ask("PATCH", &format!("/api/bots/{}", b.id), Some(json!({"name": CHIEF}))); }
        return Ok(b);
    }
    let b = bot_of(&ask("POST", "/api/bots", Some(json!({"name": CHIEF})))?["bot"]).ok_or("The Chief of Staff could not be made.")?;
    ask("PATCH", &format!("/api/bots/{}", b.id), Some(json!({"chiefOfStaff": true})))?;
    Ok(b)
}
/// It is deleted there, with its conversations. One that is gone already is fine.
pub fn delete(id: &str) -> Result { if id.is_empty() || !id.is_plain("-_") { return Ok(()); } match ask("DELETE", &format!("/api/bots/{id}"), None) { Err(e) if e != GONE => Err(e), _ => Ok(()) } }

// -------------------------------------------------------------------------------------------------- what it runs on

/// What the user picked under the message box, as in any other chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick { pub ai: String, pub model: Option<String>, pub effort: Option<String> }

/// What fridae's AIs are called there, the likelier one first.
fn names(ai: &str) -> &'static [&'static str] {
    match ai { "claude" => &["claude"], "chatgpt" => &["codex", "chatgpt"], "gemini" => &["antigravity"], "opencode" => &["opencodeGo"], "cursor" => &["cursor"], _ => &[] }
}
/// A model there by what it is called here: as it is, or the first of its family ("opus"), which is the newest.
fn model_of(options: &[&str], want: &str) -> Option<String> {
    let want = want.to_lowercase();
    options.iter().find(|o| o.eq_ignore_ascii_case(&want)).or_else(|| options.iter().find(|o| { let o = o.to_lowercase(); !want.contains(['-', '/', '.']) && o.split(['-', '/']).any(|p| p == want) })).map(|o| o.to_string())
}
/// What the engine is to be told. None: as it is. An error names what it can't do.
fn selection(all: &Value, now: &Value, p: &Pick) -> Result<Option<Value>> {
    let label = match p.ai.as_str() { "claude" => "Claude", "chatgpt" => "ChatGPT", "gemini" => "Gemini", "opencode" => "OpenCode", "cursor" => "Cursor", _ => "that AI" };
    let there = |n: &&str| all["instances"].as_array().into_iter().flatten().find(|i| i["instanceId"] == **n && i["snapshot"]["state"] == "available");
    let Some(i) = names(&p.ai).iter().find_map(|n| there(&n)) else { bail!("Bots can't use {label} on this server yet. Pick another AI under the message box.") };
    let options: Vec<&str> = i["models"]["options"].as_array().into_iter().flatten().filter_map(|o| o.str("id")).collect();
    let same = now["instanceId"] == i["instanceId"];
    let model = match p.model.as_deref().filter(|m| !m.is_empty() && *m != "auto") {
        Some(m) => model_of(&options, m).ok_or_else(|| format!("Bots can't use the model {m}. Pick another one under the message box."))?,
        None if same => now.text("model").into(),
        None => i["models"].text("default").into(),
    };
    let mut to = json!({"instanceId": i["instanceId"], "model": model});
    let efforts = i["capabilities"]["effortLevels"].as_array().cloned().unwrap_or_default();
    if let Some(e) = p.effort.as_deref().filter(|e| efforts.iter().any(|x| x == e)) { to["effort"] = json!(e); } else if same && now["effort"].is_string() { to["effort"] = now["effort"].clone(); }
    Ok((to != *now).then_some(to))
}
/// A Bot runs on what the user picked, from this message on.
pub fn use_model(b: &Bot, p: &Pick) -> Result {
    let now = all()?.iter().find(|x| x["id"] == b.id.as_str()).map(|x| x["modelSelection"].clone()).ok_or(GONE)?;
    let Some(to) = selection(&ask("GET", "/api/instances", None)?, &now, p)? else { return Ok(()) };
    ask("PATCH", &format!("/api/bots/{}", b.id), Some(json!({"modelSelection": to}))).map(|_| ())
}

// --------------------------------------------------------------------------------------------------- what comes in

/// What a turn of fridae's hears from the connection.
enum News { Event(Value), /** a widget to show */ Widget(Value), /** it broke off, and something may be missing */ Cut }
/// A question that the user has not answered yet: which one it is there, and whether it asks for a yes.
#[derive(Clone)]
struct Asked { id: String, leave: bool }

#[derive(Default)]
struct Hub {
    gen_: u64,
    /// the turns that are open in fridae, by conversation
    open: HashMap<String, mpsc::Sender<News>>,
    /// what a bot says while none is: the clock, or another bot, set it to work
    loose: HashMap<String, Vec<String>>,
    asked: HashMap<String, Asked>,
}
static HUB: LazyLock<Mutex<Hub>> = LazyLock::new(Mutex::default);

pub(super) fn came_on(port: u16) {
    let gen_ = { let mut h = lock(&HUB); h.gen_ += 1; h.gen_ };
    crate::bots::engine_is_on();
    thread::spawn(move || while lock(&HUB).gen_ == gen_ && !agents::shutting() {
        if let Err(e) = listen(port, gen_) && lock(&HUB).gen_ == gen_ { eprintln!("[openmausbot] events: {e}"); }
        for to in lock(&HUB).open.values() { let _ = to.send(News::Cut); }
        sleep(millis(500));
    });
}
pub(super) fn went_off() {
    let mut h = lock(&HUB);
    h.gen_ += 1;
    (h.loose, h.asked) = Default::default();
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
            k @ ("message" | "message.patch") => if let Some(w) = widget(v.text("threadId"), &v["message"]) { shown(v.text("threadId"), w, k == "message"); },
            _ => {}
        }
    }
}

fn take(e: Value) {
    let thread = e.text("threadId").to_string();
    let mut h = lock(&HUB);
    if let Some(to) = h.open.get(&thread) { if to.send(News::Event(e.clone())).is_ok() { return; } h.open.remove(&thread); }
    match e.text("type") {
        "item.completed" if e["itemType"] == "assistant_text" => h.loose.entry(thread).or_default().push(e.text("text").into()),
        "turn.completed" => { let said = h.loose.remove(&thread).unwrap_or_default().join("\n\n"); drop(h); if !said.trim().is_empty() { thread::spawn(move || tell(&thread, |a, who| a.said_by(who, &said))); } }
        "request.opened" => { drop(h); thread::spawn(move || tell(&thread, |a, _| put(a, &thread, &e))); }
        _ => {}
    }
}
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
    thread::spawn(move || tell(&thread, |a, who| if new { a.said_event(who, w) } else { a.put("widget", changed(&w["widget"])) }));
}
/// The chat in fridae that a conversation there is, and what its Bot is called.
fn tell(thread: &str, f: impl FnOnce(&Arc<agents::Agent>, &str)) {
    let Ok(bots) = all() else { return };
    let Some(row) = bots.iter().find(|b| bot_of(b).is_some_and(|b| b.thread == thread)) else { return };
    let chat = if row["chiefOfStaff"] == true { crate::bots::engine_chat() } else { manager::who_lives(row.text("id")).map(|(chat, _)| chat) };
    if let Some(a) = chat.and_then(|c| agents::get(&c).or_else(|| agents::open_chat(&c))) { f(&a, row.text("name")); }
}

// ----------------------------------------------------------------------------------------------------- its questions

const YES: &str = "Allow";
const NO: &str = "Don't allow";

/// Its question as fridae's own card. The answer is the user's next message, as with any other AI.
fn put(a: &Arc<agents::Agent>, thread: &str, e: &Value) {
    let leave = e["requestType"] != "question";
    let words = crate::store_util::flat_ws(e.text("summary"));
    let (question, why) = if leave { (format!("May it use {}?", e.str("tool").nonempty().unwrap_or("this")), clamp_chars(&words, 240)) } else { (clamp_chars(&words, crate::app_mcp::tools::ask::QUESTION_MOST), String::new()) };
    let choices: Vec<Value> = if leave { vec![json!({"label": YES}), json!({"label": NO})] } else { e["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|c| !c.trim().is_empty()).map(|c| json!({"label": clamp_chars(&crate::store_util::flat_ws(c), 80)})).take(4).collect() };
    lock(&HUB).asked.insert(thread.into(), Asked { id: e.text("requestId").into(), leave });
    let card = json!({"card": format!("q{}", paths::random_hex(4)), "question": question, "why": why, "options": choices, "other": true, "state": "open", "asked": paths::now_secs()});
    if a.put_question(card).is_err() { a.put("text", json!({"text": if why.is_empty() { question } else { format!("{question}\n\n{why}") }})); }
}
/// What the user said, as the answer to what was asked.
fn answer_to(q: &Asked, text: &str) -> Value {
    let said = text.trim();
    let given = said.strip_prefix("Answer: ").unwrap_or(said);
    let put_off = said.starts_with("Not right now: ");
    let (first, more) = given.split_once("\n\n").unwrap_or((given, ""));
    if !q.leave { return json!({"requestId": q.id, "behavior": "answer", "message": if put_off { "Not right now. Go on as you think best." } else { given }}); }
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
    let (chat, text) = (body.text("chat"), clamp_chars(body.text("text").trim(), 4000));
    let Some(a) = agents::get(chat) else { return err_json("That chat is gone.") };
    if body.text("action") != "press" || text.is_empty() || crate::bots::runs_chat(chat).is_none() { return err_json("That can't be sent from here."); }
    let mut action = json!({"messageId": body["id"], "ref": body["ref"], "rev": body["rev"]});
    for k in ["values", "other"] { if body[k].as_object().is_some_and(|o| !o.is_empty()) { action[k] = body[k].clone(); } }
    { let mut all = lock(&PRESSED); all.retain(|p| p.0 != chat); all.push((chat.into(), text.clone(), action)); }
    match crate::app_mcp::tools::ask::send_as_you(&a, &text) {
        Ok(()) => json!({"ok": true}),
        Err(e) => { lock(&PRESSED).retain(|p| p.0 != chat); err_json(e) }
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
    let (to, news) = mpsc::channel();
    // (before it goes out: the first word may be faster than the way back)
    let asked = { let mut h = lock(&HUB); h.open.insert(b.thread.clone(), to); h.asked.remove(&b.thread) };
    let _seat = Seat(b.thread.clone());
    let button = pressed(chat, text);
    let answered = button.is_none() && asked.is_some_and(|q| { let mut v = answer_to(&q, text); v["threadId"] = json!(b.thread); ask("POST", &format!("/api/bots/{}/respond", b.id), Some(v)).is_ok_and(|r| r["outcome"] != "unavailable") });
    // (it is at something else already: that ends first)
    let mut first = false;
    if !answered {
        let mut m = json!({"text": text});
        if let Some(w) = button { (m["widgetAction"], m["sendId"], m["threadId"]) = (w, json!(format!("fridae-{}", rc::random_hex(12))), json!(b.thread)); }
        first = ask("POST", &format!("/api/bots/{}/messages", b.id), Some(m))?["queued"] == true;
    }
    let (mut said, mut ended): (Vec<String>, Option<Instant>) = (vec![], None);
    loop {
        if over() {
            if !agents::shutting() { let _ = ask("POST", &format!("/api/bots/{}/interrupt", b.id), Some(json!({"threadId": b.thread}))); }
            return Ok(Came::Stopped);
        }
        if ended.is_some_and(|t| t.elapsed() > millis(1500)) { return Ok(Came::Told(said.join("\n\n"))); }
        let e = match news.recv_timeout(millis(200)) {
            Ok(News::Event(e)) => e,
            Ok(News::Widget(w)) => { said.push(w.text("text").into()); hear(Heard::Said(w)); continue }
            Ok(News::Cut) => { if !at_work(b)? { return if said.is_empty() { Err("The Bot's answer got lost on the way. Ask it again.".into()) } else { Ok(Came::Told(said.join("\n\n"))) }; } continue }
            Err(_) => continue,
        };
        match e.text("type") {
            "turn.started" => ended = None,
            "turn.completed" if e["ok"] == true && first => { first = false; ended = Some(Instant::now()); }
            "turn.completed" => {
                if e["ok"] != true && e["stopReason"] != "interrupted" { return Err(trouble(b)); }
                return Ok(Came::Told(said.join("\n\n")));
            }
            "request.opened" => {
                if let Some(a) = agents::get(chat) { put(&a, &b.thread, &e); }
                return Ok(Came::Told(said.join("\n\n")));
            }
            _ => for out in outs(&e) { if let Out::Text(t) = &out { said.push(t.clone()); } hear(Heard::Out(out)); },
        }
    }
}
fn at_work(b: &Bot) -> Result<bool> {
    // (the engine itself went: it takes its turns with it)
    for _ in 0..3 { if let Ok(all) = all() { return Ok(all.iter().any(|x| x["id"] == b.id.as_str() && x["tasks"].as_array().into_iter().flatten().any(|t| t["threadId"] == b.thread.as_str() && t["busy"] == true))); } sleep(millis(500)); }
    bail!("The Bots' engine stopped while the Bot was working. It starts again by itself. Ask the Bot again in a moment.")
}
/// Why a turn did not end well, in the engine's own words: they are in the conversation there.
fn trouble(b: &Bot) -> String {
    const PLAIN: &str = "The Bot stopped before it was done. Ask it again.";
    let Ok(v) = ask("GET", &format!("/api/threads/{}/messages", b.thread), None) else { return PLAIN.into() };
    v["messages"].as_array().into_iter().flatten().rev().take_while(|m| m["role"] != "user").find(|m| matches!(m.text("kind"), "error" | "notice")).map(|m| m.str("text").nonempty().or_else(|| m["error"].str("message").nonempty()).unwrap_or(PLAIN).to_string()).map_or_else(|| PLAIN.into(), |t| clamp_chars(&t, 500))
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
        "item.started" if e["itemType"] == "tool" && !["__ask_user", "__show_widget"].iter().any(|t| e.text("title").ends_with(t)) => vec![Out::ToolArgs(e.text("title").into(), serde_json::from_str(e.text("input")).unwrap_or(Value::Null))],
        "thread.token-usage.updated" => e["contextTokens"].as_u64().filter(|n| *n > 0).map(|used| Out::Context { used, max: None }).into_iter().collect(),
        _ => vec![],
    }
}

#[cfg(test)]
#[path = "talk_tests.rs"]
mod tests;

/// What the service is called where fridae lists them.
pub const fn name() -> &'static str { NAME }
