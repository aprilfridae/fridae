use super::*;

fn instances() -> Value {
    json!({"instances": [
        {"instanceId": "claude", "snapshot": {"state": "available"}, "models": {"default": "claude-sonnet-5-5", "options": [{"id": "claude-opus-5-6"}, {"id": "claude-opus-5-5"}, {"id": "claude-sonnet-5-5"}]}, "capabilities": {"effortLevels": ["low", "high"]}},
        {"instanceId": "codex", "snapshot": {"state": "unavailable"}, "models": {"default": "gpt-6-sol", "options": [{"id": "gpt-6-sol"}]}},
        {"instanceId": "chatgpt", "snapshot": {"state": "available"}, "models": {"default": "gpt-6-sol", "options": [{"id": "gpt-6-sol"}]}},
    ]})
}
fn pick(ai: &str, model: &str, effort: &str) -> Pick { Pick { ai: ai.into(), model: Some(model.to_string()).nonempty(), effort: Some(effort.to_string()).nonempty(), account: None } }

#[test]
fn a_bot_runs_on_what_was_picked_and_is_told_only_when_that_changed() {
    let now = json!({"instanceId": "claude", "model": "claude-sonnet-5-5"});
    let to = |p: Pick| selection(&instances(), &now, &p, None).unwrap();
    assert_eq!(to(pick("claude", "claude-opus-5-5", "high")), Some(json!({"instanceId": "claude", "model": "claude-opus-5-5", "effort": "high"})));
    assert_eq!(to(pick("claude", "opus", "")).unwrap()["model"], "claude-opus-5-6", "the newest of its family");
    // nothing picked, or the same as before: it stays as it is
    for same in [pick("claude", "", ""), pick("claude", "auto", ""), pick("claude", "claude-sonnet-5-5", "extreme")] { assert_eq!(to(same), None); }
    assert_eq!(to(pick("chatgpt", "", "")), Some(json!({"instanceId": "chatgpt", "model": "gpt-6-sol"})), "by the way that is set up");
    // what can't be is said, and nothing else is used in its place
    let no = |p: Pick| selection(&instances(), &now, &p, None).unwrap_err();
    assert!(no(pick("gemini", "", "")).contains("Antigravity") && no(pick("claude", "gpt-9", "")).contains("gpt-9"));
}

#[test]
fn only_a_plain_yes_allows_something() {
    let ask = |leave| Asked { id: "r1".into(), what: if leave { What::Leave } else { What::Question }, bot: "b1".into(), thread: "t1".into() };
    assert_eq!(answer_to(&ask(false), "Answer: Green"), json!({"requestId": "r1", "behavior": "answer", "message": "Green"}));
    assert_eq!(answer_to(&ask(false), "neither, use red"), json!({"requestId": "r1", "behavior": "answer", "message": "neither, use red"}));
    assert!(answer_to(&ask(false), "Not right now: Blue or green?").text("message").starts_with("Not right now."));
    assert_eq!(answer_to(&ask(true), "Answer: Allow"), json!({"requestId": "r1", "behavior": "allow"}));
    for no in ["Answer: Don't allow", "Not right now: May it use Bash?"] { assert_eq!(answer_to(&ask(true), no), json!({"requestId": "r1", "behavior": "deny"}), "{no}"); }
    for other in ["Allow it, but only once", "sure", "Answer: allow"] { assert_eq!(answer_to(&ask(true), other)["behavior"], "deny", "{other}"); }
    assert_eq!(answer_to(&ask(true), "Answer: Don't allow\n\nuse the other folder")["message"], "use the other folder");
}

#[test]
fn what_it_does_looks_like_any_other_ais_turn() {
    let one = |e: Value| outs(&e).pop();
    assert!(matches!(one(json!({"type": "content.delta", "streamKind": "assistant_text", "delta": "Hel"})), Some(Out::TextDelta(t)) if t == "Hel"));
    assert!(matches!(one(json!({"type": "item.completed", "itemType": "assistant_text", "text": "Hello"})), Some(Out::Text(t)) if t == "Hello"));
    assert!(matches!(one(json!({"type": "item.started", "itemType": "tool", "title": "Bash", "input": "{\"command\": \"ls\"}"})), Some(Out::ToolArgs(n, a)) if n == "Bash" && a["command"] == "ls"));
    assert!(matches!(one(json!({"type": "thread.token-usage.updated", "contextTokens": 20571})), Some(Out::Context { used: 20571, max: None })));
    // its question is a card, and what this fridae does not know is left out
    for quiet in [json!({"type": "item.started", "itemType": "tool", "title": "mcp__ogb__ask_user", "input": "{}"}), json!({"type": "turn.progress"}), json!({"type": "something.new"}), json!({})] { assert!(one(quiet.clone()).is_none(), "{quiet}"); }
}

#[test]
fn a_bot_is_known_by_its_main_conversation() {
    assert_eq!(bot_of(&json!({"id": "b-1", "threadId": "t-2", "mainThreadId": "t-1"})), Some(Bot { id: "b-1".into(), thread: "t-1".into() }));
    for bad in [json!({"id": "b/../x", "threadId": "t"}), json!({"id": "b"}), json!({"threadId": "t"})] { assert_eq!(bot_of(&bad), None); }
}

