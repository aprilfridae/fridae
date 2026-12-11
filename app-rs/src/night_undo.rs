//! "Undo the night": puts an overnight run's project files back to the git checkpoint taken when the night began, and
//! Roblox Studio's scripts back by time through the Fridae plugin (saving the scripts as they are to disk first).

use crate::{paths::{self, Start}, plugin, projects};
use serde_json::Value;
use std::{fs, path::{Path, PathBuf}};

const MISSING_COMMIT: &str = "The checkpoint's commit is not in the project's git history any more, so nothing was undone.";
pub const STUDIO_RESTARTED: &str = "Roblox Studio was restarted since that checkpoint, so its scripts cannot be put back";
const STUDIO_PINS_FULL: &str = "Roblox Studio keeps copies of the scripts from its newest 24 checkpoints only, and this one is older, so its scripts cannot be put back";
const OLD_PLUGIN: &str = "Studio's Fridae plugin is an older copy that cannot hand over the scripts to save them before the undo, so Studio was left as it is. Update the plugin in Setup and restart Studio";
const GITIGNORE_LINES: [&str; 4] = ["review/*/", "review-archive/", ".lock", "before-undo/"];

/// A checkpoint to restore, along with report phrasing.
pub struct Checkpoint<'a> {
    pub at: f64,
    pub studio: bool,
    pub project: Option<&'a str>,
    pub commit: Option<&'a str>,
    pub began: &'a str,
    pub undoing: Option<&'a projects::Undoing<'a>>,
    pub skip_studio: Option<&'a str>,
    pub exact: bool,
}

pub struct PutBack {
    pub studio_ok: bool,
    pub studio_done: bool,
    pub project_ok: bool,
    pub refused: Option<String>,
    pub lines: Vec<String>,
}

/// Studio plugin interface used by `put_back` (mockable in tests).
pub trait StudioLink {
    fn connected(&self) -> bool;
    fn current(&self) -> bool;
    fn has_pin(&self, at: f64) -> Result<Value, String>;
    fn save_scripts(&self, folder: &Path) -> Result<(), String>;
    fn revert(&self, at: f64, exact: bool) -> Value;
}

/// Live Roblox Studio implementation via the Fridae plugin.
pub struct Live;

