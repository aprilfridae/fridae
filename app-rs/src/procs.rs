//! A small ledger of the processes the app starts for the AIs (the per-turn command-line tools, OpenCode's server,
//! sign-ins), so one left behind by an app that crashed or was killed is ended the next time the app starts.
//!
//! Each copy of the app keeps its own file, `work/processes/<app pid>.json` (so two copies sharing a work folder never
//! drop each other's entries): the app's own pid, start time and command line, and per process its pid, its process
//! group, its start time and its command line as `ps` reports them. At start-up the files of apps that are gone are
//! read: an entry is acted on only when a process with that pid is still there with exactly the same start time and
//! command line (a pid the system has since given to anything else is never touched); this run's own file, and the
//! file of another copy of the app still running, are left alone. Unix only; on Windows nothing is recorded (the
//! processes there are ended with `taskkill /T` as before).

use crate::prelude::*;

static LOCK: Mutex<()> = Mutex::new(());

fn folder() -> PathBuf {
    #[cfg(test)]
    return crate::paths::test_dir("procs");
    #[allow(unreachable_code)]
    paths::PATHS.work.join("processes")
}

/// This run's file, in a ledger folder.
fn mine_in(dir: &Path) -> PathBuf {
    dir.join(format!("{}.json", process::id()))
}

/// A process in Linux's own table. The app asks about its processes at every turn, and starting `ps` for it held up a
/// reply's first word.
#[cfg(any(target_os = "linux", test))]
pub struct Row {
    pub pid: u32,
    pub parent: u32,
    pub group: u32,
    /// Not one that ended and waits to be reaped.
    pub running: bool,
    /// When it started, in clock ticks since the computer did.
    pub started: u64,
}

/// A `/proc/<pid>/stat` line. The name, in brackets, may hold anything.
#[cfg(any(target_os = "linux", test))]
fn row(stat: &str) -> Option<Row> {
    let (name, rest) = stat.rsplit_once(')')?;
    let mut w = rest.split_whitespace();
    let state = w.next()?;
    Some(Row {
        pid: name.split_once(' ')?.0.parse().ok()?,
        parent: w.next()?.parse().ok()?,
        group: w.next()?.parse().ok()?,
        running: !matches!(state, "Z" | "X"),
        started: w.nth(16).and_then(|t| t.parse().ok()).unwrap_or(0),
    })
}

#[cfg(target_os = "linux")]
pub fn one(pid: u32) -> Option<Row> {
    row(&String::from_utf8_lossy(&fs::read(format!("/proc/{pid}/stat")).ok()?))
}

#[cfg(target_os = "linux")]
pub fn all() -> impl Iterator<Item = Row> {
    fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| one(e.file_name().to_str()?.parse().ok()?))
}

/// A process's command line as `ps` prints it with no locale set.
#[cfg(target_os = "linux")]
fn command_line(pid: u32) -> Option<String> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let shown: String = raw.iter().map(|b| match b { 0 | b'\n' => ' ', b' '..=b'~' => *b as char, _ => '?' }).collect();
    let line = shown.split_whitespace().joined(" ");
    (!line.is_empty()).then_some(line)
}

/// When a process started, as `ps -o lstart=` words it.
#[cfg(target_os = "linux")]
fn start_time(ticks: u64) -> Option<String> {
    unsafe extern "C" {
        fn ctime_r(t: *const i64, out: *mut std::ffi::c_char) -> *const std::ffi::c_char;
    }
    let boot: i64 = fs::read_to_string("/proc/stat").ok()?.lines().find_map(|l| l.strip_prefix("btime "))?.trim().parse().ok()?;
    // SAFETY: asks for one of the system's constants
    let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
    let mut out = [0; 64];
    // SAFETY: the time is written into `out` (26 bytes) with its end, or null is returned
    let text = unsafe {
        let at = ctime_r(&(boot + (ticks / per_second) as i64), out.as_mut_ptr());
        (!at.is_null()).then(|| std::ffi::CStr::from_ptr(at))?
    };
    Some(text.to_str().ok()?.split_whitespace().joined(" "))
}

