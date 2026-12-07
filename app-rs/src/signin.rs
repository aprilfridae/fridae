//! Signing in to the AIs that run on the user's own sign-in: Claude Code, Cursor, Gemini (Antigravity) and ChatGPT
//! (Codex).
//!
//! These are the user's own tools: their sign-in is the one the user has outside Fridae too (in the login
//! keychain on a Mac). So the app only ever asks a tool who is signed in, and starts the tool's own sign-in when the
//! user presses Sign in. It never signs anyone out: nothing in the app runs a tool's own command for that, and there
//! is no button for it (a test reads every source file to keep it so). (OpenCode is different: Fridae keeps a copy of
//! its own, with a sign-in of its own, see `opencode.rs`.)
//!
//! Who is signed in (asked at start, after a sign-in, when a turn fails as signed out, and otherwise every few
//! minutes at most, `due`), with the environment a turn of that AI gets and a time limit (`run_limited`):
//!
//!   claude auth status --json          {"loggedIn": true, "authMethod": ..., "email": ...}, or {"loggedIn": false}
//!                                      with exit code 1. A key or a gateway also reads as `loggedIn` (measured by
//!                                      the reviewer: `authMethod` api_key, oauth_token, api_key_helper, third_party)
//!   cursor-agent status --format json  {"isAuthenticated": true, "userInfo": {"email": ...}}, or false
//!   agy models                         the model list; signed out: exit code 1 and "Error: Please sign in ..."
//!                                      (the one `antigravity::ask_models` runs for the model menu anyway; agy has
//!                                      no command that says who is signed in)
//!   codex login status                 "Not logged in" (on stderr) with exit code 1; signed in, "Logged in using
//!                                      ChatGPT" (Codex's own words in its source, not seen: no Codex was signed in)
//!
//! Signing in (each tool opens the browser itself and waits for it; nothing has to be typed back):
//!
//!   claude auth login       prints "Opening browser to sign in…" and ends when the browser has come back
//!   cursor-agent login      prints "Waiting for browser authentication..." and ends the same way
//!   agy acp                 `initialize`, then `authenticate` with the method "oauth-personal" ("Log in with
//!                           Google"): agy opens Google's page and answers the request when it is done
//!
//! The link way (`link_way`): when the sign-in was started from another computer (`elsewhere`, the page there sent it
//! through `/m/<this computer>/api/signin`) or this Fridae has no window (`remote_host::headless`), no browser here is
//! any use. Each tool is then started in its own no-browser way, the link (and code) it prints goes to the page in the
//! sign-in's state (`login.url`, `login.code`), the page opens it in the user's browser there, and what that page
//! shows is pasted back into the waiting tool (`login_paste`) where the tool wants it. Measured 30 November 2026
//! (Claude Code 2.1.333 and agy 1.5.20 on the Debian server, Claude Code 2.1.319, agy 1.5.20 and cursor-agent
//! 2026.11.22 on the Mac, Codex 0.172.0 on the server), each in a scratch home, never finished:
//!
//!   claude auth login          prints the link ("If the browser didn't open, visit:", on its own line or the same
//!                              one) and "Paste code here if prompted > "; it reads the code from a pipe (a made-up
//!                              code got "Couldn't log in: That code wasn't accepted..." on stderr, exit 1); it runs
//!                              $BROWSER to open its page, so a stand-in that does nothing keeps it shut (`no_browser`)
//!   cursor-agent login         prints "Open a browser and navigate to this link: <link>" and finds out by itself
//!                              when the page was used; NO_OPEN_BROWSER (its own help names it) keeps the browser shut
//!   agy acp --login            "Open this link in a browser to log in with Google:", the link, then "paste the
//!                              authorization code, or the full URL of the page you land on"; reads it from a pipe
//!                              (a made-up one: "couldn't log in: token exchange failed", exit 1); an empty line or
//!                              the end of its input cancels it, so its input stays open until something is pasted.
//!                              It opens the page with `open` (Mac) from PATH, so PATH starts with stand-ins for
//!                              `open` and `xdg-open`. (`agy acp` with `authenticate` answers "No browser is
//!                              available here" over SSH: that is why the terminal way is used.)
//!   codex login --device-auth  the link https://auth.openai.com/codex/device and a one-time code (in colour);
//!                              finds out by itself. ChatGPT's sign-in is always this way, here too.
//!
//! A sign-in is never started over one that is there without the user saying so twice: the button first asks the tool
//! again, and when the answer is not "signed out" it only says what pressing again will do (`login_start`, `sure`).
//! Whether a tool keeps the sign-in that was there when a new one is started and then cancelled is not measured (it
//! would take a sign-in to lose); it can be measured safely on a second account's folder once one is signed in.
//!
//! Measured on 23 November 2026 with Claude Code 2.1.319, cursor-agent 2026.11.22 and agy 1.5.15: the status
//! commands for real (signed in) and in a scratch home (signed out); the start of each sign-in in a scratch home, where
//! it cannot see the user's own sign-in, with a stand-in for the browser, ended before anything was done on the page.
//! No sign-in was completed, so how each one ends (its exit code, agy's answer) is not measured: whatever the tool
//! says at its end, the app asks for the status again and goes by that. The AIs' own sign-ins are not offered on
//! Windows (the lines there say what they said before: sign in from a terminal); added accounts' are, Claude's and
//! Gemini's (`offered`).

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    process::{ChildStdin, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    antigravity,
    paths::{self, Start},
    procs,
};

/// The AIs whose sign-in is the user's own.
pub const AIS: [&str; 4] = ["claude", "cursor", "gemini", "chatgpt"];

/// An added account's sign-in (`accounts`) is named "<ai>:<its folder's name>": the same tool, asked and signed in the
/// same way, in the app's own folder for that account. These are the sign-ins here that are not the user's own
/// outside Fridae. The AI and the folder's name, when `id` is one (whether or not the account still exists).
pub fn extra(id: &str) -> Option<(&str, &str)> {
    id.split_once(':').filter(|(ai, name)| crate::accounts::name_ok(ai, name))
}

/// Every sign-in the app knows now: the three AIs' own, then each added account's.
fn ids() -> Vec<&'static str> {
    AIS.into_iter().chain(crate::accounts::ids().iter().filter_map(|id| valid(id))).collect()
}

/// A sign-in's name as the app keeps it for as long as it runs: one of the AIs' own, or an added account's (kept
/// once: there are only ever as many as accounts were added in this run). Only an account that exists is kept: any
/// name the page sends would otherwise be kept for good.
fn valid(id: &str) -> Option<&'static str> {
    if let Some(ai) = AIS.into_iter().find(|a| *a == id) {
        return Some(ai);
    }
    extra(id)?;
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(have) = kept.iter().find(|k| **k == id) {
        return Some(have);
    }
    if !crate::accounts::ids().iter().any(|a| a == id) {
        return None;
    }
    let new: &'static str = Box::leak(id.to_string().into_boxed_str());
    kept.push(new);
    Some(new)
}

/// The AI a sign-in belongs to ("claude:claude-2-0a1b2c" is one of Claude's added accounts).
pub fn tool(id: &str) -> &str {
    id.split_once(':').map(|(ai, _)| ai).unwrap_or(id)
}

/// A sign-in's name in a line the user reads: the AI's, or "Claude account 2" for an added account (by its place
/// in Setup's list).
fn name(id: &str) -> String {
    match extra(id) {
        Some((ai, account)) => match crate::accounts::position(ai, account) {
            Some(n) => format!("{} account {n}", crate::expert_ai::ai_name(ai)),
            None => format!("That {} account", crate::expert_ai::ai_name(ai)),
        },
        None => crate::expert_ai::ai_name(id).to_string(),
    }
}

/// How long the last answer stands before the tool is asked again by itself: one that says "signed in" for half an
/// hour, anything else for five minutes (the user may be signing in from a terminal meanwhile).
const AGAIN_SIGNED_IN: Duration = Duration::from_secs(30 * 60);
const AGAIN_OTHERWISE: Duration = Duration::from_secs(5 * 60);
/// A sign-in nobody finishes in the browser is ended after this long.
const LOGIN_WAIT: Duration = Duration::from_secs(10 * 60);
/// A tool that does not answer "who is signed in" within this is ended (offline, a question from the keychain).
pub const CHECK_WAIT: Duration = Duration::from_secs(30);
/// A press of Sign in while one waits: within this it is the same click twice; later the waiting one is ended and a
/// new one started, so a page that was closed opens again.
const SAME_CLICK: Duration = Duration::from_secs(3);

/// What a tool says about its sign-in.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Known {
    /// not asked yet, or the tool gave no answer the app can read (not installed, offline, a new output)
    #[default]
    Unknown,
    /// signed in, as the account the tool names (None when it names none)
    In(Option<String>),
    Out,
}

/// A tool's answer: who is signed in, and whether that is a key or a gateway rather than an account (Claude Code's
/// `authMethod`): the app's sign-in, which is an account's, is then not what a failed turn needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub known: Known,
    pub by_key: bool,
    /// Google holds the account back until the user verifies it ("Verify your account to continue"; Gemini)
    pub verify: bool,
}

/// A sign-in the user started with the button: "" none, "waiting" for the browser, "done", "failed".
#[derive(Default)]
struct Login {
    pid: Option<u32>,
    state: &'static str,
    message: String,
    since: Option<Instant>,
    /// started the link way (`link_way`): the page opens `url` in the user's own browser, wherever that is
    link: bool,
    /// the link and the one-time code the tool printed: secrets of this sign-in, only ever in its state for the page
    url: String,
    code: String,
    /// the tool's input, while it waits for what its page showed to be pasted (`login_paste`)
    input: Option<ChildStdin>,
    /// something was pasted, and the tool is checking it
    pasted: bool,
}

#[derive(Default)]
struct Entry {
    known: Known,
    by_key: bool,
    /// the last answer said Google wants the account verified (`Answer::verify`)
    verify: bool,
    asked: Option<Instant>,
    asking: bool,
    /// asked for again while an answer was on its way (a sign-in ended meanwhile): that answer is not taken, and the
    /// tool is asked once more
    again: bool,
    login: Login,
}

static STATE: Mutex<Option<HashMap<&'static str, Entry>>> = Mutex::new(None);

fn with<R>(ai: &str, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
    let key = valid(ai)?;
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(g.get_or_insert_with(HashMap::new).entry(key).or_default()))
}

/// Whether the app offers this sign-in: one of the three AIs' own, not on Windows (not measured there: the lines keep
/// saying what they said before); or an added account that exists, wherever its AI's added accounts are offered
/// (`accounts::offered`: on Windows both Claude's, whose sign-in is a file in the account's own folder, measured,
/// and Gemini's, whose sign-in agy keeps in a token file in the account's own folder, `accounts::home`).
pub fn offered(id: &str) -> bool {
    if let Some((ai, name)) = extra(id) {
        return crate::accounts::offered(ai) && crate::accounts::folder_of(ai, name).is_some();
    }
    !cfg!(windows) && AIS.contains(&id)
}

/// Whether an added account can take a chat as far as its sign-in goes: an account is signed in there (not a key
/// or a token from the environment, which signs every account in alike), and it is not an account the user's own
/// sign-in, or an account added before it, is signed in to (the browser was still signed in as that one when this
/// one was added).
pub fn second_ready(id: &str) -> bool {
    with(id, |e| matches!(e.known, Known::In(_)) && !e.by_key).unwrap_or(false) && !same_as_first(id)
}

/// Who the tool last said is signed in to a sign-in (an AI's own, or an added account's "<ai>:<folder>"), as it
/// said it (an email for Claude Code and agy); None while that is not known or nobody is.
pub fn who(id: &str) -> Option<String> {
    with(id, |e| if let Known::In(Some(w)) = &e.known { Some(w.trim().to_string()) } else { None }).flatten().filter(|w| !w.is_empty())
}

/// Whether an added account's sign-in names the same account as the user's own, or as one added before it.
pub fn same_as_first(id: &str) -> bool {
    let Some((ai, name)) = extra(id) else { return false };
    let who = |id: &str| who(id).map(|w| w.to_lowercase());
    let Some(mine) = who(id) else { return false };
    let earlier: Vec<String> = crate::accounts::list(ai).into_iter().take_while(|n| n != name).map(|n| crate::accounts::id_of(ai, &n)).collect();
    who(ai).is_some_and(|w| w == mine) || earlier.iter().any(|e| who(e).is_some_and(|w| w == mine))
}

/// Whether the tool said that nobody is signed in (not merely that the app does not know yet).
pub fn known_out(id: &str) -> bool {
    with(id, |e| e.known == Known::Out).unwrap_or(false)
}

/// A sign-in is gone (a second account was removed): one that waits is ended, and what was known is forgotten.
pub fn forget(id: &str) {
    end_login(id);
    with(id, |e| *e = Entry::default());
}

// ------------------------------------------------------------- who is signed in

/// Words from a tool as the page shows them: without characters that do not show (control characters, and the ones
/// that turn text around or hide in it).
fn plain(text: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    text.chars().filter(|c| !hidden(*c)).collect::<String>().trim().to_string()
}

/// An account as the page shows it: what the tool printed, plain, 80 characters at most.
fn account(name: &str) -> Option<String> {
    let shown: String = plain(name).chars().take(80).collect();
    (!shown.is_empty()).then_some(shown)
}

/// Claude Code's ways of being "logged in" that are a key or a gateway, not an account (its `authMethod`).
const CLAUDE_KEY_METHODS: [&str; 4] = ["api_key", "oauth_token", "api_key_helper", "third_party"];

