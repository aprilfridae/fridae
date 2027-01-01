use super::*;
use crate::app_mcp::{self, card, exposure::Mode, http::shown, keys, tools::testing::serial};
use crate::computer::server_for_test;
use crate::manager::{self, tests::Rig};

struct Server;
impl Server { fn on() -> Server { server_for_test(true); Server } }
impl Drop for Server { fn drop(&mut self) { server_for_test(false); } }

fn run(scope: &keys::Scope, name: &str, args: Value) -> Value { app_mcp::call_tool(scope, name, args, &AtomicBool::new(false), Mode::DeferredProxy).unwrap() }
fn listed(chat: &str) -> bool { [Mode::Full, Mode::DeferredProxy].iter().any(|m| shown(chat, *m).iter().any(|d| d.name == NAME)) }

fn worker(r: &Rig, ai: &str) -> (Arc<agents::Agent>, keys::Scope) {
    let job = manager::start(&r.project, manager::Start { title: ai.into(), message: "Look at the site".into(), ai: Some(ai.into()), ..Default::default() }).unwrap();
    let a = agents::get(&job.chat).unwrap();
    a.set_running_for_test(true);
    assert_eq!(a.ai(), ai);
    let scope = keys::global().prepare(&a.id, ai, a.is_subagent()).scope;
    (a, scope)
}

#[test]
fn a_bot_itself_and_its_jobs_get_the_computer_with_every_ai_and_lose_it_with_the_turn() {
    let _s = serial();
    let _on = Server::on();
    for ai in ["claude", "chatgpt", "gemini", "opencode"] {
        let r = Rig::new(&format!("computer-{ai}"));
        let (a, scope) = worker(&r, ai);
        assert!(listed(&a.id), "an AI that is opened ahead of the first message asks for its tools then, and not again");
        assert_eq!(run(&scope, NAME, json!({"action": "logins"}))["isError"], true, "but it is the turn's to use");
        a.bind_computer(&scope);
        assert!(listed(&a.id) && run(&scope, "tool_search", json!({"query": NAME})).to_string().contains("ask_sign_in"));
        assert!(app_mcp::http::list_size_for_test(&a.id) < 12_000);
        // another run's key, and a Bot that lives elsewhere
        let mut stale = scope.clone();
        stale.namespace.push('x');
        for bad in [stale, keys::Scope { ai: crate::bots::AI.into(), ..scope.clone() }] { assert_eq!(run(&bad, NAME, json!({"action": "logins"}))["isError"], true); }
        // what is asked for wrongly is refused before anything is turned on
        for (args, why) in [
            (json!({"action": "open"}), "url"), (json!({"action": "click"}), "`ref`"), (json!({"action": "click", "x": 1, "y": 1}), "view"),
            (json!({"action": "fill", "ref": "e1"}), "text"), (json!({"action": "app"}), "terminal"), (json!({"action": "ask_sign_in"}), "reason"), (json!({"action": "observe"}), "Unknown action"),
        ] {
            let got = run(&scope, NAME, args.clone());
            assert!(got["isError"] == true && got.to_string().contains(why), "{args}: {got}");
        }
        assert_eq!(run(&scope, NAME, json!({"action": "logins"}))["isError"], false);
        a.stop();
        assert!(a.computer().is_none());
        assert_eq!(run(&scope, NAME, json!({"action": "logins"}))["isError"], true);

        // the Bot in whose chat the user writes: it hands work out, and still has this one
        let bot = agents::get(&r.chat).unwrap();
        bot.set_running_for_test(true);
        let scope = keys::global().prepare(&bot.id, &bot.ai(), false).scope;
        bot.bind_computer(&scope);
        assert!(manager::lock::locked(&bot.id) && listed(&bot.id));
        assert_eq!(run(&scope, NAME, json!({"action": "logins"}))["isError"], false);
        assert!(run(&scope, "execute_code", json!({"code": "print(1)"}))["isError"] == true, "and nothing else that is new");
    }
}