/// A process as `ps` shows it: (process group, start time, command line). None when it is gone.
pub fn describe(pid: u32) -> Option<(u32, String, String)> {
    if cfg!(windows) || pid <= 1 {
        return None;
    }
    #[cfg(target_os = "linux")]
    return one(pid).and_then(|p| Some((p.group, start_time(p.started)?, command_line(pid)?)));
    #[cfg(not(target_os = "linux"))]
    parse_ps(&ps(&["-o", "pgid=", "-o", "lstart=", "-o", "command=", "-p", &pid.to_string()])?)
}

#[cfg(not(target_os = "linux"))]
fn ps(args: &[&str]) -> Option<String> {
    let out = Command::new("ps").args(args).env("LC_ALL", "C").run_output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Every process, a line each as `ps` prints them: pid, process group, parent and, when asked for, the command line.
fn table(commands: bool) -> Option<String> {
    #[cfg(target_os = "linux")]
    return Some(all().map(|p| format!("{} {} {} {}\n", p.pid, p.group, p.parent, commands.then(|| command_line(p.pid)).flatten().unwrap_or_default())).collect());
    #[cfg(not(target_os = "linux"))]
    {
        let columns = ["-A", "-o", "pid=", "-o", "pgid=", "-o", "ppid=", "-o", "command="];
        ps(&columns[..if commands { 9 } else { 7 }])
    }
}

/// One line of `ps -o pgid= -o lstart= -o command=`: the group, the start time (always five words, as
/// "Sun Nov 22 04:13:36 2026") and the command line.
#[cfg(any(not(target_os = "linux"), test))]
fn parse_ps(text: &str) -> Option<(u32, String, String)> {
    let line = text.lines().find(|l| !l.trim().is_empty())?.trim();
    let mut words = line.split_whitespace();
    let pgid: u32 = words.next()?.parse().ok()?;
    let started: Vec<&str> = words.by_ref().take(5).collect();
    if started.len() < 5 {
        return None;
    }
    let command = words.joined(" ");
    (!command.is_empty()).then(|| (pgid, started.join(" "), command))
}

/// A ledger file: {"app": {pid, started, command}, "processes": [...]}.
fn read_in(file: &Path) -> Value {
    read_json(file).filter(Value::is_object).unwrap_or_else(|| json!({"processes": []}))
}

fn write_in(file: &Path, v: &Value) {
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = file.with_extension("json.tmp");
    if fs::write(&tmp, serde_json::to_string_pretty(v).unwrap_or_default()).is_ok() {
        let _ = fs::rename(&tmp, file);
    }
}

/// This app's own pid, start time and command line (read once).
fn me() -> Value {
    static ME: OnceLock<Value> = OnceLock::new();
    ME.get_or_init(|| {
        let pid = process::id();
        let (started, command) = describe(pid).map(|(_, s, c)| (s, c)).unwrap_or_default();
        json!({"pid": pid, "started": started, "command": command})
    })
    .clone()
}

/// A process just started, once it is what it stays: for an instant it still shows the app's own command line, then none,
/// and a script begins as the `env` that looks its interpreter up.
fn settled(pid: u32) -> Option<(u32, String, String)> {
    let (began, app) = (Instant::now(), me());
    loop {
        let found = describe(pid);
        let most = match &found {
            Some((_, _, command)) if app.str("command") == Some(command.as_str()) || command.split(' ').next().is_some_and(|program| program.ends_with("/env")) => 50,
            Some(_) => return found,
            None => 10,
        };
        if began.elapsed() > millis(most) { return found; }
        sleep(Duration::from_micros(300));
    }
}

/// Note a process the app started (by `owner`, such as "opencode" or "claude"), once it is running.
pub fn record(owner: &str, pid: u32) {
    record_in(&folder(), owner, pid)
}

/// The same, in a ledger folder (the app has one; a test of the ledger itself uses its own).
fn record_in(dir: &Path, owner: &str, pid: u32) {
    if cfg!(windows) {
        return;
    }
    let Some((pgid, started, command)) = settled(pid) else { return };
    let app = me();
    // an app that cannot describe itself writes no ledger: another copy could not tell it from a crashed run
    if app.str("started").is_none_or(str::is_empty) {
        return;
    }
    let _l = lock(&LOCK);
    let file = mine_in(dir);
    let mut v = read_in(&file);
    v["app"] = app;
    let mut list = v["processes"].as_array().cloned().unwrap_or_default();
    list.retain(|e| e["pid"].as_u64() != Some(pid as u64));
    list.push(json!({"owner": owner, "pid": pid, "pgid": pgid, "started": started, "command": command}));
    v["processes"] = Value::Array(list);
    write_in(&file, &v);
}

/// Whether a process is in this run's ledger (for tests of what must be noted there, and taken out again).
#[cfg(test)]
pub fn recorded(pid: u32) -> bool {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read_in(&mine_in(&folder()))["processes"].as_array().is_some_and(|l| l.iter().any(|e| e["pid"].as_u64() == Some(pid as u64)))
}

/// Drop a process from the ledger once it has ended (or the app has ended it).
pub fn forget(pid: u32) {
    forget_in(&folder(), pid)
}

fn forget_in(dir: &Path, pid: u32) {
    let _l = lock(&LOCK);
    let file = mine_in(dir);
    let mut v = read_in(&file);
    let Some(list) = v["processes"].as_array_mut() else { return };
    let before = list.len();
    list.retain(|e| e["pid"].as_u64() != Some(pid as u64));
    if list.len() != before {
        if list.is_empty() {
            let _ = fs::remove_file(&file);
        } else {
            write_in(&file, &v);
        }
    }
}

/// Whether a ledger entry is still exactly the process it was: same pid, start time and command line.
fn same(entry: &Value, now: Option<&(u32, String, String)>) -> bool {
    match now {
        Some((_, started, command)) => entry.str("started") == Some(started.as_str()) && entry.str("command") == Some(command.as_str()),
        None => false,
    }
}

/// At start-up: for every ledger file of an app that is gone (not this run, not another copy still running), end
/// each recorded process still running exactly as recorded (with its process group), and remove the file. Returns
/// how many were ended.
pub fn reap_orphans() -> usize {
    reap_in(&folder())
}

fn reap_in(dir: &Path) -> usize {
    // the ledgers are read under the lock; asking `ps` about each process and ending them (seconds, for one that
    // takes its time) is done without it, so this run's first chats can note their processes meanwhile. Only the
    // files of other runs are acted on, and this run never writes those.
    let ledgers: Vec<(PathBuf, Value)> = {
        let _l = lock(&LOCK);
        #[cfg_attr(test, allow(unused_mut))]
        let mut files: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        // the single ledger file of earlier versions
        #[cfg(not(test))]
        files.push(paths::PATHS.work.join("processes.json"));
        files.into_iter().filter_map(|file| read_json(&file).map(|raw| (file, raw))).collect()
    };
    if ledgers.is_empty() {
        return 0;
    }
    let mut groups: Vec<u32> = Vec::new();
    let here = me();
    for (file, raw) in ledgers {
        // earlier versions: a plain list, each entry with its own app
        let (app, list) = match &raw {
            Value::Array(l) => (l.first().map(|e| e["app"].clone()).unwrap_or(Value::Null), l.clone()),
            v => (v["app"].clone(), v["processes"].as_array().cloned().unwrap_or_default()),
        };
        let app_pid = app["pid"].as_u64().map(|p| p as u32).unwrap_or(0);
        if app.str("started").is_none_or(str::is_empty) {
            continue; // not told apart from a running copy: left alone
        }
        let this_run = app_pid == process::id() && app["started"] == here["started"];
        if this_run || (app_pid != process::id() && same(&app, describe(app_pid).as_ref())) {
            continue; // this run's own, or a copy of the app still running: that app's to end
        }
        for e in &list {
            let Some(pid) = e["pid"].as_u64().map(|p| p as u32) else { continue };
            if !same(e, describe(pid).as_ref()) {
                continue; // gone, or its pid is someone else's now
            }
            // its own group (with the groups of what runs below it: a tool's shell may be in one of its own). Every
            // process the app records is started in a group of its own; one that is not is ended alone
            let pgid = e["pgid"].as_u64().map(|g| g as u32).unwrap_or(0);
            if pgid == pid {
                for g in tree_groups(pid) {
                    if !groups.contains(&g) {
                        groups.push(g);
                    }
                }
            } else {
                #[cfg(unix)]
                // SAFETY: a signal to the one process just seen to be the app's own
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
            }
        }
        let _ = fs::remove_file(&file);
    }
    let ended = groups.len();
    paths::end_trees(&groups);
    ended
}

/// The process groups of `leader`'s whole tree: its own, and that of each process below it (Cursor runs each shell
/// command in a group of its own, so a signal to the turn's group alone leaves it running). Never the app's own
/// group. Unix; on Windows just the leader (taskkill /T follows the tree there).
pub fn tree_groups(leader: u32) -> Vec<u32> {
    if cfg!(windows) {
        return vec![leader];
    }
    table(false).map_or_else(|| vec![leader], |ps| groups_below(&ps, leader, own_group()))
}

/// The app's own process group.
fn own_group() -> u32 {
    #[cfg(unix)]
    // SAFETY: only asks, and cannot fail
    return unsafe { libc::getpgrp() } as u32;
    #[cfg(not(unix))]
    0
}

fn groups_below(text: &str, leader: u32, app_group: u32) -> Vec<u32> {
    let rows: Vec<(u32, u32, u32)> = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            Some((w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.next()?.parse().ok()?))
        })
        .collect();
    let mut below = vec![leader];
    let mut i = 0;
    while i < below.len() {
        let parent = below[i];
        for &(pid, _, ppid) in &rows {
            if ppid == parent && !below.contains(&pid) {
                below.push(pid);
            }
        }
        i += 1;
    }
    let mut groups = vec![leader];
    for &(pid, pgid, _) in &rows {
        if below.contains(&pid) && pgid > 1 && pgid != app_group && !groups.contains(&pgid) {
            groups.push(pgid);
        }
    }
    groups
}

