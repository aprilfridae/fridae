//! Plan usage limits per (AI, account), persisted in `<work>/limits.json` via background probes and turn events.

use std::io::{BufRead, BufReader};

use crate::prelude::*;

static LOCK: Mutex<()> = Mutex::new(());

pub const OWN: &str = "own";
pub const EVERY: Duration = secs(300);
pub const RETRY: Duration = secs(30);
const PROBE_WAIT: Duration = secs(45);
const VERIFY: &str = "Google wants this Gemini account verified before it can be used.";

const HOUR: f64 = 3600.0;
const SESSION: f64 = 5.0 * HOUR;
const WEEK: f64 = 7.0 * 24.0 * HOUR;
const MONTH: f64 = 30.0 * 24.0 * HOUR;

fn file() -> PathBuf { paths::work("limits.json") }
pub(crate) fn store_ai(ai: &str) -> &str { if ai == "chatgpt" { "codex" } else { ai } }
fn accounts_ai(ai: &str) -> &str { if ai == "codex" { "chatgpt" } else { ai } }
fn key(ai: &str, account: &str) -> String { format!("{}:{account}", store_ai(ai)) }
fn is_spent(w: &Value) -> bool { w["used"].as_f64().is_some_and(|u| u >= 0.99) }
fn active_window(w: &Value, now: f64) -> bool { w["resets"].as_f64().is_none_or(|r| r <= 0.0 || r > now) }

fn window(id: &str, label: &str, used: f64, resets: f64, length: f64) -> Value {
    json!({"id": id, "label": label, "used": used.clamp(0.0, 1.0),
           "resets": if resets.is_finite() && resets > 0.0 { resets.round() } else { 0.0 }, "length": length})
}

fn claude_named(id: &str) -> Option<(&'static str, f64)> {
    Some(match id {
        "five_hour" => ("Session", SESSION),
        "seven_day" => ("Weekly", WEEK),
        "seven_day_opus" => ("Weekly · Opus", WEEK),
        "seven_day_sonnet" => ("Weekly · Sonnet", WEEK),
        _ => return None,
    })
}

fn scoped_id(name: &str) -> String {
    let token: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("seven_day_{}", token.trim_matches('_'))
}

