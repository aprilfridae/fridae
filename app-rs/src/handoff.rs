//! A chat that moves to another of the user's computers because its AI (or a Bot) asked and the user pressed Allow. It is
//! the move of the page's computer menu (`ui/src/remote/move.ts`), step for step and by the same addresses, but run here: it
//! waits for the end of a turn that may last an hour, and no page has to stay open for that.

use crate::prelude::*;
use crate::remote_client as rcl;

/// The page's name for one move, so a second one of the same chat cannot come between.
fn new_move() -> String { paths::random_hex(8) }

/// A paired computer for a test: its name (its id too), that can go on with any chat, and what it was asked.
#[cfg(test)]
pub(crate) static PAIRED_FOR_TEST: Mutex<Option<(String, Vec<Value>)>> = Mutex::new(None);

/// Another paired computer, by its name or id: (id, name).
pub fn computer(asked: &str) -> Result<(String, String)> {
    let asked = asked.trim();
    #[cfg(test)]
    if let Some((name, _)) = lock(&PAIRED_FOR_TEST).as_ref().filter(|p| p.0 == asked) { return Ok((name.clone(), name.clone())); }
    if asked == rc::identity().text("id") || asked.eq_ignore_ascii_case(rc::identity().text("name")) { bail!("The chat is on that computer already."); }
    let all: Vec<(String, String)> = rcl::book().lock().iter().map(|m| (m.id.clone(), m.name.clone())).collect();
    let hit = all.iter().find(|m| m.0 == asked).or_else(|| all.iter().find(|m| m.1.eq_ignore_ascii_case(asked))).cloned();
    hit.ok_or_else(|| if all.is_empty() { "No other computer is paired with this one.".into() } else { format!("There is no paired computer called \"{asked}\". It is one of: {}.", all.iter().map(|m| m.1.as_str()).collect::<Vec<_>>().join(", ")) })
}

/// The other computer's `/api/chat-move`.
type There<'a> = &'a dyn Fn(Value) -> Option<Value>;
fn there(machine: &str, body: &Value) -> Option<Value> {
    #[cfg(test)]
    if let Some((_, asked)) = lock(&PAIRED_FOR_TEST).as_mut().filter(|p| p.0 == machine) { asked.push(body.clone()); return Some(json!({"ok": true, "installed": true})); }
    let a = rcl::forward_within(rcl::book(), machine, "POST", "/api/chat-move", &[("Content-Type".into(), "application/json".into())], body.to_string().as_bytes(), secs(120));
    if a.status != 200 { return None; }
    serde_json::from_reader(a.body).ok()
}

/// Whether that computer can go on with a chat of this AI; why not, for the user.
fn can(name: &str, ai: &str, there: There) -> Result {
    let v = there(json!({"action": "check", "ai": ai})).ok_or_else(|| format!("{name} cannot be reached now."))?;
    if v["ok"] != true { bail!("fridae on {name} is too old for this."); }
    if v["installed"] != true { bail!("No AI is installed on {name}."); }
    if v["signed_out"] == true { bail!("{} is not signed in on {name}.", v.str("name").unwrap_or("Its AI")); }
    Ok(())
}
pub fn check(machine: &str, name: &str, ai: &str) -> Result { can(name, ai, &|b| there(machine, &b)) }

/// From here on it happens by itself: the chat goes when its turn is over. `message`: what it goes on with there, from `by`.
pub fn begin(chat: &Arc<agents::Agent>, machine: &str, name: &str, message: Option<String>, by: &str) -> Result {
    let mv = new_move();
    let source = agents::hold_for_move(&chat.id, true, &mv, true)?;
    let (a, machine, name, by) = (chat.clone(), machine.to_string(), name.to_string(), by.to_string());
    thread::spawn(move || {
        let copy = |path: &str| crate::project_copy::api(&json!({"action": "copy", "from": "", "path": path, "to": machine}));
        let next = message.map(|m| json!({"text": m, "full": true, "autopilot": true, "from": agents::Sender::Chat(crate::chat_relay::qualify(rc::identity().text("id"), &by)).as_str()}));
        if let Err(e) = go(&a, &mv, source, (&machine, &name), next, &|b| there(&machine, &b), &copy) {
            let _ = agents::hold_for_move(&a.id, false, &mv, false);
            a.said_by("fridae", &format!("This chat did not move to {name}, so it stays here. {e}"));
        }
    });
    Ok(())
}

