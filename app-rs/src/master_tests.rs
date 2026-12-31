use super::*;
use crate::alerts::Outcome;
use crate::app_mcp::{exposure::Mode, http::shown, tools::testing::*};
use crate::manager::{SAID, tests::Rig};

/// The master, new, and gone again after the test.
struct Top { chat: Arc<Agent> }
impl Top {
    fn new() -> Top { change(|m| *m = Master::default()); let chat = chat().unwrap(); chat.set_running_for_test(false); Top { chat } }
    fn heard(&self) -> Vec<String> { lock(&SAID).iter().filter(|(c, _, _)| *c == self.chat.id).map(|(_, t, _)| t.clone()).collect() }
    fn order(&self, id: &str) -> Order { read(|m| m.orders.iter().find(|o| o.id == id).cloned().unwrap()) }
}
impl Drop for Top { fn drop(&mut self) { self.chat.set_persistent(false); crate::app_mcp::drop_chat(&self.chat); change(|m| *m = Master::default()); } }

fn name(r: &Rig) -> String { r.m().bot.name }
fn ends(chat: &str, how: Outcome, reply: &str) { if let Some(a) = agents::get(chat) { a.set_running_for_test(false); } manager::chat_ended(chat, &how, reply); }

#[test]
fn there_is_one_master_it_leads_and_nobody_else_has_its_tool() {
    let _s = serial();
    let r = Rig::new("master-one");
    let top = Top::new();
    assert_eq!(chat().unwrap().id, top.chat.id, "always the same one");
    assert!(is(&top.chat.id) && top.chat.is_persistent() && top.chat.project().is_none() && !is(&r.chat) && !is(""));
    assert!(manager::lock::locked(&top.chat.id) && !manager::is_manager(&top.chat.id));
    for mode in [Mode::Full, Mode::DeferredProxy] {
        let has = |chat: &str, n: &str| shown(chat, mode).iter().any(|d| d.name == n);
        assert!(has(&top.chat.id, "bots"), "{mode:?}");
        for not in ["project_manager", "project_scripts", "execute_code", "worktree_swarm", "request_secret"] { assert!(!has(&top.chat.id, not), "{not}"); }
        assert!(!has(&r.chat, "bots") && has(&r.chat, "project_manager"), "a project's Bot is as it was");
    }
    let bot = agents::get(&r.chat).unwrap();
    bot.set_running_for_test(true);
    assert_eq!(err(&call(&bot, "bots", json!({"action": "list"}))).0, "capability_denied");
    bot.set_running_for_test(false);
    let told = manager::lock::instructions(&top.chat.id, "claude", None);
    assert!(told.contains("master Bot") && !told.contains("THIS PROJECT'S CAPTAIN") && manager::lock::reminder(&top.chat.id) == REMINDER && manager::lock::reminder(&r.chat) != REMINDER);
    // it keeps notes of its own, which no other chat reads, and a lead still edits none
    top.chat.set_running_for_test(true);
    let page = ok(&call(&top.chat, "memory_file", json!({"scope": "job", "action": "read"})));
    let kept = ok(&call(&top.chat, "memory_file", json!({"scope": "job", "action": "save", "revision": page["revision"], "text": "# Who does what\n- The site is Tidewater's.\n"})));
    assert!(kept.text("text").contains("Tidewater") && paths::private_dir().join("jobs/MASTER.md").exists());
    assert_eq!(call(&top.chat, "memory_file", json!({"scope": "project", "action": "read"}))["isError"], true);
    bot.set_running_for_test(true);
    assert!(!call(&bot, "memory_file", json!({"scope": "job", "action": "read"})).to_string().contains("Tidewater"));
    bot.set_running_for_test(false);
    top.chat.set_running_for_test(false);
    let _ = fs::remove_file(paths::private_dir().join("jobs/MASTER.md"));
    // nothing takes it away by accident
    assert!(!agents::delete_chat(&top.chat.id) && agents::get(&top.chat.id).is_some());
}

