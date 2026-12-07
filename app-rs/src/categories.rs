//! Knowledge's folders, as rbxcategories.py keeps them: one tree `<home>/Knowledge/` whose top folders are the
//! categories (Roblox, UI and UX, Coding workflow, ...) and whose second level is the sections (a category's numbered
//! folders, its `Skills/`, and Roblox's `Games/<Game>/`). The folders are the truth: a note's category is its top
//! folder, its section the folder below.
//!
//! A Roblox game's own notes (its lessons and house rules) live in `Knowledge/Roblox/Games/<Game>/`, seen only by that
//! game's chats; any other project keeps `<project>/.fridae/notes`. Which folder belongs to which game is kept in one
//! place, `Knowledge/.fridae-vault/games.json` ({path key: folder}), so a renamed project keeps its folder; the Python
//! side reads and writes the same file the same way.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub const ROBLOX: &str = "Roblox";
pub const GAMES: &str = "Games";
pub const SKILLS: &str = "Skills";
/// Knowledge's hidden record: what came from the app (shipped.json), the vault's base record, the games file.
pub const STATE: &str = ".fridae-vault";
pub const RULES_FILE: &str = "House rules.md";
const NAME_MAX: usize = 60;

/// `<home>/Knowledge`.
pub fn knowledge(home: &Path) -> PathBuf {
    home.join("Knowledge")
}

/// Whether the move into Knowledge has happened (rbxsort writes its record then); before it the old folders are read.
pub fn made(home: &Path) -> bool {
    knowledge(home).join(STATE).join("sorted.json").is_file()
}

