//! A Bot's jobs on the user's other computers. A job there is a chat there (`lent` on that computer); here it is a job like
//! any other, whose chat has its computer in front (`<computer>~<chat>`). Everything goes by way of the user's server
//! (`chat_relay`), which every computer keeps in touch with, so neither has to reach the other.
//!
//! What a job there says of itself is fetched whole each time and is news when its `n` grew, so nothing is lost when either
//! computer slept. While that computer cannot be reached its job waits (`Far::asleep`): it is not stopped and not done.

use super::*;
use crate::bot_home;
use crate::chat_relay::{self, qualify, split_qualified};
use crate::paired::local_node_id;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Far {
    /// the computer's id, and what it is called
    pub machine: String,
    pub name: String,
    /// how much of what the job says of itself is known here
    pub heard: u64,
    /// Run counter on the worker. Zero for older peers.
    pub run: u64,
    pub unknown: bool,
    /// the branch its work is on
    pub branch: String,
    /// that computer cannot be reached now
    #[serde(skip)]
    pub asleep: bool,
    /// what it asks the user. (Never written down: whoever has a card's id can answer it.)
    #[serde(skip)]
    pub asks: Vec<(f64, Value)>,
    /// the end of its last reply
    #[serde(skip)]
    pub said: String,
    /// it is being sent there now
    #[serde(skip)]
    pub sending: bool,
    /// since when that computer says nothing of it (0: it does)
    #[serde(skip)]
    pub missing: f64,
}

/// How long a look at the server may wait for something new.
const LOOK: Duration = if cfg!(test) { millis(200) } else { secs(20) };
/// After this silence the worker needs to confirm ownership.
const LOST: f64 = if cfg!(test) { 0.3 } else { 90.0 };

pub(super) fn is_far(j: &Job) -> bool { j.far.is_some() }

// ------------------------------------------------------------------------------------------------- the user's computers

/// The user's other computers as the server knows them now: `{id, name, online, takes, projects}`.
fn computers() -> Result<Vec<Value>> { Ok(chat_relay::job_board("", Duration::ZERO)?.items("machines").cloned().collect()) }

/// For a Bot to see where it can start work: each computer's name, whether it is on and whether it has the project. (Looked
/// up at most every so often: it goes with every message of some Bots.)
pub(super) fn places(project: &str) -> Vec<Value> {
    static KNOWN: Mutex<Option<(Instant, Vec<Value>)>> = Mutex::new(None);
    const FRESH: Duration = if cfg!(test) { Duration::ZERO } else { secs(20) };
    let name = projects::name_of(folder(project));
    let servers = bot_home::servers();
    let mut known = lock(&KNOWN);
    if known.as_ref().is_none_or(|(at, _)| at.elapsed() >= FRESH) { *known = Some((Instant::now(), computers().unwrap_or_default())); }
    let all: Vec<&Value> = known.iter().flat_map(|(_, all)| all).filter(|m| m["takes"] == true).collect();
    if servers.is_empty() { return all.iter().map(|m| json!({"computer": m["name"], "on": m["online"], "hasProject": has_project(m, &name)})).collect(); }
    // (where a Bot's work may go, also while it is off; no other computer is offered)
    servers.iter().filter(|s| !s.here).map(|s| { let m = all.iter().find(|m| m.text("id") == s.id); json!({"computer": s.name, "on": s.online, "hasProject": m.map(|m| has_project(m, &name))}) }).collect()
}
fn has_project(m: &Value, name: &str) -> bool { m.items("projects").any(|p| p.text("name").trim().eq_ignore_ascii_case(name.trim())) }

