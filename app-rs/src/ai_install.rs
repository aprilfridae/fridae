//! One press installs the AIs' own programs (Claude Code, Antigravity's `agy`, OpenAI's Codex, Cursor's agent,
//! OpenCode), each with its maker's own installer as its docs give it, one after another, in the background. Settings ›
//! Connections asks for them, on this computer or (through /m/<machine>/) on a paired one, such as a server with no
//! screen. An installer puts its program in the user's own folders (~/.local/bin, ~/.opencode/bin, ~/.codex): no
//! administrator, no password. Fridae checks afterwards whether it finds the program (`paths::find_ai`); that, not the
//! installer's exit code, says whether it worked. Signing in stays the AI's own, as before.

use crate::paths::{self, Start};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Each maker's installer on a Mac or Linux, as its install page gives it (checked 2026-11-30): Anthropic's
/// (code.claude.com/docs/en/setup), Google's (antigravity.google/docs/cli/install), OpenAI's (the Codex README),
/// Cursor's (cursor.com/docs/cli/installation) and OpenCode's (opencode.ai/docs).
const UNIX: [(&str, &str); 5] = [
    ("claude", "curl -fsSL https://claude.ai/install.sh | bash"),
    ("gemini", "curl -fsSL https://antigravity.google/cli/install.sh | bash"),
    ("chatgpt", "curl -fsSL https://chatgpt.com/codex/install.sh | sh"),
    ("cursor", "curl https://cursor.com/install -fsS | bash"),
    ("opencode", "curl -fsSL https://opencode.ai/install | bash"),
];
// Each command is fixed here. No provider name or user input is interpolated into PowerShell.
const WINDOWS: [(&str, &str); 5] = [
    ("claude", "irm https://claude.ai/install.ps1 | iex"),
    ("gemini", "irm https://antigravity.google/cli/install.ps1 | iex"),
    ("chatgpt", "irm https://chatgpt.com/codex/install.ps1 | iex"),
    ("cursor", "irm 'https://cursor.com/install?win32=true' | iex"),
    ("opencode", include_str!("install_opencode.ps1")),
];
// Windows PowerShell 5.1 redraws a progress record for every chunk of some downloads.
const PS_SETUP: &str = "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12;";
const SETUP_IDS: &[&str] = &["claude", "gemini", "chatgpt", "cursor", "opencode"];
/// Where to get each one by hand, when there is no installer here or it did not work.
const SITES: [(&str, &str); 5] = [
    ("claude", "https://code.claude.com/docs/en/setup"),
    ("gemini", "https://antigravity.google/docs/cli/install"),
    ("chatgpt", "https://developers.openai.com/codex/cli"),
    ("cursor", "https://cursor.com/docs/cli/installation"),
    ("opencode", "https://opencode.ai/docs"),
];
/// The longest one installer may take before it is stopped.
const LONGEST: Duration = Duration::from_secs(10 * 60);

/// The program and arguments that install `ai` here, if its maker gives an installer for this system.
pub fn installer(ai: &str, windows: bool) -> Option<(String, Vec<String>)> {
    if windows {
        let (_, line) = WINDOWS.iter().find(|(a, _)| *a == ai)?;
        return Some(("powershell".into(), ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &format!("{PS_SETUP}\n{line}")].iter().map(|s| s.to_string()).collect()));
    }
    let (_, line) = UNIX.iter().find(|(a, _)| *a == ai)?;
    Some(("/bin/sh".into(), vec!["-c".into(), line.to_string()]))
}

fn site(ai: &str) -> &'static str {
    SITES.iter().find(|(a, _)| *a == ai).map(|(_, s)| *s).unwrap_or("its maker's site")
}

#[derive(Default)]
struct Jobs {
    waiting: VecDeque<String>,
    now: Option<String>,
    /// how each finished: (found afterwards, what to show)
    done: BTreeMap<String, (bool, String)>,
}

static JOBS: Mutex<Jobs> = Mutex::new(Jobs { waiting: VecDeque::new(), now: None, done: BTreeMap::new() });

