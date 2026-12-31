//! Fridae with no window, for a server: `Fridae --headless`, or the slim build (no `window` feature), which is always
//! this. It does what the app does before its window opens, keeps remote control on whatever the saved setting says,
//! and is driven from Fridae on the user's other computers (Settings › Other computers, then the computer chip).
//!
//! - One copy per user: `fridae.lock` in the private app-data folder, locked by the system while it runs (`flock`, or
//!   Windows' own file lock), so a crash leaves nothing in the way (the system lets go of the lock with the process).
//! - Pairing: on start, while no computer is paired, a pairing code is printed (stdout, so `journalctl` and
//!   `docker logs` show it), and the first computer must pair with a code: one that asks without a code is refused,
//!   since any computer on the network could ask. `Fridae --pair` asks the running copy for a fresh code through two
//!   files in remote control's private folder (`pair-request`, `pair-answer`): no port of its own, and only this
//!   user can write there.
//! - Starting again from its web page: stopped the same way, then its program anew in this process (console.rs).
//! - Stopping: SIGTERM, SIGINT or SIGHUP (on Windows Ctrl+C, the console closed, signing out or shutting down) end it
//!   as quitting the app does (`agents::shut_down`: every agent's turn ended, nothing left running).

use std::{
    fs::{File, OpenOptions},
    io::Seek,
};

use crate::prelude::*;

pub const NOT_RUNNING: &str = "Fridae isn't running here (start it with --headless).";
/// Distinct exit code when another Fridae instance already owns the state directory (mirrors Ferrum/sysexits EX_CONFIG=78).
pub const EXIT_CODE_STATE_DIR_OWNED: i32 = 78;
const LOCK_FILE: &str = "fridae.lock";
const PID_FILE: &str = "fridae.pid";
const REQUEST: &str = "pair-request";
const ANSWER: &str = "pair-answer";
const LOCK_BUSY_TIMEOUT: Duration = millis(250);

/// This user's one running Fridae. Held while it lives; the file stays, the lock goes with the process.
pub struct Lock {
    _file: File,
    pid_path: PathBuf,
    pid_str: String,
    #[cfg(unix)]
    stop_watch: Arc<(Mutex<bool>, Condvar)>,
    #[cfg(unix)]
    watcher: Option<thread::JoinHandle<()>>,
}

impl Drop for Lock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let (mutex, cv) = &*self.stop_watch;
            *lock(mutex) = true;
            cv.notify_all();
            if let Some(h) = self.watcher.take() {
                let _ = h.join();
            }
        }
        if fs::read_to_string(&self.pid_path).ok().as_deref().map(str::trim) == Some(self.pid_str.as_str()) {
            let _ = fs::remove_file(&self.pid_path);
        }
    }
}

