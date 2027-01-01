//! The apps that Bots may use: Gmail, Slack, Notion and so on. The engine connects them through Composio, which keeps the sign-in of
//! every app: fridae and the Bots never see a password or a token of one. The user signs in to Composio once, then to each app on
//! that app's own page, all from fridae's page (`ui/src/apps`). Composio's key stays between this program and the engine: it is in no
//! answer, event or log of fridae's.
//!
//! Two things of the engine's are put right here. Signing in again to an account that has run out makes a second one under a changed
//! name and leaves the dead one, and a sign-in that nobody finished stays for good. What fridae began is in a small file (ids and
//! names only), so both are tidied, also after a restart.
use super::talk::{CHIEF, all, ask};
use crate::manager;
use crate::prelude::*;
use serde::{Deserialize, Serialize};

/// As long as the page for it may be used.
const SIGN_IN: Duration = secs(11 * 60);
/// A sign-in to an app that is not done by then never will be.
const GIVEN_UP: f64 = 15.0 * 60.0;
const LOOKS: Duration = secs(5);
const LABEL_MOST: usize = 40;

// --------------------------------------------------------------------------------------------- the one sign-in to Composio

#[derive(Default)]
struct Sign { gen_: u64, /// the page to do it on, while that is open
    url: String, error: String }
static SIGN: Mutex<Sign> = Mutex::new(Sign { gen_: 0, url: String::new(), error: String::new() });

/// A page to sign in on, as the engine gives it: Composio's own and nobody else's.
fn page(url: &str) -> Result<String> {
    let host = url.strip_prefix("https://").map(|r| r.split(['/', '?', '#']).next().unwrap_or_default()).unwrap_or_default();
    if !host.is_plain("-.") || !(host == "composio.dev" || host.ends_with(".composio.dev")) { bail!("The page to sign in on is not one of Composio's, so it was not opened."); }
    Ok(url.into())
}
fn sign_in() -> Result<String> {
    const AT: &str = "/api/connectors/composio-sign-in";
    let url = page(ask("POST", AT, None)?.text("url"))?;
    let gen_ = { let mut s = lock(&SIGN); *s = Sign { gen_: s.gen_ + 1, url: url.clone(), error: String::new() }; s.gen_ };
    // (here and not by the page: the key is handed out once, and the user may have closed the page by then)
    thread::spawn(move || {
        let mine = || lock(&SIGN).gen_ == gen_ && !agents::shutting();
        let over = |error: &str| { let mut s = lock(&SIGN); if s.gen_ == gen_ { (s.url, s.error) = (String::new(), error.into()); } };
        let end = Instant::now() + SIGN_IN;
        while mine() {
            sleep(LOOKS);
            if !mine() { return; }
            if Instant::now() > end { return over("The sign-in was not finished in time. Start it again."); }
            let Ok(v) = ask("GET", AT, None) else { continue };
            match v.text("state") {
                "waiting" => {}
                "linked" => return over(&keep(v.text("key")).err().unwrap_or_default()),
                "timedOut" => return over("The sign-in was not finished in time. Start it again."),
                _ => return over("Composio did not finish the sign-in. Start it again."),
            }
        }
    });
    Ok(url)
}
fn keep(key: &str) -> Result {
    let mut last = Ok(());
    for _ in 0..3 {
        last = ask("PATCH", "/api/config", Some(json!({"composio": {"apiKey": key}}))).map(|_| ()).map_err(|e| plain(&e, "").0);
        if last.is_ok() { break; }
        sleep(secs(2));
    }
    last
}
/// The engine keeps copies of its settings from before each change. Who signs out does not expect the key to stay in them.
fn forget_key(data: &Path) -> Result {
    for e in fs::read_dir(data).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("config.json.bak")) {
        let Some(mut v) = fs::read(e.path()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
        if v["composio"]["apiKey"].as_str().is_none_or(str::is_empty) { continue; }
        v["composio"]["apiKey"] = json!("");
        paths::write_atomic_file(&e.path(), serde_json::to_string_pretty(&v).str_err()?.as_bytes(), true).context("You are signed out, but an old copy of the sign-in could not be cleared")?;
    }
    Ok(())
}
fn stop_sign_in() { { let mut s = lock(&SIGN); *s = Sign { gen_: s.gen_ + 1, ..Default::default() }; } let _ = ask("DELETE", "/api/connectors/composio-sign-in", None); }

// ------------------------------------------------------------------------------------------------ what fridae began

/// A sign-in to an app that is going on. `old`: the account it is to take the place of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Began { slug: String, old: String, at: f64 }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Book { began: BTreeMap<String, Began>, /// what the user calls an account, where the engine calls it something else
    names: BTreeMap<String, String> }
