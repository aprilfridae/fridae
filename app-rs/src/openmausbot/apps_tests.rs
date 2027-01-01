use super::*;

fn gmail(list: &[(&str, &str, &str)]) -> Value { json!({"connected": list.iter().any(|a| a.1 == "ACTIVE"), "accounts": list.iter().map(|(id, status, alias)| json!({"id": id, "status": status, "alias": alias})).collect::<Vec<_>>()}) }
fn begun(id: &str, old: &str, at: f64) -> Book { Book { began: [(id.to_string(), Began { slug: "gmail".into(), old: old.into(), at })].into(), names: [(id.to_string(), "Work".to_string())].into(), ..Default::default() } }

#[test]
fn only_a_page_of_composios_is_opened() {
    for good in ["https://dashboard.composio.dev/?cliKey=a", "https://backend.composio.dev/link/lk_1", "https://composio.dev"] { assert_eq!(page(good).unwrap(), good); }
    for bad in ["", "http://composio.dev/", "https://composio.dev.evil.example/", "https://evilcomposio.dev/", "https://composio.dev@evil.example/", "https://evil.example/?composio.dev", "https://evil.example#.composio.dev", "javascript:alert(1)", "https://composio.dev:80@x.example"] { assert!(page(bad).is_err(), "{bad}"); }
}
#[test]
fn an_account_has_the_name_the_user_gave_it() {
    let list = gmail(&[("a", "ACTIVE", "omb-retry-1234"), ("b", "EXPIRED", "Home"), ("c", "ACTIVE", "Work-5d48e")]);
    let b = Book { names: [("c".to_string(), "Work".to_string())].into(), ..Default::default() };
    assert_eq!(json!(accounts(&list, &b)), json!([{"id": "a", "label": "", "state": "on"}, {"id": "b", "label": "Home", "state": "out"}, {"id": "c", "label": "Work", "state": "on"}]));
    // one whose accounts can't be listed is there all the same
    assert_eq!(json!(accounts(&json!({"connected": true}), &b)), json!([{"id": "", "label": "", "state": "on"}]));
    assert!(accounts(&json!({"connected": false, "accounts": []}), &b).is_empty());
}
#[test]
fn signing_in_again_shows_one_account_and_leaves_one() {
    let (b, now) = (begun("new", "old", 1000.0), 1010.0);
    let waiting = gmail(&[("new", "INITIATED", "Work-5d48e"), ("old", "EXPIRED", "Work")]);
    assert_eq!(json!(accounts(&waiting, &b)), json!([{"id": "new", "label": "Work", "state": "waiting"}]));
    assert_eq!(settled("gmail", &waiting, &b, now), (vec![], vec![]), "the old one stays until the new one works");
    let done = gmail(&[("new", "ACTIVE", "Work-5d48e"), ("old", "EXPIRED", "Work")]);
    assert_eq!(settled("gmail", &done, &b, now), (vec!["old".into()], vec!["new".into()]));
    // it came back by itself meanwhile: nobody takes it away
    assert_eq!(settled("gmail", &gmail(&[("new", "ACTIVE", ""), ("old", "ACTIVE", "Work")]), &b, now), (vec![], vec!["new".into()]));
    assert_eq!(settled("slack", &done, &b, now), (vec![], vec![]), "another app's is left alone");
}
#[test]
fn a_sign_in_that_nobody_finished_goes_and_no_other() {
    let b = begun("new", "", 1000.0);
    let list = |status: &str| gmail(&[("new", status, ""), ("theirs", "INITIATED", ""), ("dead", "EXPIRED", "Home")]);
    assert_eq!(settled("gmail", &list("INITIATED"), &b, 1000.0 + GIVEN_UP + 1.0), (vec!["new".into()], vec!["new".into()]));
    assert_eq!(settled("gmail", &list("FAILED"), &b, 1005.0), (vec!["new".into()], vec!["new".into()]));
    // just begun, and not in the list yet
    assert_eq!(settled("gmail", &gmail(&[]), &b, 1005.0), (vec![], vec![]));
    assert_eq!(settled("gmail", &gmail(&[]), &b, 1100.0), (vec![], vec!["new".into()]));
    assert_eq!(settled("gmail", &list("INITIATED"), &Book::default(), 9e9), (vec![], vec![]), "what fridae did not begin is the user's");
}
#[test]
fn what_went_wrong_is_said_without_the_engine() {
    assert!(plain("Invalid API key", "").1 && plain("Composio did not accept this personal key: it may have expired", "").1);
    for (e, says) in [("Add an account alias so the existing connection is not replaced", "a name"), ("Account alias \"work\" is already in use for gmail", "another name"), ("gmail already has the maximum of 10 accounts", "Gmail has as many"), ("twitter has no Composio-managed sign-in. In your Composio project, create an auth config", "Gmail can't be connected"), ("Composio is unavailable", "right now"), ("Composio toolkits: HTTP 503", "right now")] { let (t, again) = plain(e, "Gmail"); assert!(t.contains(says) && !again, "{e}: {t}"); }
    assert!(!plain("OpenMausBot could not do it", "").0.contains("OpenMausBot"));
}
#[test]
fn the_list_has_only_what_can_be_connected() {
    let v = json!({"cards": [{"slug": "gmail", "label": "Gmail", "blurb": "Read  and\nsend", "logo": "https://logos.composio.dev/api/gmail", "categories": ["Mail"]}, {"slug": "search", "label": "Search", "noAuth": true}, {"slug": "../x", "label": "X"}]});
    assert_eq!(json!(cards(&v)), json!([{"slug": "gmail", "name": "Gmail", "line": "Read and send", "kinds": ["Mail"]}]));
}
#[test]
fn nothing_is_done_where_there_are_no_bots_or_with_a_made_up_name() {
    assert_eq!(api_get("", "")["has"], false);
    for body in [json!({}), json!({"do": "connect", "app": "../config"}), json!({"do": "sign-out"})] { assert_eq!(api_post(&body)["ok"], false, "{body}"); }
    assert!(plain_slug("../x").is_err() && plain_slug("").is_err() && plain_slug("google_calendar-2").is_ok());
    assert_eq!(spare(&["Account 2".into(), "Work".into()]), "Account 3");
}
#[test]
fn a_bot_says_which_app_it_lacks_once_and_in_words() {
    let card = |more: Value| { let mut m = json!({"role": "bot", "kind": "connector", "connector": {"slug": "gmail", "label": "Gmail", "status": "required", "resumeKey": "r"}}); for (k, v) in more.as_object().unwrap() { m["connector"][k] = v.clone(); } m };
    assert!(wanted(&card(json!({}))).unwrap().text("text").contains("**Gmail**"));
    for not in [json!({"status": "connected"}), json!({"source": "mcp"}), json!({"source": "github"}), json!({"dismissed": true}), json!({"slug": "a/b"})] { assert!(wanted(&card(not.clone())).is_none(), "{not}"); }
}
#[test]
fn signing_out_leaves_the_key_in_no_old_copy() {
    let at = env::temp_dir().join(format!("fridae-apps-{}", paths::random_hex(4)));
    fs::create_dir_all(&at).unwrap();
    for (name, text) in [("config.json.bak.1", r#"{"composio":{"apiKey":"uak_x","userId":"u"},"localVm":{"cpus":2}}"#), ("config.json.bak.2", r#"{"localVm":{}}"#), ("config.json.bak.3", "no json"), ("other.json", r#"{"composio":{"apiKey":"uak_x"}}"#)] { fs::write(at.join(name), text).unwrap(); }
    forget_key(&at).unwrap();
    let read = |n: &str| fs::read_to_string(at.join(n)).unwrap();
    let v: Value = serde_json::from_str(&read("config.json.bak.1")).unwrap();
    assert!(v["composio"]["apiKey"] == "" && v["composio"]["userId"] == "u" && v["localVm"]["cpus"] == 2);
    assert!(read("config.json.bak.2") == r#"{"localVm":{}}"# && read("config.json.bak.3") == "no json" && read("other.json").contains("uak_x"));
    let _ = fs::remove_dir_all(&at);
}
#[test]
fn a_bot_has_the_apps_it_was_given_and_asks_before_it_sends() {
    let b = Book { may: [("gmail".to_string(), [("b1".to_string(), "look".to_string()), ("b2".to_string(), "act".to_string())].into()), ("slack".to_string(), [("b2".to_string(), "look".to_string())].into())].into(), ..Default::default() };
    assert_eq!(allowed("b1", &b), json!({"composio": true, "connectorScopes": {"apps": {"gmail": "read"}}, "outbound": {"policy": "ask"}}));
    assert_eq!(allowed("b2", &b)["connectorScopes"]["apps"], json!({"gmail": "write", "slack": "read"}));
    // one that nobody gave anything, also one that another Bot made
    for (bot, b) in [("b3", &b), ("b1", &Book::default())] { assert_eq!(allowed(bot, b), json!({"composio": false, "connectorScopes": {"apps": {}}, "outbound": {"policy": "ask"}}), "{bot}"); }
}
#[test]
fn what_it_wants_to_send_or_delete_is_asked_with_what_it_is() {
    let card = |tool: &str, label: &str, sub: &str| json!({"role": "bot", "card": {"requestId": "r1", "subtitle": sub, "outboundRequest": {"tool": tool, "app": "Gmail", "calls": [{"app": "Gmail", "label": label}]}}});
    let m = card("GMAIL_SEND_EMAIL", "Send email", "Gmail · Send email\n{\"recipient_email\":\"ana@example.com\",\"body\":\"See you\\nat 9\",\"cc\":null}");
    assert!(to_allow(&m));
    let (q, why) = to_decide(&m["card"]);
    assert_eq!((q.as_str(), why.as_str()), ("May I send this in Gmail?", "Gmail · Send email\nbody: See you at 9\nrecipient email: ana@example.com"));
    for (tool, label) in [("GMAIL_DELETE_MESSAGE", "Delete message"), ("GMAIL_MOVE_TO_TRASH", "Move to trash"), ("GMAIL_BATCH", "Batch delete messages")] { assert_eq!(to_decide(&card(tool, label, "x")["card"]).0, "May I delete something in Gmail?", "{tool}"); }
    // one that is cut off is shown as it is, and never left out
    assert_eq!(to_decide(&card("GMAIL_SEND_EMAIL", "Send email", "Gmail · Send email\n{\"body\":\"long… [arguments truncated]")["card"]).1, "Gmail · Send email\n{\"body\":\"long… [arguments truncated]");
    for (k, v) in [("answered", json!("allow")), ("dismissed", json!(true)), ("requestId", json!("")), ("outboundRequest", Value::Null)] { let mut m = m.clone(); m["card"][k] = v; assert!(!to_allow(&m), "{k}"); }
}