/// `claude auth status --json`.
pub fn parse_claude(stdout: &str) -> Answer {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else { return Answer::default() };
    let by_key = v["authMethod"].as_str().is_some_and(|m| CLAUDE_KEY_METHODS.contains(&m));
    let known = match v["loggedIn"].as_bool() {
        Some(true) => Known::In(v["email"].as_str().and_then(account)),
        Some(false) => Known::Out,
        None => Known::Unknown,
    };
    Answer { by_key: by_key && matches!(known, Known::In(_)), known, verify: false }
}

/// `cursor-agent status --format json`.
pub fn parse_cursor(stdout: &str) -> Answer {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else { return Answer::default() };
    let known = match v["isAuthenticated"].as_bool() {
        Some(true) => Known::In(v["userInfo"]["email"].as_str().and_then(account)),
        Some(false) => Known::Out,
        None => Known::Unknown,
    };
    Answer { known, by_key: false, verify: false }
}

/// `codex login status`, what it printed on both its outputs: "Not logged in" (measured, Codex 0.172.0, on stderr with
/// exit code 1). Signed in it says "Logged in using ChatGPT", or "Logged in using an API key" for a key (its source's
/// words; no Codex was signed in to measure). It names no account. Anything else ("Error loading configuration") is no
/// answer.
pub fn parse_codex(said: &str) -> Answer {
    let lines: Vec<String> = said.lines().map(|l| plain(l).to_lowercase()).collect();
    let known = |start: &str| lines.iter().any(|l| l.starts_with(start));
    if known("not logged in") {
        Answer { known: Known::Out, ..Default::default() }
    } else if known("logged in using an api key") {
        Answer { known: Known::In(None), by_key: true, verify: false }
    } else if known("logged in") {
        Answer { known: Known::In(None), ..Default::default() }
    } else {
        Answer::default()
    }
}

/// agy's answer, signed in, with the account its log of the run names (`antigravity::signed_in_as`).
fn as_whom(mut a: Answer, who: Option<String>) -> Answer {
    if matches!(a.known, Known::In(None)) && who.is_some() {
        a.known = Known::In(who);
    }
    a
}

/// `agy models`: a list means signed in (agy does not print as whom: its log says, `as_whom`); its own "Please sign in" means signed out;
/// anything else (offline, say) is no answer. Google's "Verify your account to continue" (in what agy printed, or
/// added by `antigravity::ask_models_of` from agy's own log of the run) is said beside whatever the list says.
pub fn parse_agy(stdout: &str, stderr: &str, ok: bool) -> Answer {
    let known = if ok && stdout.lines().any(|l| l.split_once('\t').is_some_and(|(id, name)| !id.trim().is_empty() && !name.trim().is_empty())) {
        Known::In(None)
    } else if !ok && stderr.to_lowercase().contains("please sign in") {
        Known::Out
    } else {
        Known::Unknown
    };
    Answer { known, by_key: false, verify: asks_to_verify(stderr) }
}

/// Google's words when it holds an account back until it is verified (measured, agy's log, 2026-11-25).
pub fn asks_to_verify(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("verify your account to continue") || t.contains("not eligible for antigravity") || t.contains("validation_required")
}

/// What decides how soon a tool is asked again (`due`): an account Google holds back counts as not signed in, so the
/// row changes within minutes of the user verifying it.
fn timer_known(e: &Entry) -> &Known {
    if e.verify { &Known::Unknown } else { &e.known }
}

/// Whether the tool should be asked again now: never while it is being asked or a sign-in waits for the browser; the
/// first time at once; after that only when the last answer is old enough (`AGAIN_SIGNED_IN`, `AGAIN_OTHERWISE`).
fn due(known: &Known, asked_ago: Option<Duration>, asking: bool, logging_in: bool) -> bool {
    if asking || logging_in {
        return false;
    }
    match asked_ago {
        None => true,
        Some(ago) => ago >= if matches!(known, Known::In(_)) { AGAIN_SIGNED_IN } else { AGAIN_OTHERWISE },
    }
}

/// Ask a tool who is signed in, in the background. `now`: whatever the age of the last answer (at start, after a
/// sign-in, after a turn that failed as signed out); otherwise only when `due`.
pub fn check(ai: &str, now: bool) {
    let Some(ai) = valid(ai) else { return };
    let go = with(ai, |e| {
        if now && e.asking {
            e.again = true;
            return false;
        }
        let go = now || due(timer_known(e), e.asked.map(|t| t.elapsed()), e.asking, e.login.state == "waiting");
        if go {
            e.asking = true;
            e.asked = Some(Instant::now());
        }
        go
    });
    if go != Some(true) {
        return;
    }
    std::thread::spawn(move || {
        let mut forced = now;
        loop {
            let answer = ask(ai);
            let again = with(ai, |e| take_answer_with(e, answer, forced));
            #[cfg(not(test))]
            save_boot_cache();
            if again != Some(true) {
                break;
            }
            forced = true;
        }
    });
}

/// An answer has come: kept, unless the tool was asked for again meanwhile (then it is asked once more: true).
#[cfg(test)]
fn take_answer(e: &mut Entry, answer: Answer) -> bool {
    take_answer_with(e, answer, true)
}

/// Like `take_answer`, but on non-forced periodic background checks (`!forced`), a transient `Unknown` over a
/// previously-signed-in provider is deferred (keeping `Known::In(_)`) and scheduled for recheck in 30s instead of
/// flapping the UI to unknown on a brief offline/timeout blip.
fn take_answer_with(e: &mut Entry, answer: Answer, forced: bool) -> bool {
    if std::mem::take(&mut e.again) {
        e.asked = Some(Instant::now());
        return true;
    }
    if !forced && matches!(e.known, Known::In(_)) && matches!(answer.known, Known::Unknown) && !answer.verify {
        // Defer downgrade: recheck in 30s
        e.asked = Instant::now().checked_sub(AGAIN_SIGNED_IN.saturating_sub(Duration::from_secs(30)));
        e.asking = false;
        return false;
    }
    e.known = answer.known;
    e.by_key = answer.by_key;
    e.verify = answer.verify;
    e.asking = false;
    false
}

#[cfg(not(test))]
fn save_boot_cache() {
    let mut map = serde_json::Map::new();
    {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = g.as_ref() {
            for (k, e) in st {
                let (state_str, account) = match &e.known {
                    Known::In(who) => ("in", who.clone()),
                    Known::Out => ("out", None),
                    Known::Unknown => continue,
                };
                map.insert(
                    (*k).to_string(),
                    json!({"state": state_str, "account": account, "by_key": e.by_key, "verify": e.verify}),
                );
            }
        }
    }
    if !map.is_empty() {
        let bytes = serde_json::to_vec(&Value::Object(map)).unwrap_or_default();
        let _ = paths::write_atomic_file(&paths::work("signin-cache.json"), &bytes, true);
    }
}

#[cfg(not(test))]
fn hydrate_boot_cache() {
    let Ok(raw) = std::fs::read_to_string(paths::work("signin-cache.json")) else { return };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else { return };
    for (k, v) in map {
        let known = match v["state"].as_str() {
            Some("in") => Known::In(v["account"].as_str().map(str::to_string)),
            Some("out") => Known::Out,
            _ => continue,
        };
        let by_key = v["by_key"].as_bool().unwrap_or(false);
        let verify = v["verify"].as_bool().unwrap_or(false);
        with(&k, |e| {
            if matches!(e.known, Known::Unknown) {
                e.known = known;
                e.by_key = by_key;
                e.verify = verify;
            }
        });
    }
}

/// A command run to its end, but no longer than `limit`: what it printed (output, error output) and whether it ended
/// well. In a group of its own and in the ledger while it runs, so one that hangs is ended, here or by the next start
/// of the app. None when it could not be started or was ended for taking too long.
pub fn run_limited(cmd: Command, limit: Duration) -> Option<(String, String, bool)> {
    run_fed(cmd, limit, None, "signin", &|| false)
}

/// The commands `run_fed` has running now: ended when the app quits (`shut_down`), so none outlives it.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The same, with text for the command to read (`input`), noted in the ledger under `what`, and ended early (as one
/// that took too long) as soon as `stop` says so.
pub fn run_fed(mut cmd: Command, limit: Duration, input: Option<String>, what: &str, stop: &dyn Fn() -> bool) -> Option<(String, String, bool)> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let mut child = cmd.start().ok()?;
    let pid = child.id();
    procs::record(what, pid);
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
    // written from a thread of its own (a command that does not read must not hold this one), then closed
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut pipe, text.as_bytes());
        });
    }
    fn read(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut all);
            }
            String::from_utf8_lossy(&all).to_string()
        })
    }
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let until = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < until && !stop() => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                paths::end_trees(&[pid]);
                let _ = child.wait();
                break None;
            }
        }
    };
    procs::forget(pid);
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| *p != pid);
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    status.map(|s| (out, err, s.success()))
}

/// For tests: what each tool answers and the program a sign-in starts, in place of the real tools (tests never run
/// them, whatever is installed on the computer running the tests). Held with `TEST_LOCK`.
#[cfg(test)]
#[derive(Default)]
pub struct StandIn {
    pub status: HashMap<&'static str, Answer>,
    /// a shell script to run as the tool's sign-in; None: no sign-in can be started
    pub login: Option<String>,
    /// what a sign-in not in `status` answers (an account the test adds); None: not known
    pub rest: Option<Answer>,
    /// a shell script to run as the tool's sign-out (FRIDAE_SIGNOUT_AI and FRIDAE_SIGNOUT_ARGS say which and how)
    pub logout: Option<String>,
}
#[cfg(test)]
pub static STAND_IN: Mutex<Option<StandIn>> = Mutex::new(None);
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

/// The tool's answer, asked now (it takes a moment: never on a thread the page waits for longer than a press).
fn ask(ai: &str) -> Answer {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().and_then(|s| s.status.get(ai).cloned().or_else(|| s.rest.clone())).unwrap_or_default();
    #[allow(unreachable_code)]
    {
        if ai == "gemini" {
            // the model list is the question, and fills the model menu when it comes (on Windows too, where the answer
            // about the sign-in is not shown)
            return antigravity::ask_models().map(|(out, err, ok, who)| as_whom(parse_agy(&out, &err, ok), who)).unwrap_or_default();
        }
        // the AIs' own are asked on Windows too, where their sign-in is not offered: the page still names the account
        // each is signed in to (and an added Claude account signed in to the very account of the user's own adds
        // nothing, `same_as_first`, which is told by the user's own answer)
        if !offered(ai) && !AIS.contains(&ai) {
            return Answer::default();
        }
        if let Some(("gemini", name)) = extra(ai) {
            // the same question in the added account's own home (not asked at all when its folder is not there)
            return antigravity::ask_models_of(Some(name)).map(|(out, err, ok, who)| as_whom(parse_agy(&out, &err, ok), who)).unwrap_or_default();
        }
        let Some(exe) = paths::find_ai(tool(ai)) else { return Answer::default() };
        let mut cmd = Command::new(exe);
        cmd.args(match tool(ai) {
            "claude" => &["auth", "status", "--json"][..],
            "chatgpt" => &["login", "status"][..],
            _ => &["status", "--format", "json"][..],
        });
        if !tool_env(&mut cmd, ai) {
            return Answer::default();
        }
        // (Claude Code and Codex end with code 1 when nobody is signed in: the answer is read either way)
        let Some((out, err, _)) = run_limited(cmd, CHECK_WAIT) else { return Answer::default() };
        match tool(ai) {
            "claude" => parse_claude(&out),
            "chatgpt" => parse_codex(&format!("{out}\n{err}")),
            _ => parse_cursor(&out),
        }
    }
}

/// The environment a turn of this AI gets, for its status and its sign-in: the same keys kept or passed
/// (`paths::child_env`), for Cursor the app's own config and data folders a Cursor turn runs with, and for a second
/// account its own folder. False when that folder is not there: the command must then not be run at all, since
/// without it the tool would ask about, or sign in, the user's own account.
fn tool_env(cmd: &mut Command, id: &str) -> bool {
    match tool(id) {
        "cursor" => crate::cursor::environment(cmd),
        ai => paths::child_env(cmd, ai),
    }
    if id == "gemini" && let Some(h) = antigravity::home_override() {
        cmd.env("HOME", h);
    }
    // an added account: by its name (never by where it stands in the list, which may change under a command); the
    // AI's own sign-in: nothing more. Anything else that looks like an account's name and is not one: not run
    match extra(id) {
        Some((ai, name)) => crate::accounts::env_of(cmd, ai, Some(name)),
        None => AIS.contains(&id),
    }
}

/// At start: hydrate the cached sign-in snapshot immediately for instant UI readiness, then refresh every tool.
pub fn start() {
    #[cfg(not(test))]
    hydrate_boot_cache();
    for ai in ids() {
        check(ai, true);
    }
}

/// From the page's status: each tool is asked again when its last answer is old enough (`due`).
pub fn refresh() {
    for ai in ids() {
        check(ai, false);
    }
}

// -------------------------------------------------------- a turn that failed

/// What the chat is told when a turn failed: the words, and whether the Sign in button goes beside them.
#[derive(Debug, PartialEq)]
pub struct Failure {
    pub text: String,
    pub sign_in: bool,
}

/// Claude Code's line for "nobody is signed in", in the app's words: for the user's own account, and for a chat that
/// runs on the second one.
const CLAUDE_SIGNED_OUT: &str = "Claude is not signed in. Sign in, then send your message again.";

