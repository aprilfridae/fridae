//! A trash for a computer that has no program for one (a server): the freedesktop one in the user's home, so any file
//! manager there shows it. Nobody empties a server's trash, so what Fridae put in goes for good after a week. Which those
//! are is noted in `private_dir()/trash.json` with the .trashinfo as it was written: a folder that was put back, or
//! that somebody else threw away, is never touched.

use serde::{Deserialize, Serialize};

use crate::prelude::*;
use crate::store_util::from_json_lenient;

const FILE: &str = "trash.json";
pub const DAYS: u64 = 7;
const DAY: f64 = 86_400.0;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Entry {
    /// the trash it is in
    dir: String,
    name: String,
    /// its .trashinfo, word for word
    info: String,
    at: f64,
}
impl Entry {
    fn files(&self) -> PathBuf { Path::new(&self.dir).join("files").join(&self.name) }
    fn note(&self) -> PathBuf { Path::new(&self.dir).join("info").join(format!("{}.trashinfo", self.name)) }
    /// Whether it is still what Fridae put there.
    fn ours(&self) -> bool {
        let plain = Path::new(&self.name).file_name().is_some_and(|n| n == self.name.as_str());
        plain && !self.info.is_empty() && fs::read_to_string(self.note()).is_ok_and(|now| now == self.info)
    }
}

/// Held while the list is read and written, and what is on it is moved or deleted.
static LIST: Mutex<()> = Mutex::new(());
fn file() -> PathBuf { paths::private_dir().join(FILE) }
fn load() -> Vec<Entry> { read_json(file()).and_then(|v| v.as_array().map(|l| l.iter().filter_map(from_json_lenient).collect())).unwrap_or_default() }
fn save(list: &[Entry]) -> Result { crate::task_queue::write_private_json_700(&file(), &list) }

fn home_trash() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("trash");
    #[allow(unreachable_code)]
    env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| paths::home_dir().join(".local").join("share")).join("Trash")
}

/// A path as a .trashinfo has it: every byte but plain ones as %XX.
fn escaped(path: &Path) -> String {
    path.as_os_str().as_encoded_bytes().iter().map(|&b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn info_of(dir: &Path, now: f64) -> String {
    let when = crate::routines::epoch_to_local(now as i64).map(|t| format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)).unwrap_or_default();
    format!("[Trash Info]\nPath={}\nDeletionDate={when}\n", escaped(dir))
}

/// The folder goes to the trash: the user's own, or else one on the disk it is on. It is never deleted here: when neither
/// takes it (a full disk, a place that may not be written in) it stays, and the user is told why.
pub fn put(dir: &Path) -> Result {
    let _one = lock(&LIST);
    let now = paths::now_secs();
    let Err(why) = keep(dir, &home_trash(), now) else { return Ok(()) };
    #[cfg(unix)]
    if let Some(near) = near_trash(dir) && keep(dir, &near, now).is_ok() { return Ok(()); }
    Err(why)
}
/// The trash of the disk a folder is on, as other programs have it: `.Trash-<user>` at that disk's top.
#[cfg(unix)]
fn near_trash(dir: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(dir).ok()?;
    let top = dir.ancestors().skip(1).take_while(|p| fs::metadata(p).is_ok_and(|m| m.dev() == meta.dev())).last()?;
    Some(top.join(format!(".Trash-{}", fs::metadata(paths::home_dir()).ok()?.uid())))
}

fn keep(dir: &Path, trash: &Path, now: f64) -> Result {
    let own = dir.file_name().ok_or("It has no name.")?.to_string_lossy().into_owned();
    for part in ["files", "info"] { private_folder(&trash.join(part))?; }
    let info = info_of(dir, now);
    for n in 1..1000 {
        let e = Entry { dir: trash.shown(), name: if n == 1 { own.clone() } else { format!("{own} {n}") }, info: info.clone(), at: now };
        if fs::symlink_metadata(e.files()).is_ok() { continue; }
        // (making the note is what takes the name: nobody else can have it from then on)
        match fs::OpenOptions::new().write(true).create_new(true).open(e.note()) {
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why.to_string()),
            Ok(mut f) => {
                let mut list = load();
                list.push(e.clone());
                // noted first: what is in the trash and on no list would stay there for ever
                let went = f.write_all(info.as_bytes()).str_err().and_then(|()| save(&list)).and_then(|()| fs::rename(dir, e.files()).str_err());
                if went.is_err() {
                    let _ = fs::remove_file(e.note());
                    list.pop();
                    let _ = save(&list);
                }
                return went;
            }
        }
    }
    Err("There are too many of that name.".into())
}

fn private_folder(dir: &Path) -> Result {
    #[cfg(unix)]
    { use std::os::unix::fs::DirBuilderExt; fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).str_err() }
    #[cfg(not(unix))]
    fs::create_dir_all(dir).str_err()
}

