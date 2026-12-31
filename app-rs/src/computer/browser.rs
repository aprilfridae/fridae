//! What a Bot does in its computer's browser: it reads a page as lines, presses what has a ref, fills in fields.
//!
//! The tab in front is the one that counts. That is what the screen shows, so a Bot and the user who watches or takes over
//! always mean the same page.
use super::{link::Link, machine::Machine};
use crate::prelude::*;

const PAGE: &str = include_str!("page.js");
/// The scripts' own world in each document.
const WORLD: &str = "fridae";
const ASK: Duration = secs(12);
const FRAMES_MOST: usize = 24;

#[derive(Clone, Default)]
struct Target { id: String, session: String, /** the session it was found from: a frame's page */ parent: String, page: bool, url: String, title: String }
#[derive(Clone)]
pub(super) struct Dialog { session: String, pub kind: String, pub message: String }

#[derive(Default)]
struct Seen {
    targets: Vec<Target>,
    dialog: Option<Dialog>,
    /// frames by number, as they stand in a ref, and the document each held when it was last read
    frames: Vec<(String, String)>,
    downloads: Vec<String>,
    /// a page that asked for a file: its session, and the box the file goes in
    chooser: Option<(String, Value)>,
    /// the highest number a ref has had
    refs: u64,
    names: HashMap<String, String>,
}

/// One document of the page in front.
#[derive(Clone, Debug)]
pub(super) struct Place { session: String, frame: String, document: String, pub url: String, root: bool, tag: String }

pub(super) struct Browser { link: Arc<Link>, seen: Arc<Mutex<Seen>>, machine: Machine, /** what was written down last */ kept: Mutex<String> }

/// What the browser itself forgets when it ends: the pages it had, and the sign-ins that have no date. In its own profile's
/// folder, so it is as safe there as the rest of them, and goes with the computer.
const KEPT: &str = "/home/bot/.browser/fridae.json";

/// What a page answered to something done to it.
pub(super) enum Said { Done, /** why it could not be done, for the Bot */ No(String) }

fn heard(seen: &Mutex<Seen>, link: &Arc<Link>, method: &str, session: &str, p: &Value) {
    let mut s = lock(seen);
    let info = &p["targetInfo"];
    match method {
        "Target.attachedToTarget" => {
            let (own, kind) = (p.text("sessionId").to_string(), info.text("type"));
            if !matches!(kind, "page" | "iframe") || info.text("url").starts_with("devtools://") {
                drop(s);
                return link.tell(session, "Target.detachFromTarget", json!({"sessionId": own}));
            }
            s.targets.retain(|t| t.session != own);
            s.targets.push(Target { id: info.text("targetId").into(), session: own.clone(), parent: session.into(), page: kind == "page", url: info.text("url").into(), title: info.text("title").into() });
            drop(s);
            link.tell(&own, "Page.enable", json!({}));
            // (its own window for picking files would show this computer's, which has none to give)
            link.tell(&own, "Page.setInterceptFileChooserDialog", json!({"enabled": true}));
            link.tell(&own, "Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}));
        }
        "Target.detachedFromTarget" => {
            let gone = p.text("sessionId");
            s.targets.retain(|t| t.session != gone && t.parent != gone);
            if s.dialog.as_ref().is_some_and(|d| d.session == gone) { s.dialog = None; }
            if s.chooser.as_ref().is_some_and(|c| c.0 == gone) { s.chooser = None; }
        }
        "Target.targetInfoChanged" => for t in s.targets.iter_mut().filter(|t| t.id == info.text("targetId")) { (t.url, t.title) = (info.text("url").into(), info.text("title").into()); },
        "Page.javascriptDialogOpening" => s.dialog = Some(Dialog { session: session.into(), kind: p.text("type").into(), message: clamp_chars(p.text("message"), 500) }),
        "Page.javascriptDialogClosed" => s.dialog = None,
        "Page.fileChooserOpened" => s.chooser = Some((session.into(), p["backendNodeId"].clone())),
        "Browser.downloadWillBegin" => { s.names.insert(p.text("guid").into(), p.text("suggestedFilename").into()); }
        // (a second one of the same name is kept under another: the path says which)
        "Browser.downloadProgress" if p["state"] == "completed" => { let n = s.names.remove(p.text("guid")); if let Some(n) = p.str("filePath").and_then(|f| f.rsplit('/').next()).filter(|f| !f.is_empty()).map(str::to_string).or(n) { s.downloads.push(n); } }
        _ => {}
    }
}

/// An address a Bot may send its browser to: a web page. `example.com` is meant as https.
pub(super) fn address(raw: &str) -> Result<String> {
    const NO: &str = "That is not a web address. Use one like https://example.com.";
    let raw = raw.trim();
    if raw == "about:blank" { return Ok(raw.into()); }
    let whole = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let (scheme, rest) = whole.split_once("://").ok_or(NO)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let fine = matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") && !host.is_empty() && !host.contains('@')
        && whole.len() <= 4096 && !whole.chars().any(|c| c.is_control() || c.is_whitespace());
    if fine { Ok(whole) } else { Err(NO.into()) }
}

/// The host of an address, without its port.
pub(super) fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or("", |(_, r)| r).split(['/', '?', '#']).next().unwrap_or("");
    let rest = rest.rsplit('@').next().unwrap_or("");
    let host = if rest.starts_with('[') { rest.split_inclusive(']').next().unwrap_or("") } else { rest.split(':').next().unwrap_or("") };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether a login saved for `domain` may be typed into a page: the site itself or a part of it, and over a secure line.
/// Only a machine of the user's own network may do without one.
pub(super) fn belongs(url: &str, domain: &str) -> bool {
    let (host, domain) = (host_of(url), domain.trim().trim_start_matches("www.").to_ascii_lowercase());
    if host.is_empty() || domain.is_empty() || !(host == domain || host.ends_with(&format!(".{domain}"))) { return false; }
    let own = host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_private() || ip.is_loopback());
    url.to_ascii_lowercase().starts_with("https://") || own
}