#[test]
fn no_other_chat_and_no_ordinary_computer_has_one() {
    let _s = serial();
    let r = Rig::new("computer-none");
    let (a, scope) = worker(&r, "claude");
    a.bind_computer(&scope);
    assert!(!listed(&a.id), "fridae on a computer with a person at it");
    let _on = Server::on();
    let plain = app_mcp::test_chat("claude");
    plain.set_running_for_test(true);
    let scope = keys::global().prepare(&plain.id, "claude", false).scope;
    plain.bind_computer(&scope);
    assert!(!listed(&plain.id) && !run(&scope, "tool_search", json!({"query": NAME})).to_string().contains("ask_sign_in"));
    assert_eq!(run(&scope, NAME, json!({"action": "look"}))["isError"], true);
    app_mcp::drop_chat(&plain);
}

#[test]
fn a_script_cannot_use_it() {
    let _s = serial();
    let _on = Server::on();
    let r = Rig::new("computer-exec");
    let (a, scope) = worker(&r, "claude");
    a.bind_computer(&scope);
    let script = "import json\navail = [t['name'] for t in tools()]\n_, err = try_call('computer', {'action': 'look'})\nprint(json.dumps({'listed': 'computer' in avail, 'code': err['code'] if err else None}))\n";
    let out = run(&scope, "execute_code", json!({"code": script}));
    let said: Value = serde_json::from_str(out["structuredContent"].text("stdout").trim()).unwrap_or_else(|_| panic!("{out}"));
    assert_eq!(said, json!({"listed": false, "code": "capability_denied"}));
    a.stop();
}

#[test]
fn the_sign_in_card_is_done_or_saved_as_a_login_of_this_bot_only() {
    let _s = serial();
    let _on = Server::on();
    let (r, other) = (Rig::new("computer-card"), Rig::new("computer-card-b"));
    let (a, _) = worker(&r, "claude");
    let private = |site: &str| card::Private { about: site.into(), fields: ["Email or username", "Password", "2FA setup key (optional)"].map(|l| card::Field { label: l.into(), lines: false, plain: l.starts_with('E') }).into(), url: format!("https://{site}/login"), site: site.into() };
    let ask = |site: &str| {
        let (b, p, n) = (a.clone(), private(site), a.log_snapshot().len());
        let held = thread::spawn(move || card::ask_private(&b, "claude", card::CardSpec { title: "Sign in".into(), text: "To see the notes.".into(), allow: "I'm done".into() }, p, &AtomicBool::new(false)).0);
        let end = Instant::now() + secs(3);
        let shown = loop { if let Some(e) = a.log_snapshot().into_iter().skip(n).find(|e| e["kind"] == "appcard") { break e; } assert!(Instant::now() < end); sleep(millis(10)); };
        (held, shown)
    };
    // the user did it on the screen
    let (held, shown) = ask("one.test");
    assert_eq!((shown["private"].text("site"), shown["private"]["fields"].as_array().unwrap().len()), ("one.test", 3));
    assert!(card::answer(&a.id, shown.text("card"), true));
    assert_eq!(held.join().unwrap(), card::Answer::Allowed);
    // or saves a login: kept as one of this Bot's, in no file and in nothing the chat keeps
    let (held, shown) = ask("two.test");
    let id = shown.text("card").to_string();
    assert_eq!(card::give(&a.id, &id, &json!(["me@two.test", "", ""])).unwrap_err(), "Fill in every field.");
    assert!(card::give(&a.id, &id, &json!(["me@two.test", "pw-MARKER-1", "no key!"])).unwrap_err().contains("setup key"));
    card::give(&a.id, &id, &json!(["me@two.test", "pw-MARKER-1", ""])).unwrap();
    assert_eq!(held.join().unwrap(), card::Answer::Given);
    let logins = |chat: &str| { let a = agents::get(chat).unwrap(); a.set_running_for_test(true); let s = keys::global().prepare(chat, &a.ai(), false).scope; a.bind_computer(&s); run(&s, NAME, json!({"action": "logins"}))["structuredContent"]["logins"].clone() };
    let mine = logins(&r.chat);
    assert!(mine.as_array().unwrap().iter().any(|l| l["site"] == "two.test" && l["username"] == "me@two.test" && l["secondFactor"] == false), "{mine}");
    assert!(!mine.to_string().contains("MARKER") && !json!(a.log_snapshot()).to_string().contains("MARKER"));
    assert!(!logins(&other.chat).to_string().contains("two.test"), "another Bot's");
    crate::server_hooks::with_store(|s| { s.site_credentials.retain(|c| c.domain != "two.test"); let _ = s.save_credentials(); });
    a.stop();
}