impl Lock {
    /// Take the lock in `dir` (retrying briefly for 250ms against transient `--pair`/`--web-url` probes), or say which copy holds it.
    pub fn take(dir: &Path) -> Result<Lock> {
        let _ = fs::create_dir_all(dir);
        let path = dir.join(LOCK_FILE);
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
        let deadline = Instant::now() + LOCK_BUSY_TIMEOUT;
        while !try_lock(&file) {
            if Instant::now() >= deadline {
                let mut held = String::new();
                let _ = file.read_to_string(&mut held);
                if held.trim().is_empty() {
                    // On Windows, reading a byte-range-locked file fails with ERROR_LOCK_VIOLATION; fall back to pid file.
                    held = fs::read_to_string(dir.join(PID_FILE)).unwrap_or_default();
                }
                let pid = held.trim();
                return Err(if pid.is_empty() {
                    "Fridae is already running for this user.".into()
                } else {
                    format!("Fridae is already running for this user (process {pid}). Stop it first, or use that one.")
                });
            }
            sleep(millis(10));
        }
        let pid_str = process::id().to_string();
        let _ = file.set_len(0).and_then(|_| file.rewind()).and_then(|_| write!(file, "{pid_str}")).and_then(|_| file.flush());
        let pid_path = dir.join(PID_FILE);
        let _ = paths::write_atomic_file(&pid_path, pid_str.as_bytes(), false);
        #[cfg(unix)]
        let (stop_watch, watcher) = {
            use std::os::unix::fs::MetadataExt;
            let stop = Arc::new((Mutex::new(false), Condvar::new()));
            let handle = file.metadata().ok().map(|m| (m.dev(), m.ino())).map(|(orig_dev, orig_ino)| {
                let (stop_bg, watch_path) = (stop.clone(), path.clone());
                thread::spawn(move || {
                    let mut g = stop_bg.0.lock().unwrap_or_else(|e| e.into_inner());
                    while !*g {
                        g = stop_bg.1.wait_timeout(g, secs(30)).unwrap_or_else(|e| e.into_inner()).0;
                        if !*g && !fs::metadata(&watch_path).ok().is_some_and(|m| m.dev() == orig_dev && m.ino() == orig_ino) {
                            eprintln!("warning: ownership lock {} was removed or replaced while running", watch_path.display());
                            break;
                        }
                    }
                })
            });
            (stop, handle)
        };
        Ok(Lock { _file: file, pid_path, pid_str, #[cfg(unix)] stop_watch, #[cfg(unix)] watcher })
    }

    /// Whether a running copy holds the lock in `dir` (looked at without keeping it).
    pub fn held(dir: &Path) -> bool {
        File::open(dir.join(LOCK_FILE)).is_ok_and(|f| !try_lock(&f))
    }
}

/// The system's own lock on the file, without waiting (`flock` on a Mac and Linux, `LockFileEx` on Windows); it goes
/// when the file is closed, or the process ends.
fn try_lock(f: &File) -> bool {
    f.try_lock().is_ok()
}

/// `--pair`: ask the copy running with its lock in `lock_dir` for a fresh pairing code through `dir`, waiting at most
/// `wait`.
pub fn ask_code(lock_dir: &Path, dir: &Path, wait: Duration) -> Result<Value> {
    rc::ipc_ask(lock_dir, dir, REQUEST, ANSWER, wait)
}

/// The running copy's side: answer a waiting request in `dir`, if there is one, with what `make` gives (a code and
/// its minutes). True when one was answered.
pub fn answer_request(dir: &Path, make: impl Fn() -> Result<(String, u64)>) -> bool {
    rc::ipc_answer(dir, REQUEST, ANSWER, || make().map(|(code, minutes)| json!({"code": code, "minutes": minutes})))
}

/// What the terminal is told: where this computer is, and how another Fridae pairs with it (`paired`: how many are;
/// `code`: the pairing code for the first one and how many minutes it lasts, while none is).
pub fn banner(version: &str, name: &str, addresses: &[String], port: u16, paired: usize, code: Option<&(String, u64)>) -> String {
    let at = if addresses.is_empty() { format!("port {port}") } else { addresses.iter().map(|a| format!("{a}:{port}")).joined(", ") };
    let mut s = format!("Fridae {version} is running headless on {name} ({at}).\n");
    s += &match (paired, code) {
        (0, Some((code, minutes))) => format!("  Nothing is paired yet. On another computer on this network, open Fridae, go to Settings › Other computers, press Pair beside {name}, then Use a code, and type this pairing code: {} (works once, for {minutes} minutes).\n", rc::show_code(code)),
        (0, None) => format!("  Nothing is paired yet. On another computer on this network, open Fridae, go to Settings › Other computers, press Pair beside {name}, then Use a code, and type the code fridae-headless --pair prints.\n"),
        (1, _) => "  Paired with 1 computer. Another one can ask from its Settings › Other computers; allow it from the paired one.\n".to_string(),
        (n, _) => format!("  Paired with {n} computers. Another one can ask from its Settings › Other computers; allow it from a paired one.\n"),
    };
    s += "  For a new pairing code (to pair by typing the address and the code), run: fridae-headless --pair\n";
    s
}

fn code_for_terminal() -> Result<(String, u64)> {
    crate::remote_host::fresh_code().ok_or_else(|| "Remote control isn't on.".into())
}

#[cfg(unix)]
pub(crate) fn addresses() -> Vec<String> {
    crate::remote_client::local_addresses().iter().map(|a| a.to_string()).collect()
}

#[cfg(windows)]
pub(crate) fn addresses() -> Vec<String> {
    let mut out = Vec::new();
    for (ip, _) in rc::ipv4_adapters() {
        if !ip.is_loopback() {
            let s = ip.to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

fn run_ipc_cmd(res: Result<Value>, on_ok: impl FnOnce(Value) -> Result) -> i32 {
    match res.and_then(on_ok) {
        Ok(()) => 0,
        Err(e) => { eprintln!("{e}"); 1 }
    }
}

/// `--pair`: print a fresh code from the running copy. The exit code.
pub fn pair_main() -> i32 {
    run_ipc_cmd(ask_code(&paths::private_dir(), &rc::dir(), secs(5)), |v| {
        println!("Pairing code: {} (works once, for {} minutes)", v.text("code"), v["minutes"]);
        Ok(())
    })
}

const LOGIN_REQUEST: &str = "web-login-request";
const LOGIN_ANSWER: &str = "web-login-answer";

/// Only the digest crosses private IPC. Never print the secret, even on success.
pub fn web_login_main(args: &[String]) -> i32 {
    let [output] = args else {
        eprintln!("Usage: fridae-headless --web-login <new-private-file>");
        return 1;
    };
    match save_login_link(Path::new(output), &paths::private_dir(), &rc::dir()) {
        Ok(()) => { println!("Single-use link saved privately."); 0 }
        Err(e) => { eprintln!("{e}"); 1 }
    }
}

fn save_login_link(path: &Path, lock_dir: &Path, dir: &Path) -> Result {
    if path.try_exists().str_err()? { return Err("Choose a new output file.".into()); }
    let secret = crate::web_ui::fresh_secret()?;
    let digest = crate::web_ui::LoginGrants::digest(&secret);
    let response = rc::ipc_ask_nonce(lock_dir, dir, LOGIN_REQUEST, LOGIN_ANSWER, secs(5), digest)?;
    let origin = response.str("origin").ok_or("No web login address available.")?;
    rc::write_private_new(path, format!("{origin}/web-login#{secret}").as_bytes()).str_err()
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn web_login_private_file_roundtrip() {
    use std::os::unix::fs::PermissionsExt;
    let dir = paths::test_dir("web-login-private").join(rc::random_hex(8));
    let guard = Lock::take(&dir).unwrap();
    let path = dir.join("login");
    let ws = crate::web_ui::WebState::new("127.0.0.1".parse().unwrap(), 1234, String::new(), vec![]);
    thread::scope(|scope| {
        let writer = scope.spawn(|| save_login_link(&path, &dir, &dir));
        let deadline = Instant::now() + secs(5);
        while !rc::ipc_answer_nonce(&dir, LOGIN_REQUEST, LOGIN_ANSWER, |digest| {
            ws.register_grant(digest)?;
            Ok(json!({"origin": ws.base_url(None).trim_end_matches('/')}))
        }) {
            assert!(Instant::now() < deadline);
            sleep(millis(10));
        }
        writer.join().unwrap().unwrap();
    });
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    let saved = fs::read_to_string(&path).unwrap();
    let secret = saved.split_once('#').unwrap().1;
    assert!(ws.redeem_grant(secret));
    assert!(!ws.redeem_grant(secret));
    assert!(save_login_link(&path, &dir, &dir).is_err());
    assert!(fs::read_to_string(&path).unwrap() == saved);
    assert!(!dir.join(LOGIN_REQUEST).exists() && !dir.join(LOGIN_ANSWER).exists());
    drop(guard);
    fs::remove_dir_all(dir).unwrap();
}

/// `--web-url` (headless Linux): print the running server's local web UI address and sign-in link.
pub fn web_url_main() -> i32 {
    run_ipc_cmd(crate::web_ui::ask_web_url(&paths::private_dir(), &rc::dir(), secs(5)), |v| {
        for (k, label) in [("url", "Local web UI"), ("login_url", "Sign-in link"), ("token", "Access token")] {
            if let Some(val) = v.str(k) {
                println!("{label}: {val}");
            }
        }
        Ok(())
    })
}

/// `--enqueue` (headless Linux): enqueue a task into the running server's durable task queue over 0600 private IPC.
/// Usage: `fridae-headless --enqueue [--agent <name|id>] [--project <dir>] [--priority urgent|high|normal|low] [--verify <cmd>] [--title <t>] <prompt>`
pub fn enqueue_main(args: &[String]) -> i32 {
    let (mut payload, mut prompt_parts, mut i) = (json!({"action": "enqueue", "priority": "normal"}), Vec::new(), 0);
    while i < args.len() {
        match args[i].as_str() {
            "--enqueue" => {}
            "--worktree" => payload["worktree"] = json!(true),
            "--no-worktree" => payload["worktree"] = json!(false),
            flag @ ("--agent" | "--project" | "--priority" | "--verify" | "--title") if i + 1 < args.len() => {
                i += 1;
                let key = match flag {
                    "--agent" => "agent_id",
                    "--project" => "project",
                    "--priority" => "priority",
                    "--verify" => { payload["verify_mode"] = json!("command"); "verify_cmd" }
                    _ => "title",
                };
                payload[key] = json!(args[i]);
            }
            other => prompt_parts.push(other),
        }
        i += 1;
    }
    let prompt = prompt_parts.join(" ").trim().to_string();
    if prompt.is_empty() {
        eprintln!("Usage: fridae-headless --enqueue [--agent <name|id>] [--project <dir>] [--priority normal] [--verify <cmd>] [--title <t>] <prompt>");
        return 1;
    }
    let final_title = payload.owned("title").unwrap_or_else(|| clamp_chars(&prompt, 72));
    (payload["title"], payload["prompt"]) = (json!(final_title), json!(prompt));
    run_ipc_cmd(crate::task_queue::ask_enqueue(&paths::private_dir(), &rc::dir(), payload, secs(5)), |v| {
        if v["ok"] != true {
            return Err(v.str("error").unwrap_or("Could not enqueue task.").into());
        }
        println!("Queued task {} ({}).", v["task"].str("id").unwrap_or("?"), final_title);
        Ok(())
    })
}

fn spawn_ipc_loop(web_for_ipc: Option<Arc<crate::web_ui::WebState>>) {
    thread::spawn(move || {
        let dir = rc::dir();
        let _ = fs::create_dir_all(&dir);
        let notify = crate::store_util::DirNotify::new().filter(|n| n.add_dir(&dir));
        while !agents::shutting() {
            if answer_request(&dir, code_for_terminal) {
                println!("A new pairing code was asked for with --pair.");
            }
            if crate::web_ui::ENABLED_ON_THIS_BUILD {
                rc::ipc_answer_nonce(&dir, LOGIN_REQUEST, LOGIN_ANSWER, |digest| {
                    let ws = web_for_ipc.as_ref().ok_or("Local web UI is turned off (--no-web).")?;
                    Ok(json!({"origin": ws.grant_origin(digest)?}))
                });
                crate::web_ui::answer_web_request(&dir, || match &web_for_ipc {
                    Some(ws) => {
                        let host_override = ws.bind_host.is_unspecified().then(|| addresses().into_iter().next()).flatten();
                        Ok(json!({"url": ws.base_url(host_override.as_deref()), "login_url": ws.login_url(host_override.as_deref()), "token": ws.access_token}))
                    }
                    None => Err("Local web UI is turned off (--no-web).".into()),
                });
                crate::task_queue::answer_enqueue(&dir, |mut payload| {
                    if let Some(q) = payload.filled("agent_id") {
                        let Some(ag) = crate::server_agents::find_by_name_or_id(q) else {
                            return rc::err_json(format!("No server agent matching `{q}` was found."));
                        };
                        payload["agent_id"] = json!(ag.id);
                    }
                    let res = crate::task_queue::handle_post(&payload);
                    if res["ok"] == true {
                        crate::task_queue::wake_dispatcher();
                        agents::BUS.put("tasks_changed", json!({}));
                    }
                    res
                });
            }
            match &notify {
                // (watched again each time: the folder may have been put back)
                Some(n) if n.add_dir(&dir) => { let _ = n.wait(secs(60)); }
                _ => sleep(millis(500)),
            }
        }
    });
}

/// Run with no window until told to stop. The exit code.
pub fn run(version: &str, args: &[String]) -> i32 {
    let web_cfg = if crate::web_ui::ENABLED_ON_THIS_BUILD {
        match crate::web_ui::parse_config(args, |k| env::var(k).ok()) {
            Ok(c) => Some(c),
            Err(e) => { eprintln!("{e}"); return 1; }
        }
    } else {
        None
    };
    // the stop signals are waited for below, by this thread only: blocked before any thread starts, so every thread
    // the app starts inherits them blocked
    #[cfg(unix)]
    let signals = block_stop_signals();
    crate::console::started();
    let held = match Lock::take(&paths::private_dir()) {
        Ok(l) => l,
        Err(e) => { eprintln!("{e}"); return EXIT_CODE_STATE_DIR_OWNED; }
    };
    if crate::app_start().is_some() {
        eprintln!("A developer self-test runs with the window only.");
        return 1;
    }
    let web_state = match crate::app_services(web_cfg) {
        Ok((_, ws)) => ws,
        Err(e) => { eprintln!("Local web server could not start: {e}"); agents::shut_down(); return 1; }
    };
    crate::remote_host::set_headless();
    let port = match crate::remote_host::force_on() {
        Ok(p) => p,
        Err(e) => { eprintln!("Remote control could not start: {e}"); agents::shut_down(); return 1; }
    };
    let (me, paired, addrs) = (rc::identity(), crate::remote_host::paired_count(), addresses());
    let code = (paired == 0).then(crate::remote_host::fresh_code).flatten();
    print!("{}", banner(version, me.str("name").unwrap_or("this computer"), &addrs, port, paired, code.as_ref()));
    if let Some(ws) = &web_state {
        print!("{}", crate::web_ui::banner_lines(ws.bind_host, ws.port, &addrs));
    }
    let _ = io::stdout().flush();
    spawn_ipc_loop(web_state);
    #[cfg(unix)]
    println!("Stopping (signal {}) ...", wait_for(&signals));
    #[cfg(windows)]
    {
        sleep_until_stopped();
        println!("Stopping ...");
    }
    crate::remote_host::stop_for_exit();
    agents::shut_down();
    println!("Stopped.");
    drop(held);
    // (asked for on the server's page; it is this process again, so whoever started it sees it go on)
    if let Err(e) = crate::console::run_again() { eprintln!("{e}"); return 1; }
    stopped();
    0
}

/// Wait until the process is told to stop (SIGTERM, SIGINT or SIGHUP), for a copy that started threads already
/// (`sleep_until_stopped` cannot block the signals for them all, as `run` does): the signal only notes it, and this
/// looks a few times a second. Elsewhere it waits for ever.
#[cfg(unix)]
pub(crate) fn sleep_until_stopped() {
    static STOP: AtomicBool = AtomicBool::new(false);
    extern "C" fn on_stop(_: libc::c_int) {
        STOP.set(true);
    }
    // SAFETY: the handler only stores to an atomic, which a signal handler may do
    unsafe {
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(s, on_stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    while !STOP.get() {
        sleep(millis(250));
    }
}

#[cfg(windows)]
fn wait_for_done() {
    for _ in 0..200 {
        if DONE.get() {
            break;
        }
        sleep(millis(50));
    }
}

/// Windows: Ctrl+C or Ctrl+Break in its console, the console closed, the user signing out or the computer shutting
/// down (`SetConsoleCtrlHandler`) end it as quitting the app does. Windows ends the process as soon as the handler of
/// the last three returns, so the handler waits (a few seconds at most, all Windows gives) for `stopped`.
///
/// The app's release build is a windowed program (`windows_subsystem` in main.rs), `--headless` included: it has no
/// console, so none of those reach it. Windows tells such a program through its windows instead, so a hidden window
/// of its own (`watch_session_end`) hears signing out and shutting down, and a plain `taskkill` (its close), the same
/// way.
#[cfg(windows)]
pub(crate) fn sleep_until_stopped() {
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    extern "system" fn on_event(kind: u32) -> i32 {
        STOP.set(true);
        // CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT
        if matches!(kind, 2 | 5 | 6) {
            wait_for_done();
        }
        1 // handled: not the default, which ends the process at once
    }
    // SAFETY: the handler only touches atomics and sleeps, which any thread may; it stays for the life of the process
    unsafe {
        SetConsoleCtrlHandler(Some(on_event), 1);
    }
    thread::spawn(watch_session_end);
    while !STOP.get() {
        sleep(millis(250));
    }
}

/// Windows: a hidden window on a thread of its own, for a copy with no console (`sleep_until_stopped`). Signing out
/// or shutting down (`WM_ENDSESSION`) and being asked to close (`WM_CLOSE`, as a plain `taskkill` asks) tell it to
/// stop; for the first, Windows ends the process as soon as the window answers, so it waits (a few seconds at most)
/// for `stopped`. Unbuilt here: written for Windows from its documented calls, and to be tried on Windows.
#[cfg(windows)]
fn watch_session_end() {
    type WndProc = extern "system" fn(isize, u32, usize, isize) -> isize;
    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: Option<WndProc>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
    }
    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        // (lPrivate, in the SDK's MSG since Windows 10: the same size either way, named so it is plain)
        private: u32,
    }
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }
    #[link(name = "user32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(ex_style: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, instance: isize, param: *const std::ffi::c_void) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
    }
    const WM_CLOSE: u32 = 0x0010;
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0016;
    extern "system" fn on_message(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
        match msg {
            // yes, the session may end
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION => {
                if wparam != 0 {
                    STOP.set(true);
                    wait_for_done();
                }
                0
            }
            // asked to close: stopped as quitting does, the window itself kept until the process ends
            WM_CLOSE => {
                STOP.set(true);
                0
            }
            // SAFETY: the system's own handling of every other message, for the window it was sent to
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
    let class: Vec<u16> = "FridaeSessionEnd\0".encode_utf16().collect();
    // SAFETY: the class and its name outlive the window (this thread pumps it until the process ends); every pointer
    // handed over is to memory owned here, and `msg` is written by GetMessageW before it is read
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WndClassW { style: 0, wnd_proc: Some(on_message), cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor: 0, background: 0, menu_name: std::ptr::null(), class_name: class.as_ptr() };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        // a top-level window that is never shown (a message-only one is not told when the session ends)
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, 0, 0, instance, std::ptr::null());
        if hwnd == 0 {
            return;
        }
        let mut msg: Msg = mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Windows: told to stop (`sleep_until_stopped`), and when closing is done (`stopped`).
#[cfg(windows)]
static STOP: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static DONE: AtomicBool = AtomicBool::new(false);

/// Closing is done (every agent stopped, remote control closed): on Windows a console close or shutdown waiting in
/// `sleep_until_stopped`'s handler may now let the process end. Nothing elsewhere.
pub(crate) fn stopped() {
    #[cfg(windows)]
    DONE.set(true);
}

#[cfg(unix)]
fn block_stop_signals() -> libc::sigset_t {
    // SAFETY: a signal set built and handed to pthread_sigmask for this thread only.
    unsafe {
        let mut set: libc::sigset_t = mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, s);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

#[cfg(unix)]
fn wait_for(set: &libc::sigset_t) -> i32 {
    let mut sig: libc::c_int = 0;
    // SAFETY: sigwait on the set blocked above; it writes the signal's number into `sig`.
    unsafe {
        while libc::sigwait(set, &mut sig) != 0 {}
    }
    sig
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fresh(name: &str) -> PathBuf {
        let d = crate::paths::test_dir(name);
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    #[test]
    fn a_second_copy_is_refused_while_the_first_holds_the_lock() {
        let dir = fresh("headless-lock");
        let first = Lock::take(&dir).expect("the first copy runs");
        assert!(Lock::held(&dir));
        let e = Lock::take(&dir).err().expect("a second copy is refused");
        assert!(e.contains(&std::process::id().to_string()), "it names the running copy: {e}");
        drop(first);
        // (a program another test starts at that moment holds a copy of the file until it begins: a few ms)
        let free = (0..100).any(|_| !Lock::held(&dir) || { std::thread::sleep(std::time::Duration::from_millis(20)); false });
        assert!(free, "let go when the copy ends");
        Lock::take(&dir).expect("and taken again");
    }

    #[test]
    fn a_lock_file_left_behind_by_a_crash_is_taken_over() {
        let dir = fresh("headless-stale");
        // what a copy that crashed leaves: the file with its process number, and no one holding it
        fs::write(dir.join(LOCK_FILE), "999999").unwrap();
        assert!(!Lock::held(&dir));
        Lock::take(&dir).expect("nothing in the way");
        assert_eq!(fs::read_to_string(dir.join(LOCK_FILE)).unwrap(), std::process::id().to_string());
    }

    #[cfg(unix)]
    #[test]
    fn pair_without_a_running_copy_says_so_at_once() {
        let dir = fresh("headless-none");
        let start = Instant::now();
        assert_eq!(ask_code(&dir, &dir, Duration::from_secs(5)).unwrap_err(), NOT_RUNNING);
        assert!(start.elapsed() < Duration::from_secs(1), "no waiting when nothing runs");
        assert!(!dir.join(REQUEST).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_pair_request_is_answered_with_a_fresh_code_and_leaves_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fresh("headless-pair");
        let _running = Lock::take(&dir).unwrap();
        let d = dir.clone();
        let answering = thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(3) {
                if d.join(REQUEST).exists() {
                    assert_eq!(fs::metadata(d.join(REQUEST)).unwrap().permissions().mode() & 0o777, 0o600);
                    assert!(answer_request(&d, || Ok(("ABCD-1234".into(), 5))));
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            panic!("no request came");
        });
        let v = ask_code(&dir, &dir, Duration::from_secs(3)).expect("a code");
        answering.join().unwrap();
        assert_eq!(v["code"], "ABCD-1234");
        assert_eq!(v["minutes"], 5);
        assert!(!dir.join(REQUEST).exists() && !dir.join(ANSWER).exists(), "nothing left behind");
    }

    #[cfg(unix)]
    #[test]
    fn a_running_copy_that_cannot_make_a_code_says_why() {
        let dir = fresh("headless-pair-off");
        let _running = Lock::take(&dir).unwrap();
        let d = dir.clone();
        let answering = thread::spawn(move || {
            for _ in 0..150 {
                if answer_request(&d, || Err("Remote control isn't on.".into())) {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        assert_eq!(ask_code(&dir, &dir, Duration::from_secs(3)).unwrap_err(), "Remote control isn't on.");
        answering.join().unwrap();
    }

    #[test]
    fn the_banner_says_where_it_is_and_how_to_pair() {
        let b = banner("1.2.3", "debian", &["10.0.1.8".into()], 47530, 0, Some(&("ABCDEFGHJK".into(), 5)));
        assert_eq!(b, "Fridae 1.2.3 is running headless on debian (10.0.1.8:47530).\n  Nothing is paired yet. On another computer on this network, open Fridae, go to Settings › Other computers, press Pair beside debian, then Use a code, and type this pairing code: ABCDE-FGHJK (works once, for 5 minutes).\n  For a new pairing code (to pair by typing the address and the code), run: fridae-headless --pair\n");
        assert!(!b.contains("let in"), "nobody is let in without a code");
        assert!(banner("1.2.3", "debian", &[], 47531, 0, None).contains("the code fridae-headless --pair prints"));
        let one = banner("1.2.3", "debian", &[], 47531, 1, None);
        assert!(one.contains("(port 47531)") && one.contains("Paired with 1 computer.") && one.contains("allow it from the paired one"), "{one}");
        assert!(banner("1.2.3", "debian", &[], 47531, 3, None).contains("Paired with 3 computers."));
    }
}