#[test]
fn a_widget_goes_to_the_page_whole_and_its_change_names_it() {
    let m = json!({"id": "m1", "role": "bot", "kind": "widget", "text": "Visitors: 120", "widget": {"v": 1, "root": {"type": "Card", "id": "n1"}, "rev": 2, "settled": {"ref": "n9", "label": "Book"}}});
    let w = widget("t-1", &m).unwrap();
    assert_eq!((w["text"].as_str(), &w["widget"]["id"], &w["widget"]["root"]["id"], &w["widget"]["rev"]), (Some("Visitors: 120"), &json!("m1"), &json!("n1"), &json!(2)));
    let c = changed(&w["widget"]);
    assert!(c["wid"] == "m1" && c["settled"]["label"] == "Book" && c["id"].is_null(), "an event's own id is another");
    // the user's own message, another version, and no widget at all
    for other in [json!({"role": "user"}), json!({"widget": {"v": 2, "root": {"type": "Card"}}}), json!({"widget": null})] {
        let mut m = m.clone();
        for (k, v) in other.as_object().unwrap() { m[k] = v.clone(); }
        assert!(widget("t-1", &m).is_none(), "{other}");
    }
}

#[test]
fn a_press_goes_with_its_own_message_and_no_other() {
    let chat = format!("c-{}", paths::random_hex(4));
    lock(&PRESSED).push((chat.clone(), "Book\nDay: Tue".into(), json!({"ref": "n9"})));
    assert!(pressed(&chat, "something else").is_none() && pressed("c-other", "Book\nDay: Tue").is_none());
    assert_eq!(pressed(&chat, "Book\nDay: Tue\n\n[a note of fridae's]").unwrap()["ref"], "n9");
    assert!(pressed(&chat, "Book\nDay: Tue").is_none(), "once");
    assert!(press(&json!({"action": "press", "chat": chat, "text": "x"}))["ok"] != true);
}
#[test]
fn what_a_person_does_on_the_bots_screen_is_done_only_when_they_say_so() {
    let card = |more: Value| { let mut m = json!({"role": "bot", "signIn": {"site": "example.com", "url": "https://example.com/", "place": "computer"}}); for (k, v) in more.as_object().unwrap() { m["signIn"][k] = v.clone(); } m };
    assert!(hand_needed(&card(json!({}))));
    for over in ["done", "cancelled", "superseded", "expired", "stopped"] { assert!(!hand_needed(&card(json!({(over): true}))), "{over}"); }
    assert!(!hand_needed(&json!({"role": "bot", "text": "hi"})) && !hand_needed(&json!({"role": "user", "signIn": {"site": "x"}})));
    assert!(hand(&json!({"site": "example.com", "reason": "To read the orders."})).0.contains("example.com"));
    assert_eq!(hand(&json!({"site": "", "instruction": "Solve the captcha"})).0, "Solve the captcha");
    assert_eq!(hand_done("Answer: Done"), (true, ""));
    assert_eq!(hand_done("Answer: Done\n\nthe code was sent to my phone"), (true, "the code was sent to my phone"));
    assert_eq!(hand_done("Answer: Not now"), (false, ""));
    // (only the button says that it is done)
    for no in ["Done", "I am not done", "Answer: Donebtful", "Not right now: Sign in to example.com for me?"] { assert!(!hand_done(no).0, "{no}"); }
}
#[test]
fn a_turn_that_never_began_says_why() {
    let m = |role: &str, kind: &str, more: Value| { let mut m = json!({"role": role, "kind": kind}); for (k, v) in more.as_object().unwrap() { m[k] = v.clone(); } m };
    let old = m("bot", "error", json!({"text": "from before"}));
    let you = m("user", "text", json!({"text": "hi"}));
    assert_eq!(why_in(&[old.clone(), you.clone()]), None, "only what came after the user's words counts");
    assert_eq!(why_in(&[old.clone(), you.clone(), m("bot", "error", json!({"text": "No credit left"}))]).unwrap(), "No credit left");
    assert_eq!(why_in(&[you.clone(), m("bot", "activity", json!({"tool": {"name": "error: The model is gone."}}))]).unwrap(), "The model is gone.");
    let vm = why_in(&[you, m("bot", "activity", json!({"tool": {"name": "error: The existing Local VM uses an older desktop; recreate it (Settings → Desktops & browser)."}}))]).unwrap();
    assert!(vm.contains("computer") && !vm.contains("Settings"), "{vm}");
}
#[test]
fn only_the_users_own_answer_answers_a_card_and_only_once() {
    let card = |state: &str| json!({"card": "q1", "state": state, "ask": {"id": "r1", "what": "hand", "bot": "b1", "thread": "t2"}});
    let want = (Asked { id: "r1".into(), what: What::Hand, bot: "b1".into(), thread: "t2".into() }, "q1".to_string());
    assert_eq!(answers(&card("answered"), "Answer: Done"), Some(want.clone()));
    assert_eq!(answers(&card("skipped"), "Not right now: Sign in?"), Some(want));
    assert_eq!(answers(&card("open"), "one that waited in the queue"), None, "nobody answered it yet");
    for text in ["[Jobs] From the app, not from the user.\n", "[Routine] From the app"] { assert_eq!(answers(&card("answered"), text), None, "{text}"); }
    let mut told = card("answered");
    told["told"] = json!(true);
    assert_eq!(answers(&told, "and now something else"), None, "also after fridae started again");
    assert_eq!(answers(&json!({"card": "q2", "state": "answered"}), "x"), None, "a card of fridae's own");
    for bad in [json!({"id": "a/b", "bot": "b", "thread": "t"}), json!({"id": "a", "bot": "../x", "thread": "t"}), json!({"id": "a", "bot": "b"})] { assert_eq!(asked(&json!({"ask": bad})), None); }
}
#[test]
fn what_a_bot_does_for_the_chief_of_staff_is_found_too() {
    let bots = [json!({"id": "b1", "mainThreadId": "t1", "tasks": [{"threadId": "t1"}, {"threadId": "t9"}]}), json!({"id": "b2", "mainThreadId": "t2", "tasks": []})];
    assert_eq!(whose(&bots, "t2", false).unwrap()["id"], "b2");
    assert_eq!(whose(&bots, "t9", true).unwrap()["id"], "b1");
    assert!(whose(&bots, "t9", false).is_none(), "what it says there is for the Chief of Staff");
    assert!(whose(&bots, "t3", true).is_none());
}
#[test]
fn what_was_asked_is_known_by_its_card_too() {
    for (kind, what) in [("question", What::Question), ("hand", What::Hand), ("command", What::Leave), ("", What::Leave)] { assert_eq!(What::of(kind), what); }
}
#[test]
fn a_tool_is_known_by_its_name_and_in_a_line_of_code() {
    let e = |title: &str, input: &str| json!({"type": "item.started", "title": title, "input": input});
    assert!(calls(&e("mcp__agents__select_computer", "{\"surface\":\"vm\"}"), "agents", "select_computer"));
    assert!(calls(&e("execute", "{\"code\": \"return await tools.agents.select_computer({surface:'vm'});\"}"), "agents", "select_computer"));
    assert!(calls(&e("execute", "{\"code\": \"await tools.computer.list_windows({})\"}"), "computer", "") && calls(&e("mcp__computer__click", ""), "computer", ""));
    assert!(!calls(&e("execute", "{\"code\": \"search({query:'select_computer'})\"}"), "agents", "select_computer"), "only looked for");
    assert!(!calls(&e("Bash", "echo tools.computer.x"), "computer", ""));
    let late = json!({"type": "item.updated", "itemType": "tool", "title": "execute", "input": "{\"code\": \"const r = await tools.agents.select_computer({ surface: \\\"vm\\\" });\"}"});
    assert!(calls(&late, "agents", "select_computer"), "as it really came");
}

