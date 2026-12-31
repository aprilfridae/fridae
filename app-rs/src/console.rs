//! The server console: what the web page of a headless Fridae (`/console`, web_ui.rs) shows and does about the server
//! itself. Its version, how long it runs, where it is reached and what is working (`api_get`); its log (`api_logs`);
//! starting it again, at once or when nothing works any more (`api_restart`); and its routines (`routines_post`).
//! Everything else on that page is Settings' own.
//!
//! Starting again: the server stops as on SIGTERM (headless.rs), then runs its program anew in the same process
//! (`exec`). The process keeps its number, so it comes back however it was started: a systemd service of any `Restart=`,
//! a container, or a terminal. The program on the disk is the one that comes, also when it was replaced meanwhile.

use crate::prelude::*;
use crate::{agents::BUS, paths::VERSION, project_scripts, routines};

static STARTED: LazyLock<f64> = LazyLock::new(paths::now_secs);
/// The process runs its program again once it has stopped.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// How many lines of the log are given, and how much of each.
const LOG_LINES: usize = 400;
const LINE_CHARS: usize = 2_000;

pub fn started() { LazyLock::force(&STARTED); }

/// Whether this copy can be started again from its page: a server's own, on a system that has `exec`.
fn can_restart() -> bool { cfg!(unix) && crate::remote_host::headless() }

/// GET /api/console
pub fn api_get() -> Value {
    if !crate::remote_host::headless() { return err_json("This fridae is not a server."); }
    let disk = crate::cleanup::disk_of_work();
    json!({
        "ok": true, "name": rc::identity().text("name"), "version": VERSION, "started_at": *STARTED, "now": paths::now_secs(),
        "web": crate::server::web_facts(), "disk": disk, "working": working(),
        "restart": {"can": can_restart(), "waiting": lock(&WAITING).is_some()},
        "errors": BUS.recent_errors().len(), "paired": crate::remote_host::paired_count(),
        // where the page starts to listen: it needs nothing of what was before
        "cursor": BUS.cursor(),
    })
}

/// What a restart would end: the chats that work, and the projects' scripts that run.
fn working() -> Vec<Value> {
    let chats = agents::agents().into_iter().filter(|a| a.busy()).map(|a| json!({"kind": "chat", "name": a.name()}));
    let scripts = project_scripts::running().into_iter().map(|name| json!({"kind": "script", "name": name}));
    chats.chain(scripts).collect()
}

// ------------------------------------------------------------------ starting again

/// The restart that waits for the work to end: which one it is, so an older one's watcher stops.
static WAITING: Mutex<Option<u64>> = Mutex::new(None);
const LOOK_EVERY: Duration = secs(3);

/// POST /api/console/restart {when: "idle" | "now" | "cancel"}
pub fn api_restart(body: &Value) -> Value {
    if !can_restart() { return err_json("Only a fridae server can be started again from here."); }
    match body.text("when") {
        "now" => { *lock(&WAITING) = None; begin(); }
        "idle" => wait_for_idle(),
        "cancel" => *lock(&WAITING) = None,
        _ => return err_json("Restart it now or when idle?"),
    }
    BUS.put("console", json!({}));
    json!({"ok": true, "waiting": lock(&WAITING).is_some(), "restarting": AGAIN.get()})
}

fn wait_for_idle() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let mut waiting = lock(&WAITING);
    if waiting.is_some() { return; }
    let mine = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    *waiting = Some(mine);
    drop(waiting);
    thread::spawn(move || {
        let idle = idle_before(|| *lock(&WAITING) == Some(mine) && !agents::shutting(), || working().is_empty(), LOOK_EVERY);
        // (looked at once more as it is taken: it may have been called off just now)
        if idle && lock(&WAITING).take_if(|w| *w == mine).is_some() { begin(); }
    });
}

/// Waits until nothing works, as long as it is `wanted`; false when it is no longer. Free twice in a row, as one chat
/// often starts another as it ends.
fn idle_before(wanted: impl Fn() -> bool, free: impl Fn() -> bool, every: Duration) -> bool {
    let mut was_free = false;
    while wanted() {
        let now_free = free();
        if now_free && was_free { return true; }
        was_free = now_free;
        sleep(every);
    }
    false
}

/// Stop as on SIGTERM, a moment from now so the page still gets its answer, and come back (`run_again`).
fn begin() {
    if AGAIN.replace(true) { return; }
    thread::spawn(|| {
        BUS.put("console", json!({"restarting": true}));
        sleep(millis(400));
        project_scripts::stop_all();
        #[cfg(unix)]
        // SAFETY: a signal to this very process, which `headless::run` waits for
        unsafe { libc::kill(libc::getpid(), libc::SIGTERM); }
    });
}

