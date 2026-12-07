//! The plan's usage limits, for each account of each AI that reports them, kept in `<work>/limits.json` and shown
//! in the usage popover. Two sources feed it (as in T3 Code, which this follows):
//!
//! - **A probe**, in the background (`watch`): at start and every five minutes (30 seconds after a probe failed),
//!   each Claude account is asked by a short-lived Claude Code process started on that account's config folder,
//!   which is sent one control request and never a message, so no model is called and no token is spent:
//!
//!   ```text
//!   claude -p --input-format stream-json --output-format stream-json --verbose --no-session-persistence
//!          --strict-mcp-config --mcp-config {"mcpServers":{}} --settings {"disableAllHooks":true}
//!   stdin:  {"type":"control_request","request_id":"fridae_usage","request":{"subtype":"get_usage","skip_behaviors":true}}
//!   stdout: {"type":"control_response","response":{"subtype":"success","request_id":"fridae_usage","response":
//!            {"subscription_type":"max","rate_limits_available":true,"rate_limits":{"five_hour":null,"seven_day":
//!            {"utilization":9,"resets_at":"2026-12-02T18:59:59.957041+00:00",...},"model_scoped":[{"display_name":
//!            "Fable","utilization":0,"resets_at":"..."}],"spend":{...},"extra_usage":{...},...},...}}}
//!   ```
//!
//!   (Measured 2026-11-25 on Claude Code 2.1.326: the subtype is the one the Agent SDK's
//!   `usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET` sends, read in the program's text; `total_cost_usd`
//!   0 in the answer; it answers even when stdin closes right after the request. Percentages are 0-100 here. Signed
//!   out, or on a key: `rate_limits_available: false`, and the account is left out.) The user's ChatGPT (Codex)
//!   account is asked by `codex app-server` (JSON-RPC: `initialize`, `initialized`, `account/rateLimits/read` →
//!   `{rateLimits: {primary, secondary: {usedPercent, windowDurationMins, resetsAt}, limitId, planType}}`; signed
//!   out it answers the error "codex account authentication required to read rate limits", and is left out). Codex
//!   must keep its stdin open until it has answered (measured, codex-cli 0.169.1).
//!   Each Gemini account is asked by `agy -p /usage --output-format stream-json`, run as a turn of that account runs
//!   (its home, `accounts::home`): agy answers the slash command itself, with no turn (`num_turns` 0, no tokens;
//!   measured 2026-11-26), in a first line `{"event":"command_result","command":{"name":"usage","data":{"groups":
//!   [{"name":"Gemini Models","buckets":[{"window":"weekly"|"5h","remaining_fraction":0.98,"reset_time":
//!   "2026-12-03T07:17:49Z"},...]},{"name":"Claude and GPT models",...}]}}}` (`tests/fixtures/gemini/usage.json`).
//! - **Each Claude turn's `rate_limit_event`** (`record`), on the account the turn ran on, between probes.
//!
//! Every account is keyed by (ai, account): "own" for the user's own sign-in, an added account's folder name
//! (`accounts`) otherwise. A failed probe keeps the last numbers and says why (`error`).
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime},
};

use serde_json::{Map, Value, json};

use crate::paths;

static LOCK: Mutex<()> = Mutex::new(());

/// The user's own sign-in, as an account's id.
pub const OWN: &str = "own";
/// How often every account is asked.
pub const EVERY: Duration = Duration::from_secs(300);
/// How soon every account is asked again after a probe that failed.
pub const RETRY: Duration = Duration::from_secs(30);
/// How long a probe may take.
const PROBE_WAIT: Duration = Duration::from_secs(45);

const HOUR: f64 = 3600.0;
const SESSION: f64 = 5.0 * HOUR;
const WEEK: f64 = 7.0 * 24.0 * HOUR;
const MONTH: f64 = 30.0 * 24.0 * HOUR;

fn file() -> std::path::PathBuf {
    paths::work("limits.json")
}

// ------------------------------------------------------------------ windows

/// One window as the page gets it.
fn window(id: &str, label: &str, used: f64, resets: f64, length: f64) -> Value {
    json!({"id": id, "label": label, "used": used.clamp(0.0, 1.0), "resets": if resets.is_finite() && resets > 0.0 { resets.round() } else { 0.0 }, "length": length})
}

/// The windows Claude Code names, with their plain names and lengths.
fn claude_named(id: &str) -> Option<(&'static str, f64)> {
    Some(match id {
        "five_hour" => ("Session", SESSION),
        "seven_day" => ("Weekly", WEEK),
        "seven_day_opus" => ("Weekly · Opus", WEEK),
        "seven_day_sonnet" => ("Weekly · Sonnet", WEEK),
        _ => return None,
    })
}

/// A model's own weekly window: "seven_day_<model>", "Weekly · <model>".
fn scoped_id(name: &str) -> String {
    let token: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("seven_day_{}", token.trim_matches('_'))
}

/// A time as Claude Code writes it ("2026-12-02T18:59:59.957041+00:00", or with "Z"), in seconds since 1970.
pub fn iso_secs(s: &str) -> Option<f64> {
    let s = s.trim();
    let b = s.as_bytes();
    if !s.is_ascii() || b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s[r].parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    let mut frac = 0.0;
    if let Some(r) = rest.strip_prefix('.') {
        let digits = r.chars().take_while(char::is_ascii_digit).count();
        frac = format!("0.{}", &r[..digits]).parse().unwrap_or(0.0);
        rest = &r[digits..];
    }
    let offset = match rest {
        "" | "Z" | "z" => 0,
        o if o.len() == 6 && (o.starts_with('+') || o.starts_with('-')) && &o[3..4] == ":" => {
            let m = o[1..3].parse::<i64>().ok()? * 60 + o[4..6].parse::<i64>().ok()?;
            if o.starts_with('-') { -m * 60 } else { m * 60 }
        }
        _ => return None,
    };
    // days from 1970-01-01 (Howard Hinnant's days_from_civil)
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + h * 3600 + mi * 60 + sec - offset) as f64 + frac)
}

/// A share of a whole: `used` of `limit`, as 0..1.
fn share(used: &Value, limit: &Value) -> Option<f64> {
    let (u, l) = (used.as_f64()?, limit.as_f64()?);
    (u.is_finite() && l.is_finite() && u >= 0.0 && l > 0.0).then(|| (u / l).min(1.0))
}

/// The monthly spend of extra usage, as 0..1, when the account has it turned on.
fn spend_share(r: &Value) -> Option<f64> {
    let s = &r["spend"];
    if s["enabled"] == true
        && s["used"]["currency"].is_string()
        && s["used"]["currency"] == s["limit"]["currency"]
        && s["used"]["exponent"] == s["limit"]["exponent"]
        && let Some(p) = share(&s["used"]["amount_minor"], &s["limit"]["amount_minor"])
    {
        return Some(p);
    }
    let e = &r["extra_usage"];
    if e["is_enabled"] != true {
        return None;
    }
    share(&e["used_credits"], &e["monthly_limit"]).or_else(|| e["utilization"].as_f64().filter(|u| u.is_finite() && *u >= 0.0).map(|u| (u / 100.0).min(1.0)))
}

/// The windows in Claude Code's answer to `get_usage` (the `response` of its `control_response`). None when plan
/// limits do not apply to the account (signed out, or a key).
pub fn claude_usage_windows(resp: &Value) -> Option<Vec<Value>> {
    let r = &resp["rate_limits"];
    if resp["rate_limits_available"] != true || !r.is_object() {
        return None;
    }
    let mut out: Vec<Value> = Vec::new();
    for id in ["five_hour", "seven_day", "seven_day_opus", "seven_day_sonnet"] {
        let w = &r[id];
        let Some(used) = w["utilization"].as_f64().filter(|u| u.is_finite()) else { continue };
        let (label, length) = claude_named(id).unwrap_or_default();
        out.push(window(id, label, used / 100.0, w["resets_at"].as_str().and_then(iso_secs).unwrap_or(0.0), length));
    }
    for m in r["model_scoped"].as_array().into_iter().flatten() {
        let (Some(name), Some(used)) = (m["display_name"].as_str().map(str::trim).filter(|n| !n.is_empty()), m["utilization"].as_f64().filter(|u| u.is_finite())) else { continue };
        let id = scoped_id(name);
        if out.iter().any(|w| w["id"] == id.as_str()) {
            continue;
        }
        let mut w = window(&id, &format!("Weekly · {name}"), used / 100.0, m["resets_at"].as_str().and_then(iso_secs).unwrap_or(0.0), WEEK);
        w["scoped"] = json!(true);
        out.push(w);
    }
    if let Some(p) = spend_share(r) {
        out.push(window("monthly_spend", "Monthly spend", p, 0.0, MONTH));
    }
    Some(out)
}