// ------------------------------------------------------------------------------------------- what is said while it works

/// A stand-in for the engine: what it was asked, and its answer to each message (None: it takes it, and the receipt gets lost).
struct Engine { port: u16, heard: Arc<Mutex<Vec<(String, Value, Instant)>>>, busy: Arc<AtomicBool> }
impl Engine {
    fn new(says: impl Fn(usize) -> Option<(u16, Value)> + Send + 'static) -> Engine {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (port, heard, busy) = (l.local_addr().unwrap().port(), Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(true)));
        let (h, on) = (heard.clone(), busy.clone());
        thread::spawn(move || for c in l.incoming().flatten() {
            let mut r = io::BufReader::new(c);
            let (mut head, mut size) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if io::BufRead::read_line(&mut r, &mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") { size = n.trim().parse().unwrap(); }
                if head.is_empty() { head = line; }
            }
            let mut body = vec![0; size];
            let _ = r.read_exact(&mut body);
            let path = head.split(' ').nth(1).unwrap_or("").to_string();
            if path.is_empty() { continue; }
            let answer = if path.ends_with("/messages") && head.starts_with("POST") {
                let n = { let mut all = lock(&h); all.push((path, serde_json::from_slice(&body).unwrap(), Instant::now())); all.iter().filter(|x| x.0.ends_with("/messages")).count() };
                says(n)
            } else {
                if head.starts_with("POST") { lock(&h).push((path, Value::Null, Instant::now())); }
                Some((200, json!({"bots": [{"id": "b1", "mainThreadId": "t", "tasks": [{"threadId": "t", "busy": on.load(Ordering::SeqCst)}]}], "messages": [{"role": "user"}]})))
            };
            let Some((status, v)) = answer else { continue };
            let v = v.to_string();
            let _ = write!(r.get_mut(), "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{v}", v.len());
        });
        Engine { port, heard, busy }
    }
    fn messages(&self) -> Vec<(Value, Instant)> { lock(&self.heard).iter().filter(|x| x.0.ends_with("/messages")).map(|x| (x.1.clone(), x.2)).collect() }
    fn interrupted(&self) -> bool { lock(&self.heard).iter().any(|x| x.0.ends_with("/interrupt")) }
    fn until(&self, n: usize) { let end = Instant::now() + secs(10); while self.messages().len() < n { assert!(Instant::now() < end, "only {} messages came", self.messages().len()); sleep(millis(5)); } }
}
/// A Bot at work in a chat: the chat, its conversation there, and what comes of the turn with all that was said in it.
type Working = (Arc<agents::Agent>, String, thread::JoinHandle<(Result<Came>, Vec<String>)>);
fn at_work_on(e: &Engine, text: &str) -> Working {
    let a = agents::new_agent(None);
    a.bot_turn_for_test();
    let (thread_, port, me, text) = (format!("t{}", paths::random_hex(1)), e.port, a.clone(), text.to_string());
    let b = Bot { id: "b1".into(), thread: thread_.clone() };
    let turn = thread::spawn(move || {
        super::super::PORT_FOR_TEST.set(Some(port));
        let mut said = vec![];
        let came = super::turn(&b, &me.id, &text, &|| me.stopped_for_test(), &mut |h| if let Heard::Out(Out::Text(t)) = h { said.push(t); });
        (came, said)
    });
    e.until(1);
    (a, thread_, turn)
}
fn happens(thread: &str, e: Value) { let mut e = e; e["threadId"] = json!(thread); take(e); }
fn says(thread: &str, text: &str) { happens(thread, json!({"type": "item.completed", "itemType": "assistant_text", "text": text})); }
fn steer() -> agents::Ask { agents::Ask { steer: Some(true), ..Default::default() } }
fn steered_rows(a: &agents::Agent) -> Vec<String> { a.log_snapshot().iter().filter(|e| e["steered"] == true).map(|e| e.text("text").to_string()).collect() }