fn jobs() -> std::sync::MutexGuard<'static, Jobs> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `ask` (the AIs pressed, by id) comes to here: the ones to install, and a line for each that is not. Never
/// "everything": only what the user picks, so no one gets programs for plans they don't have.
fn plan(ask: &[String], installed: impl Fn(&str) -> bool, windows: bool, ais: &[&str]) -> (Vec<String>, Vec<String>) {
    let wanted: Vec<&str> = ais.iter().copied().filter(|a| ask.iter().any(|x| x == a)).collect();
    let (mut run, mut not) = (Vec::new(), Vec::new());
    for ai in wanted {
        if installed(ai) {
            continue;
        }
        match installer(ai, windows) {
            Some(_) => run.push(ai.to_string()),
            None => not.push(format!("{}: install it from {}.", name(ai), site(ai))),
        }
    }
    (run, not)
}

fn name(ai: &str) -> &'static str {
    match ai {
        "gemini" => "Gemini (Antigravity)",
        "chatgpt" => "ChatGPT (Codex)",
        "cursor" => "Cursor",
        "opencode" => "OpenCode",
        _ => "Claude Code",
    }
}

/// Settings' Install, beside each AI that is not installed: queues it and starts the installers one at a time.
pub fn start(ask: &[String]) -> Value {
    #[cfg(unix)]
    if paths::which("curl").is_none() && !std::path::Path::new("/usr/bin/curl").exists() {
        return json!({"ok": false, "error": "The installers need curl, which this computer doesn't have. Install curl, then try again."});
    }
    let (run, not) = plan(ask, |a| paths::find_ai(a).is_some(), cfg!(windows), SETUP_IDS);
    if let Some(first) = queue(&JOBS, &run) {
        std::thread::spawn(move || work(&JOBS, first, |ai| install(ai, LONGEST)));
    }
    json!({"ok": true, "started": run, "not_here": not, "install": state()})
}

/// Add `run` to the waiting list; when nothing is installing, the first of the list is taken as installing now, in
/// the same hold of the list, and returned for a new worker to start with. So two presses at once never start two
/// workers: the second finds the first's installing already.
fn queue(jobs: &Mutex<Jobs>, run: &[String]) -> Option<String> {
    let mut j = jobs.lock().unwrap_or_else(|e| e.into_inner());
    for ai in run {
        if j.now.as_deref() != Some(ai) && !j.waiting.contains(ai) {
            j.done.remove(ai);
            j.waiting.push_back(ai.clone());
        }
    }
    if j.now.is_some() {
        return None;
    }
    j.now = j.waiting.pop_front();
    j.now.clone()
}

/// One after another, from `first` (`queue` made it the one installing) until none is waiting. Each result is kept
/// and the next taken in one hold of the list, so "nothing installing" is only ever seen once this worker has
/// stopped: `start` never starts a second one alongside.
fn work(jobs: &Mutex<Jobs>, first: String, run: impl Fn(&str) -> (bool, String)) {
    let mut ai = Some(first);
    while let Some(this) = ai {
        let got = run(&this);
        let mut j = jobs.lock().unwrap_or_else(|e| e.into_inner());
        j.done.insert(this, got);
        ai = j.waiting.pop_front();
        j.now = ai.clone();
    }
}

/// For the app's status: which this computer can install by itself, which is installing, which wait, how each went.
pub fn state() -> Value {
    let j = jobs();
    let can: Vec<&str> = SETUP_IDS.iter().copied().filter(|a| installer(a, cfg!(windows)).is_some()).collect();
    let done: serde_json::Map<String, Value> = j.done.iter().map(|(a, (ok, note))| (a.clone(), json!({"ok": ok, "note": note}))).collect();
    json!({"can": can, "now": j.now, "waiting": j.waiting, "done": done})
}

/// Runs `ai`'s installer and says whether Fridae finds the program afterwards.
fn install(ai: &str, limit: Duration) -> (bool, String) {
    let Some((program, args)) = installer(ai, cfg!(windows)) else { return (false, format!("Install it from {}.", site(ai))) };
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(paths::home_dir());
    let (status, last) = run_for(cmd, limit);
    paths::clear_which_cache();
    if paths::find_ai(ai).is_some() {
        // A previously missing CLI may have a negative status cached for several minutes.
        if ai == "opencode" { crate::opencode::load_models(); }
        else { crate::signin::check(ai, true); }
        return (true, "Installed. Sign in to it next.".into());
    }
    let why = match status {
        None if last == "timed out" => "The installer took too long and was stopped.".to_string(),
        _ if !last.is_empty() => format!("It didn't install: {last}"),
        Some(s) => format!("It didn't install (the installer ended with {s})."),
        None => "It didn't install: the installer could not start.".to_string(),
    };
    (false, format!("{why} You can install it from {}.", site(ai)))
}