pub fn iso_secs(s: &str) -> Option<f64> {
    let s = s.trim();
    let b = s.as_bytes();
    if !s.is_ascii() || b.len() < 19 || b[4] != b'-' || b[7] != b'-'
        || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':'
    {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s[r].parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 { return None; }
    let (mut rest, mut frac) = (&s[19..], 0.0);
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
    Some((crate::civil::days(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset) as f64 + frac)
}

fn share(used: &Value, limit: &Value) -> Option<f64> {
    let (u, l) = (used.as_f64()?, limit.as_f64()?);
    (u.is_finite() && l.is_finite() && u >= 0.0 && l > 0.0).then(|| (u / l).min(1.0))
}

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
    if e["is_enabled"] != true { return None; }
    share(&e["used_credits"], &e["monthly_limit"])
        .or_else(|| e["utilization"].as_f64().filter(|u| u.is_finite() && *u >= 0.0).map(|u| (u / 100.0).min(1.0)))
}

pub fn claude_usage_windows(resp: &Value) -> Option<Vec<Value>> {
    let r = &resp["rate_limits"];
    if resp["rate_limits_available"] != true || !r.is_object() { return None; }
    let mut out = Vec::new();
    for id in ["five_hour", "seven_day", "seven_day_opus", "seven_day_sonnet"] {
        let w = &r[id];
        let Some(used) = w["utilization"].as_f64().filter(|u| u.is_finite()) else { continue };
        let (label, length) = claude_named(id).unwrap_or_default();
        out.push(window(id, label, used / 100.0, w.str("resets_at").and_then(iso_secs).unwrap_or(0.0), length));
    }
    for m in r.items("model_scoped") {
        let (Some(name), Some(used)) = (
            m.filled("display_name"),
            m["utilization"].as_f64().filter(|u| u.is_finite()),
        ) else { continue };
        let id = scoped_id(name);
        if out.iter().any(|w| w["id"] == id.as_str()) { continue; }
        let mut w = window(&id, &format!("Weekly · {name}"), used / 100.0, m.str("resets_at").and_then(iso_secs).unwrap_or(0.0), WEEK);
        w["scoped"] = json!(true);
        out.push(w);
    }
    if let Some(p) = spend_share(r) {
        out.push(window("monthly_spend", "Monthly spend", p, 0.0, MONTH));
    }
    Some(out)
}

pub fn event_windows(event: &Value, known: &[Value]) -> Vec<Value> {
    let info = &event["rate_limit_info"];
    let mut found: Vec<(String, f64, f64)> = info["unifiedWindows"]
        .as_object().into_iter().flatten()
        .filter_map(|(k, w)| Some((k.clone(), w["utilization"].as_f64()?, w.float("resetsAt"))))
        .collect();
    if let (Some(key), Some(u)) = (info.str("rateLimitType"), info["utilization"].as_f64())
        && !found.iter().any(|(k, ..)| k == key)
    {
        found.push((key.to_string(), u, info.float("resetsAt")));
    }
    let mut out = Vec::new();
    for (key, used, resets) in found {
        if !used.is_finite() || used < 0.0 { continue; }
        if let Some((label, length)) = claude_named(&key) {
            out.push(window(&key, label, used, resets, length));
        } else if key == "seven_day_overage_included"
            && let Some(k) = known.iter().find(|w| w["scoped"] == true)
        {
            let mut w = window(k.text("id"), k.text("label"), used, resets, WEEK);
            w["scoped"] = json!(true);
            out.push(w);
        }
    }
    out
}

pub fn codex_windows(result: &Value) -> Vec<Value> {
    let main = &result["rateLimits"];
    let by_id = &result["rateLimitsByLimitId"];
    let main_id = main.str("limitId").unwrap_or("codex");
    let mut out = if main_id == "codex" && main.is_object() { codex_snapshot(main) } else { codex_snapshot(&by_id["codex"]) };
    // An extra model's snapshot must not exhaust every model on this plan.
    for (model, snap) in by_id.as_object().into_iter().flatten() {
        if model == "codex" || model.is_empty() { continue; }
        for mut w in codex_snapshot(snap) {
            w["id"] = json!(format!("{}_model_{model}", w.text("id")));
            w["label"] = json!(format!("{} · {model}", w.text("label")));
            out.push(w);
        }
    }
    out
}

fn codex_snapshot(snap: &Value) -> Vec<Value> {
    let monthly = matches!(snap.str("planType"), Some("free" | "go"));
    let mut out = Vec::new();
    for (pos, fallback) in [("primary", if monthly { MONTH } else { SESSION }), ("secondary", WEEK)] {
        let w = &snap[pos];
        let Some(used) = w["usedPercent"].as_f64().filter(|u| u.is_finite()) else { continue };
        let length = w["windowDurationMins"].as_f64().filter(|m| *m > 0.0).map(|m| m * 60.0).unwrap_or(fallback);
        let (id, label) = if length >= MONTH - 2.0 * 86_400.0 { ("monthly", "Monthly") }
            else if length >= WEEK - 86_400.0 { ("seven_day", "Weekly") }
            else if (length - SESSION).abs() < 1.0 { ("five_hour", "Session") }
            else { ("session", "Session") };
        if !out.iter().any(|o: &Value| o["id"] == id) {
            out.push(window(id, label, used / 100.0, w.float("resetsAt"), length));
        }
    }
    out
}

pub fn gemini_windows(line: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for g in line["command"]["data"].items("groups") {
        let buckets: Vec<&Value> = g.items("buckets").collect();
        let resets = |b: &Value| b.str("reset_time").and_then(iso_secs).filter(|t| *t > 0.0).unwrap_or(0.0);
        let name = g.text("name").trim();
        let gemini = name.eq_ignore_ascii_case("gemini models") || name.eq_ignore_ascii_case("gemini");
        if !gemini && buckets.iter().all(|b| b["remaining_fraction"].as_f64().is_none_or(|r| r >= 1.0) && resets(b) == 0.0) {
            continue;
        }
        let short = name.strip_suffix(" models").or_else(|| name.strip_suffix(" Models")).unwrap_or(name).trim();
        for b in buckets {
            let Some(left) = b["remaining_fraction"].as_f64().filter(|r| r.is_finite()) else { continue };
            let (id, label, length) = match b.str("window") {
                Some("5h") => ("five_hour", "Session", SESSION),
                Some("weekly") => ("seven_day", "Weekly", WEEK),
                _ => continue,
            };
            let (id, label) = if gemini {
                (id.to_string(), label.to_string())
            } else {
                (format!("{id}_{}", scoped_id(short).trim_start_matches("seven_day_")), format!("{label} · {short}"))
            };
            if !out.iter().any(|o: &Value| o["id"] == id.as_str()) {
                out.push(window(&id, &label, 1.0 - left, resets(b), length));
            }
        }
    }
    out
}

/// Grok Bot's weekly pool, as `DashboardService/GetCurrentPeriodUsage` reports it (`totalPercentUsed` is a percentage,
/// 0–100) with the cycle's reset time and length; `GetPlanInfo` supplies the reset time when the period has none.
/// Empty when the pool's percentage is missing (the route changed or did not answer with numbers).
pub fn grokbot_windows(period: &Value, plan: &Value, now: f64) -> Vec<Value> {
    let Some(used) = period["planUsage"]["totalPercentUsed"].as_f64().filter(|u| u.is_finite() && *u >= 0.0) else { return Vec::new() };
    let ms = |v: &Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())).filter(|t| t.is_finite() && *t > 0.0).map(|t| t / 1000.0);
    let start = ms(&period["billingCycleStart"]);
    let end = ms(&period["billingCycleEnd"]).or_else(|| ms(&plan["planInfo"]["includedUsageResetsAt"]));
    let length = start.zip(end).filter(|(s, e)| e > s).map_or(WEEK, |(s, e)| e - s);
    let resets = end.filter(|e| *e > now).unwrap_or(0.0);
    vec![window("weekly", "Weekly", used / 100.0, resets, length)]
}

/// The plan a Grok Bot seat has (for its account's name), empty when the plan route did not say.
pub fn grokbot_plan(plan: &Value) -> String {
    plan["planInfo"]["planName"].as_str().unwrap_or("").trim().to_string()
}

#[derive(Debug, Clone)]
pub enum Said {
    Probed(Vec<Value>),
    /// Probed windows for an account whose name comes with the probe (Grok Bot names its plan).
    ProbedAs(Vec<Value>, String),
    None,
    Failed(String),
    Event(Value),
}