fn book(f: impl FnOnce(&mut Book)) -> Book {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let file = super::dir().join("apps.json");
    let had: Book = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut now = had.clone();
    f(&mut now);
    if now != had && let Err(e) = paths::write_atomic_file(&file, json!(now).to_string().as_bytes(), true) { eprintln!("[openmausbot] {e}"); }
    now
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Is { On, Waiting, Out }
impl Is {
    fn of(status: &str) -> Is { match status.to_ascii_uppercase().as_str() { "ACTIVE" => Is::On, "INITIATED" | "INITIALIZING" | "PENDING" => Is::Waiting, _ => Is::Out } }
    fn word(self) -> &'static str { match self { Is::On => "on", Is::Waiting => "waiting", Is::Out => "out" } }
}
fn rows(service: &Value) -> impl Iterator<Item = (&str, Is, &str)> { service["accounts"].as_array().into_iter().flatten().filter_map(|a| Some((a.str("id")?, Is::of(a.text("status")), a.text("alias")))) }
/// The accounts of one app, as the page shows them.
fn accounts(service: &Value, book: &Book) -> Vec<Value> {
    let named = |id: &str, alias: &str| book.names.get(id).cloned().unwrap_or_else(|| if alias.starts_with("omb-retry-") { String::new() } else { alias.into() });
    // (one that is being signed in to again is shown once)
    let replaced: Vec<&str> = rows(service).filter_map(|(id, ..)| book.began.get(id)).map(|b| b.old.as_str()).collect();
    let all: Vec<Value> = rows(service).filter(|(id, ..)| !replaced.contains(id)).map(|(id, is, alias)| json!({"id": id, "label": named(id, alias), "state": is.word()})).collect();
    if all.is_empty() && service["connected"] == true { return vec![json!({"id": "", "label": "", "state": "on"})]; }
    all
}
/// What is to go of an app's accounts, and what is settled of that which fridae began there.
fn settled(slug: &str, service: &Value, book: &Book, now: f64) -> (Vec<String>, Vec<String>) {
    let (mut gone, mut done) = (vec![], vec![]);
    for (id, b) in book.began.iter().filter(|(_, b)| b.slug == slug) {
        match rows(service).find(|(x, ..)| x == id).map(|(_, is, _)| is) {
            Some(Is::On) => { if rows(service).any(|(x, is, _)| x == b.old && is != Is::On) { gone.push(b.old.clone()); } done.push(id.clone()); }
            Some(Is::Waiting) if now - b.at < GIVEN_UP => {}
            Some(_) => { gone.push(id.clone()); done.push(id.clone()); }
            // (it may not be listed yet)
            None => if now - b.at > 60.0 { done.push(id.clone()); }
        }
    }
    (gone, done)
}
fn tidy(slug: &str, service: &Value) -> Book {
    let (gone, done) = settled(slug, service, &book(|_| ()), paths::now_secs());
    let left: Vec<&String> = gone.iter().filter(|id| remove(slug, id).is_err()).collect();
    book(|b| { for id in &done { if left.is_empty() { b.began.remove(id); } } for id in gone.iter().filter(|id| !left.contains(id)) { b.names.remove(id); } })
}
fn remove(slug: &str, id: &str) -> Result { ask("DELETE", &if id.is_empty() { format!("/api/connectors/{slug}") } else { format!("/api/connectors/{slug}/accounts/{id}") }, None).map(|_| ()) }

// ------------------------------------------------------------------------------------------------------- what is there

fn plain_slug(s: &str) -> Result<&str> { if s.is_empty() || s.len() > 64 || !s.is_plain("-_") { bail!("There is no such app.") } Ok(s) }
/// What went wrong, for somebody who does not know what is underneath, and whether signing in to Composio again helps.
fn plain(e: &str, app: &str) -> (String, bool) {
    let low = e.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let app = if app.is_empty() { "This app" } else { app };
    if has(&["invalid api key", "did not accept this personal key", "unauthorized", "http 401"]) { return ("Composio no longer accepts the sign-in. Sign in again: your apps are still connected there.".into(), true); }
    if has(&["add an account alias"]) { return ("Give this account a name, so that you and your Bots can tell them apart.".into(), false); }
    if has(&["already in use for"]) { return ("You have an account with that name already. Pick another name.".into(), false); }
    if has(&["the maximum of"]) { return (format!("{app} has as many accounts as it can have. Disconnect one first."), false); }
    if has(&["auth config", "oauth app", "managed sign-in"]) { return (format!("{app} can't be connected from here. It takes a developer app of your own."), false); }
    if has(&["unavailable", "http 5", "fetch failed", "timeout", "timed out", "aborted"]) { return ("Composio can't be reached right now. Try again in a moment.".into(), false); }
    (clamp_chars(&crate::store_util::flat_ws(&e.replace("OpenMausBot", "Fridae")), 240), false)
}
fn service(slug: &str) -> Result<Value> { Ok(ask("GET", &format!("/api/connectors?services={slug}"), None)?["services"][slug].clone()) }

/// How one sign-in goes on. The engine hears of it too when it is done: a Bot that waits for the app goes on by itself.
fn look(slug: &str, id: &str) -> Result<&'static str> {
    let now = service(slug)?;
    let is = if id.is_empty() { if now["connected"] == true { Some(Is::On) } else { Some(Is::Waiting) } } else { rows(&now).find(|(x, ..)| *x == id).map(|(_, is, _)| is) };
    tidy(slug, &now);
    Ok(match is { Some(Is::On) => "on", Some(Is::Waiting) => "waiting", _ => "failed" })
}
fn composio() -> Result<Value> { Ok(ask("GET", "/api/config", None)?["composio"].clone()) }

