//! The Bots' computers: a Linux desktop of its own for each, with a browser and a terminal, in a container that OpenMausBot makes
//! and starts when the Bot needs it (its "Local VM"). This is the part that fridae's page shows beside a Bot's chat: the screen,
//! live, and the mouse and the keyboard for the user. While the user has them, OpenMausBot keeps the Bot's own hands off.
//!
//! The engine lets nobody become root in there. Here a Bot may install what it needs, so fridae runs a small helper in the
//! container that does what `sudo` asks (`inside/root.py`). What it can change is that container and the Bot's own files.
use super::talk::{self, Bot, ask, ask_long};
use crate::manager;
use crate::prelude::*;

/// Nobody used it for this long: it is turned off. What is on it stays.
const IDLE_MINUTES: u64 = 20;
/// OpenMausBot has no more of them on one machine.
const MOST: u64 = 8;
/// Nobody asked for a picture for this long: nobody looks.
const LOOKED: Duration = secs(15);
/// The Bot did something there this recently: it is at it.
const AT_IT: Duration = secs(8);
/// The user's hand is off by itself when nothing was pressed for this long. (A page that is gone loses it within a minute.)
const HAND_IDLE: Duration = secs(300);
const FRAME_MOST: usize = 4 * 1024 * 1024;
/// Pictures a second while the screen moves, at most, and how good they are (as libjpeg counts it).
const FPS: u32 = 30;
const QUALITY: u32 = 83;
/// A picture that was given to a view this long ago and that it still does not name has not reached it.
const LOST: Duration = secs(1);
/// Views whose last picture is remembered.
const VIEWS: usize = 32;
const PREFIX: &str = "openmausbot-computer-";
const OFF: &str = "The computer is off.";

#[derive(Default)]
struct Picture { /// when it was taken (ms), always more than the one before, also after a new start
    n: u64, jpeg: Arc<Vec<u8>>, on: bool, asked: Option<Instant>, /// the last one that each view was given
    given: HashMap<String, (u64, Instant)> }
impl Picture {
    fn put(&mut self, jpeg: Vec<u8>) { (self.n, self.jpeg) = (crate::paired::now_ms().max(self.n + 1), Arc::new(jpeg)); }
    /// Whether this view has not had it. `after`: the last one that reached it. `more`: another call of the same view is still
    /// out, so what that one was given just now counts too, and no two calls bring the same picture.
    fn fresh(&self, viewer: &str, after: u64, more: bool) -> bool { self.n != 0 && self.n != after && !(more && self.given.get(viewer).is_some_and(|(g, at)| *g >= self.n && at.elapsed() < LOST)) }
    fn give(&mut self, viewer: &str) -> (u64, Arc<Vec<u8>>) {
        if self.given.len() >= VIEWS && !self.given.contains_key(viewer) { self.given.clear(); }
        self.given.insert(viewer.into(), (self.n, Instant::now()));
        (self.n, self.jpeg.clone())
    }
}
struct Person { viewer: String, lease: String, last: Instant, told: Instant }

struct Desk {
    bot: String,
    name: String,
    on: AtomicBool,
    starting: AtomicBool,
    size: Mutex<(i64, i64)>,
    picture: Arc<(Mutex<Picture>, Condvar)>,
    hands: Mutex<Option<Child>>,
    person: Mutex<Option<Person>>,
    worked: Mutex<Option<Instant>>,
}
static ALL: LazyLock<Mutex<HashMap<String, Arc<Desk>>>> = LazyLock::new(Mutex::default);

/// What they run on here ("docker" or "podman"), once the picture they are made from is ready.
#[derive(Default)]
struct Place { program: String, ready: bool, doing: bool, error: String, most: u64 }
static PLACE: Mutex<Place> = Mutex::new(Place { program: String::new(), ready: false, doing: false, error: String::new(), most: 0 });
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn container(bot: &str) -> String { format!("{PREFIX}{}", &paths::sha256(bot)[..16]) }
fn of(bot: &str) -> Arc<Desk> {
    lock(&ALL).entry(bot.into()).or_insert_with(|| Arc::new(Desk { bot: bot.into(), name: container(bot), on: Default::default(), starting: Default::default(), size: Mutex::new((1280, 900)), picture: Default::default(), hands: Default::default(), person: Default::default(), worked: Default::default() })).clone()
}

