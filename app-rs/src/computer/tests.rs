use super::work::Act;
use super::*;
use crate::app_mcp::tools::testing::serial;
use crate::manager::tests::Rig;

fn bare(key: &str) -> Arc<Computer> { of(&format!("test/{key}-{}", rc::random_hex(4))) }
const NEVER: &dyn Fn() -> bool = &|| false;

#[test]
fn a_bot_and_its_jobs_have_one_computer_and_nobody_else_has_any() {
    let _s = serial();
    let (a, b) = (Rig::new("computer-a"), Rig::new("computer-b"));
    let job = a.start("Check", &[]);
    assert_eq!(owner(&a.chat), None, "not on a computer with a person at it");
    assert!(told(&a.chat).is_empty());
    server_for_test(true);
    let mine = owner(&a.chat).expect("a Bot's own chat");
    assert_eq!(owner(&job.chat), Some(mine.clone()), "its job");
    assert_ne!(owner(&b.chat), Some(mine));
    let plain = crate::app_mcp::test_chat("claude");
    assert_eq!(owner(&plain.id), None, "an ordinary chat");
    assert!(told(&plain.id).is_empty());
    assert!(told(&a.chat).contains("so have your jobs") && !told(&job.chat).contains("so have your jobs"));
    for t in [told(&a.chat), told(&job.chat)] { assert!(t.contains("`computer`") && t.contains("ask_sign_in") && !t.contains("{who}")); }
    assert_eq!(api_get(&plain.id, "v")["has"], false);
    assert_eq!(api_post(&json!({"chat": plain.id, "viewer": "v", "action": "start"}))["ok"], false);
    // one that a service of the user's answers for does nothing there itself, and shows what its jobs do
    let key = owner(&a.chat).unwrap();
    let _grok = crate::bots::tests::connected(200);
    a.by_bot();
    assert_eq!((owner(&a.chat), shown_for(&a.chat), owner(&job.chat)), (None, Some(key.clone()), Some(key)));
    assert!(told(&a.chat).is_empty() && api_get(&a.chat, "v")["has"] == true);
    server_for_test(false);
    crate::app_mcp::drop_chat(&plain);
}

#[test]
fn while_the_user_has_the_mouse_the_bot_waits_and_is_told_the_page_may_have_changed() {
    let c = bare("hand");
    let s = c.step("chat-1", NEVER).unwrap();
    assert_eq!(c.state("v")["by"], "bot");
    drop(s);
    lock(&c.gate).person = Some(Person { viewer: "v".into(), last: Instant::now(), seen: Instant::now() });
    assert_eq!((c.state("v")["by"].as_str(), c.state("w")["by"].as_str()), (Some("you"), Some("other")));
    assert_eq!(c.step("chat-1", &|| true).err().unwrap(), "Stopped.");
    // somebody else's view can't give it back, its own can, and the step that waited goes on
    c.give_back(Some("w"));
    assert_eq!(c.state("v")["by"], "you");
    let d = c.clone();
    let waits = thread::spawn(move || d.step("chat-1", NEVER).is_ok());
    sleep(millis(60));
    assert!(!waits.is_finished());
    c.give_back(Some("v"));
    assert!(waits.join().unwrap());
    assert!(lock(&c.gate).touched);
    // a view that was closed, or a hand that rests, is off by itself; not while a sign-in is asked for
    let ago = |s| Instant::now().checked_sub(secs(s)).unwrap();
    for (last, seen, stays) in [(ago(10), ago(5), true), (ago(400), ago(1), false), (ago(10), ago(90), false)] {
        lock(&c.gate).person = Some(Person { viewer: "v".into(), last, seen });
        assert_eq!(c.state("v")["by"] == "you", stays);
    }
    c.asking.set(true);
    lock(&c.gate).person = Some(Person { viewer: "v".into(), last: ago(400), seen: ago(1) });
    assert_eq!(c.state("v")["by"], "you");
}

