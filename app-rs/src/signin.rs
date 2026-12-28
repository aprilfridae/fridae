//! Sign-in status checks, interactive/link-based login flows, and user-requested sign-out for Claude, Cursor, Gemini, and ChatGPT.

use std::{
    io::{BufRead, BufReader},
    process::ChildStdin,
    sync::atomic::AtomicU64,
};

use crate::prelude::*;
use crate::{antigravity, procs};

pub const AIS: [&str; 4] = ["claude", "cursor", "gemini", "chatgpt"];
const AGAIN_SIGNED_IN: Duration = secs(30 * 60);
const AGAIN_OTHERWISE: Duration = secs(5 * 60);
const LOGIN_WAIT: Duration = secs(10 * 60);
pub const CHECK_WAIT: Duration = secs(30);
const SAME_CLICK: Duration = secs(3);
const LINK_WAIT: Duration = secs(8);
/// A tool that has shown no page to sign in on by now is not going to.
const LINK_GIVE_UP: Duration = secs(45);
/// How long a pasted code may be looked at before the box comes back.
const PASTE_WAIT: Duration = secs(45);
/// How often a waiting sign-in is looked at, and its tool asked whether it is done after all.
const LOOK: Duration = if cfg!(test) { millis(100) } else { secs(1) };
const ASK_MEANWHILE: Duration = if cfg!(test) { millis(300) } else { secs(12) };
/// How long the reason of a sign-in that failed over one that still works stays on the page.
const FAILED_SHOWN: Duration = secs(2 * 60);
pub const PASTE_MOST: usize = 4096;
const CLAUDE_KEY_METHODS: [&str; 4] = ["api_key", "oauth_token", "api_key_helper", "third_party"];
const CLAUDE_SIGNED_OUT: &str = "Claude is not signed in. Sign in, then send your message again.";
const AGY_METHOD: &str = "oauth-personal";
const SIGN_IN_HOSTS: [&str; 7] = ["claude.ai", "claude.com", "anthropic.com", "cursor.com", "accounts.google.com", "auth.openai.com", "opencode.ai"];

pub fn extra(id: &str) -> Option<(&str, &str)> {
    id.split_once(':').filter(|(ai, name)| accounts::name_ok(ai, name))
}

fn ids() -> Vec<&'static str> {
    AIS.into_iter().chain(accounts::ids().iter().filter_map(|id| valid(id))).collect()
}

fn valid(id: &str) -> Option<&'static str> {
    if let Some(ai) = AIS.into_iter().find(|a| *a == id) { return Some(ai); }
    extra(id)?;
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = lock(&KEPT);
    if let Some(have) = kept.iter().find(|k| **k == id) { return Some(have); }
    if !accounts::ids().iter().any(|a| a == id) { return None; }
    let new: &'static str = Box::leak(id.to_string().into_boxed_str());
    kept.push(new);
    Some(new)
}

pub fn tool(id: &str) -> &str { id.split_once(':').map_or(id, |(ai, _)| ai) }

fn name(id: &str) -> String {
    match extra(id) {
        Some((ai, account)) => match accounts::position(ai, account) {
            Some(n) => format!("{} account {n}", agents::ai_label(ai)),
            None => format!("That {} account", agents::ai_label(ai)),
        },
        None => agents::ai_label(id).to_string(),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Known {
    #[default]
    Unknown,
    In(Option<String>),
    Out,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub known: Known,
    pub by_key: bool,
    pub verify: bool,
    pub account_id: Option<String>,
}

#[derive(Default)]
struct Login {
    /// Which sign-in this is: whatever an older one still has to say is not about it.
    run: u64,
    pid: Option<u32>,
    state: &'static str,
    message: String,
    since: Option<Instant>,
    link: bool,
    url: String,
    code: String,
    input: Option<ChildStdin>,
    pasted: bool,
    pasted_at: Option<Instant>,
    ended: Option<Instant>,
}

#[derive(Default)]
struct Entry {
    /// The question that is out: an answer to an older one (from before a sign-out, say) is not taken.
    probe: u64,
    /// The service refused this sign-in in a turn. The tool goes on calling it signed in: it only looks at its disk.
    refused: bool,
    known: Known,
    by_key: bool,
    verify: bool,
    account_id: Option<String>,
    asked: Option<Instant>,
    asking: bool,
    again: bool,
    login: Login,
}

static STATE: Mutex<Option<HashMap<&'static str, Entry>>> = Mutex::new(None);

fn next_run() -> u64 {
    static RUN: AtomicU64 = AtomicU64::new(1);
    RUN.fetch_add(1, Ordering::SeqCst)
}

fn with<R>(ai: &str, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
    let key = valid(ai)?;
    let mut g = lock(&STATE);
    Some(f(g.get_or_insert_with(HashMap::new).entry(key).or_default()))
}

pub fn offered(id: &str) -> bool {
    if let Some((ai, name)) = extra(id) {
        return accounts::offered(ai) && accounts::folder_of(ai, name).is_some();
    }
    AIS.contains(&id)
}

pub fn second_ready(id: &str) -> bool {
    with(id, |e| matches!(e.known, Known::In(_)) && !e.by_key).unwrap_or(false) && !same_as_first(id)
}

pub fn who(id: &str) -> Option<String> {
    with(id, |e| if let Known::In(Some(w)) = &e.known { Some(w.trim().to_string()) } else { None }).flatten().nonempty()
}

pub fn same_as_first(id: &str) -> bool {
    let Some((ai, name)) = extra(id) else { return false };
    let identity = |id: &str| with(id, |e| entry_identity(e)).unwrap_or_default();
    let mine = identity(id);
    if mine.0.is_none() && mine.1.is_none() { return false; }
    let earlier: Vec<String> = accounts::list(ai).into_iter().take_while(|n| n != name).map(|n| accounts::id_of(ai, &n)).collect();
    same_identity(&identity(ai), &mine) || earlier.iter().any(|e| same_identity(&identity(e), &mine))
}

/// A turn failed because the service refused this sign-in. The next press starts a new one without asking twice.
pub fn turn_refused(id: &str) {
    with(id, |e| e.refused = true);
    check(id, true);
}

/// A turn went well: whatever was refused before, this sign-in works.
pub fn turn_went_well(id: &str) { with(id, |e| e.refused = false); }

pub fn known_out(id: &str) -> bool { with(id, |e| e.known == Known::Out).unwrap_or(false) }

pub fn forget(id: &str) {
    end_login(id);
    with(id, |e| *e = Entry::default());
}

fn plain(text: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    text.chars().filter(|c| !hidden(*c)).collect::<String>().trim().to_string()
}

fn account(name: &str) -> Option<String> {
    let shown = clamp_chars(&plain(name), 80);
    (!shown.is_empty()).then_some(shown)
}

pub fn parse_claude(stdout: &str) -> Answer {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else { return Answer::default() };
    let by_key = v.str("authMethod").is_some_and(|m| CLAUDE_KEY_METHODS.contains(&m));
    let known = match v["loggedIn"].as_bool() {
        Some(true) => Known::In(v.str("email").and_then(account)),
        Some(false) => Known::Out,
        None => Known::Unknown,
    };
    Answer { by_key: by_key && matches!(known, Known::In(_)), known, ..Default::default() }
}

pub fn parse_cursor(stdout: &str) -> Answer {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else { return Answer::default() };
    let known = match v["isAuthenticated"].as_bool() {
        Some(true) => Known::In(v["userInfo"].str("email").and_then(account)),
        Some(false) => Known::Out,
        None => Known::Unknown,
    };
    Answer { known, ..Default::default() }
}

pub fn parse_codex(said: &str) -> Answer {
    let lines: Vec<String> = said.lines().map(|l| plain(l).to_lowercase()).collect();
    let has = |start: &str| lines.iter().any(|l| l.starts_with(start));
    if has("not logged in") {
        Answer { known: Known::Out, ..Default::default() }
    } else if has("logged in using an api key") {
        Answer { known: Known::In(None), by_key: true, ..Default::default() }
    } else if has("logged in") {
        Answer { known: Known::In(None), ..Default::default() }
    } else {
        Answer::default()
    }
}

fn as_whom(mut a: Answer, who: Option<String>) -> Answer {
    if matches!(a.known, Known::In(None)) && who.is_some() { a.known = Known::In(who); }
    a
}

#[derive(Clone, Debug, Default, PartialEq)]
struct CodexAuthMeta {
    account_id: Option<String>,
    user_id: Option<String>,
    email: Option<String>,
    plan_type: Option<String>,
    workspace_name: Option<String>,
}

fn chatgpt_seat_id(user_id: Option<&str>, email: Option<&str>, workspace_id: Option<&str>) -> Option<String> {
    let ws = workspace_id.and_then(clean_id)?;
    let user = user_id.and_then(clean_id).or_else(|| email.and_then(clean_id))?;
    Some(format!("{user}|{ws}"))
}

fn clean_id(s: &str) -> Option<String> {
    let t = plain(s).to_lowercase();
    (!t.is_empty() && t.len() <= 128).then_some(t)
}

fn codex_plan_label(plan: &str) -> Option<&'static str> {
    match plain(plan).to_lowercase().as_str() {
        "free" => Some("Free"),
        "go" => Some("Go"),
        "plus" => Some("Plus"),
        "pro" | "prolite" | "promax" => Some("Pro"),
        "team" => Some("Team"),
        "business" | "self_serve_business_prolite" | "self_serve_business_usage_based" => Some("Business"),
        "enterprise" | "ent26" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" | "hc_consumption" | "law" | "finserv" => Some("Enterprise"),
        "edu" | "edu_plus" | "edu_pro" => Some("Edu"),
        "sci" | "sci_plus" => Some("Science"),
        _ => None,
    }
}

fn format_chatgpt_who(email: Option<&str>, plan: Option<&str>, workspace: Option<&str>) -> Option<String> {
    let email = email.map(plain).nonempty();
    let plan_label = plan.and_then(codex_plan_label);
    let ws = workspace.map(plain).filter(|s| !s.is_empty() && !(plan_label.is_some() && s.eq_ignore_ascii_case("personal")));
    let tag = match (ws, plan_label) {
        (Some(w), Some(p)) => if w.to_lowercase().contains(&p.to_lowercase()) { Some(w) } else { Some(format!("{w} · {p}")) },
        (Some(w), None) => Some(w),
        (None, Some(p)) => Some(p.to_string()),
        (None, None) => None,
    };
    match (email, tag) {
        (Some(e), Some(t)) => account(&format!("{e} ({t})")),
        (Some(e), None) => account(&e),
        (None, Some(t)) => account(&t),
        (None, None) => None,
    }
}

fn decode_jwt_payload(jwt: &str) -> Option<Value> {
    use base64::Engine;
    let payload = jwt.split('.').nth(1)?.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn is_personal_codex_plan(plan: &str) -> bool {
    matches!(plain(plan).to_lowercase().as_str(), "free" | "go" | "plus" | "pro" | "prolite" | "promax")
}

fn parse_codex_auth_json(v: &Value) -> CodexAuthMeta {
    let tokens = &v["tokens"];
    let mut meta = CodexAuthMeta {
        account_id: tokens.str("account_id").and_then(clean_id),
        ..Default::default()
    };
    for key in ["id_token", "access_token"] {
        let Some(claims) = tokens.str(key).and_then(decode_jwt_payload) else { continue };
        if meta.email.is_none() {
            meta.email = claims.str("email").map(plain).nonempty();
        }
        let auth = &claims["https://api.openai.com/auth"];
        if meta.account_id.is_none() {
            meta.account_id = auth.str("chatgpt_account_id").and_then(clean_id);
        }
        if meta.user_id.is_none() {
            meta.user_id = auth.str("chatgpt_user_id").and_then(clean_id);
        }
        if meta.plan_type.is_none() {
            meta.plan_type = auth.str("chatgpt_plan_type").map(plain).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"));
        }
        if meta.workspace_name.is_none()
            && meta.plan_type.as_deref().is_some_and(|p| !is_personal_codex_plan(p))
            && let Some(orgs) = auth["organizations"].as_array()
        {
            let picked = orgs.iter().find(|o| o["is_default"].as_bool() == Some(true)).or_else(|| (orgs.len() == 1).then(|| &orgs[0]));
            meta.workspace_name = picked.and_then(|o| o.str("title")).map(plain).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("personal"));
        }
    }
    meta
}

fn read_codex_auth_meta(dir: &Path) -> CodexAuthMeta {
    let file = dir.join("auth.json");
    let Ok(bytes) = fs::read(&file) else { return CodexAuthMeta::default() };
    serde_json::from_slice::<Value>(&bytes).map(|v| parse_codex_auth_json(&v)).unwrap_or_default()
}

fn parse_codex_account_with(result: &Value, meta: &CodexAuthMeta) -> Answer {
    let info = &result["account"];
    match info.str("type") {
        Some("chatgpt") => {
            let email = info.str("email").nonblank().or(meta.email.as_deref());
            let user_id = result.str("userId").nonblank().or(meta.user_id.as_deref());
            let plan = info.str("planType").filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("unknown")).or(meta.plan_type.as_deref());
            let workspace = info.str("workspaceName").nonblank().or(meta.workspace_name.as_deref());
            Answer {
                known: Known::In(format_chatgpt_who(email, plan, workspace)),
                account_id: chatgpt_seat_id(user_id, email, meta.account_id.as_deref()),
                ..Default::default()
            }
        }
        Some("apiKey") => Answer { known: Known::In(None), by_key: true, ..Default::default() },
        _ if result.get("account") == Some(&Value::Null) && result["requiresOpenaiAuth"] == true =>
            Answer { known: Known::Out, ..Default::default() },
        _ => Answer::default(),
    }
}