#[test]
fn one_request_goes_to_several_bots_at_once_and_comes_back_as_one_report() {
    let _s = serial();
    let (a, b, c) = (Rig::new("master-a"), Rig::new("master-b"), Rig::new("master-c"));
    let top = Top::new();
    top.chat.set_running_for_test(true);
    let bots = ok(&call(&top.chat, "bots", json!({"action": "list"})))["bots"].clone();
    let id = |r: &Rig| bots.as_array().unwrap().iter().find(|x| x["name"] == name(r).as_str()).unwrap_or_else(|| panic!("{bots:#}"))["bot"].as_str().unwrap().to_string();
    let one = ok(&call(&top.chat, "bots", json!({"action": "tell", "bot": id(&a), "title": "New logo", "message": "Put the new logo on the site."})));
    let two = ok(&call(&top.chat, "bots", json!({"action": "tell", "bot": name(&b), "title": "New logo", "message": "Put the new logo in the app."})));
    let from = format!("chat:{}", top.chat.id);
    for (r, words) in [(&a, "on the site"), (&b, "in the app")] { assert!(lock(&SAID).iter().any(|(x, t, f)| *x == r.chat && t.contains(words) && *f == from), "{words}"); }
    assert!(!lock(&SAID).iter().any(|(x, _, _)| *x == c.chat), "nobody who has no part in it");
    for bad in [json!({"action": "tell", "bot": "nobody", "message": "x"}), json!({"action": "tell", "bot": name(&a)}), json!({"action": "fly"})] { assert_eq!(call(&top.chat, "bots", bad)["isError"], true); }

    // both end while the master still talks: it hears of them once its own turn is over, in one message
    for (r, said) in [(&a, "The logo is on the site."), (&b, "The app has the logo.")] {
        agents::get(&r.chat).unwrap().put("text", json!({"text": said}));
        ends(&r.chat, Outcome::Done, said);
    }
    sleep(GATHER * 4);
    assert!(top.heard().is_empty());
    ends(&top.chat.id, Outcome::Done, "");
    until("the report", || top.heard().len() == 1);
    let report = &top.heard()[0];
    assert!(report.starts_with("[Bots]") && report.contains("> The logo is on the site.") && report.contains("> The app has the logo.") && report.contains("Nobody else is still at work"), "{report}");
    // once that turn went well, it is not told twice
    ends(&top.chat.id, Outcome::Done, "");
    sleep(GATHER * 4);
    assert_eq!(top.heard().len(), 1);
    for o in [&one, &two] { assert_eq!(top.order(o["order"].as_str().unwrap()).state, DONE); }
}

#[test]
fn a_bot_that_only_handed_the_work_out_is_not_done() {
    let _s = serial();
    let r = Rig::new("master-jobs");
    let top = Top::new();
    let o = give(&top.chat.id, &name(&r), "Fix the login", "Fix it.", None).unwrap();
    let job = r.start("Login", &[]);
    ends(&r.chat, Outcome::Done, "I started a job for it.");
    sleep(GATHER * 4);
    assert!(top.order(&o.id).state == WORKING && top.heard().is_empty(), "its job still works");
    // the job ends, the Bot looks at it and ends its own turn: now it is
    ends(&job.chat, Outcome::Done, "Fixed it.");
    until("the lead to hear of its job", || !r.said_to(&r.chat).is_empty());
    assert!(top.heard().is_empty(), "not before the lead has looked at it");
    agents::get(&r.chat).unwrap().put("text", json!({"text": "The login works again."}));
    ends(&r.chat, Outcome::Done, "The login works again.");
    until("the report", || top.heard().len() == 1);
    assert!(top.order(&o.id).state == DONE && top.heard()[0].contains("The login works again."));
}

#[test]
fn a_captain_leads_its_crew_and_answers_for_it() {
    let _s = serial();
    let (r, other) = (Rig::new("master-crew"), Rig::new("master-crew-b"));
    let top = Top::new();
    assert!(!leads(&r.chat), "nobody to lead yet");
    let scout = manager::add_one(&r.project, "Scout", "Watches prices", None).unwrap();
    assert!(leads(&r.chat) && !leads(&scout.chat) && !leads(&other.chat));
    assert!(manager::prompt(&r.chat).contains("You are the captain") && !manager::prompt(&scout.chat).contains("You are the captain") && !manager::prompt(&scout.chat).contains("PROJECT'S CAPTAIN."));
    let captain = agents::get(&r.chat).unwrap();
    captain.set_running_for_test(true);
    let crew = ok(&call(&captain, "bots", json!({"action": "list"})))["bots"].clone();
    assert_eq!((crew.as_array().unwrap().len(), crew[0].text("name"), crew[0].text("rank")), (1, "Scout", "crew"), "its own crew and nobody else");
    assert_eq!(call(&captain, "bots", json!({"action": "tell", "bot": name(&other), "message": "x"}))["isError"], true);
    assert_eq!(call(&captain, "bots", json!({"action": "make", "projectId": "p", "name": "X"}))["isError"], true);

    // the master tells the captain, the captain its crew: only when the crew is done and the captain has looked is it done
    let o = give(&top.chat.id, &name(&r), "Prices", "Find the best price.", None).unwrap();
    let p = give(&r.chat, "Scout", "Prices", "Look at the shops.", None).unwrap();
    assert!(lock(&SAID).iter().any(|(c, t, _)| *c == scout.chat && t.starts_with(&format!("[From {}, this project's captain]", name(&r)))));
    ends(&r.chat, Outcome::Done, "Scout is on it.");
    sleep(GATHER * 4);
    assert!(top.order(&o.id).state == WORKING && top.heard().is_empty());
    agents::get(&scout.chat).unwrap().put("text", json!({"text": "It is 12 euros."}));
    ends(&scout.chat, Outcome::Done, "It is 12 euros.");
    until("the captain to hear", || r.said_to(&r.chat).iter().any(|t| t.starts_with("[Bots]") && t.contains("> It is 12 euros.")));
    assert!(top.heard().is_empty() && top.order(&p.id).state == DONE);
    ends(&r.chat, Outcome::Done, "The best price is 12 euros.");
    until("the master to hear", || top.heard().len() == 1);
    assert_eq!(top.order(&o.id).state, DONE);
    manager::remove_one(&scout.seat());
    if let Some(a) = agents::get(&scout.chat) { crate::app_mcp::drop_chat(&a); }
}