/// The windows in one `rate_limit_event` (utilization 0..1), named as the probe names them. `known`: the account's
/// windows so far, for the one window an event names only as "seven_day_overage_included" (the model's own weekly
/// window, which only the probe names). Read from `unifiedWindows`, and from the event's own top-level window.
pub fn event_windows(event: &Value, known: &[Value]) -> Vec<Value> {
    let info = &event["rate_limit_info"];
    let mut found: Vec<(String, f64, f64)> = Vec::new();
    for (key, w) in info["unifiedWindows"].as_object().into_iter().flatten() {
        if let Some(u) = w["utilization"].as_f64() {
            found.push((key.clone(), u, w["resetsAt"].as_f64().unwrap_or(0.0)));
        }
    }
    if let (Some(key), Some(u)) = (info["rateLimitType"].as_str(), info["utilization"].as_f64())
        && !found.iter().any(|(k, ..)| k == key)
    {
        found.push((key.to_string(), u, info["resetsAt"].as_f64().unwrap_or(0.0)));
    }
    let mut out = Vec::new();
    for (key, used, resets) in found {
        if !used.is_finite() || used < 0.0 {
            continue;
        }
        if let Some((label, length)) = claude_named(&key) {
            out.push(window(&key, label, used, resets, length));
        } else if key == "seven_day_overage_included"
            && let Some(k) = known.iter().find(|w| w["scoped"] == true)
        {
            let mut w = window(k["id"].as_str().unwrap_or_default(), k["label"].as_str().unwrap_or_default(), used, resets, WEEK);
            w["scoped"] = json!(true);
            out.push(w);
        }
    }
    out
}

/// The windows in Codex's answer to `account/rateLimits/read`. `primary` is the 5-hour session (monthly on the
/// free plans), `secondary` the week; only the "codex" limit is the plan's.
pub fn codex_windows(result: &Value) -> Vec<Value> {
    let main = &result["rateLimits"];
    let snap = match main["limitId"].as_str() {
        Some(id) if id != "codex" => &result["rateLimitsByLimitId"]["codex"],
        _ => main,
    };
    let monthly_plan = matches!(snap["planType"].as_str(), Some("free" | "go"));
    let mut out: Vec<Value> = Vec::new();
    for (pos, fallback) in [("primary", if monthly_plan { MONTH } else { SESSION }), ("secondary", WEEK)] {
        let w = &snap[pos];
        let Some(used) = w["usedPercent"].as_f64().filter(|u| u.is_finite()) else { continue };
        let length = w["windowDurationMins"].as_f64().filter(|m| *m > 0.0).map(|m| m * 60.0).unwrap_or(fallback);
        let (id, label) = if length >= MONTH - 2.0 * 86_400.0 {
            ("monthly", "Monthly")
        } else if length >= WEEK - 86_400.0 {
            ("seven_day", "Weekly")
        } else if (length - SESSION).abs() < 1.0 {
            ("five_hour", "Session")
        } else {
            ("session", "Session")
        };
        if out.iter().any(|o| o["id"] == id) {
            continue;
        }
        out.push(window(id, label, used / 100.0, w["resetsAt"].as_f64().unwrap_or(0.0), length));
    }
    out
}

/// The windows in agy's answer to `/usage` (its `command_result` line). Each group of models has a 5-hour and a
/// weekly bucket, given as the share that is left; the first group ("Gemini Models") is the plain "Session" and
/// "Weekly", another is named after its models ("Weekly · Claude and GPT"). A group nothing has been used of (every
/// bucket whole, with no reset time) is left out.
pub fn gemini_windows(line: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for g in line["command"]["data"]["groups"].as_array().into_iter().flatten() {
        let buckets: Vec<&Value> = g["buckets"].as_array().into_iter().flatten().collect();
        let resets = |b: &Value| b["reset_time"].as_str().and_then(iso_secs).filter(|t| *t > 0.0).unwrap_or(0.0);
        if buckets.iter().all(|b| b["remaining_fraction"].as_f64().is_none_or(|r| r >= 1.0) && resets(b) == 0.0) {
            continue;
        }
        let name = g["name"].as_str().unwrap_or("").trim();
        let gemini = name.eq_ignore_ascii_case("gemini models");
        let short = name.strip_suffix(" models").or_else(|| name.strip_suffix(" Models")).unwrap_or(name).trim();
        for b in buckets {
            let Some(left) = b["remaining_fraction"].as_f64().filter(|r| r.is_finite()) else { continue };
            let (id, label, length) = match b["window"].as_str() {
                Some("5h") => ("five_hour", "Session", SESSION),
                Some("weekly") => ("seven_day", "Weekly", WEEK),
                _ => continue,
            };
            let (id, label) = if gemini { (id.to_string(), label.to_string()) } else { (format!("{id}_{}", scoped_id(short).trim_start_matches("seven_day_")), format!("{label} · {short}")) };
            if out.iter().any(|o| o["id"] == id.as_str()) {
                continue;
            }
            out.push(window(&id, &label, 1.0 - left, resets(b), length));
        }
    }
    out
}

// ------------------------------------------------------------------ the store

/// What one source said about one account.
#[derive(Debug, Clone)]
pub enum Said {
    /// A probe answered: these are the account's windows now.
    Probed(Vec<Value>),
    /// The account has no plan limits (signed out, or a key): it is left out.
    None,
    /// The probe failed, in a plain sentence: the last numbers stay. Empty: it was stopped (the app is quitting).
    Failed(String),
    /// A turn's `rate_limit_event`: its windows are written over the account's.
    Event(Value),
}

fn key(ai: &str, account: &str) -> String {
    format!("{ai}:{account}")
}

/// `store` (the file's `accounts`) with what was said about (ai, account) at `now`.
pub fn apply(store: &mut Map<String, Value>, ai: &str, account: &str, said: Said, now: f64) {
    let k = key(ai, account);
    let entry = || json!({"ai": ai, "account": account, "checked": 0, "windows": []});
    match said {
        Said::None => {
            store.remove(&k);
        }
        Said::Probed(windows) => {
            store.insert(k, json!({"ai": ai, "account": account, "checked": now.round(), "windows": windows}));
        }
        Said::Failed(why) => {
            store.entry(k).or_insert_with(entry)["error"] = json!(why);
        }
        Said::Event(event) => {
            let known: Vec<Value> = store.get(&k).and_then(|e| e["windows"].as_array().cloned()).unwrap_or_default();
            let new = event_windows(&event, &known);
            if new.is_empty() {
                return;
            }
            let mut all = known;
            for w in new {
                match all.iter_mut().find(|o| o["id"] == w["id"]) {
                    Some(o) => *o = w,
                    None => all.push(w),
                }
            }
            let e = store.entry(k).or_insert_with(entry);
            e["windows"] = json!(all);
            e["checked"] = json!(now.round());
        }
    }
}

static STORE_CACHE: Mutex<Option<(std::path::PathBuf, Option<(SystemTime, u64)>, Map<String, Value>)>> = Mutex::new(None);
static WATCH_WAKE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
static WATCH_ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCH_FORCE: AtomicBool = AtomicBool::new(false);
static WATCH_PARKED: AtomicBool = AtomicBool::new(false);
static LAST_PROBE: Mutex<Option<Instant>> = Mutex::new(None);

/// Explicit wake for usage refresh, account changes, sign-in/out, limit hits, or shutdown: probes right away.
pub fn wake_watch() {
    let _g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    WATCH_ACTIVE.store(true, Ordering::SeqCst);
    WATCH_FORCE.store(true, Ordering::SeqCst);
    WATCH_WAKE.1.notify_all();
}