#[cfg(test)]
fn parse_codex_account(result: &Value) -> Answer {
    parse_codex_account_with(result, &CodexAuthMeta::default())
}

fn account_key_of(account_id: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in account_id.trim().to_lowercase().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub fn parse_agy(stdout: &str, stderr: &str, ok: bool) -> Answer {
    let known = if ok && stdout.lines().any(|l| l.split_once('\t').is_some_and(|(id, name)| !id.trim().is_empty() && !name.trim().is_empty())) {
        Known::In(None)
    } else if !ok && [stdout, stderr].iter().any(|s| s.to_lowercase().contains("please sign in")) {
        Known::Out
    } else {
        Known::Unknown
    };
    Answer { known, verify: asks_to_verify(stderr), ..Default::default() }
}

pub fn asks_to_verify(text: &str) -> bool {
    let t = text.to_lowercase();
    ["verify your account to continue", "not eligible for antigravity", "validation_required"].iter().any(|p| t.contains(p))
}

fn timer_known(e: &Entry) -> &Known { if e.verify { &Known::Unknown } else { &e.known } }

fn due(known: &Known, asked_ago: Option<Duration>, asking: bool, logging_in: bool) -> bool {
    !asking && !logging_in && asked_ago.is_none_or(|ago| ago >= if matches!(known, Known::In(_)) { AGAIN_SIGNED_IN } else { AGAIN_OTHERWISE })
}

pub fn check(ai: &str, now: bool) {
    let Some(ai) = valid(ai) else { return };
    let go = with(ai, |e| {
        if e.login.state == "waiting" { return None; }
        if now && e.asking {
            e.again = true;
            return None;
        }
        let go = now || due(timer_known(e), e.asked.map(|t| t.elapsed()), e.asking, e.login.state == "waiting");
        if go { e.asking = true; e.asked = Some(Instant::now()); e.probe = next_run(); }
        go.then_some(e.probe)
    });
    let Some(probe) = go.flatten() else { return };
    thread::spawn(move || {
        let mut forced = now;
        loop {
            let mut answer = ask(ai);
            // A freshly completed login may still be writing its credentials (a keychain takes its time).
            let confirming = |e: &mut Entry| e.login.state == "done" && !e.again && e.known == Known::Unknown;
            for wait in [800, 1500, 3000] {
                if !forced || answer.verify || matches!(answer.known, Known::In(_)) || with(ai, confirming) != Some(true) { break; }
                sleep(millis(wait));
                if with(ai, confirming) == Some(true) { answer = ask(ai); }
            }
            #[cfg(not(test))]
            let refresh_claude_models = ai == "claude" && matches!(&answer.known, Known::In(_));
            let again = with(ai, |e| e.probe == probe && take_answer_with(e, answer, forced));
            #[cfg(not(test))]
            save_boot_cache();
            #[cfg(not(test))]
            if refresh_claude_models { crate::claude_live::refresh_models_now(); }
            if again != Some(true) { break; }
            forced = true;
        }
    });
}

#[cfg(test)]
fn take_answer(e: &mut Entry, answer: Answer) -> bool { take_answer_with(e, answer, true) }

fn take_answer_with(e: &mut Entry, answer: Answer, forced: bool) -> bool {
    if e.login.state == "waiting" {
        e.asking = false;
        e.again = false;
        return false;
    }
    if mem::take(&mut e.again) {
        e.asked = Some(Instant::now());
        return true;
    }
    if !forced && matches!(e.known, Known::In(_)) && matches!(answer.known, Known::Unknown) && !answer.verify {
        e.asked = Instant::now().checked_sub(AGAIN_SIGNED_IN.saturating_sub(secs(30)));
        e.asking = false;
        return false;
    }
    // The tool ended its sign-in well, and yet nobody is signed in: that is no success, whatever it said.
    if e.login.state == "done" && e.known == Known::Unknown && answer.known == Known::Out {
        e.login.state = "failed";
        e.login.ended = Some(Instant::now());
        e.login.message = NOBODY.to_string();
    }
    if answer.known == Known::Out { e.refused = false; }
    e.known = answer.known;
    e.by_key = answer.by_key;
    e.verify = answer.verify;
    e.account_id = answer.account_id;
    e.asking = false;
    false
}

const NOBODY: &str = "it ended, but nobody is signed in";

#[cfg(not(test))]
#[derive(serde::Serialize, serde::Deserialize)]
struct BootCacheEntry {
    state: String,
    account: Option<String>,
    #[serde(default)]
    by_key: bool,
    #[serde(default)]
    verify: bool,
    #[serde(default)]
    account_id: Option<String>,
}

#[cfg(not(test))]
fn save_boot_cache() {
    let map = {
        let guard = lock(&STATE);
        let mut m = HashMap::<String, BootCacheEntry>::new();
        for (k, e) in guard.as_ref().into_iter().flatten() {
            let (state, account) = match &e.known {
                Known::In(who) => ("in".to_string(), who.clone()),
                Known::Out => ("out".to_string(), None),
                Known::Unknown => continue,
            };
            m.insert((*k).to_string(), BootCacheEntry { state, account, by_key: e.by_key, verify: e.verify, account_id: e.account_id.clone() });
        }
        m
    };
    if !map.is_empty() {
        let _ = crate::store_util::atomic_write_json_fast(&paths::work("signin-cache.json"), &map, true);
    }
}

#[cfg(not(test))]
fn hydrate_boot_cache() {
    let map: HashMap<String, BootCacheEntry> = crate::store_util::read_json_or_default(&paths::work("signin-cache.json"));
    for (k, entry) in map {
        let known = match entry.state.as_str() { "in" => Known::In(entry.account), "out" => Known::Out, _ => continue };
        with(&k, |e| if matches!(e.known, Known::Unknown) {
            e.known = known;
            e.by_key = entry.by_key;
            e.verify = entry.verify;
            e.account_id = entry.account_id.filter(|s| s.contains('|'));
        });
    }
}

pub fn run_limited(cmd: Command, limit: Duration) -> Option<(String, String, bool)> {
    run_fed(cmd, limit, None, "signin", &|| false)
}

static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn run_fed(mut cmd: Command, limit: Duration, input: Option<String>, what: &str, stop: &dyn Fn() -> bool) -> Option<(String, String, bool)> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let mut child = cmd.start().ok()?;
    let pid = child.id();
    procs::record(what, pid);
    lock(&RUNNING).push(pid);
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        thread::spawn(move || { let _ = Write::write_all(&mut pipe, text.as_bytes()); });
    }
    // Browser helpers can keep the CLI's output handles open after it exits.
    // Keep bytes as they arrive so finishing a probe never depends on a helper exiting.
    fn read(pipe: Option<impl Read + Send + 'static>) -> impl FnOnce(Instant) -> String {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let got = bytes.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            if let Some(mut p) = pipe {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = p.read(&mut chunk) {
                    if n == 0 { break; }
                    lock(&got).extend_from_slice(&chunk[..n]);
                    if Arc::strong_count(&got) == 1 { break; }
                }
            }
            let _ = tx.send(());
        });
        move |until| {
            let _ = rx.recv_timeout(until.saturating_duration_since(Instant::now()));
            String::from_utf8_lossy(&lock(&bytes)).into_owned()
        }
    }
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let until = Instant::now() + limit;
    let status = paths::wait_by(&mut child, until, stop);
    procs::forget(pid);
    lock(&RUNNING).retain(|p| *p != pid);
    let drain = until.min(Instant::now() + millis(300));
    status.map(|s| (out(drain), err(drain), s.success()))
}

#[cfg(test)]
#[derive(Default)]
pub struct StandIn {
    pub status: HashMap<&'static str, Answer>,
    pub login: Option<String>,
    pub rest: Option<Answer>,
    pub logout: Option<String>,
    pub agy_login: Option<bool>,
    pub missing: bool,
    pub slow: Duration,
}
#[cfg(test)]
pub static STAND_IN: Mutex<Option<StandIn>> = Mutex::new(None);
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