/// Runs `cmd` with no input and at most `limit`, ending it and all it started after that, and gives its exit status
/// (None when it could not start or was stopped) and the last line it wrote to its error output, else to its output
/// ("timed out" when it was stopped). The two are read apart: read into one, which came last was down to which reader
/// ran first, and a busy computer showed an "Installing..." where the error was.
fn run_for(mut cmd: Command, limit: Duration) -> (Option<ExitStatus>, String) {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let Ok(mut child) = cmd.start() else { return (None, String::new()) };
    // ended at the app's next start if it closes meanwhile, never left running on its own
    crate::procs::record("installer", child.id());
    let (said, erred) = (Arc::new(Mutex::new(String::new())), Arc::new(Mutex::new(String::new())));
    let readers: Vec<_> = [child.stdout.take().map(|s| (Box::new(s) as Box<dyn Read + Send>, said.clone())), child.stderr.take().map(|s| (Box::new(s) as Box<dyn Read + Send>, erred.clone()))]
        .into_iter()
        .flatten()
        .map(|(mut r, out)| {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = r.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                    o.push_str(&String::from_utf8_lossy(&buf[..n]));
                    // keep the tail: only the last line is shown
                    if o.len() > 16_384 {
                        let cut = o.len() - 8_192;
                        let cut = (cut..o.len()).find(|i| o.is_char_boundary(*i)).unwrap_or(o.len());
                        o.drain(..cut);
                    }
                }
            })
        })
        .collect();
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            // (the app closing ends it too, with all it started)
            Ok(None) if began.elapsed() < limit && !crate::agents::shutting() => std::thread::sleep(Duration::from_millis(200)),
            _ => {
                paths::end_trees(&[child.id()]);
                let _ = child.wait();
                break None;
            }
        }
    };
    crate::procs::forget(child.id());
    // A helper started by the installer can inherit its pipes and outlive the installer.
    let drain = Instant::now() + Duration::from_millis(400);
    while readers.iter().any(|r| !r.is_finished()) && Instant::now() < drain {
        std::thread::sleep(Duration::from_millis(10));
    }
    if status.is_none() {
        return (None, "timed out".into());
    }
    let last = |b: &Arc<Mutex<String>>| last_line(&b.lock().unwrap_or_else(|e| e.into_inner()));
    let err = last(&erred);
    (status, if err.is_empty() { last(&said) } else { err })
}

