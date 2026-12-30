//! Chats here that do a job for a Bot on another of the user's computers. This computer keeps who each works for and how it
//! stands, and `reports` goes to the server with everything else that is streamed there (`chat_relay`); the Bot's computer
//! fetches it (`away`). Nothing is lost while either sleeps: what is told is how things stand, not each thing that happened,
//! and `n` says whether it is news. Kept in `private_dir()/lent-jobs.json` (0600).

use super::*;
use crate::app_mcp::card;
use crate::chat_relay::split_qualified;

const FILE: &str = "lent-jobs.json";
/// Past this the oldest go that are over.
const MOST: usize = 60;
/// The user's own words to such a chat, for its Bot to hear.
const MOST_WROTE: usize = 5;
/// The end of a reply that goes along: what a report to a Bot quotes.
pub(super) const TAIL: usize = 1500;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Lent {
    pub bill: cost::Bill,
    pub allowance: cost::Allowance,
    pub start: attempts::StartPoint,
    pub run: u64,
    pub retried: u64,
    /// the Bot's chat, with its computer: `<computer>~<chat>`
    pub lead: String,
    /// the job's id there
    pub job: String,
    pub chat: String,
    pub state: String,
    pub proof: Option<verify::Proof>,
    pub repairs: repair::Repairs,
    pub note: String,
    /// when it last changed (ms); it only grows, so whoever reads it knows what they have heard already
    pub n: u64,
    pub decisions: Vec<Decision>,
    /// the same for the last turn on the user's own message
    pub you: u64,
    /// and for the last end that its Bot has to hear of. (Not one that the user brought about: they know.)
    pub end: u64,
    /// the user closed its chat: it is over, and nobody has to look at it
    pub closed: bool,
    pub wrote: Vec<(u64, String)>,
    /// where the chat went on, `<computer>~<chat>`, when it was moved again
    pub moved: String,
}
impl Lent {
    fn from(&self) -> &str { split_qualified(&self.lead).map_or("", |(m, _)| m) }
}
/// The chat is gone for good: the Bot's computer takes the job off its list.
pub(super) const GONE: &str = "gone";

static STORE: Mutex<Option<Vec<Lent>>> = Mutex::new(None);
fn file() -> PathBuf { paths::private_dir().join(FILE) }
fn load() -> Vec<Lent> {
    let v: Value = crate::store_util::read_json_or_default(&file());
    v.as_array().into_iter().flatten().filter_map(from_json_lenient::<Lent>).filter(|l| !l.lead.is_empty() && !l.chat.is_empty()).collect()
}
fn with<R>(f: impl FnOnce(&mut Vec<Lent>) -> R) -> R {
    let mut all = lock(&STORE);
    let list = all.get_or_insert_with(load);
    let was = list.clone();
    let out = f(list);
    if *list != was {
        while list.len() > MOST { let Some(i) = list.iter().position(|l| l.state != WORKING) else { break }; list.remove(i); }
        if let Err(e) = crate::task_queue::write_private_json_700(&file(), &*list) { eprintln!("[manager] could not save the jobs of other computers: {e}"); }
        drop(all);
        crate::chat_relay::jobs_changed();
    }
    out
}
fn find(fits: impl Fn(&Lent) -> bool) -> Option<Lent> { lock(&STORE).get_or_insert_with(load).iter().find(|l| fits(l)).cloned() }
/// Scope a borrowed job to its remote owner.
pub(super) fn for_notes(chat: &str) -> Option<Lent> { find(|l| l.chat == chat && l.state != GONE) }
pub(super) fn notes_id(chat: &str) -> Option<String> { for_notes(chat).map(|l| format!("{}/{}", l.lead, l.job)) }

/// Whether a chat works for a Bot on another computer.
pub(super) fn is(chat: &str) -> bool { !chat.is_empty() && find(|l| l.chat == chat).is_some() }

pub(super) fn proof(chat: &str) -> Option<verify::Proof> { find(|l| l.chat == chat)?.proof }

pub(super) fn record(chat: &str, p: &verify::Proof, begin: bool) -> bool {
    let mut changed = false;
    note(chat, |l| {
        if l.closed || l.state == STOPPED || (!begin && l.proof.as_ref().is_none_or(|x| x.ticket != p.ticket)) { return; }
        let (state, why) = verify::outcome(p);
        l.repairs.reset_if_green(p);
        l.proof = Some(p.clone());
        l.state = state.into();
        l.note = why;
        if state != WORKING { l.end = next(l.n); }
        changed = true;
    });
    changed
}