#[test]
fn what_is_said_while_a_bot_works_reaches_it_at_once_and_stops_nothing() {
    let e = Engine::new(|n| Some((200, if n == 1 { json!({"ok": true}) } else { json!({"ok": true, "steered": true}) })));
    let (a, t, turn) = at_work_on(&e, "[Jobs] one is done");
    happens(&t, json!({"type": "turn.started"}));
    let sent = Instant::now();
    a.ask("make sure everyone is on task", &steer());
    let shown = sent.elapsed();
    assert_eq!(steered_rows(&a), ["make sure everyone is on task"], "it stands in the chat when it is sent");
    e.until(2);
    let all = e.messages();
    let reached = all[1].1 - sent;
    println!("shown after {shown:?}, at the engine after {reached:?}");
    assert!(shown < millis(500) && reached < secs(2), "{shown:?} {reached:?}");
    assert_eq!(all[1].0["text"], "make sure everyone is on task");
    assert!(all[0].0["sendId"] != all[1].0["sendId"] && all[1].0["sendId"].as_str().is_some_and(|i| (16..=80).contains(&i.len())), "{all:?}");
    says(&t, "All three are at it.");
    e.busy.store(false, Ordering::SeqCst);
    happens(&t, json!({"type": "turn.completed", "ok": true}));
    let (came, said) = turn.join().unwrap();
    assert!(matches!(came, Ok(Came::Told(_))) && said == ["All three are at it."], "{said:?}");
    assert!(!e.interrupted() && !a.stopped_for_test(), "nothing was stopped for it");
    assert!(a.end_for_test().is_empty() && e.messages().len() == 2, "and it is not said a second time");
    agents::remove_agent(&a.id);
}
#[test]
fn a_bot_whose_engine_ends_the_turn_for_the_user_answers_in_the_same_reply() {
    let e = Engine::new(|n| Some((200, if n == 1 { json!({"ok": true}) } else { json!({"ok": true, "queued": true}) })));
    let (a, t, turn) = at_work_on(&e, "Do the long thing");
    happens(&t, json!({"type": "turn.started"}));
    a.ask("how is it going?", &steer());
    e.until(2);
    sleep(millis(300));
    happens(&t, json!({"type": "turn.completed", "ok": false, "stopReason": "interrupted"}));
    sleep(millis(300));
    happens(&t, json!({"type": "turn.started"}));
    says(&t, "Half of it is done.");
    e.busy.store(false, Ordering::SeqCst);
    happens(&t, json!({"type": "turn.completed", "ok": true}));
    let (came, said) = turn.join().unwrap();
    assert!(matches!(came, Ok(Came::Told(_))) && said == ["Half of it is done."], "{said:?}");
    assert!(a.end_for_test().is_empty() && e.messages().len() == 2);
    agents::remove_agent(&a.id);
}
#[test]
fn a_message_whose_receipt_got_lost_is_sent_again_as_the_same_one() {
    let e = Engine::new(|n| (n != 1 && n != 3).then(|| (200, json!({"ok": true}))));
    let (a, t, turn) = at_work_on(&e, "Begin");
    happens(&t, json!({"type": "turn.started"}));
    e.until(2);
    a.ask("and use blue", &steer());
    e.until(4);
    let id = |n: usize| e.messages()[n].0["sendId"].clone();
    assert!(id(0) == id(1) && id(2) == id(3) && id(1) != id(2), "the engine knows them by it: {:?}", e.messages());
    e.busy.store(false, Ordering::SeqCst);
    happens(&t, json!({"type": "turn.completed", "ok": true}));
    assert!(turn.join().unwrap().0.is_ok());
    assert!(a.end_for_test().is_empty() && e.messages().len() == 4);
    agents::remove_agent(&a.id);
}
#[test]
fn what_a_bot_did_not_get_goes_first_when_its_turn_ends() {
    let e = Engine::new(|n| Some(if n == 1 { (200, json!({"ok": true})) } else { (409, json!({"error": "not now"})) }));
    let (a, t, turn) = at_work_on(&e, "Begin");
    happens(&t, json!({"type": "turn.started"}));
    a.ask("and use blue", &steer());
    e.until(2);
    e.busy.store(false, Ordering::SeqCst);
    happens(&t, json!({"type": "turn.completed", "ok": true}));
    assert!(turn.join().unwrap().0.is_ok());
    assert_eq!(e.messages().len(), 2, "it is not tried over and over");
    let left = a.end_for_test();
    assert!(left.len() == 1 && left[0].0 == "and use blue" && left[0].1.shown, "it stands in the chat already");
    assert!(a.next_steer(&[]).is_none(), "and no later turn hears it a second time");
    agents::remove_agent(&a.id);
}
#[test]
fn stop_still_stops_a_bot_and_interrupt_too() {
    let e = Engine::new(|_| Some((200, json!({"ok": true}))));
    let (a, t, turn) = at_work_on(&e, "Begin");
    happens(&t, json!({"type": "turn.started"}));
    a.ask("no, this first", &agents::Ask { interrupt: true, ..steer() });
    assert!(matches!(turn.join().unwrap().0, Ok(Came::Stopped)) && e.interrupted());
    assert_eq!(a.end_for_test().iter().map(|q| q.0.as_str()).collect::<Vec<_>>(), ["no, this first"]);
    agents::remove_agent(&a.id);
}

// ------------------------------------------------------------------------------------------------------ which account it runs on