/// Deleted, never through a link. Folders that may not be written in (Go's downloaded packages) are opened up first.
pub fn for_good(dir: &Path) -> Result {
    let gone = |d: &Path| fs::symlink_metadata(d).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    let Ok(meta) = fs::symlink_metadata(dir) else { return if gone(dir) { Ok(()) } else { Err("It could not be read.".into()) } };
    if !meta.is_dir() { return fs::remove_file(dir).str_err(); }
    let first = fs::remove_dir_all(dir);
    if first.is_ok() || gone(dir) { return Ok(()); }
    #[cfg(unix)]
    open_up(dir);
    match fs::remove_dir_all(dir) {
        Err(e) if !gone(dir) => {
            // (a folder another disk is mounted on stays, empty)
            if fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none()) { Ok(()) } else { Err(e.to_string()) }
        }
        _ => Ok(()),
    }
}
#[cfg(unix)]
fn open_up(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    for e in fs::read_dir(dir).into_iter().flatten().flatten() { if e.file_type().is_ok_and(|t| t.is_dir()) { open_up(&e.path()); } }
}

/// What Fridae threw away a week ago goes for good.
fn empty(now: f64) {
    let _one = lock(&LIST);
    let was = load();
    let left: Vec<Entry> = was.iter().filter(|e| {
        // (put back, or the trash was emptied: no longer Fridae's to look after)
        if !e.ours() { return false; }
        if now - e.at < DAYS as f64 * DAY { return true; }
        if let Err(why) = for_good(&e.files()) { eprintln!("[trash] {} stays: {why}", e.name); return true; }
        let _ = fs::remove_file(e.note());
        false
    }).cloned().collect();
    if left != was && let Err(e) = save(&left) { eprintln!("[trash] could not save: {e}"); }
}

pub fn start_up() { thread::spawn(|| loop { empty(paths::now_secs()); sleep(secs(DAY as u64)); }); }

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = paths::test_dir("thrown-away").join(name);
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(d.join("src/a.txt"), "a").unwrap();
        d
    }
    fn mine(name: &str) -> Vec<Entry> { load().into_iter().filter(|e| e.name.starts_with(name)).collect() }

    // (Windows has a bin of its own, and other paths)
    #[cfg(unix)]
    #[test]
    fn a_folder_goes_to_the_trash_and_after_a_week_for_good() {
        let (a, b) = (folder("Süß & co"), paths::now_secs());
        assert_eq!(put(&a), Ok(()));
        let e = mine("Süß & co").remove(0);
        assert!(!a.exists() && e.files().join("src/a.txt").is_file());
        let info = fs::read_to_string(e.note()).unwrap();
        assert!(info.starts_with("[Trash Info]\nPath=/") && info.contains("/S%C3%BC%C3%9F%20%26%20co\nDeletionDate=2"), "{info}");
        // the same name again gets a place of its own
        assert_eq!(put(&folder("Süß & co")), Ok(()));
        assert_eq!(mine("Süß & co").iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Süß & co", "Süß & co 2"]);
        empty(b + 6.0 * DAY);
        assert!(e.files().is_dir(), "a week is a week");
        empty(b + 8.0 * DAY);
        assert!(!e.files().exists() && !e.note().exists() && mine("Süß & co").is_empty());
    }

    #[test]
    fn what_was_put_back_or_is_somebody_elses_stays() {
        let now = paths::now_secs();
        assert_eq!(put(&folder("Back")), Ok(()));
        assert_eq!(put(&folder("Theirs")), Ok(()));
        let (back, theirs) = (mine("Back").remove(0), mine("Theirs").remove(0));
        // put back by a file manager, and another folder of that name thrown away by the user since
        fs::remove_file(back.note()).unwrap();
        fs::write(theirs.note(), "[Trash Info]\nPath=/home/me/Theirs\nDeletionDate=2026-01-01T00:00:00\n").unwrap();
        empty(now + 30.0 * DAY);
        assert!(back.files().is_dir() && theirs.files().is_dir() && mine("Back").is_empty() && mine("Theirs").is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn what_no_trash_takes_stays_and_a_link_is_not_followed() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (d, other) = (folder("Locked"), folder("Other"));
        symlink(&other, d.join("link")).unwrap();
        fs::set_permissions(d.join("src"), fs::Permissions::from_mode(0o500)).unwrap();
        assert!(keep(&d, Path::new("/proc/nowhere"), 0.0).is_err() && d.exists(), "it is never deleted because no trash takes it");
        let near = near_trash(&d).unwrap();
        assert!(near.file_name().unwrap().to_string_lossy().starts_with(".Trash-") && !d.starts_with(near.parent().unwrap().join("x")));
        for_good(&d).unwrap();
        assert!(!d.exists() && other.join("src/a.txt").is_file());
        for_good(&d).unwrap();
    }
}
