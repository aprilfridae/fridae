//! The link to the Fridae plugin inside Roblox Studio.
//!
//! The plugin (studio/plugin/FridaeStudios.lua) calls this app on a fixed local
//! port about once a second. It reports what is selected and any errors in the
//! output, and collects the few fixed requests the app may make of it (undoing
//! an agent's turn). The secret it sends was written into the plugin file when
//! the app installed it.

use crate::paths::Start;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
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
/// The plugin's own version. Raise it only when studio/plugin/FridaeStudios.lua changes: that is what asks
/// people to update the plugin and restart Studio, so it must not move with every app release.
const PLUGIN_VERSION: &str = "2.9.4";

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
    /// The requests still waiting for Studio's answer: only theirs are kept (an answer nobody waits for is dropped).
    waiting: std::collections::HashSet<u64>,
    /// The chats the plugin shows, as of the last answer (`chats_now`, looked at after each answer is sent).
    chats: Value,
    /// Number of Studio Edit long-poll requests currently parked waiting for commands.
    poll_waiting: usize,
    /// Generation of the newest Edit long-poll so superseded polls wake and exit without stealing commands.
    poll_gen: u64,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();
static SYNC_WAKE: Condvar = Condvar::new();

pub fn wake_sync() {
    SYNC_WAKE.notify_all();
}

fn with<T>(f: impl FnOnce(&mut Live) -> T) -> T {
    f(LIVE.lock().unwrap().get_or_insert_with(Live::default))
}

fn token() -> String {
    paths::setting("plugin_token").as_str().unwrap_or("").to_string()
}

/// Studio's local plugins folder's copy of the plugin, or None where there is no Studio to load it (Linux without
/// Vinegar). Never a path relative to the current folder.
fn plugin_file() -> Option<PathBuf> {
    let os = if cfg!(target_os = "macos") { "macos" } else if cfg!(windows) { "windows" } else { "linux" };
    let user = std::env::var("USER").unwrap_or_default();
    plugin_file_for(os, &paths::home_dir(), std::env::var_os("LOCALAPPDATA").map(PathBuf::from), &user)
}

/// `plugin_file` for a system: Windows `%LOCALAPPDATA%\Roblox\Plugins`, a Mac `~/Documents/Roblox/Plugins`. Linux has
/// no Studio of its own; when Vinegar (the Flatpak that runs Studio under Wine) has made its Studio prefix, the plugin
/// goes into that prefix's Windows folder, since the plugin only talks to 127.0.0.1, which works from Wine.
fn plugin_file_for(os: &str, home: &std::path::Path, local: Option<PathBuf>, user: &str) -> Option<PathBuf> {
    let folder = match os {
        "macos" => home.join("Documents").join("Roblox").join("Plugins"),
        "windows" => local.filter(|l| !l.as_os_str().is_empty())?.join("Roblox").join("Plugins"),
        _ => {
            let drive = home.join(".var/app/org.vinegarhq.Vinegar/data/vinegar/prefixes/studio/drive_c");
            if user.is_empty() || !drive.is_dir() {
                return None;
            }
            drive.join("users").join(user).join("AppData").join("Local").join("Roblox").join("Plugins")
        }
    };
    Some(folder.join(FILE_NAME))
}

/// Why there is no plugins folder to install into, in the words for each system.
fn no_plugin_folder(os: &str) -> &'static str {
    match os {
        "windows" => "Roblox Studio's plugins folder could not be found: LOCALAPPDATA is not set for this app.",
        "macos" => "Roblox Studio's plugins folder could not be found.",
        _ => paths::NO_STUDIO_HERE,
    }
}

/// Whether Roblox Studio can be used on this computer: Windows and macOS, or Linux with Vinegar's Studio.
pub fn studio_here() -> bool {
    paths::STUDIO_HERE || plugin_file().is_some()
}