pub fn apply(store: &mut Object, ai: &str, account: &str, said: Said, now: f64) {
    let k = key(ai, account);
    let entry = || json!({"ai": ai, "account": account, "checked": 0, "windows": []});
    match said {
        Said::None => { store.remove(&k); }
        Said::Probed(windows) => { store.insert(k, json!({"ai": ai, "account": account, "checked": now.round(), "windows": windows})); }
        Said::ProbedAs(windows, label) => { store.insert(k, json!({"ai": ai, "account": account, "label": label, "checked": now.round(), "windows": windows})); }
        Said::Failed(why) => { store.entry(k).or_insert_with(entry)["error"] = json!(why); }
        Said::Event(event) => {
            let mut all = store.get(&k).and_then(|e| e["windows"].as_array().cloned()).unwrap_or_default();
            let new = event_windows(&event, &all);
            if new.is_empty() { return; }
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

static STORE_CACHE: Mutex<Option<(PathBuf, crate::store_util::FileSig, Arc<Object>)>> = Mutex::new(None);
static EMPTY_STORE: LazyLock<Arc<Object>> = LazyLock::new(|| Arc::new(Map::new()));
static WATCH_WAKE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
static WATCH_ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCH_FORCE: AtomicBool = AtomicBool::new(false);
static WATCH_PARKED: AtomicBool = AtomicBool::new(false);
static LAST_PROBE: Mutex<Option<Instant>> = Mutex::new(None);

pub fn wake_watch() {
    let _g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    WATCH_ACTIVE.set(true);
    WATCH_FORCE.set(true);
    WATCH_WAKE.1.notify_all();
}

pub fn note_activity() {
    let _g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    WATCH_ACTIVE.set(true);
    if WATCH_PARKED.get() { WATCH_WAKE.1.notify_all(); }
}

pub fn stale(max_age: Duration) -> bool {
    lock(&LAST_PROBE).is_none_or(|t| t.elapsed() >= max_age)
}

fn probe_remaining(max_age: Duration) -> Option<Duration> {
    let elapsed = (*lock(&LAST_PROBE))?.elapsed();
    max_age.checked_sub(elapsed).filter(|d| !d.is_zero())
}

// These providers share quota within a group of models, not between groups.
pub(crate) fn quota_pool(ai: &str, model: Option<&str>) -> Option<&'static str> {
    let model = model.unwrap_or_default();
    match ai {
        "gemini" if model.starts_with("claude") || model.starts_with("gpt") => Some("claude_and_gpt"),
        "gemini" => Some("gemini"),
        "opencode" if model.starts_with("opencode-go/") => Some("opencode_go"),
        "opencode" if model.starts_with("opencode/") => Some("opencode_free"),
        _ => None,
    }
}

pub fn window_applies(window: &Value, pinned_model: Option<&str>) -> bool {
    let id = window.text("id");
    if matches!(id, "five_hour" | "seven_day" | "monthly" | "session" | "primary" | "secondary") || !id.contains('_') {
        return true;
    }
    let Some(pm) = pinned_model.trimmed() else { return false };
    if let Some((_, model)) = id.split_once("_model_") {
        return model.eq_ignore_ascii_case(pm);
    }
    if id.ends_with("_claude_and_gpt") { return quota_pool("gemini", Some(pm)) == Some("claude_and_gpt"); }
    if id.ends_with("_opencode_go") || id.ends_with("_opencode_free") {
        return quota_pool("opencode", Some(pm)).is_some_and(|pool| id.ends_with(pool));
    }
    // Match family words, excluding the common provider name (Claude Opus ≠ Claude Sonnet).
    let family = id.strip_prefix("seven_day_").or_else(|| id.strip_prefix("five_hour_")).unwrap_or(id);
    pm.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3 && !matches!(t.to_ascii_lowercase().as_str(), "claude" | "gemini" | "gpt" | "pro" | "max" | "high" | "low" | "mini" | "fast"))
        .any(|t| family.split('_').any(|word| word.eq_ignore_ascii_case(t)))
}

fn applies_to(ai: &str, w: &Value, model: Option<&str>) -> bool {
    if ai == "gemini" && matches!(w.str("id"), Some("five_hour" | "seven_day")) {
        return quota_pool(ai, model) == Some("gemini");
    }
    window_applies(w, model)
}

pub fn account_spent_in(store: &Object, ai: &str, account: &str, model: Option<&str>, now: f64) -> bool {
    store.get(&key(ai, account)).and_then(|e| e["windows"].as_array()).is_some_and(|ws| {
        ws.iter().any(|w| applies_to(ai, w, model) && is_spent(w) && active_window(w, now))
    })
}

pub fn account_spent(ai: &str, account: Option<&str>, model: Option<&str>, now: f64) -> bool {
    account_spent_in(&read_arc(), ai, account.unwrap_or(OWN), model, now)
}

pub fn max_used_in(store: &Object, ai: &str, account: &str, model: Option<&str>, now: f64) -> Option<f64> {
    store.get(&key(ai, account))?.get("windows")?.as_array()?.iter()
        .filter(|w| applies_to(ai, w, model) && active_window(w, now))
        .filter_map(|w| w["used"].as_f64())
        .reduce(f64::max)
}

pub fn max_used(ai: &str, account: Option<&str>, model: Option<&str>, now: f64) -> Option<f64> {
    max_used_in(&read_arc(), ai, account.unwrap_or(OWN), model, now)
}

pub fn mark_exhausted(ai: &str, account: Option<&str>, model: Option<&str>, resets: f64) {
    let now = paths::now_secs();
    let acct = account.unwrap_or(OWN);
    let session = resets > now && (resets - now) <= 6.0 * HOUR;
    let (base, label, length) = if session { ("five_hour", "Session", SESSION) } else { ("seven_day", "Weekly", WEEK) };
    let pool = quota_pool(ai, model);
    let name = match pool {
        Some("claude_and_gpt") => Some("Claude and GPT"),
        Some("opencode_go") => Some("OpenCode Go"),
        Some("opencode_free") => Some("OpenCode free"),
        _ => None,
    };
    let (id, label) = match (pool, name) {
        (Some(pool), Some(name)) => (format!("{base}_{pool}"), format!("{label} · {name}")),
        _ => (base.to_string(), label.to_string()),
    };
    let fresh = window(&id, &label, 1.0, resets, length);
    mutate_store(|store| {
        let entry = store.entry(key(ai, acct)).or_insert_with(|| json!({"ai": store_ai(ai), "account": acct, "checked": now.round(), "windows": []}));
        if !entry["windows"].is_array() { entry["windows"] = json!([]); }
        if let Some(ws) = entry["windows"].as_array_mut() {
            match ws.iter_mut().find(|w| w["id"] == id) {
                Some(ex) => {
                    ex["used"] = json!(1.0);
                    if resets.is_finite() && resets > 0.0 { ex["resets"] = json!(resets.round()); }
                }
                None => ws.push(fresh),
            }
        }
        entry["checked"] = json!(now.round());
        (true, ())
    });
}

pub fn gemini_spent_in(store: &Object, account: &str, now: f64) -> bool {
    account_spent_in(store, "gemini", account, None, now)
}

pub fn recently_reset_at(ai: &str, account: Option<&str>, now: f64) -> f64 {
    let store = read_arc();
    let Some(ws) = store.get(&key(ai, account.unwrap_or(OWN))).and_then(|e| e["windows"].as_array()) else { return 0.0 };
    if ws.iter().any(|w| is_spent(w) && active_window(w, now)) { return 0.0; }
    ws.iter()
        .filter(|w| is_spent(w) && w["resets"].as_f64().is_some_and(|r| r > 0.0 && r <= now))
        .filter_map(|w| w["resets"].as_f64())
        .fold(0.0, f64::max)
}

fn read_arc() -> Arc<Object> {
    let path = file();
    let sig = crate::store_util::FileSig::of(&path);
    if !sig.exists {
        *lock(&STORE_CACHE) = None;
        return EMPTY_STORE.clone();
    }
    if !(cfg!(test) && sig.coarse_and_recent()) {
        let guard = lock(&STORE_CACHE);
        if let Some(hit) = guard.as_ref().filter(|c| c.0 == path && c.1 == sig) {
            return hit.2.clone();
        }
    }
    let map = Arc::new(
        fs::read(&path).ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["accounts"].as_object().cloned())
            .unwrap_or_default(),
    );
    *lock(&STORE_CACHE) = Some((path, sig, map.clone()));
    map
}

