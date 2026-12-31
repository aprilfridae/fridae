//! Where the user's Bots live and work. With a Linux server linked that is the server and nowhere else: Bots are made there,
//! and what they hand out runs there, also while it can't be reached (then it waits). Without one, or with only the user's
//! other desktops linked, everything stays on this computer as it was.
//!
//! What a linked computer is it says itself (its hello, or its status from before that), and it is kept with the pairing: a
//! server that is off for the night is still the server.
use crate::prelude::*;
use crate::{paired, remote_client};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Server { pub id: String, pub name: String, pub online: bool, /** it is this computer */ pub here: bool }

#[cfg(test)]
pub(crate) static FOR_TEST: Mutex<Vec<Server>> = Mutex::new(Vec::new());

/// The user's Linux servers that this computer knows, itself first when it is one. Empty: there is no rule about where.
pub(crate) fn servers() -> Vec<Server> {
    #[cfg(test)]
    { lock(&FOR_TEST).clone() }
    #[cfg(not(test))]
    {
        let own = crate::web_ui::ENABLED_ON_THIS_BUILD.then(|| Server { id: paired::local_node_id(), name: crate::chat_relay::local_machine_name(), online: true, here: true });
        own.into_iter().chain(remote_client::book().servers()).collect()
    }
}
/// The servers when Bots do not belong on this computer.
pub(crate) fn away() -> Option<Vec<Server>> { Some(servers()).filter(|all| !all.is_empty() && !all.iter().any(|s| s.here)) }
pub(crate) fn names(all: &[Server]) -> String { all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" or ") }
fn unreachable(name: &str) -> String { format!("Your Linux server \"{name}\" can't be reached now. Bots live there and not on this computer, so try again when it is back.") }

/// Of several the one to use: this computer when it is one, then one that is on and has the project, one that has it, one that is off
/// and of which that isn't known, and last one that is known not to have it. `has`: whether a server has the project, None when it can't be told.
pub(crate) fn pick(all: &[Server], has: impl Fn(&Server) -> Option<bool>) -> Option<&Server> {
    all.iter().min_by_key(|s| match (s.here, s.online, has(s)) { (true, ..) => 0, (_, true, Some(true)) => 1, (_, false, Some(true)) => 2, (_, _, None) => 3, _ => 4 })
}

/// A Bot is not made on this computer while there is a server for it.
pub(crate) fn may_live_here() -> Result {
    match away() { Some(all) => bail!("Bots live on your Linux server ({}), and none is made on this computer. Make it there, from the Bots page.", names(&all)), None => Ok(()) }
}

/// How a server is asked something: its id, the address, and what is sent (None: it is only read).
type Call<'a> = &'a dyn Fn(&str, &str, Option<&Value>) -> Option<Value>;
fn call(id: &str, path: &str, body: Option<&Value>) -> Option<Value> { match body { Some(b) => paired::remote_post(id, path, b), None => paired::remote_get(id, path) } }

/// The page asked this computer for a new Bot of `project`. With a server linked it is made there, for the project of the same
/// name, and the answer says where (`machine`). None: it is made here.
pub(crate) fn make(project: &str, body: &Value) -> Option<Value> { away().map(|all| make_on(&all, &crate::projects::name_of(project), body, &call)) }
fn make_on(all: &[Server], name: &str, body: &Value, call: Call) -> Value {
    let paths: Vec<(String, Option<Option<String>>)> = all.iter().map(|s| (s.id.clone(), s.online.then(|| call(&s.id, "/api/projects", None)).flatten().map(|v|
        v.items("projects").find(|p| p["machine"].is_null() && p.text("name").trim().eq_ignore_ascii_case(name.trim())).map(|p| p.text("path").to_string())))).collect();
    let known = |s: &Server| paths.iter().find(|p| p.0 == s.id).and_then(|p| p.1.clone());
    let Some(s) = pick(all, |s| known(s).map(|p| p.is_some())) else { return err_json("There is no server.") };
    let no = |why: String, more: Value| { let mut v = err_json(why); v["server"] = json!({"id": s.id, "name": s.name}); if let Some(o) = more.as_object() { for (k, x) in o { v[k] = x.clone(); } } v };
    match known(s) {
        None => no(unreachable(&s.name), json!({"offline": true})),
        Some(None) => no(format!("There is no project called \"{name}\" on {} yet. Bots live on that server, so the project has to be there first.", s.name), json!({"needs_project": true})),
        Some(Some(path)) => {
            let mut b = body.clone();
            b["project"] = json!(path);
            match call(&s.id, "/api/manager", Some(&b)) { Some(mut v) => { v["machine"] = json!(s.id); v } None => no(unreachable(&s.name), json!({"offline": true})) }
        }
    }
}

