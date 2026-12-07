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
//! - Stopping: SIGTERM, SIGINT or SIGHUP (on Windows Ctrl+C, the console closed, signing out or shutting down) end it
//!   as quitting the app does (`agents::shut_down`: every agent's turn ended, nothing left running).
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::remote_common as rc;

pub const NOT_RUNNING: &str = "Fridae isn't running here (start it with --headless).";
/// Distinct exit code when another Fridae instance already owns the state directory (mirrors Ferrum/sysexits EX_CONFIG=78).
pub const EXIT_CODE_STATE_DIR_OWNED: i32 = 78;
const LOCK_FILE: &str = "fridae.lock";
const PID_FILE: &str = "fridae.pid";
const REQUEST: &str = "pair-request";
const ANSWER: &str = "pair-answer";
const LOCK_BUSY_TIMEOUT: Duration = Duration::from_millis(250);

/// This user's one running Fridae. Held while it lives; the file stays, the lock goes with the process.
pub struct Lock {
    _file: File,
    pid_path: std::path::PathBuf,
    pid_str: String,
    #[cfg(unix)]
    stop_watch: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    #[cfg(unix)]
    watcher: Option<thread::JoinHandle<()>>,
}

impl Drop for Lock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let (lock, cv) = &*self.stop_watch;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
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
    pub fn take(dir: &Path) -> Result<Lock, String> {
        let _ = fs::create_dir_all(dir);
        let path = dir.join(LOCK_FILE);
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
        let deadline = Instant::now() + LOCK_BUSY_TIMEOUT;
        let mut acquired = try_lock(&file);
        while !acquired && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
            acquired = try_lock(&file);
        }
        if !acquired {
            let mut held = String::new();
            let _ = file.read_to_string(&mut held);
            if held.trim().is_empty() {
                // On Windows, reading a byte-range-locked file fails with ERROR_LOCK_VIOLATION;
                // fall back to the companion pid file.
                held = fs::read_to_string(dir.join(PID_FILE)).unwrap_or_default();
            }
            let pid = held.trim();
            return Err(if pid.is_empty() {
                "Fridae is already running for this user.".into()
            } else {
                format!("Fridae is already running for this user (process {pid}). Stop it first, or use that one.")
            });
        }
        let pid_str = std::process::id().to_string();
        let _ = file.set_len(0);
        let _ = file.rewind();
        let _ = write!(file, "{pid_str}");
        let _ = file.flush();
        let pid_path = dir.join(PID_FILE);
        let _ = crate::paths::write_atomic_file(&pid_path, pid_str.as_bytes(), false);
        #[cfg(unix)]
        let (stop_watch, watcher) = {
            use std::os::unix::fs::MetadataExt;
            let orig = file.metadata().ok().map(|m| (m.dev(), m.ino()));
            let stop = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
            let handle = orig.map(|(orig_dev, orig_ino)| {
                let stop_bg = stop.clone();
                let watch_path = path.clone();
                thread::spawn(move || {
                    let (lock, cv) = &*stop_bg;
                    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while !*g {
                        let (ng, _) = cv.wait_timeout(g, Duration::from_secs(5)).unwrap_or_else(|e| e.into_inner());
                        g = ng;
                        if *g {
                            break;
                        }
                        let ok = fs::metadata(&watch_path).ok().is_some_and(|m| m.dev() == orig_dev && m.ino() == orig_ino);
                        if !ok {
                            eprintln!("warning: ownership lock {} was removed or replaced while running", watch_path.display());
                            break;
                        }
                    }
                })
            });
            (stop, handle)
        };
        Ok(Lock {
            _file: file,
            pid_path,
            pid_str,
            #[cfg(unix)]
            stop_watch,
            #[cfg(unix)]
            watcher,
        })
    }

    /// Whether a running copy holds the lock in `dir` (looked at without keeping it).
    pub fn held(dir: &Path) -> bool {
        match File::open(dir.join(LOCK_FILE)) {
            Ok(f) => !try_lock(&f), // taken for a moment and let go when `f` closes
            Err(_) => false,
        }
    }
}

/// The system's own lock on the file, without waiting (`flock` on a Mac and Linux, `LockFileEx` on Windows); it goes
/// when the file is closed, or the process ends.
fn try_lock(f: &File) -> bool {
    f.try_lock().is_ok()
}