/// Turn-end activity signal: wakes `watch()` only if it is parked idle; never breaks the `EVERY` probe cooldown.
pub fn note_activity() {
    let _g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    WATCH_ACTIVE.store(true, Ordering::SeqCst);
    if WATCH_PARKED.load(Ordering::SeqCst) {
        WATCH_WAKE.1.notify_all();
    }
}

/// Wake `watch()` so its scheduled usage-limit recovery deadline is recalculated without forcing a probe.
pub fn wake_recovery() {
    let _g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    WATCH_WAKE.1.notify_all();
}

fn run_due_recoveries() {
    let due = crate::orchestrator::LIMIT_RECOVERY.take_due(paths::now_secs());
    for (project, _lead) in due {
        std::thread::spawn(move || {
            let _ = crate::studio_run::resume_from_recovery(&project);
        });
    }
}

/// True when `probe_all` has not finished within `max_age`.
pub fn stale(max_age: Duration) -> bool {
    LAST_PROBE.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| t.elapsed() >= max_age)
}

fn probe_remaining(max_age: Duration) -> Option<Duration> {
    let elapsed = (*LAST_PROBE.lock().unwrap_or_else(|e| e.into_inner()))?.elapsed();
    max_age.checked_sub(elapsed).filter(|d| !d.is_zero())
}

/// Whether one stored limit window (`w`) applies when `pinned_model` (if any) is selected. Core windows always
/// apply; scoped windows (e.g. `seven_day_opus`, `five_hour_claude_and_gpt`) apply only when a model family
/// token matches the window id or label.
pub fn window_applies(window: &Value, pinned_model: Option<&str>) -> bool {
    let id = window["id"].as_str().unwrap_or("");
    let is_core = matches!(id, "five_hour" | "seven_day" | "monthly" | "session" | "primary" | "secondary") || !id.contains('_');
    if is_core {
        return true;
    }
    let Some(pm) = pinned_model.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let pm_low = pm.to_ascii_lowercase();
    let label_low = window["label"].as_str().unwrap_or("").to_ascii_lowercase();
    let id_low = id.to_ascii_lowercase();
    pm_low
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| tok.len() >= 3 && !matches!(*tok, "pro" | "max" | "high" | "low" | "mini" | "fast"))
        .any(|tok| id_low.contains(tok) || label_low.contains(tok))
}

fn active_window(w: &Value, now: f64) -> bool {
    w["resets"].as_f64().is_none_or(|r| r <= 0.0 || r > now)
}

/// Whether `(ai, account)` is currently out of quota for `model` (`None`: core windows only). Checks every
/// active window (`resets <= 0 || resets > now`) that applies to `(ai, model)` with `used >= 0.99`.
pub fn account_spent_in(store: &Map<String, Value>, ai: &str, account: &str, model: Option<&str>, now: f64) -> bool {
    store.get(&key(ai, account)).and_then(|e| e["windows"].as_array()).is_some_and(|ws| {
        ws.iter()
            .any(|w| window_applies(w, model) && w["used"].as_f64().is_some_and(|u| u >= 0.99) && active_window(w, now))
    })
}

/// `account_spent_in` against the persisted `limits.json` store (`account`: added account name, or `None` for own).
pub fn account_spent(ai: &str, account: Option<&str>, model: Option<&str>, now: f64) -> bool {
    account_spent_in(&read(), ai, account.unwrap_or(OWN), model, now)
}

/// Highest utilization (`0.0..=1.0`) across active applicable windows of `(ai, account)` in `store`.
pub fn max_used_in(store: &Map<String, Value>, ai: &str, account: &str, model: Option<&str>, now: f64) -> Option<f64> {
    let ws = store.get(&key(ai, account)).and_then(|e| e["windows"].as_array())?;
    ws.iter()
        .filter(|w| window_applies(w, model) && active_window(w, now))
        .filter_map(|w| w["used"].as_f64())
        .reduce(f64::max)
}

/// `max_used_in` against the persisted `limits.json` store.
pub fn max_used(ai: &str, account: Option<&str>, model: Option<&str>, now: f64) -> Option<f64> {
    max_used_in(&read(), ai, account.unwrap_or(OWN), model, now)
}

/// Persists an exhausted (`used = 1.0`) limit window for `(ai, account)` so account headroom survives restarts.
pub fn mark_exhausted(ai: &str, account: Option<&str>, model: Option<&str>, resets: f64) {
    let now = paths::now_secs();
    let acct = account.unwrap_or(OWN);
    let gemini_claude_gpt = ai == "gemini"
        && model.is_some_and(|m| {
            let low = m.to_ascii_lowercase();
            low.contains("claude") || low.contains("gpt")
        });
    let session = resets > now && (resets - now) <= 6.0 * HOUR;
    let (id, label, length) = match (gemini_claude_gpt, session) {
        (true, true) => ("five_hour_claude_and_gpt", "Session · Claude and GPT", SESSION),
        (true, false) => ("seven_day_claude_and_gpt", "Weekly · Claude and GPT", WEEK),
        (false, true) => ("five_hour", "Session", SESSION),
        (false, false) => ("seven_day", "Weekly", WEEK),
    };
    let fresh = window(id, label, 1.0, resets, length);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = read();
    let k = key(ai, acct);
    let entry = store.entry(k).or_insert_with(|| json!({"ai": ai, "account": acct, "checked": now.round(), "windows": []}));
    if !entry["windows"].is_array() {
        entry["windows"] = json!([]);
    }
    if let Some(ws) = entry["windows"].as_array_mut() {
        match ws.iter_mut().find(|w| w["id"] == id) {
            Some(existing) => {
                existing["used"] = json!(1.0);
                if resets.is_finite() && resets > 0.0 {
                    existing["resets"] = json!(resets.round());
                }
            }
            None => ws.push(fresh),
        }
    }
    entry["checked"] = json!(now.round());
    write(&store);
}

/// Whether a Gemini account's own models are used up now: its plain "Session" or "Weekly" window (the "Gemini
/// Models" group, `gemini_windows`) is full and has not reset. Google does not refuse the turn then: it quietly
/// offers Gemini 4 Hydrogen alone (measured, 2026-12-02), so a chat is never told and never rolls over by itself.
/// The other groups ("Weekly · Claude and GPT") are those models' own limits. `account`: an added account's name,
/// or `OWN`.
pub fn gemini_spent_in(store: &Map<String, Value>, account: &str, now: f64) -> bool {
    account_spent_in(store, "gemini", account, None, now)
}

/// `gemini_spent_in` as last checked (`account`: an added account's name, None for the user's own).
#[cfg_attr(not(test), allow(dead_code))]
pub fn gemini_spent(account: Option<&str>, now: f64) -> bool {
    gemini_spent_in(&read(), account.unwrap_or(OWN), now)
}

/// Latest `resets` timestamp (<= `now`) of a previously exhausted window (`used >= 0.99`) persisted for `(ai, account)`.
/// Returns `0.0` if any other window on that account is still exhausted (`used >= 0.99`) and not yet past its reset.
pub fn recently_reset_at(ai: &str, account: Option<&str>, now: f64) -> f64 {
    let k = key(ai, account.unwrap_or(OWN));
    let store = read();
    let Some(ws) = store.get(&k).and_then(|e| e["windows"].as_array()) else { return 0.0 };
    let still_blocked = ws.iter().any(|w| {
        w["used"].as_f64().is_some_and(|u| u >= 0.99)
            && w["resets"].as_f64().is_none_or(|r| r <= 0.0 || r > now)
    });
    if still_blocked {
        return 0.0;
    }
    ws.iter()
        .filter(|w| w["used"].as_f64().is_some_and(|u| u >= 0.99) && w["resets"].as_f64().is_some_and(|r| r > 0.0 && r <= now))
        .filter_map(|w| w["resets"].as_f64())
        .fold(0.0, f64::max)
}

fn file_sig(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn read() -> Map<String, Value> {
    let path = file();
    let sig = file_sig(&path);
    #[cfg(not(test))]
    if let Some(cached) = STORE_CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && cached.0 == path
        && cached.1 == sig
        && sig.is_some()
    {
        return cached.2.clone();
    }
    // (a file in the old shape, one set of windows for every account, is not read: the first probe fills it again)
    let map = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["accounts"].as_object().cloned()).unwrap_or_default();
    *STORE_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((path, sig, map.clone()));
    map
}