use crate::app_mcp::tools::testing::serial;
use crate::manager::{self, tests::Rig};

/// The AIs, and what the engine calls its own provider for each. (It has none for Cursor, whose accounts are apart on Linux only.)
#[cfg(unix)]
const ALL: &[(&str, &str)] = &[("claude", "claude"), ("chatgpt", "codex"), ("gemini", "antigravity"), ("opencode", "opencodeGo"), #[cfg(target_os = "linux")] ("cursor", "")];

fn provider(id: &str, driver: &str) -> Value {
    json!({"instanceId": id, "driverKind": driver, "snapshot": {"state": "available", "authenticated": true}, "capabilities": {"effortLevels": []},
        "models": {"default": "gemini-4-neon", "options": [{"id": "gemini-4-neon", "variants": [{"id": "low"}, {"id": "high"}]}, {"id": "gemini-4"}, {"id": "claude-opus-5-6"}, {"id": "opencode/big-pickle"}]}})
}
/// Where an AI's program finds its sign-in, in an account's folder.
fn sign_in_at(ai: &str) -> &'static str {
    match ai { "claude" => ".credentials.json", "chatgpt" => "auth.json", "gemini" => ".gemini/antigravity-cli/antigravity-oauth-token", "opencode" => "data/opencode/auth.json", _ => "config/xdg/cursor/auth.json" }
}
/// What ran: whose message, on which of the engine's providers, and with whose sign-in (read from where the AI's program reads it).
type Ran = (String, String, String);
/// A stand-in for the engine as far as its Bots and accounts go. It changes nothing by itself, so what a message ran on is what
/// fridae had told it by then.
#[derive(Clone, Default)]
struct Providers { port: u16, bots: Arc<Mutex<Vec<Value>>>, all: Arc<Mutex<Vec<Value>>>, told: Arc<Mutex<HashMap<String, Value>>>, ran: Arc<Mutex<Vec<Ran>>>, calls: Arc<Mutex<Vec<String>>> }
impl Providers {
    fn new() -> Providers {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let own = [("claude", "claudeAgent"), ("codex", "codex"), ("antigravity", "antigravityAgent"), ("opencodeGo", "opencodeGo")].map(|(id, driver)| provider(id, driver)).to_vec();
        let g = Providers { port: l.local_addr().unwrap().port(), all: Arc::new(Mutex::new(own)), ..Default::default() };
        let me = g.clone();
        thread::spawn(move || for c in l.incoming().flatten() {
            let mut r = io::BufReader::new(c);
            let (mut head, mut size) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if io::BufRead::read_line(&mut r, &mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") { size = n.trim().parse().unwrap(); }
                if head.is_empty() { head = line; }
            }
            let mut body = vec![0; size];
            let _ = r.read_exact(&mut body);
            let (method, path) = (head.split(' ').next().unwrap_or("").to_string(), head.split(' ').nth(1).unwrap_or("").to_string());
            let v = me.answer(&method, &path, &serde_json::from_slice(&body).unwrap_or_default()).to_string();
            let _ = write!(r.get_mut(), "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{v}", v.len());
        });
        g
    }
    fn answer(&self, method: &str, path: &str, body: &Value) -> Value {
        if method != "GET" { lock(&self.calls).push(format!("{method} {path} {body}")); }
        let parts: Vec<&str> = path.trim_start_matches("/api/").split('/').collect();
        match (method, parts.as_slice()) {
            ("POST", ["bots"]) => {
                let id = format!("b{}", &paths::random_hex(1)[..6]);
                let b = json!({"id": id, "mainThreadId": format!("t-{id}"), "name": body["name"], "modelSelection": {"instanceId": "", "model": ""}, "tasks": []});
                lock(&self.bots).push(b.clone());
                json!({"bot": b})
            }
            ("PATCH", ["bots", id]) => { if let Some(x) = lock(&self.bots).iter_mut().find(|x| x["id"] == *id) { for (k, v) in body.as_object().into_iter().flatten() { x[k] = v.clone(); } } json!({}) }
            ("POST", ["bots", id, "messages"]) => {
                let on = self.on(id);
                lock(&self.ran).push((body.text("text").into(), on.clone(), self.whose(&on)));
                let thread_ = body.text("threadId").to_string();
                thread::spawn(move || { happens(&thread_, json!({"type": "turn.started"})); says(&thread_, "Done."); happens(&thread_, json!({"type": "turn.completed", "ok": true})); });
                json!({"ok": true})
            }
            ("GET", ["instances"]) => json!({"instances": *lock(&self.all)}),
            ("POST", ["instances", "fridae"]) => {
                let id = body.text("instanceId").to_string();
                lock(&self.all).retain(|i| i["instanceId"] != id.as_str());
                if body["entry"].is_object() { lock(&self.all).push(provider(&id, body["entry"].text("driver"))); lock(&self.told).insert(id, body["entry"].clone()); } else { lock(&self.told).remove(&id); }
                json!({"ok": true})
            }
            _ => json!({"bots": *lock(&self.bots), "messages": [{"role": "user"}]}),
        }
    }
    /// Who is signed in where a provider's program looks for it.
    fn whose(&self, id: &str) -> String {
        let told = lock(&self.told).get(id).cloned().unwrap_or_default();
        let at = |k: &str| PathBuf::from(told["environment"].text(k));
        let file = match told.text("driver") {
            "claudeAgent" => PathBuf::from(told["config"].text("configDir")).join(".credentials.json"),
            "codex" => at("CODEX_HOME").join("auth.json"),
            "opencodeGo" => at("XDG_DATA_HOME").join("opencode/auth.json"),
            "customAcp" => at("XDG_CONFIG_HOME").join("cursor/auth.json"),
            "antigravityAgent" => accounts::sign_in_files().into_iter().find(|f| f.parent().and_then(Path::parent).is_some_and(|d| d.ends_with(paths::sha256(id)))).unwrap_or_default(),
            _ => return "the engine's".into(),
        };
        fs::read_to_string(file).unwrap_or_else(|_| "nobody's".into())
    }
    fn on(&self, bot: &str) -> String { lock(&self.bots).iter().find(|b| b["id"] == bot).unwrap()["modelSelection"]["instanceId"].as_str().unwrap().into() }
    fn ran(&self) -> Vec<Ran> { lock(&self.ran).clone() }
}
/// An account of fridae's whose sign-in says whose it is.
fn account(ai: &str, tag: &str, signed: &str) -> String {
    let name = format!("{ai}-2-{tag}");
    let at = crate::accounts::base().join(&name).join(sign_in_at(ai));
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::write(at, signed).unwrap();
    name
}
fn bot_on(ai: &str, name: &str) -> (Rig, Arc<agents::Agent>) {
    let r = Rig::new(&format!("{name}-{ai}"));
    r.by_service(crate::bots::ENGINE);
    let a = agents::get(&r.chat).unwrap();
    a.set_ai(ai);
    (r, a)
}
fn say_to(a: &Arc<agents::Agent>, text: &str) -> Vec<String> {
    let at = a.log_snapshot().len();
    let end = Instant::now() + secs(20);
    // (`send` takes nothing while the turn before is being put away, where the page's message would wait in the queue)
    while !a.log_snapshot()[at..].iter().any(|e| e["kind"] == "user" && e["text"] == text) { assert!(Instant::now() < end, "it never took the message"); a.send(text, &agents::Ask::default()); sleep(millis(5)); }
    while a.busy() { assert!(Instant::now() < end, "the turn never ended: {:?}", a.log_snapshot()); sleep(millis(10)); }
    // (not what fridae says of its settings, which other tests change meanwhile)
    a.log_snapshot()[at..].iter().filter(|e| e["kind"] == "error" && !e.text("text").starts_with("A setting was changed")).map(|e| e.text("text").to_string()).collect()
}
fn with_engine(f: impl FnOnce(&Providers)) {
    let _s = serial();
    crate::bots::add_engine_for_test(true);
    let g = Providers::new();
    super::super::PORT_FOR_TEST.set(Some(g.port));
    accounts::came_on();
    f(&g);
    super::super::PORT_FOR_TEST.set(None);
    crate::bots::add_engine_for_test(false);
}

