//! A Bot's jobs on another computer. Both computers are this process: "Laptop" is a second one to the server's hub, whose
//! commands are carried out here (as `chat_relay::poll_loop` does) and whose reports are pushed by hand, so a test says when
//! it hears and when it is on.

use super::tests::Rig;
use super::*;
use crate::app_mcp::{card, drop_chat, tools::testing::*};
use crate::chat_relay::{self, RelayHub};

/// A computer that carries out what comes for it, until it is dropped.
struct Laptop { id: String, off: Arc<AtomicBool>, runs: Option<thread::JoinHandle<()>>, deaf: Arc<AtomicBool> }
impl Laptop {
    fn new(id: &str) -> Laptop {
        lent::forget_for_test();
        let mut l = Laptop { id: id.into(), off: Default::default(), runs: None, deaf: Default::default() };
        l.push(true);
        l.on();
        l
    }
    fn push(&self, takes: bool) {
        let projects: Vec<Value> = projects::list().iter().map(|p| json!({"projectId": crate::app_mcp::project_id(p.text("path")), "name": p["name"]})).collect();
        let mut v = json!({"machine_name": self.name(), "chats": [], "projects": projects});
        if takes { v["jobs"] = json!(lent::reports()); }
        assert_eq!(RelayHub::shared().handle_push(&v, Some(&self.id))["ok"], true);
    }
    fn name(&self) -> String { format!("Laptop {}", self.id) }
    fn on(&mut self) {
        let (id, off, deaf) = (self.id.clone(), Arc::new(AtomicBool::new(false)), self.deaf.clone());
        self.off = off.clone();
        self.runs = Some(thread::spawn(move || while !off.load(Ordering::Relaxed) {
            let got = RelayHub::shared().handle_poll(&id, 0.05);
            for c in got.items("commands") {
                let out = chat_relay::execute_local_command(&c["payload"]);
                if deaf.load(Ordering::Relaxed) { continue; }
                let ack = match out { Ok(r) => json!({"cmd_id": c["cmd_id"], "ok": true, "result": r}), Err((code, e)) => json!({"cmd_id": c["cmd_id"], "ok": false, "code": code, "error": e}) };
                RelayHub::shared().handle_ack(&ack, Some(&id));
            }
        }));
        until("the laptop to be on", || self.seen_on());
    }
    fn seen_on(&self) -> bool { chat_relay::job_board("", Duration::ZERO).unwrap().items("machines").any(|m| m.text("id") == self.id && m["online"] == true) }
    fn sleep(&mut self) {
        self.off.store(true, Ordering::Relaxed);
        if let Some(t) = self.runs.take() { t.join().unwrap(); }
        RelayHub::shared().long_ago_for_test(&self.id);
        assert!(!self.seen_on());
    }
    /// It tells the server how its jobs stand, and the Bot's computer looks.
    fn tells(&self) { self.push(true); look(); }
}
impl Drop for Laptop {
    fn drop(&mut self) {
        self.off.store(true, Ordering::Relaxed);
        if let Some(t) = self.runs.take() { let _ = t.join(); }
        for l in lent::all_for_test() { if let Some(a) = agents::get(&l.chat) { drop_chat(&a); } }
        lent::forget_for_test();
        RelayHub::shared().forget_for_test(&self.id);
    }
}
fn look() { away::hear(&chat_relay::job_board("", Duration::ZERO).unwrap()); }
fn on(r: &Rig, l: &Laptop, title: &str, after: &[&str]) -> Job {
    start(&r.project, Start { title: title.into(), message: format!("Do {title}."), after: after.iter().map(|s| s.to_string()).collect(), machine: l.name(), ..Default::default() }).unwrap()
}
fn raw(j: &Job) -> String { chat_relay::split_qualified(&j.chat).expect("its chat has its computer in front").1.to_string() }
fn shown(r: &Rig, id: &str) -> Value { r.m().json()["jobs"].as_array().unwrap().iter().find(|j| j["id"] == id).unwrap().clone() }

#[test]
fn paired_usage_counts_once_even_when_a_worker_repeats_a_report() {
    let _s = serial();
    let r = Rig::new("paired-cost");
    let l = Laptop::new("paired-price");
    cost::set(&r.project, &json!({"attempts":1})).unwrap();
    let j = on(&r, &l, "Build", &[]);
    let chat = raw(&j);
    chat_started(&chat,false);
    cost::record(&chat,&json!({"cost":0.25}));
    l.tells();
    l.tells();
    cost::record(&chat,&json!({"cost":0.5,"cost_estimated":true}));
    l.tells();
    let request = r.m().json()["requests"][0].clone();
    assert_eq!(request["starts"],1);
    assert_eq!(request["total"]["reported"],0.25);
    assert_eq!(request["total"]["estimated"],0.5);
    assert_eq!(request["total"]["turns"],2);
    let old = verify::Proof { state:"ci".into(), ticket:"budget".into(), repo:"a/b".into(), number:11, head:"abc".into(), ..Default::default() };
    let failed = verify::Proof { state:"failed".into(), result:"Linux failed".into(), ..old.clone() };
    assert!(lent::record(&chat,&old,true));
    assert!(lent::reserve_repair(&chat,&old,&failed).unwrap_err().contains("attempt"));
}