/// A key as DevTools wants it: its name, its place on the keyboard, its number, and what it types.
fn key_of(name: &str) -> Option<(String, String, u32, String)> {
    let s = |a: &str, b: &str, n: u32, t: &str| Some((a.to_string(), b.to_string(), n, t.to_string()));
    match name.to_ascii_lowercase().as_str() {
        "enter" | "return" => s("Enter", "Enter", 13, "\r"),
        "tab" => s("Tab", "Tab", 9, ""),
        "escape" | "esc" => s("Escape", "Escape", 27, ""),
        "backspace" => s("Backspace", "Backspace", 8, ""),
        "delete" | "del" => s("Delete", "Delete", 46, ""),
        "space" => s(" ", "Space", 32, " "),
        "home" => s("Home", "Home", 36, ""),
        "end" => s("End", "End", 35, ""),
        "pageup" | "prior" | "page_up" => s("PageUp", "PageUp", 33, ""),
        "pagedown" | "next" | "page_down" => s("PageDown", "PageDown", 34, ""),
        "up" | "arrowup" => s("ArrowUp", "ArrowUp", 38, ""),
        "down" | "arrowdown" => s("ArrowDown", "ArrowDown", 40, ""),
        "left" | "arrowleft" => s("ArrowLeft", "ArrowLeft", 37, ""),
        "right" | "arrowright" => s("ArrowRight", "ArrowRight", 39, ""),
        _ => {
            let mut c = name.chars();
            let (Some(one), None) = (c.next(), c.next()) else { return None };
            let up = one.to_ascii_uppercase();
            let code = if up.is_ascii_uppercase() { format!("Key{up}") } else if up.is_ascii_digit() { format!("Digit{up}") } else { String::new() };
            Some((one.to_string(), code, if up.is_ascii_alphanumeric() { up as u32 } else { 0 }, one.to_string()))
        }
    }
}

/// `ctrl+shift+k`: the modifiers' bits, and the key.
fn chord(keys: &str) -> Option<(u32, (String, String, u32, String))> {
    let mut parts: Vec<&str> = if keys == "+" { vec!["+"] } else { keys.split('+').collect() };
    let key = key_of(parts.pop()?)?;
    let bits = parts.iter().try_fold(0, |all, m| Some(all | match m.to_ascii_lowercase().as_str() { "alt" => 1, "ctrl" | "control" => 2, "meta" | "super" | "cmd" => 4, "shift" => 8, _ => return None }))?;
    Some((bits, key))
}
pub(super) fn is_key(keys: &str) -> bool { chord(keys).is_some() }