fn read() -> Object {
    (*read_arc()).clone()
}

fn write(store: &Object) {
    let path = file();
    let _ = crate::store_util::atomic_write_json_fast(&path, &json!({"accounts": store}), false);
    *lock(&STORE_CACHE) = Some((path.clone(), crate::store_util::FileSig::of(&path), Arc::new(store.clone())));
}

fn mutate_store<R>(f: impl FnOnce(&mut Object) -> (bool, R)) -> R {
    let _guard = lock(&LOCK);
    let mut store = read();
    let (dirty, out) = f(&mut store);
    if dirty { write(&store); }
    out
}

pub fn note(ai: &str, account: &str, said: Said) {
    let now = paths::now_secs();
    let acct_opt = (account != OWN).then_some(account);
    let acc_ai = accounts_ai(ai);
    let was_used_up = accounts::used_until_of(acc_ai, acct_opt, now).is_some();
    let (had_exhausted, now_clear, gemini_flipped) = mutate_store(|store| {
        let k = key(ai, account);
        let had = store.get(&k).and_then(|e| e["windows"].as_array()).is_some_and(|ws| ws.iter().any(is_spent));
        let spent_before = gemini_spent_in(store, account, now);
        let check_reset = matches!(said, Said::Probed(_) | Said::ProbedAs(..) | Said::Event(_));
        apply(store, store_ai(ai), account, said, now);
        let flipped = ai == "gemini" && spent_before != gemini_spent_in(store, account, now);
        let clear = check_reset && store.get(&k).and_then(|e| e["windows"].as_array())
            .is_some_and(|ws| !ws.is_empty() && ws.iter().all(|w| w["used"].as_f64().is_some_and(|u| u < 0.95)));
        (true, (had, clear, flipped))
    });
    if (was_used_up || had_exhausted) && now_clear {
        accounts::mark_reset_of(acc_ai, acct_opt, now);
    }
    #[cfg(not(test))]
    if gemini_flipped {
        let id = acct_opt.map_or_else(|| "gemini".to_string(), |name| accounts::id_of("gemini", name));
        thread::spawn(move || crate::signin::check(&id, true));
    }
    #[cfg(test)]
    let _ = gemini_flipped;
}

pub fn record(event: &Value, account: Option<&str>) {
    let info = &event["rate_limit_info"];
    if info["unifiedWindows"].as_object().is_none_or(|m| m.is_empty()) && info["utilization"].as_f64().is_none() { return; }
    note("claude", account.unwrap_or(OWN), Said::Event(event.clone()));
}

pub fn near(ai: &str, account: &str, share: f64, now: f64) -> Option<String> {
    near_in(&read_arc(), ai, account, share, now)
}

pub fn near_in(store: &Object, ai: &str, account: &str, share: f64, now: f64) -> Option<String> {
    store.get(&key(ai, account))?.get("windows")?.as_array()?.iter()
        .find(|w| w["used"].as_f64().is_some_and(|u| u >= share) && active_window(w, now))
        .map(|w| format!("{}@{}", w.str("id").unwrap_or("limit"), w.float("resets")))
}

fn place(ai: &str, account: &str) -> Option<(String, u8)> {
    let name = match ai { "claude" => "Claude", "gemini" => "Gemini", "codex" => "ChatGPT", "cursor" => "Cursor", "opencode" => "OpenCode", _ => return None };
    let acc_ai = accounts_ai(ai);
    let n = if account == OWN { 1 } else { accounts::position(acc_ai, account)? };
    let id = if account == OWN { acc_ai.to_string() } else { accounts::id_of(acc_ai, account) };
    Some((named(name, crate::signin::who(&id).as_deref(), n), n))
}

