//! Each game's board: what is being worked on, what needs the user, what is done.
//!
//! Kept in `<project>/.fridae/board.json`, the same file the agents' `rbx_board` tool (rbxboard.py) writes, so it
//! travels with the game. Besides the cards agents and the user add, the app keeps one card per chat up to date by
//! itself: it moves to "doing" when the chat starts working, and to "done" or "needs" when it stops. The window
//! shows each working card's current step live.

use std::{fs, path::PathBuf, sync::Mutex};

use serde_json::{Value, json};

use crate::paths;

pub const COLUMNS: [&str; 4] = ["todo", "doing", "needs", "done"];
/// Reads and writes of the board file from this app go one at a time.
static LOCK: Mutex<()> = Mutex::new(());

fn file(project: &str) -> PathBuf {
    PathBuf::from(project).join(".fridae").join("board.json")
}

/// The board as saved: an empty one when there is no file yet, None when a file is there but cannot be read (it is
/// never written over then: the cards in it would be lost).
fn read(project: &str) -> Option<Value> {
    let text = match fs::read_to_string(file(project)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(json!({"cards": []})),
        Err(_) => return None,
    };
    serde_json::from_str::<Value>(&text).ok().filter(|v| v["cards"].is_array())
}

fn load(project: &str) -> Value {
    read(project).unwrap_or_else(|| json!({"cards": []}))
}

