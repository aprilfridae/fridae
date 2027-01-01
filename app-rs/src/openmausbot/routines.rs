//! A Bot's routines are OpenMausBot's own. The Bot makes them with its own tools, the engine runs them, and what came of one is said
//! in the Bot's conversation. Fridae has no part in that: this is only how its page shows them, and lets the user switch one off, run
//! it now or delete it.
use super::talk::ask;
use crate::manager;
use crate::prelude::*;

/// As the page shows what runs by the clock (`Due` in ui/src/manager/model.ts), read again when something may have changed.
static ALL: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// In a few words, when one runs.
fn when(s: &Value) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let mut days: Vec<usize> = s["weekdays"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|d| d as usize).filter(|d| *d < 7).collect();
    days.sort_unstable();
    days.dedup();
    let on = match days.as_slice() { [] | [0, 1, 2, 3, 4, 5, 6] => String::new(), [1, 2, 3, 4, 5] => "Weekdays".into(), [0, 6] => "Weekends".into(), d => d.iter().map(|d| DAYS[*d]).joined(", ") };
    match s.text("type") {
        "daily" => format!("{} at {}", if on.is_empty() { "Every day".into() } else { on }, s.text("time")),
        "interval" => {
            let every = match s["everyMinutes"].as_u64().unwrap_or(0) { 0 => "Again and again".into(), 60 => "Every hour".into(), 1440 => "Every 24 hours".into(), m if m % 60 == 0 => format!("Every {} hours", m / 60), 1 => "Every minute".into(), m => format!("Every {m} minutes") };
            if on.is_empty() { every } else { format!("{every}, {on}") }
        }
        "once" => "Once".into(),
        "cron" => s.str("expression").nonempty().or_else(|| s.str("cron").nonempty()).map_or_else(|| "On a schedule".into(), |c| format!("Cron {c}")),
        "event" => "When something happens".into(),
        _ => "On a schedule".into(),
    }
}
/// One of them for the page. `runs`: how it went before. Times there are in milliseconds.
fn shown(r: &Value, runs: &[Value], chat: &str, project: &str) -> Value {
    let time = |v: &Value| v.as_f64().map(|ms| ms / 1000.0);
    let mine: Vec<&Value> = runs.iter().filter(|x| x["routineId"] == r["id"]).collect();
    let over = |x: &&&Value| !matches!(x.text("status"), "queued" | "running" | "waiting" | "pending");
    let last = mine.iter().filter(over).max_by_key(|x| x["createdAt"].as_u64());
    let on = r["enabled"] == true;
    json!({"id": r["id"], "name": r["name"], "project": project, "chat": chat, "own": true, "on": on, "when": when(&r["schedule"]), "waits": on && r["schedule"]["type"] == "event",
        "next": time(&r["nextRunAt"]).filter(|_| on), "last": last.and_then(|x| time(&x["startedAt"]).or_else(|| time(&x["createdAt"]))), "made": time(&r["createdAt"]).unwrap_or(0.0),
        "ok": last.is_none_or(|x| x["status"] == "completed"), "running": mine.len() > mine.iter().filter(over).count()})
}
pub(super) fn refresh() {
    let Ok(v) = ask("GET", "/api/routines", None) else { return };
    let runs = v["runs"].as_array().cloned().unwrap_or_default();
    let now: Vec<Value> = v["routines"].as_array().into_iter().flatten().filter_map(|r| { let (chat, seat) = manager::who_lives(r.text("botId"))?; Some(shown(r, &runs, &chat, manager::folder(&seat))) }).collect();
    // (its end is no event of its own)
    if now.iter().any(|r| r["running"] == true) { again(); }
    { let mut all = lock(&ALL); if *all == now { return; } *all = now; }
    manager::due_changed();
}
/// Something may have changed: looked at in a moment, when it is done.
pub(super) fn again() {
    static SOON: AtomicBool = AtomicBool::new(false);
    if SOON.swap(true, Ordering::SeqCst) { return; }
    thread::spawn(|| { sleep(secs(2)); SOON.set(false); refresh(); });
}
/// Those of all Bots, for the page.
pub fn due() -> Vec<Value> { lock(&ALL).clone() }

/// The user's hand on one: `{chat, id, do: on | off | run | delete}`. Only for a routine of the Bot whose chat it is.
pub(super) fn act(body: &Value) -> Value {
    let (chat, id) = (body.text("chat"), body.text("id"));
    if id.is_empty() || !id.is_plain("-_") || !due().iter().any(|r| r["id"] == id && r["chat"] == chat) { return err_json("That routine is gone."); }
    let at = format!("/api/routines/{id}");
    let done = match body.text("do") {
        on @ ("on" | "off") => ask("PATCH", &at, Some(json!({"enabled": on == "on"}))),
        "run" => ask("POST", &format!("{at}/run"), None),
        "delete" => ask("DELETE", &at, None),
        _ => Err("That can't be done with a routine.".into()),
    };
    refresh();
    match done { Ok(_) => json!({"ok": true}), Err(e) => err_json(e) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_routine_is_shown_in_plain_words_with_how_it_went() {
        let say = |s: Value| when(&s);
        assert_eq!(say(json!({"type": "daily", "time": "09:00", "weekdays": [0, 1, 2, 3, 4, 5, 6]})), "Every day at 09:00");
        assert_eq!(say(json!({"type": "daily", "time": "18:30", "weekdays": [5, 1, 2, 4, 3]})), "Weekdays at 18:30");
        assert_eq!(say(json!({"type": "daily", "time": "08:00", "weekdays": [1, 4]})), "Mon, Thu at 08:00");
        assert_eq!((say(json!({"type": "interval", "everyMinutes": 120})), say(json!({"type": "interval", "everyMinutes": 15}))), ("Every 2 hours".into(), "Every 15 minutes".into()));
        for odd in [json!({}), json!({"type": "limit-reset"}), json!({"type": "cron"}), json!({"type": "interval"})] { assert!(!say(odd).is_empty()); }
        let r = json!({"id": "r1", "name": "Look", "enabled": true, "schedule": {"type": "daily", "time": "09:00"}, "nextRunAt": 5000, "createdAt": 1000});
        let run = |status: &str, at: u64| json!({"routineId": "r1", "status": status, "createdAt": at, "startedAt": at});
        let v = shown(&r, &[run("completed", 2000), run("failed", 3000), json!({"routineId": "r2", "status": "running"})], "c1", "/p");
        assert_eq!((v["next"].as_f64(), v["last"].as_f64(), v["ok"].clone(), v["running"].clone()), (Some(5.0), Some(3.0), json!(false), json!(false)));
        let v = shown(&r, &[run("completed", 2000), run("running", 3000)], "c1", "/p");
        assert!(v["running"] == true && v["ok"] == true && v["last"].as_f64() == Some(2.0));
        let mut off = r.clone();
        off["enabled"] = json!(false);
        assert!(shown(&off, &[], "c1", "/p")["next"].is_null());
    }
    #[test]
    fn nobody_reaches_a_routine_that_is_not_their_bots() {
        for body in [json!({}), json!({"chat": "c1", "id": "../x", "do": "delete"}), json!({"chat": "c1", "id": "r1", "do": "delete"})] { assert_eq!(act(&body)["ok"], false, "{body}"); }
    }
}