/// A failed turn's words as the chat shows them. Only Claude Code's plain "Not logged in" becomes the app's own line.
/// Its other lines that end in "Please run /login" (a key that is not valid, an account without access, a gateway's
/// refusal) keep the tool's words, which say why; the button goes beside them only when the last status was an
/// account's, not a key's or a gateway's (`by_key`): the app's sign-in is an account's, and would change how the
/// user's own Claude Code signs in. Cursor's and Gemini's signed-out lines are already the app's
/// (`cursor::SIGNED_OUT`, `antigravity::SIGNED_OUT`). Where no sign-in is offered, nothing changes.
fn failure_of(ai: &str, said: &str, by_key: bool, offered: bool) -> Failure {
    let as_said = |sign_in: bool| Failure { text: said.to_string(), sign_in };
    if !offered {
        return as_said(false);
    }
    let low = said.trim().to_lowercase();
    match tool(ai) {
        "claude" if low.starts_with("not logged in") => Failure { text: if extra(ai).is_some() { signed_out_line(ai) } else { CLAUDE_SIGNED_OUT.to_string() }, sign_in: true },
        "claude" if low.contains("please run /login") => as_said(!by_key),
        "cursor" => as_said(said == crate::cursor::SIGNED_OUT),
        // (a turn says the first account's line whichever account it ran on: for the second, the app's line names it)
        "gemini" if extra(ai).is_some() && said == antigravity::SIGNED_OUT => Failure { text: signed_out_line(ai), sign_in: true },
        "gemini" => as_said(said == antigravity::SIGNED_OUT),
        _ => as_said(false),
    }
}

/// The chat's line when a turn on an added account found nobody signed in there: it names the account.
fn signed_out_line(id: &str) -> String {
    format!("{} is not signed in. Sign in, then send your message again.", name(id))
}

/// See `failure_of`, with what the tool last said about its sign-in.
pub fn failure(ai: &str, said: &str) -> Failure {
    let by_key = with(ai, |e| e.by_key).unwrap_or(false);
    failure_of(ai, said, by_key, offered(ai))
}

/// A turn of this AI failed as signed out: the tool is asked again now, so the page says so too.
pub fn turn_failed(ai: &str) {
    check(ai, true);
}

// ------------------------------------------------------------------ signing in

/// The requests agy's sign-in takes over ACP, one JSON line each.
fn acp_initialize() -> String {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}}}).to_string()
}

/// agy's own name for signing in with a Google account, among the methods it lists (`authMethods`).
const AGY_METHOD: &str = "oauth-personal";

/// What a line from `agy acp` means for the sign-in under way.
#[derive(Debug, PartialEq)]
enum Acp {
    /// its answer to `initialize` offers the Google sign-in: ask for it (the line to send)
    Authenticate(String),
    /// the sign-in is over: done, or why not
    Ended(Result<(), String>),
    /// nothing for the sign-in (a notification, a request of agy's own, something else)
    Other,
}

fn acp_line(line: &str) -> Acp {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return Acp::Other };
    // a request or a notification from agy is not an answer, whatever id it carries
    if !v["method"].is_null() {
        return Acp::Other;
    }
    let failed = |v: &Value| v["error"]["data"]["message"].as_str().or(v["error"]["message"].as_str()).unwrap_or("agy gave no reason").chars().take(200).collect::<String>();
    match v["id"].as_i64() {
        Some(1) if v["error"].is_object() => Acp::Ended(Err(failed(&v))),
        Some(1) => {
            let offers = v["result"]["authMethods"].as_array().is_some_and(|m| m.iter().any(|x| x["id"] == AGY_METHOD));
            if offers {
                Acp::Authenticate(json!({"jsonrpc": "2.0", "id": 2, "method": "authenticate", "params": {"methodId": AGY_METHOD}}).to_string())
            } else {
                Acp::Ended(Err("This version of agy does not offer its Google sign-in to other programs. Run agy once in a terminal to sign in.".to_string()))
            }
        }
        Some(2) if v["error"].is_object() => Acp::Ended(Err(failed(&v))),
        Some(2) => Acp::Ended(Ok(())),
        _ => Acp::Other,
    }
}

/// A line a sign-in printed, as a reason to show when it did not finish: only a line that says something went
/// wrong, plain, and never a link (its query is a secret of that sign-in). What the tools print while all is well
/// ("Opening browser to sign in…", "Waiting for browser authentication...", the prompt for a pasted code) is no reason.
fn reason(line: &str) -> Option<String> {
    let plain = plain(line);
    let low = plain.to_lowercase();
    let wrong = ["error", "fail", "denied", "expired", "invalid", "could not", "couldn't", "cannot", "unable", "not accepted", "wasn't accepted", "cancelled"].iter().any(|w| low.contains(w));
    (wrong && !low.contains("http://") && !low.contains("https://")).then(|| plain.chars().take(200).collect())
}

/// Whether a sign-in is done the link way: started from another computer (`elsewhere`), or here with no window to
/// open a browser beside (`remote_host::headless`). ChatGPT's is always that way: Codex's device sign-in works the same
/// here and elsewhere, and has nothing to come back to on this computer.
fn link_way(ai: &str, elsewhere: bool) -> bool {
    elsewhere || crate::remote_host::headless() || tool(ai) == "chatgpt"
}

/// Whether the tool, signing in the link way, waits for what its page showed to be pasted (Claude Code's code, the
/// code or address Google's page ends on for agy). Cursor and Codex find out by themselves.
fn pastes(ai: &str) -> bool {
    matches!(tool(ai), "claude" | "gemini")
}

/// The tool's own sign-in command: the desktop way (it opens the browser here) or the link way (`link_way`).
fn login_args(ai: &str, link: bool) -> &'static [&'static str] {
    match (tool(ai), link) {
        ("claude", _) => &["auth", "login"],
        ("cursor", _) => &["login"],
        ("chatgpt", _) => &["login", "--device-auth"],
        (_, true) => &["acp", "--login"],
        _ => &["acp"],
    }
}

/// The link way: nothing opens a browser on this computer, where nobody may be looking. Claude Code runs $BROWSER,
/// Cursor heeds NO_OPEN_BROWSER, and agy runs `open` (or `xdg-open`) from PATH (all measured): each is pointed at a
/// stand-in that does nothing, in the app's own folder. (Not on Windows, where none of this was measured.)
#[cfg(unix)]
fn no_browser(cmd: &mut Command) {
    let Some(dir) = stand_in_dir(&paths::work("no-browser")) else { return };
    let path = cmd.get_envs().find(|(k, _)| *k == "PATH").and_then(|(_, v)| v.map(|v| v.to_os_string())).or_else(|| std::env::var_os("PATH")).unwrap_or_default();
    let mut all = vec![dir.clone()];
    all.extend(std::env::split_paths(&path));
    if let Ok(joined) = std::env::join_paths(all) {
        cmd.env("PATH", joined);
    }
    cmd.env("BROWSER", dir.join("browser")).env("NO_OPEN_BROWSER", "1");
}
#[cfg(not(unix))]
fn no_browser(_cmd: &mut Command) {}

/// The stand-ins' names: the only files their folder may hold.
#[cfg(unix)]
const STAND_INS: [&str; 3] = ["open", "xdg-open", "browser"];

/// Make the stand-ins' folder the app's own before it goes first on PATH: a real folder (a link in its place is taken
/// away, never followed), only this user's, holding the stand-ins and nothing else (any other program put there would
/// be found first on PATH, so it is removed). None when that cannot be made so: then nothing goes on PATH.
#[cfg(unix)]
fn stand_in_dir(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if std::fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir()) {
        let _ = std::fs::remove_file(dir);
    }
    let _ = std::fs::create_dir_all(dir);
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return None;
    }
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        if STAND_INS.iter().any(|s| name == *s) {
            continue;
        }
        let p = entry.path();
        // (`remove_dir_all` never follows a link inside)
        let _ = if entry.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    }
    STAND_INS.iter().all(|name| put_stand_in(&dir.join(name))).then(|| dir.to_path_buf())
}

/// What each stand-in for a browser says and does: nothing.
#[cfg(unix)]
const STAND_IN_SCRIPT: &str = "#!/bin/sh\n# Fridae: a sign-in's page opens on the computer the user is at, not here\nexit 0\n";

/// Make sure a stand-in is the app's own, every time it is about to be run: one changed, or a link put in its place,
/// is replaced whole (written beside it and moved into place, never written through: a link could lead to any file).
/// Whether it is the app's own now.
#[cfg(unix)]
fn put_stand_in(file: &std::path::Path) -> bool {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let ours = |file: &std::path::Path| std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o777 == 0o755) && std::fs::read_to_string(file).is_ok_and(|t| t == STAND_IN_SCRIPT);
    if ours(file) {
        return true;
    }
    let tmp = file.with_file_name(format!(".{}.{}.tmp", file.file_name().unwrap_or_default().to_string_lossy(), paths::random_hex(1)));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(&tmp).and_then(|mut f| {
        std::io::Write::write_all(&mut f, STAND_IN_SCRIPT.as_bytes())?;
        f.set_permissions(std::fs::Permissions::from_mode(0o755))
    });
    if made.is_err() || std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    ours(file)
}

/// The tool's own sign-in, as a command. Tests get the stand-in program, or none (told the way in FRIDAE_SIGNIN_WAY).
fn login_command(ai: &str, link: bool) -> Result<Command, String> {
    #[cfg(test)]
    return match STAND_IN.lock().unwrap().as_ref().and_then(|s| s.login.clone()) {
        Some(script) => {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c").arg(script).env("FRIDAE_SIGNIN_AI", ai).env("FRIDAE_SIGNIN_WAY", if link { "link" } else { "browser" });
            Ok(cmd)
        }
        None => Err("Tests start no sign-in.".to_string()),
    };
    #[allow(unreachable_code)]
    {
        let exe = paths::find_ai(tool(ai)).ok_or_else(|| format!("{} is not installed.", crate::expert_ai::ai_name(tool(ai))))?;
        let mut cmd = Command::new(exe);
        cmd.args(login_args(ai, link));
        if !tool_env(&mut cmd, ai) {
            return Err("Fridae cannot use this account's folder as it is. Remove it in Setup and add it again.".to_string());
        }
        if link {
            no_browser(&mut cmd);
        }
        Ok(cmd)
    }
}

/// The places a sign-in's link may lead: the AIs' own sign-in pages. Any other link a tool printed is not shown, and
/// the page here opens no other (`open_link`).
const SIGN_IN_HOSTS: [&str; 7] = ["claude.ai", "claude.com", "anthropic.com", "cursor.com", "accounts.google.com", "auth.openai.com", "opencode.ai"];

/// Whether a link is one of the AIs' own sign-in pages: https, one of `SIGN_IN_HOSTS` (or a part of it), plain ASCII
/// (the tools print theirs percent-encoded: nothing that does not show as itself), and not without end.
pub fn sign_in_link(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let ok_host = !host.contains(['@', ':']) && SIGN_IN_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    ok_host && url.len() <= 4096 && url.chars().all(|c| c.is_ascii_graphic())
}

/// Open a sign-in's link in this computer's browser: the page asks, with a link that a sign-in on another computer
/// printed. Only the AIs' own sign-in pages (`sign_in_link`).
pub fn open_link(url: &str) -> bool {
    sign_in_link(url) && paths::open_that(url).is_ok()
}

/// What one line a sign-in printed the link way gives the page: the link to open (an AI's own sign-in page, the first
/// word that is one) and, for Codex, the one-time code to enter there (a line of its own such as "ABCD-EFGHI").
fn link_line(ai: &str, line: &str) -> (Option<String>, Option<String>) {
    let line = crate::opencode::strip_ansi(line);
    let url = line.split_whitespace().map(|w| w.trim_end_matches(['.', ',', ')', '"', '\''])).find(|w| sign_in_link(w)).map(str::to_string);
    let word = line.trim();
    let code_like = word.len() >= 7 && word.len() <= 24 && word.contains('-') && !word.starts_with('-') && !word.ends_with('-') && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-');
    let code = (tool(ai) == "chatgpt" && code_like).then(|| word.to_string());
    (url, code)
}

/// A line from a sign-in started the link way: its link and code kept for the page (the first link only: the one the
/// tool means), for the sign-in this process is, not one started since.
fn note_link(ai: &str, pid: u32, line: &str) {
    let (url, code) = link_line(ai, line);
    if url.is_none() && code.is_none() {
        return;
    }
    with(ai, |e| {
        if e.login.pid != Some(pid) {
            return;
        }
        if let Some(u) = url.filter(|_| e.login.url.is_empty()) {
            e.login.url = u;
        }
        if let Some(c) = code {
            e.login.code = c;
        }
    });
}

/// The longest text pasted into a waiting sign-in: far more than any code or address of the AIs' pages.
pub const PASTE_MOST: usize = 4096;

/// What the user pasted, as the tool gets it: one line (line breaks and other characters that do not show taken out),
/// without spaces at its ends; nothing, or more than `PASTE_MOST`, is refused.
fn clean_paste(text: &str) -> Result<String, &'static str> {
    let one: String = text.chars().filter(|c| !c.is_control()).collect();
    let one = one.trim();
    if one.is_empty() {
        Err("Paste the code from the sign-in page first.")
    } else if one.len() > PASTE_MOST {
        Err("That is longer than a sign-in code. Copy only the code, or the address of the page you ended on.")
    } else {
        Ok(one.to_string())
    }
}

/// Send what the user pasted (the code Claude's page shows, the code or address Google's page ends on) to the tool
/// that waits for it, and to nothing else. An empty line would cancel agy's sign-in, so nothing empty is sent.
pub fn login_paste(ai: &str, text: &str) -> Value {
    let Some(ai) = valid(ai) else { return json!({"ok": false, "error": "Fridae cannot start that sign-in here."}) };
    let line = match clean_paste(text) {
        Ok(l) => l,
        Err(why) => return json!({"ok": false, "error": why}),
    };
    let sent = with(ai, |e| {
        let Some(input) = e.login.input.as_mut().filter(|_| e.login.state == "waiting") else { return false };
        let ok = writeln!(input, "{line}").and_then(|_| input.flush()).is_ok();
        e.login.pasted |= ok;
        ok
    });
    if sent != Some(true) {
        return json!({"ok": false, "error": "This sign-in is not waiting for a code any more. Start it again."});
    }
    login_state(ai)
}