fn write(store: &Map<String, Value>) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // whole or not at all: a write cut short never leaves half a file that reads as no limits known
    let _ = crate::promo::write_atomic(&path, &serde_json::to_vec(&json!({"accounts": store})).unwrap_or_default());
    *STORE_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((path.clone(), file_sig(&path), store.clone()));
}

/// What was said about one account, kept. Also clears any stale `accounts` cooldown and records a usage reset
/// whenever a fresh probe/event shows previously exhausted limits have cleared.
pub fn note(ai: &str, account: &str, said: Said) {
    let now = paths::now_secs();
    let acct_opt = (account != OWN).then_some(account);
    let was_used_up = crate::accounts::used_until_of(ai, acct_opt, now).is_some();
    let had_exhausted_window;
    let now_clear;
    let gemini_flipped;
    {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut store = read();
        let k = key(ai, account);
        let prev_exhausted: Vec<String> = store
            .get(&k)
            .and_then(|e| e["windows"].as_array())
            .map(|ws| ws.iter().filter(|w| w["used"].as_f64().is_some_and(|u| u >= 0.99)).map(|w| w["id"].as_str().unwrap_or("").to_string()).collect())
            .unwrap_or_default();
        had_exhausted_window = !prev_exhausted.is_empty();
        let spent_before = gemini_spent_in(&store, account, now);
        let check_reset = matches!(said, Said::Probed(_) | Said::Event(_));
        apply(&mut store, ai, account, said, now);
        write(&store);
        gemini_flipped = ai == "gemini" && spent_before != gemini_spent_in(&store, account, now);
        now_clear = check_reset
            && store.get(&k).and_then(|e| e["windows"].as_array()).is_some_and(|ws| {
                !ws.is_empty() && ws.iter().all(|w| w["used"].as_f64().is_some_and(|u| u < 0.95))
            });
    }
    if (was_used_up || had_exhausted_window) && now_clear {
        crate::accounts::mark_reset_of(ai, acct_opt, now);
    }
    // the models Google offers a Gemini account change when its allowance runs out or comes back: ask for its list
    // again now rather than at the next sign-in check (`antigravity::ask_models_of`, through the sign-in check)
    #[cfg(not(test))]
    if gemini_flipped {
        let id = acct_opt.map_or_else(|| "gemini".to_string(), |name| crate::accounts::id_of("gemini", name));
        std::thread::spawn(move || crate::signin::check(&id, true));
    }
    #[cfg(test)]
    let _ = gemini_flipped;
}

/// A Claude turn reported its limits: kept for the account it ran on (`account`: an added account's folder name,
/// None for the user's own).
pub fn record(event: &Value, account: Option<&str>) {
    let info = &event["rate_limit_info"];
    if info["unifiedWindows"].as_object().is_none_or(|m| m.is_empty()) && info["utilization"].as_f64().is_none() {
        return;
    }
    note("claude", account.unwrap_or(OWN), Said::Event(event.clone()));
}

/// A window of (ai, account) that is at least `share` used and has not reset yet, if any: "<id>@<reset time>"
/// (a chat's hand-over summary is written ahead once per such window: `agents::Agent::write_ahead`).
pub fn near(ai: &str, account: &str, share: f64, now: f64) -> Option<String> {
    near_in(&read(), ai, account, share, now)
}

/// See `near`: in `store` (the file's `accounts`).
pub fn near_in(store: &Map<String, Value>, ai: &str, account: &str, share: f64, now: f64) -> Option<String> {
    let windows = store.get(&key(ai, account))?["windows"].as_array()?.clone();
    windows
        .iter()
        .filter(|w| w["used"].as_f64().is_some_and(|u| u >= share) && w["resets"].as_f64().is_none_or(|r| r <= 0.0 || r > now))
        .map(|w| format!("{}@{}", w["id"].as_str().unwrap_or("limit"), w["resets"].as_f64().unwrap_or(0.0)))
        .next()
}

/// An account as the page names it (by who is signed in to it, its email, once its tool has said; until then by
/// its place), and where it sorts; None for an added account that is no longer there.
fn place(ai: &str, account: &str) -> Option<(String, u8)> {
    let name = match ai {
        "claude" => "Claude",
        "gemini" => "Gemini",
        "codex" => "ChatGPT",
        _ => return None,
    };
    let n = if account == OWN { 1 } else { crate::accounts::position(ai, account)? };
    let id = if account == OWN { ai.to_string() } else { crate::accounts::id_of(ai, account) };
    Some((named(name, crate::signin::who(&id).as_deref(), n), n))
}

/// An account's name on the page: "Claude · me@example.com", or "Claude · Account 2" while who it is is not known.
fn named(name: &str, who: Option<&str>, n: u8) -> String {
    match who {
        Some(w) => format!("{name} · {w}"),
        None => format!("{name} · Account {n}"),
    }
}