fn ask(ai: &str) -> Answer {
    #[cfg(test)]
    {
        let said = STAND_IN.lock().unwrap().as_ref().map(|s| (s.slow, s.status.get(ai).cloned().or_else(|| s.rest.clone()).unwrap_or_default()));
        let (slow, answer) = said.unwrap_or_default();
        sleep(slow);
        return answer;
    }
    #[allow(unreachable_code)]
    {
        let gemini = |account: Option<&str>| antigravity::ask_models(account).map(|(out, err, ok, who)| as_whom(parse_agy(&out, &err, ok), who)).unwrap_or_default();
        if ai == "gemini" { return gemini(None); }
        if !offered(ai) && !AIS.contains(&ai) { return Answer::default(); }
        if let Some(("gemini", name)) = extra(ai) { return gemini(Some(name)); }
        if let Some(("opencode", name)) = extra(ai) {
            let probe = |args: &[&str]| {
                let cmd = ai_tool_command(ai, args, "OpenCode account unavailable.").ok()?;
                let (out, _, ok) = run_limited(cmd, CHECK_WAIT)?;
                ok.then_some(out)
            };
            let Some(out) = probe(&["--standalone", "auth", "list"]) else { return Answer::default() };
            let signed = crate::opencode::parse_auth_list(&out).iter().any(|x| x.to_ascii_lowercase().contains("opencode"));
            if signed && let Some(models) = probe(&["--standalone", "models"]) {
                crate::opencode::cache_profile_models(name, &models);
            }
            return Answer { known: if signed { Known::In(None) } else { Known::Out }, ..Default::default() };
        }
        let codex_meta = if tool(ai) == "chatgpt" {
            let dir = match extra(ai) {
                Some((_, n)) => accounts::folder_of("chatgpt", n),
                None => Some(accounts::users_codex()),
            };
            dir.as_deref().map(read_codex_auth_meta).unwrap_or_default()
        } else {
            CodexAuthMeta::default()
        };
        if tool(ai) == "chatgpt"
            && let Some(Ok(reply)) = crate::limits::codex_account_request(extra(ai).map(|(_, n)| n), "account/read", json!({"refreshToken": false}), CHECK_WAIT)
        {
            let answer = parse_codex_account_with(&reply["result"], &codex_meta);
            if answer.known != Known::Unknown { return answer; }
        }
        let Some(exe) = paths::find_ai(tool(ai)) else { return Answer::default() };
        let mut cmd = Command::new(exe);
        cmd.args(match tool(ai) {
            "claude" => &["auth", "status", "--json"][..],
            "chatgpt" => &["login", "status"][..],
            _ => &["status", "--format", "json"][..],
        });
        if !tool_env(&mut cmd, ai) { return Answer::default(); }
        let Some((out, err, _)) = run_limited(cmd, CHECK_WAIT) else { return Answer::default() };
        match tool(ai) {
            "claude" => parse_claude(&out),
            "chatgpt" => {
                let mut a = parse_codex(&format!("{out}\n{err}"));
                if matches!(a.known, Known::In(None)) && !a.by_key {
                    a.known = Known::In(format_chatgpt_who(codex_meta.email.as_deref(), codex_meta.plan_type.as_deref(), codex_meta.workspace_name.as_deref()));
                    a.account_id = chatgpt_seat_id(codex_meta.user_id.as_deref(), codex_meta.email.as_deref(), codex_meta.account_id.as_deref());
                }
                a
            }
            _ => parse_cursor(&out),
        }
    }
}

fn tool_env(cmd: &mut Command, id: &str) -> bool {
    match tool(id) {
        "cursor" => crate::cursor::environment(cmd),
        ai => paths::child_env(cmd, ai),
    }
    if id == "gemini" && let Some(h) = antigravity::home_override() { cmd.env("HOME", h); }
    match extra(id) {
        Some((ai, name)) => accounts::env_of(cmd, ai, Some(name)),
        None => AIS.contains(&id),
    }
}

// A missing CLI is not a failed account check. Leave the first probe due so
// the next status poll picks up installs from Settings or the terminal.
fn poll_accounts(now: bool) {
    for ai in ids() {
        if paths::find_ai(tool(ai)).is_none() { continue; }
        check(ai, now);
    }
}

pub fn start() {
    #[cfg(not(test))]
    hydrate_boot_cache();
    // (not forced: a computer still busy starting up gives no answer, which must not undo who was signed in before)
    poll_accounts(false);
}

pub fn refresh() {
    poll_accounts(false);
}

#[derive(Debug, PartialEq)]
pub struct Failure {
    pub text: String,
    pub sign_in: bool,
}

fn failure_of(ai: &str, said: &str, by_key: bool, offered: bool) -> Failure {
    let as_said = |sign_in: bool| Failure { text: said.to_string(), sign_in };
    if tool(ai) == "opencode" && said == crate::opencode::SIGNED_OUT { return as_said(true); }
    if !offered { return as_said(false); }
    let low = said.trim().to_lowercase();
    match tool(ai) {
        "claude" if low.starts_with("not logged in") => Failure { text: if extra(ai).is_some() { signed_out_line(ai) } else { CLAUDE_SIGNED_OUT.to_string() }, sign_in: true },
        "claude" if low.contains("please run /login") => as_said(!by_key),
        "cursor" => as_said(said == crate::cursor::SIGNED_OUT),
        "chatgpt" if !by_key && (said == crate::codex::SIGNED_OUT || crate::codex::signed_out(said)) => Failure { text: signed_out_line(ai), sign_in: true },
        "gemini" if extra(ai).is_some() && said == antigravity::SIGNED_OUT => Failure { text: signed_out_line(ai), sign_in: true },
        "gemini" => as_said(said == antigravity::SIGNED_OUT),
        _ => as_said(false),
    }
}

fn signed_out_line(id: &str) -> String {
    format!("{} is not signed in. Sign in, then send your message again.", name(id))
}

pub fn failure(ai: &str, said: &str) -> Failure {
    failure_of(ai, said, with(ai, |e| e.by_key).unwrap_or(false), offered(ai))
}

fn acp_initialize() -> String {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}}}).to_string()
}

#[derive(Debug, PartialEq)]
enum Acp {
    Authenticate(String),
    Ended(Result),
    Other,
}

fn acp_line(line: &str) -> Acp {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return Acp::Other };
    if !v["method"].is_null() { return Acp::Other; }
    let failed = |v: &Value| clamp_chars(&v["error"]["data"].str("message").or(v["error"].str("message")).unwrap_or("agy gave no reason"), 200);
    match v["id"].as_i64() {
        Some(1) if v["error"].is_object() => Acp::Ended(Err(failed(&v))),
        Some(1) => {
            if v["result"]["authMethods"].as_array().is_some_and(|m| m.iter().any(|x| x["id"] == AGY_METHOD)) {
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

/// What went wrong, when a line of a tool says so: in its own words, without its colours, its "Error:" or its insides.
pub(crate) fn reason(line: &str) -> Option<String> {
    let plain = plain(&crate::opencode::strip_ansi(line));
    let low = plain.to_lowercase();
    let wrong = ["error", "fail", "denied", "expired", "invalid", "could not", "couldn't", "cannot", "unable", "not accepted", "wasn't accepted", "cancelled"].iter().any(|w| low.contains(w));
    if !wrong || low.contains("http://") || low.contains("https://") { return None; }
    if ["invalid_grant", "malformed auth code"].iter().any(|w| low.contains(w)) {
        return Some("That code was not accepted. It may be old, used already or cut short.".to_string());
    }
    if low.starts_with("at ") || low.contains("panicked at") || plain.starts_with(['{', '[', '<']) { return None; }
    let said = if low.starts_with("error:") { plain["error:".len()..].trim() } else { plain.as_str() };
    (!said.is_empty()).then(|| clamp_chars(said, 200))
}

/// Calls `each` with every line of `pipe`: ended by a line end or written over by a spinner, or left standing for a
/// moment as a prompt does. A byte that is no text does not end the reading (`lines()` stopped there, and the tool
/// with it, at its next word).
pub(crate) fn each_line(mut pipe: impl Read + Send + 'static, mut each: impl FnMut(&str)) {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = pipe.read(&mut chunk) {
            if n == 0 || tx.send(chunk[..n].to_vec()).is_err() { break; }
        }
    });
    let (mut held, mut said) = (Vec::<u8>::new(), 0);
    loop {
        match rx.recv_timeout(if held.len() > said { millis(250) } else { secs(3600) }) {
            Ok(more) => {
                held.extend(more);
                while let Some(end) = held.iter().position(|b| matches!(b, b'\n' | b'\r')) {
                    let line: Vec<u8> = held.drain(..=end).collect();
                    each(&String::from_utf8_lossy(&line[..end]));
                    said = 0;
                }
                if held.len() > 64 * 1024 { held.clear(); said = 0; }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => if held.len() > said { each(&String::from_utf8_lossy(&held)); said = held.len(); },
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if held.len() > said { each(&String::from_utf8_lossy(&held)); }
                return;
            }
        }
    }
}

fn link_way(ai: &str, elsewhere: bool) -> bool { elsewhere || crate::remote_host::headless() || matches!(tool(ai), "chatgpt" | "opencode") }
fn pastes(ai: &str) -> bool { matches!(tool(ai), "claude" | "gemini") }
/// ChatGPT's code is good for a quarter of an hour, so its sign-in waits as long.
fn login_wait(ai: &str) -> Duration { if tool(ai) == "chatgpt" { secs(15 * 60) } else { LOGIN_WAIT } }

/// Whether `exe` (`agy`) supports direct `agy login` / `agy login --no-browser` (agy 1.6+),
/// which opens Google OAuth directly instead of `agy acp`'s embedded `http://127.0.0.1:<port>/onboarding` Hub SPA.
/// Cached per `(exe_path, mtime)` on definitive probe outcomes so transient timeouts don't poison the cache.
#[cfg_attr(all(test, not(unix)), allow(dead_code))]
fn agy_supports_login_for(exe: &Path) -> bool {
    static CACHE: Mutex<Option<(PathBuf, Option<SystemTime>, bool)>> = Mutex::new(None);
    let mtime = fs::metadata(exe).and_then(|m| m.modified()).ok();
    {
        let g = lock(&CACHE);
        if let Some((p, mt, ok)) = g.as_ref()
            && p == exe
            && *mt == mtime
        {
            return *ok;
        }
    }
    let mut cmd = Command::new(exe);
    cmd.args(["login", "--help"]);
    paths::child_env(&mut cmd, "gemini");
    match run_limited(cmd, secs(5)) {
        Some((out, err, success)) => {
            let ok = success && (out.contains("--no-browser") || err.contains("--no-browser"));
            *lock(&CACHE) = Some((exe.to_path_buf(), mtime, ok));
            ok
        }
        None => false,
    }
}

fn agy_supports_login() -> bool {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().and_then(|s| s.agy_login).unwrap_or(true);
    #[cfg(not(test))]
    paths::find_antigravity().is_some_and(|exe| agy_supports_login_for(&exe))
}

fn login_args_with(ai: &str, link: bool, agy_login: bool) -> &'static [&'static str] {
    match (tool(ai), link) {
        ("claude", _) => &["auth", "login"],
        ("cursor", _) => &["login"],
        ("chatgpt", _) => &["login", "--device-auth"],
        ("opencode", _) => &["--standalone", "auth", "login", "opencode", "--method", "device"],
        (_, true) if agy_login => &["login", "--no-browser"],
        (_, false) if agy_login => &["login"],
        (_, true) => &["acp", "--login"],
        _ => &["acp"],
    }
}

#[cfg(test)]
fn login_args(ai: &str, link: bool) -> &'static [&'static str] {
    login_args_with(ai, link, true)
}

#[cfg(unix)]
const STAND_INS: [&str; 3] = ["open", "xdg-open", "browser"];
#[cfg(unix)]
const STAND_IN_SCRIPT: &str = "#!/bin/sh\n# Fridae: a sign-in's page opens on the computer the user is at, not here\nexit 0\n";

#[cfg(unix)]
fn no_browser(cmd: &mut Command) {
    let Some(dir) = stand_in_dir(&paths::work("no-browser")) else { return };
    let path = cmd.get_envs().find(|(k, _)| *k == "PATH").and_then(|(_, v)| v.map(|v| v.to_os_string())).or_else(|| env::var_os("PATH")).unwrap_or_default();
    let mut all = vec![dir.clone()];
    all.extend(env::split_paths(&path));
    if let Ok(joined) = env::join_paths(all) { cmd.env("PATH", joined); }
    cmd.env("BROWSER", dir.join("browser")).env("NO_OPEN_BROWSER", "1");
}
#[cfg(not(unix))]
fn no_browser(_cmd: &mut Command) {}

