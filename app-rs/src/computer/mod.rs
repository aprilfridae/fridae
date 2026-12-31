//! A Bot's own computer on a headless Linux server: a screen with a browser on it, that stays as the Bot left it.
//!
//! There is one for each Bot, not for each chat: a project's Bot and the jobs it hands out use the same one, one after the
//! other, so what one of them signed in to is there for the next. The user sees it live and can take the mouse at any time;
//! until they give it back the Bot does nothing there. No screen of the user's own is ever involved.
mod browser;
mod files;
mod link;
mod machine;
mod mail;
mod screen;
mod totp;
pub(crate) mod vaults;
pub(crate) mod sign_in;
pub(crate) mod work;

use crate::prelude::*;
use crate::{bots, manager};
use browser::Browser;
use machine::Machine;
use screen::{Do, Screen};

/// Nobody used it for this long: it is turned off. Its home stays, and it is back in seconds.
const IDLE: Duration = secs(30 * 60);
/// A Bot that used it within this long is still at it, and it is not turned off to make room for another.
const AT_IT: Duration = secs(90);
/// A Bot's chat that did nothing there for this long lets another chat of the Bot have it.
const HELD: Duration = secs(180);
/// How long a Bot's step waits for the user to give the mouse back, before it is told so.
const WAIT_FOR_USER: Duration = secs(40);
/// The user's hand is off by itself: nothing pressed for this long, or the view closed for this long.
const HAND_IDLE: Duration = secs(300);
const HAND_GONE: Duration = secs(60);

struct Person { viewer: String, last: Instant, seen: Instant }

#[derive(Default)]
struct Gate {
    person: Option<Person>,
    /// a step of the Bot's is under way
    busy: bool,
    /// the chat that used it last, and when
    user: Option<(String, Instant)>,
    /// when the Bot's last step was over
    worked: Option<Instant>,
    /// the user did something since the Bot last looked
    touched: bool,
    /// the picture the Bot saw last: a place on the screen only counts on that one
    view: String,
    used: Option<Instant>,
}

pub(crate) struct Computer {
    key: String,
    machine: Machine,
    screen: Screen,
    browser: Mutex<Option<Arc<Browser>>>,
    gate: Mutex<Gate>,
    moved: Condvar,
    on: AtomicBool,
    /// a sign-in card is open: the user's hand stays on for as long as it is
    asking: AtomicBool,
    /// the Bot's last step was with the mouse, not in the page: what it types next goes where a person's would
    by_hand: AtomicBool,
    /// passwords typed here, which no page may show the Bot
    held: Mutex<HashSet<String>>,
}

static ALL: Mutex<Option<HashMap<String, Arc<Computer>>>> = Mutex::new(None);