#[test]
fn a_place_on_the_screen_counts_once_and_only_on_the_newest_picture() {
    let c = bare("view");
    assert!(c.seen("").is_err() && c.seen("abc").is_err());
    lock(&c.gate).view = "abc".into();
    assert!(c.seen("abd").is_err());
    c.seen("abc").unwrap();
    assert!(c.seen("abc").is_err(), "a lost answer never presses twice");
}

#[test]
fn what_the_page_sends_becomes_known_moves_only() {
    let n = |v: Value| hand(&v).map(|all| all.len());
    assert_eq!(n(json!({"t": "down", "x": 1, "y": 2, "b": 1})), Some(2));
    assert_eq!(n(json!({"t": "wheel", "x": 1, "y": 2, "dy": -3})), Some(2));
    assert_eq!(n(json!({"t": "key", "k": "Enter"})), Some(1));
    for bad in [json!({"t": "exec"}), json!({"t": "down"}), json!({"t": "text", "s": "x".repeat(9000)}), json!({})] { assert_eq!(n(bad), None); }
    let c = bare("words");
    lock(&c.held).insert("hunter22".into());
    assert_eq!(c.hide("so hunter22 it is".into()), "so •••••• it is");
}

// ------------------------------------------------------------------------------------------------ with a real machine

/// A small site of its own with a sign-in in three steps, and a job to do once inside.
struct Site { port: u16, notes: Arc<Mutex<Vec<String>>>, stop: Arc<AtomicBool> }
impl Drop for Site { fn drop(&mut self) { self.stop.set(true); } }
const KEY: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const PASSWORD: &str = "correct-horse-9";

fn site() -> Site {
    let server = tiny_http::Server::http("0.0.0.0:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let (notes, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
    let (n, s) = (notes.clone(), stop.clone());
    thread::spawn(move || while !s.get() {
        let Ok(Some(mut req)) = server.recv_timeout(millis(200)) else { continue };
        let mut body = String::new();
        let _ = req.as_reader().read_to_string(&mut body);
        let q: HashMap<String, String> = body.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.into(), rc::unescape_url(v, true))).collect();
        let get = |k: &str| q.get(k).cloned().unwrap_or_default();
        let cookie = req.headers().iter().find(|h| h.field.equiv("Cookie")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
        let path = req.url().split('?').next().unwrap_or("").to_string();
        let form = |inner: &str| format!("<title>Test site</title><h1>Sign in</h1><form method=post action={}>{inner}<button>Next</button></form>", path);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let (mut to, mut set) = (None, None);
        let page = match path.as_str() {
            "/login" if get("email") == "bot@test.invalid" => { to = Some("/password"); String::new() }
            "/login" => form("<label>Email <input name=email type=email autocomplete=username></label>"),
            "/password" if get("pw") == PASSWORD => { to = Some("/code"); String::new() }
            "/password" => form(&format!("<p>{}</p><label>Password <input name=pw type=password></label>", if get("pw").is_empty() { "" } else { "Wrong password." })),
            "/code" if (0..2).any(|b| totp::code(KEY, now - b * 30) == Some(get("otp"))) => { (to, set) = (Some("/"), Some("sid=in; Path=/; HttpOnly")); String::new() }
            "/code" => form("<label>6-digit code <input name=otp inputmode=numeric autocomplete=one-time-code></label>"),
            "/files" => { if body.contains("harbour plan") { lock(&n).push("got the file".into()); } format!("<h1>Files</h1><p>{}</p><a href=/report.csv download>Get the report</a><form method=post enctype=multipart/form-data><input type=file name=f id=f style='display:none' onchange=\"this.form.submit()\"><button type=button onclick=\"f.click()\">Upload a plan</button></form>", if body.contains("harbour plan") { "Thank you" } else { "" }) }
            "/report.csv" => "name,boats\nTidewater,7\n".into(),
            "/frame" => "<label>Phone <input id=p></label><button onclick=\"document.title='x';this.textContent='Got '+p.value\">Send phone</button>".into(),
            "/add" if cookie.contains("sid=in") => { lock(&n).push(format!("{}|{}|{}", get("title"), get("kind"), get("urgent"))); to = Some("/"); String::new() }
            "/" if cookie.contains("sid=in") => format!("<title>Notes</title><h1>Welcome, bot</h1><ul>{}</ul><form method=post action=/add onsubmit=\"return confirm('Add it?')\"><label>Title <input name=title></label><label>Kind <select name=kind><option value=a>Work<option value=b>Home</select></label><label><input type=checkbox name=urgent value=yes> Urgent</label><button>Add note</button></form><div style='height:1500px'></div><iframe width=400 height=120 src=\"{}\"></iframe>", lock(&n).iter().map(|t| format!("<li>{t}")).collect::<String>(), req.headers().iter().find(|h| h.field.equiv("Host")).map(|h| format!("http://{}/frame", h.value)).unwrap()),
            _ => { to = Some("/login"); String::new() }
        };
        let mut r = tiny_http::Response::from_string(page).with_status_code(if to.is_some() { 303 } else { 200 }).with_header(tiny_http::Header::from_bytes("Content-Type", if path.ends_with(".csv") { "text/csv" } else { "text/html; charset=utf-8" }).unwrap());
        if let Some(t) = to { r = r.with_header(tiny_http::Header::from_bytes("Location", t).unwrap()); }
        if let Some(c) = set { r = r.with_header(tiny_http::Header::from_bytes("Set-Cookie", c).unwrap()); }
        let _ = req.respond(r);
    });
    Site { port, notes, stop }
}

