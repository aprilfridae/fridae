//! Deleting a project, on every computer it is on. The page asks this computer's app once (`api`); that deletes the
//! copy here (`agents::delete_project`) and asks each paired computer for its own. One that cannot be asked now is asked
//! when it is there again: what waits is kept in `private_dir()/project-deletes.json`, and the page leaves it out of its
//! lists meanwhile (`leaving`).

use serde::{Deserialize, Serialize};

use crate::prelude::*;
use crate::remote_client::{self, Book};
use crate::store_util::from_json_lenient;

const FILE: &str = "project-deletes.json";
/// How long a computer may take. One that is slower is asked again: what is gone by then is no error.
const WAIT: Duration = secs(if cfg!(test) { 5 } else { 120 });
const LOOK: Duration = secs(if cfg!(test) { 5 } else { 20 });
const MOST_BACK: u64 = 32 * 1024 * 1024;

/// A copy of a project on another computer that is still to be deleted there.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Wait {
    machine: String,
    path: String,
    name: String,
    at: f64,
}
impl Wait { fn is(&self, machine: &str, path: &str) -> bool { self.machine == machine && projects::same(&self.path, path) } }

/// How long a computer that is away is waited for.
const GIVE_UP: f64 = 14.0 * 86_400.0;
static WAITS: Mutex<Option<Vec<Wait>>> = Mutex::new(None);
fn file() -> PathBuf { paths::private_dir().join(FILE) }
fn load() -> Vec<Wait> { read_json(file()).and_then(|v| v.as_array().map(|l| l.iter().filter_map(from_json_lenient::<Wait>).filter(|w| !w.machine.is_empty() && !w.path.is_empty()).collect())).unwrap_or_default() }
fn change(f: impl FnOnce(&mut Vec<Wait>)) {
    let mut held = lock(&WAITS);
    let list = held.get_or_insert_with(load);
    let was = list.clone();
    f(list);
    if *list != was && let Err(e) = crate::task_queue::write_private_json_700(&file(), &*list) { eprintln!("[projects] could not save what is to be deleted: {e}"); }
}
fn waits() -> Vec<Wait> { lock(&WAITS).get_or_insert_with(load).clone() }
/// What the page is not to show any more.
pub fn leaving() -> Value { waits().iter().map(|w| json!({"machine": w.machine, "path": w.path})).collect() }

/// The copy on this computer: `POST /api/project {action: "delete", path}`, from the page here or a paired computer.
pub fn here(path: &str) -> Value {
    let files = agents::delete_project(path);
    json!({"ok": true, "files": files.word(), "said": files.said()})
}