/// The master Bot is the server's. None: it is this computer's.
pub(crate) fn master(body: &Value) -> Option<Value> { away().map(|all| master_on(&all, body, &call)) }
fn master_on(all: &[Server], body: &Value, call: Call) -> Value {
    let Some(s) = pick(all, |s| s.online.then_some(true)) else { return err_json("There is no server.") };
    match s.online.then(|| call(&s.id, "/api/master", Some(body))).flatten() { Some(mut v) => { v["machine"] = json!(s.id); v } None => err_json(unreachable(&s.name)) }
}

/// Where a chat that a Bot starts beside its jobs goes: None for this computer, else the server's id.
pub(crate) fn for_chat(asked: &str) -> Result<Option<String>> {
    let all = servers();
    let asked = asked.trim();
    if all.is_empty() { return Ok(Some(asked.to_string()).nonempty()); }
    if asked.is_empty() { return Ok(pick(&all, |s| s.online.then_some(true)).filter(|s| !s.here).map(|s| s.id.clone())); }
    named(&all, asked).map(|s| (!s.here).then(|| s.id.clone()))
}
/// The server a Bot named. Any other computer is refused, also this one.
pub(crate) fn named<'a>(all: &'a [Server], asked: &str) -> Result<&'a Server> {
    all.iter().find(|s| s.id == asked).or_else(|| all.iter().find(|s| s.name.eq_ignore_ascii_case(asked)))
        .ok_or_else(|| format!("What a Bot hands out runs only on the user's Linux server ({}), not on \"{asked}\". Leave `machine` out. If the work can't be done there, say so to the user.", names(all)))
}

/// What a Bot is told of where its jobs run.
pub(crate) fn told() -> String {
    let all = servers();
    let (others, own): (Vec<&Server>, Vec<&Server>) = all.iter().partition(|s| !s.here);
    let several = if others.len() + own.len() > 1 { format!(" There are several ({}): `machine` picks one by its name, and without it fridae picks one that has the project.", names(&all)) } else { String::new() };
    match (own.first(), others.first()) {
        (Some(_), _) => format!("- Every job runs here, on the user's Linux server. Leave `machine` out.{several} Their other computers get no work from you, and\n  fridae refuses it: when something can only be done on one of them, say so and leave it to the user."),
        (None, Some(s)) => format!("- The user has a Linux server linked ({}), and every job of yours runs there, never on this computer. Leave `machine` out.{several}\n  A job there reports to you as any other does. While the server can't be reached the job waits and goes on by itself once it is back:\n  say so once, and don't look for another way. The project has to be on the server under the same name{}.", names(&all), if s.online { "" } else { ", which can't be checked while it is off" }),
        _ => "- A job can run on another of the user's computers: action start with `machine`, a name from overview's `otherComputers`.\n  Only when the work needs that one (its system, its files, its hardware) or the user asks; else it runs here. It reports to\n  you as any other job does. When that computer is off, the job waits and goes on by itself once it is back: say so once,\n  and don't start it again elsewhere unless the user wants that. To move a chat that has begun use `chat_handoff`.".into(),
    }
}

#[cfg(test)]
#[path = "bot_home_tests.rs"]
pub(crate) mod tests;