/// The move itself (`next`: a message that goes along, for the chat to go on with); the computer's id and the chat's there. Until the other computer has the whole chat it is still this one's.
fn go(a: &Arc<agents::Agent>, mv: &str, source: Option<String>, (machine, name): (&str, &str), next: Option<Value>, there: There, copy: &dyn Fn(&str) -> Value) -> Result<(String, String)> {
    let hold = || agents::hold_for_move(&a.id, true, mv, true);
    let rest = || -> Result {
        let mut held = Instant::now();
        while a.busy() {
            if agents::shutting() || a.is_closed() { bail!("The chat was closed."); }
            // (the hold is a lease, and a turn may outlast it)
            if held.elapsed() > secs(60) { hold()?; held = Instant::now(); }
            sleep(millis(if cfg!(test) { 20 } else { 500 }));
        }
        Ok(())
    };
    rest()?;
    // a long turn may have ended with a workspace that is not the one from before
    if hold()? != source { bail!("The chat's workspace changed meanwhile. Try again."); }
    let mut project = None;
    let mut replaced = 0;
    if let Some(path) = source.or_else(|| a.project()) {
        let over = Arc::new(AtomicBool::new(false));
        let (id, mine, o) = (a.id.clone(), mv.to_string(), over.clone());
        thread::spawn(move || { let mut n = 0; while !o.load(Ordering::Relaxed) { sleep(millis(500)); n += 1; if n % 120 == 0 && !o.load(Ordering::Relaxed) { let _ = agents::hold_for_move(&id, true, &mine, true); } } });
        let c = copy(&path);
        over.store(true, Ordering::Relaxed);
        if c["ok"] != true { bail!("{}", c.str("error").unwrap_or("The project's files could not be copied.")); }
        (project, replaced) = (c["path"].as_str().map(str::to_string), c.uint("replaced"));
    }
    // (a message that came meanwhile is answered here first)
    let mut out = loop {
        rest()?;
        match agents::move_out(&a.id, mv) { Ok(v) => break v, Err(_) if a.busy() => continue, Err(e) => return Err(e) }
    };
    out["from"] = rc::identity()["name"].clone();
    if replaced > 0 { out["replaced"] = json!(replaced); }
    if let Some(n) = next && let Some(q) = out["queued"].as_array_mut() { q.push(n); }
    let body = json!({"action": "in", "chat": out, "project": project, "move": mv});
    // (asked twice under the same name it is still one chat there)
    let v = there(body.clone()).or_else(|| there(body)).ok_or_else(|| format!("{name} cannot be reached now."))?;
    let new = v.str("agent").filter(|_| v["ok"] == true).ok_or_else(|| v.str("error").unwrap_or("That computer did not take it.").to_string())?.to_string();
    let to = v.str("machine").nonempty().unwrap_or(machine).to_string();
    // the chat is there from now on, whatever becomes of the copy here
    if let Err(e) = agents::moved_away(&a.id, mv, Some((&to, &new))) { eprintln!("[handoff] the chat's old copy stays: {e}"); }
    Ok((to, new))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_mcp::tools::testing::*;

    fn chat(words: &str) -> Arc<agents::Agent> { let a = agents::new_agent(Some("claude")); a.add_user_event_for_test(words); a.save(); a }
    fn no_copy(_: &str) -> Value { panic!("nothing to copy") }

    #[test]
    fn a_chat_goes_when_its_turn_is_over_and_its_job_goes_with_it() {
        let _s = serial();
        let a = chat("Build it for Windows");
        a.set_running_for_test(true);
        let (b, seen) = (a.clone(), Arc::new(Mutex::new(Vec::new())));
        let s = seen.clone();
        let h = thread::spawn(move || {
            let source = agents::hold_for_move(&b.id, true, "ab12", true).unwrap();
            go(&b, "ab12", source, ("laptop-1", "Laptop"), Some(json!({"text": "Go on", "from": "chat:pc~c1"})), &|v| { lock(&s).push(v.clone()); Some(json!({"ok": true, "agent": "c9-9"})) }, &no_copy)
        });
        sleep(millis(150));
        assert!(lock(&seen).is_empty() && agents::get(&a.id).is_some(), "not while it works");
        a.set_running_for_test(false);
        assert_eq!(h.join().unwrap().unwrap(), ("laptop-1".to_string(), "c9-9".to_string()));
        let sent = lock(&seen).clone();
        assert!(sent.len() == 1 && sent[0]["action"] == "in" && sent[0]["move"] == "ab12" && sent[0]["chat"]["events"].to_string().contains("Build it for Windows"), "{sent:?}");
        assert_eq!(sent[0]["chat"]["queued"], json!([{"text": "Go on", "from": "chat:pc~c1"}]), "what it goes on with is part of the move");
        assert!(agents::get(&a.id).is_none() && !agents::chat_exists(&a.id), "it is not in two places");
    }

    #[test]
    fn a_chat_that_was_not_taken_stays_whole() {
        let _s = serial();
        let a = chat("Stay with me");
        let source = agents::hold_for_move(&a.id, true, "ab13", true).unwrap();
        let why = go(&a, "ab13", source.clone(), ("laptop-1", "Laptop"), None, &|_| None, &no_copy).unwrap_err();
        assert!(why.contains("Laptop cannot be reached"), "{why}");
        assert!(agents::get(&a.id).is_some_and(|a| a.has_talk()));
        let why = go(&a, "ab13", source, ("laptop-1", "Laptop"), None, &|_| Some(json!({"ok": false, "error": "No room."})), &no_copy).unwrap_err();
        assert_eq!(why, "No room.");
        agents::hold_for_move(&a.id, false, "ab13", false).unwrap();
        // the files come first: without them it does not go
        let dir = project_dir("handoff");
        crate::projects::add_with_git(&dir, Some("plain"), false).unwrap();
        a.set_project(&dir);
        let source = agents::hold_for_move(&a.id, true, "ab14", true).unwrap();
        let why = go(&a, "ab14", source, ("laptop-1", "Laptop"), None, &|_| panic!("asked before the files were there"), &|p| { assert!(!p.is_empty()); json!({"ok": false, "error": "The disk there is full."}) }).unwrap_err();
        assert_eq!(why, "The disk there is full.");
        agents::hold_for_move(&a.id, false, "ab14", false).unwrap();
        crate::projects::forget(&dir);
        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn a_computer_that_cannot_go_on_is_told_before_the_user_is_asked() {
        let ask = |v: Value| can("Laptop", "claude", &move |_| Some(v.clone())).unwrap_err();
        assert!(ask(json!({"ok": true, "installed": false})).contains("No AI is installed on Laptop"));
        assert!(ask(json!({"ok": true, "installed": true, "signed_out": true, "name": "Claude"})).contains("Claude is not signed in on Laptop"));
        assert!(can("Laptop", "claude", &|_| None).unwrap_err().contains("cannot be reached"));
        assert!(can("Laptop", "claude", &|_| Some(json!({"ok": true, "installed": true}))).is_ok());
        assert!(computer("nowhere at all").is_err() && computer(rc::identity().text("id")).unwrap_err().contains("already"));
    }
}
