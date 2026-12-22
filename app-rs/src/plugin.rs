//! Local HTTP bridge to the Fridae Roblox Studio plugin (`studio/plugin/FridaeStudios.lua`).

use crate::paths::Start;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tiny_http::{Method, Server};

use crate::{
    agents,
    paths::{self, PATHS},
    server::{body_json, forbidden, head, is_local, send_json},
};

pub const PORT: u16 = 34931;
const FILE_NAME: &str = "FridaeStudios.rbxmx";
/// Bump only when `studio/plugin/FridaeStudios.lua` changes (prompts users to update & restart Studio).
const PLUGIN_VERSION: &str = "2.9.4";
const BEGIN_WAIT: Duration = Duration::from_secs(2);
/// Max sync body: covers `MAX_SOURCE` (1.9MB encoded) + 400KB page budget + logs/results.
const BODY_MOST: u64 = 8_000_000;

#[derive(Default)]
struct Live {
    listening: bool,
    seen: HashMap<String, f64>,
    place: Value,
    version: String,
    selection: Value,
    logs: Vec<Value>,
    seq: u64,
    commands: Vec<Value>,
    next_id: u64,
    results: HashMap<u64, Value>,
    waiting: HashSet<u64>,
    chats: Value,
    poll_waiting: usize,
    poll_gen: u64,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();
static SYNC_WAKE: Condvar = Condvar::new();

pub fn wake_sync() { SYNC_WAKE.notify_all(); }

fn with<T>(f: impl FnOnce(&mut Live) -> T) -> T {
    f(LIVE.lock().unwrap().get_or_insert_with(Live::default))
}

fn token() -> String {
    paths::setting("plugin_token").as_str().unwrap_or("").to_string()
}

fn plugin_file() -> Option<PathBuf> {
    let os = if cfg!(target_os = "macos") { "macos" } else if cfg!(windows) { "windows" } else { "linux" };
    let user = std::env::var("USER").unwrap_or_default();
    plugin_file_for(os, &paths::home_dir(), std::env::var_os("LOCALAPPDATA").map(PathBuf::from), &user)
}

fn plugin_file_for(os: &str, home: &Path, local: Option<PathBuf>, user: &str) -> Option<PathBuf> {
    let folder = match os {
        "macos" => home.join("Documents/Roblox/Plugins"),
        "windows" => local.filter(|l| !l.as_os_str().is_empty())?.join("Roblox/Plugins"),
        _ => {
            let drive = home.join(".var/app/org.vinegarhq.Vinegar/data/vinegar/prefixes/studio/drive_c");
            if user.is_empty() || !drive.is_dir() { return None; }
            drive.join("users").join(user).join("AppData/Local/Roblox/Plugins")
        }
    };
    Some(folder.join(FILE_NAME))
}

fn no_plugin_folder(os: &str) -> &'static str {
    match os {
        "windows" => "Roblox Studio's plugins folder could not be found: LOCALAPPDATA is not set for this app.",
        "macos" => "Roblox Studio's plugins folder could not be found.",
        _ => paths::NO_STUDIO_HERE,
    }
}

pub fn studio_here() -> bool { paths::STUDIO_HERE || plugin_file().is_some() }

fn read_plugin_version(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()?
        .split("local VERSION = \"").nth(1)?
        .split('"').next()
        .map(str::to_string)
}

fn installed_version_at(path: Option<&Path>) -> Option<String> {
    let path = path?;
    type Cache = (PathBuf, crate::store_util::FileSig, Option<String>);
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let sig = crate::store_util::FileSig::of(path);
    if !sig.exists {
        return None;
    }
    {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = guard.as_ref()
            && c.0 == path
            && c.1 == sig
            && !(cfg!(test) && sig.coarse_and_recent())
        {
            return c.2.clone();
        }
    }
    let ver = read_plugin_version(path);
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((path.to_path_buf(), sig, ver.clone()));
    ver
}

fn live_connected(l: &Live, now: f64) -> bool {
    l.poll_waiting > 0 || l.seen.get("Edit").is_some_and(|t| now - t < 6.0)
}

