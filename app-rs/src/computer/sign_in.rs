//! Signing in on a Bot's computer: with a login the user saved, typed for the Bot and never shown to it, or by the user, on
//! the Bot's screen, asked for with a card in the chat.
use super::browser::{Login, belongs, host_of};
use super::*;
use crate::app_mcp::card::{self, Answer, CardSpec, Field, Private};
use crate::server_hooks::{SiteCredential, with_store};

/// The saved logins a Bot may use: those for everybody, and those for it.
pub(super) fn logins(key: &str, chat: &str) -> Vec<SiteCredential> {
    let agent = crate::server_hooks::chat_agent(chat);
    with_store(|s| s.site_credentials.iter().filter(|c| c.agent_ids.is_empty() || c.agent_ids.iter().any(|a| a == key || Some(a) == agent.as_ref())).cloned().collect())
}

/// One as the Bot may know it.
pub(super) fn shown(c: &SiteCredential) -> Value {
    json!({"site": c.domain, "label": c.label, "username": c.username, "page": c.login_url, "secondFactor": !c.totp_secret.is_empty()})
}

impl Computer {
    pub(super) fn sign_in_with(&self, b: &Browser, chat: &str, which: Option<&str>, submit: bool) -> Result<String> {
        let all = logins(&self.key, chat);
        let url = b.whereabouts().1;
        let fits: Vec<&SiteCredential> = match which {
            Some(w) => { let w = w.trim().to_lowercase(); all.iter().filter(|c| [&c.label, &c.username, &c.domain].iter().any(|x| x.to_lowercase() == w)).collect() }
            None => all.iter().filter(|c| belongs(&url, &c.domain)).collect(),
        };
        // (one that was saved for this Bot comes before one for everybody)
        let own: Vec<&SiteCredential> = fits.iter().copied().filter(|c| !c.agent_ids.is_empty()).collect();
        let fits = if own.is_empty() { fits } else { own };
        let login = match fits[..] {
            [one] => one,
            [] => bail!("No login is saved for {}. Use ask_sign_in: the user signs in on your screen, or saves one there.", which.map(str::to_string).or_else(|| Some(host_of(&url)).nonempty()).unwrap_or_else(|| "this page".into())),
            _ => bail!("Several logins fit: {}. Say which one with `login`.", fits.iter().map(|c| c.username.as_str()).collect::<Vec<_>>().join(", ")),
        };
        // (a login that is named, with another site's page in front: its own page is opened)
        if !belongs(&url, &login.domain) && !login.login_url.is_empty() { b.go(&login.login_url)?; }
        lock(&self.held).insert(login.password.clone());
        let done = b.sign_in(&Login { domain: login.domain.clone(), username: login.username.clone(), password: login.password.clone(), totp: login.totp_secret.clone() }, submit)?;
        let what = done.filled.join(", ");
        Ok(match done.left {
            _ if !submit => format!("Filled in: {what}. Not sent."),
            None => format!("Filled in and sent: {what}. Look at the page to see whether you are signed in."),
            Some("code") => format!("Filled in and sent: {what}. The page now wants a code, and none is saved for this login: use ask_sign_in."),
            Some("password") if done.filled.contains(&"password") => format!("Filled in and sent: {what}. The page still asks for the password, so the site may have refused it. Read what it says. Don't send it again: use ask_sign_in."),
            Some(_) => format!("Filled in and sent: {what}. The page still asks for a sign-in: read what it says."),
        })
    }
}

// ------------------------------------------------------------------------------------------------------------ the card

/// A card outlives the call that opened it, since some AIs cut a call short: the next one goes on waiting for it.
struct Asked { chat: String, turn: f64, done: Option<Answer> }
static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());
static ENDED: Condvar = Condvar::new();

/// The site and page the Bot stands at, for the card.
fn place(url: &str) -> Result<String> {
    let host = host_of(url);
    if host.is_empty() { bail!("Open the site's sign-in page first, so the user finds it on your screen."); }
    Ok(host)
}

pub(crate) enum Ended { /** the page as it is now */ On(Value), Waiting, Not(Answer) }