#[test]
fn a_retried_remote_job_rejects_duplicate_sends_and_late_reports() {
    let _s = serial();
    let r = Rig::new("far-attempt");
    let l = Laptop::new("far-attempt");
    let j = on(&r, &l, "Package", &[]);
    let c = raw(&j);
    chat_started(&c, false);
    chat_ended(&c, &Outcome::Failed, "build failed");
    l.tells();
    let failed = r.job(&j.id);
    let mut stale = lent::reports().into_iter().find(|v| v["chat"] == c).unwrap();
    assert_eq!(failed.state, FAILED);
    message_job(&r.project, &j.id, "Retry the build.").unwrap();
    let _ = message_job(&r.project, &j.id, "Retry the build.");
    assert_eq!(r.said_to(&c).len(), 2);
    chat_started(&c, false);
    l.tells();
    let now = r.job(&j.id);
    assert_eq!(now.state, WORKING);
    assert_eq!(now.attempts.history.len(), 1);
    stale["state"] = json!("done");
    stale["branch"] = json!("old");
    stale["said"] = json!("stale");
    away::hear_one(&r.project, &r.chat, &failed, &stale);
    let later = r.job(&j.id);
    assert_eq!(later.state, WORKING);
    assert_ne!(later.far.as_ref().unwrap().branch, "old");
    assert_ne!(later.far.as_ref().unwrap().said, "stale");
    stale["state"] = json!(lent::GONE);
    away::hear_one(&r.project, &r.chat, &failed, &stale);
    assert_eq!(r.job(&j.id).state, WORKING);
    drop_chat(&agents::get(&c).unwrap());
}

#[test]
fn a_job_on_another_computer_wakes_the_bot_when_it_is_done() {
    let _s = serial();
    let r = Rig::new("far");
    let l = Laptop::new("far-1");
    let j = on(&r, &l, "Windows build", &[]);
    assert_eq!((j.state.as_str(), shown(&r, &j.id)["far"]["name"].as_str()), (WORKING, Some(l.name().as_str())));
    let there = raw(&j);
    let a = agents::get(&there).expect("a chat of its own there");
    assert!(a.name() == "Windows build" && a.project().is_some_and(|p| projects::same(&p, &r.project)), "in the project of the same name");
    assert_eq!(r.said_to(&there), ["Do Windows build."]);
    // it works, ends, and the Bot hears it once
    chat_started(&there, false);
    l.tells();
    assert_eq!(r.job(&j.id).state, WORKING);
    a.put("text", json!({"text": "The installer is built.\nSTATUS: DONE"}));
    chat_ended(&there, &Outcome::Done, "The installer is built.\nSTATUS: DONE");
    l.tells();
    assert_eq!((r.job(&j.id).state.as_str(), r.job(&j.id).note.as_str()), (DONE, "The installer is built"));
    until("the Bot to be told", || r.said_to(&r.chat).len() == 1);
    let told = &r.said_to(&r.chat)[0];
    assert!(told.contains(&format!("on {}", l.name())) && told.contains(&j.chat) && told.contains("> The installer is built."), "{told}");
    l.tells();
    l.tells();
    sleep(GATHER * 3);
    assert_eq!(r.said_to(&r.chat).len(), 1, "the same news is news once");
    // sent back to work by its id, as any other
    message_job(&r.project, &j.id, "Sign it too.").unwrap();
    assert_eq!(r.said_to(&there).last().unwrap(), "Sign it too.");
    let v = overview(&r.project);
    assert!(v["jobs"][0]["computer"] == l.name().as_str() && v["jobs"][0]["link"].as_str().unwrap().contains(&j.chat), "{v}");
    assert!(v["otherComputers"].as_array().unwrap().iter().any(|c| c["computer"] == l.name().as_str() && c["on"] == true && c["hasProject"] == true), "{v}");
}