fn studio_allowed() -> bool {
    if !crate::extensions::job("roblox", "studio-bridge"){return false}
    if std::env::var_os("FRIDAE_NO_STUDIO").is_some_and(|v| !v.is_empty()) { return false; }
    #[cfg(test)]
    if !TEST_STUDIO.with(|s| s.get()) { return false; }
    true
}

pub fn connected() -> bool {
    studio_allowed() && with(|l| live_connected(l, paths::now_secs()))
}

#[cfg(test)]
thread_local! {
    static TEST_STUDIO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn running_current() -> bool { studio_allowed() && with(|l| live_connected(l, paths::now_secs()) && l.version == PLUGIN_VERSION) }

pub fn status() -> Value {
    let pfile = plugin_file();
    let here = paths::STUDIO_HERE || pfile.is_some();
    let installed = installed_version_at(pfile.as_deref());
    let allowed = studio_allowed();
    let (listening, live, selection, place, running, errors) = with(|l| {
        let now = paths::now_secs();
        let live = allowed && live_connected(l, now);
        let recent = l.logs.iter().filter(|e| e["level"] == "error" && now - e["t"].as_f64().unwrap_or(0.0) < 300.0).count();
        (l.listening, live, if live { l.selection.clone() } else { Value::Null }, if live { l.place.clone() } else { Value::Null }, if live { l.version.clone() } else { String::new() }, recent)
    });
    json!({
        "installed": installed.is_some(), "installed_version": installed,
        "current": installed.as_deref() == Some(PLUGIN_VERSION), "wanted_version": PLUGIN_VERSION,
        "listening": listening, "connected": live, "running_version": running,
        "place": place, "selection": selection,
        "recent_errors": errors, "studio_running": !live && installed.is_some() && studio_running(),
        "studio_here": here, "studio_note": if here { "" } else { paths::NO_STUDIO_HERE },
    })
}

fn studio_running() -> bool {
    static CACHE: Mutex<(Option<Instant>, bool, bool)> = Mutex::new((None, false, false));
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let (fresh, val) = (c.0.is_some_and(|at| at.elapsed().as_secs() < 60), c.1);
    if !fresh && !c.2 {
        c.2 = true;
        drop(c);
        thread::spawn(|| {
            let yes = studio_running_now();
            *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = (Some(Instant::now()), yes, false);
        });
    }
    val
}

fn studio_running_now() -> bool {
    if !cfg!(windows) {
        return std::process::Command::new("pgrep").args(["-x", "RobloxStudio"]).run_output().is_ok_and(|o| o.status.success());
    }
    let mut cmd = std::process::Command::new("tasklist");
    cmd.args(["/FI", "IMAGENAME eq RobloxStudioBeta.exe", "/NH"]);
    paths::quiet(&mut cmd);
    cmd.run_output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("RobloxStudioBeta"))
}

pub fn install() -> Result<String, String> {
    let source = fs::read_to_string(PATHS.kit.join("studio/plugin/FridaeStudios.lua"))
        .map_err(|e| format!("The plugin file is missing from the program: {e}"))?;
    let mut secret = token();
    if secret.len() < 32 {
        secret = paths::random_hex(3);
        paths::update_config(|cfg| cfg.insert("plugin_token".into(), json!(secret)));
    }
    let source = source.replace("{{TOKEN}}", &secret).replace("{{PORT}}", &PORT.to_string()).replace("{{VERSION}}", PLUGIN_VERSION);
    if source.contains("]]>") { return Err("The plugin source cannot be packaged.".into()); }
    let model = format!(
        "<roblox version=\"4\">\n<Item class=\"Script\" referent=\"RBX0\">\n<Properties>\n<string name=\"Name\">FridaeStudios</string>\n<ProtectedString name=\"Source\"><![CDATA[{source}]]></ProtectedString>\n</Properties>\n</Item>\n</roblox>\n"
    );
    let path = plugin_file().ok_or_else(|| no_plugin_folder(std::env::consts::OS).to_string())?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Could not create Studio's plugins folder: {e}"))?;
    }
    fs::write(&path, model).map_err(|e| format!("Could not write the plugin: {e}"))?;
    Ok(path.display().to_string())
}

pub fn remove() -> bool { plugin_file().is_some_and(|f| fs::remove_file(f).is_ok()) }

