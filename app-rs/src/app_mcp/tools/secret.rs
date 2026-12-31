//! `request_secret`: a chat needs a password, a key or a token from the user. They type it on a private card, it goes from
//! the page into a file (`app_mcp::secrets`), and the chat's AI is told where that is, never what is in it. The card holds
//! the call as an Allow card does (`app_mcp::card`; the idea is T3 Code's request_secret).
//!
//! For the chats that do the work. A project's Bot is refused: a job asks by itself, and its card shows in the Bot's chat
//! (`Manager::asks`), so the Bot never holds a value or knows where one is.

use crate::prelude::*;
use crate::app_mcp::{Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, card::{self, Answer, CardSpec, Field, Private}, fail, invalid, obj_schema, prop_bool, prop_str_max, secrets, tool_def};
use crate::store_util::flat_ws;
use super::{max_len, opt_bool, opt_text, words};

pub const NAME: &str = "request_secret";
const LABEL_MOST: usize = 80;
const REASON_MOST: usize = 300;
const URL_MOST: usize = 500;
const FIELDS_MOST: usize = 4;

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Ask for a secret",
        "Ask the user for a password, key or token on a private card. Waits for them, then gives you the path of a file with the value, never the value: read it only in the command that needs it, and never print, copy or commit it. The file goes when this chat ends, or after a day. What you were given before comes back at once; pass `again` when it did not work.",
        schema, Hints::WRITE, |_| Access::WritesThreads, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("label", prop_str_max(LABEL_MOST, "What it is, in a few words, as the service calls it: \"Stripe secret key\".")),
        ("reason", prop_str_max(REASON_MOST, "One plain sentence: what you use it for, and which rights it needs.")),
        ("url", prop_str_max(URL_MOST, "The https page where the user gets it.")),
        ("fields", json!({"type": "array", "minItems": 1, "maxItems": FIELDS_MOST, "description": "Only when it takes more than one value (a user name and a password), or a key of several lines.",
            "items": {"type": "object", "properties": {"label": {"type": "string", "maxLength": LABEL_MOST}, "multiline": {"type": "boolean", "description": "A key file of several lines."}, "plain": {"type": "boolean", "description": "No secret itself: a user name, an id, a region."}}, "required": ["label"]}})),
        ("again", prop_bool("Ask anew: what you have does not work.")),
    ], &["label", "reason"])
}

fn labels(_: &Object) -> (Labels, Summary) { words("Hand over", "Waiting for", "Asked for", "a secret", "Asked for", "secret", "secrets") }

/// A card that is up, or that ended while no call waited for it. Some AIs' programs cut a call off before a user can fetch a
/// key: the card outlasts the call, and the same ask waits for it again.
struct Asked { chat: String, about: String, turn: f64, done: Option<(Answer, Option<secrets::Kept>)> }
static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());
static ENDED: Condvar = Condvar::new();

/// The longest one call waits. (`caps`: Cursor cuts it at 60 seconds, Gemini's agy at three minutes.) None: until the card is over.
fn call_most(ai: &str) -> Option<Duration> {
    match ai { "gemini" => Some(card::wait_for(ai)), "cursor" => Some(secs(50)), _ => None }
}

/// Words for the card: on one line, and no longer than they may be.
fn line(args: &Object, key: &str, most: usize) -> Result<String, Failure> {
    let t = flat_ws(&opt_text(args, key)?.unwrap_or_default());
    max_len(key, &t, most)?;
    Ok(t)
}

/// A page the user can be sent to: `https`, with a plain host that is the one they see.
fn page(url: &str) -> Result<String, Failure> {
    if url.is_empty() { return Ok(String::new()); }
    let host = url.strip_prefix("https://").map(|r| r.split(['/', '?', '#']).next().unwrap_or("")).unwrap_or("");
    let plain = host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    if !plain || url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\' | '<' | '>')) { return Err(invalid("`url` must be an https address.")); }
    Ok(url.to_string())
}