fn installed_version() -> Option<String> {
    let path = plugin_file()?;
    let sig = fs::metadata(&path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
    #[cfg(not(test))]
    {
        type Cache = (PathBuf, Option<(std::time::SystemTime, u64)>, Option<String>);
        static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
        if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && c.0 == path
            && c.1 == sig
            && sig.is_some()
        {
            return c.2.clone();
        }
        let ver = fs::read_to_string(&path).ok().and_then(|t| t.split("local VERSION = \"").nth(1).and_then(|r| r.split('"').next()).map(str::to_string));
        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((path, sig, ver.clone()));
        return ver;
    }
    #[cfg(test)]
    {
        let _ = sig;
        let text = fs::read_to_string(&path).ok()?;
        let rest = text.split("local VERSION = \"").nth(1)?;
        Some(rest.split('"').next()?.to_string())
    }
}

/// Studio's edit session has spoken to us in the last few seconds (or is currently holding a long-poll).
pub fn connected() -> bool {
    // FRIDAE_NO_STUDIO: this copy of the app leaves any open Studio alone, its plugin included
    if std::env::var_os("FRIDAE_NO_STUDIO").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    // (tests: only on a thread that says it is talking to a Studio of its own, so no other test's turn waits for one)
    #[cfg(test)]
    if !TEST_STUDIO.with(|s| s.get()) {
        return false;
    }
    with(|l| l.poll_waiting > 0 || l.seen.get("Edit").is_some_and(|t| paths::now_secs() - t < 6.0))
}

#[cfg(test)]
thread_local! {
    static TEST_STUDIO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Studio is running this app's own copy of the plugin (older copies keep only one checkpoint's scripts).
pub fn running_current() -> bool {
    connected() && with(|l| l.version == PLUGIN_VERSION)
}

/// What the window shows about the plugin.
pub fn status() -> Value {
    let installed = installed_version();
    let (listening, selection, place, running, errors) = with(|l| {
        let recent = l.logs.iter().filter(|e| e["level"] == "error" && paths::now_secs() - e["t"].as_f64().unwrap_or(0.0) < 300.0).count();
        (l.listening, l.selection.clone(), l.place.clone(), l.version.clone(), recent)
    });
    let live = connected();
    json!({
        "installed": installed.is_some(), "installed_version": installed, "current": installed.as_deref() == Some(PLUGIN_VERSION), "wanted_version": PLUGIN_VERSION,
        "listening": listening, "connected": live, "running_version": if live { running } else { String::new() },
        "place": if live { place } else { Value::Null }, "selection": if live { selection } else { Value::Null }, "recent_errors": errors,
        "studio_running": !live && installed.is_some() && studio_running(),
        // Linux: no Studio, so the window says so instead of offering the plugin
        "studio_here": studio_here(), "studio_note": if studio_here() { "" } else { paths::NO_STUDIO_HERE },
    })
}

fn studio_running() -> bool {
    // asked every few seconds while the window is open: keep for 60 seconds and refresh off the HTTP handler
    static CACHE: std::sync::Mutex<(Option<std::time::Instant>, bool, bool)> = std::sync::Mutex::new((None, false, false));
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let fresh = c.0.is_some_and(|at| at.elapsed().as_secs() < 60);
    let val = c.1;
    if !fresh && !c.2 {
        c.2 = true;
        drop(c);
        thread::spawn(|| {
            let yes = studio_running_now();
            let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            c.0 = Some(Instant::now());
            c.1 = yes;
            c.2 = false;
        });
    }
    val
}

fn studio_running_now() -> bool {
    // Studio writes this launcher when its connector is on; whether Studio itself is open matters only for the hint we show
    if !cfg!(windows) {
        return std::process::Command::new("pgrep").args(["-x", "RobloxStudio"]).run_output().map(|o| o.status.success()).unwrap_or(false);
    }
    let mut cmd = std::process::Command::new("tasklist");
    cmd.args(["/FI", "IMAGENAME eq RobloxStudioBeta.exe", "/NH"]);
    paths::quiet(&mut cmd);
    cmd.run_output().map(|o| String::from_utf8_lossy(&o.stdout).contains("RobloxStudioBeta")).unwrap_or(false)
}

/// Put the plugin into Studio's local plugins folder. Studio loads it the next time it starts.
pub fn install() -> Result<String, String> {
    let source = fs::read_to_string(PATHS.kit.join("studio").join("plugin").join("FridaeStudios.lua")).map_err(|e| format!("The plugin file is missing from the program: {e}"))?;
    let mut secret = token();
    if secret.len() < 32 {
        secret = paths::random_hex(3);
        paths::update_config(|cfg| cfg.insert("plugin_token".into(), json!(secret)));
    }
    let source = source.replace("{{TOKEN}}", &secret).replace("{{PORT}}", &PORT.to_string()).replace("{{VERSION}}", PLUGIN_VERSION);
    if source.contains("]]>") {
        return Err("The plugin source cannot be packaged.".into());
    }
    let model = format!(
        "<roblox version=\"4\">\n<Item class=\"Script\" referent=\"RBX0\">\n<Properties>\n<string name=\"Name\">FridaeStudios</string>\n<ProtectedString name=\"Source\"><![CDATA[{source}]]></ProtectedString>\n</Properties>\n</Item>\n</roblox>\n"
    );
    let Some(path) = plugin_file() else { return Err(no_plugin_folder(std::env::consts::OS).into()) };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Could not create Studio's plugins folder: {e}"))?;
    }
    fs::write(&path, model).map_err(|e| format!("Could not write the plugin: {e}"))?;
    Ok(path.display().to_string())
}