pub fn context_note(after: u64) -> (String, u64) {
    if !connected() { return (String::new(), after); }
    with(|l| {
        let mut lines = Vec::new();
        let count = l.selection["count"].as_u64().unwrap_or(0);
        if count > 0 {
            lines.push(format!("Selected in Studio right now ({count}):"));
            for item in l.selection["items"].as_array().into_iter().flatten() {
                let detail = item["detail"].as_str().map(|d| format!(", {d}")).unwrap_or_default();
                lines.push(format!("- {} ({}{detail})", item["path"].as_str().unwrap_or(""), item["class"].as_str().unwrap_or("")));
            }
            if count > 12 { lines.push(format!("- and {} more", count - 12)); }
        } else {
            lines.push("Nothing is selected in Studio right now.".to_string());
        }
        let fresh: Vec<&Value> = l.logs.iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).collect();
        if crate::extensions::option("studioLogs") && !fresh.is_empty() {
            lines.push(format!("New in Studio's output since your last turn ({} lines, newest last):", fresh.len()));
            for e in fresh.iter().rev().take(15).rev() {
                lines.push(format!("- [{} {}] {}", e["dm"].as_str().unwrap_or(""), e["level"].as_str().unwrap_or(""), e["text"].as_str().unwrap_or("")));
            }
        }
        (format!("\n\n[Studio right now, from the Fridae plugin. {}]", lines.join("\n")), l.seq)
    })
}

pub fn begin(since: f64) { let _ = request_for(json!({"kind": "begin", "since": since}), BEGIN_WAIT); }

pub fn pin(since: f64) { let _ = request_for(json!({"kind": "begin", "since": since, "pin": true}), BEGIN_WAIT); }

fn request(command: Value, secs: u64) -> Result<Value, String> {
    request_for(command, Duration::from_secs(secs))
}

fn request_for(mut command: Value, wait: Duration) -> Result<Value, String> {
    if !connected() {
        return Err("Studio is not connected. Open Studio with the Fridae plugin installed.".to_string());
    }
    let id = with(|l| {
        l.next_id += 1;
        let id = l.next_id;
        command["id"] = json!(id);
        l.commands.push(command);
        l.waiting.insert(id);
        id
    });
    SYNC_WAKE.notify_all();
    let deadline = Instant::now() + wait;
    let mut guard = LIVE.lock().unwrap();
    loop {
        if let Some(r) = guard.as_mut().and_then(|l| l.results.remove(&id)) {
            if let Some(l) = guard.as_mut() { l.waiting.remove(&id); }
            return Ok(r);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            if let Some(l) = guard.as_mut() {
                l.waiting.remove(&id);
                l.commands.retain(|c| c["id"] != id);
            }
            return Err("Studio did not answer in time.".to_string());
        }
        guard = ANSWERED.wait_timeout(guard, left).unwrap().0;
    }
}

fn answer_of(r: Value) -> Result<Value, String> {
    let result = r["result"].clone();
    match result["error"].as_str() {
        Some("unknown request") => Err("Studio's Fridae plugin is an older copy that cannot do this. Update the plugin in Setup and restart Studio.".to_string()),
        Some(e) => Err(format!("Studio's Fridae plugin failed: {e}")),
        None if r["ok"] != true => Err("Studio's Fridae plugin failed.".to_string()),
        None => Ok(result),
    }
}

pub fn has_pin(at: f64) -> Result<Value, String> {
    answer_of(request(json!({"kind": "has_pin", "at": at}), 30)?)
}

pub fn sources() -> Result<Value, String> {
    let token = paths::random_hex(1);
    let (mut from, mut scripts) = (1u64, Vec::new());
    for _ in 0..10_000 {
        let page = answer_of(request(json!({"kind": "sources", "token": token, "from": from, "budget": 400_000}), 60)?)?;
        scripts.extend(page["scripts"].as_array().cloned().unwrap_or_default());
        match page["next"].as_u64() {
            Some(n) if n > from => from = n,
            Some(_) => return Err("Studio's Fridae plugin sent the scripts out of order.".to_string()),
            None => {
                let total = page["total"].as_u64().unwrap_or(scripts.len() as u64);
                if total != scripts.len() as u64 {
                    return Err(format!("Studio's Fridae plugin sent {} of its {total} scripts.", scripts.len()));
                }
                return Ok(json!({"place": page["place"], "scripts": scripts}));
            }
        }
    }
    Err("Studio's Fridae plugin sent too many pages of scripts.".to_string())
}