/// A project's path as the games file keys it (projects.rs `same`: / and \ alike, no trailing one, any case).
pub fn path_key(project: &str) -> String {
    project.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// The invisible characters a folder name never keeps (they hide or reverse what is shown); the joiners stay, so an
/// emoji made of several keeps its shape. rbxcategories.FORMAT_DROP is the same list.
const FORMAT_DROP: &str = "\u{ad}\u{200b}\u{200e}\u{200f}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}\u{feff}";

/// A game's name made safe for a folder on every system, as rbxcategories.safe_name: no separators, controls,
/// hidden characters of `FORMAT_DROP` or characters Windows refuses, no leading dot, _ or space (hidden everywhere),
/// no trailing dot or space, at most `NAME_MAX` characters (without its NFC step: a name the Python side made is read
/// from the games file, never made again here).
pub fn safe_name(name: &str) -> String {
    let t: String = name.chars().map(|c| if c.is_control() || FORMAT_DROP.contains(c) || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut t = t.trim_start_matches(|c: char| c.is_whitespace() || c == '.' || c == '_').trim_end_matches(|c: char| c.is_whitespace() || c == '.').to_string();
    if t.chars().count() > NAME_MAX {
        let cut: String = t.chars().take(NAME_MAX).collect();
        let word = cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or("").trim_matches(|c| c == ' ' || c == '.').to_string();
        t = if word.is_empty() { cut.trim_matches(|c| c == ' ' || c == '.').to_string() } else { word };
    }
    let stem = t.split('.').next().unwrap_or("").trim().to_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
        || ((stem.starts_with("com") || stem.starts_with("lpt")) && stem.chars().count() == 4 && stem.chars().last().is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    if device {
        t = format!("Folder {t}");
    }
    t
}

fn games_file(know: &Path) -> PathBuf {
    know.join(STATE).join("games.json")
}

#[cfg(test)]
fn games(know: &Path) -> Map<String, Value> {
    read_games(know).unwrap_or_default()
}

/// The games file read once: its links (none when there is no file yet), or None when it is there but cannot be
/// read as one (then it is never written over: that would lose every game's link).
fn read_json_map(path: &Path, key: Option<&str>) -> Option<Map<String, Value>> {
    let v = serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok()?;
    match key {
        Some(k) => v.get(k).and_then(Value::as_object).cloned(),
        None => v.as_object().cloned(),
    }
}

fn read_games(know: &Path) -> Option<Map<String, Value>> {
    match std::fs::read_to_string(games_file(know)) {
        Ok(s) => serde_json::from_str::<Value>(&s).ok().and_then(|v| v.as_object().cloned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Map::new()),
        Err(_) => None,
    }
}

/// The games file's lock across processes (`games.json.lock`, taken the way every lock of the app is, `fridae_lock`,
/// as `rbxpaths.wait_lock` takes it in Python), held while the file is read, changed and written. None when it
/// could not be had in a few seconds.
struct GamesLock(PathBuf, String);

impl GamesLock {
    fn take(know: &Path) -> Option<GamesLock> {
        GamesLock::take_within(know, crate::fridae_lock::WAIT)
    }

    fn take_within(know: &Path, wait: std::time::Duration) -> Option<GamesLock> {
        let lock = games_file(know).with_extension("json.lock");
        std::fs::create_dir_all(lock.parent()?).ok()?;
        let until = std::time::Instant::now() + wait;
        loop {
            if let Ok(Some(mine)) = crate::fridae_lock::take(&lock) {
                return Some(GamesLock(lock, mine));
            }
            // a stale lock just cleared is tried for again at once; one that could not be cleared (another waiter is
            // clearing it, or it cannot be removed) is waited for like a held one, never spun on
            let cleared = crate::fridae_lock::is_stale(&lock, crate::fridae_lock::STALE) && crate::fridae_lock::break_stale(&lock, crate::fridae_lock::STALE);
            if std::time::Instant::now() > until {
                return None;
            }
            if !cleared {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

impl Drop for GamesLock {
    fn drop(&mut self) {
        crate::fridae_lock::free(&self.0, &self.1);
    }
}

/// The folder under Knowledge/Roblox/Games a game's notes have: the one linked to its path, else its name made safe
/// (with the project folder's name added when another game has it, then a number), linked from now on.
pub fn game_folder(know: &Path, project: &str, name: &str) -> String {
    // one change of the games file at a time in this app and across processes (the Python side's too); read once, so
    // what is written is what was read, and one that cannot be read is never written over (it would lose every
    // game's link). The file's lock is waited for first, with this app's lock not yet held, so a wait for it never
    // holds up the app's other callers; only then is this app's lock taken, which is never held across a wait
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let key = path_key(project);
    let held = GamesLock::take(know);
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let read = read_games(know);
    let readable = held.is_some() && read.is_some();
    let mut have = read.unwrap_or_default();
    if let Some(f) = have.get(&key).and_then(Value::as_str).filter(|f| !f.is_empty() && safe_name(f) == *f) {
        return f.to_string();
    }
    let taken: HashSet<String> = have.iter().filter(|(k, _)| **k != key).filter_map(|(_, v)| v.as_str().map(str::to_lowercase)).collect();
    let want = Some(safe_name(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Game".to_string());
    let mut folder = want.clone();
    if taken.contains(&folder.to_lowercase()) {
        let base = project.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("");
        folder = Some(safe_name(&format!("{want} ({base})"))).filter(|n| !n.is_empty()).unwrap_or_else(|| want.clone());
    }
    let mut n = 2;
    while taken.contains(&folder.to_lowercase()) {
        folder = format!("{want} {n}");
        n += 1;
    }
    have.insert(key, Value::String(folder.clone()));
    let file = games_file(know);
    if readable && std::fs::create_dir_all(file.parent().unwrap_or(know)).is_ok() {
        // a temporary file of this write's own, so the Python side's never meets it
        let tmp = file.with_extension(format!("json.{}.tmp", crate::paths::random_hex(1)));
        if std::fs::write(&tmp, serde_json::to_string_pretty(&Value::Object(have)).unwrap_or_default()).is_ok() && std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    folder
}

/// A Roblox game's notes folder: `Knowledge/Roblox/Games/<Game>`.
pub fn game_dir(home: &Path, project: &str, name: &str) -> PathBuf {
    let know = knowledge(home);
    let folder = game_folder(&know, project, name);
    know.join(ROBLOX).join(GAMES).join(folder)
}

/// A project's own notes folder: a Roblox game's in Knowledge (`game_dir`) once the move into Knowledge has happened
/// (`made`); before it, and for any other project, `.fridae/notes` (rbxnotes.game_notes answers the same).
pub fn project_notes(home: &Path, project: &str, roblox: bool, name: &str) -> PathBuf {
    if roblox && made(home) {
        game_dir(home, project, name)
    } else {
        Path::new(project).join(".fridae").join("notes")
    }
}

/// The folder notes for everything live in: Knowledge, or the old `<home>/notes` while the move has not happened
/// and that folder is there (rbxnotes.home_notes answers the same).
pub fn all_notes(home: &Path) -> PathBuf {
    let old = home.join("notes");
    if !made(home) && old.is_dir() {
        return old;
    }
    knowledge(home)
}

/// (the Knowledge paths copied from the app, the paths the vault gave), with /: a note in neither is the user's own.
pub fn provenance(know: &Path) -> (HashSet<String>, HashSet<String>) {
    let files = |name: &str| read_json_map(&know.join(STATE).join(name), Some("files")).map(|m| m.keys().cloned().collect()).unwrap_or_default();
    (files("shipped.json"), files("base.json"))
}

/// The user's own Markdown notes in a Knowledge-shaped folder, every depth (at most `DEPTH` folders down): not under
/// a dot- or _-folder, not in a category's Skills or Roblox/Games, not the top House rules.md, never through a link,
/// and not copied from the app or given by the vault (`provenance`). Paths relative to the folder, with /.
pub fn yours(know: &Path) -> Vec<String> {
    const DEPTH: usize = 6;
    let (ship, vault) = provenance(know);
    let mut out = Vec::new();
    let mut stack = vec![(know.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, rel, depth)) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if name.starts_with('.') || ft.is_symlink() {
                continue;
            }
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                let parts: Vec<&str> = path.split('/').collect();
                let skip = name.starts_with('_') || (parts.len() == 2 && parts[1] == SKILLS) || (parts.len() == 1 && parts[0] == SKILLS)
                    || (parts.len() == 2 && parts[0] == ROBLOX && parts[1] == GAMES);
                if !skip && depth < DEPTH {
                    stack.push((e.path(), path, depth + 1));
                }
            } else if name.to_lowercase().ends_with(".md") && path != RULES_FILE && !ship.contains(&path) && !vault.contains(&path) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// What the move into Knowledge could not move and left where it was (`sorted.json` `left`): `[{path, reason, at}]`,
/// for Settings to list until a later start moves it.
pub fn left(home: &Path) -> Vec<Value> {
    let Some(map) = read_json_map(&knowledge(home).join(STATE).join("sorted.json"), Some("left")) else { return Vec::new() };
    let mut out: Vec<Value> = map.iter().map(|(p, v)| serde_json::json!({"path": p, "reason": v.get("reason").cloned().unwrap_or(Value::Null), "at": v.get("at").cloned().unwrap_or(Value::Null)})).collect();
    out.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    out
}

/// The house rules in a folder: the bullets of its House rules.md.
pub fn rules_count(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join(RULES_FILE))
        .map(|t| t.lines().filter(|l| l.trim_start().starts_with("- ") || l.trim_start().starts_with("* ")).count())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = crate::paths::test_dir(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_stale_games_lock_that_cannot_be_cleared_is_waited_for_until_the_deadline_without_spinning() {
        let know = tmp("games-stuck-lock");
        let lock = games_file(&know).with_extension("json.lock");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        // a lock naming no process, long untouched: stale
        std::fs::write(&lock, "").unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&lock).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(120)).unwrap();
        // but another waiter is clearing it right now (its side file is fresh), so this one can never clear it
        std::fs::write(lock.with_extension("lock.breaking"), "").unwrap();
        crate::fridae_lock::TRIES.with(|t| t.set(0));
        let t = std::time::Instant::now();
        assert!(GamesLock::take_within(&know, std::time::Duration::from_millis(300)).is_none());
        let (took, tries) = (t.elapsed(), crate::fridae_lock::TRIES.with(|t| t.get()));
        assert!(took >= std::time::Duration::from_millis(300) && took < std::time::Duration::from_secs(3), "ends at its deadline: {took:?}");
        assert!(tries <= 30, "it waits between tries, never spins: {tries} tries");
    }

    #[test]
    fn path_keys_match_projects_same() {
        assert_eq!(path_key("C:/Games/Obby/"), "c:\\games\\obby");
        assert_eq!(path_key("C:\\Games\\Obby"), path_key("c:/games/obby"));
        assert_eq!(path_key("/Users/a/My Obby"), "\\users\\a\\my obby");
    }

    #[test]
    fn a_games_file_that_cannot_be_read_is_never_written_over() {
        let know = tmp("games-unreadable");
        std::fs::create_dir_all(know.join(STATE)).unwrap();
        std::fs::write(games_file(&know), "{\"c:\\\\a\": \"Obby\", broken").unwrap();
        assert_eq!(game_folder(&know, "C:/b", "Tycoon"), "Tycoon");
        assert!(std::fs::read_to_string(games_file(&know)).unwrap().contains("broken"), "left for the user to mend, not emptied");
        std::fs::remove_file(games_file(&know)).unwrap();
        assert_eq!(game_folder(&know, "C:/b", "Tycoon"), "Tycoon");
        assert!(games(&know).contains_key(&path_key("C:/b")), "a missing file is made");
        assert!(std::fs::read_dir(know.join(STATE)).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
    }

    #[test]
    fn the_games_file_is_changed_only_under_its_lock() {
        let know = tmp("games-locked");
        std::fs::create_dir_all(know.join(STATE)).unwrap();
        // another process (this one, still running) holds the lock: nothing is written meanwhile
        let lock = games_file(&know).with_extension("json.lock");
        let mine = crate::fridae_lock::take(&lock).unwrap().unwrap();
        let began = std::time::Instant::now();
        assert_eq!(game_folder(&know, "C:/b", "Tycoon"), "Tycoon");
        assert!(began.elapsed() >= crate::fridae_lock::WAIT && !games_file(&know).exists(), "waited for it, then left the file alone");
        crate::fridae_lock::free(&lock, &mine);
        assert_eq!(game_folder(&know, "C:/b", "Tycoon"), "Tycoon");
        assert!(games(&know).contains_key(&path_key("C:/b")) && !lock.exists(), "written once it was free, and let go");
    }

    #[test]
    fn safe_names_drop_what_systems_refuse() {
        assert_eq!(safe_name("  Obby: Rush / 2 "), "Obby Rush 2");
        assert_eq!(safe_name("..hidden."), "hidden");
        assert_eq!(safe_name("con"), "Folder con");
        assert_eq!(safe_name("COM1.txt"), "Folder COM1.txt");
        assert_eq!(safe_name(&"word ".repeat(30)).chars().count() <= NAME_MAX, true);
    }

    /// The same cases as tests/test_categories.py SafeNameParityTests: both sides name a game's folder alike.
    #[test]
    fn safe_names_match_the_python_side() {
        for (given, want) in [
            ("_tools", "tools"),
            ("__._Hidden", "Hidden"),
            ("._ x _", "x _"),
            ("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} Obby", "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} Obby"),
            ("Ob\u{200B}by", "Ob by"),
            ("\u{202E}Evil", "Evil"),
            ("Tab\there", "Tab here"),
            ("Obby. . ", "Obby"),
            ("\u{3000}_Wide", "Wide"),
        ] {
            assert_eq!(safe_name(given), want, "{given:?}");
        }
    }

    #[test]
    fn a_game_keeps_its_folder_and_two_games_of_one_name_get_two() {
        let k = tmp("cat-games");
        assert_eq!(game_folder(&k, "/p/obby-one", "Obby Rush"), "Obby Rush");
        assert_eq!(game_folder(&k, "/p/obby-two", "Obby Rush"), "Obby Rush (obby-two)");
        // renamed in the project list: the folder stays the one linked to its path (any slash, any case)
        assert_eq!(game_folder(&k, "/P/Obby-One/", "Castle Clash"), "Obby Rush");
        // a Windows path
        assert_eq!(game_folder(&k, "C:\\Games\\Tower", "Tower: Defense"), "Tower Defense");
        assert_eq!(game_folder(&k, "c:/games/tower", "x"), "Tower Defense");
        let file: Value = serde_json::from_str(&std::fs::read_to_string(k.join(STATE).join("games.json")).unwrap()).unwrap();
        assert_eq!(file["c:\\games\\tower"], "Tower Defense");
        assert_eq!(game_dir(k.parent().unwrap(), "/x/y", "").file_name().unwrap(), "Game");
    }

    #[test]
    fn only_roblox_projects_keep_notes_in_knowledge_once_moved() {
        let home = tmp("cat-project-notes");
        assert_eq!(project_notes(&home, "/p/site", false, "Site"), Path::new("/p/site").join(".fridae").join("notes"));
        assert_eq!(project_notes(&home, "/p/obby", true, "Obby"), Path::new("/p/obby").join(".fridae").join("notes"), "before the move");
        std::fs::create_dir_all(home.join("Knowledge").join(STATE)).unwrap();
        std::fs::write(home.join("Knowledge").join(STATE).join("sorted.json"), "{}").unwrap();
        assert_eq!(project_notes(&home, "/p/site", false, "Site"), Path::new("/p/site").join(".fridae").join("notes"));
        assert_eq!(project_notes(&home, "/p/obby", true, "Obby"), home.join("Knowledge").join("Roblox").join("Games").join("Obby"));
    }

    #[test]
    fn the_users_notes_are_counted_at_every_depth_without_shipped_ones() {
        let k = tmp("cat-yours");
        let w = |p: &str| {
            let f = k.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        };
        for p in ["House rules.md", "Roblox/02 Luau Scripting/Shipped.md", "Roblox/02 Luau Scripting/Mine.md", "Roblox/Skills/a/SKILL.md",
                  "Roblox/Games/Obby/Lesson.md", "UI and UX/Motion.md", "Writing/Drafts/Deep/Voice.md", ".trash/Old.md", "Roblox/_tools/x.md",
                  "Skills/old/SKILL.md", "From vault.md"] {
            w(p);
        }
        w(".fridae-vault/shipped.json");
        std::fs::write(k.join(STATE).join("shipped.json"), r#"{"files": {"Roblox/02 Luau Scripting/Shipped.md": "h"}}"#).unwrap();
        std::fs::write(k.join(STATE).join("base.json"), r#"{"files": {"From vault.md": "h"}}"#).unwrap();
        assert_eq!(yours(&k), ["Roblox/02 Luau Scripting/Mine.md", "UI and UX/Motion.md", "Writing/Drafts/Deep/Voice.md"]);
    }

    #[test]
    fn what_the_move_left_is_listed() {
        let home = tmp("cat-left");
        assert!(left(&home).is_empty());
        std::fs::create_dir_all(home.join("Knowledge").join(STATE)).unwrap();
        std::fs::write(home.join("Knowledge").join(STATE).join("sorted.json"),
            r#"{"left": {"/h/notes/b.md": {"reason": "Permission denied", "at": "t"}, "/h/skills/a": {"reason": "x"}}}"#).unwrap();
        let l = left(&home);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0]["path"], "/h/notes/b.md");
        assert_eq!(l[0]["reason"], "Permission denied");
        assert_eq!(l[1]["path"], "/h/skills/a");
    }

    #[test]
    fn the_old_notes_folder_is_read_until_the_move() {
        let home = tmp("cat-all-notes");
        assert_eq!(all_notes(&home), home.join("Knowledge"), "nothing there: Knowledge");
        std::fs::create_dir_all(home.join("notes")).unwrap();
        assert_eq!(all_notes(&home), home.join("notes"));
        std::fs::create_dir_all(home.join("Knowledge")).unwrap();
        std::fs::write(home.join("Knowledge").join(RULES_FILE), "- x\n").unwrap();
        assert_eq!(all_notes(&home), home.join("notes"), "Knowledge's own House rules do not count as the move");
        std::fs::create_dir_all(home.join("Knowledge").join(STATE)).unwrap();
        std::fs::write(home.join("Knowledge").join(STATE).join("sorted.json"), "{}").unwrap();
        assert_eq!(all_notes(&home), home.join("Knowledge"));
    }
}