pub fn remove() -> bool {
    plugin_file().is_some_and(|f| fs::remove_file(f).is_ok())
}

/// A note for the agent about Studio right now: the selection, and errors since `after`.
/// Returns the note and the newest log number it covered.
pub fn context_note(after: u64) -> (String, u64) {
    if !connected() {
        return (String::new(), after);
    }
    with(|l| {
        let mut lines: Vec<String> = Vec::new();
        let count = l.selection["count"].as_u64().unwrap_or(0);
        if count > 0 {
            lines.push(format!("Selected in Studio right now ({count}):"));
            for item in l.selection["items"].as_array().into_iter().flatten() {
                let detail = item["detail"].as_str().map(|d| format!(", {d}")).unwrap_or_default();
                lines.push(format!("- {} ({}{detail})", item["path"].as_str().unwrap_or(""), item["class"].as_str().unwrap_or("")));
            }
            if count > 12 {
                lines.push(format!("- and {} more", count - 12));
            }
        } else {
            lines.push("Nothing is selected in Studio right now.".to_string());
        }
        let fresh: Vec<&Value> = l.logs.iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).collect();
        if !fresh.is_empty() {
            lines.push(format!("New in Studio's output since your last turn ({} lines, newest last):", fresh.len()));
            for e in fresh.iter().rev().take(15).rev() {
                lines.push(format!("- [{} {}] {}", e["dm"].as_str().unwrap_or(""), e["level"].as_str().unwrap_or(""), e["text"].as_str().unwrap_or("")));
            }
        }
        (format!("\n\n[Studio right now, from the Fridae plugin. {}]", lines.join("\n")), l.seq)
    })
}

/// How long a turn waits for Studio to say it has taken its snapshot (it asks every quarter second while
/// connected): a Studio that is busy or gone holds a turn up no longer than this.
const BEGIN_WAIT: Duration = Duration::from_secs(2);

/// Tell the plugin a turn is beginning, so it remembers every script's text as it is now, and wait (`BEGIN_WAIT` at
/// most) for it to say it has: the turn's first change to a script must not come before the snapshot. Nothing when
/// Studio is not connected. Never call it holding a chat's lock: the answer comes through `sync`, which reads the
/// chats.
pub fn begin(since: f64) {
    let _ = request_for(json!({"kind": "begin", "since": since}), BEGIN_WAIT);
}

/// Tell the plugin a checkpoint is being taken (an overnight or studio run beginning, or a stage of a studio run
/// finished): it keeps this snapshot of every script, pinned at exactly `since`, with the newest few other pins.
/// Waits for its answer as `begin` does.
pub fn pin(since: f64) {
    let _ = request_for(json!({"kind": "begin", "since": since, "pin": true}), BEGIN_WAIT);
}

/// Send one request to the plugin and wait up to `secs` for its answer ({"id", "ok", "result"}).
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
            if let Some(l) = guard.as_mut() {
                l.waiting.remove(&id);
            }
            return Ok(r);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            if let Some(l) = guard.as_mut() {
                l.waiting.remove(&id);
                // one Studio has not even been sent yet is not sent later, when nobody waits for it (a snapshot
                // taken late would hold the turn's first changes; an undo run late, changes made since)
                l.commands.retain(|c| c["id"] != id);
            }
            return Err("Studio did not answer in time.".to_string());
        }
        guard = ANSWERED.wait_timeout(guard, left).unwrap().0;
    }
}