#[cfg(unix)]
fn stand_in_dir(dir: &Path) -> Option<PathBuf> {
    if fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir()) { let _ = fs::remove_file(dir); }
    let _ = fs::create_dir_all(dir);
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) { return None; }
    paths::set_mode(dir, 0o700);
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        if STAND_INS.iter().any(|s| name == *s) { continue; }
        let p = entry.path();
        let _ = if entry.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
    }
    STAND_INS.iter().all(|name| put_stand_in(&dir.join(name))).then(|| dir.to_path_buf())
}

#[cfg(unix)]
fn put_stand_in(file: &Path) -> bool {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let ours = |file: &Path| {
        fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o777 == 0o755)
            && fs::read_to_string(file).is_ok_and(|t| t == STAND_IN_SCRIPT)
    };
    if ours(file) { return true; }
    let tmp = file.with_file_name(format!(".{}.{}.tmp", file.file_name().unwrap_or_default().to_string_lossy(), paths::random_hex(1)));
    let made = fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(&tmp).and_then(|mut f| {
        Write::write_all(&mut f, STAND_IN_SCRIPT.as_bytes())?;
        f.set_permissions(fs::Permissions::from_mode(0o755))
    });
    if made.is_err() || fs::rename(&tmp, file).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    ours(file)
}

#[allow(dead_code)]
fn ai_tool_command(ai: &str, args: &[&str], env_err: &str) -> Result<Command> {
    let exe = paths::find_ai(tool(ai)).ok_or_else(|| format!("{} is not installed.", agents::ai_label(tool(ai))))?;
    let mut cmd = Command::new(exe);
    cmd.args(args);
    if !tool_env(&mut cmd, ai) { return Err(env_err.to_string()); }
    Ok(cmd)
}

fn login_command(ai: &str, link: bool, agy_login: bool) -> Result<Command> {
    #[cfg(test)]
    return match STAND_IN.lock().unwrap().as_ref().and_then(|s| s.login.clone()) {
        Some(script) => {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c")
                .arg(script)
                .env("FRIDAE_SIGNIN_AI", ai)
                .env("FRIDAE_SIGNIN_WAY", if link { "link" } else { "browser" })
                .env("FRIDAE_SIGNIN_ARGS", login_args_with(ai, link, agy_login).join(" "));
            Ok(cmd)
        }
        None => Err("Tests start no sign-in.".to_string()),
    };
    #[cfg(not(test))]
    {
        let mut cmd = ai_tool_command(ai, login_args_with(ai, link, agy_login), "Fridae cannot use this account's folder as it is. Remove it in Setup and add it again.")?;
        if link { no_browser(&mut cmd); }
        Ok(cmd)
    }
}

pub fn sign_in_link(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let ok_host = !host.contains(['@', ':']) && SIGN_IN_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    ok_host && url.len() <= 4096 && url.chars().all(|c| c.is_ascii_graphic())
}

pub fn open_link(url: &str) -> bool { sign_in_link(url) && paths::open_that(url).is_ok() }

fn link_line(ai: &str, line: &str) -> (Option<String>, Option<String>) {
    if tool(ai) == "opencode" { return crate::opencode::login_line(line); }
    let line = crate::opencode::strip_ansi(line);
    let url = line.split_whitespace().map(|w| w.trim_end_matches(['.', ',', ')', '"', '\''])).find(|w| sign_in_link(w)).owned();
    let word = line.trim();
    let code_like = (7..=24).contains(&word.len()) && word.contains('-') && !word.starts_with('-') && !word.ends_with('-')
        && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-');
    (url, (tool(ai) == "chatgpt" && code_like).then(|| word.to_string()))
}

fn note_line(ai: &str, run: u64, line: &str) {
    let ((url, code), wrong) = (link_line(ai, line), reason(line));
    if url.is_none() && code.is_none() && wrong.is_none() { return; }
    with(ai, |e| {
        if e.login.run != run || e.login.state != "waiting" { return; }
        if let Some(u) = url.filter(|_| e.login.url.is_empty()) { e.login.url = u; }
        if let Some(c) = code { e.login.code = c; }
        // it said no to what was pasted and still waits: the box is there again, with why
        if let Some(why) = wrong.filter(|_| e.login.pasted) {
            e.login.pasted = false;
            e.login.message = why;
        }
    });
}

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

pub fn login_paste(ai: &str, text: &str) -> Value {
    let Some(ai) = valid(ai) else { return err_json("Fridae cannot start that sign-in here.") };
    let line = match clean_paste(text) { Ok(l) => l, Err(why) => return err_json(why) };
    let sent = with(ai, |e| {
        let Some(input) = e.login.input.as_mut().filter(|_| e.login.state == "waiting") else { return false };
        let ok = writeln!(input, "{line}").and_then(|_| input.flush()).is_ok();
        if ok {
            e.login.pasted = true;
            e.login.pasted_at = Some(Instant::now());
            e.login.message.clear();
        }
        ok
    });
    if sent != Some(true) {
        return err_json("This sign-in is not waiting for a code any more. Start it again.");
    }
    login_state(ai)
}

fn confirm_line(ai: &str, known: &Known) -> String {
    let (name, also) = (name(ai), if extra(ai).is_some() { "" } else { ", also outside Fridae" });
    match known {
        Known::In(Some(who)) => format!("{name} says it is signed in as {who}. Signing in again replaces that sign-in{also}. Press again to go on."),
        Known::In(None) => format!("{name} says it is signed in. Signing in again replaces that sign-in{also}. Press again to go on."),
        _ => format!("Fridae could not tell whether {name} is signed in. Signing in replaces a sign-in that is there{also}. Press again to go on."),
    }
}

pub fn add_account(ai: &str, elsewhere: bool) -> Value {
    match accounts::add(ai) {
        Ok(name) => {
            let id = accounts::id_of(ai, &name);
            let mut answer = login_start(&id, false, elsewhere);
            answer["id"] = json!(id);
            answer
        }
        Err(why) => err_json(why),
    }
}

fn missing(ai: &str) -> bool {
    #[cfg(test)]
    return STAND_IN.lock().unwrap().as_ref().is_some_and(|s| s.missing) && !ai.is_empty();
    // (where it was found is remembered a while: an update or a removal since then leaves a path to nothing)
    #[cfg(not(test))]
    paths::find_ai(tool(ai)).is_none_or(|exe| !exe.exists())
}

/// Waits, a moment, for the page (and the code) of a sign-in that gives one, so the press answers with it.
fn wait_for_link(ai: &str, run: u64) {
    let (until, wants_code) = (Instant::now() + LINK_WAIT, matches!(tool(ai), "chatgpt" | "opencode"));
    while Instant::now() < until
        && with(ai, |e| e.login.run == run && e.login.state == "waiting" && (e.login.url.is_empty() || (wants_code && e.login.code.is_empty()))) == Some(true)
    {
        sleep(millis(50));
    }
}