/// The end of a stopped server: when a restart was asked for, its program again in this process. Comes back only when
/// there was none to do, or it could not be done (then said).
pub fn run_again() -> Result {
    if !AGAIN.get() { return Ok(()); }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let program = paths::current_exe().ok_or("The program was not found.")?;
        println!("Starting again.");
        let _ = io::stdout().flush();
        let failed = Command::new(&program).args(env::args_os().skip(1)).exec();
        return Err(format!("Could not start {} again: {failed}", program.display()));
    }
    #[cfg(not(unix))]
    Ok(())
}

// ------------------------------------------------------------------ the log

/// The systemd service this process is the program of: its name, and whether it is the user's own (or the system's).
/// Nothing for a copy started in a terminal, a container, or by a program that is itself in a service.
fn service() -> Option<(String, bool)> {
    let own = env::var("SYSTEMD_EXEC_PID").ok()? == process::id().to_string();
    own.then(|| service_in(&fs::read_to_string("/proc/self/cgroup").ok()?)).flatten()
}

fn service_in(cgroup: &str) -> Option<(String, bool)> {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    let unit = path.rsplit('/').find(|p| p.ends_with(".service") && !p.starts_with("user@"))?;
    Some((unit.to_string(), path.contains("/user@")))
}

/// GET /api/console/logs: the service's log as the system keeps it, the newest last, or the errors chats showed since
/// the start where there is none. Every line is cleaned as the diagnostic report is (no keys, emails or home folder).
pub fn api_logs() -> Value {
    if !crate::remote_host::headless() { return err_json("This fridae is not a server."); }
    let errors: Vec<Value> = cleaned(BUS.recent_errors().into_iter().map(|text| (None, "error", text)).collect());
    match service().and_then(|(unit, users)| journal(&unit, users)) {
        Some(lines) => json!({"ok": true, "from": "journal", "lines": cleaned(lines), "errors": errors}),
        None => json!({"ok": true, "from": "errors", "lines": [], "errors": errors}),
    }
}

type Line = (Option<f64>, &'static str, String);

fn journal(unit: &str, users: bool) -> Option<Vec<Line>> {
    let mut cmd = Command::new("journalctl");
    cmd.args([if users { "--user-unit" } else { "--unit" }, unit, "--no-pager", "--quiet", "--output=json", "--output-fields=MESSAGE,PRIORITY"])
        .arg(format!("--lines={LOG_LINES}"));
    let (out, _, ok) = crate::signin::run_limited(cmd, secs(8))?;
    ok.then(|| journal_lines(&out)).filter(|l| !l.is_empty())
}

fn journal_lines(out: &str) -> Vec<Line> {
    out.lines().filter_map(parse_json).filter_map(|v| {
        // (a message with a byte that is no text comes as numbers)
        let text = match &v["MESSAGE"] {
            Value::Array(bytes) => String::from_utf8_lossy(&bytes.iter().filter_map(|b| b.as_u64().map(|b| b as u8)).collect::<Vec<_>>()).into_owned(),
            other => other.as_str()?.to_string(),
        };
        if text.trim().is_empty() { return None; }
        let at = v.text("__REALTIME_TIMESTAMP").parse::<f64>().ok().map(|us| us / 1e6);
        Some((at, level(v.text("PRIORITY").parse().unwrap_or(6), &text), text))
    }).collect()
}

/// How bad a line is: what the system says, or what a line of the server's own begins with (it writes them all alike).
fn level(priority: u8, text: &str) -> &'static str {
    let low = text.trim_start().to_ascii_lowercase();
    if priority <= 3 || low.starts_with("error") || low.contains("panicked at") { "error" }
    else if priority == 4 || low.starts_with("warning") { "warn" }
    else { "" }
}

fn cleaned(lines: Vec<Line>) -> Vec<Value> {
    let texts = crate::server::clean_lines(lines.iter().map(|(.., t)| clamp_chars(t.trim(), LINE_CHARS)).collect());
    lines.into_iter().zip(texts).map(|((at, level, _), text)| json!({"at": at, "level": level, "text": text})).collect()
}

// ------------------------------------------------------------------ routines

/// GET /api/routines: every routine, as the page lists it. What one is told to do stays out of it.
pub fn routines_get() -> Value {
    let all = routines::api_get();
    let named = |project: &str| projects::list().iter().find(|p| p.str("path").is_some_and(|at| projects::same(at, project))).map(|p| p.text("name").to_string());
    let list: Vec<Value> = all.items("routines").map(|r| json!({
        "id": r["id"], "name": r["name"], "enabled": r["enabled"], "schedule": r["schedule_label"], "project": r.filled("project").and_then(named),
        "last": r["last_run_at"], "next": r["next_run_at"], "status": r["last_status"], "error": r["last_error"], "gave_up": r["circuit_open"],
        "running": !r["running_chat_id"].is_null(), "availability": r["availability"],
    })).collect();
    json!({"ok": true, "routines": list})
}