#[test]
fn a_computer_that_sleeps_makes_its_job_wait_and_not_end() {
    let _s = serial();
    let r = Rig::new("far-sleep");
    let mut l = Laptop::new("far-2");
    let j = on(&r, &l, "Long one", &[]);
    let (after, there) = (r.start("Next", &[&j.id]), raw(&j));
    chat_started(&there, false);
    l.tells();
    l.sleep();
    look();
    let v = shown(&r, &j.id);
    assert_eq!((v["state"].as_str(), v["far"]["asleep"].as_bool(), v["note"].as_str()), (Some(WAITING), Some(true), Some(format!("Goes on when {} is back", l.name()).as_str())));
    assert_eq!(r.job(&after.id).state, WAITING, "what comes after it does not start");
    sleep(GATHER * 3);
    look();
    assert!(r.said_to(&r.chat).is_empty(), "and the Bot is not woken for it");
    assert!(message_job(&r.project, &j.id, "Are you there?").unwrap_err().contains("offline"));
    // a job that is given to it now starts by itself once it is back
    let late = on(&r, &l, "Later", &[]);
    assert!(late.state == WAITING && late.waits_for().unwrap().contains(&l.name()), "{late:?}");
    // it was closed in the middle, which it says when it is back
    chat_ended(&there, &Outcome::Done, "Done after all.");
    l.on();
    l.tells();
    assert_eq!(r.job(&j.id).state, DONE);
    until("the late one to start", || r.job(&late.id).state == WORKING && !r.job(&late.id).chat.is_empty());
    assert_eq!(r.said_to(&raw(&r.job(&late.id))), ["Do Later."]);
}

#[test]
fn a_question_there_is_answered_from_the_bots_chat() {
    let _s = serial();
    let r = Rig::new("far-ask");
    let l = Laptop::new("far-3");
    let j = on(&r, &l, "Payments", &[]);
    let (there, asks) = (raw(&j), || r.m().json()["asks"].as_array().unwrap().clone());
    let a = agents::get(&there).unwrap();
    let ask = |id: &str| a.put_question(json!({"card": id, "question": "Stripe or Paddle?", "why": "", "options": [{"label": "Stripe"}, {"label": "Paddle"}], "other": true, "state": "open", "asked": paths::now_secs() - 5000.0})).unwrap();
    ask("q1");
    chat_ended(&there, &Outcome::Needs("Stripe or Paddle?".into()), "STATUS: DONE");
    l.tells();
    assert_eq!(r.job(&j.id).state, NEEDS);
    let got = asks();
    assert!(got.len() == 1 && got[0]["card"] == "q1" && got[0]["chat"] == j.chat.as_str() && got[0]["job"] == j.id.as_str() && got[0]["title"] == "Payments", "{got:?}");
    assert!(got[0]["in"].as_f64().unwrap() > 20.0, "the Bot has its moment from when it could know, whatever that computer's clock says");
    assert!(still_asks(&r.project, &j.id).is_err());
    // the user answers there, once
    let press = |b: Value| { let mut b = b; (b["project"], b["action"], b["job"]) = (json!(r.project), json!("answer"), json!(j.id)); api_post(&b) };
    assert_eq!(press(json!({"card": "q0", "choice": "Stripe"}))["ok"], false);
    assert_eq!(press(json!({"card": "q1", "choice": "Stripe"}))["ok"], true);
    assert_eq!(a.question("q1").unwrap()["answer"], "Stripe");
    assert!(asks().is_empty() && press(json!({"card": "q1", "choice": "Paddle"}))["ok"] == false);
    // the next one the Bot answers, in its own name
    until("the chat to rest", || !a.busy());
    ask("q2");
    l.tells();
    assert_eq!(read_ask(&r.project, &j.id).unwrap()["card"], "q2");
    assert!(answer_ask(&r.project, &j.id, "q9", Some("Stripe"), None).is_err());
    answer_ask(&r.project, &j.id, "q2", Some("Paddle"), None).unwrap();
    let q = a.question("q2").unwrap();
    assert_eq!((q["answer"].as_str(), q["by"].as_str()), (Some("Paddle"), Some(r.m().bot.name.as_str())));
}

#[test]
fn only_the_user_presses_allow_there() {
    let _s = serial();
    let r = Rig::new("far-allow");
    let mut l = Laptop::new("far-4");
    let j = on(&r, &l, "Tidy up", &[]);
    let a = agents::get(&raw(&j)).unwrap();
    a.set_running_for_test(true);
    let b = a.clone();
    let h = thread::spawn(move || card::ask(&b, "claude", card::CardSpec { title: "Delete a project".into(), text: "Its folder goes.".into(), allow: "Delete it".into() }, &AtomicBool::new(false)));
    until("the card", || !card::waiting(&a.id).is_empty());
    l.tells();
    let shown = r.m().json()["asks"][0].clone();
    let id = shown["card"].as_str().unwrap().to_string();
    assert!(shown["kind"] == "allow" && shown["in"] == 0.0 && shown["name"] == "Delete a project", "{shown}");
    // no AI sees its id, and with it could do nothing
    let read = read_ask(&r.project, &j.id).unwrap().to_string();
    assert!(!read.contains(&id) && !overview(&r.project).to_string().contains(&id));
    assert!(answer_ask(&r.project, &j.id, &id, Some("Delete it"), None).is_err());
    assert!(!fs::read_to_string(file()).unwrap().contains(&id), "nor is it written down");
    assert_eq!(api_post(&json!({"project": r.project, "action": "answer", "job": j.id, "card": id, "allow": true}))["ok"], true);
    assert_eq!(h.join().unwrap(), card::Answer::Allowed);
    a.set_running_for_test(false);
    l.sleep();
}