/// How it went on another computer.
#[derive(Debug, PartialEq)]
enum There {
    /// deleted, or it was not there any more; with what the user should know of its files
    Gone(String),
    /// it cannot be deleted now, and why
    Later(&'static str),
}
const AWAY: &str = "when that computer is back";
const AT_WORK: &str = "when its chat there is finished";

fn ask(book: &Book, machine: &str, method: &str, target: &str, body: &Value, wait: Duration) -> (u16, Value) {
    let bytes = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
    let a = remote_client::forward_within(book, machine, method, target, &[("Content-Type".into(), "application/json".into())], &bytes, wait);
    let mut text = Vec::new();
    let whole = a.body.take(MOST_BACK).read_to_end(&mut text).is_ok();
    (if whole { a.status } else { 502 }, serde_json::from_slice(&text).unwrap_or(Value::Null))
}

fn there(book: &Book, machine: &str, path: &str) -> There {
    let delete = |trash: bool| ask(book, machine, "POST", "/api/project", &json!({"action": "delete", "path": path, "trash": trash}), WAIT);
    match delete(true) {
        // nobody can be asked: that computer is no longer paired with this one, and its projects are off the list
        (404, _) if book.there(machine).is_none() => There::Gone(String::new()),
        (200, r) if r["ok"] == true => {
            if r["files"].is_null() { old_chats(book, machine, path); }
            // (only what the user would not expect is said of a computer they are not at)
            There::Gone(if r["files"] == "stay" { r.text("said").to_string() } else { String::new() })
        }
        // an older Fridae, which refuses where this one goes on
        (200, r) => match r.text("error") {
            e if e.contains("not one of your projects") => There::Gone(String::new()),
            e if e.contains("is working") => There::Later(AT_WORK),
            e => {
                let gone = e.contains("no longer there");
                match delete(false) {
                    (200, r) if r["ok"] == true => {
                        old_chats(book, machine, path);
                        There::Gone(if gone { String::new() } else { format!("Its files stay in {path}: fridae on that computer needs its update to delete them.") })
                    }
                    _ => There::Later(AWAY),
                }
            }
        },
        _ => There::Later(AWAY),
    }
}

/// An older Fridae keeps a deleted project's chats in its history.
fn old_chats(book: &Book, machine: &str, path: &str) {
    let (200, all) = ask(book, machine, "GET", "/api/history", &Value::Null, LOOK) else { return };
    for c in all.items("chats").filter(|c| c.str("project").is_some_and(|p| projects::same(p, path))) {
        ask(book, machine, "POST", "/api/delete-chat", &json!({"id": c["id"], "confirm": "delete"}), LOOK);
    }
}

/// `POST /api/project-delete {name, copies: [{machine, path}]}`: `machine` is empty for this computer. Answers with what
/// the user reads.
pub fn api(body: &Value) -> Value { on_all(remote_client::book(), body) }

pub(crate) fn on_all(book: &Book, body: &Value) -> Value {
    let copies: Vec<(&str, &str)> = body.items("copies").map(|c| (c.text("machine"), c.text("path"))).filter(|c| !c.1.is_empty()).collect();
    if copies.is_empty() { return err_json("Which project?"); }
    let name = body.str("name").nonblank().owned().unwrap_or_else(|| projects::name_of(copies[0].1));
    // (all at once: a computer that is off takes seconds to be found so)
    let (mine, theirs) = thread::scope(|s| {
        let far: Vec<_> = copies.iter().filter(|c| !c.0.is_empty()).map(|&(m, p)| (m, p, s.spawn(move || there(book, m, p)))).collect();
        let mine: Vec<String> = copies.iter().filter(|c| c.0.is_empty()).map(|c| agents::delete_project(c.1).said()).collect();
        let far: Vec<(&str, &str, There)> = far.into_iter().map(|(m, p, t)| (m, p, t.join().unwrap_or(There::Later(AWAY)))).collect();
        (mine, far)
    });
    let now = paths::now_secs();
    change(|list| for (m, p, how) in &theirs {
        list.retain(|w| !w.is(m, p));
        if matches!(how, There::Later(_)) { list.push(Wait { machine: m.to_string(), path: p.to_string(), name: name.clone(), at: now }); }
    });
    json!({"ok": true, "said": said(&name, &mine, &theirs.iter().map(|(m, _, how)| (book.name_of(m), how)).collect::<Vec<_>>())})
}

fn said(name: &str, mine: &[String], theirs: &[(String, &There)]) -> String {
    let mut out: Vec<String> = Vec::new();
    if !mine.is_empty() || theirs.iter().any(|(_, t)| matches!(t, There::Gone(_))) { out.push(format!("{name} is deleted.")); }
    out.extend(mine.iter().cloned());
    for (computer, how) in theirs {
        let computer = if computer.is_empty() { "the other computer" } else { computer };
        match how {
            There::Gone(note) if note.is_empty() => {}
            There::Gone(note) => out.push(format!("On {computer} {}", note.replacen("Its ", "its ", 1))),
            There::Later(when) => out.push(format!("{} on {computer} {when}.", if out.is_empty() { format!("{name} will be deleted") } else { "It will be deleted".into() })),
        }
    }
    out.join(" ")
}

/// Ask the computers that are there again for what waits (from the round that looks which are, `remote_client::book`).
pub(crate) fn catch_up(book: &Book) {
    for w in waits() {
        // (one that was removed from this computer's list is nobody's to ask any more)
        // (what waited this long may be about a folder that is something else by now)
        let old = paths::now_secs() - w.at > GIVE_UP;
        let done = old || match book.there(&w.machine) { None => true, Some(false) => false, Some(true) => settle(book, &w) };
        if !done { continue; }
        change(|list| list.retain(|x| *x != w));
        crate::app_mcp::events::projects_changed();
        agents::BUS.put("history_changed", json!({}));
    }
}
fn settle(book: &Book, w: &Wait) -> bool {
    let (200, r) = ask(book, &w.machine, "GET", "/api/projects", &Value::Null, LOOK) else { return false };
    // another project is in that folder by now: it is not what the user deleted
    let called = |name: &str| name.trim().to_lowercase();
    let other = r.items("projects").any(|p| projects::same(p.text("path"), &w.path) && called(p.text("name")) != called(&w.name));
    // or one of the same name was made there since
    let newer = r.items("projects").any(|p| projects::same(p.text("path"), &w.path) && p["added"].as_f64().is_some_and(|t| t > w.at));
    other || newer || matches!(there(book, &w.machine, &w.path), There::Gone(_))
}

/// What waited when the app closed: the round that asks for it runs from the start then.
pub fn start_up() { if !waits().is_empty() { remote_client::book(); } }