fn named(name: &str, who: Option<&str>, n: u8) -> String {
    match who { Some(w) => format!("{name} · {w}"), None => format!("{name} · Account {n}") }
}

pub fn shape(store: &Object, now: f64, place: &dyn Fn(&str, &str) -> Option<(String, u8)>) -> Value {
    let mut rows: Vec<(u8, u8, Value)> = Vec::new();
    for e in store.values() {
        let (Some(ai), Some(account)) = (e.str("ai"), e.str("account")) else { continue };
        // (Grok Bot signs in as the account itself: its plan is the name it goes by)
        let (label, n) = if ai == "grokbot" {
            let plan = e.str("label").unwrap_or("").trim();
            (if plan.is_empty() { "Grok Bot".to_string() } else { format!("Grok Bot · {plan}") }, 1u8)
        } else {
            let Some(placed) = place(ai, account) else { continue };
            placed
        };
        let windows: Vec<Value> = e.items("windows")
            .filter(|w| active_window(w, now))
            .map(|w| json!({"id": w["id"], "label": w["label"], "used": w["used"], "resets": w["resets"], "length": w["length"]}))
            .collect();
        let mut row = json!({"ai": ai, "account": account, "label": label, "checked": e.float("checked"), "windows": windows});
        if let Some(err) = e.str("error").nonempty() { row["error"] = json!(err); }
        let order = ["claude", "gemini", "codex", "cursor", "opencode", "grokbot"].iter().position(|a| *a == ai).unwrap_or(9) as u8;
        rows.push((order, n, row));
    }
    rows.sort_by_key(|(a, n, _)| (*a, *n));
    json!({"accounts": rows.into_iter().map(|(_, _, r)| r).collect::<Vec<_>>()})
}

pub fn state() -> Value {
    shape(&read_arc(), paths::now_secs(), &place)
}

pub(crate) fn ask(mut cmd: Command, input: &[String], wanted: &dyn Fn(&Value) -> bool, limit: Duration, what: &str) -> Result<Value, (String, String)> {
    cmd.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    paths::own_group(&mut cmd);
    let mut child = paths::end_with_app(&mut cmd).map_err(|_| (format!("{what} could not be started."), String::new()))?;
    let pid = child.id();
    crate::procs::record("limits", pid);
    let mut stdin = child.stdin.take();
    if let Some(pipe) = stdin.as_mut() {
        for line in input { let _ = pipe.write_all(line.as_bytes()).and_then(|()| pipe.write_all(b"\n")); }
        let _ = pipe.flush();
    }
    let err_text = Arc::new(Mutex::new(String::new()));
    if let Some(mut err) = child.stderr.take() {
        let keep = err_text.clone();
        thread::spawn(move || {
            let mut all = Vec::new();
            let _ = io::Read::read_to_end(&mut io::Read::take(&mut err, 64 * 1024), &mut all);
            *lock(&keep) = String::from_utf8_lossy(&all).to_string();
            let _ = io::copy(&mut err, &mut io::sink());
        });
    }
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(out) = child.stdout.take() {
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() { break; }
            }
        });
    }
    let until = Instant::now() + limit;
    let answer = loop {
        if agents::shutting() { break Err(String::new()); }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { break Err(format!("{what} did not answer in time.")); }
        match rx.recv_timeout(left.min(millis(200))) {
            Ok(line) => if let Ok(v) = serde_json::from_str::<Value>(&line) && wanted(&v) { break Ok(v); }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break Err(format!("{what} ended without answering.")),
        }
    };
    drop(stdin);
    paths::wait_by(&mut child, Instant::now() + secs(3), || false);
    crate::procs::forget(pid);
    let read_by = Instant::now() + millis(500);
    while Instant::now() < read_by && Arc::strong_count(&err_text) > 1 { sleep(millis(20)); }
    let err = lock(&err_text).clone();
    answer.map_err(|why| (why, err))
}

pub fn usage_request() -> String {
    json!({"type": "control_request", "request_id": "fridae_usage", "request": {"subtype": "get_usage", "skip_behaviors": true}}).to_string()
}

fn probe_command(exe: PathBuf, args: &[&str], ai: &str) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    let dir = paths::work("probe");
    let _ = fs::create_dir_all(&dir);
    cmd.current_dir(dir);
    paths::child_env(&mut cmd, ai);
    cmd
}

// Forced refreshes and retries for other providers also pass through this gate.
// None reserves an account in flight. Never hold the mutex while running the CLI.
#[derive(Default)]
struct ClaudeGate(Mutex<HashMap<String, Option<Instant>>>);

impl ClaudeGate {
    fn run(&self, account: &str, now: impl Fn() -> Instant, probe: impl FnOnce() -> Option<Said>) -> Option<Said> {
        let mut accounts = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let start = now();
        accounts.retain(|_, until| until.is_none_or(|end| end > start));
        if accounts.contains_key(account) { return None; }
        accounts.insert(account.to_owned(), None);
        drop(accounts);

        let result = probe();
        let delay = match result {
            Some(Said::Failed(_) | Said::None) => secs(30 * 60),
            _ => EVERY,
        };
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_owned(), Some(now() + delay));
        result
    }
}

pub fn probe_claude(account: Option<&str>) -> Option<Said> {
    static GATE: LazyLock<ClaudeGate> = LazyLock::new(ClaudeGate::default);
    GATE.run(account.nonempty().unwrap_or(OWN), Instant::now, || read_claude_usage(account))
}