#[cfg(test)]
thread_local! { static SERVER_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
#[cfg(test)]
pub(crate) fn server_for_test(on: bool) { SERVER_FOR_TEST.with(|s| s.set(on)); }

/// Whether this is the Linux server, where Bots have computers. Elsewhere they are leads and have none.
pub(crate) fn server() -> bool {
    #[cfg(test)]
    if SERVER_FOR_TEST.with(|s| s.get()) { return true; }
    crate::cli_bot::server()
}
/// The same from the program's first moment on: `server` only knows once the server is up, and names are given before that.
pub(crate) fn servers_build() -> bool { if cfg!(test) { server() } else { crate::web_ui::ENABLED_ON_THIS_BUILD } }

// ----------------------------------------------------------------------------------------------------- whose it is

/// The Bot a chat belongs to, as its computer is filed: its own chat and its jobs' alike. None for a chat that has none: an
/// ordinary chat, a Bot that lives on another service, or fridae on a computer with a person at it.
pub(crate) fn owner(chat: &str) -> Option<String> {
    if !server() { return None; }
    if let Some(service) = bots::acts_in(chat) {
        if !bots::runs_here(&service) { return None; }
    } else if !matches!(agents::get(chat)?.ai().as_str(), "claude" | "chatgpt" | "gemini" | "opencode") {
        return None;
    }
    if crate::master::is(chat) { return Some("master/".into()); }
    let bot = |seat: String| Some(format!("bot/{seat}"));
    if let Some(m) = manager::of_chat(chat) { return bot(m.seat()); }
    if let Some(seat) = manager::leader_of(chat) { return bot(seat); }
    if let Some(service) = bots::home_of(chat) { return Some(format!("installed/{service}")); }
    if let Some(run) = crate::routines::run_by(chat) {
        if let Some(m) = crate::routines::heard_by(chat).and_then(|c| manager::of_chat(&c)) { return bot(m.seat()); }
        if let Some(id) = run.agent_id { return Some(format!("agent/{id}")); }
    }
    if let Some(id) = crate::server_hooks::chat_agent(chat) { return Some(format!("agent/{id}")); }
    manager::job_id_for_notes(chat).map(|id| format!("job/{id}"))
}

/// The computer that the page shows for a chat. A Bot that a service of the user's answers for uses none itself, but the chats it
/// hands work to do, and that one is its.
fn shown_for(chat: &str) -> Option<String> {
    owner(chat).or_else(|| manager::of_chat(chat).filter(|_| server()).map(|m| format!("bot/{}", m.seat())))
}

pub(crate) fn of(key: &str) -> Arc<Computer> {
    let mut all = lock(&ALL);
    all.get_or_insert_with(HashMap::new).entry(key.to_string()).or_insert_with(|| {
        let machine = Machine::of(key);
        Arc::new(Computer { key: key.into(), screen: Screen::of(&machine), machine, browser: Mutex::new(None), gate: Default::default(), moved: Condvar::new(), on: Default::default(), asking: Default::default(), by_hand: Default::default(), held: Default::default() })
    }).clone()
}

/// The Bot is gone for good, and its computer with it.
pub(crate) fn forget(key: &str) {
    let gone = lock(&ALL).as_mut().and_then(|all| all.remove(key));
    if let Some(c) = &gone { c.close(); }
    if !server() { return; }
    let machine = Machine::of(key);
    thread::spawn(move || if let Err(e) = machine.erase() { eprintln!("[computer] {e}"); });
}

/// What a Bot is told of it, with its other instructions.
pub(crate) fn told(chat: &str) -> String {
    if owner(chat).is_none() { return String::new(); }
    let leads = manager::lock::locked(chat) && !crate::master::is(chat);
    include_str!("../text/computer.txt").replace("{who}", if leads { "You have a computer of your own on this server, and so have your jobs: it is the same one, used by one chat at a time. What needs only a website you do there yourself, at once; it is not project work and needs no job." } else { "You have a computer of your own on this server." })
}

/// How many may run at once: one for every 4 GB the server has, and at least two. `FRIDAE_BOT_COMPUTERS` says another number.
fn most() -> usize {
    static MOST: LazyLock<usize> = LazyLock::new(|| {
        let kb: usize = fs::read_to_string("/proc/meminfo").ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("MemTotal:")).and_then(|l| l.split_whitespace().next()?.parse().ok())).unwrap_or(0);
        env::var("FRIDAE_BOT_COMPUTERS").ok().and_then(|n| n.trim().parse().ok()).unwrap_or(kb / 4_000_000).clamp(if env::var_os("FRIDAE_BOT_COMPUTERS").is_some() { 1 } else { 2 }, 16)
    });
    *MOST
}

// ------------------------------------------------------------------------------------------------------- one at a time

/// A step of the Bot's: while it lasts, the user's hand waits.
struct Step<'a>(&'a Computer);
impl Drop for Step<'_> {
    fn drop(&mut self) {
        let mut g = lock(&self.0.gate);
        (g.busy, g.used, g.worked) = (false, Some(Instant::now()), Some(Instant::now()));
        self.0.moved.notify_all();
    }
}

impl Computer {
    /// Takes the user's hand off when it has not moved for long, or the view it came from is closed.
    fn look_at_hand(&self, g: &mut Gate) {
        let idle = if self.asking.get() { secs(1800) } else { HAND_IDLE };
        if g.person.as_ref().is_some_and(|p| p.last.elapsed() > idle || p.seen.elapsed() > HAND_GONE) { (g.person, g.touched) = (None, true); self.moved.notify_all(); }
    }