#[test]
fn a_secret_goes_to_that_computer_and_stays_nowhere_else() {
    let _s = serial();
    let r = Rig::new("far-secret");
    let l = Laptop::new("far-18");
    let j = on(&r, &l, "Payments", &[]);
    let a = agents::get(&raw(&j)).unwrap();
    a.set_running_for_test(true);
    let b = a.clone();
    let private = card::Private { about: "stripe".into(), fields: vec![card::Field { label: "Key".into(), lines: false, plain: false }], url: String::new(), site: String::new() };
    let h = thread::spawn(move || card::ask_private(&b, "claude", card::CardSpec { title: "Stripe key".into(), text: "To take payments.".into(), allow: "Save".into() }, private, &AtomicBool::new(false)));
    until("the card", || !card::waiting(&a.id).is_empty());
    l.tells();
    let shown = r.m().json()["asks"][0].clone();
    assert!(shown["kind"] == "secret" && shown["private"]["fields"][0]["label"] == "Key" && shown["in"] == 0.0, "{shown}");
    let id = shown["card"].as_str().unwrap().to_string();
    let read = read_ask(&r.project, &j.id).unwrap();
    assert!(read["kind"] == "secret" && !read.to_string().contains(&id), "{read}");
    assert_eq!(api_post(&json!({"project": r.project, "action": "answer", "job": j.id, "card": id, "values": ["sk-MARKER-77"]}))["ok"], true);
    let (how, kept) = h.join().unwrap();
    let dir = kept.expect("it is in a file there").dir;
    assert_eq!(how, card::Answer::Given);
    a.set_running_for_test(false);
    l.tells();
    // the Bot's data, what it is told, both logs and what the server writes down know nothing of it
    let hub = fs::read_to_string(paths::private_dir().join("chat-relay/machines.json")).unwrap_or_default();
    let all = [fs::read_to_string(file()).unwrap(), r.m().json().to_string(), overview(&r.project).to_string(), json!(lent::reports()).to_string(), hub].join("");
    assert!(!all.contains("MARKER"));
    assert!(!all.contains(&id), "nor of the card");
    assert!(!json!(a.log_snapshot()).to_string().contains("MARKER"), "and not even its own chat has the value");
    crate::app_mcp::secrets::discard(&dir);
}

#[test]
fn paired_request_survives_restart_and_only_its_own_lead_can_replace_it() {
    let _s = serial();
    let r = Rig::new("paired-request");
    let _l = Laptop::new("paired-checkpoint");
    let lead = format!("bot-pc~{}", r.chat);
    let ask = json!({"action": "job", "from_chat": lead, "job": "j1", "title": "Package", "message": "Check only Linux", "project_name": projects::name_of(&r.project)});
    let one = lent::command(&ask).unwrap();
    let chat = one.text("chatId");
    chat_started(chat, false);
    handoff::request(true, "gemini", chat, &Sender::Chat(lead.clone()), ask.text("message"));
    handoff::request(true, "gemini", chat, &Sender::Chat("other-pc~c1".into()), "Wrong task");
    lent::restart_for_test();
    lent::catch_up();
    let moved = crate::memory_files::outgoing(chat).unwrap().unwrap();
    assert!(moved.text("text").contains("Request: Check only Linux") && !moved.text("text").contains("Wrong task"));
    lent::command(&json!({"action": "job_over", "from_chat": lead, "chat_id": chat})).unwrap();
    drop_chat(&agents::get(chat).unwrap());
}

#[test]
fn a_lost_answer_does_not_make_two_chats() {
    let _s = serial();
    let r = Rig::new("far-twice");
    let l = Laptop::new("far-5");
    let ask = json!({"action": "job", "from_chat": format!("bot-pc~{}", r.chat), "job": "j1", "title": "Once", "message": "Do it.", "project_name": projects::name_of(&r.project)});
    let one = lent::command(&ask).unwrap();
    assert_eq!(lent::command(&ask).unwrap()["chatId"], one["chatId"], "asked again it is the same job");
    let c = one["chatId"].as_str().unwrap();
    assert_eq!(r.said_to(c).len(), 1);
    // another computer has no say in it, and none about a chat that is no job of its
    for (from, chat) in [("other-pc~c1", c), ("bot-pc~c1", r.chat.as_str())] {
        for action in ["job_send", "job_answer", "job_allow", "job_over"] { assert!(lent::command(&json!({"action": action, "from_chat": from, "chat_id": chat, "message": "x", "card": "q"})).is_err(), "{action} from {from}"); }
    }
    // it is written down: a restart in the middle ends the work, and says so
    chat_started(c, false);
    lent::restart_for_test();
    lent::catch_up();
    let l1 = lent::all_for_test().pop().unwrap();
    assert!(l1.state == STOPPED && l1.note.contains("closed there"), "{l1:?}");
    lent::command(&json!({"action": "job_over", "from_chat": "bot-pc~c1", "chat_id": c})).unwrap();
    assert!(lent::all_for_test().is_empty() && agents::get(c).is_some(), "the job is over, its chat stays");
    drop_chat(&agents::get(c).unwrap());
    drop(l);
}

