//! GitHub OAuth device sign-in and isolated git push (`PushRepo` + one-time `GIT_ASKPASS` `Trade`).

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value, json};

use crate::paths;

pub const GITHUB_CLIENT_ID: &str = "Ov23lioOCcFrnPqpNYTr";
const SCOPES: &str = "repo read:user";
pub const NOT_SET_UP: &str = "GitHub sign-in isn't set up in this copy of Fridae yet.";
const ASKPASS_ENV: &str = "FRIDAE_GIT_ASKPASS";
const USERNAME: &str = "x-access-token";
const PUSH_WAIT: Duration = Duration::from_secs(300);
const PUSH_HOME: &str = "fridae-home";
const SHALLOW_MAX: u64 = 1 << 20;

#[cfg(not(test))]
const UNIT: Duration = Duration::from_secs(1);
#[cfg(test)]
const UNIT: Duration = Duration::from_millis(10);

const EXPIRED: &str = "The code ran out of time before it was entered on GitHub. Press Connect to get a new one.";
const DENIED: &str = "Connecting was cancelled on GitHub's page. Press Connect to try again.";
pub(crate) const OFFLINE: &str = "Could not reach GitHub. Check the internet connection and try again.";
pub(crate) const NOT_CONNECTED: &str = "Connect GitHub first: Setup, Connections.";
const REFUSED: &str = "GitHub no longer accepts Fridae's sign-in. Disconnect GitHub in Setup, Connections, and connect again.";
const BUSY: &str = "Fridae is already sending this project to GitHub.";
const NOT_PUT: &str = "This project is not on GitHub from Fridae yet. Press Put on GitHub first.";

#[cfg(test)]
#[derive(Default)]
pub struct StandIn {
    pub web: String,
    pub api: String,
    pub client_id: Option<String>,
    pub projects: Vec<String>,
}
#[cfg(test)]
pub static STAND_IN: Mutex<Option<StandIn>> = Mutex::new(None);
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

fn client_id() -> String {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().and_then(|s| s.client_id.clone()).unwrap_or_else(|| GITHUB_CLIENT_ID.to_string());
    #[allow(unreachable_code)]
    std::env::var("FRIDAE_GITHUB_CLIENT_ID").unwrap_or_else(|_| GITHUB_CLIENT_ID.to_string()).trim().to_string()
}

pub fn configured() -> bool { !client_id().is_empty() }

pub(crate) fn web_base() -> String {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().map(|s| s.web.clone()).unwrap_or_default();
    #[allow(unreachable_code)]
    "https://github.com".to_string()
}

pub(crate) fn api_base() -> String {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().map(|s| s.api.clone()).unwrap_or_default();
    #[allow(unreachable_code)]
    "https://api.github.com".to_string()
}

fn known_project(path: &str) -> bool {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().is_some_and(|s| s.projects.iter().any(|p| p == path)) && Path::new(path).is_dir();
    #[allow(unreachable_code)]
    { crate::projects::known(path) && Path::new(path).is_dir() }
}

pub fn folder() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("github");
    #[allow(unreachable_code)]
    crate::opencode::own_store().parent().map(Path::to_path_buf).unwrap_or_default().join("github")
}

fn token_file() -> PathBuf { folder().join("token") }
fn user_file() -> PathBuf { folder().join("user.json") }
fn targets_file() -> PathBuf { folder().join("targets.json") }

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    paths::write_atomic_file(path, text.as_bytes(), true)?;
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub(crate) fn save_token(token: &str) -> std::io::Result<()> { write_private(&token_file(), token) }