/// Write the board through a temporary file of its own (an agent writing the board at the same time has its own).
fn save(project: &str, data: &Value) {
    let path = file(project);
    let _ = fs::create_dir_all(path.parent().unwrap());
    let tmp = path.with_extension(format!("json.{}.tmp", paths::random_hex(1)));
    if fs::write(&tmp, serde_json::to_string_pretty(data).unwrap_or_default()).is_ok() && fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// The lock the agents' board tool takes too (`rbxboard.run`): `board.json.lock` beside the board, taken and let go
/// as every lock of the app is (`fridae_lock`). After 5 s of waiting the change goes ahead anyway.
struct FileLock(Option<(PathBuf, String)>);

impl FileLock {
    fn take(project: &str) -> FileLock {
        let lock = file(project).with_extension("json.lock");
        if let Some(d) = lock.parent() {
            let _ = fs::create_dir_all(d);
        }
        let until = std::time::Instant::now() + crate::fridae_lock::WAIT;
        loop {
            if let Ok(Some(mine)) = crate::fridae_lock::take(&lock) {
                return FileLock(Some((lock, mine)));
            }
            if crate::fridae_lock::is_stale(&lock, crate::fridae_lock::STALE) {
                crate::fridae_lock::break_stale(&lock, crate::fridae_lock::STALE);
            }
            if std::time::Instant::now() > until {
                return FileLock(None);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if let Some((l, mine)) = &self.0 {
            crate::fridae_lock::free(l, mine);
        }
    }
}

/// Change the board under the locks, saving it afterwards; None (and nothing changed) when the saved board cannot be
/// read.
fn change<T>(project: &str, f: impl FnOnce(&mut Vec<Value>) -> T) -> Option<T> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _across = FileLock::take(project);
    let mut data = read(project)?;
    let out = f(data["cards"].as_array_mut()?);
    save(project, &data);
    Some(out)
}

/// The whole board of a project, for the window.
pub fn get(project: &str) -> Value {
    if !paths::on_local_disk(project) || !std::path::Path::new(project).is_dir() {
        return json!({"ok": false, "cards": []});
    }
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut b = load(project);
    b["ok"] = json!(true);
    b
}

/// A card's new position goes to the end of the list, so each column reads in the order things happened.
fn put_last(cards: &mut Vec<Value>, i: usize) -> usize {
    let c = cards.remove(i);
    cards.push(c);
    cards.len() - 1
}

/// What the user does on the board: add, move, edit or remove a card.
pub fn act(project: &str, body: &Value) -> Value {
    if !paths::on_local_disk(project) || !std::path::Path::new(project).is_dir() {
        return json!({"ok": false});
    }
    let text = |k: &str, max: usize| body[k].as_str().map(|s| s.trim().chars().take(max).collect::<String>());
    let column = body["column"].as_str().filter(|c| COLUMNS.contains(c)).map(str::to_string);
    let id = body["id"].as_str().unwrap_or("").to_string();
    let now = paths::now_secs();
    let ok = change(project, |cards| match body["action"].as_str().unwrap_or("") {
        "add" => {
            let Some(title) = text("title", 120).filter(|t| !t.is_empty()) else { return false };
            cards.push(json!({"id": paths::random_hex(1)[..6].to_string(), "title": title, "note": text("note", 600).unwrap_or_default(),
                "column": column.unwrap_or_else(|| "todo".into()), "by": "you", "created": now, "updated": now}));
            true
        }
        "move" | "edit" => {
            let Some(i) = cards.iter().position(|c| c["id"] == id.as_str()) else { return false };
            let i = if column.is_some() { put_last(cards, i) } else { i };
            let c = &mut cards[i];
            if let Some(col) = column {
                c["column"] = json!(col);
            }
            if let Some(t) = text("title", 120).filter(|t| !t.is_empty()) {
                c["title"] = json!(t);
            }
            if let Some(n) = text("note", 600) {
                c["note"] = json!(n);
            }
            c["updated"] = json!(now);
            true
        }
        "remove" => {
            let before = cards.len();
            cards.retain(|c| c["id"] != id.as_str());
            cards.len() < before
        }
        _ => false,
    })
    .unwrap_or(false);
    json!({"ok": ok, "board": get(project)})
}

/// The app's own card for a chat: created or updated, and moved to `column`. Only a chat in a run (Studio or
/// overnight, `run`) gets one; outside a run an open card left from one is still moved, so it gets finished.
pub fn track(project: &str, chat: &str, chat_name: &str, column: &str, title: Option<&str>, note: Option<&str>, run: bool) {
    if !std::path::Path::new(project).is_dir() {
        return;
    }
    let now = paths::now_secs();
    change(project, |cards| {
        let found = cards.iter().position(|c| c["auto"] == chat);
        let i = match found {
            Some(i) if run || cards[i]["column"] != "done" => put_last(cards, i),
            Some(_) => return,
            None if !run => return,
            None => {
                cards.push(json!({"id": paths::random_hex(1)[..6].to_string(), "auto": chat, "chat": chat, "by": chat_name, "created": now, "title": chat_name, "note": ""}));
                cards.len() - 1
            }
        };
        let c = &mut cards[i];
        c["column"] = json!(column);
        c["by"] = json!(chat_name);
        c["updated"] = json!(now);
        if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
            c["title"] = json!(t.chars().take(120).collect::<String>());
        }
        if let Some(n) = note {
            c["note"] = json!(n.trim().chars().take(600).collect::<String>());
        }
    });
}

/// The first sentence or line of a message, short enough for a card.
pub fn gist(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('[')).unwrap_or("");
    let cut = line.find(". ").map(|i| &line[..i]).unwrap_or(line);
    let mut s: String = cut.trim_end_matches('.').chars().take(max).collect();
    if cut.chars().count() > max {
        s.push('\u{2026}');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> String {
        let d = paths::test_dir(&format!("board-{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join(".fridae")).unwrap();
        d.display().to_string()
    }

    #[test]
    fn a_chat_gets_its_own_card_only_in_a_run_and_a_card_left_open_by_one_is_still_finished() {
        let p = project("runs");
        let cards = || get(&p)["cards"].as_array().cloned().unwrap_or_default();
        track(&p, "c1", "Chat", "doing", Some("Say hello"), Some(""), false);
        assert!(cards().is_empty(), "an ordinary chat makes no card");
        track(&p, "c1", "Chat", "doing", Some("Build the shop"), Some(""), true);
        assert_eq!(cards()[0]["column"], json!("doing"));
        track(&p, "c1", "Chat", "done", None, Some("Built it"), false);
        assert_eq!(cards()[0]["column"], json!("done"), "the run ended mid-turn: its card still gets finished");
        track(&p, "c1", "Chat", "doing", Some("Say hello"), Some(""), false);
        assert_eq!((cards().len(), cards()[0]["column"].clone(), cards()[0]["title"].clone()), (1, json!("done"), json!("Build the shop")), "a later ordinary turn leaves the finished card alone");
    }

    #[test]
    fn a_board_that_cannot_be_read_is_never_written_over() {
        let p = project("unreadable");
        fs::write(file(&p), "{\"cards\": [ half written").unwrap();
        let r = act(&p, &json!({"action": "add", "title": "New"}));
        assert_eq!(r["ok"], json!(false));
        track(&p, "chat1", "Chat", "doing", Some("x"), None, true);
        assert_eq!(fs::read_to_string(file(&p)).unwrap(), "{\"cards\": [ half written", "the cards in it are kept");
    }

    #[test]
    fn a_change_waits_for_the_board_tools_lock_and_leaves_no_files_behind() {
        let p = project("locked");
        assert_eq!(act(&p, &json!({"action": "add", "title": "First"}))["ok"], json!(true));
        // the agents' board tool holds the lock for a moment
        let lock = file(&p).with_extension("json.lock");
        let mine = crate::fridae_lock::take(&lock).unwrap().unwrap();
        let (l2, m2) = (lock.clone(), mine.clone());
        let freed = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            crate::fridae_lock::free(&l2, &m2);
        });
        let started = std::time::Instant::now();
        assert_eq!(act(&p, &json!({"action": "add", "title": "Second"}))["ok"], json!(true));
        assert!(started.elapsed() >= std::time::Duration::from_millis(150), "it waited for the lock");
        freed.join().unwrap();
        assert_eq!(get(&p)["cards"].as_array().unwrap().len(), 2);
        let names: Vec<String> = fs::read_dir(PathBuf::from(&p).join(".fridae")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["board.json"], "no lock or temporary file is left");
    }
}
