//! Signing in on a Bot's computer: with a login the user saved, typed for the Bot and never shown to it, or by the user, on
//! the Bot's screen, asked for with a card in the chat.
use super::browser::{Login, SignIn, belongs, host_of};
use super::vaults::Linked;
use super::*;
use crate::app_mcp::card::{self, Answer, CardSpec, Field, Private};
use crate::server_hooks::{SiteCredential, with_store};

/// A login a Bot may use: one saved here, or one of the user's password manager.
pub(super) enum Known { Saved(SiteCredential), Linked(Linked) }
impl Known {
    fn names(&self) -> (&str, &str) { match self { Known::Saved(c) => (&c.label, &c.username), Known::Linked(l) => (&l.title, &l.username) } }
    /// Whether it is for the site that is open.
    pub(super) fn fits(&self, url: &str) -> bool { match self { Known::Saved(c) => belongs(url, &c.domain), Known::Linked(l) => l.pages.iter().any(|p| belongs(url, &host_of(p))) } }
    fn called(&self, w: &str) -> bool {
        let (label, user) = self.names();
        let site = |d: &str| d.to_lowercase() == w;
        label.to_lowercase() == w || user.to_lowercase() == w || match self { Known::Saved(c) => site(&c.domain), Known::Linked(l) => l.pages.iter().any(|p| site(host_of(p).trim_start_matches("www."))) }
    }
    /// The site it goes to and the page to sign in on.
    fn place(&self, url: &str) -> (String, String) {
        match self { Known::Saved(c) => (c.domain.clone(), c.login_url.clone()), Known::Linked(l) => l.page_for(url).map(|p| (host_of(p), p.clone())).unwrap_or_default() }
    }
    fn secrets(&self) -> Result<(String, String)> { match self { Known::Saved(c) => Ok((c.password.clone(), c.totp_secret.clone())), Known::Linked(l) => l.secrets() } }
    /// One as the Bot may know it.
    pub(super) fn shown(&self) -> Value {
        let ((label, username), (site, page)) = (self.names(), self.place(""));
        let mut v = json!({"site": site, "label": label, "username": username, "page": page});
        match self { Known::Saved(c) => v["secondFactor"] = json!(!c.totp_secret.is_empty()), Known::Linked(l) => v["from"] = json!(l.kind.name()) }
        v
    }
}

/// The logins a Bot may use: those saved for everybody, those saved for it, and what the user's password manager lets it see.
pub(super) fn logins(key: &str, chat: &str) -> Vec<Known> {
    let agent = crate::server_hooks::chat_agent(chat);
    let saved = with_store(|s| s.site_credentials.iter().filter(|c| c.agent_ids.is_empty() || c.agent_ids.iter().any(|a| a == key || Some(a) == agent.as_ref())).cloned().collect::<Vec<_>>());
    saved.into_iter().map(Known::Saved).chain(vaults::logins().into_iter().filter(|l| !l.pages.is_empty()).map(Known::Linked)).collect()
}

/// How long a code that a site sends by mail is waited for.
const MAIL: Duration = secs(45);

impl Computer {
    pub(super) fn sign_in_with(&self, b: &Browser, chat: &str, which: Option<&str>, submit: bool, stop: &dyn Fn() -> bool) -> Result<String> {
        let url = b.whereabouts().1;
        let named = which.map(|w| w.trim().to_lowercase());
        let find = || logins(&self.key, chat).into_iter().filter(|k| match &named { Some(w) => k.called(w), None => k.fits(&url) }).collect::<Vec<_>>();
        let mut fits = find();
        if fits.is_empty() { vaults::look_again(); fits = find(); }
        // (one that was saved for this Bot comes before one for everybody, and one saved here before the password manager's)
        let own = |k: &Known| match k { Known::Saved(c) if !c.agent_ids.is_empty() => 0, Known::Saved(_) => 1, Known::Linked(_) => 2 };
        if named.is_none() && let Some(best) = fits.iter().map(own).min() { fits.retain(|k| own(k) == best); }
        let since = paths::now_secs() as i64;
        let login = match &fits[..] {
            [one] => one,
            // a site that only wants the code it mailed: the user's address may have gone in before, by hand or by `fill`
            [] if submit && b.asks_for() == Some("code") && let Some(m) = vaults::mailbox() => {
                let host = host_of(&url);
                return Ok(match mail::wait_for_code(&m, &host, since - 240, MAIL, stop)? {
                    Some(code) => { let done = b.sign_in(&Login { domain: host, code: Some(code), ..Default::default() }, true)?; format!("Filled in and sent: {}, from the user's mailbox. Look at the page to see whether you are signed in.", done.filled.join(", ")) }
                    None => "No code from this site came to the user's mailbox. If it went elsewhere, use ask_sign_in.".into(),
                });
            }
            [] => bail!("No login is saved for {}. Use ask_sign_in: the user signs in on your screen, or saves one there.", which.map(str::to_string).or_else(|| Some(host_of(&url)).nonempty()).unwrap_or_else(|| "this page".into())),
            _ => bail!("Several logins fit: {}. Say which one with `login`.", fits.iter().map(|k| k.names().1).collect::<Vec<_>>().join(", ")),
        };
        let (domain, page) = login.place(&url);
        // (a login that is named, with another site's page in front: its own page is opened)
        if !belongs(&url, &domain) && !page.is_empty() { b.go(&page)?; }
        let (password, totp) = login.secrets()?;
        lock(&self.held).insert(password.clone());
        let mailbox = vaults::mailbox();
        let mut login = Login { domain, username: login.names().1.into(), password, totp, code: None, by_mail: mailbox.is_some() };
        let mut done = b.sign_in(&login, submit)?;
        let mut from_mail = "";
        let go_on = |done: &mut SignIn, login: &Login| b.sign_in(login, true).map(|more| *done = SignIn { filled: [mem::take(&mut done.filled), more.filled].concat(), left: more.left });
        // the code it now wants may have gone to the user's mailbox: from there it goes into the page, past the Bot
        if let Some(m) = mailbox.filter(|_| submit && done.left == Some("code")) && (b.mailed() || !done.filled.contains(&"code")) {
            let host = host_of(&b.whereabouts().1);
            let most = match (b.mailed(), login.totp.is_empty()) { (true, true) => MAIL, (true, false) => secs(25), _ => secs(10) };
            let code = mail::wait_for_code(&m, &host, since, most, stop).unwrap_or_else(|e| { eprintln!("[computer] mailbox: {e}"); None });
            if code.is_some() { (login.code, from_mail) = (code, " The code came from the user's mailbox."); }
            // (none came, and an authenticator's was held back for it: that is tried now)
            login.by_mail = false;
            if login.code.is_some() || (!login.totp.is_empty() && !done.filled.contains(&"code")) { go_on(&mut done, &login)?; }
        }
        let what = done.filled.join(", ");
        Ok(match done.left {
            _ if !submit => format!("Filled in: {what}. Not sent."),
            None => format!("Filled in and sent: {what}.{from_mail} Look at the page to see whether you are signed in."),
            Some("code") => format!("Filled in and sent: {what}.{from_mail} The page still wants a code, and none was found for it: use ask_sign_in."),
            Some("password") if done.filled.contains(&"password") => format!("Filled in and sent: {what}. The page still asks for the password, so the site may have refused it. Read what it says. Don't try the same login again and again: use ask_sign_in."),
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
    let note = if end == Answer::Given { c.sign_in_with(&b, &agent.id, None, true, &stop).unwrap_or_else(|e| e) } else { "The user says their part is done. This is the page now.".into() };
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