    fn step(&self, chat: &str, stop: &dyn Fn() -> bool) -> Result<Step<'_>> {
        let began = Instant::now();
        let mut g = lock(&self.gate);
        loop {
            self.look_at_hand(&mut g);
            if let Some((other, at)) = &g.user && other != chat && at.elapsed() < HELD && let Some(a) = agents::get(other).filter(|a| a.is_working()) {
                bail!("The chat \"{}\" of this Bot is using the computer right now. Do something else first, or end your turn and say you wait for it.", a.name());
            }
            if g.person.is_none() && !g.busy {
                g.busy = true;
                g.user = Some((chat.into(), Instant::now()));
                self.moved.notify_all();
                drop(g);
                self.say();
                return Ok(Step(self));
            }
            if stop() { bail!("Stopped."); }
            if began.elapsed() > WAIT_FOR_USER {
                bail!("{}", if g.person.is_some() { "The user has the computer's mouse and keyboard at the moment. Nothing was done. Try again: the step waits until they give it back." } else { "Your earlier step on the computer is still under way. Nothing was done. Try again shortly." });
            }
            g = self.moved.wait_for(g, millis(400));
        }
    }

    fn turn_on(&self) -> Result {
        // (one after the other: two that turn on at once would both see the last free place)
        static ONE: Mutex<()> = Mutex::new(());
        let _one = (!self.on.get()).then(|| lock(&ONE));
        if _one.is_some() { self.make_room()?; }
        self.machine.turn_on()?;
        self.on.set(true);
        Ok(())
    }

    /// Whether nobody is at it or looks on, and since when.
    fn idle(&self) -> Option<Duration> {
        let mut g = lock(&self.gate);
        self.look_at_hand(&mut g);
        let since = g.used.get_or_insert_with(Instant::now).elapsed();
        (!g.busy && g.person.is_none() && !self.asking.get() && !self.screen.watched()).then_some(since)
    }
    /// Turned off until it is needed again. False: somebody came first.
    fn rest(&self) -> bool {
        {
            let mut g = lock(&self.gate);
            if g.busy || g.person.is_some() { return false; }
            // (held as busy, so that a step that comes now waits and then turns it on again)
            g.busy = true;
        }
        let _step = Step(self);
        self.close();
        self.machine.turn_off();
        true
    }
    /// As many run at once as the server has memory for. Past that the one that was idle longest goes off first: its pages and
    /// sign-ins stay, and it is back in seconds.
    fn make_room(&self) -> Result {
        let mut on = machine::all_on();
        on.retain(|m| *m != self.machine);
        if on.len() < most() { return Ok(()); }
        let all: Vec<Arc<Computer>> = lock(&ALL).iter().flat_map(|a| a.values()).cloned().collect();
        // one that nobody has touched since fridae started
        if let Some(m) = on.iter().find(|m| !all.iter().any(|c| c.machine == **m)) { m.turn_off(); return Ok(()); }
        let mut free: Vec<(Duration, Arc<Computer>)> = all.into_iter().filter(|c| on.contains(&c.machine)).filter_map(|c| c.idle().filter(|t| *t > AT_IT).map(|t| (t, c))).collect();
        free.sort_by_key(|f| std::cmp::Reverse(f.0));
        if free.iter().any(|(_, c)| { let gone = c.rest(); if gone { c.say(); } gone }) { return Ok(()); }
        bail!("This server has room for {} computers at once, and other Bots are using them all right now. Do something else first, or try again in a few minutes.", most())
    }

    /// The browser, with the machine under it turned on. One that closed or crashed comes back by itself.
    fn browser(&self) -> Result<Arc<Browser>> {
        let mut b = lock(&self.browser);
        if let Some(b) = b.as_ref().filter(|b| b.alive()) { return Ok(b.clone()); }
        *b = None;
        self.turn_on()?;
        let end = Instant::now() + secs(40);
        loop {
            match Browser::open(&self.machine) {
                Ok(new) => { let new = Arc::new(new); *b = Some(new.clone()); return Ok(new); }
                Err(e) if Instant::now() > end => { eprintln!("[computer] browser: {e}"); bail!("The computer's browser didn't start. Try again in a moment."); }
                Err(_) => sleep(millis(400)),
            }
        }
    }

    /// Writes down what the browser would forget.
    fn keep(&self) { let b = lock(&self.browser).clone(); if let Some(b) = b.filter(|b| b.alive()) { b.keep(); } }

    fn close(&self) {
        self.keep();
        *lock(&self.browser) = None;
        self.screen.let_go();
        self.on.set(false);
    }

    /// Tells the page of every chat that shows it.
    fn say(&self) { agents::BUS.put("computer", json!({"computer": self.id()})); }
    fn id(&self) -> &str { self.machine.name.rsplit('-').next().unwrap_or("") }

    /// Whether the page in front waits for a file. (While the browser is just being opened, nothing does.)
    fn wants_file(&self) -> bool { self.browser.try_lock().is_ok_and(|b| b.as_ref().is_some_and(|b| b.wants_file())) }

    fn state(&self, viewer: &str) -> Value {
        let mut g = lock(&self.gate);
        self.look_at_hand(&mut g);
        let by = match &g.person { Some(p) if p.viewer == viewer => "you", Some(_) => "other", None if g.busy || g.worked.is_some_and(|t| t.elapsed() < secs(8)) => "bot", None => "" };
        let on = self.on.get();
        json!({"ok": true, "has": true, "computer": self.id(), "on": on, "preparing": !on && machine::preparing(), "wants_file": by != "bot" && self.wants_file(), "by": by, "bot": name_of(&self.key), "width": screen::WIDTH, "height": screen::HEIGHT})
    }
}