/// What the page shows. `app`: only how the sign-in to it goes, which is asked for again and again.
pub fn api_get(app: &str, account: &str) -> Value {
    if !super::has() { return json!({"ok": true, "has": false}); }
    if !super::on() { return json!({"ok": true, "has": true, "state": "off", "error": super::why_not()}); }
    if !app.is_empty() {
        let done = plain_slug(app).and_then(|s| if account.is_plain("-_") { look(s, account) } else { Err("There is no such account.".into()) });
        return match done { Ok(state) => json!({"ok": true, "has": true, "state": state}), Err(e) => err_json(plain(&e, "").0) };
    }
    whole().unwrap_or_else(|e| { let (e, again) = plain(&e, ""); json!({"ok": true, "has": true, "state": "ready", "error": e, "again": again, "bots": bots(), "services": {}}) })
}
fn whole() -> Result<Value> {
    let (url, error) = { let s = lock(&SIGN); (s.url.clone(), s.error.clone()) };
    let c = composio()?;
    let mut v = json!({"ok": true, "has": true, "error": error});
    // (signing in again while the old key is still there is signing in too)
    if !url.is_empty() { (v["state"], v["url"]) = (json!("signing"), json!(url)); return Ok(v); }
    if c["personal"]["choose"] == true {
        v["state"] = json!("choose");
        v["places"] = ask("GET", "/api/connectors/composio-users/organizations", None)?["organizations"].clone();
        return Ok(v);
    }
    if c["configured"] != true { v["state"] = json!("new"); return Ok(v); }
    let got = ask("GET", "/api/connectors/connected", None)?;
    let services: Map<String, Value> = got["services"].as_object().into_iter().flatten().filter_map(|(slug, s)| {
        let b = tidy(slug, s);
        Some((slug.clone(), json!(accounts(s, &b)))).filter(|(_, a)| a.as_array().is_some_and(|a| !a.is_empty()))
    }).collect();
    (v["state"], v["services"], v["whole"], v["bots"], v["place"]) = (json!("ready"), json!(services), json!(got["inventoryComplete"] != false), bots(), c["personal"]["orgName"].clone());
    Ok(v)
}
/// Who may use them: every Bot, but for those the user said no to.
fn bots() -> Value {
    let row = |b: &Value| {
        let (id, chief) = (b.text("id"), b["chiefOfStaff"] == true);
        let of = if chief { String::new() } else { paths::base_name(manager::folder(&manager::who_lives(id)?.1)) };
        Some(json!({"id": id, "name": if chief { CHIEF } else { b.text("name") }, "project": of, "chief": chief, "on": b["composio"] != false}))
    };
    let mut list: Vec<Value> = all().unwrap_or_default().iter().filter_map(row).collect();
    list.sort_by_key(|b| b["chief"] != true);
    json!(list)
}
/// Every app there is to connect. Before the sign-in to Composio the best known ones.
pub fn api_catalog() -> Value {
    if !super::has() || !super::on() { return json!({"ok": false, "error": super::why_not()}); }
    match ask("GET", "/api/connectors/catalog", None) { Ok(v) => json!({"ok": true, "apps": cards(&v), "all": v["source"] == "api"}), Err(e) => err_json(plain(&e, "").0) }
}
fn cards(v: &Value) -> Vec<Value> {
    v["cards"].as_array().into_iter().flatten().filter(|c| c["noAuth"] != true && plain_slug(c.text("slug")).is_ok()).take(3000)
        .map(|c| json!({"slug": c["slug"], "name": clamp_chars(c.text("label"), 60), "line": clamp_chars(&crate::store_util::flat_ws(c.text("blurb")), 140), "kinds": c["categories"]})).collect()
}

// ------------------------------------------------------------------------------------------------ what the user does

/// The name that an account without one is signed in to again by, beside others that work: the engine wants one then.
fn spare(taken: &[String]) -> String { (2..).map(|n| format!("Account {n}")).find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n))).unwrap_or_default() }