#[cfg(unix)]
#[test]
fn a_bot_runs_on_the_account_that_was_picked_for_it_and_no_other_bot_does_on_every_ai() {
    with_engine(|g| for (ai, own) in ALL {
        let (two, three) = (account(ai, "botaaa", "the second's"), account(ai, "botbbb", "the third's"));
        crate::accounts::stand_in_many(&[("botaaa", true), ("botbbb", true)]);
        let ((_r1, one), (_r2, other)) = (bot_on(ai, "acct-one"), bot_on(ai, "acct-other"));
        let gate = agents::gate_for_test(&one.id);
        let (made, began) = (|| lock(&g.told).len(), lock(&g.told).len());
        lock(&g.ran).clear();

        // nobody picked anything: the engine's own, as ever, and no account of fridae's is touched
        if !own.is_empty() {
            let why = [say_to(&one, "first"), say_to(&other, "first too")];
            assert!(why.iter().all(Vec::is_empty), "{ai}: {why:?}");
            assert!(g.ran().len() == 2 && g.ran().iter().all(|r| r.1 == *own && r.2 == "the engine's"), "{:?}", g.ran());
        } else { assert!(say_to(&one, "first")[0].contains("No Cursor account is picked")); }
        assert_eq!(made(), began, "{ai}: nothing is set up that nobody asked for");
        lock(&g.ran).clear();

        // picked for one Bot: from its next message, and for that one only
        assert_eq!((one.pick_account(&two).unwrap(), other.pick_account(&three).unwrap()), (2, 3));
        for (a, text) in [(&one, "on two"), (&other, "on three"), (&one, "on two still")] { assert!(say_to(a, text).is_empty(), "{ai}: {:?}", a.log_snapshot()); }
        let ran = g.ran();
        assert_eq!(ran.iter().map(|r| (r.0.as_str(), r.2.as_str())).collect::<Vec<_>>(), [("on two", "the second's"), ("on three", "the third's"), ("on two still", "the second's")], "{ai}");
        assert!(ran[0].1 == ran[2].1 && ran[0].1 != ran[1].1 && made() == began + 2, "{ai}: each account is one of its own there, made once");
        let times = || lock(&g.calls).iter().filter(|c| c.contains("instances/fridae") && c.contains(&format!("{ai}-2-"))).count();
        assert_eq!(times(), 2, "{ai}: and not told of again for each message");

        // and changed again
        one.pick_account(&three).unwrap();
        assert!(say_to(&one, "now three").is_empty());
        assert_eq!((g.ran().last().unwrap().2.as_str(), times()), ("the third's", 2), "{ai}");
        // the other kept its own all the while, and fridae's own setting of the accounts is as it was
        assert!(say_to(&other, "three as before").is_empty() && g.ran().last().unwrap().2 == "the third's");
        assert_eq!(crate::accounts::list(ai), [two.clone(), three.clone()]);
        assert!(gate.running().is_none(), "the computer's one Google account is free again");

        // the chat says so, and still does when it is opened again
        let shown = |a: &Arc<agents::Agent>| a.page_snapshot(false)["events"].as_array().unwrap().iter().rfind(|e| e["kind"] == "account" || e["kind"] == "account_pick").cloned().unwrap();
        assert_eq!((shown(&one)["account"].as_u64(), shown(&one)["name"].as_str()), (Some(3), Some(three.as_str())), "{ai}");
        assert!(one.log_snapshot().iter().any(|e| e["kind"] == "account" && e["account"] == 3 && e["picked"] == true));

        // a sign-in made anew ends what runs on the old one, and a removed account is gone there
        accounts::signed_in_again(ai, Some(&three));
        assert!(say_to(&one, "signed in anew").is_empty() && times() == 3, "{ai}");
        agents::account_removed(ai, &three);
        assert!(!lock(&g.all).iter().any(|i| i.text("instanceId").contains("botbbb")), "{ai}");
    });
}