// ------------------------------------------------------------------------------------------------- what they run on

fn program() -> Command { let mut c = Command::new(lock(&PLACE).program.as_str()); paths::quiet(&mut c); paths::own_group(&mut c); c }
/// A call to its end, and what it printed.
fn run(args: &[&str], limit: Duration) -> Result<String> {
    let mut child = program().args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).start().str_err()?;
    let out = child.stdout.take();
    let read = thread::spawn(move || { let mut s = String::new(); if let Some(o) = out { let _ = o.take(1 << 20).read_to_string(&mut s); } s });
    let end = paths::wait_by(&mut child, Instant::now() + limit, agents::shutting);
    let said = read.join().unwrap_or_default();
    if end.is_some_and(|s| s.success()) { Ok(said) } else { Err("The computer did not answer.".into()) }
}

/// With the engine, and for as long as it runs: the picture is prepared once, then each Bot may have a computer.
pub(super) fn tend(gen_: u64) {
    thread::spawn(move || {
        while talk::runs(gen_) {
            match prepare(gen_) {
                Ok(()) => break,
                Err(e) => { eprintln!("[openmausbot] computers: {e}"); { let mut p = lock(&PLACE); (p.doing, p.error) = (false, e); } say_all(); rest(gen_, secs(600)); }
            }
        }
        // (it waits by itself: `rest` is for the one who hands them out, whose wake-up it would take)
        thread::spawn(move || while talk::runs(gen_) { watch(gen_); sleep(secs(3)); });
        talk::let_go_of_computers(None);
        while talk::runs(gen_) {
            if let Err(e) = hand_out() { eprintln!("[openmausbot] computers: {e}"); }
            rest(gen_, secs(300));
        }
    });
}
fn rest(gen_: u64, most: Duration) {
    let end = Instant::now() + most;
    let mut due = lock(&WAKE.0);
    while !*due && Instant::now() < end && talk::runs(gen_) { due = WAKE.1.wait_for(due, secs(1)); }
    *due = false;
}
/// A Bot came or went: who has a computer is looked at again.
pub(super) fn again() { *lock(&WAKE.0) = true; WAKE.1.notify_all(); }

fn prepare(gen_: u64) -> Result {
    let now = ask("GET", "/api/local-computer", None)?;
    let program = now.text("runtime");
    if !matches!(program, "docker" | "podman") || now["daemonUp"] != true { bail!("Bots get a computer of their own once Docker runs on this server."); }
    let gb = memory_gb();
    let most = (gb / 2).clamp(1, MOST);
    { let mut p = lock(&PLACE); (p.program, p.most, p.error) = (program.into(), most, String::new()); }
    let cpus = thread::available_parallelism().map_or(1, |n| n.get()).min(2);
    ask("PATCH", "/api/config", Some(json!({"localVm": {"mode": "per-bot", "preserveInstalledApps": true, "idleTimeoutMinutes": IDLE_MINUTES, "maxInstances": most, "memoryGb": if gb < 8 { 2 } else { 4 }, "cpus": cpus}})))?;
    // (only when it is not there: one made anew makes every computer an old one, and the engine makes those anew too)
    if now["image"] != true {
        lock(&PLACE).doing = true;
        say_all();
        ask_long("/api/local-computer/pull", 3600)?;
        if !talk::runs(gen_) { bail!("The Bots' engine stopped."); }
    }
    { let mut p = lock(&PLACE); (p.ready, p.doing) = (true, false); }
    say_all();
    Ok(())
}
fn memory_gb() -> u64 {
    let kb = fs::read_to_string("/proc/meminfo").ok().and_then(|s| s.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0);
    (kb + (1 << 19)) >> 20
}
/// The projects' Bots have one, as far as there is room and the user wants it. The Chief of Staff hands work on and needs none.
/// "browser" is the engine's word for a Bot that starts without one and turns its own on when it picks it; the browser that is meant
/// by it is not there. With "vm" the computer would be started for every word said.
fn hand_out() -> Result {
    let made: HashSet<String> = run(&["ps", "--all", "--filter", &format!("name={PREFIX}"), "--format", "{{.Names}}"], secs(20))?.lines().map(str::to_string).collect();
    let (bots, most) = (talk::all()?, lock(&PLACE).most as usize);
    let mine = |b: &&Value| manager::who_lives(b.text("id")).is_some();
    let wanted = |b: &&Value| mine(b) && manager::may_have_computer(b.text("id"));
    let mut room = most.saturating_sub(bots.iter().filter(wanted).filter(|b| made.contains(&container(b.text("id")))).count());
    for b in &bots {
        let has = wanted(&b) && (made.contains(&container(b.text("id"))) || (room > 0 && { room -= 1; true }));
        let want = if has { "browser" } else { "off" };
        if b["computer"] != want && (has || b["chiefOfStaff"] == true || mine(&b)) { ask("PATCH", &format!("/api/bots/{}", b.text("id")), Some(json!({"computer": want})))?; }
    }
    Ok(())
}