#[test]
fn a_computer_that_does_not_answer_is_tried_again() {
    let _s = serial();
    let r = Rig::new("far-deaf");
    let l = Laptop::new("far-6");
    // the job got there, only the answer did not come back: what it says of itself tells which chat it is
    l.deaf.store(true, Ordering::Relaxed);
    let project = r.project.clone();
    let name = l.name();
    let h = thread::spawn(move || start(&project, Start { title: "Quiet".into(), message: "Do it.".into(), machine: name, ..Default::default() }));
    until("it to be there", || lent::all_for_test().len() == 1);
    l.tells();
    let j = h.join().unwrap().unwrap();
    assert!(j.state == WORKING && raw(&j) == lent::all_for_test()[0].chat, "{j:?}");
    l.deaf.store(false, Ordering::Relaxed);
}

#[test]
fn what_cannot_start_there_is_said_at_once() {
    let _s = serial();
    let r = Rig::new("far-no");
    let l = Laptop::new("far-7");
    let go = |machine: &str| start(&r.project, Start { title: "x".into(), message: "y".into(), machine: machine.into(), ..Default::default() });
    assert!(go("Toaster").unwrap_err().contains(&l.name()), "it names the ones there are");
    RelayHub::shared().handle_push(&json!({"machine_name": l.name(), "projects": [{"projectId": "p1", "name": "Another"}]}), Some(&l.id));
    assert!(go(&l.name()).unwrap_err().contains("no project called"));
    RelayHub::shared().forget_for_test(&l.id);
    l.push(false);
    assert!(go(&l.name()).unwrap_err().contains("too old"), "an app that never says a word of its jobs could not be followed");
    assert!(r.m().jobs.is_empty());
    // this computer by its own name is no other one
    let here = go(&chat_relay::local_machine_name()).unwrap();
    assert!(here.far.is_none() && agents::get(&here.chat).is_some());
}

#[test]
fn each_computer_has_its_own_limit_and_hears_where_the_work_before_is() {
    let _s = serial();
    let r = Rig::new("far-limit");
    let l = Laptop::new("far-8");
    set_for_test(&json!({"project": r.project, "at_once": 1}));
    let (here, there, more) = (r.start("Here", &[]), on(&r, &l, "There", &[]), on(&r, &l, "More", &[]));
    assert_eq!((here.state.as_str(), there.state.as_str(), more.state.as_str()), (WORKING, WORKING, WAITING));
    let then = r.start("Then", &[&there.id]);
    chat_ended(&raw(&there), &Outcome::Done, "It is in.");
    // (what that computer says of its branch)
    l.push(true);
    let mut board = chat_relay::job_board("", Duration::ZERO).unwrap();
    for m in board["machines"].as_array_mut().unwrap() { for j in m["jobs"].as_array_mut().unwrap() { if j["job"] == there.id.as_str() { j["branch"] = json!("fridae/there"); } } }
    away::hear(&board);
    until("the next one there", || r.job(&more.id).state == WORKING);
    until("the Bot to be told", || !r.said_to(&r.chat).is_empty());
    chat_ended(&here.chat, &Outcome::Done, "Here is in.");
    chat_ended(&r.chat, &Outcome::Done, "");
    until("what comes after", || r.job(&then.id).state == WORKING);
    let said = r.said_to(&r.job(&then.id).chat).join("");
    assert!(said.contains(&l.name()) && said.contains("git fetch origin fridae/there"), "{said}");
}

#[test]
fn taken_back_dropped_and_deleted_there() {
    let _s = serial();
    let r = Rig::new("far-gone");
    let l = Laptop::new("far-9");
    let (a, b, c) = (on(&r, &l, "A", &[]), on(&r, &l, "B", &[]), on(&r, &l, "C", &[]));
    assert_eq!(lent::all_for_test().len(), 3);
    release(&r.project, &a.chat, true).unwrap();
    drop_job(&r.project, &b.id);
    until("that computer to let go of them", || lent::all_for_test().len() == 1);
    assert!(agents::get(&raw(&a)).is_some() && agents::get(&raw(&b)).is_some(), "their chats go on");
    for j in [&a, &b] { drop_chat(&agents::get(&raw(j)).unwrap()); }
    // the user writes in the third one there, which the Bot hears, and deletes it
    user_wrote(&raw(&c), "Use the blue one");
    chat_started(&raw(&c), true);
    l.tells();
    assert!(news_for(&r.chat).contains("\"Use the blue one\""));
    chat_deleted(&raw(&c));
    l.tells();
    assert!(r.m().jobs.is_empty());
    drop_chat(&agents::get(&raw(&c)).unwrap());
    // a chat there takes work too, by its id; one that works for somebody already does not
    let free = agents::new_agent(Some("claude"));
    free.set_project(&r.project);
    let give = |t: &str| start(&r.project, Start { title: t.into(), message: format!("Do {t}."), chat: chat_relay::qualify(&l.id, &free.id), ..Default::default() }).unwrap();
    let j = give("Known");
    assert_eq!((raw(&j), r.said_to(&free.id).join("")), (free.id.clone(), "Do Known.".to_string()));
    assert_eq!(give("Known again").id, j.id, "one chat is one job's");
    assert!(adopt(&r.project, &free.id, false).unwrap_err().contains("another computer"));
}

