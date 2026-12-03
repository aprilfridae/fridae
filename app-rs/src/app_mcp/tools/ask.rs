//! ask_user: an AI asks the user one question, as a card in its chat (docs/superpowers/specs/
//! 2026-12-02-learning-loop-design.md §14). It does not block: the card goes on the chat as a `question` event, the
//! AI is told to end its turn, and the user's answer comes as their next message, sent by `answer` (the page's
//! `POST /api/chat/answer`). One card at a time: while one is open, another is refused.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::{cut, opt_bool, opt_text, words, writes_threads};
use crate::agents::{self, Agent, Ask, Sender};
use crate::app_mcp::{Call, Hints, Labels, Outcome, Summary, ToolDef, access, fail};

/// The most characters in a question, a `why`, an option's label and its description.
pub const QUESTION_MOST: usize = 300;
const WHY_MOST: usize = 200;
const LABEL_MOST: usize = 80;
const DESCRIPTION_MOST: usize = 160;
/// The most characters of a typed answer sent with the card's message.
const TYPED_MOST: usize = 4_000;

/// What the tool answers the AI.
pub const ASKED: &str = "Asked. End your turn now; the answer comes as the user's next message.";

pub fn defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "ask_user",
        title: "Ask the user",
        description: "Ask the user one question as a card with 2 to 4 choices, your pick first. Then end your turn: the answer comes as the user's next message. One question at a time.",
        schema,
        hints: Hints::WRITE,
        access: writes_threads,
        labels,
        always_load: false,
        handler: ask,
    }]
}

fn schema() -> Value {
    json!({"type": "object", "properties": {
        "question": {"type": "string", "maxLength": QUESTION_MOST, "description": "One question, plainly worded."},
        "why": {"type": "string", "maxLength": WHY_MOST, "description": "One line on what the answer changes."},
        "options": {"type": "array", "minItems": 2, "maxItems": 4, "description": "2 to 4 concrete choices, your pick first. Labels say what the user picks, never \"Option 2\".",
            "items": {"type": "object", "properties": {
                "label": {"type": "string", "maxLength": LABEL_MOST},
                "description": {"type": "string", "maxLength": DESCRIPTION_MOST}
            }, "required": ["label"]}},
        "other": {"type": "boolean", "description": "Let the user type their own answer too (default true)."}
    }, "required": ["question", "options"]})
}

fn labels(_: &Map<String, Value>) -> (Labels, Summary) {
    words("Ask", "Asking", "Asked", "the user", "Asked", "question", "questions")
}

/// The refusal while a card is open.
pub fn one_at_a_time(question: &str) -> String {
    format!("One question at a time: wait for the answer to '{question}'.")
}