fn fields_of(args: &Object, label: &str) -> Result<Vec<Field>, Failure> {
    let Some(list) = args.get("fields") else { return Ok(vec![Field { label: label.into(), lines: false, plain: false }]) };
    let list = list.as_array().filter(|l| (1..=FIELDS_MOST).contains(&l.len())).ok_or_else(|| invalid(format!("`fields` must have 1 to {FIELDS_MOST} entries.")))?;
    list.iter().map(|f| {
        let label = flat_ws(f.text("label"));
        if label.is_empty() { return Err(invalid("Every field needs a `label`.")); }
        max_len("label", &label, LABEL_MOST)?;
        Ok(Field { label, lines: f["multiline"] == true, plain: f["plain"] == true })
    }).collect()
}

fn answer(k: &secrets::Kept) -> Value {
    json!({"files": k.paths().into_iter().map(|(label, path)| json!({"label": label, "path": path.shown()})).collect::<Vec<_>>()})
}

fn run(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    if call.scope.ai == crate::bots::AI || (crate::manager::is_manager(&caller.agent.id) && !crate::manager::works_itself(&caller.agent.id)) {
        return Err(fail("capability_denied", "A project's Bot is given no secrets. Start a job for the work that needs one: it asks the user itself, on a private card in your chat."));
    }
    if call.scope.subagent {
        return Err(fail("capability_denied", "The user does not see this chat. Say in your report which secret is missing: the chat that started you asks for it."));
    }
    let (label, reason) = (line(args, "label", LABEL_MOST)?, line(args, "reason", REASON_MOST)?);
    if label.is_empty() || reason.is_empty() { return Err(invalid("Pass `label` and `reason`.")); }
    let (fields, url) = (fields_of(args, &label)?, page(&line(args, "url", URL_MOST)?)?);
    // (two services may both call theirs "API key": the card's name, its fields and the site together say which one it is)
    let about = std::iter::once(label.as_str()).chain(url.split('/').nth(2)).chain(fields.iter().map(|f| f.label.as_str())).joined("\n").to_lowercase();
    let private = Private { about: about.clone(), fields, url, site: String::new() };
    let again = opt_bool(args, "again")? == Some(true);
    let (agent, began) = (caller.agent, Instant::now());
    let turn = card::turn_of(&agent);
    let this = { let (chat, about) = (agent.id.clone(), about.clone()); move |a: &Asked| a.chat == chat && a.about == about };
    let mut all = lock(&ASKED);
    // (a card goes with its turn, and what it brought to nobody by then is found by `given`)
    all.retain(|a| a.chat != agent.id || a.turn == turn);
    if !all.iter().any(&this) {
        let had = secrets::given(&agent.id, &about);
        if let Some(k) = &had && !again {
            let mut out = answer(k);
            out["note"] = json!(format!("You were given this earlier in this chat, for: \"{}\" If that was for something else, or it does not work, pass `again`.", k.reason));
            return Ok(out);
        }
        all.push(Asked { chat: agent.id.clone(), about: about.clone(), turn, done: None });
        let (agent, ai, this) = (agent.clone(), call.scope.ai.clone(), this.clone());
        let spec = CardSpec { title: label, text: reason, allow: "Save".into() };
        thread::spawn(move || {
            let end = card::ask_private(&agent, &ai, spec, private, &AtomicBool::new(false));
            if end.0 == Answer::Given && let Some(old) = had { secrets::discard(&old.dir); }
            if let Some(a) = lock(&ASKED).iter_mut().find(|a| this(a) && a.turn == turn) { a.done = Some(end); }
            ENDED.notify_all();
        });
    }
    let end = loop {
        let Some(at) = all.iter().position(&this) else {
            // (two calls waited for the same card, and the other one took its end)
            break (if secrets::given(&agent.id, &about).is_some() { Answer::Given } else { Answer::Cancelled }, secrets::given(&agent.id, &about));
        };
        if all[at].done.is_some() { break all.remove(at).done.unwrap_or((Answer::Cancelled, None)); }
        if call.cancelled.get() { break (Answer::Cancelled, None); }
        if call_most(&call.scope.ai).is_some_and(|most| began.elapsed() >= most) {
            return Ok(json!({"waiting": true, "next": "The card is still open: the user may be getting it. Call request_secret again now with the same label and fields, without `again`, to go on waiting. If you end your turn, the card closes."}));
        }
        all = ENDED.wait_for(all, millis(500));
    };
    drop(all);
    match end {
        (Answer::Given, Some(k)) => Ok(answer(&k)),
        (Answer::TimedOut, _) => Err(fail("timed_out", "The user did not get to it in time. Go on with what works without it. If nothing does, say in your reply what you need and end with STATUS: NEEDS YOU, and ask again with this tool once they are back. Never ask them to write it in the chat.")),
        (how, _) => Err(card::failure_of(&how).unwrap_or_else(|| fail("orchestration_error", "What the user gave could not be kept. Ask again."))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;
    use crate::app_mcp::{card::tests::wait_event, drop_chat, exposure::Mode, secrets::tests::ONE};
    use crate::agents::Agent;
    use crate::chat_db::ChatDb;

    const MARK: &str = "sk_live_MARKER-7f3a9";

    fn asking(a: &Arc<Agent>, args: Value) -> thread::JoinHandle<Value> { let a = a.clone(); thread::spawn(move || call(&a, NAME, args)) }
    fn stripe() -> Value { json!({"label": "Stripe secret key", "reason": "To read your prices.", "url": "https://dashboard.stripe.com/apikeys"}) }
    fn shown(a: &Agent) -> Value { wait_event(a, "appcard", None) }
    fn give(chat: &str, card: &str, values: Value) -> Result { card::give(chat, card, &values) }
    fn cleanup(a: &Agent) { let id = a.id.clone(); drop_chat(a); ChatDb::shared().purge_chat(&id); }

    #[test]
    fn the_ai_gets_a_path_and_the_value_is_nowhere_in_the_chat() {
        let (_serial, _one) = (serial(), lock(&ONE));
        let (a, n) = (caller(false), bus_len());
        a.put("user", json!({"text": "Read my prices"}));
        let held = asking(&a, stripe());
        let ev = shown(&a);
        let card = ev.text("card").to_string();
        assert_eq!((ev.text("title"), ev.text("text"), &ev["private"]), ("Stripe secret key", "To read your prices.", &json!({"fields": [{"label": "Stripe secret key", "lines": false, "plain": false}], "url": "https://dashboard.stripe.com/apikeys"})));
        // an Allow is not an answer to it, nor is an empty one, nor one from elsewhere
        assert!(!card::answer(&a.id, &card, true));
        assert_eq!(give(&a.id, &card, json!([" "])).unwrap_err(), "Fill in every field.");
        assert_eq!(give(&a.id, &card, json!([])).unwrap_err(), "Fill in every field.");
        assert!(give("c-other", &card, json!([MARK])).is_err() && give(&a.id, "0123", json!([MARK])).is_err());
        give(&a.id, &card, json!([MARK])).unwrap();
        let got = held.join().unwrap();
        assert!(!got.to_string().contains(MARK), "{got}");
        let path = PathBuf::from(ok(&got)["files"][0].text("path"));
        assert_eq!(fs::read_to_string(&path).unwrap(), MARK);
        assert_eq!(wait_event(&a, "appcard_done", Some(&card)).text("outcome"), "given");
        assert!(give(&a.id, &card, json!([MARK])).is_err(), "once");
        // a long line that is shortened is not cut through the value: whole or not at all
        for at in 0..60 {
            let long = json!(format!("{}{MARK}{}", "x ".repeat(300), "y".repeat(570 + at)));
            let ev = agents::step_out_event("t1", &long, false).unwrap();
            assert!(!ev.to_string().contains("7f3a9") && !ev.to_string().contains("MARKER"), "{at}: {ev}");
            let ev = agents::step_event("Bash", &json!({"command": format!("{}{MARK} {}", "x".repeat(345 + at), "z ".repeat(200))}), false, None).unwrap();
            assert!(!ev.to_string().contains("sk_l"), "{at}: {ev}");
        }
        // it prints the value all the same: in a tool's output, in its words, in pieces while it writes, in its thoughts
        a.put("tool", json!({"label": "Running a command", "detail": format!("cat '{}'", path.shown())}));
        a.put("tool_out", json!({"tail": format!("KEY={MARK}\n")}));
        for piece in ["The key is ", "sk_li", "ve_MARK", "ER-7f3a9", " and it works."] {
            a.put_delta(piece);
            sleep(millis(60));
            // (other things happen while it writes)
            a.put("context", json!({"used": 1}));
        }
        a.put("text", json!({"text": format!("The key is {MARK} and it works.")}));
        for piece in ["Hm, sk_live_MA", "RKER-7f3a9."] { a.put_thinking_delta(piece); sleep(millis(60)); }
        a.put("thinking", json!({"text": format!("Hm, {MARK}.")}));
        // and hands it to a chat that is busy, where it waits in the queue, which is kept as well
        a.ask(&format!("Go on with {MARK}"), &agents::Ask { from: agents::Sender::Chat("c-x".into()), ..Default::default() });
        assert_eq!(a.queued(), 1);
        let bus = bus_since(n);
        let said: String = bus.iter().filter(|e| e["agent"] == a.id.as_str() && e["kind"] == "text_delta").map(|e| e.text("text")).collect();
        assert_eq!(said, "The key is [redacted] and it works.");
        // however it is cut up, a letter at a time too
        let m = bus_len();
        let long = format!("Use {MARK} from '{}' now.", path.shown());
        for size in [1, 2, 7] {
            for piece in long.as_bytes().chunks(size) { a.put_delta(std::str::from_utf8(piece).unwrap()); if size > 1 { sleep(millis(45)); } }
            a.put("text", json!({"text": long}));
        }
        let said: String = bus_since(m).iter().filter(|e| e["agent"] == a.id.as_str() && e["kind"] == "text_delta").map(|e| e.text("text")).collect();
        assert!(said.matches("Use [redacted] from").count() == 3 && !said.contains("MARKER") && !said.contains(&path.parent().unwrap().file_name().unwrap().shown()), "{said}");
        a.save();
        let id = a.id.clone();
        let kept = format!("{:?}{:?}{}", a.log_snapshot(), bus, ChatDb::shared().read_chat_event_payloads(&id).unwrap().concat() + &ChatDb::shared().read_chat_json(&id).unwrap().to_string());
        assert!(kept.contains("Stripe secret key") && ChatDb::shared().read_chat_json(&id).unwrap().to_string().contains("Go on with [redacted]"));
        let folder = path.parent().unwrap().file_name().unwrap().shown();
        for no in [MARK, "MARKER", "7f3a9", folder.as_str()] { assert!(!kept.contains(no), "{no} is in what the chat keeps"); }
        // the same ask gives the same file, without a card; one that did not work is asked for anew, and the old one goes
        let same = ok(&call(&a, NAME, stripe()));
        assert!(same["files"] == ok(&got)["files"] && same.text("note").contains("To read your prices."), "{same}");
        let mut anew = stripe(); anew["again"] = json!(true);
        let held = asking(&a, anew);
        until("the second card", || cards(&a).len() == 2);
        give(&a.id, cards(&a)[1].text("card"), json!(["sk_live_second-1"])).unwrap();
        let second = PathBuf::from(ok(&held.join().unwrap())["files"][0].text("path"));
        assert!(!path.exists() && second.exists());
        cleanup(&a);
        assert!(!second.exists(), "it goes with the chat");
    }

    #[test]
    fn no_and_no_answer_and_a_stopped_run_leave_nothing() {
        let (_serial, _one) = (serial(), lock(&ONE));
        let a = caller(false);
        let held = asking(&a, stripe());
        assert!(card::answer(&a.id, shown(&a).text("card"), false));
        assert_eq!(err(&held.join().unwrap()).0, "declined");
        let (code, words) = err(&call(&a, NAME, stripe()));
        assert!(code == "timed_out" && words.contains("NEEDS YOU") && words.contains("Never ask them to write it in the chat"), "{words}");
        // given in the moment the run ended
        let held = asking(&a, stripe());
        until("the third card", || cards(&a).len() == 3);
        card::set_turn_for_test(&a.id, Some(a.turn_started() + 5.0));
        let _ = give(&a.id, cards(&a)[2].text("card"), json!([MARK]));
        assert_eq!(err(&held.join().unwrap()).0, "cancelled");
        card::set_turn_for_test(&a.id, None);
        assert!(secrets::given(&a.id, "stripe secret key\ndashboard.stripe.com\nstripe secret key").is_none());
        cleanup(&a);
    }

    #[test]
    fn a_card_outlasts_a_call_that_is_cut_short() {
        let (_serial, _one) = (serial(), lock(&ONE));
        let a = crate::app_mcp::test_chat("gemini");
        a.set_running_for_test(true);
        let waits = ok(&call(&a, NAME, stripe()));
        assert!(waits["waiting"] == true && waits.text("next").contains("again now with the same label"), "{waits}");
        // the same ask waits for the same card, also when the user answered in between
        let held = asking(&a, stripe());
        sleep(millis(100));
        give(&a.id, shown(&a).text("card"), json!([MARK])).unwrap();
        let first = PathBuf::from(ok(&held.join().unwrap())["files"][0].text("path"));
        assert_eq!((cards(&a).len(), fs::read_to_string(&first).unwrap().as_str()), (1, MARK));
        let mut other = stripe(); other["label"] = json!("GitHub token");
        assert_eq!(ok(&call(&a, NAME, other.clone()))["waiting"], true);
        assert!(card::answer(&a.id, cards(&a)[1].text("card"), false));
        until("the card to close", || a.log_snapshot().iter().filter(|e| e["kind"] == "appcard_done").count() == 2);
        assert_eq!((err(&call(&a, NAME, other)).0.as_str(), cards(&a).len()), ("declined", 2));
        cleanup(&a);
    }

    #[test]
    fn several_fields_and_what_is_refused() {
        let (_serial, _one) = (serial(), lock(&ONE));
        let a = caller(false);
        for (bad, why) in [
            (json!({"label": "Key"}), "reason"), (json!({"label": " ", "reason": "x"}), "label"),
            (json!({"label": "Key", "reason": "x", "url": "http://a.example"}), "https"), (json!({"label": "Key", "reason": "x", "url": "https://stripe.com@evil.example/"}), "https"),
            (json!({"label": "Key", "reason": "x", "url": "javascript:alert(1)"}), "https"),
            (json!({"label": "Key", "reason": "x", "fields": []}), "fields"), (json!({"label": "Key", "reason": "x", "fields": [{"label": ""}]}), "label"),
        ] {
            let (code, words) = err(&call(&a, NAME, bad.clone()));
            assert!(code == "invalid_request" && words.contains(why), "{bad}: {words}");
        }
        assert!(cards(&a).is_empty());
        let held = asking(&a, json!({"label": "Shop login", "reason": "To export the orders.", "fields": [{"label": "User name", "plain": true}, {"label": "Key file", "multiline": true}]}));
        let ev = shown(&a);
        assert_eq!(ev["private"]["fields"], json!([{"label": "User name", "lines": false, "plain": true}, {"label": "Key file", "lines": true, "plain": false}]));
        assert!(give(&a.id, ev.text("card"), json!(["river"])).is_err());
        give(&a.id, ev.text("card"), json!(["river", "-----BEGIN-----\nabc\n-----END-----"])).unwrap();
        let got = ok(&held.join().unwrap());
        assert_eq!((got["files"][0].text("label"), got["files"][1].text("label")), ("User name", "Key file"));
        assert!(got["files"][1].text("path").ends_with("key-file"));
        // another service's of the same name is another one, and is asked for
        let api = |site: &str| json!({"label": "API key", "reason": "To use it.", "url": format!("https://{site}/keys")});
        let held = asking(&a, api("one.example.com"));
        until("its card", || cards(&a).len() == 2);
        give(&a.id, cards(&a)[1].text("card"), json!(["Key-One-111"])).unwrap();
        ok(&held.join().unwrap());
        let held = asking(&a, api("two.example.com"));
        until("the other one's card", || cards(&a).len() == 3);
        give(&a.id, cards(&a)[2].text("card"), json!(["Key-Two-222"])).unwrap();
        assert_eq!(fs::read_to_string(ok(&held.join().unwrap())["files"][0].text("path")).unwrap(), "Key-Two-222");
        cleanup(&a);
    }

    #[test]
    fn helpers_are_refused_and_scripts_cannot_wait_for_it() {
        let _serial = serial();
        let a = caller(false);
        let scope = crate::app_mcp::keys::Scope { chat: a.id.clone(), ai: a.ai(), subagent: true, namespace: "ns".into() };
        let r = crate::app_mcp::call_tool(&scope, NAME, stripe(), &AtomicBool::new(false), Mode::Full).unwrap();
        assert!(err(&r).1.contains("the chat that started you"));
        assert!(cards(&a).is_empty());
        cleanup(&a);
    }
}