#[test]
fn a_jobs_chat_that_moves_takes_its_job_along() {
    let _s = serial();
    let r = Rig::new("far-move");
    let l = Laptop::new("far-10");
    let j = r.start("Moves", &[]);
    // it was moved there: the chat it is there now is another one in this process
    let new = agents::new_agent(Some("claude"));
    new.set_project(&r.project);
    new.set_running_for_test(true);
    chat_moved(&j.chat, Some((&l.id, &new.id)));
    let now = r.job(&j.id);
    assert!(now.state == WORKING && raw(&now) == new.id && now.on() == Some(l.name().as_str()), "{now:?}");
    assert!(r.said_to(&new.id).is_empty(), "nothing is said in it");
    new.set_running_for_test(false);
    chat_ended(&new.id, &Outcome::Done, "Built there.");
    l.tells();
    assert_eq!((r.job(&j.id).state.as_str(), r.job(&j.id).note.as_str()), (DONE, "Built there"));
    // and back: from there the job is one of this computer's again
    let home = agents::new_agent(Some("claude"));
    home.set_project(&r.project);
    chat_moved(&new.id, Some((&crate::paired::local_node_id(), &home.id)));
    l.tells();
    let back = r.job(&j.id);
    assert!(back.far.is_none() && back.chat == home.id && back.state == DONE, "{back:?}");
    until("that computer to let go", || lent::all_for_test().is_empty());
    // moved by an app that does not say where to, it is as before
    let k = r.start("Older", &[]);
    chat_moved(&k.chat, None);
    assert_eq!(r.job(&k.id).state, STOPPED);
    for a in [new, home] { drop_chat(&a); }
    drop_chat(&agents::get(&j.chat).unwrap());
}

#[test]
fn a_move_that_did_not_happen_loses_no_end() {
    let _s = serial();
    let r = Rig::new("far-stay");
    let j = r.start("Stays", &[]);
    let a = agents::get(&j.chat).unwrap();
    a.add_user_event_for_test("Do Stays.");
    a.put("text", json!({"text": "It is in.\nSTATUS: DONE"}));
    agents::hold_for_move(&a.id, true, "aa11", true).unwrap();
    assert_eq!(r.job(&j.id).state, WORKING);
    agents::hold_for_move(&a.id, false, "aa11", false).unwrap();
    assert_eq!(r.job(&j.id).state, DONE);
}

#[test]
fn a_missing_report_never_proves_that_the_worker_stopped() {
    let _s = serial();
    let r = Rig::new("far-lost");
    let l = Laptop::new("far-11");
    let j = on(&r, &l, "Lost", &[]);
    let chat = agents::get(&raw(&j)).unwrap();
    lent::forget_for_test();
    l.tells();
    assert_eq!(r.job(&j.id).state, WORKING, "it may only not have said so yet");
    sleep(millis(400));
    l.tells();
    assert_eq!(r.job(&j.id).state, WORKING);
    assert_eq!(shown(&r, &j.id)["attempt"]["state"], "unknown");
    assert!(message_job(&r.project, &j.id, "Try again").is_err());
    drop_chat(&chat);
}

#[test]
fn nobody_reads_or_steers_another_computers_jobs() {
    let _s = serial();
    let r = Rig::new("far-own");
    let l = Laptop::new("far-12");
    let j = on(&r, &l, "Mine", &[]);
    l.push(true);
    let board = |dev: Option<&str>| chat_relay::api_get("/api/chat-relay/jobs", "/api/chat-relay/jobs?wait=0", dev);
    let has = |v: &Value| v.items("machines").any(|m| m.items("jobs").any(|x| x["job"] == j.id.as_str()));
    assert!(has(&board(None)) && !has(&board(Some("third-pc"))), "a computer is told of its own Bots' jobs only");
    let own = crate::paired::local_node_id();
    let send = |dev: &str| chat_relay::api_post("/api/chat-relay/command", &json!({"machine": l.id, "payload": {"action": "job_send", "from_chat": format!("{own}~{}", r.chat), "chat_id": raw(&j), "message": "Stop."}}), Some(dev));
    assert_eq!(send("third-pc")["ok"], false);
    assert_eq!(r.said_to(&raw(&j)), ["Do Mine."]);
    // the server waits for news, and not longer than it was asked to
    let v = chat_relay::job_board("", Duration::ZERO).unwrap();
    let t = Instant::now();
    assert_eq!(chat_relay::job_board(v.text("mark"), millis(150)).unwrap()["mark"], v["mark"]);
    assert!(t.elapsed() >= millis(140));
}