/// The page's shape: {"accounts": [{ai, account, label, checked, error?, windows: [{id, label, used, resets,
/// length}]}]}, Claude's first, each AI's in the order of its accounts. A window whose reset time has passed is
/// left out (its numbers no longer hold).
pub fn shape(store: &Map<String, Value>, now: f64, place: &dyn Fn(&str, &str) -> Option<(String, u8)>) -> Value {
    let mut rows: Vec<(u8, u8, Value)> = Vec::new();
    for e in store.values() {
        let (Some(ai), Some(account)) = (e["ai"].as_str(), e["account"].as_str()) else { continue };
        let Some((label, n)) = place(ai, account) else { continue };
        let windows: Vec<Value> = e["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["resets"].as_f64().is_none_or(|r| r <= 0.0 || r > now))
            .map(|w| json!({"id": w["id"], "label": w["label"], "used": w["used"], "resets": w["resets"], "length": w["length"]}))
            .collect();
        let mut row = json!({"ai": ai, "account": account, "label": label, "checked": e["checked"].as_f64().unwrap_or(0.0), "windows": windows});
        if let Some(err) = e["error"].as_str().filter(|s| !s.is_empty()) {
            row["error"] = json!(err);
        }
        let order = ["claude", "gemini", "codex"].iter().position(|a| *a == ai).unwrap_or(9) as u8;
        rows.push((order, n, row));
    }
    rows.sort_by_key(|(a, n, _)| (*a, *n));
    json!({"accounts": rows.into_iter().map(|(_, _, r)| r).collect::<Vec<_>>()})
}

/// What the page shows (`shape`).
pub fn state() -> Value {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    shape(&read(), paths::now_secs(), &place)
}

// ------------------------------------------------------------------ the probe

/// Runs `cmd` with `input` written to its stdin (kept open), until a line of its output satisfies `wanted`, at most
/// `limit`, or until the app quits (then `Err("")`). Started without a window and tied to the app's life
/// (`paths::end_with_app`), in the ledger while it runs; its stdin closed and the process ended afterwards.
/// With no `input`, its stdin is empty. When it fails, what it wrote to its error output is handed back too.
fn ask(mut cmd: Command, input: &[String], wanted: &dyn Fn(&Value) -> bool, limit: Duration, what: &str) -> Result<Value, (String, String)> {
    cmd.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let mut child = paths::end_with_app(&mut cmd).map_err(|_| (format!("{what} could not be started."), String::new()))?;
    let pid = child.id();
    crate::procs::record("limits", pid);
    let mut stdin = child.stdin.take();
    if let Some(pipe) = stdin.as_mut() {
        for line in input {
            let _ = pipe.write_all(line.as_bytes()).and_then(|()| pipe.write_all(b"\n"));
        }
        let _ = pipe.flush();
    }
    let err_text = std::sync::Arc::new(Mutex::new(String::new()));
    if let Some(mut err) = child.stderr.take() {
        let keep = err_text.clone();
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut err, 64 * 1024), &mut all);
            *keep.lock().unwrap_or_else(|e| e.into_inner()) = String::from_utf8_lossy(&all).to_string();
            let _ = std::io::copy(&mut err, &mut std::io::sink());
        });
    }
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let until = Instant::now() + limit;
    let answer = loop {
        if crate::agents::shutting() {
            break Err(String::new());
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break Err(format!("{what} did not answer in time."));
        }
        match rx.recv_timeout(left.min(Duration::from_millis(200))) {
            Ok(line) => {
                if let Ok(v) = serde_json::from_str::<Value>(&line)
                    && wanted(&v)
                {
                    break Ok(v);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break Err(format!("{what} ended without answering.")),
        }
    };
    drop(stdin); // both end by themselves when their input ends
    let closed = Instant::now() + Duration::from_secs(3);
    while Instant::now() < closed && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    if matches!(child.try_wait(), Ok(None)) {
        paths::end_trees(&[pid]);
    }
    let _ = child.wait();
    crate::procs::forget(pid);
    // (its error output, read to its end once the process has ended, or what came of it in a moment)
    let read_by = Instant::now() + Duration::from_millis(500);
    while Instant::now() < read_by && std::sync::Arc::strong_count(&err_text) > 1 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let err = err_text.lock().unwrap_or_else(|e| e.into_inner()).clone();
    answer.map_err(|why| (why, err))
}

/// The control request that asks Claude Code for the plan's usage (see the top of this file).
pub fn usage_request() -> String {
    json!({"type": "control_request", "request_id": "fridae_usage", "request": {"subtype": "get_usage", "skip_behaviors": true}}).to_string()
}

/// One Claude account asked for its limits (`account`: an added account's folder name, None for the user's own).
/// None when it cannot be asked at all (Claude Code is not installed, or the added account's folder is not there).
pub fn probe_claude(account: Option<&str>) -> Option<Said> {
    let exe = paths::find_agent()?;
    let mut cmd = Command::new(exe);
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence", "--strict-mcp-config"]);
    cmd.args(["--mcp-config", r#"{"mcpServers":{}}"#, "--settings", r#"{"disableAllHooks":true}"#]);
    let dir = paths::work("probe");
    let _ = std::fs::create_dir_all(&dir);
    cmd.current_dir(dir);
    paths::child_env(&mut cmd, "claude");
    if let Some(h) = crate::agents::claude_home() {
        cmd.env("HOME", h);
    }
    if !crate::accounts::env_of(&mut cmd, "claude", account) {
        return None;
    }
    let wanted = |v: &Value| v["type"] == "control_response" && v["response"]["request_id"] == "fridae_usage";
    Some(match ask(cmd, &[usage_request()], &wanted, PROBE_WAIT, "Claude Code") {
        Ok(v) if v["response"]["subtype"] == "success" => claude_usage_windows(&v["response"]["response"]).map_or(Said::None, Said::Probed),
        Ok(_) => Said::Failed("Claude Code could not read the usage limits.".into()),
        Err((why, _)) => Said::Failed(why),
    })
}

/// The user's ChatGPT account (Codex) asked for its limits. None when Codex is not installed.
pub fn probe_codex() -> Option<Said> {
    let exe = paths::find_codex()?;
    let mut cmd = Command::new(exe);
    cmd.arg("app-server");
    let dir = paths::work("probe");
    let _ = std::fs::create_dir_all(&dir);
    cmd.current_dir(dir);
    paths::child_env(&mut cmd, "chatgpt");
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "fridae_studios", "title": "Fridae", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": false}}}).to_string(),
        json!({"jsonrpc": "2.0", "method": "initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 2, "method": "account/rateLimits/read"}).to_string(),
    ];
    let wanted = |v: &Value| v["id"] == 2;
    Some(match ask(cmd, &input, &wanted, PROBE_WAIT, "Codex") {
        Ok(v) if v["result"].is_object() => Said::Probed(codex_windows(&v["result"])),
        // signed out, or on a key: no plan limits
        Ok(v) if v["error"]["message"].as_str().is_some_and(|m| m.to_lowercase().contains("auth")) => Said::None,
        Ok(_) => Said::Failed("Codex could not read the usage limits.".into()),
        Err((why, _)) => Said::Failed(why),
    })
}

/// One Gemini account asked for its limits, with the environment a turn of that account gets (`account`: an added
/// account's folder name, None for the user's own). None when agy is not installed or the added account's folder
/// is not there.
pub fn probe_gemini(account: Option<&str>) -> Option<Said> {
    let exe = paths::find_antigravity()?;
    let mut cmd = Command::new(exe);
    cmd.args(["-p", "/usage", "--output-format", "stream-json"]);
    let dir = paths::work("probe");
    let _ = std::fs::create_dir_all(&dir);
    cmd.current_dir(dir);
    paths::child_env(&mut cmd, "gemini");
    if account.is_some() {
        if !crate::accounts::env_of(&mut cmd, "gemini", account) {
            return None;
        }
    } else if let Some(h) = crate::antigravity::home_override() {
        cmd.env("HOME", h);
    }
    let home = cmd.get_envs().find(|(k, _)| *k == if cfg!(windows) { "USERPROFILE" } else { "HOME" }).and_then(|(_, v)| v.map(std::path::PathBuf::from)).unwrap_or_else(paths::home_dir);
    let began = std::time::SystemTime::now();
    let wanted = |v: &Value| v["event"] == "command_result" || v["event"] == "result";
    let answer = ask(cmd, &[], &wanted, Duration::from_secs(30), "Gemini");
    if matches!(&answer, Ok(v) if v["event"] == "command_result") {
        return answer.ok().map(|v| Said::Probed(gemini_windows(&v)));
    }
    if matches!(&answer, Err((why, _)) if why.is_empty()) {
        return Some(Said::Failed(String::new())); // the app is quitting
    }
    // Google's "Verify your account to continue" reaches only agy's log (`antigravity::log_asks_to_verify`)
    if crate::antigravity::log_asks_to_verify(&home, began) {
        return Some(Said::Failed(VERIFY.into()));
    }
    Some(match answer {
        Err((why, err)) => gemini_failed(&err).unwrap_or(Said::Failed(why)),
        Ok(_) => Said::Failed("Gemini could not read the usage limits.".into()),
    })
}

/// What a Gemini account is told when Google holds it back.
const VERIFY: &str = "Google wants this Gemini account verified before it can be used.";

/// agy's error output when `/usage` did not answer: signed out (the account is left out), or held back by Google.
fn gemini_failed(err: &str) -> Option<Said> {
    if crate::signin::asks_to_verify(err) {
        return Some(Said::Failed(VERIFY.into()));
    }
    let low = err.to_lowercase();
    (low.contains("please sign in") || low.contains("not authenticated") || low.contains("authentication required") || low.contains("login required")).then_some(Said::None)
}

/// Every account asked once; true when every probe that ran answered.
pub fn probe_all() -> bool {
    let mut ok = true;
    let mut keep = |ai: &str, account: &str, said: Option<Said>| {
        let Some(said) = said else { return };
        if crate::agents::shutting() {
            return;
        }
        if let Said::Failed(why) = &said {
            if why.is_empty() {
                return;
            }
            ok = false;
        }
        note(ai, account, said);
    };
    keep("claude", OWN, probe_claude(None));
    for name in crate::accounts::list("claude") {
        if crate::agents::shutting() {
            return false;
        }
        if crate::accounts::signed_out_of("claude", &name) {
            note("claude", &name, Said::None);
            continue;
        }
        keep("claude", &name, probe_claude(Some(&name)));
    }
    if !crate::agents::shutting() {
        keep("gemini", OWN, probe_gemini(None));
    }
    for name in crate::accounts::list("gemini") {
        if crate::agents::shutting() {
            return false;
        }
        if crate::accounts::signed_out_of("gemini", &name) {
            note("gemini", &name, Said::None);
            continue;
        }
        keep("gemini", &name, probe_gemini(Some(&name)));
    }
    if !crate::agents::shutting() {
        keep("codex", OWN, probe_codex());
    }
    *LAST_PROBE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    ok
}

/// Remove any stored limit windows for a removed account so stale exhausted entries never keep background polling awake.
pub fn forget(ai: &str, account: &str) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = read();
    if store.remove(&key(ai, account)).is_some() {
        write(&store);
    }
}

/// Any active account still has an active cooldown (`used_until`) or `limits.json` window >= 0.99?
fn any_exhausted() -> bool {
    let now = paths::now_secs();
    let mut active_accounts: std::collections::HashSet<String> = std::collections::HashSet::new();
    for ai in crate::accounts::AIS {
        active_accounts.insert(key(ai, OWN));
        if crate::accounts::used_until_of(ai, None, now).is_some() {
            return true;
        }
        for name in crate::accounts::list(ai) {
            if crate::accounts::used_until_of(ai, Some(&name), now).is_some() {
                return true;
            }
            active_accounts.insert(key(ai, &name));
        }
    }
    read().iter().filter(|(k, _)| active_accounts.contains(*k)).any(|(_, e)| {
        e["windows"]
            .as_array()
            .is_some_and(|ws| ws.iter().any(|w| w["used"].as_f64().is_some_and(|u| u >= 0.99)))
    })
}

/// The background probe: at start, then at most once every `EVERY` (`RETRY` after a failure) while chats are active
/// or a limit cooldown is running. Explicit refreshes (`wake_watch`) probe promptly; normal turn activity
/// (`note_activity`) resumes the timer from idle sleep without spawning `probe_all()` after every turn.
pub fn watch() {
    // Defer initial background probe by 12s after launch so startup prioritizes opening chats and UI responsiveness;
    // woken immediately if a turn runs or the user opens Usage/Settings (`wake_watch`).
    {
        let g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        if !WATCH_ACTIVE.swap(false, Ordering::SeqCst) && !WATCH_FORCE.load(Ordering::SeqCst) && !crate::agents::shutting() {
            drop(WATCH_WAKE.1.wait_timeout(g, Duration::from_secs(12)));
        }
    }
    let mut fails = 0u32;
    let mut wait = EVERY;
    while !crate::agents::shutting() {
        run_due_recoveries();
        let forced = WATCH_FORCE.swap(false, Ordering::SeqCst);
        let rec_hint = crate::orchestrator::LIMIT_RECOVERY.next_delay(paths::now_secs());
        if !forced && let Some(rem) = probe_remaining(wait) {
            let sleep_for = rec_hint.map_or(rem, |d| rem.min(d));
            if !sleep_for.is_zero() {
                let g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
                drop(WATCH_WAKE.1.wait_timeout(g, sleep_for));
            }
            continue;
        }
        wait = if probe_all() { fails = 0; EVERY } else { fails += 1; RETRY.saturating_mul(1 << (fails - 1).min(6)).min(EVERY) };
        run_due_recoveries();
        let rec_hint = crate::orchestrator::LIMIT_RECOVERY.next_delay(paths::now_secs());
        let g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        let active_or_cooling = WATCH_ACTIVE.swap(false, Ordering::SeqCst)
            || crate::agents::agents().iter().any(|a| a.busy())
            || any_exhausted()
            || fails > 0;
        if active_or_cooling {
            let sleep_for = rec_hint.map_or(wait, |d| wait.min(d));
            if !sleep_for.is_zero() {
                drop(WATCH_WAKE.1.wait_timeout(g, sleep_for));
            }
        } else if let Some(d) = rec_hint {
            if !d.is_zero() {
                drop(WATCH_WAKE.1.wait_timeout(g, d));
            }
        } else {
            WATCH_PARKED.store(true, Ordering::SeqCst);
            if !WATCH_ACTIVE.load(Ordering::SeqCst) && !WATCH_FORCE.load(Ordering::SeqCst) && !crate::agents::shutting() {
                drop(WATCH_WAKE.1.wait(g));
            }
            WATCH_PARKED.store(false, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe_answer() -> Value {
        json!({"session": {"total_cost_usd": 0}, "subscription_type": "max", "rate_limits_available": true, "rate_limits": {
            "five_hour": null,
            "seven_day": {"utilization": 9, "resets_at": "2026-12-02T18:59:59.957041+00:00", "limit_dollars": null},
            "seven_day_opus": {"utilization": 130, "resets_at": "2026-12-02T18:59:59Z"},
            "seven_day_oauth_apps": null,
            "model_scoped": [{"display_name": "Fable", "utilization": 0, "resets_at": "2026-12-02T18:59:59.957187+00:00"}, {"display_name": "x", "utilization": null, "resets_at": null}],
            "spend": {"used": {"amount_minor": 0, "currency": "USD", "exponent": 2}, "limit": null, "enabled": false},
            "extra_usage": {"is_enabled": false}
        }})
    }

    #[test]
    fn a_gemini_account_is_spent_while_its_plain_gemini_window_is_full() {
        let now = 1_000_000.0;
        let mut store = Map::new();
        let at = |store: &mut Map<String, Value>, account: &str, ws: Vec<Value>| apply(store, "gemini", account, Said::Probed(ws), now);
        // the weekly allowance of Gemini's own models is used up: Google quietly offers Hydrogen alone
        at(&mut store, OWN, vec![window("seven_day", "Weekly", 1.0, now + 600_000.0, WEEK)]);
        assert!(gemini_spent_in(&store, OWN, now));
        // a full Claude and GPT window on Gemini is not the Gemini models' limit
        at(&mut store, "gemini-2-abc", vec![window("seven_day", "Weekly", 0.64, now + 600_000.0, WEEK), window("five_hour_claude_and_gpt", "Session · Claude and GPT", 1.0, now + 3_000.0, SESSION)]);
        assert!(!gemini_spent_in(&store, "gemini-2-abc", now));
        // a full session window counts too, until its reset time has passed
        at(&mut store, "gemini-2-def", vec![window("five_hour", "Session", 0.995, now + 60.0, SESSION)]);
        assert!(gemini_spent_in(&store, "gemini-2-def", now));
        assert!(!gemini_spent_in(&store, "gemini-2-def", now + 61.0), "past its reset time");
        assert!(!gemini_spent_in(&store, "gemini-2-unknown", now), "nothing known: not spent");
    }

    #[test]
    fn a_gemini_account_going_from_spent_to_clear_is_told_apart() {
        let now = 1_000_000.0;
        let full = vec![window("seven_day", "Weekly", 1.0, now + 600_000.0, WEEK)];
        let clear = vec![window("seven_day", "Weekly", 0.02, now + 600_000.0, WEEK)];
        let mut store = Map::new();
        apply(&mut store, "gemini", OWN, Said::Probed(full.clone()), now);
        let was = gemini_spent_in(&store, OWN, now);
        apply(&mut store, "gemini", OWN, Said::Probed(clear), now);
        assert!(was && !gemini_spent_in(&store, OWN, now), "a reset: the account's model list is asked for again");
    }

    #[test]
    fn times_are_read_as_claude_code_writes_them() {
        assert_eq!(iso_secs("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(iso_secs("2026-12-02T18:59:59+00:00"), Some(1_796_237_999.0));
        assert_eq!(iso_secs("2026-12-02T20:59:59+02:00"), Some(1_796_237_999.0));
        assert!((iso_secs("2026-12-02T18:59:59.5+00:00").unwrap() - 1_796_237_999.5).abs() < 1e-6);
        for bad in ["", "soon", "2026-13-02T18:59:59Z", "2026-12-02T18:59:59+0000", "2026-12-02T18:59:59 UTC"] {
            assert_eq!(iso_secs(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_probe_answer_is_read_into_windows() {
        let w = claude_usage_windows(&probe_answer()).unwrap();
        let ids: Vec<&str> = w.iter().map(|w| w["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["seven_day", "seven_day_opus", "seven_day_fable"], "an empty window and one with no share are left out");
        assert_eq!(w[0], json!({"id": "seven_day", "label": "Weekly", "used": 0.09, "resets": 1_796_238_000.0, "length": 604_800.0}));
        assert_eq!((w[1]["label"].as_str(), w[1]["used"].as_f64()), (Some("Weekly · Opus"), Some(1.0)), "a share above 100% is capped");
        assert_eq!((w[2]["label"].as_str(), w[2]["used"].as_f64(), w[2]["length"].as_f64()), (Some("Weekly · Fable"), Some(0.0), Some(WEEK)));
        // the session window, and spend once it is turned on
        let mut a = probe_answer();
        a["rate_limits"]["five_hour"] = json!({"utilization": 50, "resets_at": "2026-11-25T20:00:00Z"});
        a["rate_limits"]["spend"] = json!({"enabled": true, "used": {"amount_minor": 250, "currency": "USD", "exponent": 2}, "limit": {"amount_minor": 1000, "currency": "USD", "exponent": 2}});
        let w = claude_usage_windows(&a).unwrap();
        assert_eq!(w[0], json!({"id": "five_hour", "label": "Session", "used": 0.5, "resets": 1_795_636_800.0, "length": 18_000.0}));
        assert_eq!((w.last().unwrap()["id"].as_str(), w.last().unwrap()["used"].as_f64()), (Some("monthly_spend"), Some(0.25)));
        // signed out, or a key: no limits
        assert_eq!(claude_usage_windows(&json!({"subscription_type": null, "rate_limits_available": false, "rate_limits": null})), None);
    }

    #[test]
    fn codex_answer_is_read_into_windows() {
        let r = json!({"rateLimits": {"limitId": "codex", "planType": "plus", "primary": {"usedPercent": 12.5, "windowDurationMins": 300, "resetsAt": 1_796_000_000}, "secondary": {"usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 1_796_500_000}}});
        let w = codex_windows(&r);
        assert_eq!(w[0], json!({"id": "five_hour", "label": "Session", "used": 0.125, "resets": 1_796_000_000.0, "length": 18_000.0}));
        assert_eq!(w[1], json!({"id": "seven_day", "label": "Weekly", "used": 0.4, "resets": 1_796_500_000.0, "length": 604_800.0}));
        // a free plan's primary window is the month; another limit's snapshot defers to the codex one
        let free = json!({"rateLimits": {"limitId": "other", "primary": {"usedPercent": 1}}, "rateLimitsByLimitId": {"codex": {"planType": "free", "primary": {"usedPercent": 30}}}});
        assert_eq!(codex_windows(&free), [json!({"id": "monthly", "label": "Monthly", "used": 0.3, "resets": 0.0, "length": MONTH})]);
        assert!(codex_windows(&json!({})).is_empty());
    }

    fn event(key: &str, used: f64, resets: f64) -> Value {
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "rateLimitType": key, "resetsAt": resets, "unifiedWindows": {key: {"utilization": used, "resetsAt": resets, "status": "allowed"}}}})
    }

    #[test]
    fn accounts_are_kept_apart_and_an_event_lands_on_its_own_account() {
        let mut s = Map::new();
        apply(&mut s, "claude", OWN, Said::Probed(claude_usage_windows(&probe_answer()).unwrap()), 1000.0);
        apply(&mut s, "claude", "claude-2-abcd", Said::Probed(vec![window("seven_day", "Weekly", 0.7, 3000.0, WEEK)]), 1000.0);
        apply(&mut s, "codex", OWN, Said::Probed(vec![window("five_hour", "Session", 0.2, 3000.0, SESSION)]), 1000.0);
        assert_eq!(s.len(), 3);
        // a turn on the added account changes that account alone
        apply(&mut s, "claude", "claude-2-abcd", Said::Event(event("seven_day", 0.75, 3000.0)), 1100.0);
        apply(&mut s, "claude", "claude-2-abcd", Said::Event(event("five_hour", 0.1, 2000.0)), 1200.0);
        let added = &s["claude:claude-2-abcd"];
        assert_eq!(added["checked"], 1200.0);
        assert_eq!(added["windows"].as_array().unwrap().len(), 2);
        assert_eq!(added["windows"][0]["used"], 0.75);
        assert_eq!(s["claude:own"]["windows"][0]["used"], 0.09, "the user's own account is untouched");
        assert_eq!(s["claude:own"]["checked"], 1000.0);
        // the model's own window, which an event names only as "overage included", goes to the probed one
        apply(&mut s, "claude", OWN, Said::Event(event("seven_day_overage_included", 0.33, 5000.0)), 1300.0);
        let fable = s["claude:own"]["windows"].as_array().unwrap().iter().find(|w| w["id"] == "seven_day_fable").unwrap().clone();
        assert_eq!((fable["used"].as_f64(), fable["label"].as_str()), (Some(0.33), Some("Weekly · Fable")));
        // and is dropped on an account with no probe yet
        apply(&mut s, "claude", "claude-2-new", Said::Event(event("seven_day_overage_included", 0.5, 5000.0)), 1300.0);
        assert!(!s.contains_key("claude:claude-2-new"));
        // an event with its window at the top level only is read too
        let top = json!({"rate_limit_info": {"rateLimitType": "five_hour", "utilization": 0.4, "resetsAt": 2500}});
        apply(&mut s, "claude", OWN, Said::Event(top), 1400.0);
        assert!(s["claude:own"]["windows"].as_array().unwrap().iter().any(|w| w["id"] == "five_hour" && w["used"] == 0.4));
        // a failed probe keeps the numbers and says why; a probe that answers clears it; none: the account goes
        apply(&mut s, "codex", OWN, Said::Failed("Codex did not answer in time.".into()), 1500.0);
        assert_eq!((s["codex:own"]["windows"][0]["used"].as_f64(), s["codex:own"]["error"].as_str()), (Some(0.2), Some("Codex did not answer in time.")));
        apply(&mut s, "codex", OWN, Said::Probed(vec![]), 1600.0);
        assert!(s["codex:own"].get("error").is_none());
        apply(&mut s, "codex", OWN, Said::None, 1700.0);
        assert!(!s.contains_key("codex:own"));
    }

    #[test]
    fn an_account_is_named_by_its_email_once_known() {
        assert_eq!(named("Gemini", Some("someone@example.com"), 2), "Gemini · someone@example.com");
        assert_eq!(named("Claude", None, 2), "Claude · Account 2", "until its tool says who, by its place");
    }

    #[test]
    fn the_page_gets_the_agreed_shape() {
        let mut s = Map::new();
        apply(&mut s, "codex", OWN, Said::Probed(vec![window("five_hour", "Session", 0.2, 3000.0, SESSION)]), 1000.0);
        apply(&mut s, "claude", "claude-2-abcd", Said::Probed(vec![window("seven_day", "Weekly", 0.7, 3000.0, WEEK), window("five_hour", "Session", 0.1, 1500.0, SESSION)]), 1000.0);
        apply(&mut s, "claude", OWN, Said::Probed(vec![window("seven_day", "Weekly", 0.09, 0.0, WEEK)]), 1000.0);
        apply(&mut s, "claude", OWN, Said::Failed("Claude Code did not answer in time.".into()), 1100.0);
        apply(&mut s, "claude", "claude-2-gone", Said::Probed(vec![]), 1000.0);
        let place = |ai: &str, account: &str| -> Option<(String, u8)> {
            let name = if ai == "claude" { "Claude" } else { "ChatGPT" };
            let n = match account {
                OWN => 1,
                "claude-2-abcd" => 2,
                _ => return None,
            };
            Some((format!("{name} · Account {n}"), n))
        };
        let v = shape(&s, 2000.0, &place);
        assert_eq!(
            v,
            json!({"accounts": [
                {"ai": "claude", "account": "own", "label": "Claude · Account 1", "checked": 1000.0, "error": "Claude Code did not answer in time.",
                 "windows": [{"id": "seven_day", "label": "Weekly", "used": 0.09, "resets": 0.0, "length": 604_800.0}]},
                {"ai": "claude", "account": "claude-2-abcd", "label": "Claude · Account 2", "checked": 1000.0,
                 "windows": [{"id": "seven_day", "label": "Weekly", "used": 0.7, "resets": 3000.0, "length": 604_800.0}]},
                {"ai": "codex", "account": "own", "label": "ChatGPT · Account 1", "checked": 1000.0,
                 "windows": [{"id": "five_hour", "label": "Session", "used": 0.2, "resets": 3000.0, "length": 18_000.0}]}
            ]}),
            "Claude's first, by account; a window past its reset and a removed account are left out"
        );
    }

    #[test]
    fn a_turns_event_is_recorded_on_its_account() {
        let _g = crate::accounts::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::accounts::stand_in_tagged("lim");
        record(&event("seven_day", 0.41, paths::now_secs() + 9999.0), Some("claude-2-lim"));
        record(&json!({"type": "result"}), None);
        let v = state();
        // (other tests' turns may write the user's own account meanwhile: only the added one is looked at)
        let rows: Vec<&Value> = v["accounts"].as_array().unwrap().iter().filter(|r| r["account"] != OWN).collect();
        assert_eq!(rows.len(), 1, "{v}");
        assert_eq!((rows[0]["account"].as_str(), rows[0]["label"].as_str()), (Some("claude-2-lim"), Some("Claude · Account 2")));
        assert_eq!(rows[0]["windows"][0]["used"], 0.41);
    }

    #[test]
    fn multi_window_reset_and_expired_used_until_record_reset() {
        let _g = crate::accounts::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::accounts::stand_in_tagged("rst");
        let now = paths::now_secs();
        // Two windows exhausted, then one resets while the other remains exhausted -> must NOT record reset (prevents thrashing).
        note("gemini", "gemini-2-rst", Said::Probed(vec![window("five_hour", "Session", 1.0, now + 60.0, SESSION), window("seven_day_sonnet", "Weekly · Sonnet", 1.0, now + 600.0, WEEK)]));
        assert_eq!(crate::accounts::reset_at_of("gemini", Some("gemini-2-rst")), 0.0);
        note("gemini", "gemini-2-rst", Said::Probed(vec![window("five_hour", "Session", 0.0, now + 18_000.0, SESSION), window("seven_day_sonnet", "Weekly · Sonnet", 1.0, now + 600.0, WEEK)]));
        assert_eq!(crate::accounts::reset_at_of("gemini", Some("gemini-2-rst")), 0.0);
        // Once all windows clear (< 0.95), reset is recorded.
        note("gemini", "gemini-2-rst", Said::Probed(vec![window("five_hour", "Session", 0.0, now + 18_000.0, SESSION), window("seven_day_sonnet", "Weekly · Sonnet", 0.0, now + 604_800.0, WEEK)]));
        assert!(crate::accounts::reset_at_of("gemini", Some("gemini-2-rst")) > 0.0);

        // Expired used_until_of cleans up and notes reset timestamp.
        let exp = now - 5.0;
        crate::accounts::mark_used_of("claude", Some("claude-2-rst"), exp);
        assert!(crate::accounts::used_until_of("claude", Some("claude-2-rst"), now).is_none());
        assert_eq!(crate::accounts::reset_at_of("claude", Some("claude-2-rst")), exp);

        // note_activity() must not set WATCH_FORCE so turn ends never bypass the EVERY probe cooldown.
        WATCH_FORCE.store(false, Ordering::SeqCst);
        note_activity();
        assert!(!WATCH_FORCE.load(Ordering::SeqCst));
        *LAST_PROBE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        assert!(!stale(EVERY));
        assert!(probe_remaining(EVERY).is_some());
    }

    #[test]
    fn the_gemini_answer_is_read_into_windows() {
        let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("gemini").join("usage.json")).unwrap();
        let line: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        let w = gemini_windows(&line);
        assert_eq!(w.len(), 2, "the unused Claude and GPT group is left out: {w:?}");
        assert_eq!((w[0]["id"].as_str(), w[0]["label"].as_str(), w[0]["length"].as_f64(), w[0]["resets"].as_f64()), (Some("seven_day"), Some("Weekly"), Some(WEEK), iso_secs("2026-12-03T07:17:49Z")));
        assert!((w[0]["used"].as_f64().unwrap() - (1.0 - 0.983716607093811)).abs() < 1e-9);
        assert_eq!((w[1]["id"].as_str(), w[1]["label"].as_str(), w[1]["length"].as_f64()), (Some("five_hour"), Some("Session"), Some(SESSION)));
        // once the other group is used it shows, named after its models; an epoch reset is no reset time
        let mut used = line.clone();
        used["command"]["data"]["groups"][1]["buckets"][0]["remaining_fraction"] = json!(0.75);
        let w = gemini_windows(&used);
        let other = w.iter().find(|w| w["label"] == "Weekly · Claude and GPT").unwrap();
        assert_eq!((other["id"].as_str(), other["used"].as_f64(), other["resets"].as_f64()), (Some("seven_day_claude_and_gpt"), Some(0.25), Some(0.0)));
        assert!(w.iter().any(|w| w["label"] == "Session · Claude and GPT" && w["used"] == 0.0));
        assert!(gemini_windows(&json!({"event": "result"})).is_empty());
        // agy's words when it cannot answer
        assert!(matches!(gemini_failed("Error: Please sign in to continue"), Some(Said::None)));
        assert!(matches!(gemini_failed("Verify your account to continue."), Some(Said::Failed(w)) if w == VERIFY));
        assert!(gemini_failed("something else").is_none());
        // and Gemini sorts between Claude and ChatGPT on the page
        let mut s = Map::new();
        for ai in ["codex", "gemini", "claude"] {
            apply(&mut s, ai, OWN, Said::Probed(vec![]), 1.0);
        }
        let v = shape(&s, 2.0, &|ai: &str, _: &str| Some((ai.to_string(), 1)));
        let order: Vec<&str> = v["accounts"].as_array().unwrap().iter().map(|r| r["ai"].as_str().unwrap()).collect();
        assert_eq!(order, ["claude", "gemini", "codex"]);
    }

    #[test]
    fn the_request_is_the_one_claude_code_knows() {
        let r: Value = serde_json::from_str(&usage_request()).unwrap();
        assert_eq!(r["request"], json!({"subtype": "get_usage", "skip_behaviors": true}));
    }

    /// The real thing, once, on this computer: `cargo test -- limits::tests::live_probe --ignored --nocapture`.
    /// Sends no message (no tokens); prints the windows only.
    #[test]
    #[ignore]
    fn live_probe() {
        for (who, said) in [("claude", probe_claude(None)), ("gemini", probe_gemini(None)), ("codex", probe_codex())] {
            match said {
                Some(Said::Probed(w)) => {
                    for w in w {
                        println!("{who}: {} used {:.2} resets {} length {}", w["label"].as_str().unwrap_or(""), w["used"].as_f64().unwrap_or(-1.0), w["resets"], w["length"]);
                    }
                }
                other => println!("{who}: {other:?}"),
            }
        }
    }

    #[test]
    fn account_spent_and_max_used_check_claude_and_gemini_model_windows() {
        let now = 1_000_000.0;
        let mut store = Map::new();
        apply(
            &mut store,
            "claude",
            OWN,
            Said::Probed(vec![
                window("seven_day", "Weekly", 0.35, now + WEEK, WEEK),
                window("seven_day_opus", "Weekly · Opus", 1.0, now + WEEK, WEEK),
            ]),
            now,
        );
        assert!(!account_spent_in(&store, "claude", OWN, None, now));
        assert!(!account_spent_in(&store, "claude", OWN, Some("claude-sonnet-4-6"), now));
        assert!(account_spent_in(&store, "claude", OWN, Some("claude-opus-4-6"), now));
        assert_eq!(max_used_in(&store, "claude", OWN, Some("claude-sonnet-4-6"), now), Some(0.35));
        assert_eq!(max_used_in(&store, "claude", OWN, Some("claude-opus-4-6"), now), Some(1.0));

        apply(
            &mut store,
            "gemini",
            "gemini-2-cg",
            Said::Probed(vec![
                window("seven_day", "Weekly", 0.12, now + WEEK, WEEK),
                window("five_hour_claude_and_gpt", "Session · Claude and GPT", 1.0, now + SESSION, SESSION),
            ]),
            now,
        );
        assert!(!account_spent_in(&store, "gemini", "gemini-2-cg", Some("gemini-3-pro"), now));
        assert!(account_spent_in(&store, "gemini", "gemini-2-cg", Some("claude-sonnet-4-6-thinking"), now));
        assert_eq!(max_used_in(&store, "gemini", "gemini-2-cg", Some("gemini-3-pro"), now), Some(0.12));

        let mut test_dir = paths::test_dir("limits-mark-exhausted");
        let _ = std::fs::remove_dir_all(&test_dir);
        std::fs::create_dir_all(&test_dir).unwrap();
        test_dir.push("marker");
        let now_real = paths::now_secs();
        mark_exhausted("gemini", Some("gemini-2-ex"), None, now_real + 3600.0);
        assert!(account_spent("gemini", Some("gemini-2-ex"), None, now_real));
        forget("gemini", "gemini-2-ex");
    }
}