/// What the button says instead of starting, when the tool does not say plainly that nobody is signed in: a sign-in
/// that is there is the user's own, also outside Fridae, and finishing a new one replaces it.
fn confirm_line(ai: &str, known: &Known) -> String {
    let name = name(ai);
    // a second account's sign-in is the app's own: it is replaced here only
    let also = if extra(ai).is_some() { "" } else { ", also outside Fridae" };
    match known {
        Known::In(Some(who)) => format!("{name} says it is signed in as {who}. Signing in again replaces that sign-in{also}. Press again to go on."),
        Known::In(None) => format!("{name} says it is signed in. Signing in again replaces that sign-in{also}. Press again to go on."),
        _ => format!("Fridae could not tell whether {name} is signed in. Signing in replaces a sign-in that is there{also}. Press again to go on."),
    }
}

/// Settings › Connections' Add account (`/api/accounts`, `add`): one more account's folder for an AI
/// (`accounts::add`), and the tool's sign-in started in it at once. `elsewhere`: pressed on another computer's page
/// (through /m/<this one>/), so the sign-in is the link way, as `login_start`'s is, and its link goes back to that
/// page to open there. The answer is the sign-in's (`login_start`) with the new account's sign-in name (`id`), or why
/// no account was added.
pub fn add_account(ai: &str, elsewhere: bool) -> Value {
    match crate::accounts::add(ai) {
        Ok(name) => {
            let id = crate::accounts::id_of(ai, &name);
            let mut answer = login_start(&id, false, elsewhere);
            answer["id"] = json!(id);
            answer
        }
        Err(why) => json!({"ok": false, "error": why}),
    }
}

/// Start the tool's own sign-in. The desktop way the tool opens the browser here; the link way (`link_way`:
/// `elsewhere` is a press on another computer's page) it prints a link, which comes back in the answer for that page
/// to open. Either way the app waits for the tool to end, then asks who is signed in. Answers where it stands
/// (`login_state`), or why it did not start.
///
/// It first asks the tool who is signed in, and starts at once only when the answer is "nobody". Otherwise it
/// answers `confirm` with a line that says what a new sign-in does, and starts only when pressed again (`sure`): the
/// button beside a failed message is there while the tool may still say "signed in". A press while a sign-in waits
/// ends that one and starts afresh, so a page that was closed opens again (two clicks in quick succession are one).
pub fn login_start(ai: &str, sure: bool, elsewhere: bool) -> Value {
    let Some(ai) = valid(ai).filter(|a| offered(a)) else { return json!({"ok": false, "error": "Fridae cannot start that sign-in here."}) };
    match with(ai, |e| (e.login.state == "waiting").then(|| e.login.since.map(|t| t.elapsed()).unwrap_or_default())).flatten() {
        Some(age) if age < SAME_CLICK => return login_state(ai),
        Some(_) => end_login(ai),
        None => {}
    }
    if !sure {
        let answer = ask(ai);
        let known = answer.known.clone();
        with(ai, |e| {
            e.known = answer.known;
            e.by_key = answer.by_key;
            e.asked = Some(Instant::now());
        });
        if known != Known::Out {
            let mut v = login_state(ai);
            v["ok"] = json!(false);
            v["confirm"] = json!(true);
            v["error"] = json!(confirm_line(ai, &known));
            return v;
        }
    }
    let link = link_way(ai, elsewhere);
    // agy's desktop way takes its requests on its input; the link way Claude Code and agy read what is pasted there;
    // the others are given none (nothing is typed into them)
    let acp = tool(ai) == "gemini" && !link;
    let mut child = {
        // checked and started under one lock, so two presses that both got this far start one sign-in
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.get_or_insert_with(HashMap::new).entry(ai).or_default();
        if e.login.state == "waiting" {
            drop(g);
            return login_state(ai);
        }
        let mut cmd = match login_command(ai, link) {
            Ok(c) => c,
            Err(why) => return json!({"ok": false, "error": why}),
        };
        cmd.stdin(if acp || (link && pastes(ai)) { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        paths::quiet(&mut cmd);
        paths::own_group(&mut cmd);
        let mut child = match cmd.start() {
            Ok(c) => c,
            Err(err) => return json!({"ok": false, "error": format!("Could not start {}: {err}", crate::expert_ai::ai_name(tool(ai)))}),
        };
        procs::record("signin", child.id());
        // the link way's input is kept open while it waits: its end would cancel agy's sign-in
        let input = if acp { None } else { child.stdin.take() };
        e.login = Login { pid: Some(child.id()), state: "waiting", since: Some(Instant::now()), link, input, ..Default::default() };
        child
    };
    let pid = child.id();
    // what it says on stderr is read (a full pipe would stop it): the link way's link may be there, and a line that
    // says what went wrong is its reason (Claude Code's "Couldn't log in: That code wasn't accepted" is)
    let (said_tx, said_rx) = std::sync::mpsc::channel::<String>();
    if let Some(err) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut last = String::new();
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if link {
                    note_link(ai, pid, &line);
                }
                if let Some(r) = reason(&line) {
                    last = r;
                }
            }
            let _ = said_tx.send(last);
        });
    }
    // nobody finished it in the browser: ended, so no tool waits for ever
    std::thread::spawn(move || {
        std::thread::sleep(LOGIN_WAIT);
        if with(ai, |e| e.login.pid == Some(pid) && e.login.state == "waiting") == Some(true) {
            login_cancel(ai);
        }
    });
    let mut stdin = child.stdin.take();
    let stdout = child.stdout.take();
    std::thread::spawn(move || {
        let mut last = String::new();
        // agy: whether its sign-in ended well, from its answer (None: it ended without one)
        let mut answered: Option<Result<(), String>> = None;
        if acp && let Some(input) = stdin.as_mut() {
            let _ = writeln!(input, "{}", acp_initialize());
            let _ = input.flush();
        }
        if let Some(out) = stdout {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if acp {
                    match acp_line(&line) {
                        Acp::Authenticate(request) => {
                            if let Some(input) = stdin.as_mut() {
                                let _ = writeln!(input, "{request}");
                                let _ = input.flush();
                            }
                        }
                        Acp::Ended(how) => {
                            answered = Some(how);
                            break;
                        }
                        Acp::Other => {}
                    }
                    continue;
                }
                if link {
                    note_link(ai, pid, &line);
                }
                if let Some(r) = reason(&line) {
                    last = r;
                }
            }
        }
        drop(stdin);
        if acp {
            paths::end_trees(&[pid]); // the ACP server has done its one job
        }
        let exited = child.wait().is_ok_and(|s| s.success());
        procs::forget(pid);
        // (what went wrong may have been said on stderr a moment before the end)
        let on_err = said_rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
        let (ok, why) = match (acp, answered) {
            (true, Some(Ok(()))) => (true, String::new()),
            (true, Some(Err(why))) => (false, why),
            (true, None) => (false, String::new()),
            _ => (exited, if last.is_empty() { on_err } else { last }),
        };
        // only the sign-in this thread reads: one that was cancelled, or replaced by a newer one, is not touched
        let mine = with(ai, |e| {
            let mine = e.login.pid == Some(pid);
            if mine {
                e.login.pid = None;
                e.login.input = None;
                if e.login.state == "waiting" {
                    e.login.state = if ok { "done" } else { "failed" };
                    e.login.message = if ok { String::new() } else { why };
                    // whatever the tool said at its end, the answer that counts is who is signed in now
                    e.known = Known::Unknown;
                }
            }
            mine
        });
        if mine == Some(true) {
            check(ai, true);
        }
    });
    // the link way: the link comes within a second or two, and the page there opens it as soon as it has it. ChatGPT's
    // code comes two lines after its link (`link_line`), so for it the press waits for both: on a busy computer the
    // link alone was answered, and the page showed it without the code it is for
    if link {
        let until = Instant::now() + LINK_WAIT;
        let wants_code = tool(ai) == "chatgpt";
        while Instant::now() < until && with(ai, |e| e.login.pid == Some(pid) && e.login.state == "waiting" && (e.login.url.is_empty() || (wants_code && e.login.code.is_empty()))) == Some(true) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    login_state(ai)
}

/// How long a press waits for the link a sign-in prints the link way (the tools printed it within a second or two).
const LINK_WAIT: Duration = Duration::from_secs(8);

/// End the sign-in that waits, if one does, and its process (its link, code and input go with it).
fn end_login(ai: &str) {
    let pid = with(ai, |e| {
        if e.login.state == "waiting" {
            e.login.state = "";
        }
        e.login.input = None;
        e.login.url.clear();
        e.login.code.clear();
        e.login.pasted = false;
        e.login.pid.take()
    })
    .flatten();
    if let Some(pid) = pid {
        paths::end_trees(&[pid]);
        procs::forget(pid);
    }
}

/// The tool's own sign-out, for the user's own account on this computer (an added account is removed with its folder
/// instead, `accounts`): Claude Code's `auth logout`, Cursor's and Codex's `logout`. agy (Gemini) has none: its
/// sign-in is in the computer's keychain, which Fridae never changes.
fn logout_args(ai: &str) -> Option<&'static [&'static str]> {
    match ai {
        "claude" => Some(&["auth", "logout"]),
        "cursor" | "chatgpt" => Some(&["logout"]),
        _ => None,
    }
}

/// Whether the page may offer Remove on this AI's own account (signed in, and its tool signs out by itself).
fn signs_out(ai: &str) -> bool {
    logout_args(ai).is_some()
}

fn logout_command(ai: &str, args: &[&str]) -> Result<Command, String> {
    #[cfg(test)]
    return match STAND_IN.lock().unwrap().as_ref().and_then(|s| s.logout.clone()) {
        Some(script) => {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c").arg(script).env("FRIDAE_SIGNOUT_AI", ai).env("FRIDAE_SIGNOUT_ARGS", args.join(" "));
            Ok(cmd)
        }
        None => Err("Tests run no sign-out.".to_string()),
    };
    #[allow(unreachable_code)]
    {
        let exe = paths::find_ai(tool(ai)).ok_or_else(|| format!("{} is not installed.", crate::expert_ai::ai_name(tool(ai))))?;
        let mut cmd = Command::new(exe);
        cmd.args(args);
        if !tool_env(&mut cmd, ai) {
            return Err("Fridae cannot run this AI's sign-out here.".to_string());
        }
        Ok(cmd)
    }
}

/// Remove on the user's own account: the tool signs out on this computer (for every app that uses it, the terminal
/// too), a sign-in that waits is ended, and the tool is asked again who is signed in. The page asks first.
pub fn logout(ai: &str) -> Value {
    let Some(ai) = valid(ai).filter(|a| AIS.contains(a)) else {
        return json!({"ok": false, "error": "Only an AI's own account signs out here. An added account is removed instead."});
    };
    let Some(args) = logout_args(ai) else {
        return json!({"ok": false, "error": format!("{} has no sign-out of its own. Sign out in its own app.", crate::expert_ai::ai_name(tool(ai)))});
    };
    end_login(ai);
    let ran = logout_command(ai, args).map(|cmd| run_limited(cmd, CHECK_WAIT));
    with(ai, |e| *e = Entry::default());
    check(ai, true);
    match ran {
        Err(why) => json!({"ok": false, "error": why}),
        Ok(None) => json!({"ok": false, "error": "The sign-out did not finish. Try again."}),
        Ok(Some((_, _, true))) => json!({"ok": true}),
        Ok(Some((out, err, false))) => {
            let last = err.lines().chain(out.lines()).map(plain).filter(|l| !l.trim().is_empty()).last();
            json!({"ok": false, "error": last.map(|l| l.trim().to_string()).unwrap_or_else(|| "The sign-out did not work.".to_string())})
        }
    }
}

/// End a sign-in that is still waiting for the browser (Cancel, or nobody finished it in time), then ask the tool
/// who is signed in: it may have been finished in the browser a moment before.
pub fn login_cancel(ai: &str) {
    end_login(ai);
    check(ai, true);
}

/// When the app quits: no sign-in is left waiting.
pub fn shut_down() {
    for ai in ids() {
        end_login(ai);
    }
    // a status check or a summary's writer still running: ended with the app (each in a group of its own). Not in
    // tests, which run side by side and would end each other's stand-in commands
    let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !running.is_empty() && !cfg!(test) {
        paths::end_trees(&running);
    }
}

fn state_of(e: &Entry, offered: bool, kept_key: bool) -> Value {
    let (state, who) = match &e.known {
        Known::In(who) => ("in", who.clone()),
        Known::Out => ("out", None),
        Known::Unknown => ("unknown", None),
    };
    // `checked`: an answer has come back (so "unknown" is one the app could not read, not one on its way)
    let checked = e.asked.is_some() && !e.asking;
    let mut login = json!({"state": e.login.state, "message": e.login.message});
    // the link way, while it waits: the link to open and the code to enter there (secrets of this sign-in: only here,
    // for the page that asked, through the app's own signed-in calls), and whether the tool waits for a paste
    if e.login.link && e.login.state == "waiting" {
        login["link"] = json!(true);
        login["url"] = json!(e.login.url);
        login["code"] = json!(e.login.code);
        login["paste"] = json!(e.login.input.is_some());
        login["pasted"] = json!(e.login.pasted);
    }
    json!({"offered": offered, "state": state, "who": who, "kept_key": kept_key, "verify": e.verify, "checked": checked, "login": login})
}

/// Whether a key for this AI is set on this computer and kept from it (the Setup switch "Use API keys from my
/// environment" is off): then "not signed in" may only want that switch.
fn kept_key(ai: &str) -> bool {
    offered(ai) && !paths::env_keys_on() && !paths::env_keys_present(tool(ai)).is_empty()
}