fn name_of(key: &str) -> String {
    let (kind, id) = key.split_once('/').unwrap_or(("", key));
    let name = match kind {
        "bot" => manager::of_project(id).map(|m| m.bot.name).unwrap_or_default(),
        "agent" => crate::server_agents::list().into_iter().find(|a| a.id == id).map(|a| a.name).unwrap_or_default(),
        "installed" => bots::name_of(id),
        "master" => "Master Bot".into(),
        _ => String::new(),
    };
    Some(name).nonempty().unwrap_or_else(|| "The Bot".into())
}

// ------------------------------------------------------------------------------------------------------- for the page

const NONE: &str = "This chat's Bot has no computer here.";

/// GET /api/computer?chat=&viewer=
pub(crate) fn api_get(chat: &str, viewer: &str) -> Value {
    let Some(key) = shown_for(chat) else { return json!({"ok": true, "has": false}) };
    let c = of(&key);
    // (one that was on when fridae itself started again)
    if !c.on.get() && c.machine.running() { c.on.set(true); }
    c.state(viewer)
}

/// GET /api/computer/all: how the computers of the master Bot and every project's Bots stand, for the Bots page.
pub(crate) fn api_all() -> Value {
    let chats = manager::all().into_iter().map(|m| m.chat).chain([crate::master::chat_id()]);
    let on: Vec<String> = if server() { machine::all_on().into_iter().map(|m| m.name).collect() } else { Vec::new() };
    json!({"ok": true, "most": most(), "on": on.len(), "all": chats.filter(|c| !c.is_empty()).filter_map(|chat| {
        let c = of(&shown_for(&chat)?);
        if !c.on.get() && on.contains(&c.machine.name) { c.on.set(true); }
        let mut s = c.state("");
        s["chat"] = json!(chat);
        Some(s)
    }).collect::<Vec<_>>()})
}

/// GET /api/computer/still?chat=: one small picture of its screen, about now. It keeps no computer on.
pub(crate) fn api_still(chat: &str) -> Value {
    use base64::Engine;
    let Some(key) = shown_for(chat) else { return err_json(NONE) };
    let c = of(&key);
    if !c.on.get() { return json!({"ok": true, "on": false}); }
    match c.screen.glance() {
        Ok(jpeg) => json!({"ok": true, "on": true, "jpeg": base64::engine::general_purpose::STANDARD.encode(&*jpeg)}),
        Err(e) => { if !c.machine.running() { c.close(); } err_json(e) }
    }
}