pub fn revert(since: f64) -> Value { revert_within(since, 40, false) }

pub fn revert_within(since: f64, secs: u64, exact: bool) -> Value {
    let r = match request(json!({"kind": "revert", "since": since, "exact": exact}), secs) {
        Ok(r) => r,
        Err(e) => return json!({"ok": false, "text": e}),
    };
    let res = &r["result"];
    let (undone, scripts, blocked) = (res["undone"].as_u64().unwrap_or(0), res["scripts"].as_u64().unwrap_or(0), res["blocked"].as_str());
    let put_back = match scripts {
        0 => String::new(),
        1 => " 1 script was put back as it was.".to_string(),
        n => format!(" {n} scripts were put back as they were."),
    };
    let text = match (undone, blocked) {
        _ if res["no_snapshot"] == true => "Studio no longer has its copy of the scripts from then, so nothing was undone there.".to_string(),
        (0, Some(top)) => format!("Nothing was undone: the newest step in Studio's history is \"{top}\", which is not the agent's. Undo that yourself with Ctrl+Z, then try again."),
        (n, Some(top)) => format!("Undid {n} step(s), then stopped at \"{top}\", which is not the agent's. Scripts were left alone. Undo that step yourself with Ctrl+Z, then try again."),
        (0, None) if scripts == 0 && exact => "Nothing there had changed since then.".to_string(),
        (0, None) if scripts == 0 => "There was nothing of the agent's to undo from this turn.".to_string(),
        (0, None) => format!("No steps to undo.{put_back}"),
        (n, None) => format!("Undid {n} step(s) in Studio.{put_back} Ctrl+Y brings the steps back, but not the script text."),
    };
    json!({"ok": r["ok"] == true && res["error"].is_null(), "undone": undone, "scripts": scripts, "blocked": blocked,
           "no_snapshot": res["no_snapshot"] == true, "text": text})
}

fn sync_wait(body: &Value, wait: Duration, push_only: bool) -> Value {
    struct PollGuard;
    impl Drop for PollGuard {
        fn drop(&mut self) {
            if let Ok(mut g) = LIVE.lock()
                && let Some(l) = g.as_mut()
            {
                l.poll_waiting = l.poll_waiting.saturating_sub(1);
            }
        }
    }
    let dm = body["dm"].as_str().unwrap_or("Edit").to_string();
    let is_edit = dm == "Edit";
    let (commands, chats) = {
        let mut g = LIVE.lock().unwrap();
        let l = g.get_or_insert_with(Live::default);
        l.seen.insert(dm.clone(), paths::now_secs());
        if is_edit {
            l.place = body["place"].clone();
            l.version = body["version"].as_str().unwrap_or("").to_string();
            if body["selection"].is_object() { l.selection = body["selection"].clone(); }
        }
        for e in body["logs"].as_array().into_iter().flatten() {
            l.seq += 1;
            let seq = l.seq;
            l.logs.push(json!({"seq": seq, "dm": dm, "level": e["level"], "text": e["text"], "t": e["t"]}));
        }
        let extra = l.logs.len().saturating_sub(400);
        l.logs.drain(..extra);
        let mut had_results = false;
        for r in body["results"].as_array().into_iter().flatten() {
            if let Some(id) = r["id"].as_u64().filter(|id| l.waiting.contains(id)) {
                l.results.insert(id, r.clone());
                had_results = true;
            }
        }
        if had_results { ANSWERED.notify_all(); }
        if !push_only && is_edit {
            l.poll_gen = l.poll_gen.wrapping_add(1);
            let my_gen = l.poll_gen;
            SYNC_WAKE.notify_all();
            if l.commands.is_empty() && !wait.is_zero() && !agents::shutting() {
                l.poll_waiting += 1;
                drop(g);
                let _pg = PollGuard;
                let deadline = Instant::now() + wait;
                let mut g = LIVE.lock().unwrap();
                while g.as_ref().is_some_and(|l| l.commands.is_empty() && l.poll_gen == my_gen) && !agents::shutting() {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() { break; }
                    g = SYNC_WAKE.wait_timeout(g, left).unwrap().0;
                }
                let l = g.get_or_insert_with(Live::default);
                l.seen.insert(dm, paths::now_secs());
                let cmds = if l.poll_gen == my_gen { std::mem::take(&mut l.commands) } else { Vec::new() };
                (cmds, l.chats.clone())
            } else {
                (std::mem::take(&mut l.commands), l.chats.clone())
            }
        } else {
            (Vec::new(), l.chats.clone())
        }
    };
    json!({"commands": commands, "agents": if chats.is_array() { chats } else { json!([]) }})
}