/// Asks the user to do a part on the Bot's screen, and waits until they did.
pub(crate) fn ask(c: &Arc<Computer>, agent: &Arc<agents::Agent>, ai: &str, reason: &str, cancelled: &AtomicBool) -> Result<Ended> {
    let (began, turn) = (Instant::now(), agent.turn_started());
    let stop = || cancelled.get();
    let mine = |a: &Asked| a.chat == agent.id && a.turn == turn;
    if !lock(&ASKED).iter().any(mine) {
        // (no step stays open while the card is: the user takes the mouse in the meantime)
        let url = { let _step = c.step(&agent.id, &stop)?; c.browser()?.whereabouts().1 };
        let site = place(&url)?;
        let mut all = lock(&ASKED);
        all.retain(|a| a.chat != agent.id);
        all.push(Asked { chat: agent.id.clone(), turn, done: None });
        drop(all);
        c.asking.set(true);
        let field = |label: &str, plain| Field { label: label.into(), lines: false, plain };
        let private = Private { about: format!("sign-in\n{site}"), fields: vec![field("Email or username", true), field("Password", false), field("2FA setup key (optional)", false)], url: url.split(['?', '#']).next().unwrap_or("").into(), site: site.clone() };
        let spec = CardSpec { title: format!("Sign in to {site}"), text: reason.into(), allow: "I'm done".into() };
        let (c, agent, ai) = (c.clone(), agent.clone(), ai.to_string());
        thread::spawn(move || {
            let end = card::ask_private(&agent, &ai, spec, private, &AtomicBool::new(false)).0;
            c.asking.set(false);
            c.give_back(None);
            if let Some(a) = lock(&ASKED).iter_mut().find(|a| a.chat == agent.id && a.turn == turn) { a.done = Some(end); }
            ENDED.notify_all();
        });
    }
    let most = match ai { "gemini" => Some(card::wait_for(ai)), "cursor" => Some(secs(50)), _ => None };
    let end = {
        let mut all = lock(&ASKED);
        loop {
            let Some(at) = all.iter().position(mine) else { break Answer::Cancelled };
            if let Some(end) = all[at].done { all.remove(at); break end; }
            if cancelled.get() { break Answer::Cancelled; }
            if most.is_some_and(|m| began.elapsed() >= m) { return Ok(Ended::Waiting); }
            all = ENDED.wait_for(all, millis(500));
        }
    };
    if !matches!(end, Answer::Allowed | Answer::Given) { return Ok(Ended::Not(end)); }
    let _step = c.step(&agent.id, &stop)?;
    let b = c.browser()?;
    lock(&c.gate).touched = false;
    let note = if end == Answer::Given { c.sign_in_with(&b, &agent.id, None, true).unwrap_or_else(|e| e) } else { "The user says their part is done. This is the page now.".into() };
    let mut out = c.page(&b, &agent.id, 0, 8_000)?;
    out["note"] = json!(note);
    b.keep();
    Ok(Ended::On(out))
}

/// What the user typed into the card's own form becomes a saved login of this Bot's, as if entered in Settings.
pub(crate) fn save(chat: &str, private: &Private, values: &[&str]) -> Result {
    let key = owner(chat).ok_or(NONE)?;
    let [username, password, totp] = values else { bail!("Fill in every field.") };
    if !totp.trim().is_empty() && totp::code(totp, 0).is_none() { bail!("That 2FA setup key can't be right. It is a long row of letters and digits that the site shows beside the QR code."); }
    let site = private.site.trim_start_matches("www.");
    let had = with_store(|s| s.site_credentials.iter().find(|c| c.domain == site && c.username == username.trim() && c.agent_ids == [key.clone()]).map(|c| c.id.clone()));
    let mut body = json!({"action": "create_cred", "label": site, "domain": site, "login_url": private.url, "username": username.trim(), "password": password, "totp_secret": totp.trim(), "agent_ids": [key]});
    if let Some(id) = had { (body["action"], body["id"]) = (json!("update_cred"), json!(id)); }
    let r = crate::server_hooks::handle_post(&body);
    if r["ok"] == true { Ok(()) } else { Err(r.str("error").unwrap_or("The login couldn't be saved.").into()) }
}