/// The computer a new job is meant for, by its name or id; None for this one. With a Linux server linked it is that server,
/// whatever was asked for: an offline one gets the job when it is back, and this computer never does.
pub(super) fn computer(project: &str, asked: &str) -> Result<Option<Far>> {
    let asked = asked.trim();
    let servers = bot_home::servers();
    if !servers.is_empty() { return on_server(project, asked, &servers); }
    if asked.is_empty() || asked == local_node_id() || asked.eq_ignore_ascii_case(&chat_relay::local_machine_name()) { return Ok(None); }
    let all = computers()?;
    let Some(m) = all.iter().find(|m| m.text("id") == asked).or_else(|| all.iter().find(|m| m.text("name").eq_ignore_ascii_case(asked))) else {
        let names = all.iter().map(|m| m.text("name")).collect::<Vec<_>>().join(", ");
        bail!("There is no computer called \"{asked}\"{}", if names.is_empty() { " connected.".into() } else { format!(". It is one of: {names}.") });
    };
    if m["takes"] != true { bail!("fridae on {} is too old to take a job. The user has to update it there. Until then start the job here.", m.text("name")); }
    let name = projects::name_of(folder(project));
    if !has_project(m, &name) { bail!("There is no project called \"{name}\" on {}. The user has to add it there, or start the job here.", m.text("name")); }
    Ok(Some(Far { machine: m.text("id").into(), name: m.text("name").into(), asleep: m["online"] != true, ..Default::default() }))
}

fn on_server(project: &str, asked: &str, servers: &[bot_home::Server]) -> Result<Option<Far>> {
    let name = projects::name_of(folder(project));
    let all = if servers.iter().all(|s| s.here) { Vec::new() } else { computers().unwrap_or_default() };
    let known = |s: &bot_home::Server| all.iter().find(|m| m.text("id") == s.id);
    let s = if asked.is_empty() { bot_home::pick(servers, |s| known(s).map(|m| has_project(m, &name))).ok_or("There is no server.")? } else { bot_home::named(servers, asked)? };
    if s.here { return Ok(None); }
    if let Some(m) = known(s) {
        if s.online && m["takes"] != true { bail!("fridae on {} is too old to take a job. The user has to update it there.", s.name); }
        if !has_project(m, &name) { bail!("There is no project called \"{name}\" on {}, where every job runs. The user has to add it there first. Don't look for another way.", s.name); }
    }
    Ok(Some(Far { machine: s.id.clone(), name: s.name.clone(), asleep: !s.online || known(s).is_none_or(|m| m["online"] != true), ..Default::default() }))
}
/// Jobs that waited from before the server was linked, and have no chat yet, go there too.
pub(super) fn to_the_server(seat: &str) {
    if bot_home::away().is_none() { return; }
    let stays = |j: &Job| j.state == WAITING && j.far.is_none() && j.chat.is_empty() && j.into.is_empty() && j.own.is_empty();
    if !of_project(seat).is_some_and(|m| m.jobs.iter().any(stays)) { return; }
    let to = computer(seat, "");
    change(seat, |m| for j in m.jobs.iter_mut().filter(|j| stays(j)) {
        match &to { Ok(far) => j.far = far.clone(), Err(e) => (j.state, j.note, j.news) = (NEEDS.into(), clamp_chars(e, 300), true) }
    });
    if to.is_err() { wake(seat); } else { KICK.1.notify_all(); }
}

// ------------------------------------------------------------------------------------------------------ what goes there

/// What went wrong on the way (true: that computer or the server is not there now), which is tried again, or what that computer said to it.
fn tell(j: &Job, lead: &str, mut p: Value) -> Result<Value, (bool, String)> {
    let far = j.far.as_ref().ok_or((false, String::new()))?;
    if p["chat_id"].is_null() && let Some((_, c)) = split_qualified(&j.chat) { p["chat_id"] = json!(c); }
    chat_relay::job_command(&far.machine, p, lead).map_err(|(code, why)| (matches!(code.as_str(), "capability_denied" | "chat_not_found"), why))
}
fn plainly(e: (bool, String)) -> String { e.1 }