impl StudioLink for Live {
    fn connected(&self) -> bool { plugin::connected() }
    fn current(&self) -> bool { plugin::running_current() }
    fn has_pin(&self, at: f64) -> Result<Value, String> { plugin::has_pin(at) }
    fn revert(&self, at: f64, exact: bool) -> Value { plugin::revert_within(at, 600, exact) }
    fn save_scripts(&self, folder: &Path) -> Result<(), String> {
        let data = plugin::sources()?;
        let file = paths::work("tmp").join(format!("before-undo-{}.json", paths::random_hex(1)));
        fs::create_dir_all(file.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
        fs::write(&file, serde_json::to_vec(&data).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let out = paths::cli(&["project", "save_scripts", "--from", &file.display().to_string(), "--out", &folder.display().to_string()]).run_output();
        let _ = fs::remove_file(&file);
        match out {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => {
                let said = String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).trim().to_string();
                Err(if said.is_empty() { "the script export failed".into() } else { said })
            }
            Err(e) => Err(format!("the script export could not start: {e}")),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum StudioOutcome { Restored, NothingChanged, NoSnapshot, Failed }

pub(crate) fn studio_outcome(r: &Value) -> StudioOutcome {
    if r["no_snapshot"] == true { StudioOutcome::NoSnapshot }
    else if r["ok"] != true || r["blocked"].is_string() { StudioOutcome::Failed }
    else if r["undone"].as_u64().unwrap_or(0) == 0 && r["scripts"].as_u64().unwrap_or(0) == 0 { StudioOutcome::NothingChanged }
    else { StudioOutcome::Restored }
}

fn pin_check(at: f64, link: &dyn StudioLink) -> Result<(), String> {
    match link.has_pin(at) {
        Ok(a) => pin_missing(at, &a).map_or(Ok(()), |why| Err(why.into())),
        Err(e) => Err(format!("Studio could not say whether it still has the scripts from then ({e}), so nothing was undone")),
    }
}

pub(crate) fn pin_missing(at: f64, answer: &Value) -> Option<&'static str> {
    if answer["pinned"] == true { None }
    else if answer["full"] == true && answer["oldest"].as_f64().is_some_and(|o| at < o) { Some(STUDIO_PINS_FULL) }
    else { Some(STUDIO_RESTARTED) }
}

fn before_undo_folder(project: Option<&str>, stamp: &str) -> PathBuf {
    let base = project.map_or_else(|| paths::work("before-undo"), |p| Path::new(p).join(".fridae").join("before-undo"));
    let (mut dest, mut n) = (base.join(stamp), 1);
    while dest.exists() { n += 1; dest = base.join(format!("{stamp}-{n}")); }
    dest
}

fn shown(folder: &Path, project: Option<&str>) -> String {
    project.and_then(|p| folder.strip_prefix(p).ok()).map_or_else(|| folder.display().to_string(), |r| r.display().to_string().replace('\\', "/"))
}

fn refused(why: String) -> PutBack {
    PutBack { studio_ok: false, studio_done: false, project_ok: false, refused: Some(why.clone()), lines: vec![why] }
}

/// Restore Studio scripts and project files to a checkpoint, backing up current Studio scripts first.
pub fn put_back(cp: &Checkpoint, link: &dyn StudioLink) -> PutBack {
    let mut out = PutBack { studio_ok: true, studio_done: false, project_ok: true, refused: None, lines: Vec::new() };
    if let (Some(p), Some(c)) = (cp.project, cp.commit) && !projects::commit_exists(p, c) {
        out.project_ok = false;
        out.lines.push(format!("Project: {MISSING_COMMIT} Studio was left as it is too."));
        return out;
    }
    if let Some(line) = cp.skip_studio {
        out.lines.push(line.into());
    } else if cp.at > 0.0 && (cp.studio || !cp.exact) && link.connected() {
        if !link.current() { return refused(OLD_PLUGIN.into()); }
        if cp.exact && let Err(why) = pin_check(cp.at, link) { return refused(why); }
        if let Some(p) = cp.project { ensure_gitignore(Path::new(p)); }
        let folder = before_undo_folder(cp.project, &paths::stamp());
        let where_ = shown(&folder, cp.project);
        if let Err(e) = link.save_scripts(&folder) {
            let _ = fs::remove_dir_all(&folder);
            return refused(format!("The scripts in Studio could not be saved to {where_} before the undo ({e}), so nothing was undone"));
        }
        let r = link.revert(cp.at, cp.exact);
        match studio_outcome(&r) {
            StudioOutcome::NoSnapshot => { let _ = fs::remove_dir_all(&folder); return refused(STUDIO_RESTARTED.into()); }
            StudioOutcome::Failed => { out.studio_ok = false; out.lines.push(format!("Studio: {}", r["text"].as_str().unwrap_or("it did not answer."))); }
            StudioOutcome::NothingChanged if cp.exact => out.lines.push("Studio: nothing there had changed since then.".into()),
            StudioOutcome::NothingChanged | StudioOutcome::Restored => out.lines.push(format!("Studio: {}", r["text"].as_str().unwrap_or(""))),
        }
        out.studio_done = out.studio_ok;
        out.lines.push(format!("Studio: Your scripts as they were are saved in {where_}."));
    } else if cp.studio {
        out.studio_ok = false;
        out.lines.push("Studio: not connected. Open the same place in Studio (without restarting it if you can, since a restart clears its undo history), then try again.".into());
    } else {
        out.lines.push(format!("Studio: it was not connected when {}, so there is no copy of its scripts from then; it was left as it is.", cp.began));
    }
    match (cp.project, cp.commit) {
        (Some(p), Some(c)) => match cp.undoing.map_or_else(|| projects::restore_to(p, c), |w| projects::restore_with(p, c, w)) {
            Ok(t) => out.lines.push(format!("Project: {t}")),
            Err(e) => { out.project_ok = false; out.lines.push(format!("Project: {e}")); }
        },
        (Some(_), None) => out.lines.push("Project: its folder has no git repository, so its files could not be checkpointed and were left as they are.".into()),
        _ => {}
    }
    out
}

pub(crate) fn ensure_gitignore(project: &Path) {
    let file = project.join(".fridae").join(".gitignore");
    let have = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return,
    };
    let lines: Vec<_> = have.lines().map(str::trim).collect();
    let missing: Vec<_> = GITIGNORE_LINES.iter().copied().filter(|l| !lines.contains(l)).collect();
    if missing.is_empty() || fs::create_dir_all(project.join(".fridae")).is_err() { return; }
    let mut text = have;
    if !text.is_empty() && !text.ends_with('\n') { text.push('\n'); }
    for l in missing { text.push_str(l); text.push('\n'); }
    let _ = crate::promo::write_atomic(&file, text.as_bytes());
}

/// Snapshot metadata recorded when a checkpoint is taken.

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn git(dir: &Path, args: &[&str]) -> (bool, String) {
        let o = std::process::Command::new("git").args(args).current_dir(dir).run_output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string())
    }

    /// A git project with a space and "é" in its path: a.txt v1 at the first checkpoint, then a second commit, an
    /// uncommitted edit and an untracked file.
    fn git_project(name: &str) -> (PathBuf, String) {
        let d = crate::paths::test_dir(&format!("night-undo-{name}")).join("My Gäme é");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        assert!(git(&d, &["init", "-q"]).0);
        fs::write(d.join("a.txt"), "v1").unwrap();
        ensure_gitignore(&d);
        let first = projects::checkpoint(&d.display().to_string(), "first").unwrap();
        fs::write(d.join("a.txt"), "v2").unwrap();
        fs::write(d.join("new.txt"), "added later").unwrap();
        projects::checkpoint(&d.display().to_string(), "second").unwrap();
        fs::write(d.join("a.txt"), "v3 uncommitted").unwrap();
        (d, first)
    }