/// The last line of an installer's output with something in it, as plain text: no colours or cursor moves, a
/// progress bar's last state (`\r`), at most 200 letters.
fn last_line(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ ... a letter, or ESC and one more
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                chars.next();
            }
        } else if c == '\r' || c == '\n' {
            plain.push('\n');
        } else if !c.is_control() {
            plain.push(c);
        }
    }
    plain.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("").chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[&str] = &["claude", "gemini", "chatgpt", "cursor", "opencode"];

    #[test]
    fn each_ai_is_installed_with_its_makers_own_installer_over_https() {
        for ai in ALL {
            let (program, args) = installer(ai, false).expect(ai);
            assert_eq!((program.as_str(), args[0].as_str()), ("/bin/sh", "-c"));
            let line = &args[1];
            let url = line.split_whitespace().find(|w| w.starts_with("http")).expect(line);
            assert!(url.starts_with("https://"), "{url}");
            let host = url.trim_start_matches("https://").split('/').next().unwrap();
            assert!(["claude.ai", "antigravity.google", "chatgpt.com", "cursor.com", "opencode.ai"].contains(&host), "{host}");
            assert!(line.starts_with("curl ") && line.contains("| "), "fetched and run: {line}");
        }
        let (ps, args) = installer("claude", true).unwrap();
        assert_eq!(ps, "powershell");
        assert!(args.last().unwrap().contains("https://claude.ai/install.ps1"));
        for id in ALL {
            let (ps, args) = installer(id, true).expect(id);
            assert_eq!(ps, "powershell");
            assert!(args.contains(&"-NonInteractive".to_string()));
            assert!(args.last().unwrap().contains("https://"));
        }
        assert!(installer("nope", true).is_none() && installer("nope", false).is_none());
    }

    #[test]
    fn only_the_ais_pressed_are_installed_and_the_rest_say_where_to_get_them() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (run, not) = plan(&s(&["claude", "cursor"]), |a| a == "claude", false, ALL);
        assert_eq!(run, s(&["cursor"]), "Claude is there already; nothing else was asked for");
        assert!(not.is_empty());
        assert_eq!(plan(&s(&["all"]), |_| false, false, ALL).0, Vec::<String>::new(), "no install-everything");
        let (run, not) = plan(&s(&["claude", "gemini", "chatgpt", "opencode"]), |_| false, true, &["claude", "gemini", "chatgpt", "opencode"]);
        assert_eq!(run, s(&["claude", "gemini", "chatgpt", "opencode"]));
        assert!(not.is_empty());
        let (run, _) = plan(&s(&["opencode", "made-up"]), |_| false, false, ALL);
        assert_eq!(run, s(&["opencode"]), "one asked for; an unknown one is ignored");
    }

    #[test]
    fn installers_run_one_after_another_and_each_result_is_kept() {
        let jobs = Mutex::new(Jobs::default());
        let both = ["claude".to_string(), "opencode".to_string()];
        let first = queue(&jobs, &both).unwrap();
        // pressed again before the worker has started: no second worker
        assert_eq!(queue(&jobs, &both), None);
        assert_eq!(queue(&jobs, &["cursor".to_string()]), None);
        let order = Mutex::new(Vec::new());
        work(&jobs, first, |ai| {
            order.lock().unwrap().push(ai.to_string());
            (ai == "claude", format!("{ai} went"))
        });
        assert_eq!(*order.lock().unwrap(), ["claude", "opencode", "cursor"]);
        let j = jobs.lock().unwrap();
        assert!(j.now.is_none() && j.waiting.is_empty());
        assert_eq!(j.done["claude"], (true, "claude went".to_string()));
        assert_eq!(j.done["opencode"].0, false);
    }

    #[test]
    fn the_line_shown_is_the_installers_last_in_plain_text() {
        assert_eq!(last_line("Downloading...\n\u{1b}[32m✔ Installed\u{1b}[0m to ~/.local/bin\n\n"), "✔ Installed to ~/.local/bin");
        assert_eq!(last_line("10%\r50%\r100%\r"), "100%");
        assert_eq!(last_line(""), "");
        assert_eq!(last_line(&"x".repeat(500)).len(), 200);
    }

    #[cfg(unix)]
    #[test]
    fn an_installer_that_runs_too_long_is_stopped_with_what_it_started() {
        let mut quick = Command::new("/bin/sh");
        quick.args(["-c", "echo one; echo 'curl: (6) Could not resolve host' >&2; exit 6"]);
        let (status, last) = run_for(quick, Duration::from_secs(10));
        assert_eq!(status.and_then(|s| s.code()), Some(6));
        assert_eq!(last, "curl: (6) Could not resolve host");
        // what it said of the error is shown, whatever it printed as well, and in whichever order the two arrive
        let mut late = Command::new("/bin/sh");
        late.args(["-c", "echo 'curl: (6) Could not resolve host' >&2; sleep 0.3; echo 'Installing...'; exit 6"]);
        assert_eq!(run_for(late, Duration::from_secs(10)).1, "curl: (6) Could not resolve host");
        let mut quiet = Command::new("/bin/sh");
        quiet.args(["-c", "echo 'Nothing to do'; exit 1"]);
        assert_eq!(run_for(quiet, Duration::from_secs(10)).1, "Nothing to do", "its output when its errors say nothing");
        let mut slow = Command::new("/bin/sh");
        slow.args(["-c", "sleep 300 & echo started; wait"]);
        let began = Instant::now();
        let (status, last) = run_for(slow, Duration::from_millis(600));
        assert!(status.is_none() && last == "timed out");
        assert!(began.elapsed() < Duration::from_secs(10), "stopped, not waited out (its sleep went with it)");
    }
}