/// The job goes to its computer. It is a new chat there, or goes on in the one it is meant for.
pub(super) fn send_off(seat: &str, job: Job, lead: String) {
    let brief = job.message.clone() + &work_before(seat, &job);
    let l = agents::get(&lead);
    // (a service's Bot has no AI of its own to go by)
    let own = l.filter(|_| of_project(seat).is_some_and(|m| !m.bot_runs()));
    let like_model = own.as_ref().and_then(|a| a.model().or(a.last_ask().model));
    let into = split_qualified(&job.into).map(|(_, c)| c.to_string());
    let p = json!({"allowance": cost::Allowance::for_job(seat,&job), "action": "job", "job": job.id, "title": job.title, "message": brief, "chat_id": into, "project_name": projects::name_of(folder(seat)),
        "ai": job.ai, "model": job.model, "effort": job.effort, "account": job.account, "like": own.map(|a| a.ai()), "like_model": like_model});
    let got = tell(&job, &lead, p);
    let now = change(seat, |m| {
        let j = m.jobs.iter_mut().find(|j| j.id == job.id)?;
        let f = j.far.as_mut()?;
        f.sending = false;
        match &got {
            // (what it says of itself may have been here first)
            Ok(v) => if j.chat.is_empty() { j.chat = v.text("chatId").into(); j.into.clear(); },
            Err((true, _)) => if j.chat.is_empty() && j.state == WORKING { (j.state, f.asleep) = (WAITING.into(), true); },
            Err((false, why)) => if j.state == WORKING { (j.state, j.note, j.news) = (NEEDS.into(), clamp_chars(why, 300), true) },
        }
        Some(j.clone())
    }).flatten();
    // it was stopped or dropped while it was on its way, when there was no chat to stop yet
    if let Ok(v) = &got && now.as_ref().is_none_or(|j| j.state == STOPPED) {
        let sent = Job { chat: v.text("chatId").into(), ..job };
        let _ = stop(&sent, &lead);
        if now.is_none() { let_go(&sent, &lead); }
    }
    KICK.1.notify_all();
    if matches!(got, Err((false, _))) { wake(seat); pump(seat); }
}

pub(super) fn message(j: &Job, lead: &str, text: &str) -> Result {
    if j.chat.is_empty() { bail!("That job has no chat yet."); }
    let previous = j.far.as_ref().filter(|_| j.state == FAILED).map(|f| f.heard);
    tell(j, lead, json!({"action": "job_send", "message": text, "retry_after": previous})).map(|_| ()).map_err(plainly)
}
/// An answer to its question (`by`: the Bot's, else the user's own) or to its Allow card.
pub(super) fn answer(seat: &str, j: &Job, lead: &str, card: &str, mut p: Value) -> Result {
    if !j.far.iter().flat_map(|f| &f.asks).any(|(_, a)| a["card"] == card) { bail!("That is no longer asked."); }
    p["card"] = json!(card);
    tell(j, lead, p).map_err(plainly)?;
    // (gone from the page at once; that computer says so itself in a moment)
    change(seat, |m| if let Some(f) = m.jobs.iter_mut().find(|x| x.id == j.id).and_then(|x| x.far.as_mut()) { f.asks.retain(|(_, a)| a["card"] != card); });
    Ok(())
}
pub(super) fn stop(j: &Job, lead: &str) -> Result {
    let (Some(f), Some((_, chat))) = (&j.far, split_qualified(&j.chat)) else { return Ok(()) };
    chat_relay::interrupt_remote_chat(&f.machine, chat, lead).map(|_| ()).map_err(|(_, why)| why)
}
/// It is no job any more: that computer need not tell of it. (When it does not hear this, what it tells is not listened to.)
pub(super) fn let_go(j: &Job, lead: &str) {
    if !is_far(j) || j.chat.is_empty() { return; }
    let (j, lead) = (j.clone(), lead.to_string());
    thread::spawn(move || tell(&j, &lead, json!({"action": "job_over"})));
}
/// The whole of what its chat last said, read over there.
pub(super) fn last_reply(j: &Job) -> String {
    let Some(f) = &j.far else { return String::new() };
    let whole = split_qualified(&j.chat).and_then(|(m, c)| {
        let args = json!({"limit": 20, "maxCharsPerItem": 20_000}).as_object().cloned().unwrap_or_default();
        let v = chat_relay::read_remote_chat(m, c, &args).ok()?;
        v.items("items").filter(|i| i["type"] == "text").last().map(|i| i.text("text").to_string())
    });
    whole.nonempty().unwrap_or_else(|| f.said.clone())
}