/// The tool's sign-in, started. One that was updated a moment ago is looked for again: the program that was found
/// before can be gone, or still being written.
fn start_tool(ai: &str, link: bool, agy_login: bool, takes_input: bool) -> Result<Child> {
    let label = agents::ai_label(tool(ai));
    let mut tries = 0;
    loop {
        let mut cmd = login_command(ai, link, agy_login)?;
        cmd.stdin(if takes_input { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        paths::quiet(&mut cmd);
        paths::own_group(&mut cmd);
        match cmd.start() {
            Ok(child) => return Ok(child),
            Err(err) if tries < 3 && matches!(err.kind(), io::ErrorKind::NotFound | io::ErrorKind::ExecutableFileBusy | io::ErrorKind::PermissionDenied) => {
                tries += 1;
                paths::clear_which_cache();
                sleep(millis(400));
            }
            Err(_) => bail!("{label}'s program did not start. Install {label} again, then sign in."),
        }
    }
}

pub fn login_start(ai: &str, sure: bool, elsewhere: bool) -> Value {
    let Some(ai) = valid(ai).filter(|a| offered(a)) else { return err_json("Fridae cannot start that sign-in here.") };
    if missing(ai) {
        paths::clear_which_cache();
        if missing(ai) { return err_json(format!("{} is not installed on this computer. Install it first.", agents::ai_label(tool(ai)))); }
    }
    match with(ai, |e| (e.login.state == "waiting").then(|| (e.login.run, e.login.link, e.login.since.map(|t| t.elapsed()).unwrap_or_default()))).flatten() {
        // the same click twice, or a click here and one on the phone: one sign-in, and both get its page
        Some((run, link, age)) if age < SAME_CLICK => {
            if link { wait_for_link(ai, run); }
            return login_state(ai);
        }
        Some(_) => end_login(ai),
        None => {}
    }
    // (one the service has refused is no sign-in to lose)
    if !sure && with(ai, |e| e.refused) != Some(true) {
        let answer = ask(ai);
        let known = answer.known.clone();
        let was_out = with(ai, |e| {
            let was_out = e.known == Known::Out;
            if known != Known::Unknown || !matches!(e.known, Known::In(_)) {
                (e.known, e.by_key, e.account_id) = (answer.known, answer.by_key, answer.account_id);
            }
            e.asked = Some(Instant::now());
            was_out
        }) == Some(true);
        // No answer is no reason to ask twice about an account of the app's own, or one just known to be signed out.
        let free = known == Known::Out || (known == Known::Unknown && (was_out || extra(ai).is_some()));
        if !free {
            let mut v = login_state(ai);
            v["ok"] = json!(false);
            v["confirm"] = json!(true);
            v["error"] = json!(confirm_line(ai, &known));
            return v;
        }
    }
    let link = link_way(ai, elsewhere);
    let use_agy_login = tool(ai) == "gemini" && agy_supports_login();
    let acp = tool(ai) == "gemini" && !link && !use_agy_login;
    // Claude Code listens for its page and reads a code at once: where no browser opened, its link still works.
    let takes_code = (link && pastes(ai)) || tool(ai) == "claude";
    let run = next_run();
    // The place is taken first and the program started after, so the status never waits for a program to start.
    let taken = with(ai, |e| {
        if e.login.state == "waiting" { return Err((e.login.run, e.login.link)); }
        let before = e.known.clone();
        e.login = Login { run, state: "waiting", since: Some(Instant::now()), link, ..Default::default() };
        Ok(before)
    });
    let before = match taken {
        Some(Ok(before)) => before,
        Some(Err((other, others_link))) => {
            if others_link { wait_for_link(ai, other); }
            return login_state(ai);
        }
        None => return err_json("Fridae cannot start that sign-in here."),
    };
    let mut child = match start_tool(ai, link, use_agy_login, acp || takes_code) {
        Ok(c) => c,
        Err(why) => {
            with(ai, |e| if e.login.run == run { e.login = Login::default(); });
            return err_json(why);
        }
    };
    let pid = child.id();
    procs::record("signin", pid);
    let mut input = if acp { None } else { child.stdin.take() };
    let still_wanted = with(ai, |e| {
        let mine = e.login.run == run && e.login.state == "waiting";
        if mine { (e.login.pid, e.login.input) = (Some(pid), input.take()); }
        mine
    }) == Some(true);
    // cancelled while it was starting
    if !still_wanted { paths::end_trees(&[pid]); }
    // The last reason a pipe of the tool gave, once it closes.
    let last_reason = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        if let Some(pipe) = pipe {
            thread::spawn(move || {
                let mut last = String::new();
                each_line(pipe, |line| {
                    note_line(ai, run, line);
                    if let Some(r) = reason(line) { last = r; }
                });
                let _ = tx.send(last);
            });
        }
        rx
    };
    let said_rx = last_reason(child.stderr.take().map(|p| Box::new(p) as _));
    thread::spawn(move || watch_login(ai, run, before == Known::Out));
    let (mut stdin, mut stdout) = (child.stdin.take(), child.stdout.take());
    // Only the Gemini ACP exchange requires stdin and stdout to drive completion.
    let out_rx = last_reason(if acp { None } else { stdout.take().map(|p| Box::new(p) as _) });
    thread::spawn(move || {
        let mut answered = None;
        if acp && let Some(input) = stdin.as_mut() { let _ = writeln!(input, "{}", acp_initialize()); let _ = input.flush(); }
        for line in stdout.map(BufReader::new).into_iter().flat_map(|r| r.lines()).map_while(Result::ok) {
            match acp_line(&line) {
                Acp::Authenticate(req) => if let Some(input) = stdin.as_mut() { let _ = writeln!(input, "{req}"); let _ = input.flush(); }
                Acp::Ended(how) => { answered = Some(how); break; }
                Acp::Other => {}
            }
        }
        drop(stdin);
        if acp { paths::end_trees(&[pid]); }
        let exited = child.wait().is_ok_and(|s| s.success());
        procs::forget(pid);
        let last = if acp { String::new() } else { out_rx.recv_timeout(millis(300)).unwrap_or_default() };
        let on_err = said_rx.recv_timeout(millis(500)).unwrap_or_default();
        let (ok, why) = match (acp, answered) {
            (true, Some(Ok(()))) => (true, String::new()),
            (true, Some(Err(why))) => (false, why),
            (true, None) => (false, String::new()),
            _ => (exited, if last.is_empty() { on_err } else { last }),
        };
        login_ended(ai, run, ok, why);
    });
    if link { wait_for_link(ai, run); }
    login_state(ai)
}

/// The end of sign-in `run`, told once: by its tool ending, or by whoever ended the tool.
fn login_ended(ai: &'static str, run: u64, ok: bool, why: String) {
    let pid = with(ai, |e| {
        if e.login.run != run || e.login.state != "waiting" { return None; }
        let pid = e.login.pid.take();
        e.login = Login { run, state: if ok { "done" } else { "failed" }, message: if ok { String::new() } else { why }, ended: Some(Instant::now()), ..Default::default() };
        if ok { e.refused = false; }
        e.known = Known::Unknown;
        e.asked = None;
        Some(pid)
    }).flatten();
    let Some(pid) = pid else { return };
    if let Some(pid) = pid { paths::end_trees(&[pid]); }
    if ok {
        // what a chat kept open still holds the old sign-in, or none: its next message starts afresh
        #[cfg(not(test))]
        agents::signed_in_again(tool(ai), extra(ai).map(|(_, name)| name));
        if let Some(("opencode", name)) = extra(ai)
            && let Some(dir) = accounts::folder_of("opencode", name) {
            crate::opencode::forget_profile(&dir);
        }
    }
    check(ai, true);
    // (a test asks no real program)
    if ok && !cfg!(test) {
        match tool(ai) {
            "chatgpt" => crate::codex::load_models(),
            "cursor" => crate::cursor::load_models(),
            _ => {}
        }
        crate::limits::wake_watch();
    }
}

/// What is due for a sign-in that waits: nothing, its end (and why), or the box for its code again.
#[derive(Debug, PartialEq)]
enum Due { Nothing, End(String), Box }

fn login_due(ai: &str, l: &Login) -> Due {
    let (since, limit) = (l.since.map(|t| t.elapsed()).unwrap_or_default(), login_wait(ai));
    if since >= limit {
        Due::End(format!("nobody finished it within {} minutes", limit.as_secs() / 60))
    } else if l.link && l.url.is_empty() && since >= LINK_GIVE_UP {
        Due::End(format!("{} did not give its sign-in page", agents::ai_label(tool(ai))))
    } else if l.pasted && l.pasted_at.is_some_and(|t| t.elapsed() >= PASTE_WAIT) {
        Due::Box
    } else {
        Due::Nothing
    }
}

/// Looks after a waiting sign-in, so none waits for ever. `was_out`: nobody was signed in when it began, so a tool
/// that says someone is (twice, as it may still be writing) has finished, whether or not its sign-in ever ends.
fn watch_login(ai: &'static str, run: u64, was_out: bool) {
    // (agy's status reaches for Google and only one runs at a time, so it is not asked meanwhile)
    let (ask_too, mut asked, mut seen) = (was_out && tool(ai) != "gemini", Instant::now(), false);
    loop {
        sleep(LOOK);
        let due = with(ai, |e| (e.login.run == run && e.login.state == "waiting").then(|| {
            let due = login_due(ai, &e.login);
            if due == Due::Box {
                e.login.pasted = false;
                e.login.message = "Nothing came of that code yet. Paste it again, or cancel and start again.".to_string();
            }
            due
        })).flatten();
        match due {
            None => return,
            Some(Due::End(why)) => return login_ended(ai, run, false, why),
            Some(_) => {}
        }
        if ask_too && asked.elapsed() >= ASK_MEANWHILE {
            let now_in = matches!(ask(ai).known, Known::In(_));
            if now_in && seen { return login_ended(ai, run, true, String::new()); }
            (seen, asked) = (now_in, Instant::now());
        }
    }
}

/// Ends a sign-in, with all the page showed of it. Its place is free at once: ending the program can take seconds, and
/// a new sign-in may have begun by then, which nothing here touches.
fn end_login(ai: &str) {
    let pid = with(ai, |e| {
        let pid = e.login.pid.take();
        e.login = Login::default();
        pid
    }).flatten();
    if let Some(pid) = pid {
        paths::end_trees(&[pid]);
        // Cancel means gone: on macOS the group check in `end_trees` can report the group gone a moment before the
        // child is reaped, and a caller checking right after (the window, and the tests) must see it gone.
        let _ = paths::leader_exited(pid, paths::STOP_GRACE);
        procs::forget(pid);
    }
}

fn logout_args(ai: &str) -> Option<&'static [&'static str]> {
    match ai {
        "claude" => Some(&["auth", "logout"]),
        "cursor" | "chatgpt" => Some(&["logout"]),
        _ => None,
    }
}

fn signs_out(ai: &str) -> bool { logout_args(ai).is_some() }

fn logout_command(ai: &str, args: &[&str]) -> Result<Command> {
    #[cfg(test)]
    return match STAND_IN.lock().unwrap().as_ref().and_then(|s| s.logout.clone()) {
        Some(script) => {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c").arg(script).env("FRIDAE_SIGNOUT_AI", ai).env("FRIDAE_SIGNOUT_ARGS", args.join(" "));
            Ok(cmd)
        }
        None => Err("Tests run no sign-out.".to_string()),
    };
    #[cfg(not(test))]
    ai_tool_command(ai, args, "Fridae cannot run this AI's sign-out here.")
}

pub fn logout(ai: &str) -> Value {
    let Some(ai) = valid(ai).filter(|a| AIS.contains(a)) else {
        return err_json("Only an AI's own account signs out here. An added account is removed instead.");
    };
    let Some(args) = logout_args(ai) else {
        return err_json(format!("{} has no sign-out of its own. Sign out in its own app.", agents::ai_label(tool(ai))));
    };
    end_login(ai);
    let ran = logout_command(ai, args).map(|cmd| run_limited(cmd, CHECK_WAIT));
    with(ai, |e| *e = Entry::default());
    check(ai, true);
    match ran {
        Err(why) => err_json(why),
        Ok(None) => err_json("The sign-out did not finish. Try again."),
        Ok(Some((_, _, true))) => json!({"ok": true}),
        Ok(Some((out, err, false))) => {
            let last = err.lines().chain(out.lines()).map(plain).nonblank().last();
            err_json(last.map(|l| l.trim().to_string()).unwrap_or_else(|| "The sign-out did not work.".to_string()))
        }
    }
}

pub fn login_cancel(ai: &str) {
    end_login(ai);
    check(ai, true);
}

pub fn shut_down() {
    for ai in ids() { end_login(ai); }
    let running = lock(&RUNNING).clone();
    if !running.is_empty() && !cfg!(test) { paths::end_trees(&running); }
}

fn state_of(e: &Entry, offered: bool, kept_key: bool) -> Value {
    let (state, who) = match &e.known {
        Known::In(who) => ("in", who.clone()),
        Known::Out => ("out", None),
        Known::Unknown => ("unknown", None),
    };
    let checked = e.asked.is_some() && !e.asking;
    // one that failed over a sign-in that still works is said for a while, not for ever
    let past = e.login.state == "failed" && matches!(e.known, Known::In(_)) && !e.refused && e.login.ended.is_none_or(|t| t.elapsed() >= FAILED_SHOWN);
    let mut login = if past { json!({"state": "", "message": ""}) } else { json!({"state": e.login.state, "message": e.login.message}) };
    if e.login.link && e.login.state == "waiting" {
        login["link"] = json!(true);
        login["url"] = json!(e.login.url);
        login["code"] = json!(e.login.code);
        login["paste"] = json!(e.login.input.is_some());
        login["pasted"] = json!(e.login.pasted);
    } else if e.login.state == "waiting" && !e.login.url.is_empty() {
        login["url"] = json!(e.login.url);
        login["paste"] = json!(e.login.input.is_some());
        login["pasted"] = json!(e.login.pasted);
    }
    let mut out = json!({"offered": offered, "state": state, "who": who, "kept_key": kept_key, "verify": e.verify, "checked": checked, "login": login});
    if e.refused && !e.by_key && matches!(e.known, Known::In(_)) { out["expired"] = json!(true); }
    if matches!(e.known, Known::In(_))
        && let Some(aid) = e.account_id.as_deref().nonblank()
    {
        out["account_key"] = json!(account_key_of(aid));
    }
    out
}

fn kept_key(ai: &str) -> bool {
    offered(ai) && !paths::env_keys_on() && !paths::env_keys_present(tool(ai)).is_empty()
}

pub fn login_state(ai: &str) -> Value {
    let mut v = state_for(ai);
    v["ok"] = json!(true);
    v
}

fn state_for(ai: &str) -> Value {
    let is_extra = extra(ai).is_some();
    let mut v = with(ai, |e| {
        let mut v = state_of(e, offered(ai), kept_key(ai));
        if is_extra {
            v["by_key"] = json!(e.by_key && matches!(e.known, Known::In(_)));
        } else {
            v["sign_out"] = json!(signs_out(ai));
        }
        v
    }).unwrap_or_else(|| json!({"offered": false}));
    if is_extra { v["same"] = json!(same_as_first(ai)); }
    v
}

/// Who is signed in: the name the tool shows, and the account's own id where it tells one.
type Identity = (Option<String>, Option<String>);

fn entry_identity(e: &Entry) -> Identity {
    let who = if let Known::In(Some(w)) = &e.known { Some(w) } else { None };
    let plain = |s: Option<&String>| s.map(|s| s.trim().to_lowercase()).nonempty();
    (plain(who), plain(e.account_id.as_ref()))
}

fn same_identity(a: &Identity, b: &Identity) -> bool {
    match (&a.1, &b.1) {
        (Some(id_a), Some(id_b)) => id_a == id_b,
        _ => matches!((&a.0, &b.0), (Some(wa), Some(wb)) if wa == wb),
    }
}