/// The ref in front of the line that has all these words.
fn r(v: &Value, words: &str) -> String {
    let page = v.text("page");
    let line = page.lines().find(|l| l.starts_with('[') && words.split('|').all(|w| l.contains(w))).unwrap_or_else(|| panic!("no {words} in {v:#}"));
    line[1..line.find(']').unwrap()].to_string()
}

/// Everything a Bot needs, on a machine as the server makes it: `cargo test computer_live -- --ignored`, with Docker.
/// FRIDAE_TEST_SHOTS: a folder for the pictures.
#[test]
#[ignore = "needs Docker on Linux, and builds the computer's image the first time"]
fn computer_live_signs_in_does_a_job_and_is_still_signed_in_after_a_restart() {
    let end = Instant::now() + secs(1500);
    while let Err(e) = machine::prepare() { assert!(Instant::now() < end && (machine::preparing() || e.contains("first time")), "{e}"); sleep(secs(2)); }
    let c = bare("live");
    struct Gone(Arc<Computer>);
    impl Drop for Gone { fn drop(&mut self) { self.0.close(); let _ = self.0.machine.erase(); } }
    let _gone = Gone(c.clone());
    let site = site();
    let run = |a: Act| c.act("chat", a, NEVER);
    let on = |a: Act| run(a).unwrap().0;
    let keep = |name: &str, jpeg: &[u8]| if let Some(d) = env::var_os("FRIDAE_TEST_SHOTS") { fs::write(Path::new(&d).join(name), jpeg).unwrap(); };
    let look = |name: &str| { let (v, p) = run(Act::Look).unwrap(); let p = p.unwrap(); assert_eq!(crate::attach::pictures_in(v.text("show"), None).len(), 1, "a reply can show it: {v:#}"); keep(name, &p); (v.text("view").to_string(), p) };
    c.turn_on().unwrap();
    let host = c.machine.exec(&["sh", "-c", "ip route 2>/dev/null | awk '/default/{print $3}' | grep . || awk '$2==\"00000000\"{print $3}' /proc/net/route"], None, secs(10)).unwrap();
    let host = host.trim();
    let host = if host.contains('.') { host.to_string() } else { let n = u32::from_str_radix(host, 16).unwrap().to_le_bytes(); format!("{}.{}.{}.{}", n[0], n[1], n[2], n[3]) };
    let base = format!("http://{host}:{}", site.port);

    // the page is read, refs work, and what is not an address is refused
    let v = on(Act::Open { url: format!("{base}/"), new_tab: false });
    assert!(v.text("url").ends_with("/login") && v.text("page").contains("# Sign in"), "{v:#}");
    assert!(run(Act::Open { url: "file:///etc/passwd".into(), new_tab: false }).is_err());
    let email = r(&v, "email box|Email");
    look("1-login.jpg");

    // three steps of a sign-in in one, and neither the password nor the code is in anything the Bot hears
    let b = c.browser().unwrap();
    let login = |p: &str| browser::Login { domain: host.clone(), username: "bot@test.invalid".into(), password: p.into(), totp: KEY.into(), code: None, by_mail: false };
    let elsewhere = browser::Login { domain: "example.com".into(), ..login(PASSWORD) };
    assert!(b.sign_in(&elsewhere, true).err().unwrap().contains("not filled in"));
    lock(&c.held).insert(PASSWORD.into());
    let done = b.sign_in(&login(PASSWORD), true).unwrap();
    assert_eq!((done.filled, done.left), (vec!["username", "password", "code"], None));
    let v = on(Act::Read { from: 0 });
    assert!(v.text("page").contains("# Welcome, bot") && !v.to_string().contains(PASSWORD), "{v:#}");
    let old = on(Act::Click { r: email, twice: false });
    assert!(old.text("note").contains("no longer on the page"), "a ref of a page that is gone presses nothing: {old:#}");
    look("2-signed-in.jpg");

    // a job inside: a field, a choice, a box, and the page's own question
    on(Act::Fill { r: r(&v, "textbox|Title"), text: "Buy milk & é".into(), enter: false });
    on(Act::Fill { r: r(&v, "select|Kind"), text: "Home".into(), enter: false });
    let v = on(Act::Click { r: r(&v, "checkbox|Urgent"), twice: false });
    assert!(v.text("page").contains("= \"Buy milk & é\"") && v.text("page").contains("= \"Home\"") && v.text("page").contains("checked"), "{v:#}");
    let v = on(Act::Click { r: r(&v, "button|Add note"), twice: false });
    assert!(v["question"]["says"] == "Add it?" && lock(&site.notes).is_empty(), "{v:#}");
    let v = on(Act::Answer { yes: true, text: None });
    assert!(v.text("page").contains("Buy milk & é|b|yes"), "{v:#}");
    assert_eq!(*lock(&site.notes), ["Buy milk & é|b|yes"]);

    // a frame far down the page
    let v = on(Act::Fill { r: r(&v, "textbox|Phone"), text: "555".into(), enter: false });
    let v = on(Act::Click { r: r(&v, "button|Send phone"), twice: false });
    assert!(v.text("page").contains("Got 555"), "{v:#}");

    // a second tab, and back
    let v = on(Act::Open { url: format!("{base}/frame"), new_tab: true });
    assert!(v["tabs"].as_array().unwrap().len() == 2 && v.text("url").ends_with("/frame"), "{v:#}");
    let v = on(Act::Tab { n: v["tabs"].as_array().unwrap().iter().position(|t| t.as_str().unwrap().contains("in front")).unwrap() + 1, close: true });
    assert!(v["tabs"].is_null() && v.text("page").contains("Welcome"), "{v:#}");

    // files: one comes down and is brought here, one goes up by a button that hides its box
    let v = on(Act::Open { url: format!("{base}/files"), new_tab: false });
    let v = on(Act::Click { r: r(&v, "link|Get the report"), twice: false });
    let v = if v["downloaded"].is_array() { v } else { sleep(secs(1)); on(Act::Read { from: 0 }) };
    assert_eq!(v["downloaded"], json!(["report.csv"]), "{v:#}");
    let got = on(Act::SaveFile { name: "report.csv".into() });
    assert!(fs::read_to_string(got.text("path")).unwrap().contains("Tidewater,7") && crate::attach::pictures_in(got.text("show").rsplit("is: ").next().unwrap(), Some(&env::temp_dir())).values().any(|u| u.as_str().unwrap().starts_with("/att/")), "{got:#}");
    assert!(run(Act::SaveFile { name: "none.csv".into() }).err().unwrap().contains("report.csv"));
    let folder = env::temp_dir().join(format!("fridae-up-{}", rc::random_hex(4)));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plan.txt"), "the harbour plan").unwrap();
    let v = on(Act::GiveFile { r: Some(r(&v, "button|Upload a plan")), file: "plan.txt".into(), folder: Some(folder.clone()) });
    assert!(v.text("page").contains("Thank you") && lock(&site.notes).contains(&"got the file".to_string()), "{v:#}");
    fs::remove_dir_all(folder).unwrap();

    // the live picture moves when something does, the user takes the mouse, and the Bot waits
    let (n, _) = c.screen.picture(0, secs(10)).expect("a first picture of a still screen");
    lock(&c.gate).person = Some(Person { viewer: "v".into(), last: Instant::now(), seen: Instant::now() });
    c.screen.act(&hand(&json!({"t": "key", "k": "ctrl+l"})).unwrap()).unwrap();
    c.screen.act(&hand(&json!({"t": "text", "s": format!("{base}/frame\n")})).unwrap()).unwrap();
    assert!(c.screen.picture(n, secs(5)).is_some_and(|(m, _)| m > n), "the picture is live");
    let d = c.clone();
    let waits = thread::spawn(move || d.act("chat", Act::Click { r: "e1".into(), twice: false }, NEVER).unwrap().0);
    sleep(secs(2));
    assert!(!waits.is_finished());
    lock(&c.gate).touched = true;
    c.give_back(Some("v"));
    let v = waits.join().unwrap();
    assert!(v.text("note").contains("the user used the computer") && v.text("url").ends_with("/frame"), "{v:#}");

    // with the mouse alone, on the picture: once for each picture
    let (view, _) = look("3-frame.jpg");
    let at = |view: &str| Act::ClickAt { x: 160, y: 98, view: view.into(), button: 1, twice: false };
    let (v, _) = run(at(&view)).unwrap();
    assert!(run(at(&view)).is_err());
    assert_ne!(v.text("view"), view);

    // a quick click on the browser's very top edge must not leave a window move behind that holds every key
    c.screen.act(&[Do::Move(600, 0), Do::Press(1, 1)]).unwrap();
    sleep(millis(600));
    c.screen.act(&[Do::Key("ctrl+l"), Do::Text(&format!("{base}/?top=1\n"))]).unwrap();
    let there = b.wait_for("Welcome, bot", secs(8), NEVER);
    keep("5-top-edge.jpg", &c.screen.shot().unwrap());
    assert!(there, "the keyboard still works");

    // off and on again: a session cookie, which has no date, is still there
    c.close();
    c.machine.turn_off();
    assert!(!c.machine.running());
    let v = on(Act::Open { url: format!("{base}/"), new_tab: false });
    assert!(v.text("page").contains("# Welcome, bot"), "still signed in: {v:#}");
    look("4-after-restart.jpg");

    // the user signs it out of the site, and nothing brings that sign-in back
    assert_eq!(c.browser().unwrap().sites().unwrap(), [host.clone()]);
    c.look_after("sign_out", &host).unwrap();
    assert!(c.browser().unwrap().sites().unwrap().is_empty());
    let v = on(Act::Open { url: format!("{base}/"), new_tab: false });
    assert!(v.text("page").contains("# Sign in"), "{v:#}");
    assert_eq!(c.browser().unwrap().sign_in(&login(PASSWORD), true).unwrap().filled.len(), 3);
    assert!(on(Act::Read { from: 0 }).text("page").contains("# Welcome, bot"));

    // the browser itself dies: the next step finds a new one, still signed in
    c.machine.exec(&["pkill", "-9", "-f", "remote-debugging-port"], None, secs(10)).unwrap();
    sleep(secs(1));
    let v = on(Act::Open { url: format!("{base}/"), new_tab: false });
    assert!(v.text("page").contains("# Welcome, bot"), "{v:#}");
}