/// Looks on while they start and stop, whoever did it: the engine for a Bot's turn, or the user here.
fn watch(gen_: u64) {
    let mut child = match program().args(["events", "--filter", "type=container", "--filter", "event=start", "--filter", "event=die", "--filter", "event=died"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).start() { Ok(c) => c, Err(_) => return };
    let (to, news) = mpsc::channel();
    if let Some(out) = child.stdout.take() { thread::spawn(move || for l in io::BufRead::lines(io::BufReader::new(out)) { if l.is_err() || to.send(()).is_err() { return; } }); }
    relist();
    while talk::runs(gen_) {
        match news.recv_timeout(secs(1)) {
            Ok(()) => { while news.try_recv().is_ok() {} relist(); }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
fn relist() {
    let Ok(up) = run(&["ps", "--filter", &format!("name={PREFIX}"), "--format", "{{.Names}}"], secs(20)) else { return };
    let up: HashSet<&str> = up.lines().collect();
    let Ok(bots) = talk::all() else { return };
    for b in bots.iter().map(|b| b.text("id")).filter(|b| !b.is_empty()) { of(b); }
    let all: Vec<Arc<Desk>> = lock(&ALL).values().cloned().collect();
    for d in all {
        let on = up.contains(d.name.as_str());
        if d.on.swap(on, Ordering::SeqCst) == on { continue; }
        if on { d.came_on(); } else { d.went_off(); }
        d.say();
    }
}
fn say_all() { agents::BUS.put("computer", json!({"computer": ""})); super::tell(); }
/// How it stands with the Bots' computers in all, for the settings.
pub(super) fn place() -> Value { let p = lock(&PLACE); json!({"ready": p.ready, "doing": p.doing, "error": p.error, "most": p.most}) }

// ------------------------------------------------------------------------------------------------------------ one of them

impl Desk {
    fn say(&self) { agents::BUS.put("computer", json!({"computer": self.bot})); }
    fn came_on(self: &Arc<Self>) {
        let d = self.clone();
        thread::spawn(move || {
            // (python is not on root's own path there)
            let helper = include_str!("inside/root.py");
            if run(&["exec", "--detach", "--user", "0", &d.name, "sh", "-c", "exec \"$(command -v python3 || echo /opt/venv/bin/python3)\" -c \"$0\"", helper], secs(20)).is_err() { eprintln!("[openmausbot] {}: nothing can be installed there", d.name); }
            for _ in 0..20 {
                if !d.on.get() { return; }
                if let Some(size) = run(&["exec", "--user", "cua", "--env", "DISPLAY=:1", &d.name, "xrandr", "--current"], secs(10)).ok().as_deref().and_then(size_in) { *lock(&d.size) = size; d.say(); return; }
                sleep(secs(1));
            }
        });
    }
    fn went_off(&self) {
        *lock(&self.person) = None;
        self.let_go();
        { let mut p = lock(&self.picture.0); (p.n, p.jpeg, p.asked) = (0, Default::default(), None); p.given.clear(); }
        self.picture.1.notify_all();
        let bot = self.bot.clone();
        thread::spawn(move || talk::let_go_of_computers(Some(&bot)));
    }
    fn let_go(&self) { if let Some(mut c) = lock(&self.hands).take() { let _ = c.kill(); let _ = c.wait(); } }

    /// Starts it, made new when there is none yet. It is back with everything that was on it.
    fn start(self: &Arc<Self>) -> Result {
        if self.on.get() { return Ok(()); }
        if self.starting.swap(true, Ordering::SeqCst) {
            for _ in 0..240 { if !self.starting.get() { break; } sleep(millis(250)); }
            return if self.on.get() { Ok(()) } else { Err("The computer is still starting. Try again in a moment.".into()) };
        }
        self.say();
        let done = (|| {
            let how = ask("GET", &format!("/api/bots/{}/local-computer", self.bot), None)?;
            let what = match how.text("container") { "running" => return Ok(()), "missing" => "run", _ => "start" };
            ask_long(&format!("/api/bots/{}/local-computer/{what}", self.bot), 180).map(|_| ())
        })();
        self.starting.set(false);
        if done.is_ok() { relist(); }
        self.say();
        done
    }
    fn stop(&self) -> Result {
        if !self.on.get() { return Ok(()); }
        // (the engine holds on to it for some seconds after the Bot's last word)
        let end = Instant::now() + secs(25);
        while ask_long(&format!("/api/bots/{}/local-computer/stop", self.bot), 60).is_err() {
            if talk::busy(&self.bot) || Instant::now() > end { bail!("The Bot is using its computer. Stop the Bot first."); }
            sleep(secs(1));
        }
        relist();
        Ok(())
    }

    // ---- who has the mouse

    fn control(&self, action: &str, lease: &str) -> Result<Value> { ask("POST", &format!("/api/bots/{}/computer/control", self.bot), Some(json!({"action": action, "controlLeaseId": lease}))) }
    fn take(&self, viewer: &str) -> Result {
        if !self.on.get() { bail!("{OFF}"); }
        let had = lock(&self.person).take();
        if let Some(p) = had { let _ = self.control("release", &p.lease); }
        let lease = format!("fridae-{}", rc::random_hex(16));
        if self.control("take", &lease)?["owned"] != true { bail!("Somebody has the mouse there already. Try again in a minute."); }
        // (the first beat: from here on it is given back by itself once nobody looks any more)
        let _ = self.control("check", &lease);
        *lock(&self.person) = Some(Person { viewer: viewer.into(), lease, last: Instant::now(), told: Instant::now() });
        self.say();
        Ok(())
    }
    fn give(&self, viewer: Option<&str>) {
        let gone = { let mut p = lock(&self.person); if viewer.is_none_or(|v| p.as_ref().is_some_and(|p| p.viewer == v)) { p.take() } else { None } };
        let Some(p) = gone else { return };
        self.let_go();
        let _ = self.control("release", &p.lease);
        self.say();
    }
    /// The viewer is still there, or is not and has lost the mouse.
    fn beat(&self, viewer: &str) {
        let due = match &mut *lock(&self.person) {
            Some(p) if p.last.elapsed() > HAND_IDLE || p.told.elapsed() > secs(55) => None,
            Some(p) if p.viewer == viewer && p.told.elapsed() > secs(10) => { p.told = Instant::now(); Some(p.lease.clone()) }
            _ => return,
        };
        match due { None => self.give(None), Some(l) => if self.control("check", &l).is_ok_and(|r| r["owned"] != true) { self.give(None); } }
    }

    // ---- its screen

    /// The newest picture that this view has not had (`Picture::fresh`), waited for up to `wait`. None: nothing changed.
    fn picture(self: &Arc<Self>, viewer: &str, after: u64, more: bool, wait: Duration) -> Option<(u64, Arc<Vec<u8>>)> {
        let (state, news) = &*self.picture;
        let end = Instant::now() + wait;
        let mut p = lock(state);
        p.asked = Some(Instant::now());
        loop {
            if p.fresh(viewer, after, more) { if !p.on { p.on = true; self.film(); } return Some(p.give(viewer)); }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || !self.on.get() { return None; }
            // (also when the one before was just ending)
            if !p.on { p.on = true; self.film(); }
            p = news.wait_for(p, left.min(millis(250)));
        }
    }
    /// One program makes the pictures, only while somebody looks, and only says something when the screen changed.
    fn film(self: &Arc<Self>) {
        let d = self.clone();
        thread::spawn(move || {
            let (w, h) = *lock(&d.size);
            // (first what a fridae that is gone left there: on a still screen it would go on for good. Should the helper not run
            // there, ffmpeg does it, slower.)
            let how = format!("pkill -f '^fridae-screen'; python3 -I -c \"$0\" {FPS} {QUALITY} || exec -a fridae-screen ffmpeg -loglevel error -nostdin -f x11grab -framerate 12 -video_size {w}x{h} -draw_mouse 1 -i :1 -vf mpdecimate=max=0:hi=64:lo=32:frac=0 -vsync vfr -threads 1 -c:v mjpeg -q:v 5 -flush_packets 1 -f mjpeg -");
            // (its stdin is held open for as long as this runs: the helper ends with it)
            let child = program().args(["exec", "--interactive", "--user", "cua", "--env", "DISPLAY=:1", &d.name, "bash", "-c", &how, include_str!("inside/eyes.py")]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).start();
            if let Ok(mut child) = child {
                let out = child.stdout.take();
                let child = Arc::new(Mutex::new(child));
                // (a still screen says nothing, so the reader alone would never notice that nobody looks)
                let (c, e) = (child.clone(), d.clone());
                let end = thread::spawn(move || {
                    while e.on.get() && lock(&e.picture.0).asked.is_some_and(|t| t.elapsed() < LOOKED) { if !matches!(lock(&c).try_wait(), Ok(None)) { break; } sleep(millis(500)); }
                    let _ = lock(&c).kill();
                });
                if let Some(mut out) = out {
                    let (mut buf, mut chunk) = (Vec::new(), vec![0u8; 64 * 1024]);
                    while let Ok(n @ 1..) = out.read(&mut chunk) {
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(one) = cut_pictures(&mut buf) {
                            let mut p = lock(&d.picture.0);
                            p.put(one);
                            d.picture.1.notify_all();
                        }
                        if buf.len() > FRAME_MOST { buf.clear(); }
                    }
                }
                let _ = end.join();
                let _ = lock(&child).wait();
            }
            // (ffmpeg only ends when it next has something to say)
            if d.on.get() { let _ = run(&["exec", "--user", "cua", &d.name, "pkill", "-f", "^fridae-screen"], secs(10)); sleep(millis(500)); }
            lock(&d.picture.0).on = false;
        });
    }
    /// Does these things, in order. A lost reply never repeats one: the pipe is written once.
    fn act(&self, lines: &str) -> Result {
        let mut hands = lock(&self.hands);
        if !hands.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            *hands = Some(program().args(["exec", "--interactive", "--user", "cua", "--env", "DISPLAY=:1", &self.name, "python3", "-c", include_str!("inside/hands.py")]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).start().map_err(|_| "The computer can't be reached.")?);
        }
        let sent = hands.as_mut().and_then(|c| c.stdin.as_mut()).is_some_and(|p| p.write_all(lines.as_bytes()).and_then(|()| p.flush()).is_ok());
        if sent { return Ok(()); }
        if let Some(mut c) = hands.take() { let _ = c.kill(); let _ = c.wait(); }
        Err("The computer's mouse stopped. Look at the screen before you go on.".into())
    }

    fn state(&self, viewer: &str) -> Value {
        let on = self.on.get();
        let by = match &*lock(&self.person) { _ if !on => "", Some(p) if p.viewer == viewer => "you", Some(_) => "other", None if lock(&self.worked).is_some_and(|t| t.elapsed() < AT_IT) => "bot", None => "" };
        let (w, h) = *lock(&self.size);
        let p = lock(&PLACE);
        json!({"ok": true, "has": p.ready || p.doing, "computer": self.bot, "on": on, "starting": self.starting.get(), "preparing": p.doing, "by": by, "width": w, "height": h})
    }
}

/// The Bot used its computer just now.
pub(super) fn used(thread: &str) {
    let now = |bot: &str| { let d = of(bot); let was = lock(&d.worked).replace(Instant::now()); if was.is_none_or(|t| t.elapsed() > AT_IT) { d.say(); } };
    let bot = lock(&THREADS).get(thread).cloned();
    match bot {
        Some(b) => if !b.is_empty() { now(&b) },
        // (one that the Chief of Staff opened for its work: whose it is is asked once)
        None => {
            lock(&THREADS).insert(thread.into(), String::new());
            let thread = thread.to_string();
            thread::spawn(move || if let Some(b) = talk::owner(&thread) { now(&b); lock(&THREADS).insert(thread, b); });
        }
    }
}
/// Which conversation is whose, for what comes in by conversation.
static THREADS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
pub(super) fn knows(b: &Bot) { lock(&THREADS).insert(b.thread.clone(), b.id.clone()); }
/// The user said that they are done there.
pub(super) fn hands_off(bot: &str) { of(bot).give(None); }
/// The Bot is gone, and its computer with it: the engine removes it.
pub(super) fn forget(bot: &str) {
    let d = lock(&ALL).get(bot).cloned();
    // (the engine keeps one whose mouse a person has)
    if let Some(d) = d { d.give(None); d.on.set(false); d.went_off(); }
    lock(&ALL).remove(bot);
}

/// Cuts whole pictures off the front of what came in. (Inside a JPEG an FF is always followed by a 0 or a restart mark.)
fn cut_pictures(buf: &mut Vec<u8>) -> Option<Vec<u8>> {
    let mut last = None;
    while let Some(end) = buf.windows(2).position(|w| w == [0xff, 0xd9]) {
        let rest = buf.split_off(end + 2);
        let one = mem::replace(buf, rest);
        if one.starts_with(&[0xff, 0xd8]) { last = Some(one); }
    }
    last
}
/// The screen's size in what xrandr says: "… current 1280 x 900, maximum …".
fn size_in(said: &str) -> Option<(i64, i64)> {
    let mut w = said.split_once("current ")?.1.split([' ', ',']).filter(|w| !w.is_empty());
    let (x, _, y) = (w.next()?.parse().ok()?, w.next()?, w.next()?.parse().ok()?);
    (x > 0 && y > 0).then_some((x, y))
}

// ------------------------------------------------------------------------------------------------------- mouse and keyboard

/// What a page calls a key, as X does. None for what is no key.
fn keysym(key: &str) -> Option<String> {
    let mut c = key.chars();
    if let (Some(one), None) = (c.next(), c.next()) { return (!one.is_control()).then(|| format!("U{:04X}", one as u32)); }
    let name = match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => "Return", "escape" | "esc" => "Escape", "backspace" => "BackSpace", "tab" => "Tab", "space" => "space",
        "delete" | "del" => "Delete", "insert" => "Insert", "home" => "Home", "end" => "End", "pageup" => "Prior", "pagedown" => "Next",
        "arrowup" | "up" => "Up", "arrowdown" | "down" => "Down", "arrowleft" | "left" => "Left", "arrowright" | "right" => "Right",
        "ctrl" | "control" => "Control_L", "alt" => "Alt_L", "shift" => "Shift_L", "meta" | "super" | "cmd" => "Super_L",
        k if k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n)) => return Some(key.to_ascii_uppercase()),
        _ => return None,
    };
    Some(name.into())
}
fn chord(keys: &str) -> Option<String> {
    if keys == "+" { return keysym("+"); }
    let all: Option<Vec<String>> = keys.split('+').map(keysym).collect();
    all.filter(|a| (1..=4).contains(&a.len())).map(|a| a.join("+"))
}
/// What the page sent, as lines for the program that does it. Nothing a caller wrote is passed on as it is.
fn lines(e: &Value, (w, h): (i64, i64)) -> Option<String> {
    let to = || Some(format!("move {} {}\n", e["x"].as_i64()?.clamp(0, w - 1), e["y"].as_i64()?.clamp(0, h - 1)));
    let button = match e["b"].as_u64() { Some(b @ 1..=3) => b, _ => 1 };
    Some(match e.text("t") {
        "move" => to()?,
        "down" => to()? + &format!("down {button}\n"),
        "up" => to()? + &format!("up {button}\n"),
        "wheel" => [(e["dy"].as_i64().unwrap_or(0), 4, 5), (e["dx"].as_i64().unwrap_or(0), 6, 7)].iter().filter(|(n, ..)| *n != 0).fold(to()?, |s, (n, less, more)| s + &format!("click {} {}\n", if *n < 0 { less } else { more }, n.unsigned_abs().min(10))),
        "key" => format!("key {}\n", chord(e.str("k")?)?),
        "text" => e.str("s").filter(|s| s.len() <= 8192)?.chars().filter_map(|c| match c { '\n' | '\r' => Some("Return".into()), '\t' => Some("Tab".into()), c => keysym(&c.to_string()) }).fold(String::new(), |s, k| s + "key " + &k + "\n"),
        _ => return None,
    })
}