#[test]
fn the_bots_tools_start_it_there() {
    let _s = serial();
    let r = Rig::new("far-tool");
    let l = Laptop::new("far-13");
    let lead = agents::get(&r.chat).unwrap();
    lead.set_running_for_test(true);
    let got = ok(&call(&lead, "project_manager", json!({"action": "start", "title": "By tool", "message": "Do it.", "machine": l.name(), "modelSelection": {"ai": "claude"}})));
    assert!(got["computer"] == l.name().as_str() && got["chatId"].as_str().unwrap().starts_with("far-13~") && got["note"].is_null(), "{got}");
    let (_, why) = err(&call(&lead, "project_manager", json!({"action": "start", "title": "x", "message": "y", "machine": "Toaster"})));
    assert!(why.contains("Toaster"), "{why}");
    // stopping it stops the chat there
    let there = agents::get(chat_relay::split_qualified(got["chatId"].as_str().unwrap()).unwrap().1).unwrap();
    there.set_running_for_test(true);
    ok(&call(&lead, "project_manager", json!({"action": "update", "job": got["job"], "state": "stopped", "note": "Not needed"})));
    assert!(there.stop_requested());
    there.set_running_for_test(false);
    // a Bot stays where it is, and a chat over there is not this computer's to move
    let (_, why) = err(&call(&lead, "chat_handoff", json!({"machine": l.name()})));
    assert!(why.contains("stays on this computer"), "{why}");
    let (_, why) = err(&call(&lead, "chat_handoff", json!({"machine": l.name(), "chatId": got["chatId"]})));
    assert!(why.contains("on another computer"), "{why}");
    lead.set_running_for_test(false);
}

#[test]
fn work_that_was_cut_off_there_is_told_and_what_the_user_did_is_not() {
    let _s = serial();
    let r = Rig::new("far-cut");
    let l = Laptop::new("far-14");
    let (cut, mine) = (on(&r, &l, "Cut", &[]), on(&r, &l, "Mine", &[]));
    for j in [&cut, &mine] { chat_started(&raw(j), false); }
    l.tells();
    // that computer started anew in the middle of one; the user stopped the other
    chat_ended(&raw(&mine), &Outcome::Stopped, "");
    lent::catch_up();
    l.tells();
    assert_eq!((r.job(&cut.id).state.as_str(), r.job(&mine.id).state.as_str()), (STOPPED, STOPPED));
    until("the Bot to be told", || r.said_to(&r.chat).len() == 1);
    let told = &r.said_to(&r.chat)[0];
    assert!(told.contains("Cut (job") && !told.contains("Mine (job"), "{told}");
    chat_ended(&r.chat, &Outcome::Done, "");
    // closed there, it is over: nobody is asked to look at it, and what comes after it starts
    let after = r.start("After", &[&mine.id]);
    chat_closed(&raw(&mine));
    l.tells();
    assert!(r.job(&mine.id).state == DONE && r.job(&mine.id).checked);
    until("what comes after", || r.job(&after.id).state == WORKING);
    sleep(GATHER * 3);
    assert_eq!(r.said_to(&r.chat).len(), 1);
}

#[test]
fn a_finished_job_whose_chat_moves_on_is_no_news() {
    let _s = serial();
    let r = Rig::new("far-old-news");
    let l = Laptop::new("far-15");
    let j = on(&r, &l, "Old", &[]);
    chat_ended(&raw(&j), &Outcome::Done, "It is in.");
    l.tells();
    until("the Bot to be told", || r.said_to(&r.chat).len() == 1);
    chat_ended(&r.chat, &Outcome::Done, "");
    assert!(r.job(&j.id).checked);
    let home = agents::new_agent(Some("claude"));
    home.set_project(&r.project);
    chat_moved(&raw(&j), Some((&crate::paired::local_node_id(), &home.id)));
    l.tells();
    let now = r.job(&j.id);
    assert!(now.far.is_none() && now.checked && !now.news && now.state == DONE, "{now:?}");
    drop_chat(&home);
}