/// Every orphaned process (its parent gone) whose command line starts with `prefix` (an executable inside one of the
/// app's own folders, so it can only be the app's), as (pid, process group).
pub fn orphans_under(prefix: &str) -> Vec<(u32, u32)> {
    if cfg!(windows) || prefix.len() < 8 {
        return Vec::new();
    }
    table(true).map_or_else(Vec::new, |ps| under(&ps, prefix, process::id()))
}

/// An orphan's parent is pid 1, or (Linux desktops) the user's `systemd --user`, which takes in the orphans of the
/// session's programs instead of pid 1.
fn under(text: &str, prefix: &str, own_pid: u32) -> Vec<(u32, u32)> {
    let rows: Vec<(u32, u32, u32, String)> = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (pid, pgid, ppid): (u32, u32, u32) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.next()?.parse().ok()?);
            Some((pid, pgid, ppid, w.joined(" ")))
        })
        .collect();
    let reapers: Vec<u32> = rows.iter().filter(|(_, _, _, c)| is_user_systemd(c)).map(|r| r.0).chain([1]).collect();
    rows.iter()
        .filter(|(pid, _, ppid, command)| reapers.contains(ppid) && command.starts_with(prefix) && *pid != own_pid)
        .map(|&(pid, pgid, _, _)| (pid, pgid))
        .collect()
}