// ------------------------------------------------------------------------------------------------------------ for the page

/// The Bot that a chat is, when it may have a computer.
fn bot_in(chat: &str) -> Option<manager::Manager> { manager::of_chat(chat).filter(|m| super::on() && m.by == crate::bots::ENGINE) }
fn shown_for(chat: &str) -> Option<Arc<Desk>> { bot_in(chat).filter(|m| !m.bot.agent.is_empty()).map(|m| of(&m.bot.agent)) }
/// Those that are made right now, so that they have one.
static MAKING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);
/// Turned on by the user, for a Bot that nobody has spoken to yet too: it is made for that.
fn turn_on(chat: &str) -> Result {
    let m = bot_in(chat).ok_or(NONE)?;
    if m.no_computer { bail!("This Bot works without a computer. Give it one first."); }
    if !lock(&PLACE).ready { bail!("The Bots' computers are still being set up. Try again in a few minutes."); }
    if !m.bot.agent.is_empty() && talk::has_desk(&m.bot.agent) { return of(&m.bot.agent).start(); }
    if !lock(&MAKING).insert(m.seat()) { return Ok(()); }
    say_all();
    let done = talk::ensure(&m.seat()).and_then(|b| { hand_out()?; if !talk::has_desk(&b.id) { bail!("This server has room for {} computers, and other Bots have them.", lock(&PLACE).most); } of(&b.id).start() });
    lock(&MAKING).remove(&m.seat());
    say_all();
    done
}
const NONE: &str = "This chat has no computer.";
fn stands(chat: &str, viewer: &str) -> Value {
    let Some(m) = bot_in(chat) else { return json!({"ok": true, "has": false}) };
    // (one lock after the other, never two at once)
    let making = lock(&MAKING).contains(&m.seat());
    if !m.bot.agent.is_empty() { let mut s = of(&m.bot.agent).state(viewer); if making { s["starting"] = json!(true); } s["allowed"] = json!(!m.no_computer); return s; }
    let (ready, doing) = { let p = lock(&PLACE); (p.ready, p.doing) };
    json!({"ok": true, "has": ready || doing, "computer": "", "on": false, "starting": making, "preparing": doing, "allowed": !m.no_computer, "by": "", "width": 1280, "height": 900})
}