/// The plugin's answer to a request it may not know (an older copy answers {"error": "unknown request"}).
fn answer_of(r: Value) -> Result<Value, String> {
    let result = r["result"].clone();
    match result["error"].as_str() {
        Some("unknown request") => Err("Studio's Fridae plugin is an older copy that cannot do this. Update the plugin in Setup and restart Studio.".to_string()),
        Some(e) => Err(format!("Studio's Fridae plugin failed: {e}")),
        None if r["ok"] != true => Err("Studio's Fridae plugin failed.".to_string()),
        None => Ok(result),
    }
}

/// Whether Studio still has the checkpoint pinned at exactly `at`: {"pinned", "full" (it keeps no more pins),
/// "oldest" (the oldest pin's time)}.
pub fn has_pin(at: f64) -> Result<Value, String> {
    answer_of(request(json!({"kind": "has_pin", "at": at}), 30)?)
}

/// Every script in the open place, as {"place", "scripts": [...]} in rbxproject COLLECT's shape, fetched page by page.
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

/// Ask the plugin to undo the agent's steps made since a moment in time.
pub fn revert(since: f64) -> Value {
    revert_within(since, 40, false)
}

/// The same, waiting up to `secs` for Studio (undoing a whole night can take minutes). `exact`: back to the
/// checkpoint pinned at `since`; without that pin Studio is left alone and the answer has "no_snapshot": true.
pub fn revert_within(since: f64, secs: u64, exact: bool) -> Value {
    let r = match request(json!({"kind": "revert", "since": since, "exact": exact}), secs) {
        Ok(r) => r,
        Err(e) => return json!({"ok": false, "text": e}),
    };
    let undone = r["result"]["undone"].as_u64().unwrap_or(0);
    let scripts = r["result"]["scripts"].as_u64().unwrap_or(0);
    let blocked = r["result"]["blocked"].as_str();
    let put_back = match scripts {
        0 => String::new(),
        1 => " 1 script was put back as it was.".to_string(),
        n => format!(" {n} scripts were put back as they were."),
    };
    let text = match (undone, blocked) {
        _ if r["result"]["no_snapshot"] == true => "Studio no longer has its copy of the scripts from then, so nothing was undone there.".to_string(),
        (0, Some(top)) => format!("Nothing was undone: the newest step in Studio's history is \"{top}\", which is not the agent's. Undo that yourself with Ctrl+Z, then try again."),
        (n, Some(top)) => format!("Undid {n} step(s), then stopped at \"{top}\", which is not the agent's. Scripts were left alone. Undo that step yourself with Ctrl+Z, then try again."),
        (0, None) if scripts == 0 && exact => "Nothing there had changed since then.".to_string(),
        (0, None) if scripts == 0 => "There was nothing of the agent's to undo from this turn.".to_string(),
        (0, None) => format!("No steps to undo.{put_back}"),
        (n, None) => format!("Undid {n} step(s) in Studio.{put_back} Ctrl+Y brings the steps back, but not the script text."),
    };
    json!({"ok": r["ok"] == true && r["result"]["error"].is_null(), "undone": undone, "scripts": scripts, "blocked": blocked,
           "no_snapshot": r["result"]["no_snapshot"] == true, "text": text})
}