/// A card's fields, checked: (question, why, options, other).
fn card_of(args: &Map<String, Value>) -> Result<(String, String, Vec<Value>, bool), crate::app_mcp::Failure> {
    let question = opt_text(args, "question")?.map(|q| q.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    if question.is_empty() {
        return Err(fail("invalid_request", "`question` is required."));
    }
    if question.chars().count() > QUESTION_MOST {
        return Err(fail("invalid_request", format!("`question` is longer than {QUESTION_MOST} characters. Ask one short question.")));
    }
    let why = opt_text(args, "why")?.map(|w| w.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let why = cut(&why, WHY_MOST);
    let Some(list) = args.get("options").and_then(Value::as_array) else { return Err(fail("invalid_request", "`options` must be a list of 2 to 4 choices.")) };
    if !(2..=4).contains(&list.len()) {
        return Err(fail("invalid_request", "`options` must have 2 to 4 choices."));
    }
    let mut options = Vec::new();
    for o in list {
        let label = o.get("label").and_then(Value::as_str).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        if label.is_empty() {
            return Err(fail("invalid_request", "Every option needs a `label`."));
        }
        if label.chars().count() > LABEL_MOST {
            return Err(fail("invalid_request", format!("An option's `label` is longer than {LABEL_MOST} characters.")));
        }
        let description = o.get("description").and_then(Value::as_str).map(|d| cut(&d.split_whitespace().collect::<Vec<_>>().join(" "), DESCRIPTION_MOST)).unwrap_or_default();
        options.push(if description.is_empty() { json!({"label": label}) } else { json!({"label": label, "description": description}) });
    }
    let other = opt_bool(args, "other")?.unwrap_or(true);
    Ok((question, why, options, other))
}

fn ask(call: &Call, args: &Map<String, Value>) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let (question, why, options, other) = card_of(args)?;
    let id = format!("q{}", crate::paths::random_hex(4));
    let card = json!({"card": id, "question": question, "why": why, "options": options, "other": other, "state": "open"});
    match caller.agent.put_question(card) {
        Ok(()) => Ok(json!({"asked": true, "id": id, "message": ASKED})),
        Err(open) => Err(fail("invalid_request", one_at_a_time(open["question"].as_str().unwrap_or("")))),
    }
}

// ------------------------------------------------------------------------------------- the user's answer

/// How a card is answered (`POST /api/chat/answer`).
pub enum Reply {
    /// one of its options, by label, with any typed words
    Choice(String, Option<String>),
    /// typed words alone ("Or say it your way…")
    Text(String),
    /// Not right now
    Skip,
}

/// The fixed message a card button sends (spec §14's table).
pub fn message(reply: &Reply, question: &str) -> String {
    match reply {
        Reply::Choice(label, Some(t)) if !t.trim().is_empty() => format!("Answer: {label}\n\n{}", t.trim()),
        Reply::Choice(label, _) => format!("Answer: {label}"),
        Reply::Text(t) => format!("Answer: {}", t.trim()),
        Reply::Skip => format!("Not right now: {question}"),
    }
}

/// A message the user sends by a card's button, as a typed one goes: from the user, with the modes and model of the
/// chat's last message, waking the chat if it is idle and waiting in its queue if it is working.
pub fn send_as_you(agent: &Arc<Agent>, text: &str) -> Result<(), String> {
    let last = agent.last_ask();
    let ask = Ask {
        autopilot: last.autopilot,
        overnight: last.overnight,
        full: last.full,
        studio: last.studio,
        model: last.model.clone(),
        effort: last.effort.clone(),
        from: Sender::You,
        ..Default::default()
    };
    // refused here and now (no slot free, a chat that takes no messages), so the card stays as it was
    agent.start_ask(text, &ask)
}

/// The page's answer to a card: `{chat, card, choice | text | skip}`. Marks the card answered (or skipped) and sends
/// the fixed message from the user. A skipped card may be answered later ("Answer now") while the chat is idle.
pub fn answer(body: &Value) -> Value {
    let chat = body["chat"].as_str().unwrap_or("");
    let id = body["card"].as_str().unwrap_or("");
    let Some(agent) = agents::get(chat) else { return json!({"ok": false, "error": "That chat is gone."}) };
    let Some(card) = agent.question(id) else { return json!({"ok": false, "error": "That question is gone."}) };
    let state = card["state"].as_str().unwrap_or("");
    let text: String = body["text"].as_str().unwrap_or("").trim().chars().take(TYPED_MOST).collect();
    let reply = if body["skip"] == true {
        Reply::Skip
    } else if let Some(label) = body["choice"].as_str().filter(|l| !l.trim().is_empty()) {
        if !card["options"].as_array().into_iter().flatten().any(|o| o["label"] == label) {
            return json!({"ok": false, "error": "That choice is not on the card."});
        }
        Reply::Choice(label.to_string(), Some(text.clone()).filter(|t| !t.is_empty()))
    } else if !text.is_empty() && card["other"] != false {
        Reply::Text(text.clone())
    } else {
        return json!({"ok": false, "error": "Pick a choice or type an answer."});
    };
    match state {
        "open" => {}
        // "Answer now" on a skipped card: only while the chat is idle, and not to skip it again
        "skipped" if !matches!(reply, Reply::Skip) => {
            if agent.busy() {
                return json!({"ok": false, "error": "Wait until this chat has finished its turn."});
            }
        }
        _ => return json!({"ok": false, "error": "Already answered."}),
    }
    let question = card["question"].as_str().unwrap_or("").to_string();
    let msg = message(&reply, &question);
    let (new_state, shown) = match &reply {
        Reply::Skip => ("skipped", Value::Null),
        Reply::Choice(label, t) => ("answered", json!(match t { Some(t) => format!("{label}: {t}"), None => label.clone() })),
        Reply::Text(t) => ("answered", json!(t)),
    };
    // the card folds before the message goes, so the message does not fold it as typed in the chat
    let extra = if shown.is_null() { json!({}) } else { json!({"answer": shown}) };
    agent.set_question(id, new_state, extra);
    if let Err(e) = send_as_you(&agent, &msg) {
        // the decision and the message are one action: the card stays as it was, with the error
        agent.set_question(id, state, json!({}));
        return json!({"ok": false, "error": e});
    }
    json!({"ok": true, "state": new_state, "message": msg})
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn opts(n: usize) -> Value {
        Value::Array((0..n).map(|i| json!({"label": format!("Choice {i}"), "description": "d"})).collect())
    }

    fn ask_once(a: &Agent, q: &str) -> Value {
        call(a, "ask_user", json!({"question": q, "why": "It sets the palette.", "options": [{"label": "Use the blue palette", "description": "Calm"}, {"label": "Use the warm palette"}]}))
    }

    fn cleanup(a: &Agent) {
        let id = a.id.clone();
        crate::app_mcp::drop_chat(a);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
    }

    fn wait_idle(a: &Agent) {
        until("the chat to be idle", || !a.busy());
    }

    #[test]
    fn a_second_question_while_one_is_open_is_refused_with_the_fixed_text() {
        let _serial = serial();
        let a = caller(false);
        let got = ok(&ask_once(&a, "Which palette?"));
        assert_eq!(got["message"], ASKED);
        let open = a.open_question().expect("the card is open");
        assert_eq!((open["question"].as_str(), open["state"].as_str(), open["other"].as_bool()), (Some("Which palette?"), Some("open"), Some(true)));
        assert_eq!(open["why"], "It sets the palette.");
        assert_eq!(open["options"][0], json!({"label": "Use the blue palette", "description": "Calm"}));
        let (code, msg) = err(&ask_once(&a, "Which font?"));
        assert_eq!(code, "invalid_request");
        assert_eq!(msg, "One question at a time: wait for the answer to 'Which palette?'.");
        assert_eq!(a.log_snapshot().iter().filter(|e| e["kind"] == "question").count(), 1, "no second card");
        cleanup(&a);
    }

    #[test]
    fn options_must_be_two_to_four_and_question_at_most_300() {
        let _serial = serial();
        let a = caller(false);
        for n in [0, 1, 5] {
            let (code, _) = err(&call(&a, "ask_user", json!({"question": "Which?", "options": opts(n)})));
            assert_eq!(code, "invalid_request", "{n} options");
        }
        let long = "x".repeat(301);
        let (_, msg) = err(&call(&a, "ask_user", json!({"question": long, "options": opts(2)})));
        assert!(msg.contains("300"), "{msg}");
        assert!(err(&call(&a, "ask_user", json!({"question": "Which?", "options": [{"label": ""}, {"label": "b"}]}))).1.contains("label"));
        assert!(a.open_question().is_none(), "nothing put");
        ok(&call(&a, "ask_user", json!({"question": "y".repeat(300), "options": opts(4), "other": false})));
        assert_eq!(a.open_question().unwrap()["other"], false);
        cleanup(&a);
    }

    #[test]
    fn answering_marks_the_card_and_sends_answer_from_you() {
        let _serial = serial();
        let a = caller(false);
        ok(&ask_once(&a, "Which palette?"));
        a.set_running_for_test(false);
        let id = a.open_question().unwrap()["card"].as_str().unwrap().to_string();
        let r = answer(&json!({"chat": a.id, "card": id, "choice": "Nope"}));
        assert_eq!(r["ok"], false, "only a choice on the card");
        let r = answer(&json!({"chat": a.id, "card": id, "choice": "Use the blue palette"}));
        assert_eq!(r["ok"], true, "{r}");
        let card = a.question(&id).unwrap();
        assert_eq!((card["state"].as_str(), card["answer"].as_str()), (Some("answered"), Some("Use the blue palette")));
        assert!(a.open_question().is_none());
        until("the message", || a.last_user_text_for_test().as_deref() == Some("Answer: Use the blue palette"));
        let ev = a.last_user_event_for_test().unwrap();
        assert_eq!(agents::sender_of(&ev), Sender::You);
        // the message did not fold the card as typed in the chat
        assert!(a.question(&id).unwrap().get("in_chat").is_none());
        assert_eq!(a.log_snapshot().iter().filter(|e| e["kind"] == "question").count(), 1, "folded in its place");
        assert_eq!(answer(&json!({"chat": a.id, "card": id, "choice": "Use the warm palette"}))["error"], "Already answered.");
        // typed words with a choice go along
        assert_eq!(message(&Reply::Choice("Blue".into(), Some("but darker".into())), "q"), "Answer: Blue\n\nbut darker");
        cleanup(&a);
    }

    #[test]
    fn an_answer_with_no_free_slot_is_refused_and_the_card_stays_open() {
        let _serial = serial();
        let a = caller(false);
        ok(&ask_once(&a, "Which palette?"));
        // a helper whose work is over holds no slot: answering it needs one, and all are held by busy chats
        a.finished_helper_for_test("lead-x");
        assert!(!a.holds_slot());
        let id = a.open_question().unwrap()["card"].as_str().unwrap().to_string();
        let out = {
            let _full = agents::slots_full_for_test();
            answer(&json!({"chat": a.id, "card": id, "choice": "Use the blue palette"}))
        };
        assert_eq!(out["ok"], false, "{out}");
        assert!(out["error"].as_str().unwrap_or("").contains(crate::team::NO_SLOT), "{out}");
        assert_eq!(a.open_question().expect("the card is still open")["state"], "open");
        assert!(a.last_user_text_for_test().is_none(), "nothing was sent");
        cleanup(&a);
    }

    #[test]
    fn typing_instead_folds_the_card() {
        let _serial = serial();
        let a = caller(false);
        ok(&ask_once(&a, "Which palette?"));
        a.set_running_for_test(false);
        let id = a.open_question().unwrap()["card"].as_str().unwrap().to_string();
        // another chat's message does not fold it
        a.ask("from another chat", &Ask { from: Sender::Chat("c-x".into()), ..Default::default() });
        assert_eq!(a.question(&id).unwrap()["state"], "open");
        wait_idle(&a);
        a.ask("Go with green instead", &Ask::default());
        let card = a.question(&id).unwrap();
        assert_eq!((card["state"].as_str(), card["in_chat"].as_bool()), (Some("answered"), Some(true)));
        assert!(a.open_question().is_none());
        cleanup(&a);
    }

    #[test]
    fn not_right_now_sends_the_fixed_message() {
        let _serial = serial();
        let a = caller(false);
        ok(&ask_once(&a, "Which palette?"));
        a.set_running_for_test(false);
        let id = a.open_question().unwrap()["card"].as_str().unwrap().to_string();
        let r = answer(&json!({"chat": a.id, "card": id, "skip": true}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(a.question(&id).unwrap()["state"], "skipped");
        until("the message", || a.last_user_text_for_test().as_deref() == Some("Not right now: Which palette?"));
        assert_eq!(agents::sender_of(&a.last_user_event_for_test().unwrap()), Sender::You);
        // a new question may be asked once it is skipped
        assert!(a.open_question().is_none());
        // Answer now: a skipped card answered later, while the chat is idle, goes as a new message
        wait_idle(&a);
        let r = answer(&json!({"chat": a.id, "card": id, "text": "Blue after all"}));
        assert_eq!(r["ok"], true, "{r}");
        until("the late answer", || a.last_user_text_for_test().as_deref() == Some("Answer: Blue after all"));
        assert_eq!(a.question(&id).unwrap()["state"], "answered");
        cleanup(&a);
    }
}