/// GET /api/computer?chat=&viewer=: how it stands.
pub fn api_get(chat: &str, viewer: &str) -> Value {
    if let Some(d) = shown_for(chat) { d.beat(viewer); }
    stands(chat, viewer)
}
/// GET /api/computer/frame?chat=&viewer=&after=[&more=1]: the screen once it differs from picture `after`, or nothing after a while.
fn next_frame(chat: &str, viewer: &str, after: u64, more: bool) -> (Value, Option<Arc<Vec<u8>>>) {
    let Some(d) = shown_for(chat) else { return (err_json(NONE), None) };
    d.beat(viewer);
    let got = if d.on.get() { d.picture(viewer, after, more, secs(8)) } else { None };
    let mut out = d.state(viewer);
    let Some((n, jpeg)) = got else { return (out, None) };
    out["n"] = json!(n);
    (out, Some(jpeg))
}
/// As JSON, for a page from before there was the other way.
pub fn api_frame(chat: &str, viewer: &str, after: u64) -> Value {
    use base64::Engine;
    let (mut out, jpeg) = next_frame(chat, viewer, after, false);
    if let Some(jpeg) = jpeg { out["jpeg"] = json!(base64::engine::general_purpose::STANDARD.encode(&*jpeg)); }
    out
}
/// With `raw=1`: how long the JSON is (4 bytes, the largest first), the JSON, and the picture as it is.
pub fn api_frame_raw(chat: &str, viewer: &str, after: u64, more: bool) -> Vec<u8> {
    let (out, jpeg) = next_frame(chat, viewer, after, more);
    framed(&out, jpeg.as_deref().map_or(&[], |j| j))
}
fn framed(said: &Value, jpeg: &[u8]) -> Vec<u8> {
    let said = said.to_string();
    [&(said.len() as u32).to_be_bytes()[..], said.as_bytes(), jpeg].concat()
}

