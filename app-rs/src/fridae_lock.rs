//! The per-project lock for Studio's files: `<project>/.fridae/.lock`, the same one `rbxstage.locked` takes in Python
//! (`rbxpaths.take_lock`), and the way every lock file of the app is taken and let go.
//!
//! The file is made exclusively and holds "<pid> <token> start=<process start>": the token is the proof it is ours,
//! so it is removed on the way out only while it still holds our words. It is retried for about 5 seconds and taken
//! over only when its holder is gone (`is_stale`): never just because it looks old. Not re-entrant.

use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

pub const WAIT: Duration = Duration::from_secs(5);
pub const STALE: Duration = Duration::from_secs(10);
/// A held lock whose process cannot be told apart from a new one with the same number is taken over only when it has
/// not been touched for this long (as in Python).
const UNREFRESHED: Duration = Duration::from_secs(300);

pub struct Guard {
    path: PathBuf,
    mine: String,
}

impl Drop for Guard {
    fn drop(&mut self) {
        free(&self.path, &self.mine);
    }
}

pub fn lock_path(project: &Path) -> PathBuf {
    project.join(".fridae").join(".lock")
}

/// An error from creating the lock file that means "someone has it (or is letting go of it)": try again.
fn is_held(kind: std::io::ErrorKind) -> bool {
    matches!(kind, std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied)
}

/// Whether process `pid` is running on this computer (0 never is).
fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let Ok(p) = i32::try_from(pid) else { return false };
        // SAFETY: signal 0 only asks whether the process is there; nothing is sent
        let sent = unsafe { libc::kill(p, 0) } == 0;
        sent || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
            fn GetExitCodeProcess(h: isize, code: *mut u32) -> i32;
            fn CloseHandle(h: isize) -> i32;
        }
        // SAFETY: a handle that may only ask about the process, closed before returning
        unsafe {
            let h = OpenProcess(0x1000, 0, pid);
            if h == 0 {
                return false;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(h, &mut code) != 0 && code == 259; // still running
            CloseHandle(h);
            ok
        }
    }
}

/// When process `pid` started, written the way Python writes it (`rbxpaths.proc_start`): the same text only for the
/// same process, so a later process given the same number is told apart. None when it cannot be told.
fn proc_start(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: the buffer is a whole proc_bsdinfo of the size given
        let got = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size) };
        (got == size && info.pbi_start_tvsec != 0).then(|| format!("{}.{:06}", info.pbi_start_tvsec, info.pbi_start_tvusec))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
            fn GetProcessTimes(h: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
            fn CloseHandle(h: isize) -> i32;
        }
        // SAFETY: a handle that may only ask about the process, closed before returning
        unsafe {
            let h = OpenProcess(0x1000, 0, pid);
            if h == 0 {
                return None;
            }
            let mut t = [0u64; 4];
            let ok = GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3]) != 0;
            CloseHandle(h);
            ok.then(|| t[0].to_string())
        }
    }
}

/// What a lock file of this process holds: its pid, a token only it knows and when it started.
fn lock_text() -> String {
    let pid = std::process::id();
    match proc_start(pid) {
        Some(start) => format!("{pid} {} start={start}", crate::paths::random_hex(1)),
        None => format!("{pid} {}", crate::paths::random_hex(1)),
    }
}

/// The first words of a lock file, read without following it far: an old Fridae wrote "<pid> <time>" or nothing.
fn read_head(path: &Path) -> Option<String> {
    let mut s = String::new();
    fs::File::open(path).ok()?.take(400).read_to_string(&mut s).ok()?;
    Some(s)
}

/// Create the lock file `path` exclusively with our words in it; the words (the proof it is ours, for `free`), or
/// None while someone has it. Any other error is returned.
pub fn take(path: &Path) -> std::io::Result<Option<String>> {
    let mine = lock_text();
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut f) => {
            let _ = writeln!(f, "{mine}");
            Ok(Some(mine))
        }
        Err(e) if is_held(e.kind()) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Remove the lock file only while it still holds our words: one taken over meanwhile is someone else's now.
pub fn free(path: &Path, mine: &str) {
    if read_head(path).is_some_and(|t| t.trim() == mine) {
        let _ = fs::remove_file(path);
    }
}

/// Whether a lock file someone holds may be taken over: it names no process and is older than `stale`; its process
/// has stopped; its number now belongs to another process (a different start); or that cannot be told and it has
/// not been touched for `UNREFRESHED`. A lock whose own process still runs is never taken over, however old it looks.
pub fn is_stale(path: &Path, stale: Duration) -> bool {
    let Ok(age) = fs::metadata(path).and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default()) else {
        return false;
    };
    let text = read_head(path).unwrap_or_default();
    let mut words = text.split_whitespace();
    let Some(pid) = words.next().and_then(|w| w.parse::<u32>().ok()) else {
        return age > stale;
    };
    if !pid_alive(pid) {
        return true;
    }
    let start = words.skip(1).find_map(|w| w.strip_prefix("start=")).filter(|s| !s.is_empty());
    if let (Some(was), Some(now)) = (start, proc_start(pid)) {
        return was != now;
    }
    age > UNREFRESHED
}