/// GET /api/computer/frame?chat=&viewer=&after=: the screen once it differs from picture `after`, or nothing after a while.
pub(crate) fn api_frame(chat: &str, viewer: &str, after: u64) -> Value {
    use base64::Engine;
    let Some(key) = shown_for(chat) else { return err_json(NONE) };
    let c = of(&key);
    if let Some(p) = &mut lock(&c.gate).person && p.viewer == viewer { p.seen = Instant::now(); }
    if !c.on.get() { return c.state(viewer); }
    let got = c.screen.picture(after, secs(8));
    if got.is_none() && !c.machine.running() { c.close(); }
    // (the browser crashed while the user looks on: it is given its pages back without waiting for the Bot)
    if lock(&c.browser).as_ref().is_some_and(|b| !b.alive()) { let c = c.clone(); thread::spawn(move || c.browser().map(|_| ())); }
    let mut out = c.state(viewer);
    if let Some((n, jpeg)) = got { (out["n"], out["jpeg"]) = (json!(n), json!(base64::engine::general_purpose::STANDARD.encode(&*jpeg))); }
    out
}

/// GET /api/computer/sites?chat=: what the computer is signed in to. It has to be on for that.
pub(crate) fn api_sites(chat: &str) -> Value {
    let Some(key) = shown_for(chat) else { return err_json(NONE) };
    let c = of(&key);
    if !c.on.get() { return json!({"ok": true, "off": true, "sites": []}); }
    match c.browser().and_then(|b| b.sites()) { Ok(s) => json!({"ok": true, "sites": s}), Err(e) => err_json(e) }
}

/// What the page sent, as something for the mouse and the keyboard.
fn hand(e: &Value) -> Option<Vec<Do<'_>>> {
    let (x, y) = (e["x"].as_i64(), e["y"].as_i64());
    let to = || Some(Do::Move(x?, y?));
    let button = || match e["b"].as_u64() { Some(b @ 1..=3) => b as u8, _ => 1 };
    Some(match e.text("t") {
        "move" => vec![to()?],
        "down" => vec![to()?, Do::Down(button())],
        "up" => vec![to()?, Do::Up(button())],
        "wheel" => {
            let mut all = vec![to()?];
            for (n, less, more) in [(e["dy"].as_i64().unwrap_or(0), 4, 5), (e["dx"].as_i64().unwrap_or(0), 6, 7)] {
                if n != 0 { all.push(Do::Press(if n < 0 { less } else { more }, n.unsigned_abs().min(10) as u8)); }
            }
            all
        }
        "key" => vec![Do::Key(e.str("k")?)],
        "text" => vec![Do::Text(e.str("s").filter(|s| s.len() <= 8192)?)],
        _ => return None,
    })
}

/// POST /api/computer {chat, viewer, action: start | take | give | input | file | sign_out | restart | erase}
pub(crate) fn api_post(body: &Value) -> Value {
    let (chat, viewer) = (body.text("chat"), body.text("viewer"));
    let Some(key) = shown_for(chat) else { return err_json(NONE) };
    let c = of(&key);
    if viewer.is_empty() || viewer.len() > 64 { return err_json("The view has no name."); }
    match body.text("action") {
        "start" => match c.browser() { Ok(_) => { lock(&c.gate).used = Some(Instant::now()); c.say(); c.state(viewer) } Err(e) => { let mut s = c.state(viewer); (s["ok"], s["error"]) = (json!(false), json!(e)); s } },
        "take" => {
            if !c.on.get() { return err_json("The computer is off."); }
            let mut g = lock(&c.gate);
            // (from here on no new step of the Bot's begins; the one under way is waited for, so it can't land under the user's hand)
            g.person = Some(Person { viewer: viewer.into(), last: Instant::now(), seen: Instant::now() });
            let end = Instant::now() + secs(12);
            while g.busy && Instant::now() < end { g = c.moved.wait_for(g, millis(200)); }
            drop(g);
            c.say();
            c.state(viewer)
        }
        "give" => { c.give_back(Some(viewer)); c.keep(); c.state(viewer) }
        "input" => {
            {
                let mut g = lock(&c.gate);
                c.look_at_hand(&mut g);
                match &mut g.person { Some(p) if p.viewer == viewer => (p.last, p.seen) = (Instant::now(), Instant::now()), _ => return json!({"ok": false, "lost": true, "error": "You no longer have the mouse there. Press Take control again."}) }
                (g.touched, g.used) = (true, Some(Instant::now()));
            }
            let all: Vec<Do> = body["events"].as_array().into_iter().flatten().take(200).filter_map(hand).flatten().collect();
            if let Err(e) = c.screen.act(&all) { return err_json(e); }
            json!({"ok": true})
        }
        // a file from the user's own device, for the page that asked for one. (It came in as an attachment does.)
        "file" => {
            if !lock(&c.gate).person.as_ref().is_some_and(|p| p.viewer == viewer) { return err_json("Press Take control first."); }
            match c.hand_file(body.text("name"), body.text("label")) { Ok(()) => c.state(viewer), Err(e) => err_json(e) }
        }
        "no_file" => { if let Some(b) = &*lock(&c.browser) { b.no_file(); } c.state(viewer) }
        "sign_out" | "restart" | "erase" => match c.look_after(body.text("action"), body.text("site")) {
            Ok(()) => { lock(&c.gate).worked = None; c.say(); c.state(viewer) }
            Err(e) => err_json(e),
        },
        _ => err_json("Unknown action."),
    }
}