#[test]
fn what_needs_the_user_is_told_once_and_what_failed_or_is_gone_as_well() {
    let _s = serial();
    let (a, b) = (Rig::new("master-asks"), Rig::new("master-gone"));
    let top = Top::new();
    let (x, y) = (give(&top.chat.id, &name(&a), "Buy a domain", "Buy it.", None).unwrap(), give(&top.chat.id, &name(&b), "Clean up", "Do.", None).unwrap());
    ends(&a.chat, Outcome::Needs("Which name?".into()), "");
    until("the question", || top.heard().len() == 1);
    assert!(top.heard()[0].contains("needs the user. Which name?") && top.heard()[0].contains("Still at work"));
    ends(&top.chat.id, Outcome::Done, "");
    // it goes on after the user's answer, and is done: that is news again
    ends(&a.chat, Outcome::Done, "Bought.");
    until("the end", || top.heard().len() == 2);
    ends(&top.chat.id, Outcome::Done, "");
    assert_eq!(top.order(&x.id).state, DONE);
    bot_gone(&b.m().seat());
    until("the loss", || top.heard().len() == 3);
    assert!(top.heard()[2].contains("That Bot was deleted") && top.order(&y.id).state == FAILED);
    ends(&top.chat.id, Outcome::Done, "");

    // the user stops a Bot: they know, so nobody is told
    let z = give(&top.chat.id, &name(&a), "More", "Do.", None).unwrap();
    ends(&a.chat, Outcome::Stopped, "");
    sleep(GATHER * 4);
    assert!(top.order(&z.id).state == STOPPED && top.heard().len() == 3);
}

#[test]
fn it_rests_after_many_reports_without_a_word_from_the_user() {
    let _s = serial();
    let r = Rig::new("master-rest");
    let top = Top::new();
    change(|m| m.wakes.insert(top.chat.id.clone(), MOST_WAKES));
    give(&top.chat.id, &name(&r), "One", "Do.", None).unwrap();
    ends(&r.chat, Outcome::Done, "Did.");
    sleep(GATHER * 4);
    assert!(top.heard().is_empty() && top.chat.log_snapshot().iter().any(|e| e.to_string().contains("rests now")));
    // a word from the user, and it hears what it missed after its turn
    manager::chat_started(&top.chat.id, true);
    ends(&top.chat.id, Outcome::Done, "");
    until("what it missed", || top.heard().len() == 1);
}

#[test]
fn it_is_kept_and_a_broken_file_is_put_aside() {
    let _s = serial();
    let r = Rig::new("master-file");
    let top = Top::new();
    let o = give(&top.chat.id, &name(&r), "Keep", "Do.", None).unwrap();
    *lock(&STORE) = None;
    assert!(is(&top.chat.id) && top.order(&o.id).title == "Keep");
    assert_eq!(api_get()["orders"][0]["title"], "Keep");
    fs::write(paths::private_dir().join(FILE), "{ broken").unwrap();
    *lock(&STORE) = None;
    assert!(!is(&top.chat.id));
    assert!(fs::read_dir(paths::private_dir()).unwrap().flatten().any(|e| e.file_name().shown().starts_with("master.json.broken-") && fs::remove_file(e.path()).is_ok()));
    change(|m| m.chat = top.chat.id.clone());
}