fn read_claude_usage(account: Option<&str>) -> Option<Said> {
    let mut cmd = probe_command(
        paths::find_agent()?,
        &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence",
          "--strict-mcp-config", "--mcp-config", r#"{"mcpServers":{}}"#, "--settings", r#"{"disableAllHooks":true}"#],
        "claude",
    );
    if let Some(h) = agents::claude_home() { cmd.env("HOME", h); }
    if !accounts::env_of(&mut cmd, "claude", account) { return None; }
    let wanted = |v: &Value| v["type"] == "control_response" && v["response"]["request_id"] == "fridae_usage";
    Some(match ask(cmd, &[usage_request()], &wanted, PROBE_WAIT, "Claude Code") {
        Ok(v) if v["response"]["subtype"] == "success" => claude_usage_windows(&v["response"]["response"]).map_or(Said::None, Said::Probed),
        Ok(_) => Said::Failed("Claude Code could not read the usage limits.".into()),
        Err((why, _)) => Said::Failed(why),
    })
}

pub(crate) fn codex_account_request(account: Option<&str>, method: &str, params: Value, wait: Duration) -> Option<Result<Value, (String, String)>> {
    let mut cmd = probe_command(paths::find_codex()?, &["app-server"], "chatgpt");
    if !accounts::env_of(&mut cmd, "chatgpt", account) { return None; }
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "fridae_studios", "title": "Fridae", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": false}}}).to_string(),
        json!({"jsonrpc": "2.0", "method": "initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params}).to_string(),
    ];
    Some(ask(cmd, &input, &|v| v["id"] == 2, wait, "Codex"))
}

pub fn probe_codex(account: Option<&str>) -> Option<Said> {
    Some(match codex_account_request(account, "account/rateLimits/read", Value::Null, PROBE_WAIT)? {
        Ok(v) if v["result"].is_object() => Said::Probed(codex_windows(&v["result"])),
        Ok(v) if v["error"].str("message").is_some_and(|m| m.to_lowercase().contains("auth")) => Said::None,
        Ok(_) => Said::Failed("Codex could not read the usage limits.".into()),
        Err((why, _)) => Said::Failed(why),
    })
}

pub fn probe_gemini(account: Option<&str>) -> Option<Said> {
    let mut cmd = probe_command(paths::find_antigravity()?, &["-p", "/usage", "--output-format", "stream-json"], "gemini");
    if account.is_some() {
        if !accounts::env_of(&mut cmd, "gemini", account) { return None; }
    } else if let Some(h) = crate::antigravity::home_override() {
        cmd.env("HOME", h);
    }
    let home = cmd.get_envs()
        .find(|(k, _)| *k == if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .and_then(|(_, v)| v.map(PathBuf::from))
        .unwrap_or_else(paths::home_dir);
    let began = SystemTime::now();
    let answer = ask(cmd, &[], &|v| v["event"] == "command_result" || v["event"] == "result", secs(30), "Gemini");
    if matches!(&answer, Ok(v) if v["event"] == "command_result") {
        return answer.ok().map(|v| Said::Probed(gemini_windows(&v)));
    }
    if matches!(&answer, Err((why, _)) if why.is_empty()) { return Some(Said::Failed(String::new())); }
    if crate::antigravity::log_asks_to_verify(&home, began) { return Some(Said::Failed(VERIFY.into())); }
    Some(match answer {
        Err((why, err)) => gemini_failed(&err).unwrap_or(Said::Failed(why)),
        Ok(_) => Said::Failed("Gemini could not read the usage limits.".into()),
    })
}

fn gemini_failed(err: &str) -> Option<Said> {
    if crate::signin::asks_to_verify(err) { return Some(Said::Failed(VERIFY.into())); }
    let low = err.to_lowercase();
    ["please sign in", "not authenticated", "authentication required", "login required"]
        .iter().any(|p| low.contains(p)).then_some(Said::None)
}

/// Grok Bot's weekly pool, read with the sign-in its Bots use. Signed out removes the row; a route that fails or
/// changes leaves the last numbers with its error rather than pretending the pool is empty.
pub fn probe_grokbot() -> Option<Said> {
    if !crate::bots::grok::signed() { return Some(Said::None); }
    Some(match crate::bots::grok::usage() {
        Ok((period, plan)) => {
            let windows = grokbot_windows(&period, &plan, paths::now_secs());
            if windows.is_empty() { Said::Failed("Grok Bot did not report its usage.".into()) }
            else { Said::ProbedAs(windows, grokbot_plan(&plan)) }
        }
        Err(why) => Said::Failed(why),
    })
}

pub fn probe_all() -> bool {
    let mut ok = true;
    let mut keep = |ai: &str, account: &str, said: Option<Said>| {
        let Some(said) = said else { return };
        if agents::shutting() { return; }
        if let Said::Failed(why) = &said {
            if why.is_empty() { return; }
            ok = false;
        }
        note(ai, account, said);
    };
    let mut probe_multi = |ai: &str, probe: fn(Option<&str>) -> Option<Said>| -> bool {
        if agents::shutting() { return false; }
        let acc_ai = accounts_ai(ai);
        keep(ai, OWN, probe(None));
        for name in accounts::list(acc_ai) {
            if agents::shutting() { return false; }
            if accounts::signed_out_of(acc_ai, &name) {
                note(ai, &name, Said::None);
            } else {
                keep(ai, &name, probe(Some(&name)));
            }
        }
        true
    };
    if !probe_multi("claude", probe_claude) || !probe_multi("gemini", probe_gemini) || !probe_multi("codex", probe_codex) { return false; }
    keep("grokbot", OWN, probe_grokbot());
    *lock(&LAST_PROBE) = Some(Instant::now());
    ok
}

pub fn forget(ai: &str, account: &str) {
    mutate_store(|store| (store.remove(&key(ai, account)).is_some(), ()));
}

fn any_exhausted() -> bool {
    let now = paths::now_secs();
    let mut active = HashSet::new();
    for ai in accounts::AIS {
        active.insert(key(ai, OWN));
        if accounts::used_until_of(ai, None, now).is_some() { return true; }
        for name in accounts::list(ai) {
            if accounts::used_until_of(ai, Some(&name), now).is_some() { return true; }
            active.insert(key(ai, &name));
        }
    }
    read().iter().filter(|(k, _)| active.contains(*k))
        .any(|(_, e)| e["windows"].as_array().is_some_and(|ws| ws.iter().any(|w| is_spent(w) && active_window(w, now))))
}

pub fn watch() {
    {
        let g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        if !WATCH_ACTIVE.replace(false)
            && !WATCH_FORCE.get()
            && !agents::shutting()
        {
            drop(WATCH_WAKE.1.wait_timeout(g, secs(12)));
        }
    }
    let (mut fails, mut wait) = (0u32, EVERY);
    while !agents::shutting() {
        let forced = WATCH_FORCE.replace(false);
        if !forced && let Some(sleep_for) = probe_remaining(wait) {
            if !sleep_for.is_zero() {
                let g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
                if !WATCH_FORCE.get()
                    && !agents::shutting()
                {
                    drop(WATCH_WAKE.1.wait_timeout(g, sleep_for));
                }
            }
            continue;
        }
        wait = if probe_all() { fails = 0; EVERY } else { fails += 1; RETRY.saturating_mul(1 << (fails - 1).min(6)).min(EVERY) };
        let g = WATCH_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        let active = WATCH_ACTIVE.replace(false)
            || agents::agents().iter().any(|a| a.busy()) || any_exhausted() || fails > 0;
        if active {
            if !wait.is_zero() && !WATCH_FORCE.get() && !agents::shutting() {
                drop(WATCH_WAKE.1.wait_timeout(g, wait));
            }
        } else {
            WATCH_PARKED.set(true);
            if !WATCH_ACTIVE.get()
                && !WATCH_FORCE.get()
                && !agents::shutting()
            {
                drop(WATCH_WAKE.1.wait(g));
            }
            WATCH_PARKED.set(false);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn claude_probe_gate_covers_forced_refreshes_and_errors() {
        let gate = ClaudeGate::default();
        let now = Instant::now();
        let probe = || Some(Said::Probed(vec![]));
        assert!(gate.run(OWN, || now, || {
            assert!(gate.run(OWN, || now, probe).is_none());
            Some(Said::Failed("403".into()))
        }).is_some());
        assert!(gate.run(OWN, || now + Duration::from_secs(1799), probe).is_none());
        assert!(gate.run(OWN, || now + Duration::from_secs(1800), probe).is_some());
        assert!(gate.run("second", || now, probe).is_some());
        assert!(gate.run("second", || now + Duration::from_secs(299), probe).is_none());
        assert!(gate.run("second", || now + EVERY, probe).is_some());
    }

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
        // Primary Gemini models stay present at 100% left even when Claude and GPT is used, so the GPT pool never replaces Gemini's weekly window.
        let mut fresh_gemini = line.clone();
        for b in fresh_gemini["command"]["data"]["groups"][0]["buckets"].as_array_mut().unwrap() {
            b["remaining_fraction"] = json!(1.0);
            b["reset_time"] = json!("1970-01-01T00:00:00Z");
        }
        fresh_gemini["command"]["data"]["groups"][1]["buckets"][0]["remaining_fraction"] = json!(0.2);
        let w = gemini_windows(&fresh_gemini);
        let gem_week = w.iter().find(|x| x["id"] == "seven_day").expect("primary Gemini weekly window kept at 100%");
        assert_eq!((gem_week["label"].as_str(), gem_week["used"].as_f64()), (Some("Weekly"), Some(0.0)));
        assert!(w.iter().any(|x| x["id"] == "seven_day_claude_and_gpt" && (x["used"].as_f64().unwrap() - 0.8).abs() < 1e-9));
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

    #[test]
    fn separate_quota_pools_do_not_block_each_other() {
        let now = paths::now_secs();
        for (ai, full, related, available) in [
            ("gemini", "claude-opus-5-high", "gpt-oss-120b-medium", "gemini-4-neon-high"),
            ("gemini", "gemini-4-neon-high", "gemini-3-flash", "claude-sonnet-4"),
            ("opencode", "opencode-go/glm-5.3", "opencode-go/deepseek-v4.1-flash", "opencode/free"),
            ("opencode", "opencode/free", "opencode/other", "opencode-go/glm-5.3"),
        ] {
            let acct = "test-pools";
            mark_exhausted(ai, Some(acct), Some(full), now + HOUR);
            assert!(account_spent(ai, Some(acct), Some(related), now), "{full} → {related}");
            assert!(!account_spent(ai, Some(acct), Some(available), now), "{full} → {available}");
            assert!(!account_spent(ai, Some(acct), Some(full), now + HOUR + 1.0));
            forget(ai, acct);

            crate::accounts::stand_in(false, false);
            crate::accounts::mark_used_for(ai, None, Some(full), now + HOUR);
            assert!(!crate::accounts::slots_for(ai, &[], Some(related), now)[0]);
            assert!(crate::accounts::slots_for(ai, &[], Some(available), now)[0]);
            crate::accounts::mark_reset_of(ai, None, now);
            assert!(crate::accounts::slots_for(ai, &[], Some(full), now)[0]);
        }
    }

    #[test]
    fn model_names_do_not_match_on_provider_or_version_alone() {
        let w = window("seven_day_claude_opus", "Weekly · Claude Opus", 1.0, WEEK, WEEK);
        assert!(window_applies(&w, Some("opus")));
        assert!(!window_applies(&w, Some("claude-sonnet-4")));
        let r = json!({"rateLimitsByLimitId": {
            "codex": {"primary": {"usedPercent": 12.0}},
            "gpt-5.3-codex-spark": {"primary": {"usedPercent": 100.0}}
        }});
        let mut store = Map::new();
        apply(&mut store, "codex", OWN, Said::Probed(codex_windows(&r)), 1.0);
        assert!(account_spent_in(&store, "chatgpt", OWN, Some("gpt-5.3-codex-spark"), 1.0));
        assert_eq!(max_used_in(&store, "chatgpt", OWN, Some("gpt-5.3-codex"), 1.0), Some(0.12));
        assert_eq!(max_used_in(&store, "chatgpt", OWN, None, 1.0), Some(0.12));
    }

    #[test]
    fn chatgpt_and_codex_share_limit_keys_for_multi_account() {
        let _g = crate::accounts::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::accounts::stand_in_tagged("cg2");
        let acct = "chatgpt-2-cg2";
        assert_eq!(key("chatgpt", OWN), "codex:own");
        assert_eq!(key("chatgpt", acct), format!("codex:{acct}"));
        let now = 2_000_000.0;
        let mut store = Map::new();
        apply(&mut store, "codex", acct, Said::Probed(vec![window("five_hour", "Session", 1.0, now + SESSION, SESSION)]), now);
        assert!(account_spent_in(&store, "chatgpt", acct, None, now));
        assert_eq!(max_used_in(&store, "chatgpt", acct, None, now), Some(1.0));
        let (label, n) = place("codex", acct).expect("second ChatGPT account resolves in Usage");
        assert_eq!(n, 2);
        assert!(label.starts_with("ChatGPT · "), "{label}");
        crate::accounts::stand_in(false, false);
    }

    #[test]
    fn grok_bots_weekly_pool_is_read_as_a_fraction_with_its_reset_and_plan() {
        let period = json!({"billingCycleStart": "1798368031363", "billingCycleEnd": "1798972831363", "planUsage": {"totalPercentUsed": 0.5417}});
        let plan = json!({"planInfo": {"planName": "Premium", "includedUsagePeriod": "INCLUDED_USAGE_PERIOD_WEEKLY", "includedUsageResetsAt": "1798972831363"}});
        let ws = grokbot_windows(&period, &plan, 1_798_500_000.0);
        assert_eq!(ws.len(), 1);
        assert_eq!((ws[0]["id"].as_str(), ws[0]["label"].as_str()), (Some("weekly"), Some("Weekly")));
        assert!((ws[0]["used"].as_f64().unwrap() - 0.005417).abs() < 1e-9, "percent 0.5417 -> fraction 0.005417: {}", ws[0]);
        assert_eq!((ws[0]["resets"].as_f64(), ws[0]["length"].as_f64()), (Some(1_798_972_831.0), Some(WEEK)));
        assert_eq!(grokbot_plan(&plan), "Premium");
        // the reset time falls back to the plan; without either cycle time the window is still a week
        let bare = grokbot_windows(&json!({"planUsage": {"totalPercentUsed": 12.0}}), &Value::Null, 5.0);
        assert_eq!(bare[0]["used"], json!(0.12));
        assert_eq!((bare[0]["resets"].as_f64(), bare[0]["length"].as_f64()), (Some(0.0), Some(WEEK)));
        assert_eq!(grokbot_plan(&Value::Null), "");
        // a changed route without a percentage is an error to report, not a 0% pool
        assert!(grokbot_windows(&json!({"planUsage": {}}), &plan, 0.0).is_empty());
        assert!(grokbot_windows(&Value::Null, &plan, 0.0).is_empty());
    }

    #[test]
    fn grok_bot_appears_in_usage_as_its_own_plan_and_keeps_its_numbers_when_the_probe_fails() {
        let mut s = Map::new();
        apply(&mut s, "claude", OWN, Said::Probed(vec![window("seven_day", "Weekly", 0.1, 3000.0, WEEK)]), 1000.0);
        apply(&mut s, "grokbot", OWN, Said::ProbedAs(vec![window("weekly", "Weekly", 0.005417, 1_798_972_831.0, WEEK)], "Premium".into()), 1000.0);
        let place = |ai: &str, _account: &str| -> Option<(String, u8)> { (ai == "claude").then(|| ("Claude · Account 1".to_string(), 1)) };
        let v = shape(&s, 2000.0, &place);
        let rows = v["accounts"].as_array().unwrap();
        assert_eq!(rows.iter().map(|r| r["ai"].as_str().unwrap()).collect::<Vec<_>>(), vec!["claude", "grokbot"]);
        assert_eq!(rows[1]["label"], json!("Grok Bot · Premium"));
        assert_eq!(rows[1]["windows"], json!([{"id": "weekly", "label": "Weekly", "used": 0.005417, "resets": 1_798_972_831.0, "length": 604_800.0}]));
        // a failing route keeps the last numbers and says why in the row
        apply(&mut s, "grokbot", OWN, Said::Failed("Grok Bot did not report its usage (error 404).".into()), 1500.0);
        let v = shape(&s, 2000.0, &place);
        assert_eq!(v["accounts"][1]["error"], json!("Grok Bot did not report its usage (error 404)."));
        assert_eq!(v["accounts"][1]["windows"].as_array().unwrap().len(), 1);
        // a plan route that did not answer still names the account plainly
        apply(&mut s, "grokbot", OWN, Said::ProbedAs(vec![window("weekly", "Weekly", 0.5, 3000.0, WEEK)], String::new()), 1600.0);
        let v = shape(&s, 2000.0, &place);
        assert_eq!((v["accounts"][1]["label"].as_str(), v["accounts"][1].get("error")), (Some("Grok Bot"), None));
    }
}