/// POST /api/routines {action: "toggle" | "run_now" | "stop", id, enabled}. Making and changing one is a Bot's to do.
pub fn routines_post(body: &Value) -> Value {
    let action = body.text("action");
    if !matches!(action, "toggle" | "run_now" | "stop") { return err_json("Unknown action."); }
    let done = routines::api_post(&json!({"action": action, "id": body.text("id"), "enabled": body["enabled"]}));
    if done["ok"] == true { routines_get() } else { done }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_is_read_from_the_process_own_group() {
        let users = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/fridae-headless.service\n";
        assert_eq!(service_in(users), Some(("fridae-headless.service".into(), true)));
        assert_eq!(service_in("0::/system.slice/fridae.service\n"), Some(("fridae.service".into(), false)));
        // a terminal, and a container
        assert_eq!(service_in("0::/user.slice/user-1000.slice/user@1000.service/app.slice/kitty-7.scope\n"), None);
        assert_eq!(service_in("0::/\n"), None);
        assert_eq!(service_in(""), None);
    }

    #[test]
    fn the_journals_lines_keep_their_time_and_say_how_bad_they_are() {
        let out = concat!(
            r#"{"MESSAGE":"Fridae 3.0.41 is running headless","PRIORITY":"6","__REALTIME_TIMESTAMP":"1767000000500000"}"#, "\n",
            r#"{"MESSAGE":"warning: the lock was replaced","PRIORITY":"6","__REALTIME_TIMESTAMP":"1767000001000000"}"#, "\n",
            r#"{"MESSAGE":[111,107,255],"PRIORITY":"3","__REALTIME_TIMESTAMP":"1767000002000000"}"#, "\n",
            r#"{"MESSAGE":"thread 'x' panicked at src/a.rs:1:1","__REALTIME_TIMESTAMP":"1767000003000000"}"#, "\n",
            r#"{"MESSAGE":"  ","PRIORITY":"6"}"#, "\nnot json\n",
        );
        let lines = journal_lines(out);
        assert_eq!(lines.iter().map(|l| l.1).collect::<Vec<_>>(), ["", "warn", "error", "error"]);
        assert_eq!(lines[0].0, Some(1767000000.5));
        assert_eq!(lines[2].2, "ok\u{fffd}");
    }

    #[test]
    fn the_log_shows_no_way_in() {
        let token = "0123456789abcdef".repeat(4);
        let given = [
            format!("  Sign-in link: http://10.0.0.5:47528/?t={token}"), format!("Access token: {token}"),
            "  Nothing is paired yet. Type this pairing code: ABCDE-FGHJK (works once, for 10 minutes).".into(),
            "Signed in as someone@example.com".into(),
        ];
        let said = cleaned(given.into_iter().map(|t| (None, "", t)).collect());
        let all = said.iter().map(|l| l.text("text")).collect::<Vec<_>>().join("\n");
        for secret in [token.as_str(), "ABCDE", "FGHJK", "someone"] { assert!(!all.contains(secret), "{all}"); }
        assert!(all.contains("Sign-in link: http://10.0.0.5:47528/") && all.contains("(works once, for 10 minutes)"), "{all}");
    }

    #[test]
    fn a_restart_waits_until_nothing_works_twice_in_a_row() {
        let looks = std::cell::Cell::new(0);
        // free, busy again (one chat started the next), then free for good
        let free = || { looks.set(looks.get() + 1); [true, false, true, true][looks.get() - 1] };
        assert!(idle_before(|| true, free, Duration::ZERO));
        assert_eq!(looks.get(), 4);
        // called off while something works
        let left = std::cell::Cell::new(3);
        assert!(!idle_before(|| { left.set(left.get() - 1); left.get() > 0 }, || false, Duration::ZERO));
    }

    #[test]
    fn only_a_server_is_restarted_or_read() {
        // (the tests' process is no server)
        for r in [api_get(), api_logs(), api_restart(&json!({"when": "now"}))] { assert_eq!(r["ok"], false, "{r}"); }
        assert!(run_again().is_ok(), "nothing was asked for");
    }

    #[test]
    fn a_routine_is_listed_switched_and_never_changed_from_the_page() {
        let made = routines::api_post(&json!({"action": "create", "name": "Console look", "prompt": "a private task", "schedule": "daily at 9am"}));
        let id = made["routines"][0].text("id").to_string();
        let of = |v: &Value| v.items("routines").find(|r| r.text("id") == id).cloned().unwrap();
        let seen = of(&routines_get());
        assert_eq!((seen.text("name"), &seen["enabled"], &seen["running"]), ("Console look", &json!(true), &json!(false)));
        assert!(!seen.text("schedule").is_empty() && !seen.to_string().contains("private task"), "{seen}");
        assert_eq!(of(&routines_post(&json!({"action": "toggle", "id": id, "enabled": false})))["enabled"], false);
        for action in ["delete", "update", "create", ""] {
            assert_eq!(routines_post(&json!({"action": action, "id": id, "name": "Other"}))["ok"], false, "{action}");
        }
        assert_eq!(of(&routines_get()).text("name"), "Console look");
        routines::api_post(&json!({"action": "delete", "id": id}));
    }
}