pub(super) fn keeps_tree(chat: &str) -> bool {
    find(|l| l.chat == chat && l.moved.is_empty() && !matches!(l.state.as_str(), DONE | GONE)).is_some()
}
pub(super) fn working(chat: &str) -> bool { find(|l| l.chat == chat && l.state == WORKING).is_some() }

fn next(n: u64) -> u64 { crate::memory::now_ms().max(n + 1) }
/// What a chat does is noted, when it is such a one.
fn note(chat: &str, f: impl FnOnce(&mut Lent)) -> bool {
    if !is(chat) { return false; }
    with(|all| if let Some(l) = all.iter_mut().find(|l| l.chat == chat) {
        let was = l.clone();
        f(l);
        if *l != was { l.n = next(was.n); }
    });
    true
}

pub(super) fn charge(chat: &str, t: &cost::Total) -> bool {
    note(chat, |l| l.bill.charge(t))
}

pub(super) fn workspace_ready(chat: &str, start: attempts::StartPoint) {
    note(chat, |l| if l.start.head.is_empty() && l.state == WORKING { l.start = start; });
}

pub(super) fn began(chat: &str, you: bool) -> bool {
    note(chat, |l| {
        if l.state != WORKING || l.bill.starts == 0 { l.bill.begin(); }
        if l.run == 0 || l.state != WORKING { l.run = next(l.n); l.start = attempts::StartPoint::default(); }
        l.proof = None; l.state = WORKING.into(); l.note.clear(); l.closed = false; if you { l.you = next(l.n); } })
}
/// `tell`: its Bot has to hear of it.
pub(super) fn over(chat: &str, state: &str, why: String, tell: bool) -> bool { note(chat, |l| { (l.state, l.note) = (state.into(), why); if tell { l.end = next(l.n); } }) }
/// It waits for its own computer's Bot, whose answer starts it again: it goes on.
pub(super) fn rests(chat: &str) -> bool { note(chat, |l| l.note = "Waiting for the Bot".into()) }
pub(super) fn closed(chat: &str) -> bool {
    note(chat, |l| match l.state.as_str() {
        _ if l.closed => {}
        WORKING => (l.state, l.note) = (STOPPED.into(), "Its chat was closed.".into()),
        _ => (l.state, l.closed) = (DONE.into(), true),
    })
}
pub(super) fn deleted(chat: &str) -> bool { over(chat, GONE, String::new(), false) }
pub(super) fn wrote(chat: &str, text: &str) -> bool {
    note(chat, |l| { l.wrote.push((next(l.n), text.into())); while l.wrote.len() > MOST_WROTE { l.wrote.remove(0); } })
}
/// It went on to another computer (`to`, when that is known): its Bot follows it there.
pub(super) fn moved(chat: &str, to: Option<&str>) -> bool {
    note(chat, |l| match to { Some(t) => l.moved = t.into(), None => (l.state, l.note, l.end) = (STOPPED.into(), "Its chat went on to another computer.".into(), next(l.n)) })
}
/// The user gives it to somebody else: it works for that Bot no more, which hears nothing of it from now on.
pub(super) fn let_loose(chat: &str) { if is(chat) { with(|all| all.retain(|l| l.chat != chat)); } }
pub(super) fn asks_changed(chat: &str) { if is(chat) { crate::chat_relay::jobs_changed(); } }

/// Work that was cut off while the app was closed.
pub(super) fn catch_up() {
    let working: Vec<String> = lock(&STORE).get_or_insert_with(load).iter().filter(|l| l.state == WORKING && l.proof.as_ref().is_none_or(|p| p.state != "ci")).map(|l| l.chat.clone()).collect();
    for c in working { if !bots::waits(&c) && !agents::get(&c).is_some_and(|a| a.is_working()) { over(&c, STOPPED, "It ended while fridae was closed there.".into(), true); } }
}