#[test]
fn stopped_on_its_way_it_does_not_run() {
    let _s = serial();
    let r = Rig::new("far-late");
    let l = Laptop::new("far-16");
    let _ = &l;
    let sent = |state: Option<&str>| {
        let j = Job { id: format!("j{}", &paths::random_hex(4)[..6]), title: "Late".into(), message: "Do it.".into(), state: WORKING.into(), far: Some(away::Far { machine: l.id.clone(), name: l.name(), sending: true, ..Default::default() }), ..Default::default() };
        change(&r.project, |m| m.jobs.push(j.clone()));
        match state { Some(s) => assert!(set_job(&r.project, &j.id, s, None)), None => assert!(drop_job(&r.project, &j.id)) }
        away::send_off(&r.project, j.clone(), r.chat.clone());
        j.id
    };
    let id = sent(Some(STOPPED));
    assert_eq!(r.job(&id).state, STOPPED);
    // dropped, that computer is told that it is no job
    sent(None);
    until("it to be let go", || lent::all_for_test().iter().all(|x| x.job == id));
    // and when the way there fails it does not begin anew by itself
    RelayHub::shared().long_ago_for_test("far-16");
    change(&r.project, |m| m.jobs.clear());
}

#[test]
fn a_chat_let_go_while_its_computer_was_off_is_free_once_it_is_back() {
    let _s = serial();
    let r = Rig::new("far-free");
    let mut l = Laptop::new("far-17");
    let j = on(&r, &l, "Mine again", &[]);
    let a = agents::get(&raw(&j)).unwrap();
    l.sleep();
    release(&r.project, &j.chat, true).unwrap();
    assert_eq!(lent::all_for_test().len(), 1, "nobody could tell it");
    l.on();
    l.tells();
    until("it to be free", || lent::all_for_test().is_empty());
    // a Bot that never comes back does not keep it either: the user's word is enough
    lent::command(&json!({"action": "job", "from_chat": "gone-pc~c1", "job": "j9", "chat_id": a.id})).unwrap();
    assert!(adopt(&r.project, &a.id, false).is_err());
    assert_eq!(adopt(&r.project, &a.id, true).unwrap().chat, a.id);
}

/// A manager has `chat_handoff` though it has no hands (`lock::TOOLS`): nothing goes anywhere until the user says yes.
#[test]
fn a_manager_may_move_a_jobs_chat_and_the_user_is_asked_first() {
    let _s = serial();
    let r = Rig::new("far-handoff");
    *lock(&crate::handoff::PAIRED_FOR_TEST) = Some(("Workbench".into(), Vec::new()));
    let j = r.start("Windows build", &[]);
    let lead = agents::get(&r.chat).unwrap();
    lead.set_running_for_test(true);
    assert!(lock::locked(&r.chat) && !lock::refuses(&r.chat, "chat_handoff"));
    assert!(crate::app_mcp::http::shown(&r.chat, crate::app_mcp::exposure::Mode::Full).iter().any(|d| d.name == "chat_handoff"));
    let args = json!({"machine": "Workbench", "chatId": j.chat});
    let mut before = None;
    // by its name, and by way of the tool that calls others
    for (tool, args) in [("chat_handoff", args.clone()), ("tool_call", json!({"name": "chat_handoff", "arguments": args}))] {
        let a = lead.clone();
        let held = thread::spawn(move || call(&a, tool, args));
        let id = || lead.log_snapshot().iter().rev().find(|e| e["kind"] == "appcard").map(|e| e.text("card").to_string());
        until("the user to be asked", || id().is_some() && id() != before);
        let card = id().unwrap();
        assert!(!held.is_finished(), "{tool}: it waits for the user");
        assert!(card::answer(&r.chat, &card, false));
        assert_eq!(err(&held.join().unwrap()).0, "declined", "{tool}");
        before = Some(card);
    }
    let (_, asked) = lock(&crate::handoff::PAIRED_FOR_TEST).take().unwrap();
    assert!(asked.len() == 2 && asked.iter().all(|b| b["action"] == "check"), "nothing was sent: {asked:?}");
    assert!(agents::get(&j.chat).is_some() && r.m().json()["jobs"][0]["far"].is_null(), "the job is where it was");
    lead.set_running_for_test(false);
}

#[test]
fn a_paired_worker_reserves_a_failed_revision_once_and_reports_it_to_the_right_lead() {
    let _s = serial();
    let r = Rig::new("far-repair");
    let l = Laptop::new("paired-repair");
    let j = on(&r, &l, "Test build", &[]);
    let chat = raw(&j);
    let old = verify::Proof { state:"ci".into(), ticket:"ticket".into(), repo:"a/b".into(), number:11, head:"abc".into(), ..Default::default() };
    let failed = verify::Proof { state:"failed".into(), result:"Linux failed".into(), ..old.clone() };
    assert!(lent::record(&chat, &old, true));
    let (lead, n) = lent::reserve_repair(&chat, &old, &failed).unwrap().unwrap();
    assert!(lead.ends_with(&r.chat) && n == 1);
    assert!(lent::reserve_repair(&chat, &old, &failed).unwrap().is_none());
    l.tells();
    assert_eq!(r.job(&j.id).proof.unwrap().state, "repairing");
    assert!(!r.job(&j.id).checked);
}