fn connect(slug: &str, app: &str, label: &str, old: &str) -> Result<Value> {
    if composio()?["configured"] != true { bail!("Sign in to Composio first."); }
    let was = service(slug)?;
    let b = book(|_| ());
    let shown = accounts(&was, &b);
    let mut label = clamp_chars(&crate::store_util::flat_ws(label), LABEL_MOST);
    if !old.is_empty() {
        let it = shown.iter().find(|a| a["id"] == old).ok_or("That account is gone.")?;
        label = it.text("label").into();
        if label.is_empty() && shown.iter().any(|a| a["state"] == "on") { label = spare(&shown.iter().map(|a| a.text("label").to_string()).collect::<Vec<_>>()); }
    }
    // (one that was begun and left is begun anew, not added to)
    for (id, ..) in rows(&was).filter(|(id, is, _)| *is == Is::Waiting && b.began.contains_key(*id)) { let _ = remove(slug, id); book(|b| { b.began.remove(id); b.names.remove(id); }); }
    let url = page(ask("POST", &format!("/api/connectors/{slug}/authorize"), Some(if label.is_empty() { json!({}) } else { json!({"alias": label}) })).map_err(|e| plain(&e, app).0)?.text("url"))?;
    let had: Vec<&str> = rows(&was).map(|(id, ..)| id).collect();
    let id = service(slug).ok().and_then(|now| rows(&now).find(|(id, is, _)| *is == Is::Waiting && !had.contains(id)).map(|(id, ..)| id.to_string())).unwrap_or_default();
    if !id.is_empty() { book(|b| { b.began.insert(id.clone(), Began { slug: slug.into(), old: old.into(), at: paths::now_secs() }); if !label.is_empty() { b.names.insert(id.clone(), label.clone()); } }); }
    // (also when the page is closed: a Bot may be waiting for it)
    let (s, i) = (slug.to_string(), id.clone());
    thread::spawn(move || { let end = Instant::now() + secs(GIVEN_UP as u64 + 30); while Instant::now() < end && !agents::shutting() { sleep(LOOKS); if look(&s, &i).is_ok_and(|now| now != "waiting") { return; } } });
    Ok(json!({"ok": true, "url": url, "account": id}))
}
/// The user's hand on them: `{do: sign-in | stop | place | sign-out | connect | disconnect | access, …}`.
pub fn api_post(body: &Value) -> Value {
    if !super::has() { return err_json("This computer has no Bots."); }
    let (app, name, id) = (body.text("app"), body.text("name"), body.text("account"));
    let ok = |r: Result| r.map(|()| json!({"ok": true}));
    let done = match body.text("do") {
        "sign-in" => sign_in().map(|url| json!({"ok": true, "url": url})),
        "stop" => { stop_sign_in(); Ok(json!({"ok": true})) }
        "place" => ok(ask("POST", "/api/connectors/composio-users/organizations", Some(json!({"orgId": body.text("place")}))).map(|_| ())),
        "sign-out" => { stop_sign_in(); ok(ask("PATCH", "/api/config", Some(json!({"composio": {"apiKey": ""}}))).and_then(|_| forget_key(&super::dir().join("data")))) }
        _ if plain_slug(app).is_err() && body.text("do") != "access" => Err("There is no such app.".into()),
        _ if !id.is_plain("-_") => Err("There is no such account.".into()),
        "connect" => connect(app, name, body.text("label"), id),
        "disconnect" => ok(remove(app, id).map(|()| { book(|b| { b.began.remove(id); b.names.remove(id); }); })),
        "access" => match all() {
            Ok(list) if list.iter().any(|b| b["id"] == body["bot"]) => ok(ask("PATCH", &format!("/api/bots/{}", body.text("bot")), Some(json!({"composio": body["on"] == true}))).map(|_| ())),
            Ok(_) => Err("This Bot is not there any more.".into()),
            Err(e) => Err(e),
        },
        _ => Err("That can't be done with an app.".into()),
    };
    done.unwrap_or_else(|e| err_json(plain(&e, name).0))
}
/// A Bot wants an app that is not connected. What its chat says of it.
pub(super) fn wanted(m: &Value) -> Option<Value> {
    let c = &m["connector"];
    if m["role"] != "bot" || c["status"] != "required" || !matches!(c.text("source"), "" | "composio") || ["dismissed", "superseded", "stopped"].iter().any(|k| c[*k] == true) || plain_slug(c.text("slug")).is_err() { return None; }
    let name = clamp_chars(&crate::store_util::flat_ws(c.str("label").nonempty().unwrap_or(c.text("slug"))), 60);
    Some(json!({"text": format!("I need **{name}** for this, and it isn't connected yet. Connect it in Settings, Connected apps. I go on by myself once it is.")}))
}

#[cfg(test)]
#[path = "apps_tests.rs"]
mod tests;
