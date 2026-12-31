//! The Allow/Don't card: a change the user must agree to waits in the calling chat until they answer (Fridae's own;
//! the holding of the call is modelled on T3 Code's request_secret).
//!
//! The card goes to the page as an `appcard` event on the chat; the answer comes back from the page over
//! `POST /api/app-card`, never through the agent. A card's id is 16 random bytes and is bound to its chat.

use crate::prelude::*;
use super::{Failure, fail, secrets::{self, Kept}};

/// What the card says: a title naming the action ("Rename project"), one plain sentence, and the allow button's words
/// ("Rename it"; the quieter button is always "Don't").
#[derive(Clone, Debug, PartialEq)]
pub struct CardSpec {
    pub title: String,
    pub text: String,
    pub allow: String,
}

/// What a private card asks for: the user types it, and it goes from the page into a file (`super::secrets`), past the AI
/// and past everything a chat keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Private {
    /// what tells it from other cards, and what it is for, as they are kept with the values
    pub about: String,
    pub fields: Vec<Field>,
    /// the page where the user gets it
    pub url: String,
    /// a sign-in on a Bot's computer: the site. The user does it on that screen and says so, or fills this in as a login
    /// to save there, which goes to no file and no AI (`crate::computer::sign_in`)
    pub site: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Field { pub label: String, /// a key of several lines
    pub lines: bool, /// no secret itself, as a user name: it may be read while it is typed, and in the chat
    pub plain: bool }
impl Private {
    /// As the page has it.
    pub fn json(&self) -> Value {
        let mut out = json!({"fields": self.fields.iter().map(|f| json!({"label": f.label, "lines": f.lines, "plain": f.plain})).collect::<Vec<_>>(), "url": self.url});
        if !self.site.is_empty() { out["site"] = json!(self.site); }
        out
    }
}

/// How a card ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Allowed,
    /// The user filled in a private card.
    Given,
    Declined,
    /// The run ended or the client gave up on the call (or its session ended).
    Cancelled,
    /// No answer in time: not the same as no.
    TimedOut,
}

impl Answer {
    /// The `appcard_done` outcome.
    pub fn outcome(self) -> &'static str {
        match self {
            Answer::Allowed => "allowed",
            Answer::Given => "given",
            Answer::Declined => "declined",
            Answer::Cancelled => "cancelled",
            Answer::TimedOut => "timed_out",
        }
    }
}

/// How often a waiting card looks for its answer.
pub const POLL: Duration = millis(500);
/// How long a card waits (client tool timeouts are 65 minutes, so this always ends first).
pub const WAIT: Duration = secs(600);
/// Gemini's agy cuts any tool call at 3 minutes, so its cards close a little before.
pub const WAIT_GEMINI: Duration = secs(170);
/// How long a private card waits: the user may have to make the key first.
pub const WAIT_PRIVATE: Duration = secs(1800);
/// The longest value a private card takes, in bytes.
const VALUE_MOST: usize = 64 * 1024;

fn poll() -> Duration {
    if cfg!(test) { millis(20) } else { POLL }
}

/// How long a card for a chat on `ai` waits. Tests: 2 s, and 600 ms for Gemini.
pub fn wait_for(ai: &str) -> Duration {
    match (cfg!(test), ai == "gemini" || ai == crate::bots::AI) {
        (false, false) => WAIT,
        (false, true) => WAIT_GEMINI,
        (true, false) => secs(2),
        (true, true) => millis(600),
    }
}

/// A waiting card: its chat, what it says (a project's Bot shows its jobs' cards too: `crate::manager`), and the answer
/// once given.
struct Waiting { chat: String, spec: CardSpec, private: Option<Private>, at: f64, answer: Option<bool>, kept: Option<Kept>, /** a login was saved with it */ saved: bool }

/// By card id.
static PENDING: Mutex<Option<HashMap<String, Waiting>>> = Mutex::new(None);