fn sync_wait(body: &Value, wait: Duration, push_only: bool) -> Value {
    let dm = body["dm"].as_str().unwrap_or("Edit").to_string();
    let is_edit = dm == "Edit";
    let (commands, chats) = {
        let mut g = LIVE.lock().unwrap();
        let l = g.get_or_insert_with(Live::default);
        l.seen.insert(dm.clone(), paths::now_secs());
        if is_edit {
            l.place = body["place"].clone();
            l.version = body["version"].as_str().unwrap_or("").to_string();
            if body["selection"].is_object() {
                l.selection = body["selection"].clone();
            }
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
        if had_results {
            ANSWERED.notify_all();
        }
        if !push_only && is_edit && l.commands.is_empty() && !wait.is_zero() && !agents::shutting() {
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
            l.poll_gen = l.poll_gen.wrapping_add(1);
            let my_gen = l.poll_gen;
            l.poll_waiting += 1;
            SYNC_WAKE.notify_all();
            drop(g);
            let _pg = PollGuard;
            let deadline = Instant::now() + wait;
            let mut g = LIVE.lock().unwrap();
            while g.as_ref().is_some_and(|l| l.commands.is_empty() && l.poll_gen == my_gen) && !agents::shutting() {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                g = SYNC_WAKE.wait_timeout(g, left).unwrap().0;
            }
            let l = g.get_or_insert_with(Live::default);
            l.seen.insert(dm, paths::now_secs());
            let cmds = if l.poll_gen == my_gen { std::mem::take(&mut l.commands) } else { Vec::new() };
            (cmds, l.chats.clone())
        } else {
            let commands = if !push_only && is_edit {
                l.poll_gen = l.poll_gen.wrapping_add(1);
                SYNC_WAKE.notify_all();
                std::mem::take(&mut l.commands)
            } else {
                Vec::new()
            };
            (commands, l.chats.clone())
        }
    };
    // the chats as of the last answer, not read now: a turn that is beginning holds its chat while it waits for
    // Studio's answer to `begin`, and that answer must not wait behind the chat (`chats_now` reads them afterwards)
    json!({"commands": commands, "agents": if chats.is_array() { chats } else { json!([]) }})
}

#[cfg(test)]
fn sync(body: &Value) -> Value {
    sync_wait(body, Duration::ZERO, false)
}

fn sync_is_push(url: &str) -> bool {
    url.split_once('?').is_some_and(|(_, q)| q.split('&').any(|pair| pair == "push=1" || pair == "push=true"))
}

fn sync_wait_secs(url: &str) -> Duration {
    let Some((_, q)) = url.split_once('?') else { return Duration::ZERO };
    for pair in q.split('&') {
        if let Some(v) = pair.strip_prefix("wait=")
            && let Ok(secs) = v.parse::<f64>()
            && secs.is_finite()
            && secs > 0.0
        {
            return Duration::from_secs_f64(secs.min(15.0));
        }
    }
    Duration::ZERO
}

/// Read the chats the plugin shows, for its next answer: after an answer has gone, never while one is made.
fn chats_now() {
    let chats: Vec<Value> = agents::agents().iter().map(|a| json!({"name": a.name(), "busy": a.busy()})).collect();
    with(|l| l.chats = json!(chats));
}

/// The most a sync from the plugin may be: a page of scripts holds at least one, and the plugin sends a script of up
/// to 1,900,000 bytes once encoded (`MAX_SOURCE` in studio/plugin/FridaeStudios.lua), beside its logs, the other
/// answers waiting and the rest of the page (up to its 400,000-byte budget). A body cut short is no JSON, and every
/// answer in it would be lost.
const BODY_MOST: u64 = 8_000_000;

/// Listen for the plugin. Does nothing if another copy of the app already has the port.
pub fn start() {
    let Ok(server) = Server::http(("127.0.0.1", PORT)) else { return };
    with(|l| l.listening = true);
    let server = Arc::new(server);
    // Fixed small worker pool so long-poll & log syncs incur zero thread spawns per request.
    const WORKERS: usize = 8;
    let (tx, rx) = std::sync::mpsc::sync_channel::<tiny_http::Request>(32);
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..WORKERS {
        let rx = rx.clone();
        thread::spawn(move || {
            while let Ok(mut req) = {
                let r = rx.lock().unwrap();
                r.recv()
            } {
                let secret = token();
                let url = req.url().to_string();
                let path = url.split('?').next().unwrap_or("");
                let allowed = is_local(&req) && secret.len() >= 32 && head(&req, "X-Fridae") == secret && *req.method() == Method::Post && path == "/plugin/sync";
                let resp = if allowed {
                    let body = body_json(&mut req, BODY_MOST);
                    let push_only = sync_is_push(&url);
                    let wait = if push_only { Duration::ZERO } else { sync_wait_secs(&url) };
                    send_json(sync_wait(&body, wait, push_only))
                } else {
                    forbidden()
                };
                let _ = req.respond(resp);
                if allowed {
                    chats_now();
                }
            }
        });
    }
    thread::spawn(move || {
        while let Ok(req) = server.recv() {
            if tx.send(req).is_err() {
                break;
            }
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