#[cfg(test)]
fn sync(body: &Value) -> Value { sync_wait(body, Duration::ZERO, false) }

fn sync_params(url: &str) -> (bool, Duration) {
    let Some((_, q)) = url.split_once('?') else { return (false, Duration::ZERO) };
    let push = q.split('&').any(|p| p == "push=1" || p == "push=true");
    let wait = if push {
        Duration::ZERO
    } else {
        q.split('&')
            .filter_map(|p| p.strip_prefix("wait=")?.parse::<f64>().ok())
            .find(|&s| s.is_finite() && s > 0.0)
            .map_or(Duration::ZERO, |s| Duration::from_secs_f64(s.min(15.0)))
    };
    (push, wait)
}

fn chats_now() {
    let chats: Vec<Value> = agents::agents().iter().map(|a| json!({"name": a.name(), "busy": a.busy()})).collect();
    with(|l| l.chats = json!(chats));
}

pub fn start() {
    let Ok(bound) = std::net::TcpListener::bind(("127.0.0.1", PORT)) else { return };
    crate::remote_common::no_delay(&bound);
    let Ok(server) = Server::from_listener(bound, None) else { return };
    with(|l| l.listening = true);
    let server = Arc::new(server);
    let (tx, rx) = std::sync::mpsc::sync_channel::<tiny_http::Request>(32);
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..8 {
        let rx = rx.clone();
        thread::spawn(move || loop {
            let req = { rx.lock().unwrap().recv() };
            let Ok(mut req) = req else { break };
            let secret = token();
            let url = req.url().to_string();
            let path = url.split('?').next().unwrap_or("");
            let allowed = studio_allowed() && is_local(&req) && secret.len() >= 32 && crate::remote_common::same(&head(&req, "X-Fridae"), &secret)
                && *req.method() == Method::Post && path == "/plugin/sync";
            let resp = if allowed {
                let body = body_json(&mut req, BODY_MOST);
                let (push_only, wait) = sync_params(&url);
                send_json(sync_wait(&body, wait, push_only))
            } else {
                forbidden()
            };
            let _ = req.respond(resp);
            if allowed { chats_now(); }
        });
    }
    thread::spawn(move || {
        while let Ok(req) = server.recv() {
            if tx.send(req).is_err() { break; }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /* the tests that sync share Studio's one live state (its queued commands): they take turns, or one drains what
       another queued */
    static TURN: Mutex<()> = Mutex::new(());
    fn my_turn() -> std::sync::MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn only_answers_someone_waits_for_are_kept() {
        let _turn = my_turn();
        with(|l| {
            l.waiting.insert(424_242);
        });
        sync(&json!({"dm": "Play", "results": [{"id": 424_242, "ok": true}, {"id": 999_999_999, "ok": true}]}));
        let (kept, stray) = with(|l| (l.results.remove(&424_242).is_some(), l.results.contains_key(&999_999_999)));
        with(|l| {
            l.waiting.remove(&424_242);
        });
        assert!(kept, "the answer to a waiting request is kept");
        assert!(!stray, "an answer nobody asked for is dropped");
    }

    #[test]
    fn a_turn_waits_for_studio_to_take_its_snapshot_but_never_long() {
        let _turn = my_turn();
        // no Studio: at once
        let began = Instant::now();
        begin(1.0);
        assert!(began.elapsed() < Duration::from_millis(100));
        // a Studio that answers: the turn goes on once it has; one that does not: after BEGIN_WAIT
        sync(&json!({"dm": "Edit"}));
        let waiter = thread::spawn(|| {
            TEST_STUDIO.with(|s| s.set(true));
            let began = Instant::now();
            begin(777_001.5);
            let answered = began.elapsed();
            let began = Instant::now();
            pin(777_002.5);
            (answered, began.elapsed())
        });
        let mut id = None;
        let looking = Instant::now();
        while id.is_none() {
            assert!(looking.elapsed() < Duration::from_secs(5), "the turn's begin never reached Studio");
            let reply = sync(&json!({"dm": "Edit"}));
            id = reply["commands"].as_array().into_iter().flatten().find(|c| c["since"] == 777_001.5).and_then(|c| c["id"].as_u64());
            thread::sleep(Duration::from_millis(20));
        }
        thread::sleep(Duration::from_millis(200));
        sync(&json!({"dm": "Edit", "results": [{"id": id, "ok": true, "result": {"ok": true}}]}));
        let (answered, unanswered) = waiter.join().unwrap();
        assert!(answered >= Duration::from_millis(200) && answered < BEGIN_WAIT, "{answered:?}");
        assert!(unanswered >= BEGIN_WAIT && unanswered < BEGIN_WAIT + Duration::from_secs(1), "{unanswered:?}");
        assert!(with(|l| l.commands.iter().all(|c| c["since"] != 777_002.5)), "the unanswered one is not sent later");
        assert!(BODY_MOST >= 1_900_000 + 400_000 + 1_000_000, "a page with the largest script the plugin sends fits");
    }

    #[test]
    fn a_missing_plugins_folder_is_named_for_the_system() {
        assert_eq!(no_plugin_folder("linux"), paths::NO_STUDIO_HERE);
        let w = no_plugin_folder("windows");
        assert!(!w.contains("Linux") && w.contains("LOCALAPPDATA"), "{w}");
        assert!(!no_plugin_folder("macos").contains("Linux"));
    }

    #[test]
    fn the_plugin_goes_to_each_systems_studio_and_never_to_the_current_folder() {
        let home = paths::test_dir("plugin-file");
        let mac = plugin_file_for("macos", &home, None, "a").unwrap();
        assert_eq!(mac, home.join("Documents").join("Roblox").join("Plugins").join(FILE_NAME));
        assert_eq!(plugin_file_for("windows", &home, None, "a"), None, "no LOCALAPPDATA: no relative path");
        assert_eq!(plugin_file_for("windows", &home, Some(PathBuf::from("C:/L")), "a"), Some(PathBuf::from("C:/L").join("Roblox").join("Plugins").join(FILE_NAME)));
        assert_eq!(plugin_file_for("linux", &home, None, "a"), None, "Linux without Vinegar: no Studio");
        let drive = home.join(".var/app/org.vinegarhq.Vinegar/data/vinegar/prefixes/studio/drive_c");
        fs::create_dir_all(&drive).unwrap();
        assert_eq!(plugin_file_for("linux", &home, None, "a"), Some(drive.join("users").join("a").join("AppData").join("Local").join("Roblox").join("Plugins").join(FILE_NAME)));
        assert_eq!(plugin_file_for("linux", &home, None, ""), None);
    }

    #[test]
    fn push_only_sync_delivers_selection_and_logs_without_taking_commands() {
        let _turn = my_turn();
        let mut g = LIVE.lock().unwrap();
        let l = g.get_or_insert_with(Live::default);
        l.commands.push(json!({"id": 77_001, "op": "ping"}));
        drop(g);
        let reply = sync_wait(
            &json!({"dm": "Edit", "selection": {"count": 1, "items": [{"name": "Spawn", "class": "SpawnLocation", "path": "Workspace.Spawn"}]}, "logs": [{"level": "error", "text": "push err", "t": 1.0}]}),
            Duration::from_secs(5),
            true,
        );
        assert_eq!(reply["commands"], json!([]), "push=1 must not drain queued commands");
        let (sel, has_cmd) = with(|l| (l.selection.clone(), l.commands.iter().any(|c| c["id"] == 77_001)));
        assert_eq!(sel["count"], 1);
        assert!(has_cmd, "queued command stays for the main poll loop");
        with(|l| {
            l.commands.retain(|c| c["id"] != 77_001);
        });
    }
}