// ------------------------------------------------------------------------------------------------- what comes from there

static KICK: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

pub(super) fn any() -> bool { read(|all| all.iter().any(|m| !m.off && m.jobs.iter().any(is_far))) }

/// Follows the jobs on other computers for as long as there are any.
pub(super) fn follow_all() {
    thread::spawn(|| {
        let (mut mark, mut failed, mut idle) = (String::new(), 0, 0);
        while !agents::shutting() {
            // (linked in the meantime)
            if bot_home::away().is_some() { for s in read(|all| all.iter().filter(|m| !m.off).map(Manager::seat).collect::<Vec<_>>()) { to_the_server(&s); } }
            if !any() {
                // (now and then for what another computer still thinks is a job here)
                if idle % 20 == 0 && let Ok(b) = chat_relay::job_board("", Duration::ZERO) { hear(&b); }
                idle += 1;
                mark.clear();
                drop(KICK.1.wait_for(lock(&KICK.0), secs(30)));
                continue;
            }
            idle = 1;
            match chat_relay::job_board(&mark, LOOK) {
                Ok(b) => { failed = 0; mark = b.text("mark").into(); hear(&b); }
                Err(_) => {
                    failed += 1;
                    // the server itself is out of reach: nothing is known of any of them
                    if failed == 3 { hear(&json!({"machines": []})); mark.clear(); }
                    sleep(secs(5));
                }
            }
        }
    });
}

/// What the server knows of the user's computers, and what those say of the jobs they were given.
pub(super) fn hear(board: &Value) {
    let machines: HashMap<&str, &Value> = board.items("machines").map(|m| (m.text("id"), m)).collect();
    let own = local_node_id();
    let mine: Vec<(String, String, Job)> = read(|all| all.iter().filter(|m| !m.off).flat_map(|m| m.jobs.iter().filter(|j| is_far(j)).map(|j| (m.seat(), m.chat.clone(), j.clone()))).collect());
    // (let go of while that computer was off, or its Bot is gone: it would keep the chat from ever working for another)
    let kept: HashSet<(String, String)> = read(|all| all.iter().flat_map(|m| m.jobs.iter().map(|j| (j.id.clone(), j.machine().to_string()))).collect());
    for m in machines.values().filter(|m| m["online"] == true) {
        for r in m.items("jobs").filter(|r| r.text("lead").starts_with(&format!("{own}~")) && !kept.contains(&(r.text("job").to_string(), m.text("id").to_string()))) {
            let far = Far { machine: m.text("id").into(), ..Default::default() };
            let lead = split_qualified(r.text("lead")).map_or("", |(_, c)| c);
            let_go(&Job { chat: qualify(m.text("id"), r.text("chat")), far: Some(far), ..Default::default() }, lead);
        }
    }
    let mut seats: Vec<String> = Vec::new();
    for (seat, lead, j) in mine {
        let Some(f) = j.far.as_ref() else { continue };
        let there = machines.get(f.machine.as_str());
        let on = there.is_some_and(|m| m["online"] == true);
        let says = there.and_then(|m| m.items("jobs").find(|r| r["job"] == j.id.as_str() && r.text("lead").starts_with(&format!("{own}~"))));
        let now = paths::now_secs();
        change(&seat, |m| if let Some(x) = m.jobs.iter_mut().find(|x| x.id == j.id) && let Some(f) = x.far.as_mut() {
            f.asleep = !on;
            if let Some(n) = there.and_then(|m| m.str("name")).nonempty() { f.name = n.into(); }
            if says.is_some() || !on || x.state != WORKING || f.sending { f.missing = 0.0; return; }
            // it was on its way when this app closed: sent again, that computer knows whether it has it
            if x.chat.is_empty() { x.state = WAITING.into(); return; }
            if f.missing == 0.0 { f.missing = now; }
            if now - f.missing > LOST { f.unknown = true; }
        });
        if let Some(r) = says { hear_one(&seat, &lead, &j, r); }
        if !seats.contains(&seat) { seats.push(seat); }
    }
    for s in seats { wake(&s); pump(&s); }
}