/// POST /api/computer {chat, viewer, action: start | stop | take | give | input | allow | never}
pub fn api_post(body: &Value) -> Value {
    let (chat, viewer) = (body.text("chat"), body.text("viewer"));
    if let on @ ("allow" | "never") = body.text("action") {
        let Some(m) = bot_in(chat) else { return err_json(NONE) };
        manager::set_computer(&m.seat(), on == "allow");
        if on == "never" && let Some(d) = shown_for(chat) { d.give(None); let _ = d.stop(); }
        // (what the Bot knows of itself changes with its next message)
        again();
        say_all();
        return stands(chat, viewer);
    }
    if body.text("action") == "start" { let done = turn_on(chat); let mut s = stands(chat, viewer); if let Err(e) = done { (s["ok"], s["error"]) = (json!(false), json!(e)); } return s; }
    let Some(d) = shown_for(chat) else { return err_json(NONE) };
    if viewer.is_empty() || viewer.len() > 64 { return err_json("The view has no name."); }
    let done = match body.text("action") {
        "stop" => { d.give(None); d.stop() }
        "take" => d.take(viewer),
        "give" => { d.give(Some(viewer)); Ok(()) }
        "input" => {
            match &mut *lock(&d.person) { Some(p) if p.viewer == viewer => p.last = Instant::now(), _ => return json!({"ok": false, "lost": true, "error": "You no longer have the mouse there. Press Take control again."}) }
            d.beat(viewer);
            let size = *lock(&d.size);
            let all: String = body["events"].as_array().into_iter().flatten().take(200).filter_map(|e| lines(e, size)).collect();
            return match d.act(&all) { Ok(()) => json!({"ok": true}), Err(e) => err_json(e) };
        }
        _ => Err("That is not something it can do.".into()),
    };
    let mut s = d.state(viewer);
    if let Err(e) = done { (s["ok"], s["error"]) = (json!(false), json!(e)); }
    s
}

#[cfg(test)]
#[path = "desk_tests.rs"]
mod tests;