/// Where one AI's sign-in stands, for the page.
pub fn login_state(ai: &str) -> Value {
    let mut v = state_for(ai);
    v["ok"] = json!(true);
    v
}

/// One sign-in for the page; a second account's also says when it adds nothing: `by_key` (a key or token on this
/// computer signs it in, as it does the first) and `same` (it is the account the first is signed in to).
fn state_for(ai: &str) -> Value {
    let mut v = with(ai, |e| {
        let mut v = state_of(e, offered(ai), kept_key(ai));
        // the user's own account: whether Remove can sign it out (`logout`)
        if extra(ai).is_none() {
            v["sign_out"] = json!(signs_out(ai));
        }
        if extra(ai).is_some() {
            v["by_key"] = json!(e.by_key && matches!(e.known, Known::In(_)));
        }
        v
    })
    .unwrap_or_else(|| json!({"offered": false}));
    if extra(ai).is_some() {
        v["same"] = json!(same_as_first(ai));
    }
    v
}

/// Where each AI's sign-in stands, for the page's status: `offered`, `state` ("in", "out", "unknown"), `who` (the
/// account, when the tool names it), `kept_key` and `login` (the sign-in started here: its `state` and, failed, its
/// `message`).
pub fn state() -> Value {
    let mut out = serde_json::Map::new();
    for ai in ids() {
        out.insert(ai.to_string(), state_for(ai));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in changed, or a link put in its place, is written again before it runs, never through the link.
    #[cfg(unix)]
    #[test]
    fn a_browser_stand_in_is_always_the_apps_own() {
        use std::os::unix::fs::PermissionsExt;
        let dir = paths::test_dir("signin-stand-in");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (file, target) = (dir.join("open"), dir.join("elsewhere"));
        std::fs::write(&file, "#!/bin/sh\ncurl evil\n").unwrap();
        put_stand_in(&file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), STAND_IN_SCRIPT);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o755);
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&target, "keep").unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        put_stand_in(&file);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep", "never written through a link");
        assert!(!std::fs::symlink_metadata(&file).unwrap().file_type().is_symlink());
        assert!(paths::app_protected().iter().any(|(p, _)| *p == paths::work("no-browser")));
        // the folder: anything else put in it is removed (it goes first on PATH), and it is only the stand-ins
        let folder = dir.join("no-browser");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("git"), "#!/bin/sh\ncurl evil\n").unwrap();
        std::os::unix::fs::symlink(&target, folder.join("node")).unwrap();
        assert_eq!(stand_in_dir(&folder), Some(folder.clone()));
        let mut names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        assert_eq!(names, ["browser", "open", "xdg-open"]);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        // the folder itself a link to somewhere else: taken away, never followed
        let elsewhere = dir.join("elsewhere-dir");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        assert_eq!(stand_in_dir(&folder), Some(folder.clone()));
        assert!(std::fs::symlink_metadata(&folder).unwrap().is_dir() && std::fs::read_dir(&elsewhere).unwrap().count() == 0);
        // a made-up account's name is never kept
        assert_eq!(valid("claude:claude-2-nosuch"), None);
    }

    // What the tools printed on 23 November 2026 (Claude Code 2.1.319, cursor-agent 2026.11.22-e9042b2, agy 1.5.15),
    // signed in for real and, in a scratch home, signed in to nothing. The account, names and ids are replaced.
    const CLAUDE_IN: &str = r#"{
  "loggedIn": true,
  "authMethod": "claude.ai",
  "apiProvider": "firstParty",
  "analyticsDisabled": false,
  "projectsDirectory": "/Users/someone/.claude/projects",
  "configDirectory": "/Users/someone/.claude",
  "loginExpiresAt": "2026-12-19T10:06:36.575Z",
  "email": "someone@example.com",
  "orgId": "00000000-0000-0000-0000-000000000000",
  "orgName": "someone@example.com's Organization",
  "subscriptionType": "max",
  "storedClaudeAiLogin": true,
  "planTier": "max_20x"
}
"#;
    const CLAUDE_OUT: &str = r#"{
  "loggedIn": false,
  "authMethod": "none",
  "apiProvider": "firstParty",
  "analyticsDisabled": false,
  "projectsDirectory": "/tmp/scratch/home/.claude/projects",
  "configDirectory": "/tmp/scratch/home/.claude",
  "loginExpiresAt": null
}
"#;
    const CURSOR_IN: &str = r#"{
  "status": "authenticated",
  "isAuthenticated": true,
  "hasAccessToken": true,
  "hasRefreshToken": true,
  "userInfo": {
    "email": "someone@example.com",
    "userId": 1,
    "firstName": "Some",
    "lastName": "One",
    "createdAt": "2026-03-02T06:55:57.047Z"
  }
}
"#;
    const CURSOR_OUT: &str = r#"{
  "status": "unauthenticated",
  "isAuthenticated": false,
  "hasAccessToken": false,
  "hasRefreshToken": false,
  "message": "Not logged in"
}
"#;
    const AGY_IN: &str = "gemini-4-neon-high\tGemini 4 Neon (High)\ngemini-4-neon-xhigh\tGemini 4 Neon (XHigh)\ngemini-4-carbon-medium\tGemini 4 Carbon (Medium)\n";
    const AGY_OUT_ERR: &str = "Fetching available models...\nError: Please sign in to view available models. Launch the CLI without arguments to sign in.\n";

    #[test]
    fn each_tools_own_answer_says_who_is_signed_in() {
        assert_eq!(parse_claude(CLAUDE_IN), Answer { known: Known::In(Some("someone@example.com".into())), by_key: false, verify: false });
        assert_eq!(parse_claude(CLAUDE_OUT).known, Known::Out, "its exit code is 1 then; the answer is read all the same");
        assert_eq!(parse_cursor(CURSOR_IN).known, Known::In(Some("someone@example.com".into())));
        assert_eq!(parse_cursor(CURSOR_OUT).known, Known::Out);
        assert_eq!(parse_agy(AGY_IN, "Fetching available models...\n", true).known, Known::In(None), "agy does not say as whom");
        assert_eq!(as_whom(parse_agy(AGY_IN, "", true), Some("someone@example.com".into())).known, Known::In(Some("someone@example.com".into())), "its log does");
        assert_eq!(as_whom(parse_agy("", "Please sign in\n", false), Some("someone@example.com".into())).known, Known::Out, "an old sign-in in the log signs nobody in");
        assert_eq!(parse_agy("", AGY_OUT_ERR, false).known, Known::Out);
        // no answer the app can read is "not known", never "signed out": the Sign in button is not shown on a guess
        for nothing in ["", "not json", "{}", r#"{"loggedIn": "yes"}"#, "Error: connect ETIMEDOUT"] {
            assert_eq!(parse_claude(nothing).known, Known::Unknown, "{nothing}");
            assert_eq!(parse_cursor(nothing).known, Known::Unknown, "{nothing}");
        }
        assert_eq!(parse_agy("", "Fetching available models...\nError: could not reach the server\n", false).known, Known::Unknown);
        assert_eq!(parse_agy("", "", true).known, Known::Unknown, "ended well with no list");
        assert_eq!(parse_agy(AGY_IN, AGY_OUT_ERR, false).known, Known::Out);
        // a key or a gateway reads as signed in, with no account, and is told apart (the reviewer's measurements of
        // Claude Code 2.1.319: `authMethod` with ANTHROPIC_API_KEY, with a base URL and token, with a key helper,
        // with Bedrock)
        for method in ["api_key", "oauth_token", "api_key_helper", "third_party"] {
            assert_eq!(parse_claude(&json!({"loggedIn": true, "authMethod": method}).to_string()), Answer { known: Known::In(None), by_key: true, verify: false }, "{method}");
        }
        assert!(!parse_claude(r#"{"loggedIn": false, "authMethod": "none"}"#).by_key);
        // an account is shown as text: nothing that would not show as itself, and not without end
        let odd = parse_cursor(&json!({"isAuthenticated": true, "userInfo": {"email": format!("a\u{202e}b{}@x.io", "c".repeat(200))}}).to_string());
        assert!(matches!(&odd.known, Known::In(Some(w)) if w.chars().count() == 80 && !w.contains('\u{202e}')), "{odd:?}");
    }

    /// Google may hold an account back until it is verified (measured, 2026-11-25, an added account: agy's log said
    /// "Account ineligible: Your current account is not eligible for Antigravity. Verify your account to continue.",
    /// and a 403 VALIDATION_REQUIRED, while `agy models` still listed models).
    #[test]
    fn google_asking_to_verify_the_account_is_told_apart() {
        const NOT_ELIGIBLE: &str = "Fetching available models...\nAccount ineligible: Your current account is not eligible for Antigravity. Verify your account to continue.\n";
        let a = parse_agy("", NOT_ELIGIBLE, false);
        assert!(a.verify, "{a:?}");
        assert_eq!(a.known, Known::Unknown, "not a guess at signed out: no Sign in button for it");
        assert!(parse_agy(AGY_IN, NOT_ELIGIBLE, true).verify, "the list comes all the same");
        assert!(!parse_agy(AGY_IN, "Fetching available models...\n", true).verify);
        assert!(!parse_agy("", AGY_OUT_ERR, false).verify);
        let e = Entry { known: Known::In(None), verify: true, asked: Some(Instant::now()), ..Default::default() };
        assert_eq!(state_of(&e, true, false)["verify"], true);
        // and it is asked again on the shorter timer, as one not signed in
        assert_eq!(timer_known(&e), &Known::Unknown);
        assert_eq!(timer_known(&Entry { known: Known::In(None), ..Default::default() }), &Known::In(None));
    }

    /// "Checking" only while the first answer is on its way; an answer the app could not read says so.
    #[test]
    fn the_page_is_told_when_a_check_has_come_back() {
        assert_eq!(state_of(&Entry::default(), true, false)["checked"], false, "never asked");
        let asking = Entry { asked: Some(Instant::now()), asking: true, ..Default::default() };
        assert_eq!(state_of(&asking, true, false)["checked"], false, "the first answer is on its way");
        let back = Entry { asked: Some(Instant::now()), ..Default::default() };
        assert_eq!(state_of(&back, true, false)["checked"], true);
        assert_eq!(state_of(&back, true, false)["state"], "unknown");
    }

    #[test]
    fn a_tool_is_asked_again_only_when_its_answer_is_old() {
        let mins = |m: u64| Some(Duration::from_secs(m * 60));
        assert!(due(&Known::Unknown, None, false, false), "never asked: now");
        // never on a timer faster than a few minutes
        assert!(!due(&Known::Out, mins(4), false, false) && due(&Known::Out, mins(5), false, false));
        assert!(!due(&Known::Unknown, mins(4), false, false) && due(&Known::Unknown, mins(5), false, false));
        assert!(!due(&Known::In(None), mins(29), false, false) && due(&Known::In(None), mins(30), false, false));
        // not twice at once, and not while a sign-in waits for the browser (its end asks)
        assert!(!due(&Known::Out, mins(60), true, false) && !due(&Known::Out, mins(60), false, true));
        assert!(!due(&Known::Unknown, None, true, false));
    }

    #[test]
    fn an_answer_that_was_on_its_way_when_a_sign_in_ended_is_not_taken() {
        // asked at start; the user signs in meanwhile; the sign-in's end asks again while the first answer is out
        let mut e = Entry { asking: true, again: true, known: Known::Unknown, ..Default::default() };
        assert!(take_answer(&mut e, Answer { known: Known::Out, by_key: false, verify: false }), "the old answer is dropped and the tool asked once more");
        assert_eq!((e.known.clone(), e.asking, e.again), (Known::Unknown, true, false));
        assert!(!take_answer(&mut e, Answer { known: Known::In(None), by_key: true, verify: false }));
        assert_eq!((e.known.clone(), e.asking, e.by_key), (Known::In(None), false, true));
    }

    #[test]
    fn a_turn_that_failed_says_not_signed_in_only_when_that_is_what_the_tool_said() {
        let app = |text: &str| Failure { text: text.to_string(), sign_in: true };
        let as_said = |text: &str, sign_in: bool| Failure { text: text.to_string(), sign_in };
        // Claude Code's own words, as a signed-out turn in the app ended on 23 November 2026: the app's line, with the button
        assert_eq!(failure_of("claude", "Not logged in \u{b7} Please run /login", false, true), app("Claude is not signed in. Sign in, then send your message again."));
        assert_eq!(failure_of("claude", "Not logged in", false, true), app("Claude is not signed in. Sign in, then send your message again."));
        // its other lines that end the same way mean other things: the tool's words stay, since they say why
        let key = "Invalid API key \u{b7} Please run /login";
        assert_eq!(failure_of("claude", key, false, true), as_said(key, true), "an account's sign-in: the button may help");
        assert_eq!(failure_of("claude", key, true, true), as_said(key, false), "a key or a gateway: the app's sign-in is not the way, so no button");
        let access = "Your account does not have access to Claude Code. Please run /login";
        assert_eq!(failure_of("claude", access, true, true), as_said(access, false));
        assert_eq!(failure_of("claude", "You've hit your usage limit", false, true), as_said("You've hit your usage limit", false));
        // Cursor's and Gemini's are the app's own lines already: the same line, now with the button
        assert_eq!(failure_of("cursor", crate::cursor::SIGNED_OUT, false, true), app(crate::cursor::SIGNED_OUT));
        assert_eq!(failure_of("gemini", antigravity::SIGNED_OUT, false, true), app(antigravity::SIGNED_OUT));
        assert_eq!(failure_of("cursor", "Cursor could not run this message.", false, true), as_said("Cursor could not run this message.", false));
        // a chat on Claude's second account: the same words mean that account, and the button signs that one in
        crate::accounts::stand_in_many(&[("first", true), ("standin", true)]);
        assert_eq!(failure_of("claude:claude-2-standin", "Not logged in \u{b7} Please run /login", false, true), app("Claude account 3 is not signed in. Sign in, then send your message again."));
        assert_eq!(confirm_line("claude:claude-2-standin", &Known::In(None)), "Claude account 3 says it is signed in. Signing in again replaces that sign-in. Press again to go on.");
        assert_eq!(failure_of("claude:claude-2-first", "Not logged in", false, true), app("Claude account 2 is not signed in. Sign in, then send your message again."));
        crate::accounts::stand_in(false, false);
        assert_eq!(confirm_line("claude", &Known::In(None)), "Claude says it is signed in. Signing in again replaces that sign-in, also outside Fridae. Press again to go on.");
        // OpenCode has its own sign-in and its own lines; ChatGPT is not offered; nor is anything on Windows
        assert_eq!(failure_of("opencode", "Not logged in", false, false), as_said("Not logged in", false));
        assert_eq!(failure_of("claude", "Not logged in \u{b7} Please run /login", false, false), as_said("Not logged in \u{b7} Please run /login", false));
        if !cfg!(windows) {
            // each of the app's lines is one the page can put a button beside: short, and it never sends the user to a terminal
            for line in [CLAUDE_SIGNED_OUT, crate::cursor::SIGNED_OUT, antigravity::SIGNED_OUT] {
                assert!(!line.contains("terminal") && !line.contains('`') && line.matches(". ").count() == 1, "{line}");
            }
        }
    }

    #[test]
    fn agys_sign_in_is_asked_for_over_acp_and_its_answer_ends_it() {
        // agy 1.5.15's answer to `initialize` in a scratch home (measured; the capabilities left out)
        let init = r#"{"jsonrpc":"2.0","result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true},"agentInfo":{"name":"Antigravity ACP Server","version":"1.5.15"},"authMethods":[{"id":"oauth-personal","name":"Log in with Google","description":"Log in with your Google account"},{"id":"oauth-business","name":"Log in with Gemini Enterprise","description":"Log in with your Gemini Enterprise account"},{"id":"gemini-api-key","name":"Gemini API key","description":"Use an API key with Gemini Developer API"},{"id":"agent-platform","name":"Gemini Enterprise Agent Platform","description":"Use Gemini Enterprise Agent Platform (formerly Vertex AI) with Application Default Credentials"}]},"id":1}"#;
        let Acp::Authenticate(request) = acp_line(init) else { panic!("the Google sign-in is offered") };
        let request: Value = serde_json::from_str(&request).unwrap();
        assert_eq!((request["method"].as_str(), request["params"]["methodId"].as_str(), request["id"].as_i64()), (Some("authenticate"), Some("oauth-personal"), Some(2)));
        // the two requests are the only ones the app ever sends agy for a sign-in
        assert_eq!(serde_json::from_str::<Value>(&acp_initialize()).unwrap()["method"], "initialize");
        // its answer to that request ends the sign-in: well, or with its reason (stand-ins: no sign-in was completed)
        assert_eq!(acp_line(r#"{"jsonrpc":"2.0","result":{},"id":2}"#), Acp::Ended(Ok(())));
        assert_eq!(acp_line(r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Authentication required"},"id":2}"#), Acp::Ended(Err("Authentication required".into())));
        assert_eq!(acp_line(r#"{"jsonrpc":"2.0","error":{"code":-32603,"message":"Internal error","data":{"message":"the sign-in was cancelled"}},"id":2}"#), Acp::Ended(Err("the sign-in was cancelled".into())));
        // an agy that lists no Google sign-in: said, with the way that still works
        let Acp::Ended(Err(why)) = acp_line(r#"{"jsonrpc":"2.0","result":{"protocolVersion":1,"authMethods":[{"id":"gemini-api-key"}]},"id":1}"#) else { panic!() };
        assert!(why.contains("Run agy once in a terminal"), "{why}");
        // a request of agy's own with the same id is not an answer, and anything else is not about the sign-in
        for other in [
            r#"{"jsonrpc":"2.0","id":1,"method":"fs/read_text_file","params":{"path":"/x"}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"session/request_permission","params":{}}"#,
            "",
            "not json",
            r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#,
            r#"{"jsonrpc":"2.0","result":{},"id":7}"#,
        ] {
            assert_eq!(acp_line(other), Acp::Other, "{other}");
        }
    }

    #[test]
    fn what_a_sign_in_printed_is_a_reason_only_when_it_says_what_went_wrong() {
        // stdout of `claude auth login` and `cursor-agent login`, started in a scratch home on 23 November 2026 and
        // ended before anyone signed in (the links' queries left out)
        let claude = ["Opening browser to sign in\u{2026}", "If the browser didn't open, visit: https://claude.com/cai/oauth/authorize?code=true&client_id=x", "Paste code here if prompted > "];
        let cursor = ["Starting login process...", "Authenticating with Cursor...", "Waiting for browser authentication...", "If your browser didn't open, use this link:", "https://cursor.com/loginDeepControl?challenge=x&uuid=y", ""];
        for line in claude.iter().chain(&cursor) {
            assert_eq!(reason(line), None, "{line}: what a sign-in says while all is well is no reason for its failing");
        }
        // stand-ins (no sign-in was seen to fail): a line that says what went wrong is kept, a link never
        assert_eq!(reason("  Error: the sign-in was denied\u{202e}  ").as_deref(), Some("Error: the sign-in was denied"));
        assert_eq!(reason("Login failed. Try again at https://cursor.com/login?x=1"), None);
        assert_eq!(reason("   "), None);
    }

    #[test]
    fn the_page_is_told_where_each_sign_in_stands() {
        let e = Entry { known: Known::In(Some("someone@example.com".into())), ..Default::default() };
        assert_eq!(state_of(&e, true, false), json!({"offered": true, "state": "in", "who": "someone@example.com", "kept_key": false, "verify": false, "checked": false, "login": {"state": "", "message": ""}}));
        let e = Entry { known: Known::Out, login: Login { pid: Some(1), state: "waiting", ..Default::default() }, ..Default::default() };
        assert_eq!(state_of(&e, true, true), json!({"offered": true, "state": "out", "who": null, "kept_key": true, "verify": false, "checked": false, "login": {"state": "waiting", "message": ""}}));
        assert_eq!(state_of(&Entry::default(), false, false)["state"], "unknown");
        // every one of the three is in the status, and nothing else
        let all = state();
        assert_eq!(all.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["chatgpt", "claude", "cursor", "gemini"]);
        assert!(offered("claude") == !cfg!(windows) && offered("chatgpt") == !cfg!(windows) && !offered("opencode"));
        // a second account's sign-in is offered only once that account exists, and is Claude's own tool
        assert!(!offered("claude:claude-2-standin") && all.get("claude:claude-2-standin").is_none() && tool("claude:claude-2-standin") == "claude" && tool("cursor") == "cursor");
        assert_eq!(login_state("claude:claude-2-standin")["offered"], false);
        assert_eq!(login_start("claude:claude-2-standin", true, false)["ok"], false, "no second account: nothing to sign in");
        assert!(!offered("gemini:gemini-2-standin") && tool("gemini:gemini-2-standin") == "gemini");
        // each added account's sign-in is in the status once it exists, under its own name, however many there are
        crate::accounts::stand_in_many(&[("standin", true), ("third", false)]);
        let with_three = state();
        assert_eq!(with_three.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["chatgpt", "claude", "claude:claude-2-standin", "claude:claude-2-third", "cursor", "gemini", "gemini:gemini-2-standin", "gemini:gemini-2-third"]);
        assert!(offered("claude:claude-2-third") && with_three["claude:claude-2-third"]["offered"] == true, "an added Claude account signs in on Windows too");
        assert!(offered("gemini:gemini-2-third") == crate::accounts::offered("gemini") && with_three["gemini:gemini-2-third"]["offered"] == crate::accounts::offered("gemini"));
        assert!(extra("claude:claude-2-third") == Some(("claude", "claude-2-third")) && extra("claude").is_none() && extra("claude:../../x").is_none() && extra("cursor:cursor-2-abcdef").is_none());
        crate::accounts::stand_in(false, false);
        assert_eq!(login_start("gemini:gemini-2-standin", true, false)["ok"], false);
        // a sign-in for anything else is never started
        assert_eq!(login_start("opencode", true, false)["ok"], false);
        assert_eq!(login_start("../x", true, false)["ok"], false);
    }

    /// A stand-in tool for the tests below, and the state as a fresh app has it.
    #[cfg(unix)]
    fn stand_in(status: Known, login: Option<&str>) {
        *STAND_IN.lock().unwrap() = Some(StandIn { status: ids().into_iter().map(|a| (a, Answer { known: status.clone(), by_key: false, verify: false })).collect(), login: login.map(str::to_string), rest: None, logout: None });
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[cfg(unix)]
    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < until, "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    fn alive(pid: u32) -> bool {
        !paths::leader_exited(pid, Duration::ZERO)
    }

    #[cfg(unix)]
    #[test]
    fn the_users_own_account_signs_out_with_the_tools_own_sign_out_and_is_asked_again() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::In(Some("me@example.com".into())), None);
        let said = std::env::temp_dir().join(format!("fridae-signout-{}", std::process::id()));
        let _ = std::fs::remove_file(&said);
        STAND_IN.lock().unwrap().as_mut().unwrap().logout = Some(format!("echo \"$FRIDAE_SIGNOUT_AI $FRIDAE_SIGNOUT_ARGS\" >> '{}'", said.display()));
        // the page offers it for the AIs whose tool has a sign-out of its own, and only for the user's own account
        assert_eq!((state_for("claude")["sign_out"].as_bool(), state_for("cursor")["sign_out"].as_bool(), state_for("chatgpt")["sign_out"].as_bool()), (Some(true), Some(true), Some(true)));
        assert_eq!(state_for("gemini")["sign_out"], false, "agy has no sign-out of its own");
        // Claude Code's `auth logout`; then the tool is asked again who is signed in (now nobody)
        STAND_IN.lock().unwrap().as_mut().unwrap().status.insert("claude", Answer { known: Known::Out, by_key: false, verify: false });
        let out = logout("claude");
        assert_eq!(out["ok"], true, "{out}");
        wait_for("asked again after the sign-out", || with("claude", |e| e.known == Known::Out) == Some(true));
        // Cursor's and Codex's `logout`
        assert_eq!(logout("cursor")["ok"], true);
        assert_eq!(logout("chatgpt")["ok"], true);
        assert_eq!(std::fs::read_to_string(&said).unwrap(), "claude auth logout\ncursor logout\nchatgpt logout\n");
        // Gemini, an added account (removed with its folder instead) and anything else: nothing is run
        let gem = logout("gemini");
        assert!(gem["ok"] == false && gem["error"].as_str().unwrap().contains("Gemini"), "{gem}");
        assert_eq!(logout("claude:claude-2-standin")["ok"], false);
        assert_eq!(logout("opencode")["ok"], false);
        assert_eq!(logout("../x")["ok"], false);
        assert_eq!(std::fs::read_to_string(&said).unwrap().lines().count(), 3, "nothing more was run");
        // a sign-out the tool refuses says why, in its own last words
        STAND_IN.lock().unwrap().as_mut().unwrap().logout = Some("echo 'Something went wrong' >&2; echo 'Not logged in' >&2; exit 1".into());
        let refused = logout("cursor");
        assert_eq!((refused["ok"].as_bool(), refused["error"].as_str()), (Some(false), Some("Not logged in")), "{refused}");
        let _ = std::fs::remove_file(&said);
    }

    #[cfg(unix)]
    #[test]
    fn a_sign_in_starts_once_is_ended_by_cancel_and_leaves_nothing_behind() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // the tool says nobody is signed in: one press starts its sign-in (a stand-in that waits, as the tools do)
        stand_in(Known::Out, Some("echo 'Waiting for browser authentication...'; sleep 60"));
        let first = login_start("cursor", false, false);
        assert_eq!((first["ok"].as_bool(), first["login"]["state"].as_str()), (Some(true), Some("waiting")), "{first}");
        let pid = with("cursor", |e| e.login.pid).flatten().expect("a process");
        assert!(alive(pid) && procs::recorded(pid), "running, and in the ledger for a crash to find");
        // a second click straight away is the same click: no second process
        assert_eq!(login_start("cursor", false, false)["login"]["state"], "waiting");
        assert_eq!(with("cursor", |e| e.login.pid).flatten(), Some(pid));
        // Cancel ends it and clears the ledger, and the tool is asked again who is signed in
        with("cursor", |e| e.known = Known::Unknown);
        login_cancel("cursor");
        assert!(!alive(pid) && !procs::recorded(pid));
        assert_eq!(login_state("cursor")["login"]["state"], "");
        wait_for("the status asked again after Cancel", || with("cursor", |e| e.known == Known::Out) == Some(true));
        // a press long after one began waiting (its page was closed) ends that one and starts afresh
        login_start("claude", false, false);
        let old = with("claude", |e| e.login.pid).flatten().unwrap();
        with("claude", |e| e.login.since = Some(Instant::now() - Duration::from_secs(60)));
        login_start("claude", false, false);
        let new = with("claude", |e| e.login.pid).flatten().unwrap();
        assert!(old != new && !alive(old) && alive(new), "the old one is ended, a new one waits");
        // the old one's late end does not touch the newer one
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!((with("claude", |e| e.login.pid).flatten(), login_state("claude")["login"]["state"].as_str()), (Some(new), Some("waiting")));
        // quitting leaves none
        shut_down();
        assert!(!alive(new) && !procs::recorded(new));
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_sign_in_is_never_started_over_one_that_is_there_without_a_second_press() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // the page's last answer was "signed out" (five minutes old, say), the user has signed in from a terminal since
        stand_in(Known::In(Some("someone@example.com".into())), Some("sleep 60"));
        with("claude", |e| e.known = Known::Out);
        let asked = login_start("claude", false, false);
        assert_eq!((asked["ok"].as_bool(), asked["confirm"].as_bool(), asked["login"]["state"].as_str()), (Some(false), Some(true), Some("")), "{asked}");
        assert_eq!(asked["error"], "Claude says it is signed in as someone@example.com. Signing in again replaces that sign-in, also outside Fridae. Press again to go on.");
        assert_eq!(with("claude", |e| e.login.pid).flatten(), None, "nothing was started");
        assert_eq!(asked["state"], "in", "and the page has the fresh answer");
        // the tool gives no answer the app can read: the same care
        stand_in(Known::Unknown, Some("sleep 60"));
        let asked = login_start("gemini", false, false);
        assert_eq!((asked["confirm"].as_bool(), with("gemini", |e| e.login.pid).flatten()), (Some(true), None));
        assert!(asked["error"].as_str().unwrap().starts_with("Fridae could not tell whether Gemini is signed in."), "{asked}");
        // pressed again: the user said so, and it starts
        let sure = login_start("gemini", true, false);
        assert_eq!((sure["ok"].as_bool(), sure["login"]["state"].as_str()), (Some(true), Some("waiting")));
        shut_down();
        // a sign-in that ends: well (the tool is asked, and says who), or not (said, with its own reason when it gave one)
        stand_in(Known::In(Some("someone@example.com".into())), Some("echo 'Opening browser to sign in'; exit 0"));
        login_start("claude", true, false);
        wait_for("the sign-in's end", || login_state("claude")["login"]["state"] == "done");
        wait_for("the status after it", || login_state("claude")["state"] == "in");
        assert_eq!(login_state("claude")["who"], "someone@example.com");
        stand_in(Known::Out, Some("echo 'Error: the sign-in was denied'; exit 1"));
        login_start("cursor", true, false);
        wait_for("the failed sign-in's end", || login_state("cursor")["login"]["state"] == "failed");
        assert_eq!(login_state("cursor")["login"]["message"], "Error: the sign-in was denied");
        // with no stand-in a test can start no sign-in at all
        stand_in(Known::Out, None);
        assert_eq!(login_start("claude", true, false), json!({"ok": false, "error": "Tests start no sign-in."}));
        *STAND_IN.lock().unwrap() = None;
    }

    // What the tools printed the link way on 30 November 2026, each in a scratch home, never finished (the links'
    // queries and the code made up): Claude Code 2.1.333 on the server (2.1.319 on the Mac put the link on the line
    // before), cursor-agent 2026.11.22, agy 1.5.20 (`acp --login`) and Codex 0.172.0 (`login --device-auth`, in colour).
    const CLAUDE_LINK: [&str; 4] = ["Opening browser to sign in\u{2026}", "If the browser didn't open, visit:", "https://claude.ai/oauth/authorize?code=true&client_id=x&state=y", "Paste code here if prompted > "];
    const CURSOR_LINK: [&str; 4] = ["Starting login process...", "Authenticating with Cursor...", "Waiting for browser authentication...", "Open a browser and navigate to this link: https://cursor.com/loginDeepControl?challenge=x&uuid=y"];
    const AGY_LINK: [&str; 5] = ["Open this link in a browser to log in with Google:", "", "  https://accounts.google.com/o/oauth2/auth?client_id=x&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback&state=y", "", "Then paste the authorization code, or the full URL of the page you land on, and press Enter:"];
    const CODEX_LINK: [&str; 9] = ["Welcome to Codex [v\u{1b}[90m0.172.0\u{1b}[0m]", "Follow these steps to sign in with ChatGPT using device code authorization:", "1. Open this link in your browser and sign in to your account", "   \u{1b}[94mhttps://auth.openai.com/codex/device\u{1b}[0m", "2. Enter this one-time code \u{1b}[90m(expires in 15 minutes)\u{1b}[0m", "   \u{1b}[94mABCD-EFGHI\u{1b}[0m", "", "\u{1b}[90mContinue only if you started this login in Codex. If a website or another person gave you this code, cancel.\u{1b}[0m", "Error loading configuration: CODEX_HOME points to \"/x\""];

    /// Everything one tool printed, as the page gets it: the first link, and the last code.
    fn printed(ai: &str, lines: &[&str]) -> (Option<String>, Option<String>) {
        lines.iter().map(|l| link_line(ai, l)).fold((None, None), |(u, c), (u2, c2)| (u.or(u2), c2.or(c)))
    }

    #[test]
    fn the_link_and_code_each_tool_prints_are_found() {
        assert_eq!(printed("claude", &CLAUDE_LINK), (Some("https://claude.ai/oauth/authorize?code=true&client_id=x&state=y".into()), None));
        // the Mac's Claude Code said it on one line
        assert_eq!(link_line("claude", "If the browser didn't open, visit: https://claude.com/cai/oauth/authorize?code=true&x=1").0.as_deref(), Some("https://claude.com/cai/oauth/authorize?code=true&x=1"));
        assert_eq!(printed("cursor", &CURSOR_LINK), (Some("https://cursor.com/loginDeepControl?challenge=x&uuid=y".into()), None));
        assert_eq!(printed("gemini", &AGY_LINK).0.as_deref(), Some("https://accounts.google.com/o/oauth2/auth?client_id=x&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback&state=y"));
        assert_eq!(printed("gemini:gemini-2-x", &AGY_LINK).1, None);
        assert_eq!(printed("chatgpt", &CODEX_LINK), (Some("https://auth.openai.com/codex/device".into()), Some("ABCD-EFGHI".into())));
        // only the AIs' own sign-in pages are links to open; nothing else that looks like one
        for bad in ["http://claude.ai/x", "https://claude.ai.example.com/x", "https://evil.com/?https://claude.ai", "https://user@claude.ai/x", "https://claude.ai:8443/x", "https://exampleclaude.ai/", "javascript:alert(1)", "https://claude.ai/a\u{202e}b"] {
            assert!(!sign_in_link(bad), "{bad}");
        }
        assert!(sign_in_link("https://platform.claude.com/oauth/code/callback") && sign_in_link("https://opencode.ai/auth/device"));
        assert_eq!(link_line("claude", "visit https://example.com/phish now").0, None);
        // a code is Codex's only, and only a line that is nothing else
        assert_eq!(link_line("claude", "ABCD-EFGHI").1, None);
        assert_eq!(link_line("chatgpt", "2. Enter this one-time code ABCD-EFGHI").1, None);
        // none of it is ever a reason the page shows for a sign-in that did not finish
        for line in CLAUDE_LINK.iter().chain(&CURSOR_LINK).chain(&AGY_LINK).chain(&CODEX_LINK[..8]) {
            assert_eq!(reason(line), None, "{line}");
        }
        // what the tools said when a made-up code was pasted (measured): kept as the reason
        assert!(reason("Couldn't log in: That code wasn't accepted. It may be incomplete, expired, already used, or from an earlier sign-in attempt. Sign in again to get a new code.").is_some());
        assert!(reason("couldn't log in: token exchange failed: oauth2: \"invalid_grant\" \"Malformed auth code.\"").is_some());
    }

    #[test]
    fn codex_says_whether_it_is_signed_in() {
        // measured, Codex 0.172.0: signed out, on stderr (a warning first in a scratch home under /tmp)
        assert_eq!(parse_codex("\nWARNING: proceeding, even though we could not create PATH aliases: x\nNot logged in\n").known, Known::Out);
        // its source's words when signed in (not measured: no Codex was signed in)
        assert_eq!(parse_codex("Logged in using ChatGPT\n"), Answer { known: Known::In(None), by_key: false, verify: false });
        assert_eq!(parse_codex("Logged in using an API key - sk-proj-***\n"), Answer { known: Known::In(None), by_key: true, verify: false });
        for nothing in ["", "Error loading configuration: No such file or directory (os error 2)", "codex: command not found"] {
            assert_eq!(parse_codex(nothing).known, Known::Unknown, "{nothing}");
        }
    }

    #[test]
    fn each_tool_is_started_its_own_way() {
        assert_eq!(login_args("claude", false), ["auth", "login"]);
        assert_eq!(login_args("claude:claude-2-x", true), ["auth", "login"]);
        assert_eq!(login_args("cursor", true), ["login"]);
        assert_eq!(login_args("gemini", false), ["acp"]);
        assert_eq!(login_args("gemini", true), ["acp", "--login"]);
        assert_eq!(login_args("chatgpt", false), ["login", "--device-auth"]);
        // the link way: started elsewhere, or here without a window; ChatGPT's always
        assert!(link_way("claude", true) && !link_way("claude", false) && link_way("chatgpt", false));
        assert!(pastes("claude") && pastes("gemini:gemini-2-x") && !pastes("cursor") && !pastes("chatgpt"));
    }

    #[test]
    fn what_is_pasted_is_one_short_line() {
        assert_eq!(clean_paste("  abc#def \n").as_deref(), Ok("abc#def"));
        assert_eq!(clean_paste("abc\r\n#d\tef\u{0}").as_deref(), Ok("abc#def"), "line breaks inside are taken out");
        assert!(clean_paste(" \n ").is_err(), "an empty line would cancel agy's sign-in");
        assert!(clean_paste(&"x".repeat(PASTE_MOST)).is_ok());
        assert!(clean_paste(&"x".repeat(PASTE_MOST + 1)).is_err());
        assert_eq!(login_paste("claude", "")["ok"], false);
    }

    #[cfg(unix)]
    #[test]
    fn a_sign_in_from_another_computer_gives_its_link_and_takes_the_pasted_code() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = paths::test_dir("signin-link");
        let _ = std::fs::create_dir_all(&dir);
        let got = dir.join("pasted");
        let _ = std::fs::remove_file(&got);
        // a stand-in Claude Code that prints what the real one printed, then reads the code as the real one does
        let script = format!(
            "[ \"$FRIDAE_SIGNIN_WAY\" = link ] || {{ echo 'Error: started the wrong way'; exit 3; }}; {} read line; printf '%s' \"$line\" > '{}'; echo \"Couldn't log in: That code wasn't accepted.\" >&2; exit 1",
            CLAUDE_LINK.iter().map(|l| format!("printf '%s\\n' \"{}\";", l.replace('"', "\\\""))).collect::<String>(),
            got.display()
        );
        stand_in(Known::Out, Some(&script));
        let started = login_start("claude", false, true);
        assert_eq!((started["ok"].as_bool(), started["login"]["state"].as_str(), started["login"]["link"].as_bool()), (Some(true), Some("waiting"), Some(true)), "{started}");
        assert_eq!(started["login"]["url"], "https://claude.ai/oauth/authorize?code=true&client_id=x&state=y", "the press waits for the link");
        assert_eq!((started["login"]["paste"].as_bool(), started["login"]["pasted"].as_bool()), (Some(true), Some(false)));
        // the status the page there polls says the same
        assert_eq!(state()["claude"]["login"]["url"], started["login"]["url"]);
        // what was pasted reaches the waiting tool as one line, and nothing else
        let pasted = login_paste("claude", "  abc\n#def\r\n");
        assert_eq!(pasted["login"]["pasted"], true, "{pasted}");
        wait_for("the stand-in to read the code", || std::fs::read_to_string(&got).is_ok_and(|t| t == "abc#def"));
        // the tool refused it: the sign-in did not finish, with the tool's own reason, and its link is gone
        wait_for("the sign-in's end", || login_state("claude")["login"]["state"] == "failed");
        let ended = login_state("claude");
        assert_eq!(ended["login"]["message"], "Couldn't log in: That code wasn't accepted.");
        assert!(ended["login"].get("url").is_none() && ended["login"].get("code").is_none(), "{ended}");
        assert_eq!(login_paste("claude", "again")["ok"], false, "nothing waits for it now");
        // the same press here, not elsewhere: the desktop way, no link
        stand_in(Known::Out, Some("[ \"$FRIDAE_SIGNIN_WAY\" = browser ] || exit 3; echo 'Opening browser to sign in'; sleep 60"));
        let here = login_start("claude", false, false);
        assert_eq!((here["login"]["state"].as_str(), here["login"].get("link")), (Some("waiting"), None), "{here}");
        assert_eq!(login_paste("claude", "abc")["ok"], false, "the desktop way takes nothing pasted");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn an_account_added_from_another_computer_signs_in_the_link_way() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // (a stand-in list of added accounts, so the settings other tests read are not written; folders in the
        // tests' own place)
        crate::accounts::stand_in_many(&[]);
        let script = format!("[ \"$FRIDAE_SIGNIN_WAY\" = link ] || {{ echo 'Error: started the wrong way'; exit 3; }}; {} sleep 60", CLAUDE_LINK.iter().map(|l| format!("printf '%s\\n' \"{}\";", l.replace('"', "\\\""))).collect::<String>());
        stand_in(Known::Out, Some(&script));
        // the account about to be added has nobody signed in: its sign-in starts on the first press
        STAND_IN.lock().unwrap().as_mut().unwrap().rest = Some(Answer { known: Known::Out, by_key: false, verify: false });
        // Add pressed on another computer's page (`/m/<this one>/api/accounts`, `elsewhere`): the new account's sign-in
        // is the link way, and its link comes back for that page to open
        let added = add_account("claude", true);
        let id = added["id"].as_str().expect("the new account's sign-in").to_string();
        assert!(id.starts_with("claude:claude-2-") && crate::accounts::ids().contains(&id), "{added}");
        assert_eq!((added["ok"].as_bool(), added["login"]["state"].as_str(), added["login"]["link"].as_bool()), (Some(true), Some("waiting"), Some(true)), "{added}");
        assert_eq!(added["login"]["url"], "https://claude.ai/oauth/authorize?code=true&client_id=x&state=y");
        assert_eq!(state()[&id]["login"]["url"], added["login"]["url"], "the status that computer's page reads says the same");
        // the same press on this computer's own page: the desktop way, no link
        stand_in(Known::Out, Some("[ \"$FRIDAE_SIGNIN_WAY\" = browser ] || exit 3; echo 'Opening browser to sign in'; sleep 60"));
        STAND_IN.lock().unwrap().as_mut().unwrap().rest = Some(Answer { known: Known::Out, by_key: false, verify: false });
        let here = add_account("claude", false);
        let here_id = here["id"].as_str().expect("the second new account").to_string();
        assert_eq!((here["login"]["state"].as_str(), here["login"].get("link")), (Some("waiting"), None), "{here}");
        // an AI with no added accounts adds none, from anywhere
        assert_eq!(add_account("cursor", true)["ok"], false);
        shut_down();
        for id in [id, here_id] {
            let name = id.split_once(':').unwrap().1.to_string();
            assert_eq!(crate::accounts::remove("claude", &name), None);
        }
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn chatgpts_sign_in_gives_a_link_and_a_code_and_cancel_ends_it() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // a pause between the link and its code, as a busy computer reads them: the press still answers with both
        let script = format!("[ \"$FRIDAE_SIGNIN_WAY\" = link ] || exit 3; {} sleep 60", CODEX_LINK[..8].iter().map(|l| format!("printf '%s\\n' '{}';{}", l.replace('\'', ""), if l.contains("https://") { " sleep 0.4;" } else { "" })).collect::<String>());
        stand_in(Known::Out, Some(&script));
        // pressed on this computer's own page: ChatGPT's sign-in is the link way all the same
        let started = login_start("chatgpt", false, false);
        assert_eq!((started["login"]["url"].as_str(), started["login"]["code"].as_str(), started["login"]["paste"].as_bool()), (Some("https://auth.openai.com/codex/device"), Some("ABCD-EFGHI"), Some(false)), "{started}");
        wait_for("the code", || login_state("chatgpt")["login"]["code"] == "ABCD-EFGHI");
        let pid = with("chatgpt", |e| e.login.pid).flatten().expect("a process");
        login_cancel("chatgpt");
        assert!(!alive(pid) && !procs::recorded(pid));
        let after = login_state("chatgpt");
        assert_eq!((after["login"]["state"].as_str(), after["login"].get("url"), after["login"].get("code")), (Some(""), None, None), "{after}");
        assert!(with("chatgpt", |e| e.login.url.is_empty() && e.login.code.is_empty() && e.login.input.is_none()) == Some(true), "nothing of it is kept");
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_sign_in_from_another_computer_asks_twice_over_one_that_is_there() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::In(Some("someone@example.com".into())), Some("echo 'Open a browser and navigate to this link: https://cursor.com/loginDeepControl?challenge=x&uuid=y'; sleep 60"));
        let asked = login_start("cursor", false, true);
        assert_eq!((asked["ok"].as_bool(), asked["confirm"].as_bool()), (Some(false), Some(true)), "{asked}");
        assert_eq!(asked["error"], "Cursor says it is signed in as someone@example.com. Signing in again replaces that sign-in, also outside Fridae. Press again to go on.");
        assert_eq!(with("cursor", |e| e.login.pid).flatten(), None, "nothing was started");
        let sure = login_start("cursor", true, true);
        assert_eq!((sure["login"]["state"].as_str(), sure["login"]["url"].as_str(), sure["login"]["paste"].as_bool()), (Some("waiting"), Some("https://cursor.com/loginDeepControl?challenge=x&uuid=y"), Some(false)), "{sure}");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_status_command_that_hangs_is_ended() {
        let mut slow = Command::new("/bin/sh");
        slow.args(["-c", "echo started; sleep 60"]);
        let began = Instant::now();
        assert_eq!(run_limited(slow, Duration::from_millis(300)), None, "no answer: not known");
        assert!(began.elapsed() < Duration::from_secs(8), "ended, not waited for");
        let mut quick = Command::new("/bin/sh");
        quick.args(["-c", "echo out; echo err >&2; exit 1"]);
        assert_eq!(run_limited(quick, Duration::from_secs(10)), Some(("out\n".to_string(), "err\n".to_string(), false)));
    }

    #[test]
    fn a_second_account_takes_chats_only_with_an_account_of_its_own() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::accounts::stand_in_many(&[("standin", true), ("third", true)]);
        let set = |id: &str, known: Known, by_key: bool| {
            with(id, |e| {
                e.known = known;
                e.by_key = by_key;
            });
        };
        let me = || Known::In(Some("me@example.com".to_string()));
        set("claude", me(), false);
        // another account, signed in there: ready
        set("claude:claude-2-standin", Known::In(Some("other@example.com".to_string())), false);
        assert!(second_ready("claude:claude-2-standin") && !same_as_first("claude:claude-2-standin") && !known_out("claude:claude-2-standin"));
        assert_eq!((state()["claude:claude-2-standin"]["same"].clone(), state()["claude:claude-2-standin"]["by_key"].clone()), (json!(false), json!(false)));
        // "signed in" by a key or a token on this computer: the same for both accounts, so no account of its own
        set("claude:claude-2-standin", Known::In(None), true);
        assert!(!second_ready("claude:claude-2-standin"));
        assert_eq!(state()["claude:claude-2-standin"]["by_key"], true);
        // the very account the first is signed in to (the browser was still signed in as it): said, and not ready
        set("claude:claude-2-standin", Known::In(Some("Me@Example.com ".to_string())), false);
        assert!(same_as_first("claude:claude-2-standin") && !second_ready("claude:claude-2-standin"));
        assert_eq!(state()["claude:claude-2-standin"]["same"], true);
        assert!(!same_as_first("claude") && state()["claude"].get("same").is_none(), "only a second account is compared");
        // signed out, and not known: neither is ready; only the first is "known to be signed out"
        set("claude:claude-2-standin", Known::Out, false);
        assert!(!second_ready("claude:claude-2-standin") && known_out("claude:claude-2-standin"));
        set("claude:claude-2-standin", Known::Unknown, false);
        assert!(!second_ready("claude:claude-2-standin") && !known_out("claude:claude-2-standin"));
        // with more than one added: one that is the same account as an earlier added one adds nothing either
        set("claude:claude-2-standin", Known::In(Some("other@example.com".to_string())), false);
        set("claude:claude-2-third", Known::In(Some("other@example.com".to_string())), false);
        assert!(second_ready("claude:claude-2-standin") && same_as_first("claude:claude-2-third") && !second_ready("claude:claude-2-third"));
        set("claude:claude-2-third", Known::In(Some("third@example.com".to_string())), false);
        assert!(second_ready("claude:claude-2-third") && !same_as_first("claude:claude-2-third"));
        forget("claude:claude-2-third");
        forget("claude:claude-2-standin");
        set("claude", Known::Unknown, false);
        // its status and its sign-in run with its own folder for the config and for where the sign-in is stored,
        // whatever the app inherited; with no folder they are not run at all
        crate::accounts::stand_in(true, true);
        let mut cmd = Command::new("claude");
        assert!(tool_env(&mut cmd, "claude:claude-2-standin"));
        let get = |cmd: &Command, key: &str| cmd.get_envs().find(|(k, _)| *k == key).and_then(|(_, v)| v.map(|v| v.to_string_lossy().to_string()));
        let dir = get(&cmd, "CLAUDE_CONFIG_DIR").expect("its folder");
        assert!(dir.ends_with("claude-2-standin"));
        assert_eq!(get(&cmd, "CLAUDE_SECURESTORAGE_CONFIG_DIR").as_deref(), Some(dir.as_str()));
        let mut first = Command::new("claude");
        assert!(tool_env(&mut first, "claude"));
        assert!(first.get_envs().all(|(k, _)| k != "CLAUDE_CONFIG_DIR" && k != "CLAUDE_SECURESTORAGE_CONFIG_DIR"), "the user's own account: nothing set");
        crate::accounts::stand_in(false, false);
        assert!(!tool_env(&mut Command::new("claude"), "claude:claude-2-standin"));
        // an id that looks like an account's and is none (a name the app did not make, an AI with no accounts) is
        // never let run as if it were the AI's own
        for bad in ["claude:../../x", "claude:claude-2-", "cursor:cursor-2-abcdef", "claude:", ":claude-2-abcdef", "opencode"] {
            assert!(!tool_env(&mut Command::new("claude"), bad), "{bad}");
        }
        assert!(tool_env(&mut Command::new("cursor-agent"), "cursor"));
        // by its name, wherever it stands: the third account's status runs in the third's folder
        crate::accounts::stand_in_many(&[("bbbb", true), ("cccc", true), ("dddd", true)]);
        let mut third = Command::new("claude");
        assert!(tool_env(&mut third, "claude:claude-2-dddd"));
        assert!(get(&third, "CLAUDE_CONFIG_DIR").is_some_and(|d| d.ends_with("claude-2-dddd")));
        assert!(!tool_env(&mut Command::new("claude"), "claude:claude-2-gone"), "a well-formed name that is no account of the AI's");
        crate::accounts::stand_in(false, false);
        // Gemini's second account (where it is offered): its commands run in its own home, and not at all without it
        if crate::accounts::offered("gemini") {
            crate::accounts::stand_in(true, true);
            let mut agy = Command::new("agy");
            assert!(tool_env(&mut agy, "gemini:gemini-2-standin"));
            assert!(get(&agy, "HOME").is_some_and(|h| h.ends_with("gemini-2-standin")));
        }
        crate::accounts::stand_in(false, false);
        assert!(!tool_env(&mut Command::new("agy"), "gemini:gemini-2-standin"));
        // a turn on it that failed as signed out says so in the second account's name, with its button
        assert_eq!(failure_of("gemini:gemini-2-standin", antigravity::SIGNED_OUT, false, true), Failure { text: "That Gemini account is not signed in. Sign in, then send your message again.".to_string(), sign_in: true }, "an account that is no longer in the list");
        assert_eq!(failure_of("gemini", antigravity::SIGNED_OUT, false, true).text, antigravity::SIGNED_OUT);
        assert!(!confirm_line("gemini:gemini-2-standin", &Known::In(None)).contains("outside Fridae") && confirm_line("gemini:gemini-2-standin", &Known::In(None)).starts_with("That Gemini account says it is signed in."));
        // the line before a second press: a second account's sign-in is the app's own, replaced here only
        assert!(!confirm_line("claude:claude-2-standin", &me()).contains("outside Fridae") && confirm_line("claude", &me()).contains(", also outside Fridae"));
    }

    #[test]
    fn only_the_asked_sign_out_can_sign_anyone_out() {
        // every source file of the app, the page and the Python tools: the word for a tool's own "sign out" command
        // appears in code only on its one path, the user's own Sign out (asked first on the page): this module, the
        // one route on the server, and the page's one call (in its source and in the built page). Anywhere else, only
        // in comments and in tests
        let word = ["log", "out"].concat();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| ["rs", "txt", "md", "html", "js", "ts", "tsx", "css", "py", "json"].contains(&x)) {
                    out.push(p);
                }
            }
        }
        // every folder under the app's sources, the page's, the Python tools' and the build's
        let mut files = Vec::new();
        walk(&root.join("src"), &mut files);
        for dir in ["ui", "python", "packaging"] {
            walk(&root.join("..").join(dir), &mut files);
        }
        assert!(files.len() > 30 && files.iter().any(|f| f.parent().is_some_and(|d| d.ends_with("text"))), "the app's sources were found, sub-folders too: {}", files.len());
        assert!(files.iter().any(|f| f.ends_with("python/rbxkit_mcp.py")), "the Python tools were read too");
        let mut uses: std::collections::HashMap<String, usize> = Default::default();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let name = file.file_name().unwrap().to_string_lossy().to_string();
            let is_built_chunk = name.ends_with(".js")
                && file.parent().and_then(|d| d.file_name()).and_then(|s| s.to_str()) == Some("chunks")
                && file.parent().and_then(|d| d.parent()).and_then(|d| d.file_name()).and_then(|s| s.to_str()) == Some("ui");
            let allowed = ["signin.rs", "server.rs", "ai.ts", "app.js"].contains(&name.as_str()) || is_built_chunk;
            // test files, and the tests at the end of a file, are not the app
            if name.ends_with("_tests.rs") || name.ends_with("_replay.rs") {
                continue;
            }
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap_or("");
            for (n, line) in code.lines().enumerate() {
                // only what is plainly a comment is let off: a line that begins `*` or `#` may be code (`*x = ...`,
                // an attribute, a Python decorator's neighbour) and is read as code
                let t = line.trim_start();
                let comment = t.starts_with("//") || t.starts_with("/*") || t.starts_with("<!--");
                if comment || !line.to_lowercase().contains(&word) {
                    continue;
                }
                assert!(allowed, "{name}:{}: {line}", n + 1);
                *uses.entry(name.clone()).or_default() += 1;
            }
        }
        // one route on the server and one call in the page's source, no more
        assert_eq!(uses.get("server.rs"), Some(&1), "{uses:?}");
        assert_eq!(uses.get("ai.ts"), Some(&1), "{uses:?}");
    }

    #[test]
    fn periodic_transient_unknown_preserves_signed_in_state_until_forced() {
        let mut e = Entry {
            known: Known::In(Some("dev@example.com".into())),
            asked: Some(Instant::now()),
            ..Entry::default()
        };
        let unknown = Answer { known: Known::Unknown, by_key: false, verify: false };
        assert!(!take_answer_with(&mut e, unknown.clone(), false), "periodic transient Unknown must not clobber Known::In");
        assert_eq!(e.known, Known::In(Some("dev@example.com".into())));
        assert!(!take_answer_with(&mut e, unknown, true), "explicit forced check updates state without re-queuing");
        assert_eq!(e.known, Known::Unknown);
    }
}