pub(super) fn hear_one(seat: &str, lead: &str, j: &Job, r: &Value) {
    let state = r.text("state");
    let Some(from) = j.far.as_ref().map(|f| f.machine.clone()) else { return };
    let (n, run) = (r.uint("n"), r.uint("run"));
    let chat = qualify(&from, r.text("chat"));
    if state == lent::GONE {
        drop_if(seat, &j.id, |x| x.chat == chat && x.far.as_ref().is_some_and(|f|
            f.machine == from && !f.sending && n > f.heard && run >= f.run));
        return;
    }
    if ![WORKING, NEEDS, DONE, STOPPED, FAILED].contains(&state) { return; }
    let now = paths::now_secs();
    let mut accepted = false;
    let late = change(seat, |m| {
        let Some(x) = m.jobs.iter_mut().find(|x| x.id == j.id) else { return false };
        let Some(f) = x.far.as_mut() else { return false };
        // (its chat just moved there, and `follow` is about to hear how it stands)
        if f.sending && !x.chat.is_empty() { return false; }
        let new = x.chat.is_empty();
        let was = f.heard;
        if f.machine != from || (!new && x.chat != chat) || n < was || run < f.run {
            x.attempts.late = Some(json!({"chat":chat,"n":n,"state":state,"report":clamp_chars(r.text("note"),300)}));
            return false;
        }
        f.unknown = false;
        if new { x.chat = qualify(&from, r.text("chat")); x.into.clear(); f.sending = false; }
        f.branch = r.text("branch").into();
        f.said = r.text("said").into();
        // (the Bot has its moment from when it could first know of a question: the clocks of two computers differ)
        f.asks = r.items("asks").map(|a| (f.asks.iter().find(|(_, o)| o["card"] == a["card"]).map_or(now, |(at, _)| *at), a.clone())).collect();
        if n == was { return false; }
        accepted = true;
        let restarted = run > f.run && f.run != 0;
        f.run = run;
        f.heard = n;
        // it was stopped before anybody here knew that it had got there
        if new && x.state == STOPPED { return true; }
        if restarted && x.state == WORKING && r["verification"]["state"] == "repairing" {
            x.state = FAILED.into();
            x.note = clamp_chars(r.text("note"), 300);
        }
        let (id, title, stood) = (x.id.clone(), x.title.clone(), x.state.clone());
        for d in r.items("decisions").take(20) {
            if let Ok(entry) = serde_json::from_value::<Decision>(d.clone())
                && !entry.card.is_empty() && matches!(entry.state.as_str(), "answered" | "skipped") {
                decided(m, &id, entry);
            }
        }
        for w in r.items("wrote").filter(|w| w[0].as_u64().is_some_and(|at| at > was)) { m.events_of_words(&id, &title, w[1].as_str().unwrap_or("")); }
        let you = r.uint("you") > was;
        if you || state == WORKING || restarted { m.began(&id, you); }
        if let Some(x) = m.jobs.iter_mut().find(|x| x.id == id) {
            cost::remote(&mut m.costs, x, &r["cost"]);
            if let Ok(start) = serde_json::from_value(r["start"].clone()) { x.attempts.start = start; }
            x.proof = serde_json::from_value(r["verification"].clone()).ok();
            if state == WORKING && x.proof.is_some() { x.note = clamp_chars(r.text("note"), 300); }
        }
        if state == WORKING { return false; }
        let (why, closed) = (clamp_chars(r.text("note"), 300), r["closed"] == true);
        let news = r.uint("end") > was && !closed;
        if news { m.ended(&id, state, why.clone()); }
        let Some(x) = m.jobs.iter_mut().find(|x| x.id == id) else { return false };
        // (its work was cut off there: nobody stopped it)
        if news && state == STOPPED && stood != STOPPED { x.news = true; }
        // what the user did there themselves is no news to anybody
        if !news && x.state != state { (x.state, x.note, x.checked, x.news, x.told) = (state.into(), why, false, false, false); }
        if closed { (x.checked, x.news) = (true, false); }
        false
    });
    if late == Some(true) && state == WORKING && let Some(x) = of_project(seat).and_then(|m| m.jobs.into_iter().find(|x| x.id == j.id)) {
        let lead = lead.to_string();
        thread::spawn(move || stop(&x, &lead));
        return;
    }
    if accepted && state == DONE { let _ = combined::start(seat, &j.id, "", true); }
    // it went on to yet another computer, or came here
    if accepted && let Some((to, chat)) = split_qualified(r.text("moved")) && let Some(job) = of_project(seat).and_then(|m| m.jobs.into_iter().find(|x| x.id == j.id)) {
        let_go(&job, lead);
        follow(seat, &job, to, chat);
    }
}