    struct Fake {
        connected: bool,
        current: bool,
        pin: Result<serde_json::Value, String>,
        save: Result<(), String>,
        revert: serde_json::Value,
        calls: std::cell::RefCell<Vec<String>>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                connected: true,
                current: true,
                pin: Ok(json!({"pinned": true})),
                save: Ok(()),
                revert: json!({"ok": true, "undone": 3, "scripts": 2, "text": "Undid 3 step(s) in Studio."}),
                calls: Default::default(),
            }
        }
        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl StudioLink for Fake {
        fn connected(&self) -> bool {
            self.connected
        }
        fn current(&self) -> bool {
            self.current
        }
        fn has_pin(&self, _at: f64) -> Result<serde_json::Value, String> {
            self.calls.borrow_mut().push("has_pin".into());
            self.pin.clone()
        }
        fn save_scripts(&self, folder: &Path) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("save {}", folder.display()));
            fs::create_dir_all(folder.join("ServerScriptService")).unwrap();
            fs::write(folder.join("ServerScriptService").join("Shop.server.luau"), "print('now')").unwrap();
            self.save.clone()
        }
        fn revert(&self, _at: f64, exact: bool) -> serde_json::Value {
            // the scripts are already on disk when Studio is asked to put them back
            let saved = self.calls.borrow().iter().any(|c| c.starts_with("save ") && Path::new(&c[5..]).join("ServerScriptService").join("Shop.server.luau").is_file());
            self.calls.borrow_mut().push(if exact { format!("revert saved={saved}") } else { format!("revert by time saved={saved}") });
            self.revert.clone()
        }
    }

    #[test]
    fn studio_answer_tells_restored_nothing_changed_and_no_snapshot_apart() {
        assert_eq!(studio_outcome(&json!({"ok": true, "undone": 2, "scripts": 0})), StudioOutcome::Restored);
        assert_eq!(studio_outcome(&json!({"ok": true, "undone": 0, "scripts": 1})), StudioOutcome::Restored);
        assert_eq!(studio_outcome(&json!({"ok": true, "undone": 0, "scripts": 0})), StudioOutcome::NothingChanged);
        assert_eq!(studio_outcome(&json!({"ok": true, "undone": 0, "scripts": 0, "no_snapshot": true})), StudioOutcome::NoSnapshot);
        assert_eq!(studio_outcome(&json!({"ok": true, "undone": 1, "blocked": "Move"})), StudioOutcome::Failed);
        assert_eq!(studio_outcome(&json!({"ok": false, "text": "Studio did not answer in time."})), StudioOutcome::Failed);
        assert_eq!(pin_missing(5.0, &json!({"pinned": true})), None);
        assert_eq!(pin_missing(5.0, &json!({"pinned": false, "full": false})), Some(STUDIO_RESTARTED));
        assert_eq!(pin_missing(5.0, &json!({"pinned": false, "full": true, "oldest": 9.0})), Some(STUDIO_PINS_FULL));
        assert_eq!(pin_missing(10.0, &json!({"pinned": false, "full": true, "oldest": 9.0})), Some(STUDIO_RESTARTED));
    }

    #[test]
    fn night_undo_reverts_by_time_even_when_studio_was_closed_at_the_start() {
        let (d, first) = git_project("night");
        let p = d.display().to_string();
        let link = Fake { revert: json!({"ok": true, "undone": 2, "scripts": 1, "text": "Undid 2 step(s) in Studio."}), ..Fake::new() };
        let night = Checkpoint { at: 5.0, studio: false, project: Some(&p), commit: Some(&first), began: "the night began", undoing: None, skip_studio: None, exact: false };
        let back = put_back(&night, &link);
        assert!(back.refused.is_none() && back.studio_ok && back.studio_done, "{:?}", back.lines);
        let calls = link.calls();
        assert_eq!(calls.len(), 2, "no pin is needed: {calls:?}");
        assert!(calls[0].starts_with("save "), "the scripts are still saved to disk first: {calls:?}");
        assert_eq!(calls[1], "revert by time saved=true");
        assert!(back.lines.iter().any(|l| l == "Studio: Undid 2 step(s) in Studio."), "{:?}", back.lines);
        // an old plugin cannot hand over the scripts: Studio's part of the night's undo is refused too
        let old = Fake { current: false, ..Fake::new() };
        assert_eq!(put_back(&night, &old).refused.as_deref(), Some(OLD_PLUGIN));
        // Studio closed now and when the night began: left as it is, as before
        let closed = Fake { connected: false, ..Fake::new() };
        let back = put_back(&night, &closed);
        assert!(back.studio_ok && !back.studio_done && closed.calls().is_empty());
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "v1", "the files are back as the night began");
    }
}