#[cfg(unix)]
#[test]
fn an_account_that_cant_be_used_is_said_and_no_other_takes_its_place() {
    with_engine(|g| for (ai, _) in ALL {
        let (two, three) = (account(ai, "botccc", "the second's"), account(ai, "botddd", "the third's"));
        crate::accounts::stand_in_many(&[("botccc", true), ("botddd", true)]);
        let (_r, a) = bot_on(ai, "acct-lost");
        a.pick_account(&three).unwrap();
        assert!(say_to(&a, "works").is_empty());
        // not known yet, as after a start: it is tried
        crate::accounts::stand_in_many(&[("botccc", true), ("botddd", false)]);
        assert!(say_to(&a, "not known yet").is_empty());
        let n = g.ran().len();
        // signed out since it was picked
        crate::accounts::stand_in_out(true);
        let why = say_to(&a, "signed out");
        assert!(why.len() == 1 && why[0].contains("account 3, picked for this Bot, isn't signed in"), "{ai}: {why:?}");
        // it is not picked anew either
        assert!(a.pick_account(&three).unwrap_err().contains("isn't signed in"));
        // removed
        crate::accounts::stand_in_many(&[("botccc", true)]);
        let why = say_to(&a, "removed");
        assert!(why.len() == 1 && why[0].contains("not set up any more"), "{ai}: {why:?}");
        let last = a.page_snapshot(false)["events"].as_array().unwrap().iter().rfind(|e| e["kind"] == "account_pick").cloned().unwrap();
        assert!(last["account"] == 0 && last["name"] == three.as_str(), "the page can say so: {last}");
        // the engine says that the sign-in is no good
        crate::accounts::stand_in_many(&[("botccc", true), ("botddd", true)]);
        for i in lock(&g.all).iter_mut().filter(|i| i.text("instanceId").contains("botddd")) { i["snapshot"]["authenticated"] = json!(false); }
        let why = say_to(&a, "refused");
        assert!(why.len() == 1 && why[0].contains("isn't accepted any more"), "{ai}: {why:?}");
        assert_eq!(g.ran().len(), n, "{ai}: nothing was sent to any account meanwhile: {:?}", g.ran());
        // another pick, and it goes on
        a.pick_account(&two).unwrap();
        assert!(say_to(&a, "on two").is_empty());
        assert_eq!(g.ran().last().unwrap().2, "the second's");
    });
}

#[cfg(unix)]
#[test]
fn a_bot_at_work_goes_on_with_the_picked_account_only_when_it_is_done() {
    with_engine(|g| {
        let two = account("claude", "boteee", "the second's");
        crate::accounts::stand_in_many(&[("boteee", true)]);
        let (_r, a) = bot_on("claude", "acct-busy");
        assert!(say_to(&a, "first").is_empty());
        lock(&g.bots)[0]["busy"] = json!(true);
        a.pick_account(&two).unwrap();
        a.send("on two", &agents::Ask::default());
        sleep(millis(900));
        assert!(a.busy() && g.ran().len() == 1, "it waits, and is not sent to the account from before");
        lock(&g.bots)[0]["busy"] = json!(false);
        let end = Instant::now() + secs(10);
        while a.busy() { assert!(Instant::now() < end); sleep(millis(10)); }
        assert_eq!(g.ran().last().unwrap().2, "the second's");
        // agy may put a file of its own in the place of the link, which is not what counts
        let two = account("gemini", "boteee", "the second's");
        let (_r, a) = bot_on("gemini", "acct-link");
        a.pick_account(&two).unwrap();
        assert!(say_to(&a, "one").is_empty());
        let link = accounts::sign_in_files().into_iter().find(|f| fs::read_to_string(f).is_ok_and(|t| t == "the second's") && fs::read_link(f).is_ok_and(|t| t.shown().contains("boteee"))).unwrap();
        fs::remove_file(&link).unwrap();
        fs::write(&link, "an old copy").unwrap();
        assert!(say_to(&a, "two").is_empty());
        assert_eq!(g.ran().last().unwrap().2, "the second's");
        assert!(manager::of_chat(&a.id).is_some());
    });
}

#[cfg(unix)]
#[test]
fn what_was_removed_while_the_engine_was_off_goes_when_it_is_on() {
    with_engine(|g| {
        let keep = account("chatgpt", "botiii", "x");
        crate::accounts::stand_in_many(&[("botiii", true)]);
        for id in [format!("fridae-{keep}"), "fridae-chatgpt-2-gone".into(), "fridae-cursor-own".into(), "codex-of-the-users".into()] { lock(&g.all).push(provider(&id, "codex")); }
        accounts::came_on();
        let left: Vec<String> = lock(&g.all).iter().map(|i| i.text("instanceId").to_string()).filter(|i| i.contains('-')).collect();
        assert_eq!(left, [format!("fridae-{keep}"), "fridae-cursor-own".into(), "codex-of-the-users".into()]);
    });
}