/// Clear away a stale lock without ever deleting a live one: it is first moved to a name of its own (only one waiter
/// can move it) and looked at again there; if it turns out to be live after all (its holder took it a moment after we
/// looked), it is put back, unless another lock is there already.
pub fn break_stale(path: &Path, stale: Duration) {
    let mut grave = path.as_os_str().to_owned();
    grave.push(format!(".old.{}.{}", std::process::id(), crate::paths::random_hex(1)));
    let grave = PathBuf::from(grave);
    if fs::rename(path, &grave).is_err() {
        return; // already gone, or someone else is clearing it
    }
    if !is_stale(&grave, stale) {
        let _ = fs::hard_link(&grave, path);
    }
    let _ = fs::remove_file(&grave);
}

pub fn acquire(project: &Path) -> Result<Guard, String> {
    acquire_with(project, WAIT, STALE)
}

pub fn acquire_with(project: &Path, wait: Duration, stale: Duration) -> Result<Guard, String> {
    let path = lock_path(project);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Could not open the project's .fridae folder: {e}"))?;
    }
    let deadline = Instant::now() + wait;
    loop {
        match take(&path) {
            Ok(Some(mine)) => return Ok(Guard { path, mine }),
            Ok(None) => {
                // on Windows a lock file that is being deleted cannot be opened yet; it is waited for like a held one,
                // but a folder that refuses us with no lock file in it is not held by anyone
                if !path.exists() && Instant::now() > deadline {
                    return Err("Could not lock the project's studio run files: the .fridae folder cannot be written".into());
                }
                if is_stale(&path, stale) {
                    break_stale(&path, stale);
                    if Instant::now() <= deadline {
                        continue;
                    }
                }
                if Instant::now() > deadline {
                    return Err("Another Fridae process is updating this project's studio run files. Try again in a moment.".into());
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("Could not lock the project's studio run files: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> PathBuf {
        let d = crate::paths::test_dir(&format!("lock-{name}")).join("My Gäme");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Make a file look untouched for a long time.
    fn age(path: &Path, secs: u64) {
        let f = fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(secs)).unwrap();
    }

    /// The number of a process that has ended.
    fn gone_pid() -> u32 {
        let mut c = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" });
        if cfg!(windows) {
            c.args(["/C", "exit"]);
        }
        let mut child = crate::paths::Start::start(&mut c).unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    #[test]
    fn lock_is_exclusive_and_removed_on_drop() {
        let p = project("excl");
        let g = acquire(&p).unwrap();
        assert!(lock_path(&p).exists());
        assert!(acquire_with(&p, Duration::from_millis(100), STALE).is_err());
        drop(g);
        assert!(!lock_path(&p).exists());
        assert!(acquire(&p).is_ok());
    }

    #[test]
    fn a_lock_pending_deletion_is_retried() {
        use std::io::ErrorKind;
        assert!(is_held(ErrorKind::AlreadyExists));
        assert!(is_held(ErrorKind::PermissionDenied), "Windows: a lock file pending deletion");
        assert!(!is_held(ErrorKind::NotFound));
        assert!(!is_held(ErrorKind::Other));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_gives_up_after_the_wait() {
        use std::os::unix::fs::PermissionsExt;
        let p = project("denied");
        let dir = p.join(".fridae");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        let r = acquire_with(&p, Duration::from_millis(100), STALE);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        if r.is_ok() {
            return; // running as root: nothing is denied
        }
        assert!(r.err().unwrap().starts_with("Could not lock"), "denied with no lock file: not taken for a held lock forever");
    }

    #[test]
    fn a_lock_whose_holder_still_runs_is_never_taken_over_however_old() {
        let p = project("live");
        let held = acquire(&p).unwrap();
        age(&lock_path(&p), 120);
        assert!(acquire_with(&p, Duration::from_millis(150), Duration::from_millis(30)).is_err(), "its process is running");
        assert!(lock_path(&p).exists());
        drop(held);
        assert!(!lock_path(&p).exists());
    }

    #[test]
    fn a_lock_whose_holder_has_gone_or_that_names_nobody_is_taken_over() {
        let p = project("stale");
        fs::create_dir_all(lock_path(&p).parent().unwrap()).unwrap();
        fs::write(lock_path(&p), format!("{} abc", gone_pid())).unwrap();
        assert!(acquire_with(&p, Duration::from_millis(500), STALE).is_ok(), "its process has ended: at once");
        // an empty lock from an older Fridae is taken over once it is old
        fs::write(lock_path(&p), "").unwrap();
        assert!(acquire_with(&p, Duration::from_millis(100), Duration::from_secs(60)).is_err());
        age(&lock_path(&p), 120);
        assert!(acquire_with(&p, Duration::from_millis(500), Duration::from_secs(60)).is_ok());
    }

    #[test]
    fn letting_go_never_removes_a_lock_that_is_someone_elses_now() {
        let p = project("theirs");
        let g = acquire(&p).unwrap();
        // our lock was taken over meanwhile, and someone else holds it now
        fs::write(lock_path(&p), "1 someone-else").unwrap();
        drop(g);
        assert_eq!(fs::read_to_string(lock_path(&p)).unwrap(), "1 someone-else");
    }

    #[test]
    fn clearing_a_lock_that_turned_out_live_puts_it_back() {
        let p = project("back");
        let path = lock_path(&p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mine = take(&path).unwrap().unwrap();
        break_stale(&path, STALE);
        assert_eq!(read_head(&path).unwrap().trim(), mine, "the live lock is where it was");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "nothing is left beside it");
        free(&path, &mine);
        assert!(!path.exists());
    }
}