/// How all of them stand, for the Bots' computers.
pub(crate) fn reports() -> Vec<Value> {
    let all = lock(&STORE).get_or_insert_with(load).clone();
    all.into_iter().map(|l| {
        let said = if l.state == WORKING { String::new() } else { agents::get(&l.chat).map(|a| a.last_reply()).unwrap_or_default() };
        let branch = agents::tree_of(&l.chat).filter(|t| !t.is_jj()).map(|t| t.branch).unwrap_or_default();
        let mut v = json!({"lead": l.lead, "job": l.job, "chat": l.chat, "state": l.state, "note": l.note, "n": l.n, "you": l.you, "end": l.end, "closed": l.closed, "wrote": l.wrote, "moved": l.moved,
            "decisions": l.decisions,
            "cost": l.bill, "run": l.run, "start": l.start, "verification": l.proof, "said": tail(&said), "branch": branch, "asks": asks_in(&l.chat).into_iter().map(|(a, _)| a).collect::<Vec<_>>()});
        crate::app_mcp::keys::global().redact_value(&mut v);
        v
    }).collect()
}
pub(super) fn tail(said: &str) -> String {
    let said = said.trim();
    said.chars().skip(said.chars().count().saturating_sub(TAIL)).collect()
}

type Refused = (String, String);
fn no(why: impl Into<String>) -> Refused { ("job_refused".into(), why.into()) }

/// What a Bot's computer asks of this one: a new job, or something about one it gave. Never about a chat it did not.
pub(crate) fn command(p: &Value) -> Result<Value, Refused> {
    let lead = p.text("from_chat");
    let Some((from, _)) = split_qualified(lead) else { return Err(no("Which computer asks?")) };
    if p.text("action") == "job" { return take(p, lead, from); }
    let chat = paths::base_name(p.text("chat_id"));
    let mine = find(|l| l.chat == chat && l.from() == from).ok_or_else(|| no("That chat does no job for that computer."))?;
    if p.text("action") == "job_over" { with(|all| all.retain(|l| *l != mine)); return Ok(json!({"chatId": chat})); }
    let a = agents::get(&chat).or_else(|| agents::open_chat(&chat)).ok_or_else(|| no("That job's chat is gone."))?;
    match p.text("action") {
        "job_send" => {
            let text = p.str("message").nonblank().ok_or_else(|| no("Pass a message."))?;
            let previous = p.uint("retry_after");
            if previous != 0 {
                // Reserve the failed report before dispatch, even if the sender loses our reply.
                let sent = with(|all| {
                    let l = all.iter_mut().find(|l| l.chat == chat && l.lead == lead && l.moved.is_empty())?;
                    if l.retried == previous { return Some(true); }
                    if l.state != FAILED || l.n != previous { return None; }
                    l.retried = previous;
                    Some(false)
                });
                match sent {
                    Some(true) => return Ok(json!({"chatId": chat})),
                    None => return Err(no("The worker has changed. Read its current report.")),
                    _ => {}
                }
            }
            let own = a.last_ask();
            say(a.clone(), clamp_chars(text, 120_000), Ask { full: true, autopilot: true, model: own.model, effort: own.effort, from: Sender::Chat(lead.into()), ..Default::default() });
        }
        "job_answer" => {
            let body = json!({"card": p["card"], "choice": p["choice"], "text": p["text"], "skip": p["skip"]});
            match p.str("by").nonempty() {
                Some(bot) => { crate::app_mcp::tools::ask::answer_as_bot(&a, &body, bot, lead).map_err(no)?; }
                None => { let mut body = body; body["chat"] = json!(chat); let v = crate::app_mcp::tools::ask::answer(&body); if v["ok"] != true { return Err(no(v.str("error").unwrap_or("That did not work."))); } }
            }
        }
        "job_allow" => if !card::answer(&chat, p.text("card"), p["allow"] == true) { return Err(no("That is no longer asked.")); },
        "job_secret" => card::give(&chat, p.text("card"), &p["values"]).map_err(no)?,
        _ => return Err(no("Unknown job command. The app on that computer may need an update.")),
    }
    Ok(json!({"chatId": chat, "title": a.name()}))
}