pub(crate) fn read_token() -> Option<String> {
    fs::read_to_string(token_file()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn connected() -> bool { read_token().is_some() }

/// One-shot loopback listener trading a single-use hex code for the GitHub token during a push.
struct Trade {
    env: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn same(a: &str, b: &str) -> bool { crate::remote_common::same(a, b) }

fn open_trade(token: String) -> Option<Trade> {
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    listener.set_nonblocking(true).ok()?;
    let port = listener.local_addr().ok()?.port();
    let code = paths::random_hex(2);
    let stop = Arc::new(AtomicBool::new(false));
    let (want, halt) = (code.clone(), stop.clone());
    let thread = std::thread::spawn(move || {
        let until = Instant::now() + PUSH_WAIT;
        while !halt.load(Ordering::SeqCst) && Instant::now() < until {
            let Ok((stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut line = String::new();
            let _ = BufReader::new((&stream).take(200)).read_line(&mut line);
            if same(line.trim(), &want) {
                let _ = (&stream).write_all(format!("{token}\n").as_bytes());
                return;
            }
        }
    });
    Some(Trade { env: format!("{port}:{code}"), stop, thread: Some(thread) })
}

impl Drop for Trade {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

pub fn askpass_answer(prompt: &str, spec: &str) -> Option<String> {
    let low = prompt.trim_start().to_lowercase();
    if low.starts_with("username") { return Some(USERNAME.to_string()); }
    if !low.starts_with("password") { return None; }
    let (port, code) = spec.split_once(':')?;
    let port: u16 = port.parse().ok().filter(|p| *p > 0)?;
    if code.len() != 32 || !code.chars().all(|c| c.is_ascii_hexdigit()) { return None; }
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(3)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    s.write_all(format!("{code}\n").as_bytes()).ok()?;
    let mut answer = String::new();
    let _ = (&mut s).take(4096).read_to_string(&mut answer);
    let answer = answer.trim().to_string();
    (!answer.is_empty()).then_some(answer)
}

pub fn askpass_main() -> Option<i32> {
    let spec = std::env::var_os(ASKPASS_ENV)?.to_string_lossy().to_string();
    let prompt = std::env::args().nth(1).unwrap_or_default();
    Some(match askpass_answer(&prompt, &spec) {
        Some(answer) => { println!("{answer}"); 0 }
        None => 1,
    })
}

fn askpass_program() -> Option<PathBuf> {
    let me = crate::paths::current_exe()?;
    #[cfg(test)]
    return me.ancestors().skip(1).map(|d| d.join(if cfg!(windows) { "fridae.exe" } else { "fridae" })).find(|p| p.is_file());
    #[allow(unreachable_code)]
    Some(me)
}

struct Pending {
    user_code: String,
    verification_uri: String,
    expires_at: u64,
}

struct Job {
    state: &'static str,
    at: u64,
    text: String,
    /// The page a job made, such as a pull request's (always on GitHub's own site).
    url: Option<String>,
}

#[derive(Default)]
struct State {
    flow: u64,
    pending: Option<Pending>,
    error: String,
    forgot: bool,
    asking_user: bool,
    jobs: HashMap<String, Job>,
}

impl State {
    fn reset_flow(&mut self) -> u64 {
        self.flow += 1;
        self.pending = None;
        self.error.clear();
        self.flow
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(State::default))
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

pub(crate) fn http() -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .proxy(None)
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
            .build()
            .into()
    });
    AGENT.clone()
}

pub(crate) fn answer(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Value), String> {
    let mut resp = resp.map_err(|_| OFFLINE.to_string())?;
    let code = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    Ok((code, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn post_form(url: &str, form: &[(&str, &str)]) -> Result<(u16, Value), String> {
    answer(http().post(url).header("Accept", "application/json").header("User-Agent", "fridae-studios").send_form(form.iter().copied()))
}

pub(crate) fn api(method: &str, path: &str, token: &str, body: Option<Value>) -> Result<(u16, Value), String> {
    let url = format!("{}{path}", api_base());
    let auth = format!("Bearer {token}");
    let agent = http();
    macro_rules! gh_headers {
        ($req:expr) => {
            $req.header("Accept", "application/vnd.github+json")
                .header("User-Agent", "fridae-studios")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .header("Authorization", &auth)
        };
    }
    let resp = match method {
        "POST" => gh_headers!(agent.post(&url)).send_json(body.unwrap_or(json!({}))),
        "PATCH" => gh_headers!(agent.patch(&url)).send_json(body.unwrap_or(json!({}))),
        _ => gh_headers!(agent.get(&url)).call(),
    };
    answer(resp)
}

pub(crate) fn said(v: &Value) -> String {
    let text = v["error_description"].as_str().or(v["message"].as_str()).or(v["error"].as_str()).unwrap_or("");
    crate::store_util::sanitize_single_line(text, 200)
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait(u64),
    Done(String),
    Fail(String),
}

fn step(code: u16, v: &Value, interval: u64) -> Step {
    if code >= 500 || !v.is_object() { return Step::Wait(interval); }
    if let Some(token) = v["access_token"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
        return Step::Done(token.to_string());
    }
    match v["error"].as_str() {
        Some("authorization_pending") => Step::Wait(interval),
        Some("slow_down") => Step::Wait(v["interval"].as_u64().unwrap_or(0).max(interval + 5)),
        Some("expired_token") => Step::Fail(EXPIRED.to_string()),
        Some("access_denied") => Step::Fail(DENIED.to_string()),
        Some(_) => Step::Fail(format!("GitHub did not connect: {}. Press Connect to try again.", said(v).trim_end_matches('.'))),
        None => Step::Fail("GitHub gave an answer Fridae could not read. Press Connect to try again.".to_string()),
    }
}

fn fetch_user(token: &str, flow: u64) -> bool {
    let Ok((200, v)) = api("GET", "/user", token, None) else { return false };
    let Some(login) = v["login"].as_str().filter(|l| !l.is_empty() && l.len() <= 39 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) else { return false };
    let avatar = v["avatar_url"].as_str().filter(|a| a.starts_with("https://")).unwrap_or("");
    let text = json!({"login": login, "avatar_url": avatar}).to_string();
    with(|s| s.flow == flow && read_token().as_deref() == Some(token) && write_private(&user_file(), &text).is_ok())
}

pub(crate) fn user() -> Value { crate::store_util::read_json_or_default(&user_file()) }

pub fn connect() -> Value {
    if !configured() {
        with(|s| s.error = NOT_SET_UP.to_string());
        return reply(false);
    }
    if with(|s| s.pending.as_ref().is_some_and(|p| p.expires_at > now())) { return reply(true); }
    let flow = with(|s| { s.forgot = false; s.reset_flow() });
    let fail = |e: String| {
        with(|s| if s.flow == flow { s.error = e; });
        reply(false)
    };
    let id = client_id();
    let (code, v) = match post_form(&format!("{}/login/device/code", web_base()), &[("client_id", &id), ("scope", SCOPES)]) {
        Ok(got) => got,
        Err(e) => return fail(e),
    };
    let (Some(device_code), Some(user_code)) = (v["device_code"].as_str().filter(|_| code == 200), v["user_code"].as_str()) else {
        let why = said(&v);
        return fail(if why.is_empty() { "GitHub did not give a code. Try again in a moment.".into() } else { format!("GitHub did not give a code: {why}") });
    };
    let base = web_base();
    let page = v["verification_uri"].as_str().filter(|u| u.starts_with(&format!("{base}/"))).map(str::to_string).unwrap_or_else(|| format!("{base}/login/device"));
    let expires_in = v["expires_in"].as_u64().unwrap_or(900).min(3600);
    let interval = v["interval"].as_u64().unwrap_or(5).clamp(1, 60);
    let current = with(|s| {
        let ok = s.flow == flow;
        if ok {
            s.pending = Some(Pending { user_code: user_code.chars().take(20).collect(), verification_uri: page.clone(), expires_at: now() + expires_in });
        }
        ok
    });
    if !current { return reply(false); }
    let device_code = device_code.to_string();
    std::thread::spawn(move || wait_for_approval(flow, &id, &device_code, interval, Instant::now() + UNIT * expires_in as u32));
    open_page(&page);
    reply(true)
}

fn open_page(url: &str) {
    if !cfg!(test) && url.starts_with(&format!("{}/", web_base())) { let _ = paths::open_that(url); }
}

fn wait_for_approval(flow: u64, id: &str, device_code: &str, mut interval: u64, until: Instant) {
    let current = || with(|s| s.flow == flow);
    let end = |error: &str| with(|s| if s.flow == flow { s.pending = None; s.error = error.to_string(); });
    loop {
        std::thread::sleep(UNIT * interval as u32);
        if !current() { return; }
        if Instant::now() >= until { return end(EXPIRED); }
        let form = [("client_id", id), ("device_code", device_code), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")];
        let Ok((code, v)) = post_form(&format!("{}/login/oauth/access_token", web_base()), &form) else { continue };
        match step(code, &v, interval) {
            Step::Wait(next) => interval = next.min(120),
            Step::Fail(why) => return end(&why),
            Step::Done(token) => {
                if !with(|s| s.flow == flow && save_token(&token).is_ok()) {
                    return end(if current() { "Fridae could not save the GitHub sign-in on this computer. Try again." } else { "" });
                }
                fetch_user(&token, flow);
                return end("");
            }
        }
    }
}

pub fn cancel() -> Value {
    with(|s| { s.reset_flow(); });
    reply(true)
}

pub fn disconnect() -> Value {
    with(|s| {
        s.reset_flow();
        s.forgot = true;
        for f in [token_file(), token_file().with_extension("tmp"), user_file(), user_file().with_extension("tmp")] {
            let _ = fs::remove_file(f);
        }
    });
    reply(!token_file().exists())
}

pub fn status(project: Option<&str>) -> Value {
    let connected = connected();
    let who = user();
    if connected && who.is_null() && !with(|s| std::mem::replace(&mut s.asking_user, true)) {
        let flow = with(|s| s.flow);
        std::thread::spawn(move || {
            if let Some(t) = read_token() { fetch_user(&t, flow); }
            with(|s| s.asking_user = false);
        });
    }
    let mut v = with(|s| json!({
        "configured": configured(),
        "connected": connected,
        "login": if connected { who["login"].clone() } else { Value::Null },
        "avatar_url": if connected { who["avatar_url"].clone() } else { Value::Null },
        "pending": s.pending.as_ref().map(|p| json!({"user_code": p.user_code, "verification_uri": p.verification_uri, "expires_at": p.expires_at})),
        "error": s.error,
        "forgot": s.forgot && !connected,
        "revoke_url": format!("{}/settings/connections/applications/{}", web_base(), client_id()),
    }));
    if let Some(p) = project.filter(|p| known_project(p)) { v["project"] = project_info(p); }
    v
}

fn reply(ok: bool) -> Value {
    let mut v = status(None);
    v["ok"] = json!(ok);
    v
}

fn git(dir: &Path, args: &[&str], askpass: Option<&str>) -> (bool, String) {
    let (ok, out, err) = git_parts(dir, args, askpass);
    let text = [out.trim(), err.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
    (ok, text)
}

fn git_out(dir: &Path, args: &[&str]) -> (bool, String) {
    let (ok, out, _) = git_parts(dir, args, None);
    (ok, out)
}

fn git_parts(dir: &Path, args: &[&str], askpass: Option<&str>) -> (bool, String, String) {
    let mut cmd = Command::new("git");
    cmd.args(crate::projects::GIT_SAFE).args(["-c", "credential.helper=", "-c", "core.askPass="]).args(args).current_dir(dir).stdin(Stdio::null());
    cmd.env("GIT_TERMINAL_PROMPT", "0").env_remove("SSH_ASKPASS").env_remove(ASKPASS_ENV).env_remove("GIT_ASKPASS");
    #[cfg(test)]
    tests::isolate(&mut cmd);
    if let Some(spec) = askpass {
        let Some(helper) = askpass_program() else {
            return (false, String::new(), "Fridae could not find its own program to hand git the sign-in.".to_string());
        };
        let home = dir.join(PUSH_HOME);
        let empty = home.join("gitconfig");
        if fs::create_dir_all(&home).is_err() || fs::write(&empty, "").is_err() {
            return (false, String::new(), "Fridae could not get ready to hand git the sign-in.".to_string());
        }
        cmd.env("GIT_DIR", dir).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", &empty)
            .env_remove("GIT_CONFIG_PARAMETERS").env_remove("GIT_CONFIG_COUNT")
            .env("HOME", &home).env("XDG_CONFIG_HOME", &home)
            .env("GIT_ASKPASS", helper).env(ASKPASS_ENV, spec);
    }
    match crate::signin::run_fed(cmd, PUSH_WAIT, None, "github", &|| false) {
        Some((out, err, ok)) => (ok, out, err),
        None => (false, String::new(), "Git did not finish in time.".to_string()),
    }
}

fn repo_ok(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(o, n)| !o.is_empty() && o.len() <= 39 && o.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && name_ok(n))
}

fn targets() -> Map<String, Value> {
    crate::store_util::read_json_or_default::<Value>(&targets_file()).as_object().cloned().unwrap_or_default()
}

fn target_of(path: &str) -> Option<(String, String)> {
    let t = targets().get(path)?.clone();
    let (repo, remote) = (t["repo"].as_str()?.to_string(), t["remote"].as_str()?.to_string());
    (repo_ok(&repo) && matches!(remote.as_str(), "origin" | "github")).then_some((repo, remote))
}

fn pin(path: &str, repo: &str, remote: &str) -> bool {
    let mut all = targets();
    all.insert(path.to_string(), json!({"repo": repo, "remote": remote}));
    write_private(&targets_file(), &Value::Object(all).to_string()).is_ok()
}

fn project_info(path: &str) -> Value {
    let target = target_of(path);
    let last = with(|s| s.jobs.get(path).map(|j| json!({"state": j.state, "ok": j.state == "ok", "at": j.at, "text": j.text, "url": j.url})));
    json!({
        "repo": target.as_ref().map(|t| t.0.clone()),
        "remote": target.as_ref().map(|t| t.1.clone()),
        "web_url": target.as_ref().map(|t| format!("{}/{}", web_base(), t.0)),
        "last_push": last,
    })
}

pub fn name_ok(name: &str) -> bool {
    (1..=100).contains(&name.len()) && name != "." && name != ".." && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn branch_ok(branch: &str) -> bool {
    !branch.is_empty() && !branch.starts_with('-') && !branch.contains([':', ' ', '\n', '\0'])
}

fn ready(path: &str) -> Result<(PathBuf, String), String> {
    if !known_project(path) { return Err("That folder is not one of your projects.".to_string()); }
    let dir = PathBuf::from(path);
    if !crate::projects::git_installed() { return Err("Git is not installed. Get it from https://git-scm.com and reopen the app.".to_string()); }
    if !dir.join(".git").exists() { return Err("Start a git repository for this project first.".to_string()); }
    if !git(&dir, &["rev-parse", "--verify", "--quiet", "HEAD"], None).0 { return Err("Commit your files first, then send them to GitHub.".to_string()); }
    let (ok, branch) = git_out(&dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let branch = branch.trim().to_string();
    if !ok || branch.is_empty() { return Err("The project is not on a branch right now. Switch to a branch, then try again.".to_string()); }
    if !branch_ok(&branch) {
        return Err(format!("Fridae won't push a branch named \"{branch}\". Switch to a branch whose name starts with a letter or a number."));
    }
    Ok((dir, branch))
}

fn config_problem(dir: &Path, remote: &str) -> Option<String> {
    let (ok, out) = git_out(dir, &["config", "--includes", "--list", "--show-scope"]);
    if !ok { return Some("Fridae could not read this project's git settings.".to_string()); }
    let mut urls = 0;
    let rem_prefix = format!("remote.{remote}.");
    for line in out.lines() {
        let Some((scope, entry)) = line.split_once('\t') else { continue };
        if !matches!(scope, "local" | "worktree") { continue; }
        let key = entry.split_once('=').map_or(entry, |x| x.0);
        let low = key.to_lowercase();
        let of_remote = key.strip_prefix(&rem_prefix).map(str::to_lowercase);
        if of_remote.as_deref() == Some("url") { urls += 1; }
        let bad = (low.starts_with("url.") && (low.ends_with(".insteadof") || low.ends_with(".pushinsteadof")))
            || ["http.", "credential.", "protocol."].iter().any(|p| low.starts_with(p))
            || matches!(low.as_str(), "core.sshcommand" | "core.gitproxy")
            || (low.starts_with("remote.") && low.ends_with(".uploadpack"))
            || of_remote.as_deref().is_some_and(|k| matches!(k, "pushurl" | "push" | "mirror" | "vcs" | "receivepack" | "proxy"));
        if bad {
            return Some(format!("This project's own git settings change where or how it is sent ({key}), so Fridae won't push it to GitHub. Remove that setting from the project's .git/config, then try again."));
        }
    }
    (urls > 1).then(|| format!("The project's \"{remote}\" remote has more than one address, so Fridae won't push it to GitHub."))
}

fn check_target(dir: &Path, repo: &str, remote: &str) -> Result<(), String> {
    check_owner(dir, repo, remote, &user())
}

fn check_owner(dir: &Path, repo: &str, remote: &str, who: &Value) -> Result<(), String> {
    let login = who["login"].as_str().ok_or("Fridae doesn't know yet which GitHub account is connected. Try again in a moment.")?;
    let owner = repo.split('/').next().unwrap_or("");
    if !owner.eq_ignore_ascii_case(login) {
        return Err(format!("This project's GitHub copy ({repo}) belongs to {owner}, not to the connected account ({login}), so Fridae won't push it."));
    }
    if let Some(why) = config_problem(dir, remote) { return Err(why); }
    let (ok, url) = git_out(dir, &["remote", "get-url", "--push", "--all", remote]);
    let want = format!("{}/{repo}", web_base());
    let lines: Vec<&str> = url.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if !ok || lines.len() != 1 || !(lines[0] == want || lines[0] == format!("{want}.git")) {
        return Err(format!("The project's \"{remote}\" remote no longer points at {repo} on GitHub, so Fridae won't push there. Press Put on GitHub to make a new copy, or set the address back."));
    }
    Ok(())
}

/// Isolated bare repository borrowing only the project's objects so project git config never touches credentials.
struct PushRepo(PathBuf);

impl Drop for PushRepo {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn push_repo(dir: &Path, sha: &str) -> Option<PushRepo> {
    let (ok, common) = git_out(dir, &["rev-parse", "--git-common-dir"]);
    let common = dir.join(common.trim());
    let objects = common.join("objects");
    let text = objects.to_string_lossy().to_string();
    if !ok || !objects.is_dir() || text.contains(['\n', '\r']) || text.starts_with('"') { return None; }
    let repo = PushRepo(folder().join(format!("push-{}", paths::random_hex(2))));
    let format = if sha.len() == 64 {
        "[core]\n\trepositoryformatversion = 1\n\tbare = true\n[extensions]\n\tobjectformat = sha256\n"
    } else {
        "[core]\n\trepositoryformatversion = 0\n\tbare = true\n"
    };
    fs::create_dir_all(repo.0.join("objects/info")).ok()?;
    fs::create_dir_all(repo.0.join("refs/heads")).ok()?;
    fs::write(repo.0.join("config"), format).ok()?;
    fs::write(repo.0.join("HEAD"), "ref: refs/heads/main\n").ok()?;
    fs::write(repo.0.join("objects/info/alternates"), format!("{text}\n")).ok()?;
    match fs::symlink_metadata(common.join("shallow")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
        Ok(m) => fs::write(repo.0.join("shallow"), shallow_text(&common.join("shallow"), &m)?).ok()?,
    }
    Some(repo)
}

fn shallow_text(path: &Path, meta: &fs::Metadata) -> Option<String> {
    if !meta.file_type().is_file() || meta.len() > SHALLOW_MAX { return None; }
    let mut text = String::new();
    fs::File::open(path).ok()?.take(SHALLOW_MAX + 1).read_to_string(&mut text).ok()?;
    let ok = text.len() as u64 <= SHALLOW_MAX && text.lines().all(|l| matches!(l.len(), 40 | 64) && l.bytes().all(|b| b.is_ascii_hexdigit()));
    ok.then_some(text)
}

fn push_branch(dir: &Path, repo: &str, remote: &str, branch: &str, token: String) -> (bool, String) {
    let (ok, sha) = git_out(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}^{{commit}}")]);
    let sha = sha.trim().to_string();
    if !ok || sha.len() < 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return (false, "Fridae could not read the branch to send.".to_string());
    }
    let Some(own) = push_repo(dir, &sha) else { return (false, "Fridae could not get the commits ready to send.".to_string()) };
    let Some(trade) = open_trade(token) else { return (false, "Fridae could not get ready to hand git the sign-in.".to_string()) };
    let (url, spec) = (format!("{}/{repo}.git", web_base()), format!("{sha}:refs/heads/{branch}"));
    let (ok, out) = git(&own.0, &["push", "--", &url, &spec], Some(&trade.env));
    drop(trade);
    drop(own);
    let low = out.to_lowercase();
    if ok {
        git(dir, &["config", "--", &format!("branch.{branch}.remote"), remote], None);
        git(dir, &["config", "--", &format!("branch.{branch}.merge"), &format!("refs/heads/{branch}")], None);
        git(dir, &["update-ref", &format!("refs/remotes/{remote}/{branch}"), &sha], None);
        return (true, if low.contains("everything up-to-date") { "GitHub already had everything.".into() } else { "Sent your latest commits to GitHub.".into() });
    }
    let has = |ps: &[&str]| ps.iter().any(|p| low.contains(p));
    let line = if has(&["authentication failed", "could not read username", "could not read password", " 403", "permission to"]) {
        REFUSED.to_string()
    } else if has(&["rejected", "fetch first", "non-fast-forward"]) {
        "GitHub has changes this computer doesn't have yet. Press Pull first, then push again.".to_string()
    } else if has(&["could not resolve host", "unable to access", "timed out"]) {
        OFFLINE.to_string()
    } else {
        let last = crate::store_util::clamp_chars(out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim(), 200);
        format!("The push did not work. Git said: {last}")
    };
    (false, line)
}

fn start_job(path: &str, first: &str, work: impl FnOnce() -> (bool, String) + Send + 'static) -> Value {
    start_linked_job(path, first, move || {
        let (ok, text) = work();
        (ok, text, None)
    })
}

/// A job that may end with a page to show, such as the pull request it opened.
fn start_linked_job(path: &str, first: &str, work: impl FnOnce() -> (bool, String, Option<String>) + Send + 'static) -> Value {
    let started = with(|s| {
        if s.jobs.get(path).is_some_and(|j| j.state == "running") { return false; }
        s.jobs.insert(path.to_string(), Job { state: "running", at: now(), text: first.to_string(), url: None });
        true
    });
    if !started { return json!({"ok": false, "busy": true, "text": BUSY, "github": project_info(path)}); }
    let key = path.to_string();
    std::thread::spawn(move || {
        let (ok, text, url) = work();
        with(|s| s.jobs.insert(key, Job { state: if ok { "ok" } else { "error" }, at: now(), text, url }));
    });
    json!({"ok": true, "running": true, "text": first, "github": project_info(path)})
}

fn running(path: &str) -> bool { with(|s| s.jobs.get(path).is_some_and(|j| j.state == "running")) }

fn preflight(path: &str) -> Result<(PathBuf, String, String), Value> {
    if running(path) { return Err(json!({"ok": false, "busy": true, "text": BUSY})); }
    let (dir, branch) = ready(path).map_err(|t| json!({"ok": false, "text": t}))?;
    let token = read_token().ok_or_else(|| json!({"ok": false, "text": NOT_CONNECTED}))?;
    Ok((dir, branch, token))
}

pub fn put(path: &str, name: &str, private: bool) -> Value {
    let fail = |text: &str| json!({"ok": false, "text": text});
    let (dir, branch, token) = match preflight(path) { Ok(v) => v, Err(e) => return e };
    let name = name.trim().to_string();
    if !name_ok(&name) { return fail("Use only letters, numbers, dashes, dots and underscores in the name (no spaces), 100 at most."); }
    if user()["login"].is_null() {
        status(None);
        return fail("Fridae doesn't know yet which GitHub account is connected. Try again in a moment.");
    }
    if let Some(why) = config_problem(&dir, "origin").or_else(|| config_problem(&dir, "github")) { return fail(&why); }
    let key = path.to_string();
    start_job(path, "Putting the project on GitHub...", move || put_now(&key, &dir, &branch, &name, private, token))
}

fn put_now(path: &str, dir: &Path, branch: &str, name: &str, private: bool, token: String) -> (bool, String) {
    let body = json!({"name": name, "private": private, "description": "Made with Fridae", "auto_init": false});
    let (code, v) = match api("POST", "/user/repos", &token, Some(body)) { Ok(got) => got, Err(e) => return (false, e) };
    match code {
        201 => {}
        401 => return (false, REFUSED.to_string()),
        422 if v["errors"].as_array().into_iter().flatten().any(|e| e["message"].as_str().is_some_and(|m| m.contains("already exists"))) => {
            return (false, format!("You already have a repository called {name} on GitHub. Pick another name."));
        }
        _ => {
            let why = said(&v);
            return (false, if why.is_empty() { format!("GitHub did not make the repository (it answered {code}).") } else { format!("GitHub did not make the repository: {why}") });
        }
    }
    let full = v["full_name"].as_str().unwrap_or("").to_string();
    let clone = format!("{}/{full}.git", web_base());
    if !repo_ok(&full) || v["clone_url"].as_str() != Some(clone.as_str()) {
        return (false, "GitHub's answer did not name the new repository in a way Fridae could check.".to_string());
    }
    let (has_origin, origin) = git_out(dir, &["remote", "get-url", "origin"]);
    let (remote, set_args): (&str, Option<(&str, &str)>) = if !has_origin {
        ("origin", Some(("add", "origin")))
    } else if origin.trim().trim_end_matches(".git") == clone.trim_end_matches(".git") {
        ("origin", None)
    } else {
        let verb = if git(dir, &["remote", "get-url", "github"], None).0 { "set-url" } else { "add" };
        ("github", Some((verb, "github")))
    };
    if let Some((verb, rem)) = set_args {
        let (ok, out) = git(dir, &["remote", verb, rem, &clone], None);
        if !ok { return (false, format!("The repository {full} was made on GitHub, but git could not save its address: {out}")); }
    }
    if !pin(path, &full, remote) {
        return (false, format!("The repository {full} was made on GitHub, but Fridae could not note it on this computer."));
    }
    let kind = if v["private"].as_bool().unwrap_or(private) { "private" } else { "public" };
    let (ok, line) = match check_target(dir, &full, remote) {
        Ok(()) => push_branch(dir, &full, remote, branch, token),
        Err(why) => (false, why),
    };
    let mut text = if ok {
        format!("Made the {kind} repository {full} on GitHub and sent your project there.")
    } else {
        format!("Made the {kind} repository {full} on GitHub, but sending your project there did not work. {line}")
    };
    if remote == "github" {
        text.push_str(" Your other online copy (\"origin\") was left as it is; GitHub is saved as \"github\".");
    }
    (ok, text)
}

pub fn push(path: &str) -> Value {
    let fail = |text: &str| json!({"ok": false, "text": text});
    let (dir, branch, token) = match preflight(path) { Ok(v) => v, Err(e) => return e };
    let Some((repo, remote)) = target_of(path) else { return fail(NOT_PUT) };
    if let Err(why) = check_target(&dir, &repo, &remote) { return fail(&why); }
    start_job(path, &format!("Sending to {repo} on GitHub..."), move || match check_target(&dir, &repo, &remote) {
        Ok(()) => push_branch(&dir, &repo, &remote, &branch, token),
        Err(why) => (false, why),
    })
}

// A new private project may be pinned before its first push. Ask Git for
// remote heads using the same isolated transport as push, never project config.
fn pr_base(dir: &Path, repo: &str, branch: &str, base: &str, token: &str) -> Result<String, String> {
    if !matches!(base, "main" | "master") { return Ok(base.into()); }
    let commit = |name: &str| {
        let (ok, sha) = git_out(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}^{{commit}}")]);
        let sha = sha.trim();
        (ok && matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sha.to_string())
    };
    let head = commit(branch).ok_or("Fridae could not read the branch to send.")?;
    let own = push_repo(dir, &head).ok_or("Fridae could not prepare the branch.")?;
    let url = format!("{}/{repo}.git", web_base());
    let trade = open_trade(token.into()).ok_or(REFUSED)?;
    let (ok, heads, _) = git_parts(&own.0, &["ls-remote", "--heads", "--", &url], Some(&trade.env));
    drop(trade);
    if !ok { return Err("Could not check the branches on GitHub. Nothing was pushed.".into()); }
    let has = |name: &str| heads.lines().any(|line| line.ends_with(&format!("\trefs/heads/{name}")));
    if has(base) { return Ok(base.into()); }
    let other = if base == "master" { "main" } else { "master" };
    if has(other) && other != branch { return Ok(other.into()); }
    if !heads.trim().is_empty() || branch == "main" {
        return Err(format!("GitHub doesn't have the {base} branch yet. Push the project, then try again."));
    }
    // Publish only a base already in the proposed history. An empty expected
    // value requires the remote ref still to be absent if another push raced us.
    let start = commit(base).ok_or("The project's starting branch is missing.")?;
    if start == head || !git_out(&own.0, &["merge-base", "--is-ancestor", &start, &head]).0 {
        return Err("The project needs a starting commit shared with the chat and new changes to propose.".into());
    }
    let trade = open_trade(token.into()).ok_or(REFUSED)?;
    if !git(&own.0, &["push", "--force-with-lease=refs/heads/main:", "--", &url, &format!("{start}:refs/heads/main")], Some(&trade.env)).0 {
        return Err("Could not create main on the empty GitHub repository. The chat branch was not sent.".into());
    }
    Ok("main".into())
}

/// Opens a pull request on the project's GitHub copy from `branch` into `base`: T3 Code's "Create PR", for a chat
/// that works on a branch of its own (a chat's worktree). The branch goes up first, the same way Push sends one.
/// When a request from that branch is already open, the new commits go to it and its page comes back instead of a
/// second request. Runs as the project's GitHub job; `status` reports the end, with the request's page as `url`.
pub fn pull_request(path: &str, branch: &str, base: &str, title: &str, body: &str) -> Value {
    let fail = |text: &str| json!({"ok": false, "text": text});
    if running(path) { return json!({"ok": false, "busy": true, "text": BUSY}); }
    if !known_project(path) { return fail("That folder is not one of your projects."); }
    if !crate::projects::git_installed() { return fail("Git is not installed. Get it from https://git-scm.com and reopen the app."); }
    let oauth = read_token();
    let shared = oauth.is_none();
    let Some(token) = oauth.or_else(crate::shared_env::shared_github_token) else { return fail(NOT_CONNECTED) };
    let Some((repo, remote)) = target_of(path) else { return fail(NOT_PUT) };
    if !branch_ok(branch) || !branch_ok(base) { return fail("Fridae won't send a branch with that name."); }
    if branch == base {
        return fail("This chat works on the project's own branch, so there is nothing to propose. Start a chat in its own worktree to open a pull request from it.");
    }
    let dir = PathBuf::from(path);
    if !shared && let Err(why) = check_target(&dir, &repo, &remote) { return fail(&why); }
    let title = match crate::store_util::sanitize_single_line(title, 200) {
        t if t.trim().is_empty() => format!("Changes from {branch}"),
        t => t,
    };
    let (branch, base, body) = (branch.to_string(), base.to_string(), crate::store_util::clamp_chars(body, 60_000));
    start_linked_job(path, &format!("Opening a pull request on {repo}..."), move || {
        let who = if shared {
            match api("GET", "/user", &token, None) {
                Ok((200, who)) => who,
                _ => return (false, "Could not verify the shared GitHub account. Nothing was pushed.".into(), None),
            }
        } else { user() };
        if let Err(why) = check_owner(&dir, &repo, &remote, &who) { return (false, why, None); }
        let base = match pr_base(&dir, &repo, &branch, &base, &token) {
            Ok(name) => name,
            Err(why) => return (false, why, None),
        };
        let (sent, line) = push_branch(&dir, &repo, &remote, &branch, token.clone());
        if !sent { return (false, line, None); }
        open_pull(&repo, &branch, &base, &title, &body, &token)
    })
}

fn open_pull(repo: &str, branch: &str, base: &str, title: &str, body: &str, token: &str) -> (bool, String, Option<String>) {
    let ask = json!({"title": title, "head": branch, "base": base, "body": body});
    let (code, v) = match api("POST", &format!("/repos/{repo}/pulls"), token, Some(ask)) {
        Ok(got) => got,
        Err(e) => return (false, e, None),
    };
    let number = |v: &Value| v["number"].as_u64().map(|n| format!("#{n}")).unwrap_or_default();
    match code {
        201 => (true, format!("Opened pull request {} on {repo}.", number(&v)), page_on_github(&v)),
        422 => {
            let why = validation(&v);
            if why.contains("already exists") {
                let owner = repo.split('/').next().unwrap_or("");
                let open = format!("/repos/{repo}/pulls?state=open&head={}", query_value(&format!("{owner}:{branch}")));
                match api("GET", &open, token, None) {
                    Ok((200, list)) if list.as_array().is_some_and(|l| !l.is_empty()) => {
                        let found = &list[0];
                        (true, format!("Pull request {} was already open. It has the new commits now.", number(found)), page_on_github(found))
                    }
                    Err(e) => (false, e, None),
                    Ok(_) => (false, "GitHub says this branch already has a pull request, but Fridae couldn't find it.".to_string(), None),
                }
            } else if why.contains("no commits between") {
                (false, format!("There is nothing on this branch that {base} doesn't have yet."), None)
            } else if why.contains("base") {
                (false, format!("GitHub doesn't have the {base} branch yet. Push the project, then try again."), None)
            } else {
                (false, format!("GitHub didn't open the pull request: {}", said(&v)), None)
            }
        }
        401 => (false, REFUSED.to_string(), None),
        403 | 404 => (false, format!("The connected GitHub account can't open pull requests on {repo}."), None),
        _ => (false, format!("GitHub answered {code} to the pull request."), None),
    }
}

/// A request's page, only when it is on GitHub's own site (the page is opened for the user).
fn page_on_github(v: &Value) -> Option<String> {
    v["html_url"].as_str().filter(|u| u.starts_with(&format!("{}/", web_base()))).map(str::to_string)
}

/// Everything a "Validation Failed" from GitHub says, in lower case: its message and each error's.
fn validation(v: &Value) -> String {
    let mut all = vec![v["message"].as_str().unwrap_or("").to_string()];
    for e in v["errors"].as_array().into_iter().flatten() {
        for key in ["message", "field", "code"] {
            if let Some(t) = e[key].as_str() { all.push(t.to_string()); }
        }
    }
    all.join(" ").to_lowercase()
}

/// A value for a query string: letters, digits and `-._~/` as they are, every other byte as %XX.
fn query_value(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn page_of(body: &Value) -> Option<String> {
    match body["what"].as_str().unwrap_or("") {
        "device" => with(|s| s.pending.as_ref().map(|p| p.verification_uri.clone())),
        "settings" => Some(format!("{}/settings/connections/applications/{}", web_base(), client_id())),
        "repo" => body["project"].as_str().filter(|p| known_project(p)).and_then(target_of).map(|t| format!("{}/{}", web_base(), t.0)),
        "pull" => body["project"].as_str().and_then(|p| with(|s| s.jobs.get(p).and_then(|j| j.url.clone()))),
        _ => None,
    }
}

fn open(body: &Value) -> Value {
    let url = page_of(body);
    let ok = url.as_deref().is_some_and(|u| u.starts_with(&format!("{}/", web_base())));
    if let Some(u) = url.filter(|_| ok) { open_page(&u); }
    json!({"ok": ok})
}

pub fn post(path: &str, body: &Value) -> Value {
    let project = body["project"].as_str().unwrap_or("");
    match path.strip_prefix("/api/github/").unwrap_or("") {
        "connect" => connect(),
        "cancel" => cancel(),
        "disconnect" => disconnect(),
        "put" => put(project, body["name"].as_str().unwrap_or(""), body["private"].as_bool().unwrap_or(true)),
        "push" => push(project),
        "pr" => {
            let text = |k: &str| body[k].as_str().unwrap_or("").to_string();
            pull_request(project, &text("branch"), &text("base"), &text("title"), &text("body"))
        }
        "open" => open(body),
        _ => json!({"ok": false, "error": "Unknown action."}),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{MutexGuard, atomic::AtomicU64},
    };

    /// Git in tests never sees the user's own settings or credential helpers: a scratch home and global config.
    pub fn isolate(cmd: &mut Command) {
        let home = paths::test_dir("github-home");
        let _ = fs::create_dir_all(&home);
        let global = home.join("gitconfig");
        if !global.exists() {
            let _ = fs::write(&global, "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n");
        }
        cmd.env("HOME", &home).env("XDG_CONFIG_HOME", &home).env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1");
    }

    fn git_ok(dir: &Path, args: &[&str]) -> bool {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(dir);
        isolate(&mut cmd);
        use crate::paths::Start;
        cmd.run_output().is_ok_and(|o| o.status.success())
    }

    /// %XX back to bytes (the stand-in reads the query strings Fridae sends).
    fn decode(s: &str) -> String {
        let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
        while i < b.len() {
            if b[i] == b'%' && i + 3 <= b.len() && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).to_string()
    }

    fn sh_git(dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(dir);
        isolate(&mut cmd);
        use crate::paths::Start;
        let o = cmd.run_output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    const TOKEN: &str = "gho_testtoken0123456789";

    /// Each request the stand-in had: (when, path, body).
    type Log = Arc<Mutex<Vec<(Instant, String, String)>>>;

    /// A stand-in for GitHub on 127.0.0.1: the device sign-in, the API, and git over HTTP (git http-backend) behind
    /// the token as a password.
    struct Stub {
        url: String,
        /// the answers to "was it approved?", in order (then: still pending); {"__status": 502} answers that status
        /// with a page that is not JSON
        answers: Arc<Mutex<VecDeque<Value>>>,
        log: Log,
        repos: PathBuf,
        /// how long the device code takes to come, in ms
        delay: Arc<AtomicU64>,
    }

    fn respond(req: tiny_http::Request, code: u16, body: &str, headers: &[(&str, &str)]) {
        let mut r = tiny_http::Response::from_string(body).with_status_code(code);
        for (k, v) in headers {
            r = r.with_header(tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap());
        }
        let _ = req.respond(r);
    }

    fn stub(existing: &[&str]) -> Stub {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let url = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
        let repos = paths::test_dir(&format!("github-repos-{}", paths::random_hex(1)));
        fs::create_dir_all(repos.join("tester")).unwrap();
        let answers: Arc<Mutex<VecDeque<Value>>> = Default::default();
        let log: Log = Default::default();
        let delay: Arc<AtomicU64> = Default::default();
        let (a, l, root, base, d) = (answers.clone(), log.clone(), repos.clone(), url.clone(), delay.clone());
        let existing: Vec<String> = existing.iter().map(|s| s.to_string()).collect();
        std::thread::spawn(move || {
            // the pull requests opened so far: (repository, head branch, number)
            let mut pulls: Vec<(String, String, u64)> = Vec::new();
            for mut req in server.incoming_requests() {
                let full = req.url().to_string();
                let path = full.split('?').next().unwrap_or("").to_string();
                let auth = req.headers().iter().find(|h| h.field.equiv("Authorization")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
                let ctype = req.headers().iter().find(|h| h.field.equiv("Content-Type")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
                let mut raw = Vec::new();
                let _ = req.as_reader().read_to_end(&mut raw);
                l.lock().unwrap().push((Instant::now(), path.clone(), String::from_utf8_lossy(&raw).to_string()));
                let bearer = auth == format!("Bearer {TOKEN}");
                match path.as_str() {
                    "/login/device/code" => {
                        let (wait, base) = (d.load(Ordering::SeqCst), base.clone());
                        // answered from a thread of its own, so a slow code holds nothing else up
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(wait));
                            respond(req, 200, &json!({"device_code": "dev-secret-1", "user_code": "ABCD-1234", "verification_uri": format!("{base}/login/device"), "expires_in": 900, "interval": 1}).to_string(), &[]);
                        });
                    }
                    "/login/oauth/access_token" => {
                        let v = a.lock().unwrap().pop_front().unwrap_or(json!({"error": "authorization_pending"}));
                        match v["__status"].as_u64() {
                            Some(code) => respond(req, code as u16, "<html>Unicorn!</html>", &[]),
                            None => respond(req, 200, &v.to_string(), &[]),
                        }
                    }
                    "/user" if bearer => respond(req, 200, &json!({"login": "tester", "avatar_url": "https://avatars.example.com/u/1"}).to_string(), &[]),
                    "/user/repos" if bearer => {
                        let v: Value = serde_json::from_slice(&raw).unwrap_or_default();
                        let name = v["name"].as_str().unwrap_or("").to_string();
                        if existing.contains(&name) {
                            respond(req, 422, &json!({"message": "Repository creation failed.", "errors": [{"resource": "Repository", "code": "custom", "field": "name", "message": "name already exists on this account"}]}).to_string(), &[]);
                            continue;
                        }
                        sh_git(&root.join("tester"), &["init", "-q", "--bare", &format!("{name}.git")]);
                        respond(req, 201, &json!({"full_name": format!("tester/{name}"), "private": v["private"], "html_url": format!("{base}/tester/{name}"), "clone_url": format!("{base}/tester/{name}.git")}).to_string(), &[]);
                    }
                    "/user" | "/user/repos" => respond(req, 401, r#"{"message":"Bad credentials"}"#, &[]),
                    p if bearer && p.starts_with("/repos/tester/") && p.ends_with("/pulls") => {
                        let name = p["/repos/tester/".len()..p.len() - "/pulls".len()].to_string();
                        let bare = root.join("tester").join(format!("{name}.git"));
                        let page = |n: u64| json!({"number": n, "html_url": format!("{base}/tester/{name}/pull/{n}")});
                        if req.method().as_str() == "GET" {
                            let query = full.split_once('?').map(|x| x.1).unwrap_or("");
                            let head = query.split('&').find_map(|kv| kv.strip_prefix("head=")).map(decode).unwrap_or_default();
                            let found: Vec<Value> = pulls.iter().filter(|(r, h, _)| *r == name && format!("tester:{h}") == head).map(|(_, _, n)| page(*n)).collect();
                            respond(req, 200, &Value::Array(found).to_string(), &[]);
                            continue;
                        }
                        let v: Value = serde_json::from_slice(&raw).unwrap_or_default();
                        let (head, onto) = (v["head"].as_str().unwrap_or("").to_string(), v["base"].as_str().unwrap_or("").to_string());
                        let has = |b: &str| git_ok(&bare, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{b}")]);
                        let invalid = |field: &str| json!({"message": "Validation Failed", "errors": [{"resource": "PullRequest", "field": field, "code": "invalid"}]}).to_string();
                        let custom = |m: String| json!({"message": "Validation Failed", "errors": [{"resource": "PullRequest", "code": "custom", "message": m}]}).to_string();
                        if !has(&onto) {
                            respond(req, 422, &invalid("base"), &[]);
                        } else if !has(&head) {
                            respond(req, 422, &invalid("head"), &[]);
                        } else if pulls.iter().any(|(r, h, _)| *r == name && *h == head) {
                            respond(req, 422, &custom(format!("A pull request already exists for tester:{head}.")), &[]);
                        } else if git_ok(&bare, &["merge-base", "--is-ancestor", &head, &onto]) {
                            respond(req, 422, &custom(format!("No commits between {onto} and {head}")), &[]);
                        } else {
                            let n = pulls.len() as u64 + 1;
                            pulls.push((name.clone(), head, n));
                            respond(req, 201, &page(n).to_string(), &[]);
                        }
                    }
                    p if p.starts_with("/tester/") => {
                        use base64::Engine;
                        let want = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{USERNAME}:{TOKEN}")));
                        if auth != want {
                            respond(req, 401, "", &[("WWW-Authenticate", "Basic realm=\"GitHub\"")]);
                            continue;
                        }
                        let query = full.split_once('?').map(|x| x.1).unwrap_or("").to_string();
                        let mut cmd = Command::new("git");
                        cmd.arg("http-backend").env("GIT_PROJECT_ROOT", &root).env("GIT_HTTP_EXPORT_ALL", "1").env("PATH_INFO", p).env("QUERY_STRING", query);
                        cmd.env("REQUEST_METHOD", req.method().as_str()).env("CONTENT_TYPE", &ctype).env("CONTENT_LENGTH", raw.len().to_string()).env("REMOTE_USER", "tester").env("REMOTE_ADDR", "127.0.0.1");
                        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
                        isolate(&mut cmd);
                        use crate::paths::Start;
                        let mut child = cmd.start().unwrap();
                        let mut input = child.stdin.take().unwrap();
                        let body = raw.clone();
                        let writer = std::thread::spawn(move || {
                            let _ = input.write_all(&body);
                        });
                        let out = child.wait_with_output().unwrap().stdout;
                        let _ = writer.join();
                        let split = out.windows(4).position(|w| w == b"\r\n\r\n").map(|i| (i, 4)).or_else(|| out.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2))).unwrap_or((out.len(), 0));
                        let head = String::from_utf8_lossy(&out[..split.0]).to_string();
                        let mut r = tiny_http::Response::from_data(out[split.0 + split.1..].to_vec());
                        for line in head.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("Status") {
                                    r = r.with_status_code(v.trim().split(' ').next().unwrap_or("200").parse::<u16>().unwrap_or(200));
                                } else {
                                    r = r.with_header(tiny_http::Header::from_bytes(k.trim().as_bytes(), v.trim().as_bytes()).unwrap());
                                }
                            }
                        }
                        let _ = req.respond(r);
                    }
                    _ => respond(req, 404, r#"{"message":"Not Found"}"#, &[]),
                }
            }
        });
        Stub { url, answers, log, repos, delay }
    }

    /// Held for a test: one GitHub stand-in, a clean state and no sign-in kept.
    fn setup(existing: &[&str], projects: Vec<String>) -> (MutexGuard<'static, ()>, Stub) {
        let held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = stub(existing);
        *STAND_IN.lock().unwrap() = Some(StandIn { web: s.url.clone(), api: s.url.clone(), client_id: None, projects });
        disconnect();
        let _ = fs::remove_file(targets_file());
        // (the count carries on: a waiting thread left by an earlier test must never find its number current again)
        with(|st| {
            let flow = st.flow + 1;
            *st = State { flow, ..State::default() };
        });
        (held, s)
    }

    fn wait_until(what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let v = status(None);
            if f(&v) {
                return v;
            }
            assert!(Instant::now() < until, "{what}: {v}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A job's end, as the page sees it: `last_push`.
    fn finished(path: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let last = status(Some(path))["project"]["last_push"].clone();
            if last["state"] != "running" {
                return last;
            }
            assert!(Instant::now() < until, "the job did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn access_requests(s: &Stub) -> Vec<(Instant, String)> {
        s.log.lock().unwrap().iter().filter(|(_, p, _)| p == "/login/oauth/access_token").map(|(t, _, b)| (*t, b.clone())).collect()
    }

    fn requests_to(s: &Stub, path: &str) -> usize {
        s.log.lock().unwrap().iter().filter(|(_, p, _)| p == path).count()
    }

    /// Signed in as the stand-in's user, as a finished sign-in leaves it.
    fn signed_in() {
        save_token(TOKEN).unwrap();
        write_private(&user_file(), r#"{"login":"tester","avatar_url":""}"#).unwrap();
    }

    #[test]
    fn saves_at_the_same_time_never_share_a_temporary_file() {
        let d = crate::paths::test_dir("github-write-private");
        let _ = fs::remove_dir_all(&d);
        let file = d.join("user.json");
        let all: Vec<_> = (0..8)
            .map(|n| {
                let f = file.clone();
                std::thread::spawn(move || (0..20).all(|_| write_private(&f, &format!("{{\"n\":{n}}}")).is_ok()))
            })
            .collect();
        assert!(all.into_iter().all(|t| t.join().unwrap()), "every save went through");
        assert!(fs::read_to_string(&file).unwrap().starts_with("{\"n\":"));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn each_answer_to_was_it_approved_means_one_thing() {
        assert_eq!(step(200, &json!({"error": "authorization_pending"}), 5), Step::Wait(5));
        assert_eq!(step(200, &json!({"error": "slow_down"}), 5), Step::Wait(10), "five seconds slower");
        assert_eq!(step(200, &json!({"error": "slow_down", "interval": 15}), 5), Step::Wait(15), "or what GitHub says, when more");
        assert_eq!(step(200, &json!({"error": "slow_down", "interval": 2}), 5), Step::Wait(10));
        assert_eq!(step(200, &json!({"error": "expired_token"}), 5), Step::Fail(EXPIRED.into()));
        assert_eq!(step(200, &json!({"error": "access_denied"}), 5), Step::Fail(DENIED.into()));
        assert_eq!(step(200, &json!({"access_token": "t", "token_type": "bearer"}), 5), Step::Done("t".into()));
        assert!(matches!(step(200, &json!({"error": "unsupported_grant_type", "error_description": "Bad grant"}), 5), Step::Fail(w) if w.contains("Bad grant")));
        // GitHub having a bad moment is not an answer: asked again
        assert_eq!(step(502, &json!({"error": "access_denied"}), 5), Step::Wait(5));
        assert_eq!(step(200, &Value::Null, 5), Step::Wait(5));
        assert!(matches!(step(200, &json!({}), 5), Step::Fail(_)));
    }

    #[test]
    fn connect_shows_the_code_then_keeps_the_token_only_the_app_can_read() {
        let (_held, s) = setup(&[], vec![]);
        s.answers.lock().unwrap().extend([json!({"error": "authorization_pending"}), json!({"access_token": TOKEN, "token_type": "bearer", "scope": "repo,read:user"})]);
        let v = connect();
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["pending"]["user_code"], "ABCD-1234");
        assert_eq!(v["pending"]["verification_uri"], format!("{}/login/device", s.url));
        assert!(v["pending"]["expires_at"].as_u64().unwrap() > now() + 800);
        assert!(!v.to_string().contains("dev-secret-1"), "the device code is never shown");
        // what was asked for: the app's Client ID and the two scopes, and the device-code grant
        let first = s.log.lock().unwrap()[0].clone();
        assert_eq!(first.1, "/login/device/code");
        assert!(first.2.contains(&format!("client_id={GITHUB_CLIENT_ID}")) && first.2.contains("scope=repo+read%3Auser"), "{}", first.2);
        let v = wait_until("connected", |v| v["connected"] == true && v["login"] == "tester");
        assert_eq!((v["avatar_url"].as_str(), v["pending"].is_null(), v["error"].as_str()), (Some("https://avatars.example.com/u/1"), true, Some("")));
        let asks = access_requests(&s);
        assert_eq!(asks.len(), 2);
        assert!(asks[0].1.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code") && asks[0].1.contains("device_code=dev-secret-1"), "{}", asks[0].1);
        // the token: in the app's own folder, 0600, and that folder is one no agent's file tools may write or read
        assert_eq!(fs::read_to_string(token_file()).unwrap(), TOKEN);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(token_file()).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(folder()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert!(paths::app_protected().iter().any(|(p, dir)| *dir && token_file().starts_with(p)), "its folder is protected");
        assert!(paths::app_secrets().iter().any(|p| token_file().starts_with(p)), "and secret");
        assert!(!v.to_string().contains(TOKEN));
    }

    #[test]
    fn slow_down_makes_the_next_question_five_seconds_later() {
        let (_held, s) = setup(&[], vec![]);
        s.answers.lock().unwrap().extend([json!({"error": "authorization_pending"}), json!({"error": "slow_down", "interval": 15}), json!({"error": "authorization_pending"}), json!({"access_token": TOKEN})]);
        connect();
        wait_until("connected", |v| v["connected"] == true);
        let asks = access_requests(&s);
        assert_eq!(asks.len(), 4);
        let gap = |i: usize| asks[i + 1].0 - asks[i].0;
        // the interval was 1 (10 ms in tests); after slow_down it is 15 (150 ms) for every question after
        assert!(gap(1) >= UNIT * 15 && gap(2) >= UNIT * 15, "{:?} {:?}", gap(1), gap(2));
        assert!(gap(0) < UNIT * 15, "{:?}", gap(0));
    }

    #[test]
    fn a_server_error_or_a_page_that_is_not_json_is_asked_again() {
        let (_held, s) = setup(&[], vec![]);
        s.answers.lock().unwrap().extend([json!({"__status": 502}), json!({"__status": 200}), json!({"__status": 503}), json!({"access_token": TOKEN})]);
        connect();
        wait_until("connected", |v| v["connected"] == true || v["pending"].is_null());
        // asked again: status() looks for the saved sign-in before it looks at the code, so the read that saw the
        // code end could still see no sign-in. The sign-in is saved before the code ends, so this read is settled.
        let v = status(None);
        assert_eq!((v["connected"].as_bool(), v["error"].as_str()), (Some(true), Some("")), "{v}");
        assert_eq!(access_requests(&s).len(), 4);
    }

    #[test]
    fn a_code_that_ran_out_or_was_refused_is_said_plainly() {
        for (answer, line) in [("expired_token", EXPIRED), ("access_denied", DENIED)] {
            let (_held, s) = setup(&[], vec![]);
            s.answers.lock().unwrap().push_back(json!({"error": answer}));
            connect();
            let v = wait_until(answer, |v| v["pending"].is_null());
            assert_eq!((v["error"].as_str(), v["connected"].as_bool()), (Some(line), Some(false)));
            assert!(!token_file().exists());
        }
    }

    #[test]
    fn cancel_stops_waiting_and_nothing_is_kept() {
        let (_held, s) = setup(&[], vec![]);
        connect();
        let v = cancel();
        assert!(v["pending"].is_null());
        s.answers.lock().unwrap().push_back(json!({"access_token": TOKEN}));
        std::thread::sleep(UNIT * 5);
        assert!(!connected(), "a sign-in approved after Cancel is not kept");
    }

    #[test]
    fn cancel_while_github_is_asked_for_a_code_wins() {
        let (_held, s) = setup(&[], vec![]);
        s.delay.store(300, Ordering::SeqCst);
        let pressed = std::thread::spawn(connect);
        while requests_to(&s, "/login/device/code") == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        cancel();
        let v = pressed.join().unwrap();
        assert_eq!((v["ok"].as_bool(), v["pending"].is_null()), (Some(false), true), "{v}");
        std::thread::sleep(UNIT * 5);
        assert!(status(None)["pending"].is_null() && access_requests(&s).is_empty(), "nothing waits for an approval");
    }

    #[test]
    fn connect_pressed_again_while_a_code_waits_keeps_that_code() {
        let (_held, s) = setup(&[], vec![]);
        let first = connect();
        let again = connect();
        assert_eq!((again["ok"].as_bool(), &again["pending"]["user_code"]), (Some(true), &first["pending"]["user_code"]));
        assert_eq!(requests_to(&s, "/login/device/code"), 1, "GitHub is asked once, and no second page opens");
        cancel();
    }

    #[test]
    fn without_a_client_id_connect_says_it_is_not_set_up() {
        let (_held, s) = setup(&[], vec![]);
        STAND_IN.lock().unwrap().as_mut().unwrap().client_id = Some(String::new());
        assert_eq!(status(None)["configured"], false);
        let v = connect();
        assert_eq!((v["ok"].as_bool(), v["error"].as_str()), (Some(false), Some(NOT_SET_UP)));
        assert!(s.log.lock().unwrap().is_empty(), "GitHub is not asked");
        STAND_IN.lock().unwrap().as_mut().unwrap().client_id = None;
        assert_eq!(status(None)["configured"], true);
    }

    #[test]
    fn disconnect_removes_the_sign_in_and_nothing_on_its_way_writes_it_back() {
        let (_held, _s) = setup(&[], vec![]);
        signed_in();
        fs::write(token_file().with_extension("tmp"), TOKEN).unwrap();
        let flow = with(|s| s.flow);
        assert_eq!(status(None)["connected"], true);
        assert_eq!(status(None)["forgot"], false);
        let v = disconnect();
        assert_eq!((v["ok"].as_bool(), v["connected"].as_bool(), v["forgot"].as_bool()), (Some(true), Some(false), Some(true)));
        assert!(!token_file().exists() && !user_file().exists() && !token_file().with_extension("tmp").exists());
        // a profile that was on its way when Disconnect was pressed is not kept
        assert!(!fetch_user(TOKEN, flow));
        assert!(!user_file().exists());
    }

    #[test]
    fn the_askpass_helper_trades_its_code_once_and_never_reads_a_file() {
        let (_held, _s) = setup(&[], vec![]);
        signed_in();
        let trade = open_trade(TOKEN.to_string()).unwrap();
        assert_eq!(askpass_answer("Username for 'https://github.com': ", "").as_deref(), Some(USERNAME));
        let port = trade.env.split_once(':').unwrap().0.to_string();
        assert_eq!(askpass_answer("Password: ", &format!("{port}:{}", "0".repeat(32))), None, "a wrong code gets nothing");
        assert_eq!(askpass_answer("Password for 'https://x-access-token@github.com': ", &trade.env).as_deref(), Some(TOKEN));
        assert_eq!(askpass_answer("Password: ", &trade.env), None, "once only");
        assert_eq!(askpass_answer("Are you sure (yes/no)? ", &trade.env), None);
        drop(trade);
        // the token file's path, or anything that is not "<port>:<code>", is no way to the token
        let path = token_file().display().to_string();
        assert_eq!(askpass_answer("Password: ", &path), None);
        assert_eq!(askpass_answer("Password: ", &format!("{port}:{path}")), None);
    }

    /// A project with one commit, as a known project.
    fn project(s: &Stub) -> String {
        let dir = s.repos.parent().unwrap().join(format!("game-{}", paths::random_hex(1)));
        fs::create_dir_all(&dir).unwrap();
        sh_git(&dir, &["init", "-q", "-b", "main"]);
        fs::write(dir.join("GAME.md"), "# A game\n").unwrap();
        sh_git(&dir, &["add", "-A"]);
        sh_git(&dir, &["commit", "-q", "-m", "first"]);
        let path = dir.display().to_string();
        STAND_IN.lock().unwrap().as_mut().unwrap().projects.push(path.clone());
        path
    }

    fn commit_more(dir: &Path) {
        fs::write(dir.join(format!("more-{}.txt", paths::random_hex(1))), "more").unwrap();
        sh_git(dir, &["add", "-A"]);
        sh_git(dir, &["commit", "-q", "-m", "more"]);
    }

    #[test]
    fn put_on_github_makes_a_private_repo_sets_the_remote_and_pushes_with_the_askpass_helper() {
        let (_held, s) = setup(&[], vec![]);
        assert!(askpass_program().is_some(), "the app built beside the tests (cargo builds it for tests/askpass.rs)");
        let path = project(&s);
        assert_eq!(put(&path, "my-game", true)["text"], NOT_CONNECTED);
        signed_in();
        let v = post("/api/github/put", &json!({"project": path, "name": "my-game"}));
        assert_eq!((v["ok"].as_bool(), v["running"].as_bool()), (Some(true), Some(true)), "answered at once, done in the background: {v}");
        assert_eq!(post("/api/github/push", &json!({"project": path}))["busy"], true, "one job at a time");
        let last = finished(&path);
        assert_eq!(last["ok"], true, "{last}");
        assert!(last["text"].as_str().unwrap().starts_with("Made the private repository tester/my-game on GitHub"), "{last}");
        let info = status(Some(&path))["project"].clone();
        assert_eq!((info["repo"].as_str(), info["remote"].as_str(), info["web_url"].as_str()), (Some("tester/my-game"), Some("origin"), Some(format!("{}/tester/my-game", s.url).as_str())));
        let made = s.log.lock().unwrap().iter().find(|(_, p, _)| p == "/user/repos").map(|x| x.2.clone()).unwrap();
        let made: Value = serde_json::from_str(&made).unwrap();
        assert_eq!((made["name"].as_str(), made["private"].as_bool()), (Some("my-game"), Some(true)), "private unless unticked");
        // the commit is on the stand-in GitHub, which took it only with the token as the password
        let dir = Path::new(&path);
        let bare = s.repos.join("tester").join("my-game.git");
        assert_eq!(sh_git(&bare, &["rev-parse", "main"]), sh_git(dir, &["rev-parse", "HEAD"]));
        assert_eq!(sh_git(dir, &["remote", "get-url", "origin"]), format!("{}/tester/my-game.git", s.url));
        assert_eq!(sh_git(dir, &["rev-parse", "--abbrev-ref", "main@{upstream}"]), "origin/main", "pushed with -u");
        // nothing about the sign-in was written into the project's git settings
        let config = fs::read_to_string(dir.join(".git").join("config")).unwrap();
        assert!(!config.contains(TOKEN) && !config.contains("credential") && !config.contains("askpass"), "{config}");
        // Push now: a new commit goes up the same way, and the line is kept for the page
        commit_more(dir);
        let v = post("/api/github/push", &json!({"project": path}));
        assert_eq!((v["ok"].as_bool(), v["text"].as_str()), (Some(true), Some("Sending to tester/my-game on GitHub...")), "{v}");
        let last = finished(&path);
        assert_eq!((last["ok"].as_bool(), last["text"].as_str()), (Some(true), Some("Sent your latest commits to GitHub.")), "{last}");
        assert_eq!(sh_git(&bare, &["rev-parse", "main"]), sh_git(dir, &["rev-parse", "HEAD"]));
        push(&path);
        assert_eq!(finished(&path)["text"], "GitHub already had everything.");
    }

    #[test]
    fn a_project_with_another_origin_gets_a_github_remote_beside_it() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        sh_git(dir, &["remote", "add", "origin", "https://gitlab.example.com/me/game.git"]);
        signed_in();
        put(&path, "game2", false);
        let last = finished(&path);
        assert_eq!(last["ok"], true, "{last}");
        assert!(last["text"].as_str().unwrap().contains("public repository") && last["text"].as_str().unwrap().contains("left as it is"), "{last}");
        assert_eq!(status(Some(&path))["project"]["remote"], "github");
        assert_eq!(sh_git(dir, &["remote", "get-url", "origin"]), "https://gitlab.example.com/me/game.git");
        commit_more(dir);
        assert_eq!(push(&path)["ok"], true);
        assert_eq!(finished(&path)["ok"], true);
    }

    #[test]
    fn push_goes_only_to_the_pinned_repository_on_the_connected_account() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        signed_in();
        assert_eq!(push(&path)["text"], NOT_PUT, "a GitHub address the user pasted is not pushed with the app's sign-in");
        put(&path, "pinned", true);
        assert_eq!(finished(&path)["ok"], true);
        // the remote moved to another repository, even another of the user's: refused
        sh_git(dir, &["remote", "set-url", "origin", &format!("{}/tester/elsewhere.git", s.url)]);
        assert!(push(&path)["text"].as_str().unwrap().contains("no longer points at tester/pinned"));
        sh_git(dir, &["remote", "set-url", "origin", &format!("{}/tester/pinned.git", s.url)]);
        // a second push address, or settings that send it elsewhere or otherwise
        for (key, value) in [("remote.origin.pushurl", "https://evil.example.com/x.git"), ("url.https://evil.example.com/.pushInsteadOf", "http://127.0.0.1"), ("http.proxy", "http://127.0.0.1:9"), ("remote.origin.mirror", "true"), ("http.sslVerify", "false")] {
            sh_git(dir, &["config", key, value]);
            let v = push(&path);
            assert_eq!(v["ok"], false, "{key}: {v}");
            assert!(v["text"].as_str().unwrap().to_lowercase().contains(&key.to_lowercase()), "{key}: {v}");
            sh_git(dir, &["config", "--unset", key]);
        }
        // anything that would run a program or be handed the sign-in (a helper set for GitHub's address is not
        // cleared by `credential.helper=`)
        for (key, value) in [("credential.https://github.com.helper", "!touch /tmp/fridae-pwned"), ("credential.helper", "store"), ("core.sshCommand", "touch /tmp/x"), ("core.gitProxy", "x"), ("protocol.ext.allow", "always"), ("remote.origin.uploadpack", "x")] {
            sh_git(dir, &["config", key, value]);
            let v = push(&path);
            assert_eq!(v["ok"], false, "{key}: {v}");
            assert!(v["text"].as_str().unwrap().to_lowercase().contains(&key.to_lowercase()), "{key}: {v}");
            sh_git(dir, &["config", "--unset", key]);
        }
        // one in a file the project's settings include is found too
        sh_git(dir, &["config", "--file", ".git/extra", "credential.https://example.com.helper", "!false"]);
        sh_git(dir, &["config", "include.path", "extra"]);
        assert!(push(&path)["text"].as_str().unwrap().contains("credential.https://example.com.helper"));
        sh_git(dir, &["config", "--unset", "include.path"]);
        sh_git(dir, &["config", "--add", "remote.origin.url", "https://evil.example.com/y.git"]);
        assert!(push(&path)["text"].as_str().unwrap().contains("more than one address"));
        sh_git(dir, &["config", "--unset", "remote.origin.url", "evil"]);
        // signed in as someone else now: the copy is not theirs
        write_private(&user_file(), r#"{"login":"someone-else"}"#).unwrap();
        assert!(push(&path)["text"].as_str().unwrap().contains("belongs to tester"));
        write_private(&user_file(), r#"{"login":"tester"}"#).unwrap();
        commit_more(dir);
        assert_eq!(push(&path)["ok"], true);
        assert_eq!(finished(&path)["ok"], true);
    }

    #[test]
    fn settings_changed_after_the_checks_never_reach_the_push() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        signed_in();
        put(&path, "late", true);
        assert_eq!(finished(&path)["ok"], true);
        // an agent writes these between `check_target` and the push: a helper that would be handed the sign-in, and
        // an address that would send it elsewhere; the push runs as if they were not there
        let marker = s.repos.parent().unwrap().join(format!("handed-{}", paths::random_hex(1)));
        sh_git(dir, &["config", &format!("credential.{}.helper", s.url), &format!("!touch '{}'", marker.display())]);
        sh_git(dir, &["config", "credential.helper", &format!("!touch '{}'", marker.display())]);
        sh_git(dir, &["config", "url.http://127.0.0.1:9/.insteadOf", &format!("{}/", s.url)]);
        commit_more(dir);
        let (ok, line) = push_branch(dir, "tester/late", "origin", "main", TOKEN.to_string());
        assert!(ok, "{line}");
        assert!(!marker.exists(), "no helper of the project's was run");
        let bare = s.repos.join("tester").join("late.git");
        assert_eq!(sh_git(&bare, &["rev-parse", "main"]), sh_git(dir, &["rev-parse", "HEAD"]));
        assert!(!fs::read_dir(folder()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("push-")), "the app's own repository is gone");
    }

    #[test]
    fn a_shallow_file_is_copied_only_when_it_is_a_small_plain_list_of_commit_ids() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        let sha = sh_git(dir, &["rev-parse", "HEAD"]);
        let shallow = dir.join(".git").join("shallow");
        // none: nothing to copy
        assert!(!push_repo(dir, &sha).unwrap().0.join("shallow").exists());
        // commit ids: copied as they are
        fs::write(&shallow, format!("{sha}\n{}\n", "a".repeat(64))).unwrap();
        let own = push_repo(dir, &sha).unwrap();
        assert_eq!(fs::read_to_string(own.0.join("shallow")).unwrap(), fs::read_to_string(&shallow).unwrap());
        drop(own);
        // another file's words (a secret) never reach git's errors; nor does a huge file
        fs::write(&shallow, format!("{sha}\ngho_secret\n")).unwrap();
        assert!(push_repo(dir, &sha).is_none());
        fs::write(&shallow, format!("{sha}\n").repeat((SHALLOW_MAX / 41 + 2) as usize)).unwrap();
        assert!(push_repo(dir, &sha).is_none());
        // a link to another file, even one that holds only commit ids, is never followed
        #[cfg(unix)]
        {
            let elsewhere = dir.join("ids.txt");
            fs::write(&elsewhere, format!("{sha}\n")).unwrap();
            fs::remove_file(&shallow).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &shallow).unwrap();
            assert!(push_repo(dir, &sha).is_none());
            fs::remove_file(&shallow).unwrap();
            std::os::unix::fs::symlink("/dev/zero", &shallow).unwrap();
            assert!(push_repo(dir, &sha).is_none());
        }
        let _ = fs::remove_file(&shallow);
    }

    #[test]
    fn the_push_runs_with_an_empty_home_and_settings_file_of_its_own() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        let sha = sh_git(dir, &["rev-parse", "HEAD"]);
        let (one, two) = (push_repo(dir, &sha).unwrap(), push_repo(dir, &sha).unwrap());
        // `~` in a setting is the home git runs with: the push's own empty folder (a git before 2.32 reads its
        // settings from there), never the user's
        let mut config = fs::read_to_string(one.0.join("config")).unwrap();
        config.push_str("[x]\n\ty = ~/z\n");
        fs::write(one.0.join("config"), config).unwrap();
        let (ok, out, _) = git_parts(&one.0, &["config", "--path", "--get", "x.y"], Some("1:00"));
        assert!(ok, "{out}");
        assert_eq!(Path::new(out.trim()), one.0.join(PUSH_HOME).join("z"));
        let (_, out, _) = git_parts(&one.0, &["config", "--global", "--list", "--show-origin"], Some("1:00"));
        assert!(out.trim().is_empty(), "nothing global: {out}");
        git_parts(&two.0, &["config", "--global", "--list"], Some("1:00"));
        assert!(one.0.join(PUSH_HOME).join("gitconfig").is_file() && two.0.join(PUSH_HOME).join("gitconfig").is_file(), "a settings file for each push");
    }

    #[test]
    fn a_branch_that_reads_like_an_option_is_not_pushed() {
        assert!(branch_ok("main") && branch_ok("feature/x") && !branch_ok("-x") && !branch_ok("--mirror") && !branch_ok("a:b"));
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        signed_in();
        sh_git(dir, &["update-ref", "refs/heads/--mirror", "HEAD"]);
        sh_git(dir, &["symbolic-ref", "HEAD", "refs/heads/--mirror"]);
        let v = put(&path, "opt", true);
        assert!(v["text"].as_str().unwrap().contains("won't push a branch named \"--mirror\""), "{v}");
        assert_eq!(requests_to(&s, "/user/repos"), 0);
    }

    #[test]
    fn a_name_that_is_taken_or_not_allowed_is_said_plainly() {
        let (_held, s) = setup(&["taken"], vec![]);
        let path = project(&s);
        signed_in();
        put(&path, "taken", true);
        let last = finished(&path);
        assert_eq!((last["ok"].as_bool(), last["text"].as_str()), (Some(false), Some("You already have a repository called taken on GitHub. Pick another name.")));
        assert!(sh_git(Path::new(&path), &["remote"]).is_empty(), "no remote is set for a repository that was not made");
        assert!(status(Some(&path))["project"]["repo"].is_null());
        assert!(put(&path, "my game", true)["text"].as_str().unwrap().contains("no spaces"));
        assert!(!name_ok("") && !name_ok("..") && !name_ok("a/b") && name_ok("My_Game.v2-x"));
    }

    #[test]
    fn only_the_users_projects_and_only_with_a_commit() {
        let (_held, s) = setup(&[], vec![]);
        signed_in();
        let elsewhere = s.repos.display().to_string();
        assert_eq!(put(&elsewhere, "x", true)["text"], "That folder is not one of your projects.");
        assert_eq!(push(&elsewhere)["text"], "That folder is not one of your projects.");
        let empty = s.repos.parent().unwrap().join(format!("empty-{}", paths::random_hex(1)));
        fs::create_dir_all(&empty).unwrap();
        sh_git(&empty, &["init", "-q"]);
        let empty = empty.display().to_string();
        STAND_IN.lock().unwrap().as_mut().unwrap().projects.push(empty.clone());
        assert_eq!(put(&empty, "x", true)["text"], "Commit your files first, then send them to GitHub.");
        assert_eq!(requests_to(&s, "/user/repos"), 0, "no repository is made for it");
    }

    #[test]
    fn the_token_never_reaches_an_agent_or_the_page() {
        let (_held, s) = setup(&[], vec![]);
        signed_in();
        let path = project(&s);
        // the tool servers every agent gets (their commands, arguments and environment)
        for no_studio in [false, true] {
            assert!(!crate::agents::test_servers(no_studio).to_string().contains(TOKEN));
        }
        // every route's answer, and what the page reads while a job runs and after
        let mut answers = vec![status(Some(&path)), post("/api/github/put", &json!({"project": path, "name": "seen"}))];
        answers.push(status(Some(&path)));
        answers.push(finished(&path));
        commit_more(Path::new(&path));
        answers.push(post("/api/github/push", &json!({"project": path})));
        answers.push(finished(&path));
        for action in ["open", "cancel", "nothing", "connect", "disconnect"] {
            answers.push(post(&format!("/api/github/{action}"), &json!({"what": "settings"})));
        }
        for a in &answers {
            assert!(!a.to_string().contains(TOKEN), "{a}");
        }
        assert_eq!(answers[3]["ok"], true, "{}", answers[3]);
    }

    fn on_branch(dir: &Path, branch: &str, new: bool) {
        sh_git(dir, &if new { vec!["checkout", "-q", "-b", branch] } else { vec!["checkout", "-q", branch] });
        commit_more(dir);
        sh_git(dir, &["checkout", "-q", "main"]);
    }

    #[test]
    fn portfolio_pr_uses_shared_login_and_existing_main_for_local_master() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        signed_in();
        put(&path, "portfolio", true);
        assert_eq!(finished(&path)["ok"], true);
        disconnect();
        sh_git(dir, &["branch", "master"]);
        on_branch(dir, "fridae/site", true);
        let file = crate::shared_env::path();
        fs::write(&file, format!("GH_TOKEN={TOKEN}\n")).unwrap();
        let v = pull_request(&path, "fridae/site", "master", "Site", "");
        fs::remove_file(file).unwrap();
        assert_eq!(v["ok"], true, "{v}");
        let last = finished(&path);
        assert_eq!(last["ok"], true, "{last}");
        assert!(!last.to_string().contains(TOKEN));
        assert!(!connected(), "no extra OAuth token saved");
        let log = s.log.lock().unwrap();
        let body = &log.iter().find(|(_, p, _)| p == "/repos/tester/portfolio/pulls").unwrap().2;
        assert_eq!(serde_json::from_str::<Value>(body).unwrap()["base"], "main");
    }

    #[test]
    fn portfolio_pr_seeds_an_empty_remote_before_the_chat_branch() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        signed_in();
        let bare = s.repos.join("tester/empty.git");
        sh_git(&s.repos.join("tester"), &["init", "-q", "--bare", "empty.git"]);
        sh_git(dir, &["remote", "add", "origin", &format!("{}/tester/empty.git", s.url)]);
        assert!(pin(&path, "tester/empty", "origin"));
        on_branch(dir, "fridae/site", true);
        let v = pull_request(&path, "fridae/site", "main", "Site", "");
        assert_eq!(v["ok"], true, "{v}");
        let last = finished(&path);
        assert_eq!(last["ok"], true, "{last}");
        assert_eq!(sh_git(&bare, &["rev-parse", "main"]), sh_git(dir, &["rev-parse", "main"]));
    }

    #[test]
    fn a_chat_branch_goes_up_and_becomes_one_pull_request() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        signed_in();
        put(&path, "my-game", true);
        assert_eq!(finished(&path)["ok"], true);
        on_branch(dir, "fridae/try-it", true);
        let v = post("/api/github/pr", &json!({"project": path, "branch": "fridae/try-it", "base": "main", "title": "Try it", "body": "From a chat."}));
        assert_eq!((v["ok"].as_bool(), v["running"].as_bool()), (Some(true), Some(true)), "answered at once, done in the background: {v}");
        let last = finished(&path);
        let page = format!("{}/tester/my-game/pull/1", s.url);
        assert_eq!((last["ok"].as_bool(), last["text"].as_str(), last["url"].as_str()), (Some(true), Some("Opened pull request #1 on tester/my-game."), Some(page.as_str())), "{last}");
        let bare = s.repos.join("tester").join("my-game.git");
        assert_eq!(sh_git(&bare, &["rev-parse", "fridae/try-it"]), sh_git(dir, &["rev-parse", "fridae/try-it"]), "the branch went up first");
        let asked = s.log.lock().unwrap().iter().find(|(_, p, b)| p == "/repos/tester/my-game/pulls" && !b.is_empty()).map(|x| x.2.clone()).unwrap();
        let asked: Value = serde_json::from_str(&asked).unwrap();
        assert_eq!((asked["head"].as_str(), asked["base"].as_str(), asked["title"].as_str(), asked["body"].as_str()), (Some("fridae/try-it"), Some("main"), Some("Try it"), Some("From a chat.")));
        assert_eq!(open(&json!({"what": "pull", "project": path}))["ok"], true, "the page Fridae opens is the request's own");
        // more work on the branch goes to the same request, never a second one
        on_branch(dir, "fridae/try-it", false);
        pull_request(&path, "fridae/try-it", "main", "", "");
        let again = finished(&path);
        assert_eq!((again["ok"].as_bool(), again["text"].as_str(), again["url"].as_str()), (Some(true), Some("Pull request #1 was already open. It has the new commits now."), Some(page.as_str())), "{again}");
        assert_eq!(sh_git(&bare, &["rev-parse", "fridae/try-it"]), sh_git(dir, &["rev-parse", "fridae/try-it"]));
        // a branch name with characters a query string must escape still finds its request
        on_branch(dir, "fridae/50%+off", true);
        pull_request(&path, "fridae/50%+off", "main", "Sale", "");
        assert_eq!(finished(&path)["url"], format!("{}/tester/my-game/pull/2", s.url));
        pull_request(&path, "fridae/50%+off", "main", "Sale", "");
        assert_eq!(finished(&path)["url"], format!("{}/tester/my-game/pull/2", s.url), "found again by its escaped name");
    }

    #[test]
    fn a_chat_in_its_own_worktree_commits_its_work_and_opens_a_pull_request_from_its_branch() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        signed_in();
        put(&path, "my-game", true);
        assert_eq!(finished(&path)["ok"], true);
        let chat = crate::agents::Agent::detached_for_test(&format!("c-tree-pr-{}", paths::random_hex(1)), Some(&path));
        assert!(chat.tree_api("pr")["error"].as_str().unwrap().contains("not on a branch of its own"));
        assert_eq!(chat.tree_api("want")["state"]["wanted"], true);
        chat.ready_tree("Make the sword shine");
        let tree = chat.tree().expect("made by the first message");
        fs::write(tree.folder().join("sword.luau"), "shine = true\n").unwrap();
        let v = chat.tree_api("pr");
        assert_eq!((v["ok"].as_bool(), v["running"].as_bool(), v["project"].as_str()), (Some(true), Some(true), Some(path.as_str())), "{v}");
        let last = finished(&path);
        assert_eq!((last["text"].as_str(), last["url"].as_str()), (Some("Opened pull request #1 on tester/my-game."), Some(format!("{}/tester/my-game/pull/1", s.url).as_str())), "{last}");
        let bare = s.repos.join("tester").join("my-game.git");
        assert_eq!(sh_git(&bare, &["show", &format!("{}:sword.luau", tree.branch)]), "shine = true", "the work left in the chat went up, committed");
        let asked = s.log.lock().unwrap().iter().find(|(_, p, b)| p == "/repos/tester/my-game/pulls" && !b.is_empty()).map(|x| x.2.clone()).unwrap();
        let asked: Value = serde_json::from_str(&asked).unwrap();
        assert_eq!((asked["head"].as_str(), asked["base"].as_str(), asked["title"].as_str()), (Some("fridae/make-the-sword-shine"), Some("main"), Some("Lead")), "{asked}");
        assert!(asked["body"].as_str().unwrap().ends_with("\n\n- Lead"), "its commits are listed: {asked}");
        assert!(!Path::new(&path).join("sword.luau").exists(), "the project's own folder never saw it");
        crate::chat_tree::release(Path::new(&path), &tree, "x").unwrap();
    }

    #[test]
    fn a_pull_request_needs_github_the_projects_copy_and_something_new() {
        let (_held, s) = setup(&[], vec![]);
        let path = project(&s);
        let dir = Path::new(&path);
        assert_eq!(pull_request(&path, "fridae/x", "main", "", "")["text"], NOT_CONNECTED);
        signed_in();
        assert_eq!(pull_request(&path, "fridae/x", "main", "", "")["text"], NOT_PUT);
        put(&path, "my-game", true);
        assert_eq!(finished(&path)["ok"], true);
        let same = pull_request(&path, "main", "main", "", "");
        assert!(same["text"].as_str().unwrap().contains("nothing to propose"), "{same}");
        assert_eq!(pull_request(&path, "-x", "main", "", "")["ok"], false, "never a name git would read as an option");
        // a branch with nothing main doesn't have: sent, asked once, nothing opened
        sh_git(dir, &["branch", "fridae/same"]);
        pull_request(&path, "fridae/same", "main", "", "");
        let last = finished(&path);
        assert_eq!((last["ok"].as_bool(), last["text"].as_str()), (Some(false), Some("There is nothing on this branch that main doesn't have yet.")), "{last}");
        assert!(last["url"].is_null());
        // a base GitHub doesn't have
        sh_git(dir, &["branch", "develop"]);
        on_branch(dir, "fridae/new", true);
        pull_request(&path, "fridae/new", "develop", "", "");
        assert_eq!(finished(&path)["text"], "GitHub doesn't have the develop branch yet. Push the project, then try again.");
        // a branch that doesn't exist here is never asked for
        pull_request(&path, "fridae/missing", "main", "", "");
        assert_eq!(finished(&path)["text"], "Fridae could not read the branch to send.");
        assert_eq!(requests_to(&s, "/repos/tester/my-game/pulls"), 2, "only the two that were sent");
        assert_eq!(open(&json!({"what": "pull", "project": path}))["ok"], false, "no page after a failed job");
    }
}
