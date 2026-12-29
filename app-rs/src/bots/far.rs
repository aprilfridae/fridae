//! A Grok Bot that is connected on another of the user's computers (their server, say) works for this one too: work goes to
//! that computer as `relay`, which sends it on, and its answer is fetched from there. So it is connected once, and every
//! paired computer needs one press.

use crate::prelude::*;
use crate::remote_client as rc;

const LOOK: Duration = secs(if cfg!(test) { 1 } else { 3 });

pub(super) fn call(machine: &str, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
    let bytes = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
    let a = rc::forward_within(rc::book(), machine, method, path, &[("Content-Type".into(), "application/json".into())], &bytes, secs(35));
    if a.status != 200 { bail!("{{it}} is connected on {}, which cannot be reached now.", name_of(machine)); }
    let v: Value = serde_json::from_reader(a.body).str_err()?;
    if v["ok"] == true { Ok(v) } else { Err(v.str("error").unwrap_or("That computer did not take it.").to_string()) }
}
pub fn known(machine: &str) -> bool { rc::book().lock().iter().any(|m| m.id == machine) }
pub fn name_of(machine: &str) -> String { rc::book().lock().iter().find(|m| m.id == machine).map(|m| m.name.clone()).unwrap_or_else(|| "a computer that is no longer paired".into()) }

/// The paired computers that are on and have one connected themselves.
pub fn offers() -> Vec<Value> {
    let on: Vec<(String, String)> = rc::book().lock().iter().filter(|m| m.online).map(|m| (m.id.clone(), m.name.clone())).collect();
    on.into_iter().map(|(id, name)| thread::spawn(move || {
        let v = call(&id, "GET", "/api/bots", None).ok()?;
        let has = v["bots"].items("services").any(|s| s["ready"] == true && s.text("via").is_empty() && s["program"].is_null());
        (has && v["bots"]["relays"] == true).then(|| json!({"machine": id, "name": name}))
    })).collect::<Vec<_>>().into_iter().filter_map(|t| t.join().ok().flatten()).collect()
}

pub(super) fn send(machine: &str, turn: &str, body: &Value) -> Result<()> { call(machine, "POST", "/api/bots", Some(&json!({"relay": {"turn": turn, "body": body}}))).map(|_| ()) }

/// Looks for the answer until it is there, or nobody waits for it any more.
pub(super) fn watch(machine: String, service: String, turn: String) {
    thread::spawn(move || while !agents::shutting() && super::is_open(&turn) {
        sleep(LOOK);
        let Ok(v) = call(&machine, "POST", "/api/bots", Some(&json!({"answer_to": turn}))) else { sleep(LOOK * 3); continue };
        if let Some(text) = v["answer"].as_str() { let _ = super::answered(&service, &turn, text, v["undelivered"] == true, ""); return; }
        if v["gone"] == true { let _ = super::answered(&service, &turn, "The other computer no longer knows of this work, so no answer will come. Ask again if it is still needed.", true, ""); return; }
    });
}