impl Computer {
    fn hand_file(&self, name: &str, label: &str) -> Result {
        let b = self.browser()?;
        if !b.wants_file() { bail!("The page doesn't ask for a file right now. Press its upload button first."); }
        let there = self.bring_file(&paths::work("attachments").join(paths::base_name(name)).shown(), None, Some(label))?;
        match b.give_file(None, &there)? {
            browser::Said::Done => { lock(&self.gate).touched = true; Ok(()) }
            browser::Said::No(why) => Err(format!("The page didn't take the file: {why}.")),
        }
    }

    /// The user puts something right on it. Never in the middle of the Bot's step.
    fn look_after(&self, what: &str, site: &str) -> Result {
        let _step = {
            let mut g = lock(&self.gate);
            let end = Instant::now() + secs(20);
            while g.busy { if Instant::now() > end { bail!("The Bot is in the middle of something there. Try again in a moment."); } g = self.moved.wait_for(g, millis(200)); }
            (g.busy, g.touched) = (true, true);
            g.view.clear();
            Step(self)
        };
        match what {
            "sign_out" => self.browser()?.sign_out(site),
            "restart" => { self.close(); self.machine.turn_off(); self.browser().map(|_| ()) }
            _ => { *lock(&self.browser) = None; self.screen.let_go(); self.on.set(false); self.machine.erase() }
        }
    }

    /// The mouse is the Bot's again. `viewer`: only if that view had it.
    fn give_back(&self, viewer: Option<&str>) {
        let had = {
            let mut g = lock(&self.gate);
            let had = g.person.as_ref().is_some_and(|p| viewer.is_none_or(|v| p.viewer == v));
            if had { (g.person, g.touched) = (None, true); self.moved.notify_all(); }
            had
        };
        // (a view that closed in the middle of a press leaves no button held down)
        if had && self.on.get() { let _ = self.screen.act(&[Do::Up(1), Do::Up(2), Do::Up(3)]); }
        self.say();
    }
}

// --------------------------------------------------------------------------------------------------------- upkeep

/// At the start of a server: makes what is needed ahead of the first use, and from then on turns off what nobody uses.
pub(crate) fn start_up() {
    if !server() { return; }
    thread::spawn(|| {
        thread::spawn(vaults::start_up);
        if manager::any() && let Err(e) = machine::prepare() { eprintln!("[computer] {e}"); }
        let mut unclaimed: HashMap<String, Instant> = HashMap::new();
        loop {
            sleep(secs(60));
            if agents::shutting() { return; }
            let all: Vec<Arc<Computer>> = lock(&ALL).iter().flat_map(|a| a.values()).cloned().collect();
            for m in machine::all_on() {
                match all.iter().find(|c| c.machine == m) {
                    Some(c) => {
                        unclaimed.remove(&m.name);
                        c.keep();
                        if c.idle().is_some_and(|t| t > IDLE) { c.rest(); }
                    }
                    // from before fridae was started again
                    None => if unclaimed.entry(m.name.clone()).or_insert_with(Instant::now).elapsed() > IDLE { m.turn_off(); unclaimed.remove(&m.name); },
                }
            }
        }
    });
}

#[cfg(test)]
mod tests;