/// `/usr/lib/systemd/systemd --user` (or `/lib/systemd/systemd --user`), as `ps` shows the user's service manager.
fn is_user_systemd(command: &str) -> bool {
    let mut w = command.split_whitespace();
    w.next().is_some_and(|p| p.rsplit('/').next() == Some("systemd")) && w.any(|a| a == "--user")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps_lines_are_read_with_their_five_word_start_time() {
        let (g, s, c) = parse_ps("48292 Sun Nov 22 04:13:36 2026     /Users/a/.opencode/bin/opencode serve --hostname 127.0.0.1 --port 0\n").unwrap();
        assert_eq!((g, s.as_str()), (48292, "Sun Nov 22 04:13:36 2026"));
        assert_eq!(c, "/Users/a/.opencode/bin/opencode serve --hostname 127.0.0.1 --port 0");
        assert!(parse_ps("").is_none() && parse_ps("12 Sun Nov 22").is_none());
    }

    #[test]
    fn a_stat_line_gives_its_state_and_group_whatever_the_name() {
        let read = |line| row(line).map(|r| (r.pid, r.running, r.group));
        assert_eq!(read("4242 (sh) Z 1 4242 4242 0 -1"), Some((4242, false, 4242)));
        assert_eq!(read("77 (a (b) c) S 1 70 70 0"), Some((77, true, 70)));
        assert_eq!(read("garbage"), None);
    }

    /// The ledger of an app that asked `ps` is read by one that asks /proc, and the other way round.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_is_described_word_for_word_as_ps_does() {
        let mut child = Command::new("sh").args(["-c", "exec sleep 30", "two  spaces", "new\nline", "tab\there", "caf\u{e9}"]).start().unwrap();
        for pid in [std::process::id(), child.id()] {
            let out = Command::new("ps").args(["-o", "pgid=", "-o", "lstart=", "-o", "command=", "-p", &pid.to_string()]).env("LC_ALL", "C").run_output().unwrap();
            assert_eq!(settled(pid), parse_ps(&String::from_utf8_lossy(&out.stdout)));
        }
        assert_eq!(tree_groups(child.id()), [child.id()], "nothing of its own below it");
        let _ = child.kill().and_then(|_| child.wait());
        assert_eq!(describe(child.id()), None);
    }

    #[test]
    fn only_an_exact_match_is_the_same_process() {
        let e = json!({"pid": 5, "started": "Sun Nov 22 04:13:36 2026", "command": "opencode serve"});
        assert!(same(&e, Some(&(5, "Sun Nov 22 04:13:36 2026".into(), "opencode serve".into()))));
        assert!(!same(&e, Some(&(5, "Sun Nov 22 04:13:37 2026".into(), "opencode serve".into()))), "a reused pid starts at another time");
        assert!(!same(&e, Some(&(5, "Sun Nov 22 04:13:36 2026".into(), "vim".into()))));
        assert!(!same(&e, None));
    }

    #[test]
    fn a_turns_tree_includes_the_groups_its_shells_were_put_in() {
        // 10 the turn (its own group), 11 its helper in the group, 12 a shell Cursor put in group 12 with 13 under it,
        // 14 something in the app's group 1000 (signalled as part of 10's group never), 20 unrelated
        let ps = "  10 10 1000\n  11 10 10\n  12 12 10\n  13 12 12\n  14 1000 11\n  20 20 1\n  bad\n";
        assert_eq!(groups_below(ps, 10, 1000), [10, 12]);
        assert_eq!(groups_below("", 10, 1000), [10], "the turn's own group at least");
    }

    #[test]
    fn processes_under_a_folder_are_found_by_their_command() {
        let ps = "  101   101     1 /store/cache/opencode/bin/opencode-pty/0.6/opencode-pty daemon --runtime-dir /store/state\n  103   103   900 /store/cache/opencode/bin/opencode-pty/0.6/opencode-pty daemon\n  102   7     1 /usr/bin/opencode-pty daemon\n  bad line\n";
        assert_eq!(under(ps, "/store/cache/opencode/bin/opencode-pty/", 104), [(101, 101)], "only an orphan: one whose server still runs is the server's");
    }

    #[test]
    #[cfg_attr(windows, ignore = "the process ledger is kept on Unix only; Windows ends a turn's tree with taskkill /T (DEVELOPING.md)")]
    fn a_crashed_runs_processes_are_ended_at_start_up_and_this_runs_are_kept() {
        // a ledger folder of its own: every test that starts an AI records into the one the tests share
        let dir = crate::paths::test_dir("procs-ledger-test");
        let _ = fs::remove_dir_all(&dir);
        // Wait for the shell to start, then keep it in a builtin until signalled or stdin closes.
        // No further exec can change its command between recording and reaping.
        let spawn = || {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "printf .; read -r line"]).stdin(Stdio::piped()).stdout(Stdio::piped());
            crate::paths::own_group(&mut cmd);
            let mut child = cmd.start().unwrap();
            child.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
            child
        };
        // this run's own process: recorded in its file, and left alone by the reap (M3: a turn may already be running)
        let mut own = spawn();
        record_in(&dir, "test", own.id());
        let ledger = read_in(&mine_in(&dir));
        let entry = &ledger["processes"][0];
        assert_eq!(entry["pid"], own.id());
        assert!(same(entry, describe(own.id()).as_ref()));
        // a crashed run's file: an app pid that is gone, a process still running exactly as recorded, and one whose
        // start time no longer matches (someone else's process now)
        let mut left = spawn();
        let mut other = spawn();
        let (g, started, command) = describe(left.id()).unwrap();
        let (_, _, other_command) = describe(other.id()).unwrap();
        let crashed = json!({"app": {"pid": 999_999, "started": "Mon Jan  1 00:00:00 2001", "command": "fridae"}, "processes": [
            {"owner": "test", "pid": left.id(), "pgid": g, "started": started, "command": command},
            {"owner": "test", "pid": other.id(), "pgid": other.id(), "started": "Mon Jan  1 00:00:00 2001", "command": other_command}]});
        write_in(&dir.join("999999.json"), &crashed);
        assert_eq!(reap_in(&dir), 1);
        assert!(left.wait().unwrap().code().is_none(), "ended by a signal");
        assert!(!dir.join("999999.json").exists(), "the crashed run's file is gone");
        assert!(other.try_wait().unwrap().is_none(), "not an exact match: still running");
        assert!(own.try_wait().unwrap().is_none(), "this run's own process is never reaped");
        assert_eq!(read_in(&mine_in(&dir))["processes"].as_array().unwrap().len(), 1);
        for c in [&mut other, &mut own] {
            let _ = c.kill();
            let _ = c.wait();
        }
        forget_in(&dir, own.id());
        assert!(!mine_in(&dir).exists(), "an empty ledger leaves no file");
    }

    #[test]
    fn an_orphan_taken_in_by_the_users_systemd_is_still_found() {
        let ps = "  900   900     1 /usr/lib/systemd/systemd --user\n\
                   4001  4001   900 /home/a/Documents/Fridae Studios/work/opencode serve\n\
                   4002  4002     1 /home/a/Documents/Fridae Studios/work/opencode serve\n\
                   4003  4003  3000 /home/a/Documents/Fridae Studios/work/opencode serve\n\
                   4004  4004   900 /usr/bin/gnome-text-editor\n";
        let prefix = "/home/a/Documents/Fridae Studios/work/";
        assert_eq!(under(ps, prefix, 4005), [(4001, 4001), (4002, 4002)], "a parent still running keeps its child");
        assert_eq!(under(ps, prefix, 4001), [(4002, 4002)], "the running app must never select itself");
        assert!(is_user_systemd("/lib/systemd/systemd --user") && !is_user_systemd("/usr/lib/systemd/systemd-logind") && !is_user_systemd("/sbin/init splash"));
    }
}