/// `--pair`: ask the copy running with its lock in `lock_dir` for a fresh pairing code through `dir`, waiting at most
/// `wait`.
pub fn ask_code(lock_dir: &Path, dir: &Path, wait: Duration) -> Result<Value, String> {
    if !Lock::held(lock_dir) {
        return Err(NOT_RUNNING.into());
    }
    let nonce = rc::random_hex(8);
    let _ = fs::remove_file(dir.join(ANSWER));
    rc::write_private(&dir.join(REQUEST), nonce.as_bytes()).map_err(|e| e.to_string())?;
    let start = Instant::now();
    while start.elapsed() < wait {
        if let Ok(text) = fs::read_to_string(dir.join(ANSWER)) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if v["nonce"] == nonce.as_str() {
                    let _ = fs::remove_file(dir.join(ANSWER));
                    return match v["error"].as_str() {
                        Some(e) => Err(e.to_string()),
                        None => Ok(v),
                    };
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(dir.join(REQUEST));
    Err(NOT_RUNNING.into())
}

/// The running copy's side: answer a waiting request in `dir`, if there is one, with what `make` gives (a code and
/// its minutes). True when one was answered.
pub fn answer_request(dir: &Path, make: impl Fn() -> Result<(String, u64), String>) -> bool {
    let Ok(nonce) = fs::read_to_string(dir.join(REQUEST)) else { return false };
    let _ = fs::remove_file(dir.join(REQUEST));
    let nonce = nonce.trim().to_string();
    let answer = match make() {
        Ok((code, minutes)) => json!({"nonce": nonce, "code": code, "minutes": minutes}),
        Err(e) => json!({"nonce": nonce, "error": e}),
    };
    let _ = rc::write_private(&dir.join(ANSWER), answer.to_string().as_bytes());
    true
}

/// What the terminal is told: where this computer is, and how another Fridae pairs with it (`paired`: how many are;
/// `code`: the pairing code for the first one and how many minutes it lasts, while none is).
pub fn banner(version: &str, name: &str, addresses: &[String], port: u16, paired: usize, code: Option<&(String, u64)>) -> String {
    let at = if addresses.is_empty() { format!("port {port}") } else { addresses.iter().map(|a| format!("{a}:{port}")).collect::<Vec<_>>().join(", ") };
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

fn code_for_terminal() -> Result<(String, u64), String> {
    crate::remote_host::fresh_code().ok_or_else(|| "Remote control isn't on.".into())
}

#[cfg(unix)]
pub(crate) fn addresses() -> Vec<String> {
    crate::remote_client::local_addresses().iter().map(|a| a.to_string()).collect()
}

#[cfg(windows)]
pub(crate) fn addresses() -> Vec<String> {
    use windows_sys::Win32::{
        Foundation::ERROR_BUFFER_OVERFLOW,
        NetworkManagement::{
            IpHelper::{GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH},
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::AF_INET,
    };
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u64> = Vec::new();
    // SAFETY: the buffer is as large as `size` says; the system fills a linked list inside it, which is only read
    // while the buffer lives.
    unsafe {
        let mut tries = 0;
        loop {
            buf.resize((size as usize).div_ceil(8), 0);
            let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            let r = GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), first, &mut size);
            if r == 0 {
                break;
            }
            tries += 1;
            if r != ERROR_BUFFER_OVERFLOW || tries > 3 {
                return Vec::new();
            }
        }
        let mut out: Vec<String> = Vec::new();
        let mut a = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !a.is_null() {
            let ad = &*a;
            if ad.OperStatus == IfOperStatusUp && ad.IfType != IF_TYPE_SOFTWARE_LOOPBACK {
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let ua = &*u;
                    let sa = ua.Address.lpSockaddr.cast::<u8>();
                    // a SOCKADDR_IN: family (2 bytes), port (2), then the address (4)
                    if !sa.is_null() && ua.Address.iSockaddrLength >= 8 && *sa.cast::<u16>() == AF_INET {
                        let ip = std::net::Ipv4Addr::new(*sa.add(4), *sa.add(5), *sa.add(6), *sa.add(7));
                        if !ip.is_loopback() {
                            let s = ip.to_string();
                            if !out.contains(&s) {
                                out.push(s);
                            }
                        }
                    }
                    u = ua.Next;
                }
            }
            a = ad.Next;
        }
        out
    }
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn addresses() -> Vec<String> {
    Vec::new()
}

/// `--pair`: print a fresh code from the running copy. The exit code.
pub fn pair_main() -> i32 {
    match ask_code(&crate::paths::private_dir(), &rc::dir(), Duration::from_secs(5)) {
        Ok(v) => {
            println!("Pairing code: {} (works once, for {} minutes)", v["code"].as_str().unwrap_or(""), v["minutes"]);
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// `--web-url` (headless Linux): print the running server's local web UI address and sign-in link.
pub fn web_url_main() -> i32 {
    match crate::web_ui::ask_web_url(&crate::paths::private_dir(), &rc::dir(), Duration::from_secs(5)) {
        Ok(v) => {
            if let Some(url) = v["url"].as_str() {
                println!("Local web UI: {url}");
            }
            if let Some(login) = v["login_url"].as_str() {
                println!("Sign-in link: {login}");
            }
            if let Some(tok) = v["token"].as_str() {
                println!("Access token: {tok}");
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// `--enqueue` (headless Linux): enqueue a task into the running server's durable task queue over 0600 private IPC.
/// Usage: `fridae-headless --enqueue [--agent <name|id>] [--project <dir>] [--priority urgent|high|normal|low] [--verify <cmd>] [--title <t>] <prompt>`
pub fn enqueue_main(args: &[String]) -> i32 {
    let mut agent_q: Option<String> = None;
    let mut project: Option<String> = None;
    let mut priority = "normal".to_string();
    let mut verify_cmd: Option<String> = None;
    let mut title: Option<String> = None;
    let mut worktree_opt: Option<bool> = None;
    let mut prompt_parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--enqueue" => {}
            "--worktree" => worktree_opt = Some(true),
            "--no-worktree" => worktree_opt = Some(false),
            "--agent" if i + 1 < args.len() => {
                i += 1;
                agent_q = Some(args[i].clone());
            }
            "--project" if i + 1 < args.len() => {
                i += 1;
                project = Some(args[i].clone());
            }
            "--priority" if i + 1 < args.len() => {
                i += 1;
                priority = args[i].clone();
            }
            "--verify" if i + 1 < args.len() => {
                i += 1;
                verify_cmd = Some(args[i].clone());
            }
            "--title" if i + 1 < args.len() => {
                i += 1;
                title = Some(args[i].clone());
            }
            other => prompt_parts.push(other.to_string()),
        }
        i += 1;
    }
    let prompt = prompt_parts.join(" ").trim().to_string();
    if prompt.is_empty() {
        eprintln!("Usage: fridae-headless --enqueue [--agent <name|id>] [--project <dir>] [--priority normal] [--verify <cmd>] [--title <t>] <prompt>");
        return 1;
    }
    let final_title = title.unwrap_or_else(|| prompt.chars().take(72).collect());
    let mut payload = json!({
        "action": "enqueue",
        "title": final_title,
        "prompt": prompt,
        "priority": priority,
    });
    if let Some(wt) = worktree_opt {
        payload["worktree"] = json!(wt);
    }
    if let Some(a) = agent_q {
        payload["agent_id"] = json!(a);
    }
    if let Some(p) = project {
        payload["project"] = json!(p);
    }
    if let Some(v) = verify_cmd {
        payload["verify_cmd"] = json!(v);
        payload["verify_mode"] = json!("command");
    }
    match crate::task_queue::ask_enqueue(&crate::paths::private_dir(), &rc::dir(), payload, Duration::from_secs(5)) {
        Ok(v) if v["ok"] == true => {
            println!("Queued task {} ({}).", v["task"]["id"].as_str().unwrap_or("?"), final_title);
            0
        }
        Ok(v) => {
            eprintln!("{}", v["error"].as_str().unwrap_or("Could not enqueue task."));
            1
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// Run with no window until told to stop. The exit code.
pub fn run(version: &str, args: &[String]) -> i32 {
    let web_cfg = if crate::web_ui::ENABLED_ON_THIS_BUILD {
        match crate::web_ui::parse_config(args, |k| std::env::var(k).ok()) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    } else {
        None
    };
    // the stop signals are waited for below, by this thread only: blocked before any thread starts, so every thread
    // the app starts inherits them blocked
    #[cfg(unix)]
    let signals = block_stop_signals();
    let _lock = match Lock::take(&crate::paths::private_dir()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return EXIT_CODE_STATE_DIR_OWNED;
        }
    };
    if crate::app_start().is_some() {
        eprintln!("A developer self-test runs with the window only.");
        return 1;
    }
    let web_state = match crate::app_services_with_web(web_cfg) {
        Ok((_, ws)) => ws,
        Err(e) => {
            eprintln!("Local web server could not start: {e}");
            crate::agents::shut_down();
            return 1;
        }
    };
    // while none is paired, the first computer pairs with the code printed here, and what happens is said here
    crate::remote_host::set_headless();
    let port = match crate::remote_host::force_on() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Remote control could not start: {e}");
            crate::agents::shut_down();
            return 1;
        }
    };
    let me = rc::identity();
    let paired = crate::remote_host::paired_count();
    let code = if paired == 0 { crate::remote_host::fresh_code() } else { None };
    let addrs = addresses();
    print!("{}", banner(version, me["name"].as_str().unwrap_or("this computer"), &addrs, port, paired, code.as_ref()));
    if let Some(ws) = &web_state {
        print!("{}", crate::web_ui::banner_lines(ws.bind_host, ws.port, &addrs, &ws.access_token));
    }
    let _ = std::io::stdout().flush();
    let web_for_ipc = web_state.clone();
    thread::spawn(move || {
        let dir = rc::dir();
        loop {
            if answer_request(&dir, code_for_terminal) {
                println!("A new pairing code was asked for with --pair.");
            }
            if crate::web_ui::ENABLED_ON_THIS_BUILD {
                crate::web_ui::answer_web_request(&dir, || match &web_for_ipc {
                    Some(ws) => {
                        let host_override = if ws.bind_host.is_unspecified() {
                            addresses().into_iter().next()
                        } else {
                            None
                        };
                        Ok(json!({
                            "url": ws.base_url(host_override.as_deref()),
                            "login_url": ws.login_url(host_override.as_deref()),
                            "token": ws.access_token,
                        }))
                    }
                    None => Err("Local web UI is turned off (--no-web).".into()),
                });
                crate::task_queue::answer_enqueue(&dir, |mut payload| {
                    if let Some(q) = payload["agent_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        let Some(ag) = crate::server_agents::find_by_name_or_id(q) else {
                            return json!({"ok": false, "error": format!("No server agent matching `{q}` was found.")});
                        };
                        payload["agent_id"] = json!(ag.id);
                    }
                    let res = crate::task_queue::handle_post(&payload);
                    if res["ok"] == true {
                        crate::task_queue::wake_dispatcher();
                        crate::agents::BUS.put("tasks_changed", json!({}));
                    }
                    res
                });
            }
            thread::sleep(Duration::from_millis(400));
        }
    });
    #[cfg(unix)]
    {
        let sig = wait_for(&signals);
        println!("Stopping (signal {sig}) ...");
    }
    #[cfg(windows)]
    {
        sleep_until_stopped();
        println!("Stopping ...");
    }
    crate::remote_host::stop_for_exit();
    crate::agents::shut_down();
    println!("Stopped.");
    stopped();
    0
}

/// Wait until the process is told to stop (SIGTERM, SIGINT or SIGHUP), for a copy that started threads already
/// (`sleep_until_stopped` cannot block the signals for them all, as `run` does): the signal only notes it, and this
/// looks a few times a second. Elsewhere it waits for ever.
#[cfg(unix)]
pub(crate) fn sleep_until_stopped() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STOP: AtomicBool = AtomicBool::new(false);
    extern "C" fn on_stop(_: libc::c_int) {
        STOP.store(true, Ordering::SeqCst);
    }
    // SAFETY: the handler only stores to an atomic, which a signal handler may do
    unsafe {
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(s, on_stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    while !STOP.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(250));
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
    use std::sync::atomic::Ordering;
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    extern "system" fn on_event(kind: u32) -> i32 {
        STOP.store(true, Ordering::SeqCst);
        // CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT
        if matches!(kind, 2 | 5 | 6) {
            for _ in 0..200 {
                if DONE.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        1 // handled: not the default, which ends the process at once
    }
    // SAFETY: the handler only touches atomics and sleeps, which any thread may; it stays for the life of the process
    unsafe {
        SetConsoleCtrlHandler(Some(on_event), 1);
    }
    thread::spawn(watch_session_end);
    while !STOP.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(250));
    }
}

/// Windows: a hidden window on a thread of its own, for a copy with no console (`sleep_until_stopped`). Signing out
/// or shutting down (`WM_ENDSESSION`) and being asked to close (`WM_CLOSE`, as a plain `taskkill` asks) tell it to
/// stop; for the first, Windows ends the process as soon as the window answers, so it waits (a few seconds at most)
/// for `stopped`. Unbuilt here: written for Windows from its documented calls, and to be tried on Windows.
#[cfg(windows)]
fn watch_session_end() {
    use std::sync::atomic::Ordering;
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
                    STOP.store(true, Ordering::SeqCst);
                    for _ in 0..200 {
                        if DONE.load(Ordering::SeqCst) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
                0
            }
            // asked to close: stopped as quitting does, the window itself kept until the process ends
            WM_CLOSE => {
                STOP.store(true, Ordering::SeqCst);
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
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Windows: told to stop (`sleep_until_stopped`), and when closing is done (`stopped`).
#[cfg(windows)]
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Closing is done (every agent stopped, remote control closed): on Windows a console close or shutdown waiting in
/// `sleep_until_stopped`'s handler may now let the process end. Nothing elsewhere.
pub(crate) fn stopped() {
    #[cfg(windows)]
    DONE.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(unix)]
fn block_stop_signals() -> libc::sigset_t {
    // SAFETY: a signal set built and handed to pthread_sigmask for this thread only.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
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