#[test]
fn a_project_on_the_server_gets_a_bot_by_itself_and_any_other_a_lead() {
    let _s = serial();
    let was = crate::bots::each();
    let new = |name: &str| { let p = project_dir(name); crate::projects::add_with_git(&p, Some("plain"), false).unwrap(); manager::one_for_each(); (manager::of_project(&p), p) };
    crate::bots::api_post(&json!({"each": true}));
    let (lead, here) = new("each-here");
    let lead = lead.expect("a local project has a lead");
    assert!(lead.captain() && lead.bot.name.ends_with(" lead") && manager::prompt(&lead.chat).contains("this project's lead."));
    assert!(crate::computer::owner(&lead.chat).is_none(), "with no computer of its own");
    crate::computer::server_for_test(true);
    let (bot, there) = new("each-there");
    let bot = bot.expect("a project on the server has a Bot");
    assert!(bot.bot.name.ends_with(" Bot") && crate::computer::owner(&bot.chat).is_some() && manager::prompt(&bot.chat).contains("this project's Bot."));
    crate::computer::server_for_test(false);
    // one that was taken away doesn't come back by itself, and with the switch off none comes
    assert_eq!(manager::api_post(&json!({"project": here, "action": "off"}))["ok"], true);
    manager::one_for_each();
    assert!(manager::of_project(&here).is_none());
    crate::bots::api_post(&json!({"each": false}));
    let (none, third) = new("each-none");
    assert!(none.is_none());
    for c in [&lead.chat, &bot.chat] { if let Some(a) = agents::get(c) { crate::app_mcp::drop_chat(&a); } }
    for p in [&here, &there, &third] { crate::projects::forget(p); }
    crate::bots::api_post(&json!({"each": was}));
}

#[test]
fn an_answer_given_to_the_master_closes_the_bots_question_and_other_work_does_not() {
    let _s = serial();
    let r = Rig::new("master-answer");
    let top = Top::new();
    let bot = agents::get(&r.chat).unwrap();
    let x = give(&top.chat.id, &name(&r), "New hours", "We open at 8.", None).unwrap();
    bot.put_question(json!({"card": "q1", "question": "Merge it?", "options": [{"label": "Yes"}, {"label": "No"}], "other": true, "state": "open", "asked": paths::now_secs()})).unwrap();
    ends(&r.chat, Outcome::Needs("Merge it?".into()), "");
    assert_eq!(top.order(&x.id).state, NEEDS);
    // with its question open the master has to say what its message is
    top.chat.set_running_for_test(true);
    let tell = |more: Value| { let mut args = json!({"action": "tell", "bot": name(&r), "title": "Note", "message": "Add a note."}); if let Some(o) = more.as_object() { for (k, v) in o { args[k] = v.clone(); } } call(&top.chat, "bots", args) };
    let no = tell(json!({}));
    assert!(no["isError"] == true && no.to_string().contains("Merge it?") && read(|m| m.orders.len()) == 1, "{no}");
    // other work is done on its own, and the question stays the user's
    sleep(millis(5));
    let y = ok(&tell(json!({"answers": false})));
    ends(&r.chat, Outcome::Needs("Merge it?".into()), "Added.");
    assert_eq!((top.order(y.text("order")).state.as_str(), top.order(&x.id).state.as_str()), (DONE, NEEDS));
    assert!(bot.open_question().is_some());
    // the answer closes it, and with it what waited for it
    ok(&tell(json!({"message": "Yes, merge it.", "answers": true})));
    assert!(bot.open_question().is_none() && top.order(&x.id).state == WORKING);
    ends(&r.chat, Outcome::Done, "Merged.");
    assert_eq!(top.order(&x.id).state, DONE);
    top.chat.set_running_for_test(false);
}

#[test]
fn after_a_start_what_was_cut_off_is_told_and_what_is_being_read_is_not_told_again() {
    let _s = serial();
    let (a, b) = (Rig::new("master-start-a"), Rig::new("master-start-b"));
    let top = Top::new();
    let x = give(&top.chat.id, &name(&a), "Old", "Do.", None).unwrap();
    sleep(millis(5));
    let began = paths::now_secs();
    sleep(millis(5));
    // one given since then, which is just starting, and one whose end is being read
    let y = give(&top.chat.id, &name(&b), "New", "Do.", None).unwrap();
    change(|m| m.orders.push(Order { id: "read".into(), from: top.chat.id.clone(), state: NEEDS.into(), news: true, told: true, ..Default::default() }));
    catch_up(began);
    until("the old one", || top.heard().len() == 1);
    assert_eq!((top.order(&x.id).state.as_str(), top.order(&y.id).state.as_str()), (DONE, WORKING));
    assert!(top.heard()[0].contains("\"Old\"") && !top.heard()[0].contains("order read"), "{}", top.heard()[0]);
}