/// A job's chat went on to another computer: the job goes with it, and what comes of it is heard from there. Nothing is said
/// in it. (`machine` may be this one: then it is a job like any other again.)
pub(super) fn follow(seat: &str, job: &Job, machine: &str, chat: &str) {
    if machine == local_node_id() {
        let stood = agents::get(chat).map(|a| stands(&a));
        change(seat, |m| if let Some(j) = m.jobs.iter_mut().find(|j| j.id == job.id) {
            (j.far, j.chat) = (None, chat.into());
            // (an end it told of before it left stays as it was told)
            if j.state == WORKING && let Some((s, why)) = stood && s != WORKING { (j.state, j.note, j.news) = (s.into(), why, true); }
        });
        wake(seat);
        return;
    }
    let name = chat_relay::name_of(machine);
    let lead = change(seat, |m| {
        let lead = m.chat.clone();
        if let Some(j) = m.jobs.iter_mut().find(|j| j.id == job.id) { (j.chat, j.far) = (qualify(machine, chat), Some(Far { machine: machine.into(), name, sending: true, ..Default::default() })); }
        lead
    });
    let (Some(lead), Some(job)) = (lead, of_project(seat).and_then(|m| m.jobs.into_iter().find(|j| j.id == job.id))) else { return };
    let (seat, chat) = (seat.to_string(), chat.to_string());
    let go = move || {
        let mut got = Err((true, String::new()));
        // (it may be the first thing that computer hears after a while)
        for _ in 0..if cfg!(test) { 1 } else { 6 } {
            // (a server or a computer that cannot tell of it later on: better said now than waited for)
            got = match chat_relay::job_board("", Duration::ZERO) {
                Err(e) => Err((true, e)),
                Ok(b) if b.items("machines").any(|m| m.text("id") == job.machine() && m["takes"] != true) => Err((false, "fridae there is too old for that.".into())),
                Ok(_) => tell(&job, &lead, json!({"action": "job", "job": job.id, "chat_id": chat, "title": job.title})),
            };
            if !matches!(got, Err((true, _))) { break; }
            sleep(secs(10));
        }
        change(&seat, |m| if let Some(j) = m.jobs.iter_mut().find(|j| j.id == job.id) && let Some(f) = j.far.as_mut() {
            f.sending = false;
            match &got {
                Ok(v) => {
                    f.heard = v.uint("n");
                    if v["state"] == WORKING && j.state != WORKING { (j.state, j.note, j.checked, j.at) = (WORKING.into(), String::new(), false, paths::now_secs()); }
                    else if v["state"] != WORKING && j.state == WORKING { (j.state, j.note, j.news) = (v.text("state").into(), clamp_chars(v.text("note"), 300), true); }
                }
                Err((_, why)) => if j.state != DONE { (j.state, j.note, j.news) = (STOPPED.into(), clamp_chars(&format!("Its chat went on to {}, and is not followed there. {why}", f.name), 300), true); },
            }
        });
        KICK.1.notify_all();
        wake(&seat);
        pump(&seat);
    };
    if cfg!(test) { go() } else { thread::spawn(go); }
}