pub fn state() -> Value {
    let env_on = paths::env_keys_on();
    let has_env_key = [
        !env_on && !paths::env_keys_present("claude").is_empty(),
        !env_on && !paths::env_keys_present("cursor").is_empty(),
        !env_on && !paths::env_keys_present("gemini").is_empty(),
        !env_on && !paths::env_keys_present("chatgpt").is_empty(),
    ];
    let key_for = |t: &str| match t {
        "claude" => has_env_key[0],
        "cursor" => has_env_key[1],
        "gemini" => has_env_key[2],
        "chatgpt" => has_env_key[3],
        _ => !env_on && !paths::env_keys_present(t).is_empty(),
    };
    let all_accounts = accounts::all_lists();
    let extra_ids: Vec<(usize, String, &'static str)> = accounts::AIS
        .iter()
        .enumerate()
        .flat_map(|(ai_idx, ai)| {
            all_accounts[ai_idx].iter().filter_map(move |name| {
                let id_str = accounts::id_of(ai, name);
                valid(&id_str).map(|k| (ai_idx, name.clone(), k))
            })
        })
        .collect();
    let ai_offered: [bool; 5] = std::array::from_fn(|i| accounts::offered(accounts::AIS[i]));

    let mut g = lock(&STATE);
    let map = g.get_or_insert_with(HashMap::new);
    let mut out = Map::with_capacity(AIS.len() + extra_ids.len());

    for ai in AIS {
        let e = map.entry(ai).or_default();
        let mut v = state_of(e, true, key_for(ai));
        v["sign_out"] = json!(signs_out(ai));
        out.insert(ai.to_string(), v);
    }

    for (ai_idx, name, key) in extra_ids {
        let ai = accounts::AIS[ai_idx];
        let is_offered = ai_offered[ai_idx];
        let mut v = {
            let e = map.entry(key).or_default();
            let mut v = state_of(e, is_offered, is_offered && key_for(ai));
            v["by_key"] = json!(e.by_key && matches!(e.known, Known::In(_)));
            v
        };
        let mine = map.get(key).map(entry_identity).unwrap_or_default();
        let same = if mine.0.is_none() && mine.1.is_none() {
            false
        } else {
            let first = map.get(ai).map(entry_identity).unwrap_or_default();
            same_identity(&first, &mine)
                || all_accounts[ai_idx]
                    .iter()
                    .take_while(|n| n.as_str() != name.as_str())
                    .any(|prev| {
                        let pid = accounts::id_of(ai, prev);
                        map.get(pid.as_str()).is_some_and(|pe| same_identity(&entry_identity(pe), &mine))
                    })
        };
        v["same"] = json!(same);
        out.insert(key.to_string(), v);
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
        assert_eq!(parse_claude(CLAUDE_IN), Answer { known: Known::In(Some("someone@example.com".into())), ..Default::default() });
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
            assert_eq!(parse_claude(&json!({"loggedIn": true, "authMethod": method}).to_string()), Answer { known: Known::In(None), by_key: true, ..Default::default() }, "{method}");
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
        assert!(take_answer(&mut e, Answer { known: Known::Out, ..Default::default() }), "the old answer is dropped and the tool asked once more");
        assert_eq!((e.known.clone(), e.asking, e.again), (Known::Unknown, true, false));
        assert!(!take_answer(&mut e, Answer { known: Known::In(None), by_key: true, ..Default::default() }));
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
        // OpenCode has its own sign-in and its own lines.
        assert_eq!(failure_of("opencode", "Not logged in", false, false), as_said("Not logged in", false));
        assert_eq!(failure_of("claude", "Not logged in \u{b7} Please run /login", false, false), as_said("Not logged in \u{b7} Please run /login", false));
        {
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
        assert_eq!(reason("  Error: the sign-in was denied\u{202e}  ").as_deref(), Some("the sign-in was denied"));
        assert_eq!(reason("Login failed. Try again at https://cursor.com/login?x=1"), None);
        assert_eq!(reason("   "), None);
    }

    #[cfg(unix)]
    #[test]
    fn status_does_not_wait_for_a_helper_that_inherited_the_pipe() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "sleep 3 & echo signed"]);
        let start = Instant::now();
        let (out, _, ok) = run_limited(cmd, Duration::from_secs(1)).unwrap();
        assert!(ok && out.trim() == "signed");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_probe_started_before_login_cannot_change_the_account_during_login() {
        let mut e = Entry { known: Known::Out, asking: true, login: Login { state: "waiting", ..Default::default() }, ..Default::default() };
        assert!(!take_answer(&mut e, Answer { known: Known::In(None), ..Default::default() }));
        assert_eq!(e.known, Known::Out);
        assert!(!e.asking);
        assert_eq!(parse_agy("Please sign in", "", false).known, Known::Out);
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
        assert!(AIS.into_iter().all(offered) && !offered("opencode"));
        // a second account's sign-in is offered only once that account exists, and is Claude's own tool
        assert!(!offered("claude:claude-2-standin") && all.get("claude:claude-2-standin").is_none() && tool("claude:claude-2-standin") == "claude" && tool("cursor") == "cursor");
        assert_eq!(login_state("claude:claude-2-standin")["offered"], false);
        assert_eq!(login_start("claude:claude-2-standin", true, false)["ok"], false, "no second account: nothing to sign in");
        assert!(!offered("gemini:gemini-2-standin") && tool("gemini:gemini-2-standin") == "gemini");
        // each added account's sign-in is in the status once it exists, under its own name, however many there are
        crate::accounts::stand_in_many(&[("standin", true), ("third", false)]);
        let with_three = state();
        assert_eq!(with_three.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["chatgpt", "chatgpt:chatgpt-2-standin", "chatgpt:chatgpt-2-third", "claude", "claude:claude-2-standin", "claude:claude-2-third", "cursor", "cursor:cursor-2-standin", "cursor:cursor-2-third", "gemini", "gemini:gemini-2-standin", "gemini:gemini-2-third", "opencode:opencode-2-standin", "opencode:opencode-2-third"]);
        assert!(offered("chatgpt:chatgpt-2-third") && with_three["chatgpt:chatgpt-2-third"]["offered"] == true, "an added ChatGPT account signs in on every OS");
        assert!(offered("claude:claude-2-third") && with_three["claude:claude-2-third"]["offered"] == true, "an added Claude account signs in on Windows too");
        assert!(offered("gemini:gemini-2-third") == crate::accounts::offered("gemini") && with_three["gemini:gemini-2-third"]["offered"] == crate::accounts::offered("gemini"));
        assert!(extra("claude:claude-2-third") == Some(("claude", "claude-2-third")) && extra("claude").is_none() && extra("claude:../../x").is_none() && extra("cursor:cursor-2-abcdef").is_some());
        crate::accounts::stand_in(false, false);
        assert_eq!(login_start("gemini:gemini-2-standin", true, false)["ok"], false);
        // a sign-in for anything else is never started
        assert_eq!(login_start("opencode", true, false)["ok"], false);
        assert_eq!(login_start("../x", true, false)["ok"], false);
    }

    /// A stand-in tool for the tests below, and the state as a fresh app has it.
    #[cfg(unix)]
    fn stand_in(status: Known, login: Option<&str>) {
        *STAND_IN.lock().unwrap() = Some(StandIn { status: ids().into_iter().map(|a| (a, Answer { known: status.clone(), ..Default::default() })).collect(), login: login.map(str::to_string), rest: None, logout: None, ..Default::default() });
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
        STAND_IN.lock().unwrap().as_mut().unwrap().status.insert("claude", Answer { known: Known::Out, ..Default::default() });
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
        assert_eq!(login_state("cursor")["login"]["message"], "the sign-in was denied");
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
    fn codex_account_read_reports_only_the_signed_in_identity() {
        assert_eq!(parse_codex_account(&json!({"account": {"type": "chatgpt", "email": " work@example.com "}})),
            Answer { known: Known::In(Some("work@example.com".into())), ..Default::default() });
        assert_eq!(parse_codex_account(&json!({"account": {"type": "chatgpt", "email": null}})).known, Known::In(None));
        assert_eq!(parse_codex_account(&json!({"account": {"type": "apiKey"}})),
            Answer { known: Known::In(None), by_key: true, ..Default::default() });
        assert_eq!(parse_codex_account(&json!({"account": null, "requiresOpenaiAuth": true})).known, Known::Out);
        assert_eq!(parse_codex_account(&json!({})).known, Known::Unknown);
    }

    #[test]
    fn codex_says_whether_it_is_signed_in() {
        // measured, Codex 0.172.0: signed out, on stderr (a warning first in a scratch home under /tmp)
        assert_eq!(parse_codex("\nWARNING: proceeding, even though we could not create PATH aliases: x\nNot logged in\n").known, Known::Out);
        // its source's words when signed in (not measured: no Codex was signed in)
        assert_eq!(parse_codex("Logged in using ChatGPT\n"), Answer { known: Known::In(None), ..Default::default() });
        assert_eq!(parse_codex("Logged in using an API key - sk-proj-***\n"), Answer { known: Known::In(None), by_key: true, ..Default::default() });
        for nothing in ["", "Error loading configuration: No such file or directory (os error 2)", "codex: command not found"] {
            assert_eq!(parse_codex(nothing).known, Known::Unknown, "{nothing}");
        }
    }

    #[test]
    fn each_tool_is_started_its_own_way() {
        assert_eq!(login_args("claude", false), ["auth", "login"]);
        assert_eq!(login_args("claude:claude-2-x", true), ["auth", "login"]);
        assert_eq!(login_args("cursor", true), ["login"]);
        // agy 1.6+ uses direct `agy login` / `agy login --no-browser` (bypassing `agy acp`'s local /onboarding SPA).
        assert_eq!(login_args_with("gemini", false, true), ["login"]);
        assert_eq!(login_args_with("gemini", true, true), ["login", "--no-browser"]);
        // Legacy agy (<1.6) falls back cleanly to `acp` / `acp --login`.
        assert_eq!(login_args_with("gemini", false, false), ["acp"]);
        assert_eq!(login_args_with("gemini", true, false), ["acp", "--login"]);
        assert_eq!(login_args("chatgpt", false), ["login", "--device-auth"]);
        // the link way: started elsewhere, or here without a window; ChatGPT's always
        assert!(link_way("claude", true) && !link_way("claude", false) && link_way("chatgpt", false));
        assert!(pastes("claude") && pastes("gemini:gemini-2-x") && !pastes("cursor") && !pastes("chatgpt"));
    }

    #[cfg(unix)]
    #[test]
    fn agy_login_capability_is_probed_and_direct_oauth_flow_extracts_url_and_skips_acp() {
        use std::os::unix::fs::PermissionsExt;
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = paths::test_dir("signin-agy-login");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let fake_new = dir.join("agy-1-6");
        std::fs::write(&fake_new, "#!/bin/sh\necho 'Usage: agy login [flags]\n  --no-browser  Print URL' >&2\nexit 0\n").unwrap();
        std::fs::set_permissions(&fake_new, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(agy_supports_login_for(&fake_new), "detects --no-browser even on stderr");

        let fake_old = dir.join("agy-1-5");
        std::fs::write(&fake_old, "#!/bin/sh\necho 'unknown subcommand: login' >&2\nexit 2\n").unwrap();
        std::fs::set_permissions(&fake_old, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!agy_supports_login_for(&fake_old), "legacy agy falls back to acp");

        // Measured agy 1.6.0 `agy login` and `agy login --no-browser` output:
        const AGY_LOGIN_OUT: [&str; 5] = [
            "Opening your browser to sign in with Google...",
            "If the browser doesn't open automatically, visit:",
            "",
            "  https://accounts.google.com/o/oauth2/auth?client_id=884354919052&redirect_uri=http%3A%2F%2Flocalhost%3A43803%2Fauth%2Fcallback&state=abc",
            "Waiting for sign-in to complete...",
        ];
        assert_eq!(
            printed("gemini", &AGY_LOGIN_OUT).0.as_deref(),
            Some("https://accounts.google.com/o/oauth2/auth?client_id=884354919052&redirect_uri=http%3A%2F%2Flocalhost%3A43803%2Fauth%2Fcallback&state=abc")
        );
        for line in AGY_LOGIN_OUT {
            assert_eq!(reason(line), None, "{line}");
        }
        assert!(reason("Error: login cancelled: no authorization code was entered").is_some());

        // Local desktop sign-in with agy 1.6+: runs `login` (not `acp`), never sends JSON-RPC on stdin,
        // and captures the direct Google OAuth URL for the fallback "Open the sign-in page" button.
        let script = format!(
            "[ \"$FRIDAE_SIGNIN_ARGS\" = 'login' ] || exit 4; printf '%s\\n' '{}'; sleep 60",
            AGY_LOGIN_OUT[3]
        );
        stand_in(Known::Out, Some(&script));
        let started = login_start("gemini", false, false);
        assert_eq!((started["ok"].as_bool(), started["login"]["state"].as_str()), (Some(true), Some("waiting")), "{started}");
        wait_for("local agy login captures direct Google URL", || {
            login_state("gemini")["login"]["url"] == "https://accounts.google.com/o/oauth2/auth?client_id=884354919052&redirect_uri=http%3A%2F%2Flocalhost%3A43803%2Fauth%2Fcallback&state=abc"
        });
        assert!(login_state("gemini")["login"].get("link").is_none(), "local desktop sign-in is not link-paste mode");
        login_cancel("gemini");
        *STAND_IN.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&dir);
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
            "[ \"$FRIDAE_SIGNIN_WAY\" = link ] || {{ echo 'Error: started the wrong way'; exit 3; }}; {} read line; printf '%s' \"$line\" > '{}'; sleep 0.4; echo \"Couldn't log in: That code wasn't accepted.\" >&2; exit 1",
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
        STAND_IN.lock().unwrap().as_mut().unwrap().rest = Some(Answer { known: Known::Out, ..Default::default() });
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
        STAND_IN.lock().unwrap().as_mut().unwrap().rest = Some(Answer { known: Known::Out, ..Default::default() });
        let here = add_account("claude", false);
        let here_id = here["id"].as_str().expect("the second new account").to_string();
        assert_eq!((here["login"]["state"].as_str(), here["login"].get("link")), (Some("waiting"), None), "{here}");
        // an AI with no added accounts adds none, from anywhere
        assert_eq!(add_account("unknown", true)["ok"], false);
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

    // ---- what made signing in feel broken (26 December 2026): each of these stood still, lied or blocked the next try

    /// A sign-in started long ago, as the clock has it.
    #[cfg(unix)]
    fn long_ago(ai: &str, ago: Duration) { with(ai, |e| e.login.since = Instant::now().checked_sub(ago)); }

    #[cfg(unix)]
    #[test]
    fn a_sign_in_nobody_finished_says_so_and_the_next_press_starts_a_new_one() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::Out, Some("echo 'Waiting for browser authentication...'; sleep 60"));
        login_start("cursor", false, false);
        let old = with("cursor", |e| e.login.pid).flatten().unwrap();
        long_ago("cursor", secs(20 * 60));
        wait_for("the end of a sign-in that took too long", || login_state("cursor")["login"]["state"] == "failed");
        assert!(login_state("cursor")["login"]["message"].as_str().unwrap().contains("10 minutes"), "{}", login_state("cursor"));
        wait_for("its process is gone", || !alive(old));
        assert_eq!(login_start("cursor", false, false)["login"]["state"], "waiting", "Try again works");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_never_shows_its_page_does_not_stay_on_starting() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::Out, Some("echo 'Starting login process...'; sleep 60"));
        login_start("cursor", false, true);
        assert_eq!(login_state("cursor")["login"]["url"], "");
        long_ago("cursor", secs(60));
        wait_for("said that no page came", || login_state("cursor")["login"]["state"] == "failed");
        assert_eq!(login_state("cursor")["login"]["message"], "Cursor did not give its sign-in page");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_found_whatever_way_the_tool_prints_it() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // a byte that is no text first (it ended the reading), then a link with no line end behind it (it waited for one)
        stand_in(Known::Out, Some("printf 'caf\\351\\n'; printf 'Visit: https://claude.ai/oauth/authorize?state=y'; sleep 60"));
        assert_eq!(login_start("claude", false, true)["login"]["url"], "https://claude.ai/oauth/authorize?state=y");
        // a link that is a terminal hyperlink, after a line a spinner writes over
        stand_in(Known::Out, Some("printf 'wait\\r\\033]8;;https://cursor.com/login?a=1\\007https://cursor.com/login?a=1\\033]8;;\\007\\r'; sleep 60"));
        assert_eq!(login_start("cursor", false, true)["login"]["url"], "https://cursor.com/login?a=1");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_code_the_tool_refuses_can_be_pasted_again() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // a tool that asks again after a wrong code, in place of ending
        stand_in(Known::Out, Some("echo 'https://claude.ai/oauth/authorize?state=y'; read a; echo 'Invalid code, paste it again'; read b; [ \"$b\" = good ] && exit 0; exit 1"));
        login_start("claude", false, true);
        assert_eq!(login_paste("claude", "bad")["ok"], true);
        wait_for("the box is back", || login_state("claude")["login"]["pasted"] == false);
        assert_eq!((login_state("claude")["login"]["state"].as_str(), login_state("claude")["login"]["message"].as_str()), (Some("waiting"), Some("Invalid code, paste it again")));
        STAND_IN.lock().unwrap().as_mut().unwrap().status.insert("claude", Answer { known: Known::In(None), ..Default::default() });
        assert_eq!(login_paste("claude", "good")["ok"], true);
        wait_for("signed in", || login_state("claude")["state"] == "in");
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn signed_in_is_only_said_when_the_tool_says_so() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // the tool ends well and still has nobody signed in: that did not work, and says so
        stand_in(Known::Out, Some("exit 0"));
        login_start("cursor", false, false);
        wait_for("said it did not take", || login_state("cursor")["login"]["state"] == "failed");
        assert_eq!((login_state("cursor")["state"].as_str(), login_state("cursor")["login"]["message"].as_str()), (Some("out"), Some("it ended, but nobody is signed in")));
        // one whose sign-in is written down a moment after it ends is waited for
        stand_in(Known::Out, Some("exit 0"));
        login_start("claude", false, false);
        sleep(millis(1500));
        STAND_IN.lock().unwrap().as_mut().unwrap().status.insert("claude", Answer { known: Known::In(Some("late@example.com".into())), ..Default::default() });
        wait_for("the late one is seen", || login_state("claude")["who"] == "late@example.com");
        assert_eq!(login_state("claude")["login"]["state"], "done");
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_finished_sign_in_is_seen_though_its_tool_never_ends() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::Out, Some("sleep 60"));
        login_start("claude", false, false);
        let pid = with("claude", |e| e.login.pid).flatten().unwrap();
        STAND_IN.lock().unwrap().as_mut().unwrap().status.insert("claude", Answer { known: Known::In(Some("me@example.com".into())), ..Default::default() });
        wait_for("seen", || login_state("claude")["state"] == "in" && login_state("claude")["login"]["state"] == "done");
        wait_for("its process is ended", || !alive(pid));
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn claudes_sign_in_here_gives_its_link_and_takes_a_code_too() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // no browser opened on this computer: the link is there to open or copy, and the page it leads to shows a code
        stand_in(Known::Out, Some("[ \"$FRIDAE_SIGNIN_WAY\" = browser ] || exit 3; echo 'https://claude.ai/oauth/authorize?state=y'; read a; [ \"$a\" = abc ] || exit 1"));
        login_start("claude", false, false);
        wait_for("the link", || login_state("claude")["login"]["url"] == "https://claude.ai/oauth/authorize?state=y");
        assert_eq!((login_state("claude")["login"].get("link"), login_state("claude")["login"]["paste"].as_bool()), (None, Some(true)), "still the browser's way first");
        assert_eq!(login_paste("claude", "abc")["login"]["pasted"], true);
        wait_for("its end", || login_state("claude")["login"]["state"] != "waiting");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[test]
    fn why_a_sign_in_failed_is_said_in_plain_words() {
        assert_eq!(reason("\u{1b}[31mError: the sign-in was denied\u{1b}[0m").as_deref(), Some("the sign-in was denied"));
        assert_eq!(reason("couldn't log in: token exchange failed: oauth2: \"invalid_grant\" \"Malformed auth code.\"").as_deref(), Some("That code was not accepted. It may be old, used already or cut short."));
        for raw in ["    at failWith (file.js:1:2)", "{\"error\":{\"code\":1}}", "thread 'main' panicked at src/x.rs: failed"] {
            assert_eq!(reason(raw), None, "{raw}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_is_not_there_is_said_before_anything_is_asked() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::Unknown, Some("sleep 60"));
        STAND_IN.lock().unwrap().as_mut().unwrap().missing = true;
        assert_eq!(login_start("cursor", false, false), json!({"ok": false, "error": "Cursor is not installed on this computer. Install it first."}));
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn an_answer_from_before_a_sign_out_does_not_bring_the_account_back() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::In(Some("old@example.com".into())), None);
        STAND_IN.lock().unwrap().as_mut().unwrap().slow = millis(600);
        check("cursor", true);
        sleep(millis(100));
        {
            let mut g = STAND_IN.lock().unwrap();
            let s = g.as_mut().unwrap();
            s.slow = Duration::ZERO;
            s.logout = Some("exit 0".into());
            s.status.insert("cursor", Answer { known: Known::Out, ..Default::default() });
        }
        assert_eq!(logout("cursor")["ok"], true);
        wait_for("signed out", || login_state("cursor")["state"] == "out");
        sleep(millis(900));
        assert_eq!(login_state("cursor")["state"], "out", "the old answer came in late and was dropped");
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn two_presses_at_once_are_one_sign_in_and_both_get_its_page() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        stand_in(Known::Out, Some("sleep 0.5; echo 'https://auth.openai.com/codex/device'; echo ABCD-EFGHI; sleep 60"));
        let presses: Vec<_> = (0..3).map(|_| thread::spawn(|| login_start("chatgpt", false, true))).collect();
        let said: Vec<Value> = presses.into_iter().map(|p| p.join().unwrap()).collect();
        assert!(said.iter().all(|s| s["ok"] == true && s["login"]["code"] == "ABCD-EFGHI"), "{said:?}");
        // two AIs, and an AI's own account beside an added one, sign in side by side
        assert_eq!(login_start("cursor", false, false)["login"]["state"], "waiting");
        assert_eq!(login_state("chatgpt")["login"]["code"], "ABCD-EFGHI", "the other one goes on");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[cfg(unix)]
    #[test]
    fn a_press_right_after_cancel_is_not_cancelled_with_it() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // a tool that takes its time to end
        stand_in(Known::Out, Some("trap '' TERM; echo on; sleep 60 & wait; sleep 60"));
        login_start("cursor", false, false);
        sleep(millis(300));
        let cancel = thread::spawn(|| login_cancel("cursor"));
        wait_for("its place is free", || login_state("cursor")["login"]["state"] == "");
        assert_eq!(login_start("cursor", false, false)["login"]["state"], "waiting");
        cancel.join().unwrap();
        assert_eq!(login_state("cursor")["login"]["state"], "waiting", "the new one goes on");
        shut_down();
        *STAND_IN.lock().unwrap() = None;
    }

    #[test]
    fn what_a_waiting_sign_in_is_due_for() {
        let ago = |s: u64| Instant::now().checked_sub(secs(s));
        let l = |since: u64| Login { state: "waiting", since: ago(since), link: true, url: "https://x".into(), ..Default::default() };
        assert_eq!(login_due("claude", &l(599)), Due::Nothing);
        assert_eq!(login_due("claude", &l(600)), Due::End("nobody finished it within 10 minutes".into()));
        assert_eq!(login_due("chatgpt", &l(899)), Due::Nothing, "as long as its code is good for");
        assert_eq!(login_due("chatgpt", &l(900)), Due::End("nobody finished it within 15 minutes".into()));
        assert_eq!(login_due("cursor", &Login { url: String::new(), ..l(45) }), Due::End("Cursor did not give its sign-in page".into()));
        assert_eq!(login_due("cursor", &Login { url: String::new(), link: false, ..l(45) }), Due::Nothing, "its own browser page may be open all the same");
        assert_eq!(login_due("claude", &Login { pasted: true, pasted_at: ago(10), ..l(60) }), Due::Nothing);
        assert_eq!(login_due("claude", &Login { pasted: true, pasted_at: ago(45), ..l(60) }), Due::Box);
    }

    #[test]
    fn a_failed_try_over_a_sign_in_that_works_is_said_for_a_while() {
        let e = |ended: u64, refused: bool| Entry { known: Known::In(None), refused, login: Login { state: "failed", message: "x".into(), ended: Instant::now().checked_sub(secs(ended)), ..Default::default() }, ..Default::default() };
        assert_eq!(state_of(&e(5, false), true, false)["login"]["state"], "failed");
        assert_eq!(state_of(&e(600, false), true, false)["login"]["state"], "");
        assert_eq!((state_of(&e(600, true), true, false)["login"]["state"].as_str(), state_of(&e(600, true), true, false)["expired"].as_bool()), (Some("failed"), Some(true)));
    }

    #[cfg(unix)]
    #[test]
    fn an_added_account_starts_its_sign_in_on_the_first_press_whatever_its_tool_says() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::accounts::stand_in_many(&[]);
        stand_in(Known::Out, Some("sleep 60"));
        STAND_IN.lock().unwrap().as_mut().unwrap().rest = Some(Answer::default());
        // its folder was made a moment ago: there is no sign-in in it to lose, so nothing to press twice for
        let added = add_account("claude", false);
        assert_eq!((added["ok"].as_bool(), added["login"]["state"].as_str()), (Some(true), Some("waiting")), "{added}");
        shut_down();
        let name = added["id"].as_str().unwrap().split_once(':').unwrap().1.to_string();
        assert_eq!(crate::accounts::remove("claude", &name), None);
        *STAND_IN.lock().unwrap() = None;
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
        let unknown = Answer { known: Known::Unknown, by_key: false, verify: false, account_id: None };
        assert!(!take_answer_with(&mut e, unknown.clone(), false), "periodic transient Unknown must not clobber Known::In");
        assert_eq!(e.known, Known::In(Some("dev@example.com".into())));
        assert!(!take_answer_with(&mut e, unknown, true), "explicit forced check updates state without re-queuing");
        assert_eq!(e.known, Known::Unknown);
    }

    #[test]
    fn chatgpt_personal_and_workspace_accounts_with_same_email_stay_distinct() {
        use base64::Engine;
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let jwt = |claims: Value| {
            let h = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#);
            let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
            format!("{h}.{p}.sig")
        };

        // Formatting covers personal plans, named workspaces, unnamed workspaces, and de-duped plan words
        assert_eq!(
            parse_codex_account(&json!({"account": {"type": "chatgpt", "email": "dev@example.com", "planType": "plus", "workspaceName": null}})).known,
            Known::In(Some("dev@example.com (Plus)".into()))
        );
        assert_eq!(
            parse_codex_account(&json!({"account": {"type": "chatgpt", "email": "dev@example.com", "planType": "team", "workspaceName": "Fridae Studios"}})).known,
            Known::In(Some("dev@example.com (Fridae Studios · Team)".into()))
        );
        assert_eq!(
            parse_codex_account(&json!({"account": {"type": "chatgpt", "email": "dev@example.com", "planType": "team", "workspaceName": "Fridae Team"}})).known,
            Known::In(Some("dev@example.com (Fridae Team)".into()))
        );
        assert_eq!(
            parse_codex_account(&json!({"account": {"type": "chatgpt", "email": "dev@example.com", "planType": "business", "workspaceName": null}})).known,
            Known::In(Some("dev@example.com (Business)".into()))
        );
        assert_eq!(
            parse_codex_account(&json!({"account": {"type": "chatgpt", "email": "dev@example.com", "planType": "pro", "workspaceName": "Personal"}})).known,
            Known::In(Some("dev@example.com (Pro)".into()))
        );

        // auth.json parsing extracts account_id and plan; ignores org title on personal tokens
        let personal_meta = parse_codex_auth_json(&json!({
            "tokens": {
                "account_id": "acc-personal-1",
                "id_token": jwt(json!({
                    "email": "dev@example.com",
                    "https://api.openai.com/auth": {
                        "chatgpt_account_id": "acc-personal-1",
                        "chatgpt_plan_type": "plus",
                        "organizations": [{"id": "org-1", "title": "Fridae Studios", "is_default": true}]
                    }
                }))
            }
        }));
        assert_eq!(personal_meta.account_id.as_deref(), Some("acc-personal-1"));
        assert_eq!(personal_meta.workspace_name, None, "personal plan does not inherit a workspace title");

        let team_meta = parse_codex_auth_json(&json!({
            "tokens": {
                "id_token": jwt(json!({
                    "email": "dev@example.com",
                    "https://api.openai.com/auth": {
                        "chatgpt_account_id": "acc-team-2",
                        "chatgpt_user_id": "user-alice",
                        "chatgpt_plan_type": "team",
                        "organizations": [{"id": "org-2", "title": "Fridae Studios", "is_default": true}]
                    }
                }))
            }
        }));
        assert_eq!(team_meta.account_id.as_deref(), Some("acc-team-2"));
        assert_eq!(team_meta.user_id.as_deref(), Some("user-alice"));
        assert_eq!(team_meta.workspace_name.as_deref(), Some("Fridae Studios"));

        // Two DIFFERENT users on the SAME Team workspace get distinct seat IDs (per-seat usage adds up)
        let teammate_meta = parse_codex_auth_json(&json!({
            "tokens": {
                "account_id": "acc-team-2",
                "id_token": jwt(json!({
                    "email": "teammate@example.com",
                    "https://api.openai.com/auth": {
                        "chatgpt_account_id": "acc-team-2",
                        "chatgpt_user_id": "user-bob",
                        "chatgpt_plan_type": "team",
                        "organizations": [{"id": "org-2", "title": "Fridae Studios", "is_default": true}]
                    }
                }))
            }
        }));
        let alice_seat = parse_codex_account_with(
            &json!({"userId": "user-alice", "account": {"type": "chatgpt", "email": "dev@example.com", "planType": "team", "workspaceName": "Fridae Studios"}}),
            &team_meta,
        );
        let bob_seat = parse_codex_account_with(
            &json!({"userId": "user-bob", "account": {"type": "chatgpt", "email": "teammate@example.com", "planType": "team", "workspaceName": "Fridae Studios"}}),
            &teammate_meta,
        );
        assert_eq!(alice_seat.account_id.as_deref(), Some("user-alice|acc-team-2"));
        assert_eq!(bob_seat.account_id.as_deref(), Some("user-bob|acc-team-2"));
        assert_ne!(alice_seat.account_id, bob_seat.account_id, "different users in the same workspace are separate seats");

        // Duplicate detection: same email across Personal + Workspace A + Workspace B are all distinct;
        // a different user on Workspace A is ALSO distinct; only the exact same user + workspace is duplicate.
        crate::accounts::stand_in_many(&[("ws01", true), ("ws02", true), ("mate", true), ("dup1", true)]);
        let set = |id: &str, who: &str, aid: Option<&str>| {
            with(id, |e| {
                e.known = Known::In(Some(who.to_string()));
                e.by_key = false;
                e.account_id = aid.map(str::to_string);
            });
        };
        set("chatgpt", "dev@example.com (Plus)", None); // primary in OS keychain (no auth.json)
        set("chatgpt:chatgpt-2-ws01", "dev@example.com (Fridae Studios · Team)", Some("user-alice|acc-team-2"));
        set("chatgpt:chatgpt-2-ws02", "dev@example.com (Team)", Some("user-alice|acc-team-3"));
        set("chatgpt:chatgpt-2-mate", "teammate@example.com (Fridae Studios · Team)", Some("user-bob|acc-team-2"));
        set("chatgpt:chatgpt-2-dup1", "dev@example.com (Fridae Studios · Team)", Some("user-alice|acc-team-2"));

        assert!(!same_as_first("chatgpt:chatgpt-2-ws01") && second_ready("chatgpt:chatgpt-2-ws01"));
        assert!(!same_as_first("chatgpt:chatgpt-2-ws02") && second_ready("chatgpt:chatgpt-2-ws02"));
        assert!(!same_as_first("chatgpt:chatgpt-2-mate") && second_ready("chatgpt:chatgpt-2-mate"), "another user in the same workspace adds usage");
        assert!(same_as_first("chatgpt:chatgpt-2-dup1") && !second_ready("chatgpt:chatgpt-2-dup1"));

        // Even two unnamed Team workspaces with identical `who` stay distinct when seat account_id differs
        set("chatgpt:chatgpt-2-ws01", "dev@example.com (Team)", Some("user-alice|acc-team-2"));
        assert!(!same_as_first("chatgpt:chatgpt-2-ws02") && second_ready("chatgpt:chatgpt-2-ws02"));

        // State JSON exposes a deterministic non-raw account_key hash
        let st = state();
        let k1 = st["chatgpt:chatgpt-2-ws01"]["account_key"].as_str().expect("account_key");
        let k2 = st["chatgpt:chatgpt-2-ws02"]["account_key"].as_str().expect("account_key");
        let km = st["chatgpt:chatgpt-2-mate"]["account_key"].as_str().expect("account_key");
        let kd = st["chatgpt:chatgpt-2-dup1"]["account_key"].as_str().expect("account_key");
        assert_ne!(k1, k2);
        assert_ne!(k1, km, "different users in the same workspace have distinct Usage keys");
        assert_eq!(k1, kd);
        assert!(!k1.contains("acc-team-2") && !k1.contains("user-alice"), "raw seat identity is hashed");

        for id in ["chatgpt:chatgpt-2-ws01", "chatgpt:chatgpt-2-ws02", "chatgpt:chatgpt-2-mate", "chatgpt:chatgpt-2-dup1", "chatgpt"] {
            forget(id);
        }
        crate::accounts::stand_in(false, false);
    }
}