fn pending<R>(f: impl FnOnce(&mut HashMap<String, Waiting>) -> R) -> R {
    f(lock(&PENDING).get_or_insert_with(HashMap::new))
}

/// The cards that wait for the user in a chat, the oldest first: id, words, and what a private one asks for. The id is for the page
/// alone, never for an AI: whoever has it can press the button.
pub fn waiting(chat: &str) -> Vec<(String, CardSpec, Option<Private>)> {
    let mut found: Vec<_> = pending(|p| p.iter().filter(|(_, w)| w.chat == chat && w.answer.is_none()).map(|(id, w)| (w.at, (id.clone(), w.spec.clone(), w.private.clone()))).collect());
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, card)| card).collect()
}

/// Shows the card in the chat and holds the call until the user answers, the run ends, the call is cancelled, or the
/// wait runs out. Always closes the card (`appcard_done`).
pub fn ask(agent: &Arc<agents::Agent>, ai: &str, spec: CardSpec, cancelled: &AtomicBool) -> Answer { hold(agent, ai, spec, None, cancelled).0 }

/// The same with a private card: how it ended, and where what the user gave is.
pub fn ask_private(agent: &Arc<agents::Agent>, ai: &str, spec: CardSpec, private: Private, cancelled: &AtomicBool) -> (Answer, Option<Kept>) { hold(agent, ai, spec, Some(private), cancelled) }

fn hold(agent: &Arc<agents::Agent>, ai: &str, spec: CardSpec, private: Option<Private>, cancelled: &AtomicBool) -> (Answer, Option<Kept>) {
    // (whose turn it is, before anybody sees the card: one that begins right then is another)
    let (card, turn) = (rc::random_hex(16), turn_of(agent));
    let mut shown = json!({"title": spec.title, "text": spec.text, "allow": spec.allow});
    if let Some(p) = &private { shown["private"] = p.json(); }
    // (as every event of a chat is, since a Bot's chat shows this copy)
    super::keys::global().redact_value(&mut shown);
    let kept = CardSpec { title: shown.text("title").into(), text: shown.text("text").into(), allow: shown.text("allow").into() };
    pending(|p| p.insert(card.clone(), Waiting { chat: agent.id.clone(), spec: kept, private: private.clone(), at: paths::now_secs(), answer: None, kept: None, saved: false }));
    shown["card"] = json!(card);
    // the page takes a card in a chat that is not at work for one left over from an earlier run: not a bot's
    if ai == crate::bots::AI { shown["outside"] = json!(true); }
    agent.put("appcard", shown);
    // (a private one stays open when the AI's program cuts the call short: `tools::secret` waits for it again)
    let wait = if private.is_none() { wait_for(ai) } else if cfg!(test) { secs(4) } else { WAIT_PRIVATE };
    let started = Instant::now();
    let answer = loop {
        // the run ended or restarted (another turn began, perhaps within one poll): the card was for that run, so it
        // closes, and this is looked at before the answer, so a press on a stale card never counts
        // (a bot has no run here: its call alone holds the card)
        let run_over = ai != crate::bots::AI && (!agent.is_working() || turn_of(agent) != turn);
        if cancelled.get() || agent.is_closed() || run_over {
            break Answer::Cancelled;
        }
        match pending(|p| p.get(&card).and_then(|w| Some((w.answer?, w.saved || w.kept.is_some())))) {
            Some((true, given)) => break if given { Answer::Given } else { Answer::Allowed },
            Some((false, _)) => break Answer::Declined,
            None => {}
        }
        if started.elapsed() >= wait {
            break Answer::TimedOut;
        }
        sleep(poll());
    };
    // (what was given in the same moment as the run ended is for nobody)
    let kept = pending(|p| p.remove(&card)).and_then(|w| w.kept).filter(|k| { let used = answer == Answer::Given; if !used { secrets::discard(&k.dir); } used });
    agent.put("appcard_done", json!({"card": card, "title": spec.title, "outcome": answer.outcome()}));
    (answer, kept)
}

