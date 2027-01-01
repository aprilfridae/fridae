use super::*;

fn instances() -> Value {
    json!({"instances": [
        {"instanceId": "claude", "snapshot": {"state": "available"}, "models": {"default": "claude-sonnet-5-5", "options": [{"id": "claude-opus-5-6"}, {"id": "claude-opus-5-5"}, {"id": "claude-sonnet-5-5"}]}, "capabilities": {"effortLevels": ["low", "high"]}},
        {"instanceId": "codex", "snapshot": {"state": "unavailable"}, "models": {"default": "gpt-6-sol", "options": [{"id": "gpt-6-sol"}]}},
        {"instanceId": "chatgpt", "snapshot": {"state": "available"}, "models": {"default": "gpt-6-sol", "options": [{"id": "gpt-6-sol"}]}},
    ]})
}
fn pick(ai: &str, model: &str, effort: &str) -> Pick { Pick { ai: ai.into(), model: Some(model.to_string()).nonempty(), effort: Some(effort.to_string()).nonempty() } }

#[test]
fn a_bot_runs_on_what_was_picked_and_is_told_only_when_that_changed() {
    let now = json!({"instanceId": "claude", "model": "claude-sonnet-5-5"});
    let to = |p: Pick| selection(&instances(), &now, &p).unwrap();
    assert_eq!(to(pick("claude", "claude-opus-5-5", "high")), Some(json!({"instanceId": "claude", "model": "claude-opus-5-5", "effort": "high"})));
    assert_eq!(to(pick("claude", "opus", "")).unwrap()["model"], "claude-opus-5-6", "the newest of its family");
    // nothing picked, or the same as before: it stays as it is
    for same in [pick("claude", "", ""), pick("claude", "auto", ""), pick("claude", "claude-sonnet-5-5", "extreme")] { assert_eq!(to(same), None); }
    assert_eq!(to(pick("chatgpt", "", "")), Some(json!({"instanceId": "chatgpt", "model": "gpt-6-sol"})), "by the way that is set up");
    // what can't be is said, and nothing else is used in its place
    let no = |p: Pick| selection(&instances(), &now, &p).unwrap_err();
    assert!(no(pick("gemini", "", "")).contains("Gemini") && no(pick("claude", "gpt-9", "")).contains("gpt-9"));
}

#[test]
fn only_a_plain_yes_allows_something() {
    let ask = |leave| Asked { id: "r1".into(), what: if leave { What::Leave } else { What::Question } };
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
fn what_was_asked_is_known_by_its_card_too() {
    for (kind, what) in [("question", What::Question), ("hand", What::Hand), ("command", What::Leave), ("", What::Leave)] { assert_eq!(What::of(kind), what); }
}