impl Browser {
    pub(super) fn open(m: &Machine) -> Result<Browser> {
        let seen: Arc<Mutex<Seen>> = Default::default();
        let s = seen.clone();
        let link = Link::open(m, move |l, method, session, p| heard(&s, l, method, session, p))?;
        let b = Browser { link, seen, machine: m.clone(), kept: Default::default() };
        b.link.ask("", "Target.setDiscoverTargets", json!({"discover": true}), ASK)?;
        b.link.ask("", "Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}), ASK)?;
        let _ = b.link.ask("", "Browser.setDownloadBehavior", json!({"behavior": "allow", "downloadPath": "/home/bot/Downloads", "eventsEnabled": true}), ASK);
        b.put_back();
        Ok(b)
    }

    /// A browser that started anew is given what it had. One that only lost the line to us still has it.
    fn put_back(&self) {
        let Some(had) = self.machine.exec(&["cat", KEPT], None, secs(10)).ok().and_then(|t| parse_json(&t)) else { return };
        if had["run"] == self.link.run.as_str() { return; }
        let cookies: Vec<Value> = had["cookies"].as_array().into_iter().flatten().map(as_set).collect();
        if !cookies.is_empty() && self.link.ask("", "Storage.setCookies", json!({"cookies": cookies}), ASK).is_err() {
            // (one the browser won't take must not cost the others)
            for c in cookies { let _ = self.link.ask("", "Storage.setCookies", json!({"cookies": [c]}), ASK); }
        }
        let Ok(first) = self.front() else { return };
        for (i, url) in had["pages"].as_array().into_iter().flatten().filter_map(Value::as_str).take(12).enumerate() {
            if i == 0 { let _ = self.link.ask(&first.session, "Page.navigate", json!({"url": url}), secs(20)); }
            else { let _ = self.link.ask("", "Target.createTarget", json!({"url": url}), ASK); }
        }
    }

    /// Writes down what `put_back` needs, when it changed.
    pub(super) fn keep(&self) {
        let Ok(got) = self.link.ask("", "Storage.getCookies", json!({}), ASK) else { return };
        let mut cookies: Vec<Value> = got["cookies"].as_array().into_iter().flatten().filter(|c| c["session"] == true).cloned().collect();
        cookies.sort_by_key(|c| c.to_string());
        let pages: Vec<String> = self.pages().into_iter().map(|t| t.url).filter(|u| u.starts_with("http")).collect();
        let now = json!({"run": self.link.run, "cookies": cookies, "pages": pages}).to_string();
        let mut kept = lock(&self.kept);
        if *kept == now { return; }
        if self.machine.exec(&["sh", "-c", &format!("umask 077; cat > {KEPT}.new && mv {KEPT}.new {KEPT}")], Some(now.clone()), secs(10)).is_ok() { *kept = now; }
    }

    pub(super) fn alive(&self) -> bool { self.link.alive() }
    pub(super) fn dialog(&self) -> Option<Dialog> { lock(&self.seen).dialog.clone() }
    pub(super) fn take_downloads(&self) -> Vec<String> { mem::take(&mut lock(&self.seen).downloads) }

    // ---------------------------------------------------------------------------------------------------- which page

    fn pages(&self) -> Vec<Target> { lock(&self.seen).targets.iter().filter(|t| t.page).cloned().collect() }

    /// The tab the screen shows; among several windows the one opened last, which lies on top.
    fn front(&self) -> Result<Target> {
        if let Some(d) = self.dialog() && let Some(t) = self.pages().into_iter().find(|t| t.session == d.session) { return Ok(t); }
        for _ in 0..30 {
            let mut pages = self.pages();
            if pages.len() == 1 { return Ok(pages.remove(0)); }
            let shown = pages.iter().rev().find(|t| self.link.ask(&t.session, "Runtime.evaluate", json!({"expression": "document.visibilityState", "returnByValue": true}), secs(2)).is_ok_and(|v| v["result"]["value"] == "visible"));
            if let Some(t) = shown { return Ok(t.clone()); }
            if let Some(t) = pages.pop() {
                let _ = self.link.ask("", "Target.activateTarget", json!({"targetId": t.id}), secs(3));
            } else {
                let _ = self.link.ask("", "Target.createTarget", json!({"url": "about:blank"}), secs(5));
            }
            sleep(millis(150));
        }
        bail!("The browser has no page open.")
    }

    /// The open tabs, and which is in front.
    pub(super) fn tabs(&self) -> Vec<(String, String, bool)> {
        let front = self.front().map(|t| t.id).unwrap_or_default();
        self.pages().into_iter().map(|t| (t.title, t.url, t.id == front)).collect()
    }
    pub(super) fn tab(&self, n: usize, close: bool) -> Result {
        let t = self.pages().get(n.wrapping_sub(1)).cloned().ok_or("There is no such tab.")?;
        if close && self.pages().len() == 1 { self.link.ask("", "Target.createTarget", json!({"url": "about:blank"}), ASK)?; }
        self.link.ask("", if close { "Target.closeTarget" } else { "Target.activateTarget" }, json!({"targetId": t.id}), ASK)?;
        sleep(millis(150));
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------- its documents

    /// Every document of a page, the page's own first. A frame of another site lives in a session of its own.
    fn places(&self, page: &Target) -> Result<Vec<Place>> {
        let mut out: Vec<Place> = Vec::new();
        let mut sessions = vec![page.session.clone()];
        while let Some(session) = sessions.pop() {
            let tree = match self.link.ask(&session, "Page.getFrameTree", json!({}), ASK) { Ok(t) => t, Err(e) if out.is_empty() => return Err(e), Err(_) => continue };
            let mut nodes = vec![(&tree["frameTree"], true)];
            while let Some((node, root)) = nodes.pop() {
                let f = &node["frame"];
                if out.len() < FRAMES_MOST { out.push(Place { session: session.clone(), frame: f.text("id").into(), document: f.text("loaderId").into(), url: f.text("url").into(), root, tag: String::new() }); }
                nodes.extend(node["childFrames"].as_array().into_iter().flatten().map(|c| (c, false)));
            }
            sessions.extend(lock(&self.seen).targets.iter().filter(|t| !t.page && t.parent == session).map(|t| t.session.clone()));
        }
        let mut s = lock(&self.seen);
        for p in &mut out {
            let n = s.frames.iter().position(|(f, _)| *f == p.frame).unwrap_or_else(|| { s.frames.push((p.frame.clone(), String::new())); s.frames.len() - 1 });
            p.tag = if n == 0 { "e".into() } else { format!("f{n}e") };
        }
        Ok(out)
    }

    fn eval(&self, at: &Place, what: &str, value: bool, limit: Duration) -> Result<Value> {
        let world = self.link.ask(&at.session, "Page.createIsolatedWorld", json!({"frameId": at.frame, "worldName": WORLD}), ASK)?;
        let got = self.link.ask(&at.session, "Runtime.evaluate", json!({"expression": format!("{PAGE}\n;{what}"), "contextId": world["executionContextId"], "returnByValue": value, "awaitPromise": true}), limit)?;
        if got["exceptionDetails"].is_object() {
            eprintln!("[computer] page: {}", clamp_chars(got["exceptionDetails"]["exception"].text("description"), 300));
            bail!("The page couldn't be read.");
        }
        Ok(if value { got["result"]["value"].clone() } else { got["result"].clone() })
    }

    /// The page as lines, its frames in their places.
    fn lines(&self, all: &[Place], at: &Place, deep: usize) -> Vec<String> {
        let Ok(got) = self.eval(at, &format!("fridae.read({}, {})", json!(at.tag), lock(&self.seen).refs), true, ASK) else { return Vec::new() };
        {
            let mut s = lock(&self.seen);
            s.refs = s.refs.max(got["last"].as_u64().unwrap_or(0));
            if let Some(f) = s.frames.iter_mut().find(|(f, _)| *f == at.frame) { f.1 = at.document.clone(); }
        }
        let mut out = Vec::new();
        for l in got["lines"].as_array().into_iter().flatten() {
            if let Some(s) = l.as_str() { out.push(s.to_string()); continue; }
            let inner = (deep < 4).then(|| self.eval(at, &format!("fridae.frameOf({})", l["frame"]), false, ASK).ok()).flatten()
                .and_then(|o| self.link.ask(&at.session, "DOM.describeNode", json!({"objectId": o["objectId"]}), ASK).ok())
                .and_then(|n| all.iter().find(|p| p.frame == n["node"].text("frameId")));
            let Some(inner) = inner else { continue };
            let text = self.lines(all, inner, deep + 1);
            if !text.is_empty() { out.push(format!("(frame of {})", host_of(&inner.url))); out.extend(text); out.push("(end of frame)".into()); }
        }
        out
    }

    /// Title, address and the page's lines.
    pub(super) fn read(&self) -> Result<(String, String, Vec<String>)> {
        if self.dialog().is_some() { return Ok(Default::default()); }
        let page = self.front()?;
        let all = self.places(&page)?;
        let top = all.first().ok_or("The page couldn't be read.")?;
        let lines = self.lines(&all, top, 0);
        let title = self.eval(top, "document.title", true, ASK).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or(page.title);
        Ok((title, top.url.clone(), lines))
    }
    /// Where the browser is, without a look at the page.
    pub(super) fn whereabouts(&self) -> (String, String) { self.front().map(|t| (t.title, t.url)).unwrap_or_default() }

    /// The document and number behind a ref. One from a page that is gone is refused: the same number means something else now.
    fn find(&self, r: &str) -> Result<(Place, u64, Target)> {
        const ODD: &str = "That is not a ref. Refs look like e12 and stand in front of what can be pressed or filled in.";
        const OLD: &str = "That ref is from an earlier page. Use one from the page as it is now.";
        let (tag, n) = r.trim().trim_matches(['[', ']']).rsplit_once('e').ok_or(ODD)?;
        let (tag, n) = (format!("{tag}e"), n.parse::<u64>().map_err(|_| ODD)?);
        let page = self.front()?;
        let at = self.places(&page)?.into_iter().find(|p| p.tag == tag).ok_or(OLD)?;
        if !lock(&self.seen).frames.iter().any(|(f, d)| *f == at.frame && *d == at.document) { bail!("{OLD}"); }
        Ok((at, n, page))
    }

    /// Where a document's corner is on the page.
    fn corner(&self, at: &Place) -> Result<(f64, f64)> {
        let of = |session: &str, frame: &str| -> Result<(f64, f64)> {
            let owner = self.link.ask(session, "DOM.getFrameOwner", json!({"frameId": frame}), ASK)?;
            let q = self.link.ask(session, "DOM.getContentQuads", json!({"backendNodeId": owner["backendNodeId"]}), ASK)?;
            let q = &q["quads"][0];
            Ok((q[0].as_f64().ok_or("The frame isn't visible.")?, q[1].as_f64().unwrap_or(0.0)))
        };
        let (mut x, mut y) = if at.root { (0.0, 0.0) } else { of(&at.session, &at.frame)? };
        let mut session = at.session.clone();
        for _ in 0..8 {
            let Some(t) = lock(&self.seen).targets.iter().find(|t| t.session == session).cloned() else { break };
            if t.page { break; }
            let (dx, dy) = of(&t.parent, &t.id)?;
            (x, y, session) = (x + dx, y + dy, t.parent);
        }
        Ok((x, y))
    }

    // ------------------------------------------------------------------------------------------------- what is done

    pub(super) fn go(&self, url: &str) -> Result {
        let page = self.front()?;
        if let Some(d) = self.dialog() { let _ = self.answer(d.kind == "beforeunload", None); }
        let got = self.link.ask(&page.session, "Page.navigate", json!({"url": url}), secs(30))?;
        if let Some(d) = self.dialog().filter(|d| d.kind == "beforeunload") { let _ = d; let _ = self.answer(true, None); }
        if let Some(e) = got.str("errorText").nonempty() && e != "net::ERR_ABORTED" { bail!("The page didn't open: {}", plain_error(e)); }
        self.settle(secs(15));
        Ok(())
    }
    pub(super) fn new_tab(&self, url: &str) -> Result {
        self.link.ask("", "Target.createTarget", json!({"url": "about:blank"}), ASK)?;
        sleep(millis(200));
        self.go(url)
    }
    pub(super) fn history(&self, step: i64) -> Result {
        let page = self.front()?;
        let h = self.link.ask(&page.session, "Page.getNavigationHistory", json!({}), ASK)?;
        let to = h["currentIndex"].as_i64().unwrap_or(0) + step;
        let entry = usize::try_from(to).ok().and_then(|i| h["entries"].get(i)).ok_or("There is no page to go to that way.")?;
        self.link.ask(&page.session, "Page.navigateToHistoryEntry", json!({"entryId": entry["id"]}), ASK)?;
        self.settle(secs(10));
        Ok(())
    }
    pub(super) fn reload(&self) -> Result {
        let page = self.front()?;
        self.link.ask(&page.session, "Page.reload", json!({}), ASK)?;
        self.settle(secs(15));
        Ok(())
    }
    pub(super) fn to_front(&self) { if let Ok(p) = self.front() { let _ = self.link.ask(&p.session, "Page.bringToFront", json!({}), secs(3)); } }

    /// Waits until the page in front has loaded and stopped moving, or a question of its own covers it.
    pub(super) fn settle(&self, most: Duration) {
        let end = Instant::now() + most;
        sleep(millis(120));
        while Instant::now() < end && self.dialog().is_none() && self.alive() {
            let ready = self.front().and_then(|p| self.places(&p)).and_then(|all| self.eval(&all[0], "fridae.still(250, 1800)", true, secs(4)));
            // (an error: the document was replaced while it was looked at)
            match ready { Ok(v) if v["ready"] == "complete" => return, _ => sleep(millis(100)) }
        }
    }

    fn mouse(&self, page: &Target, kind: &str, x: f64, y: f64, more: Value) -> Result {
        let mut p = json!({"type": kind, "x": x, "y": y});
        if let (Some(p), Value::Object(more)) = (p.as_object_mut(), more) { p.extend(more); }
        match self.link.ask(&page.session, "Input.dispatchMouseEvent", p, secs(4)) {
            // (a press that opens a question is only answered once that is)
            Err(_) if self.dialog().is_some() => Ok(()),
            r => r.map(|_| ()),
        }
    }

    pub(super) fn click(&self, r: &str, twice: bool) -> Result<Said> {
        let (at, n, page) = self.find(r)?;
        let aim = self.eval(&at, &format!("fridae.aim({n})"), true, ASK)?;
        if let Some(no) = refused(&aim) { return Ok(Said::No(no)); }
        let (dx, dy) = self.corner(&at)?;
        let (x, y) = (dx + aim["x"].as_f64().unwrap_or(0.0), dy + aim["y"].as_f64().unwrap_or(0.0));
        self.mouse(&page, "mouseMoved", x, y, json!({}))?;
        for n in 1..=if twice { 2 } else { 1 } {
            self.mouse(&page, "mousePressed", x, y, json!({"button": "left", "buttons": 1, "clickCount": n}))?;
            self.mouse(&page, "mouseReleased", x, y, json!({"button": "left", "clickCount": n}))?;
        }
        Ok(Said::Done)
    }

    pub(super) fn hover(&self, r: &str) -> Result<Said> {
        let (at, n, page) = self.find(r)?;
        let aim = self.eval(&at, &format!("fridae.aim({n})"), true, ASK)?;
        if let Some(no) = refused(&aim) { return Ok(Said::No(no)); }
        let (dx, dy) = self.corner(&at)?;
        self.mouse(&page, "mouseMoved", dx + aim["x"].as_f64().unwrap_or(0.0), dy + aim["y"].as_f64().unwrap_or(0.0), json!({}))?;
        Ok(Said::Done)
    }

    fn key(&self, session: &str, bits: u32, (key, code, vk, text): (String, String, u32, String)) -> Result {
        let types = if bits & 7 == 0 { text } else { String::new() };
        let mut down = json!({"type": if types.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": bits});
        if !types.is_empty() { (down["text"], down["unmodifiedText"]) = (json!(types), json!(types)); }
        match self.link.ask(session, "Input.dispatchKeyEvent", down, secs(4)) { Err(_) if self.dialog().is_some() => return Ok(()), r => r? };
        self.link.tell(session, "Input.dispatchKeyEvent", json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": bits}));
        Ok(())
    }
    pub(super) fn press(&self, keys: &str) -> Result {
        let (bits, key) = chord(keys).ok_or("That is not a key. Use one like Enter, Tab, ArrowDown or ctrl+a.")?;
        self.key(&self.front()?.session, bits, key)
    }
    /// Into whatever has the focus: key by key, as sites that look at each one expect, and a long text at once.
    pub(super) fn write(&self, text: &str) -> Result {
        let session = self.front()?.session;
        if text.chars().count() > 300 { return self.link.ask(&session, "Input.insertText", json!({"text": text}), ASK).map(|_| ()); }
        for c in text.chars() {
            match c {
                '\n' => self.key(&session, 0, key_of("enter").unwrap())?,
                '\t' => self.key(&session, 0, key_of("tab").unwrap())?,
                c if c.is_control() => {}
                c => match key_of(&c.to_string()) {
                    Some(k) if c.is_ascii() => self.key(&session, if c.is_ascii_uppercase() { 8 } else { 0 }, k)?,
                    _ => { self.link.ask(&session, "Input.insertText", json!({"text": c.to_string()}), ASK)?; }
                },
            }
        }
        Ok(())
    }

    fn fill_at(&self, at: &Place, n: u64, text: &str) -> Result<Said> {
        let held = self.eval(at, &format!("fridae.hold({n})"), true, ASK)?;
        if let Some(no) = refused(&held) { return Ok(Said::No(no)); }
        if held["select"] == true {
            let got = self.eval(at, &format!("fridae.choose({n}, {})", json!(text)), true, ASK)?;
            return Ok(refused(&got).map_or(Said::Done, Said::No));
        }
        if held["set"] == true {
            let got = self.eval(at, &format!("fridae.put({n}, {})", json!(text)), true, ASK)?;
            return Ok(if got["ok"] == true { Said::Done } else { Said::No("it didn't take that. A date goes in as 2026-01-31, a time as 14:30".into()) });
        }
        if text.is_empty() { self.press("Delete")?; } else { self.write(text)?; }
        if held["one"] == true { return Ok(Said::Done); }
        let is = self.eval(at, &format!("fridae.holds({n})"), true, ASK).unwrap_or(Value::Null);
        let is = is.text("is");
        let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        Ok(match (bare(is) == bare(text), held["secret"] == true) {
            (true, _) => Said::Done,
            (false, true) => Said::No("the field didn't take it as typed".into()),
            (false, false) => Said::No(format!("the field now holds {}", json!(clamp_chars(is, 200)))),
        })
    }
    pub(super) fn fill(&self, r: &str, text: &str) -> Result<Said> {
        let (at, n, _) = self.find(r)?;
        self.fill_at(&at, n, text)
    }

    pub(super) fn scroll(&self, r: Option<&str>, dx: i64, dy: i64) -> Result<Value> {
        let (at, n) = match r { Some(r) => { let (at, n, _) = self.find(r)?; (at, n) } None => (self.places(&self.front()?)?.remove(0), 0) };
        self.eval(&at, &format!("fridae.scroll({n}, {dx}, {dy})"), true, ASK)
    }
    /// Whether some document of the page has these words, looked for until it has or `most` is over.
    pub(super) fn wait_for(&self, text: &str, most: Duration, stop: &dyn Fn() -> bool) -> bool {
        let end = Instant::now() + most;
        loop {
            let there = self.front().and_then(|p| self.places(&p)).is_ok_and(|all| all.iter().any(|at| self.eval(at, &format!("fridae.has({})", json!(text)), true, secs(3)).is_ok_and(|v| v == true)));
            if there || Instant::now() >= end || stop() || self.dialog().is_some() { return there; }
            sleep(millis(300));
        }
    }
    /// Answers the page's own question (an alert, a confirmation).
    pub(super) fn answer(&self, yes: bool, words: Option<&str>) -> Result {
        let d = self.dialog().ok_or("The page asks nothing.")?;
        let mut p = json!({"accept": yes});
        if let Some(w) = words { p["promptText"] = json!(w); }
        self.link.ask(&d.session, "Page.handleJavaScriptDialog", p, ASK)?;
        lock(&self.seen).dialog = None;
        Ok(())
    }

    /// Whether the page waits for a file.
    /// Nobody gives it one.
    pub(super) fn no_file(&self) { lock(&self.seen).chooser = None; }
    pub(super) fn wants_file(&self) -> bool { lock(&self.seen).chooser.is_some() }
    /// Gives a file that lies on this computer to the page: to the box behind `r`, or to the one its button opens.
    pub(super) fn give_file(&self, r: Option<&str>, file: &str) -> Result<Said> {
        if let Some(r) = r {
            let (at, n, _) = self.find(r)?;
            let el = self.eval(&at, &format!("fridae.fileBox({n})"), false, ASK)?;
            if let Some(id) = el.str("objectId") {
                self.link.ask(&at.session, "DOM.setFileInputFiles", json!({"files": [file], "objectId": id}), ASK)?;
                lock(&self.seen).chooser = None;
                return Ok(Said::Done);
            }
            lock(&self.seen).chooser = None;
            if let no @ Said::No(_) = self.click(r, false)? { return Ok(no); }
            let end = Instant::now() + secs(4);
            while !self.wants_file() && Instant::now() < end { sleep(millis(80)); }
        }
        let Some((session, node)) = lock(&self.seen).chooser.take() else { return Ok(Said::No("the page doesn't ask for a file there. Give the `ref` of its file box or its upload button".into())) };
        self.link.ask(&session, "DOM.setFileInputFiles", json!({"files": [file], "backendNodeId": node}), ASK)?;
        Ok(Said::Done)
    }

    // ------------------------------------------------------------------------------------------------- signed-in sites

    fn cookies(&self) -> Result<Vec<Value>> { Ok(self.link.ask("", "Storage.getCookies", json!({}), ASK)?["cookies"].as_array().cloned().unwrap_or_default()) }

    /// The sites that keep something here no script of theirs may read, as a sign-in is kept.
    pub(super) fn sites(&self) -> Result<Vec<String>> {
        let all = self.cookies()?;
        let hosts: HashSet<&str> = all.iter().map(|c| c.text("domain").trim_start_matches('.')).collect();
        let mut sites: Vec<String> = all.iter().filter(|c| c["httpOnly"] == true).map(|c| site_of(c.text("domain"), &hosts)).collect();
        sites.sort();
        sites.dedup();
        Ok(sites)
    }

    /// Forgets all a site keeps here, and shows its pages anew.
    pub(super) fn sign_out(&self, site: &str) -> Result {
        let page = self.front()?;
        let all = self.cookies()?;
        let mine: Vec<&Value> = all.iter().filter(|c| { let d = c.text("domain").trim_start_matches('.'); d == site || d.ends_with(&format!(".{site}")) }).collect();
        if mine.is_empty() { bail!("That site keeps nothing here any more."); }
        for c in &mine {
            let mut p = json!({"name": c["name"], "domain": c["domain"], "path": c["path"]});
            if !c["partitionKey"].is_null() { p["partitionKey"] = c["partitionKey"].clone(); }
            self.link.ask(&page.session, "Network.deleteCookies", p, ASK)?;
        }
        let hosts: HashSet<&str> = mine.iter().map(|c| c.text("domain").trim_start_matches('.')).chain([site]).collect();
        for h in hosts { for s in ["https", "http"] { let _ = self.link.ask(&page.session, "Storage.clearDataForOrigin", json!({"origin": format!("{s}://{h}"), "storageTypes": "all"}), ASK); } }
        for t in self.pages().iter().filter(|t| { let h = host_of(&t.url); h == site || h.ends_with(&format!(".{site}")) }) { self.link.tell(&t.session, "Page.reload", json!({})); }
        self.keep();
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------ sign-in

    /// The sign-in form of the page in front, and the document it is in. The document counts, not the page round it: a login
    /// is never typed into another site's frame.
    fn form(&self) -> Option<(Place, Value)> {
        let all = self.places(&self.front().ok()?).ok()?;
        let mut found: Vec<(u8, Place, Value)> = all.into_iter().filter_map(|at| {
            let f = self.eval(&at, "fridae.signIn()", true, ASK).ok()?;
            let rank = if f["pass"].is_u64() { 0 } else if f["code"].as_array().is_some_and(|c| !c.is_empty()) { 1 } else if f["who"].is_u64() { 2 } else { return None };
            Some((rank, at, f))
        }).collect();
        found.sort_by_key(|f| f.0);
        (!found.is_empty()).then(|| { let (_, at, f) = found.remove(0); (at, f) })
    }

    /// Whether the page in front has these words on it.
    pub(super) fn says(&self, words: &str) -> bool { self.wait_for(words, Duration::ZERO, &|| false) }

    /// Whether the code it wants went out by mail, and is not one of an authenticator app.
    pub(super) fn mailed(&self) -> bool { ["mail", "inbox", "posteingang"].iter().any(|w| self.says(w)) && !self.says("authenticator") }

    /// Whether the page in front asks for a sign-in, and what for.
    pub(super) fn asks_for(&self) -> Option<&'static str> {
        self.form().map(|(_, f)| if f["pass"].is_u64() { "password" } else if f["code"].as_array().is_some_and(|c| !c.is_empty()) { "code" } else { "name" })
    }

    /// Signs in with a saved login, over as many steps as the site has. The words never reach the Bot, only which boxes were
    /// filled in and what the page still asks for.
    pub(super) fn sign_in(&self, login: &Login, submit: bool) -> Result<SignIn> {
        let (mut filled, mut turns): (Vec<&'static str>, usize) = (Vec::new(), 0);
        while turns < 4 {
            turns += 1;
            let Some((at, f)) = self.form() else { break };
            if !belongs(&at.url, &login.domain) {
                if filled.is_empty() { bail!("That login is for {}, and this page is {}. It was not filled in.", login.domain, clamp_chars(at.url.split(['?', '#']).next().unwrap_or(""), 120)); }
                break;
            }
            let codes: Vec<u64> = f["code"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
            let mut now: Vec<&'static str> = Vec::new();
            let put = |n: u64, text: &str| -> Result { match self.fill_at(&at, n, text)? { Said::Done => Ok(()), Said::No(why) => Err(format!("A box of the form couldn't be filled in: {why}.")) } };
            if let Some(n) = f["pass"].as_u64().filter(|_| !filled.contains(&"password")) {
                if let Some(w) = f["who"].as_u64().filter(|_| f.text("done") != login.username && !login.username.is_empty()) { put(w, &login.username)?; now.push("username"); }
                put(n, &login.password)?;
                now.push("password");
            } else if let Some(n) = codes.first().filter(|_| !f["pass"].is_u64() && !filled.contains(&"code")) {
                if login.code.is_none() && login.by_mail && self.mailed() { break; }
                let Some(code) = login.code() else { break };
                put(*n, &code)?;
                now.push("code");
            } else if let Some(w) = f["who"].as_u64().filter(|_| !f["pass"].is_u64() && !filled.contains(&"username") && !login.username.is_empty()) {
                put(w, &login.username)?;
                now.push("username");
            } else { break }
            filled.extend(now);
            if !submit { return Ok(SignIn { filled, left: None }); }
            // (a row of boxes for a code goes off by itself with the last one)
            if codes.len() < 2 || self.form().is_some_and(|(p, _)| p.document == at.document) { let _ = self.press("Enter"); }
            self.settle(secs(12));
        }
        if filled.is_empty() { bail!("This page has no sign-in form to fill in. Open the site's sign-in page first."); }
        Ok(SignIn { left: self.asks_for(), filled })
    }
}

pub(super) struct SignIn { pub filled: Vec<&'static str>, /** what the page still asks for */ pub left: Option<&'static str> }

/// A saved login, for the one moment it is typed.
#[derive(Default)]
pub(super) struct Login { pub domain: String, pub username: String, pub password: String, pub totp: String, /** one the site sent */ pub code: Option<String>, /** a code that the page says it mailed is left to be fetched */ pub by_mail: bool }
impl Login {
    fn code(&self) -> Option<String> {
        if self.code.is_some() { return self.code.clone(); }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        // (one that is about to run out would be refused by the time it is sent)
        if now % 30 > 26 && !cfg!(test) { sleep(secs(31 - now % 30)); }
        super::totp::code(&self.totp, SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
    }
}

fn refused(v: &Value) -> Option<String> {
    if v["gone"] == true { return Some("it is no longer on the page".into()); }
    v.str("why").map(str::to_string)
}

/// The site a cookie's host belongs to: the widest one that keeps cookies here too. (`accounts.example.com` is `example.com`'s.)
fn site_of(domain: &str, hosts: &HashSet<&str>) -> String {
    let mut site = domain.trim_start_matches('.');
    let mut rest = site;
    while let Some((_, wider)) = rest.split_once('.') {
        if hosts.contains(wider) { site = wider; }
        rest = wider;
    }
    site.to_string()
}

/// A cookie as it was read, as it is set. One of a single host has no `domain`, or it would become one of all hosts under it.
fn as_set(c: &Value) -> Value {
    let mut out = json!({});
    for k in ["name", "value", "path", "secure", "httpOnly", "sameSite", "priority", "sourceScheme", "sourcePort", "partitionKey"] { if !c[k].is_null() { out[k] = c[k].clone(); } }
    let domain = c.text("domain");
    if domain.starts_with('.') { out["domain"] = json!(domain); }
    else { out["url"] = json!(format!("{}://{domain}{}", if c["secure"] == true { "https" } else { "http" }, c.str("path").unwrap_or("/"))); }
    out
}

fn plain_error(e: &str) -> String {
    match e {
        "net::ERR_NAME_NOT_RESOLVED" => "there is no such site.".into(),
        "net::ERR_CONNECTION_REFUSED" => "the site refused the connection.".into(),
        "net::ERR_CONNECTION_TIMED_OUT" | "net::ERR_TIMED_OUT" => "the site didn't answer.".into(),
        "net::ERR_INTERNET_DISCONNECTED" => "the computer has no internet.".into(),
        e if e.starts_with("net::ERR_CERT") => "the site's certificate is not valid.".into(),
        e if e.starts_with("net::ERR_BLOCKED") => "that kind of address is blocked.".into(),
        e => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_opened() {
        assert_eq!(address("example.com/a?b=c").unwrap(), "https://example.com/a?b=c");
        assert_eq!(address(" http://10.0.1.8:81/x ").unwrap(), "http://10.0.1.8:81/x");
        for bad in ["", "file:///etc/passwd", "chrome://settings", "javascript://x", "https://", "https://a b.com", "https://user:pw@example.com", "data://x"] { assert!(address(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn a_login_goes_only_to_its_own_site() {
        for ok in ["https://example.com/login", "https://accounts.example.com/", "https://EXAMPLE.com:8443/x"] { assert!(belongs(ok, "example.com"), "{ok}"); }
        assert!(belongs("https://example.com/", "www.example.com"));
        for no in ["http://example.com/login", "https://example.com.evil.net/", "https://notexample.com/", "https://evil.net/?example.com", "https://example.com@evil.net/", "https://evil.net/#https://example.com", "about:blank", ""] { assert!(!belongs(no, "example.com"), "{no}"); }
        // a machine in the house has no certificate, and a public address must have one
        assert!(belongs("http://10.0.1.8:8099/login", "10.0.1.8") && belongs("http://localhost:3000/", "localhost"));
        assert!(!belongs("http://8.8.8.8/", "8.8.8.8") && !belongs("https://example.com/", ""));
    }

    #[test]
    fn a_cookie_of_one_host_stays_that_hosts() {
        let one = as_set(&json!({"name": "__Host-s", "value": "v", "domain": "a.example.com", "path": "/x", "secure": true, "session": true, "size": 9, "expires": -1}));
        assert_eq!(one, json!({"name": "__Host-s", "value": "v", "path": "/x", "secure": true, "url": "https://a.example.com/x"}));
        assert_eq!(as_set(&json!({"name": "s", "value": "v", "domain": ".example.com", "path": "/", "secure": false}))["domain"], ".example.com");
    }

    #[test]
    fn a_site_is_the_widest_host_that_keeps_cookies() {
        let hosts: HashSet<&str> = ["example.com", "accounts.example.com", "a.b.shop.test", "co.uk.test"].into();
        assert_eq!(site_of(".accounts.example.com", &hosts), "example.com");
        assert_eq!(site_of("example.com", &hosts), "example.com");
        assert_eq!(site_of("a.b.shop.test", &hosts), "a.b.shop.test");
    }

    #[test]
    fn keys_and_chords() {
        assert_eq!(chord("Return").unwrap(), (0, ("Enter".into(), "Enter".into(), 13, "\r".into())));
        assert_eq!(chord("ctrl+shift+a").unwrap().0, 10);
        assert_eq!(chord("+").unwrap().1.0, "+");
        for bad in ["", "hyper+a", "Entr", "ctrl+"] { assert!(!is_key(bad), "{bad}"); }
    }
}