/// The user pressed a card's button (`POST /api/app-card`). False when no such card waits in that chat, and for a yes to a
/// private one: that takes what it asks for (`give`).
pub fn answer(agent_id: &str, card_id: &str, allow: bool) -> bool {
    pending(|p| match p.get_mut(card_id) {
        Some(w) if w.chat == agent_id && w.answer.is_none() && !(allow && w.private.as_ref().is_some_and(|p| p.site.is_empty())) => {
            w.answer = Some(allow);
            true
        }
        _ => false,
    })
}

/// The user filled in a private card (`POST /api/app-secret`): `values` in the order of its fields. They are in their files
/// before the page hears that they arrived.
pub fn give(agent_id: &str, card_id: &str, values: &Value) -> Result {
    const OVER: &str = "This card is no longer open.";
    let open = |w: &Waiting| w.chat == agent_id && w.answer.is_none();
    let (private, reason) = pending(|p| p.get(card_id).filter(|w| open(w)).and_then(|w| Some((w.private.clone()?, w.spec.text.clone())))).ok_or(OVER)?;
    let given: Vec<&str> = values.as_array().map(|v| v.iter().map(|x| x.as_str().unwrap_or("")).collect()).unwrap_or_default();
    // (a login's setup key for codes is the one thing that may stay empty)
    let must = if private.site.is_empty() { private.fields.len() } else { 2 };
    if given.len() != private.fields.len() || given.iter().take(must).any(|v| v.trim().is_empty()) { bail!("Fill in every field."); }
    if given.iter().any(|v| v.len() > VALUE_MOST) { bail!("That is too long. A private card takes up to 64 KB."); }
    if !private.site.is_empty() {
        crate::computer::sign_in::save(agent_id, &private, &given)?;
        let mut open_yet = false;
        pending(|p| if let Some(w) = p.get_mut(card_id).filter(|w| open(w)) { (w.answer, w.saved, open_yet) = (Some(true), true, true); });
        return if open_yet { Ok(()) } else { Err("The login is saved, but this card is no longer open.".into()) };
    }
    let given: Vec<secrets::Given> = private.fields.iter().zip(given).map(|(f, v)| secrets::Given { label: f.label.clone(), value: v.to_string(), plain: f.plain }).collect();
    let kept = secrets::keep(agent_id, &private.about, &reason, &given)?;
    let mut kept = Some(kept);
    pending(|p| if let Some(w) = p.get_mut(card_id).filter(|w| open(w)) { (w.answer, w.kept) = (Some(true), kept.take()); });
    // (answered elsewhere, or over, while it was written)
    if let Some(k) = kept { secrets::discard(&k.dir); bail!("{OVER}"); }
    Ok(())
}

/// What the agent is told when a card did not end in a yes.
pub fn failure_of(a: &Answer) -> Option<Failure> {
    match a {
        Answer::Allowed | Answer::Given => None,
        Answer::Declined => Some(fail("declined", "The user declined. Don't ask again in chat; say what's blocked and go on without it.")),
        Answer::Cancelled => Some(fail("cancelled", "The card closed with the run. Ask again with a new clientRequestId only if it is still needed.")),
        Answer::TimedOut => Some(fail("timed_out", "No answer in time. Don't ask in chat; ask again with a new clientRequestId only if it is still needed.")),
    }
}

/// Which turn of the chat is under way (when it began). A card belongs to the turn that raised it.
pub(super) fn turn_of(agent: &agents::Agent) -> f64 {
    #[cfg(test)]
    if let Some(t) = TURN_FOR_TEST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&agent.id)) {
        return *t;
    }
    agent.turn_started()
}

/// Tests: a chat's turn as if another had begun (None: its own again). Tests start no AI, so no turn begins.
#[cfg(test)]
static TURN_FOR_TEST: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn set_turn_for_test(agent_id: &str, turn: Option<f64>) {
    let mut g = TURN_FOR_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    match turn {
        Some(t) => m.insert(agent_id.to_string(), t),
        None => m.remove(agent_id),
    };
}