/// A new job: in a chat of its own in the project of that name, or in one that is here (`chat_id`; without a message it only
/// changes hands). Asked twice, because an answer got lost, it is still one job.
fn take(p: &Value, lead: &str, from: &str) -> Result<Value, Refused> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let job = p.str("job").nonempty().ok_or_else(|| no("Which job?"))?;
    let answer = |l: &Lent| json!({"chatId": l.chat, "title": agents::get(&l.chat).map(|a| a.name()), "state": l.state, "note": l.note, "n": l.n});
    if let Some(l) = find(|l| l.job == job && l.from() == from && l.state != GONE && l.moved.is_empty()) { return Ok(answer(&l)); }
    let message = p.str("message").nonblank();
    let into = paths::base_name(p.text("chat_id"));
    let a = if into.is_empty() {
        let project = crate::chat_relay::project_here(p).ok_or_else(|| no(format!("There is no project called \"{}\" on {}.", p.text("project_name"), crate::chat_relay::local_machine_name())))?;
        let s = |k: &str| p.str(k).nonempty().owned();
        let there = |ai: &str| cfg!(test) || paths::find_ai(ai).is_some();
        // what the Bot named is meant; what it only runs on itself is a hint, for when that is here too
        let (ai, model) = match (s("ai"), s("like")) {
            (Some(ai), _) if !paths::AIS.contains(&ai.as_str()) || !there(&ai) => return Err(no(format!("{ai} is not set up on {}.", crate::chat_relay::local_machine_name()))),
            (Some(ai), _) => (Some(ai), s("model")),
            (None, Some(ai)) if paths::AIS.contains(&ai.as_str()) && there(&ai) && !crate::signin::known_out(&ai) => (Some(ai), s("model").or(s("like_model"))),
            _ => match strongest() { Some((ai, model)) => (Some(ai.to_string()), s("model").or(model)), None => (None, s("model")) },
        };
        chat_for(&project, p.str("title").nonblank().unwrap_or("Job"), ai.as_deref(), model.as_deref(), s("effort").as_deref(), s("account").as_deref()).map_err(no)?
    } else {
        let a = agents::get(&into).or_else(|| agents::open_chat(&into)).ok_or_else(|| no("There is no chat with that id there."))?;
        if !a.is_ordinary() || is_manager(&into) || bots::home_of(&into).is_some() || leader_of(&into).is_some() || find(|l| l.chat == into && l.state != GONE && l.moved.is_empty()).is_some() {
            return Err(no("That chat is not one that can take work."));
        }
        a
    };
    let (state, note) = if message.is_some() { (WORKING, String::new()) } else { stands(&a) };
    let l = Lent { allowance:serde_json::from_value(p["allowance"].clone()).unwrap_or_default(), lead: lead.into(), job: job.into(), chat: a.id.clone(), state: state.into(), note, n: next(0), ..Default::default() };
    with(|all| { all.retain(|x| x.chat != l.chat); all.push(l.clone()); });
    if let Some(m) = message {
        let had = if into.is_empty() { Ask::default() } else { a.last_ask() };
        let ask = Ask { full: true, autopilot: true, model: p.str("model").nonempty().owned().or(had.model), effort: p.str("effort").nonempty().owned().or(had.effort), from: Sender::Chat(lead.into()), ..Default::default() };
        say(a, clamp_chars(m, 130_000), ask);
    }
    Ok(answer(&l))
}

#[cfg(test)]
pub(super) fn all_for_test() -> Vec<Lent> { lock(&STORE).get_or_insert_with(load).clone() }
/// As after a restart: what is known is what was written down.
#[cfg(test)]
pub(super) fn restart_for_test() { *lock(&STORE) = None; }
#[cfg(test)]
pub(super) fn forget_for_test() { with(Vec::clear); }

pub(super) fn decision(chat: &str, entry: Decision) {
    note(chat, |l| remember_decision(&mut l.decisions, entry));
}

pub(super) fn reserve_repair(chat: &str, old: &verify::Proof, failed: &verify::Proof) -> Result<Option<(String,usize)>> {
    let mut reserved = Ok(None);
    note(chat, |l| {
        if l.closed || !l.moved.is_empty() || !matches!(l.state.as_str(), WORKING | DONE) { return; }
        if let Some(why) = l.allowance.hold(&l.bill) { reserved = Err(why); return; }
        reserved = repair::claim(&mut l.proof, &mut l.repairs, old, failed).map(|n| n.map(|n| {
            l.bill.begin();
            l.run = next(l.n);
            l.start = attempts::StartPoint::default();
            l.note = l.proof.as_ref().unwrap().result.clone();
            l.state = WORKING.into();
            (l.lead.clone(), n)
        }));
    });
    reserved
}