#[test]
fn a_bot_that_is_one_of_the_users_ais_is_not_moved_to_another_account_unasked() {
    let _s = serial();
    crate::accounts::stand_in_many(&[("botggg", true), ("bothhh", true)]);
    let r = Rig::new("google-own-ai");
    let a = agents::get(&r.chat).unwrap();
    a.set_ai("gemini");
    assert!(!crate::bots::on_engine(&a.id));
    a.pick_account("gemini-2-bothhh").unwrap();
    let errors = || a.log_snapshot().iter().filter(|e| e["kind"] == "error").map(|e| e.text("text").to_string()).collect::<Vec<_>>();
    // signed out between the pick and the message, and then removed
    for (left, says) in [(&[("botggg", true), ("bothhh", false)][..], "account 3, picked for this Bot, isn't signed in"), (&[("botggg", true)][..], "not set up any more")] {
        crate::accounts::stand_in_many(left);
        a.send("go on", &agents::Ask::default());
        assert!(errors().last().is_some_and(|e| e.contains(says)), "{:?}", errors());
        assert!(!a.log_snapshot().iter().any(|e| e["kind"] == "account"), "no account took its place");
    }
}

#[test]
fn a_models_level_is_told_apart_from_its_name() {
    let all = json!([{"id": "gemini-4"}, {"id": "gemini-4-neon", "variants": [{"id": "low"}, {"id": "high"}]}, {"id": "gpt-5.3[fast=true]", "variants": [{"id": "xhigh"}]}]);
    let of = |m: &str| thinking(all.as_array().unwrap(), m).map(|(m, l)| format!("{m} {}", l.unwrap_or_default()));
    assert_eq!(of("gemini-4-neon-high").unwrap(), "gemini-4-neon high");
    assert_eq!(of("gemini-4-medium").unwrap(), "gemini-4 medium", "a list that names no levels has the usual ones");
    assert_eq!((of("gpt-5.3").unwrap(), of("gpt-5.3-xhigh").unwrap()), ("gpt-5.3[fast=true] ".into(), "gpt-5.3[fast=true] xhigh".into()));
    for no in ["gemini-4-neon-medium", "gemini-5-high", "gemini-4x-high"] { assert_eq!(of(no), None, "{no}"); }
    let engine = json!({"instances": [provider("antigravity", "x"), provider("fridae-gemini-own", "x")]});
    let now = json!({"instanceId": "fridae-gemini-own", "model": "gemini-4", "variant": "low"});
    let to = |p: Pick, on| selection(&engine, &now, &p, on).unwrap();
    assert_eq!(to(pick("gemini", "gemini-4-neon-high", "high"), Some("fridae-gemini-own")), Some(json!({"instanceId": "fridae-gemini-own", "model": "gemini-4-neon", "variant": "high"})));
    assert_eq!(to(pick("gemini", "", ""), Some("fridae-gemini-own")), None, "what it runs on stays, its level too");
    assert_eq!(to(pick("gemini", "", ""), None).unwrap()["instanceId"], "antigravity", "nothing picked: the engine's own");
    assert!(selection(&engine, &now, &pick("gemini", "", ""), Some("fridae-gemini-2-x")).is_err(), "one that is not there is not replaced");
}

/// The accounts a chat was on, one after the other, and the last thing that went wrong for want of the picked one.
fn accounts_of(a: &agents::Agent) -> (Vec<u64>, Option<String>) {
    let log = a.log_snapshot();
    (log.iter().filter(|e| e["kind"] == "account").filter_map(|e| e["account"].as_u64()).collect(), log.iter().rev().find(|e| e["kind"] == "error" && e.text("text").contains("for this Bot")).map(|e| e.text("text").to_string()))
}
#[test]
fn other_chats_and_bots_on_the_users_own_ais_pick_any_ais_account_as_before() {
    let _s = serial();
    for ai in crate::accounts::AIS {
        let (two, three) = (format!("{ai}-2-keepaa"), format!("{ai}-2-keepbb"));
        let r = Rig::new(&format!("own-{ai}"));
        for (a, bot) in [(agents::new_agent(Some(ai)), false), (agents::get(&r.chat).unwrap(), true)] {
            crate::accounts::stand_in_many(&[("keepaa", true), ("keepbb", true)]);
            a.set_ai(ai);
            assert!(!crate::bots::on_engine(&a.id));
            for (pick, n) in [(&three, 3), (&two, 2), (&String::new(), 1), (&three, 3)] {
                assert_eq!(a.pick_account(pick).unwrap(), n, "{ai}");
                a.send("go on", &agents::Ask::default());
                assert_eq!(accounts_of(&a).0.last(), Some(&(n as u64)), "{ai}, a Bot: {bot}");
            }
            // it is on that account, whose sign-in is just not known, as after a start: it stays there
            crate::accounts::stand_in_many(&[("keepaa", true), ("keepbb", false)]);
            a.send("and on", &agents::Ask::default());
            let (on, why) = accounts_of(&a);
            assert!(on.last() == Some(&3) && why.is_none(), "{ai}, a Bot: {bot}: {on:?} {why:?}");
            // signed out: a chat moves on as it always did, a Bot says so
            crate::accounts::stand_in_out(true);
            a.send("and on", &agents::Ask::default());
            assert_eq!(accounts_of(&a).1.is_some(), bot, "{ai}");
            agents::remove_agent(&a.id);
        }
    }
}