#[cfg(test)]
pub(crate) fn pending_for_test(card_id: &str) -> bool {
    pending(|p| p.contains_key(card_id))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app_mcp::{drop_chat, test_chat};
    use serde_json::Value;
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::Instant;

    /// The chat's newest event of `kind` that names `card` (any card when None), waiting up to 5 s for it.
    pub(crate) fn wait_event(agent: &agents::Agent, kind: &str, card: Option<&str>) -> Value {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let found = agent.log_snapshot().into_iter().rev().find(|e| e["kind"] == kind && card.is_none_or(|c| e["card"] == c));
            if let Some(e) = found {
                return e;
            }
            assert!(Instant::now() < until, "no {kind} event");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn spec() -> CardSpec {
        CardSpec { title: "Rename project".into(), text: "Rename \"A\" to \"B\". Its folder keeps its own name.".into(), allow: "Rename it".into() }
    }

    /// `ask` on another thread, as a tool call would; returns its handle and the cancel flag.
    fn asking(agent: &Arc<agents::Agent>, ai: &'static str) -> (thread::JoinHandle<Answer>, Arc<AtomicBool>) {
        let (a, flag) = (agent.clone(), Arc::new(AtomicBool::new(false)));
        let f = flag.clone();
        (thread::spawn(move || ask(&a, ai, spec(), &f)), flag)
    }

    #[test]
    fn allow_returns_allowed_and_logs_both_events() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, _) = asking(&a, "claude");
        let card = wait_event(&a, "appcard", None);
        assert_eq!((card["title"].as_str(), card["allow"].as_str()), (Some("Rename project"), Some("Rename it")));
        assert_eq!(card["text"], spec().text);
        let id = card["card"].as_str().unwrap().to_string();
        assert!(id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(answer(&a.id, &id, true));
        assert_eq!(h.join().unwrap(), Answer::Allowed);
        let done = wait_event(&a, "appcard_done", Some(&id));
        assert_eq!((done["outcome"].as_str(), done["title"].as_str()), (Some("allowed"), Some("Rename project")));
        assert!(!answer(&a.id, &id, true), "an answered card is gone");
        drop_chat(&a);
    }

    #[test]
    fn a_card_is_bound_to_its_chat() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, _) = asking(&a, "claude");
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        assert!(!answer("other-chat", &id, true));
        assert!(!answer(&a.id, "0123456789abcdef0123456789abcdef", true));
        assert!(pending_for_test(&id), "still waiting");
        assert!(answer(&a.id, &id, false));
        assert_eq!(h.join().unwrap(), Answer::Declined);
        drop_chat(&a);
    }

    #[test]
    fn what_is_kept_of_a_card_holds_no_key() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let raw = crate::app_mcp::keys::global().prepare(&a.id, "claude", false).raw;
        let b = a.clone();
        let words = CardSpec { title: "Rename project".into(), text: format!("Rename it to {raw}."), allow: "Rename it".into() };
        let h = thread::spawn(move || ask(&b, "claude", words, &AtomicBool::new(false)));
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        let kept = waiting(&a.id);
        assert!(kept[0].2.is_none());
        assert_eq!((kept.len(), kept[0].0.as_str(), kept[0].1.title.as_str()), (1, id.as_str(), "Rename project"));
        assert!(!kept[0].1.text.contains(&raw), "a Bot's chat shows this copy");
        assert!(answer(&a.id, &id, false) && waiting(&a.id).is_empty(), "an answered card waits for nobody");
        assert_eq!(h.join().unwrap(), Answer::Declined);
        drop_chat(&a);
    }

    #[test]
    fn decline() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, _) = asking(&a, "claude");
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        assert!(answer(&a.id, &id, false));
        assert_eq!(h.join().unwrap(), Answer::Declined);
        assert_eq!(wait_event(&a, "appcard_done", Some(&id))["outcome"], "declined");
        drop_chat(&a);
    }

    #[test]
    fn the_run_ending_cancels() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, _) = asking(&a, "claude");
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        a.set_running_for_test(false);
        assert_eq!(h.join().unwrap(), Answer::Cancelled);
        assert_eq!(wait_event(&a, "appcard_done", Some(&id))["outcome"], "cancelled");
        assert!(!pending_for_test(&id));
        drop_chat(&a);
    }

    #[test]
    fn a_new_turn_between_polls_cancels() {
        // the run ended and the next one began within one poll: the chat still reads as working, but it is
        // another turn, so the card closes and a press on it does nothing
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, _) = asking(&a, "claude");
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        set_turn_for_test(&a.id, Some(a.turn_started() + 5.0));
        assert_eq!(h.join().unwrap(), Answer::Cancelled);
        assert_eq!(wait_event(&a, "appcard_done", Some(&id))["outcome"], "cancelled");
        assert!(!answer(&a.id, &id, true), "a stale card cannot be allowed");
        set_turn_for_test(&a.id, None);
        drop_chat(&a);
    }

    #[test]
    fn a_run_end_wins_over_an_answer_in_the_same_poll() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, _) = asking(&a, "claude");
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        // both before the next poll: the turn changed, then the press arrived
        set_turn_for_test(&a.id, Some(a.turn_started() + 5.0));
        let _ = answer(&a.id, &id, true);
        assert_eq!(h.join().unwrap(), Answer::Cancelled);
        set_turn_for_test(&a.id, None);
        drop_chat(&a);
    }

    #[test]
    fn mcp_cancel_cancels() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let (h, flag) = asking(&a, "claude");
        let id = wait_event(&a, "appcard", None)["card"].as_str().unwrap().to_string();
        flag.store(true, Ordering::SeqCst);
        assert_eq!(h.join().unwrap(), Answer::Cancelled);
        assert_eq!(wait_event(&a, "appcard_done", Some(&id))["outcome"], "cancelled");
        drop_chat(&a);
    }

    #[test]
    fn timing_out_is_not_declining() {
        let a = test_chat("claude");
        a.set_running_for_test(true);
        let started = Instant::now();
        let (h, _) = asking(&a, "claude");
        assert_eq!(h.join().unwrap(), Answer::TimedOut);
        assert!(started.elapsed() >= wait_for("claude"));
        assert_eq!(wait_event(&a, "appcard_done", None)["outcome"], "timed_out");
        drop_chat(&a);
    }

    #[test]
    fn gemini_waits_less() {
        assert!(WAIT_GEMINI < WAIT);
        assert_eq!((WAIT, WAIT_GEMINI, POLL), (Duration::from_secs(600), Duration::from_secs(170), Duration::from_millis(500)));
        assert!(wait_for("gemini") < wait_for("claude"));
        let a = test_chat("gemini");
        a.set_running_for_test(true);
        let started = Instant::now();
        let (h, _) = asking(&a, "gemini");
        assert_eq!(h.join().unwrap(), Answer::TimedOut);
        assert!(started.elapsed() < wait_for("claude"), "closed at Gemini's shorter wait");
        drop_chat(&a);
    }

    #[test]
    fn failure_notes() {
        let d = failure_of(&Answer::Declined).unwrap();
        assert_eq!((d.code, d.message.as_str()), ("declined", "The user declined. Don't ask again in chat; say what's blocked and go on without it."));
        let c = failure_of(&Answer::Cancelled).unwrap();
        assert_eq!((c.code, c.message.as_str()), ("cancelled", "The card closed with the run. Ask again with a new clientRequestId only if it is still needed."));
        let t = failure_of(&Answer::TimedOut).unwrap();
        assert_eq!((t.code, t.message.as_str()), ("timed_out", "No answer in time. Don't ask in chat; ask again with a new clientRequestId only if it is still needed."));
        assert_eq!(failure_of(&Answer::Allowed), None);
    }
}
