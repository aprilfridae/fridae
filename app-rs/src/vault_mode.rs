//! Switching between Fridae's vault and the user's own (Settings › Knowledge › Knowledge vault, the welcome card and
//! the start card: docs/superpowers/specs/2026-12-02-learning-loop-design.md, "Start my own vault").
//!
//! - **To the user's own vault**, in a background job: every file Fridae copied in (`shipped.json`) or the vault gave
//!   (`base.json`) whose sha256 still equals the recorded one, and every recorded skill folder whose files all still
//!   match, moves (keeping its folders) into one hidden staging folder, `Knowledge/.fridae-vault/removed-<date>/`.
//!   Then that one folder goes to the Trash in one call (`projects::to_trash`, on `projects::trash_commands`). A
//!   file the user changed stays, now as theirs; their own notes are never looked at. Empty category folders left
//!   behind are removed. A file that cannot move stays and is listed; when the Trash fails the staging folder stays
//!   and the job names it. Then the records say own mode (`sorted.json` shipped: true, mode: "own", an empty
//!   `shipped.json`), `vault_mode` is set, and the knowledge index rebuilds without the vault shelf.
//! - **To Fridae's vault**: `vault_mode` is set and `rbx skills sort` runs the shipped copy again (rbxsort
//!   `copy_shipped_now`), which never writes over a file that is there.
//!
//! Nothing is ever erased: the Trash, or the staging folder when the Trash cannot be reached.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::paths::{self, VaultMode, PATHS};

/// The record folder in Knowledge (`categories::STATE`).
const STATE: &str = crate::categories::STATE;
/// Folders a skill's hash leaves out (rbxskills.SKIP_DIRS).
const SKIP_DIRS: [&str; 2] = ["__pycache__", "node_modules"];

/// The switch running, or how the last one ended.
#[derive(Clone, Default)]
struct Job {
    /// "idle" (none since the app started), "running", "done" or "failed"
    state: &'static str,
    /// the mode it switches to
    to: Option<&'static str>,
    done: usize,
    total: usize,
    /// Knowledge paths (with /) that could not move: they stay where they were
    failed: Vec<String>,
    /// the staging folder, when the Trash could not take it
    staged: Option<String>,
    /// what went wrong, in words for the Settings row
    error: String,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

fn job_now() -> Job {
    JOB.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(Job { state: "idle", ..Job::default() })
}

fn set_job(change: impl FnOnce(&mut Job)) {
    let mut g = JOB.lock().unwrap_or_else(|e| e.into_inner());
    let job = g.get_or_insert_with(|| Job { state: "idle", ..Job::default() });
    change(job);
}

/// What the switch does outside Knowledge, so the tests can stand in for it (no test touches the real settings file,
/// the Trash or the knowledge index).
#[derive(Clone, Copy)]
pub struct Hooks {
    pub set_mode: fn(VaultMode) -> Result<(), String>,
    pub trash: fn(&Path) -> Result<(), String>,
    /// after a switch to own mode: the knowledge index drops the vault shelf, the skill index is made again
    pub after_own: fn(),
    /// the shipped copy, after a switch to Fridae's vault (`rbx skills sort`)
    pub copy: fn(),
}

fn real_after_own() {
    let _ = crate::rag::rebuild();
    crate::skills::warm(None);
}

fn real_copy() {
    crate::skills::sort_at_start();
    let _ = crate::rag::rebuild();
}

pub const REAL: Hooks = Hooks { set_mode: paths::set_vault_mode, trash: crate::projects::to_trash, after_own: real_after_own, copy: real_copy };

fn knowledge() -> PathBuf {
    crate::categories::knowledge(&PATHS.home)
}

// ------------------------------------------------------------------------------------------------ what would go

/// What a switch to the user's own vault moves: the files (Knowledge paths with /) and the skill folders whose
/// recorded hashes still match, and how many recorded ones the user changed (they stay).
#[derive(Debug, Default)]
struct Plan {
    /// notes and other single files, outside any recorded skill folder
    files: Vec<String>,
    /// whole skill folders
    skills: Vec<String>,
    changed: usize,
}

impl Plan {
    fn notes(&self) -> usize {
        self.files.iter().filter(|f| f.to_lowercase().ends_with(".md")).count()
    }
    fn units(&self) -> Vec<String> {
        self.skills.iter().chain(self.files.iter()).cloned().collect()
    }
}

fn read_record(know: &Path, name: &str) -> Value {
    fs::read_to_string(know.join(STATE).join(name)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// A Knowledge path from a record that is safe to act on: relative, with /, no `..`, no dot-folder or empty part.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && !rel.starts_with('/') && !rel.contains('\\') && !rel.contains(':')
        && rel.split('/').all(|p| !p.is_empty() && p != ".." && !p.starts_with('.'))
}

fn sha_file(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(paths::hex(&Sha256::digest(&bytes)))
}

fn is_plain_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

fn is_plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The files of a skill folder as its hash sees them (rbxskills `_tree`): relative paths with /, not dot-files or
/// dot-folders, not `__pycache__`/`node_modules`, never through a link.
fn skill_files(dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((d, rel)) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if name.starts_with('.') || ft.is_symlink() {
                continue;
            }
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push((e.path(), r));
                }
            } else if ft.is_file() {
                out.insert(r);
            }
        }
    }
    out
}

/// The `<Category>/Skills/<name>` folder a recorded path is in, if any.
fn skill_unit(rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split('/').collect();
    (parts.len() >= 4 && parts[1] == "Skills").then(|| parts[..3].join("/"))
}

fn plan(know: &Path) -> Plan {
    // every recorded file with the hashes it may have: the app's copy, then the vault's download
    let mut recorded: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut skill_dirs: BTreeSet<String> = BTreeSet::new();
    for name in ["shipped.json", "base.json"] {
        let rec = read_record(know, name);
        for (rel, sha) in rec["files"].as_object().into_iter().flatten() {
            if let Some(sha) = sha.as_str().filter(|_| safe_rel(rel)) {
                recorded.entry(rel.clone()).or_default().push(sha.to_lowercase());
                if let Some(unit) = skill_unit(rel) {
                    skill_dirs.insert(unit);
                }
            }
        }
        for unit in rec["skills"].as_object().into_iter().flatten().map(|(k, _)| k).filter(|k| safe_rel(k)) {
            skill_dirs.insert(unit.clone());
        }
    }
    let matches = |rel: &str| -> bool {
        let p = know.join(rel);
        is_plain_file(&p) && sha_file(&p).is_some_and(|s| recorded.get(rel).is_some_and(|want| want.contains(&s)))
    };
    let mut out = Plan::default();
    for unit in &skill_dirs {
        let dir = know.join(unit);
        if !is_plain_dir(&dir) {
            continue;
        }
        let prefix = format!("{unit}/");
        let want: BTreeSet<String> = recorded.keys().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)).collect();
        let have = skill_files(&dir);
        if !want.is_empty() && want == have && have.iter().all(|r| matches(&format!("{prefix}{r}"))) {
            out.skills.push(unit.clone());
        } else {
            out.changed += 1;
        }
    }
    for rel in recorded.keys() {
        if skill_unit(rel).is_some_and(|u| skill_dirs.contains(&u)) {
            continue;
        }
        if !is_plain_file(&know.join(rel)) {
            continue; // gone already, or something else now
        }
        if matches(rel) {
            out.files.push(rel.clone());
        } else {
            out.changed += 1;
        }
    }
    out
}

/// `GET /api/vault/own-preview`: what a switch to the user's own vault would send to the Trash, `{notes, skills,
/// changed}` (changed: the recorded files and skills the user edited, which stay as theirs).
pub fn preview() -> Value {
    preview_in(&knowledge())
}

fn preview_in(know: &Path) -> Value {
    let p = plan(know);
    json!({"notes": p.notes(), "skills": p.skills.len(), "changed": p.changed})
}

// ----------------------------------------------------------------------------------------------------- the switch

/// Starts the switch in the background (`status` tells how it goes). Err when one is running already or the mode is
/// not one the user can choose.
pub fn switch(to: VaultMode) -> Result<(), String> {
    switch_with(to, REAL, knowledge())
}

fn switch_with(to: VaultMode, hooks: Hooks, know: PathBuf) -> Result<(), String> {
    let word = to.as_str().ok_or("Choose Fridae's vault or your own.")?;
    {
        let mut g = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_some_and(|j| j.state == "running") {
            return Err("The vault is switching already: wait for it to finish.".into());
        }
        *g = Some(Job { state: "running", to: Some(word), ..Job::default() });
    }
    std::thread::spawn(move || run(to, hooks, &know));
    Ok(())
}

fn run(to: VaultMode, hooks: Hooks, know: &Path) {
    match to {
        VaultMode::Own => run_own(hooks, know),
        VaultMode::Fridae => run_fridae(hooks),
        VaultMode::Unset => set_job(|j| j.state = "failed"),
    }
}

fn run_fridae(hooks: Hooks) {
    set_job(|j| j.total = 1);
    if let Err(e) = (hooks.set_mode)(VaultMode::Fridae) {
        set_job(|j| {
            j.state = "failed";
            j.error = e;
        });
        return;
    }
    (hooks.copy)();
    set_job(|j| {
        j.done = 1;
        j.state = "done";
    });
}

/// `removed-<date>` under the records folder, with `-2`, `-3`… when that name is taken.
fn staging_dir(know: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, m, d) = civil(secs / 86_400);
    let base = know.join(STATE).join(format!("removed-{y:04}-{m:02}-{d:02}"));
    let mut dir = base.clone();
    let mut n = 2;
    while fs::symlink_metadata(&dir).is_ok() {
        dir = PathBuf::from(format!("{}-{n}", base.display()));
        n += 1;
    }
    dir
}

/// The (year, month, day) of a day counted from 1970-01-01 (Howard Hinnant's civil-from-days).
fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// A folder that is empty, or holds only the system's own clutter (.DS_Store, Thumbs.db, desktop.ini).
fn only_clutter(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|rd| rd.flatten().all(|e| matches!(e.file_name().to_str(), Some(".DS_Store" | "Thumbs.db" | "desktop.ini"))))
}

/// The folders between `start` and Knowledge that the move emptied, removed (never Knowledge itself, never a folder
/// with anything of the user's in it).
fn remove_empty_up(know: &Path, start: &Path) {
    let mut dir = start.to_path_buf();
    while dir != know && dir.starts_with(know) && is_plain_dir(&dir) && only_clutter(&dir) {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let _ = fs::remove_file(e.path());
        }
        if fs::remove_dir(&dir).is_err() {
            break;
        }
        let Some(up) = dir.parent() else { break };
        dir = up.to_path_buf();
    }
}

/// The records say own mode: `sorted.json` keeps what it held with shipped: true, mode: "own" (so the shipped copy
/// never runs), and `shipped.json` is empty (rbxsort `own_mode_mark` writes the same).
fn mark_own(know: &Path) -> Result<(), String> {
    let state = know.join(STATE);
    fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let mut sorted = read_record(know, "sorted.json").as_object().cloned().unwrap_or_default();
    sorted.insert("shipped".into(), json!(true));
    sorted.insert("mode".into(), json!("own"));
    let empty = json!({"version": "", "made": "", "files": {}, "skills": {}});
    write_atomic(&state.join("sorted.json"), &Value::Object(sorted))?;
    write_atomic(&state.join("shipped.json"), &empty)
}

fn write_atomic(path: &Path, v: &Value) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(v).unwrap_or_default() + "\n").map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn run_own(hooks: Hooks, know: &Path) {
    let p = plan(know);
    let units = p.units();
    set_job(|j| j.total = units.len());
    let staging = staging_dir(know);
    let mut moved_any = false;
    for (i, rel) in units.iter().enumerate() {
        let src = know.join(rel);
        let dst = staging.join(rel);
        let ok = dst.parent().is_some_and(|d| fs::create_dir_all(d).is_ok()) && fs::rename(&src, &dst).is_ok();
        if ok {
            moved_any = true;
            if let Some(parent) = src.parent() {
                remove_empty_up(know, parent);
            }
        }
        set_job(|j| {
            j.done = i + 1;
            if !ok {
                j.failed.push(rel.clone());
            }
        });
    }
    // the vault's download record goes with what it gave: back on Fridae's vault, Download starts afresh
    let base = know.join(STATE).join("base.json");
    if is_plain_file(&base) && fs::create_dir_all(staging.join(STATE)).is_ok() && fs::rename(&base, staging.join(STATE).join("base.json")).is_ok() {
        moved_any = true;
    }
    if let Err(e) = mark_own(know).and_then(|_| (hooks.set_mode)(VaultMode::Own)) {
        set_job(|j| {
            j.state = "failed";
            j.error = format!("The vault could not be switched: {e}");
            j.staged = moved_any.then(|| staging.display().to_string());
        });
        return;
    }
    let trashed = if moved_any { (hooks.trash)(&staging) } else { Ok(()) };
    (hooks.after_own)();
    set_job(|j| {
        j.state = "done";
        if let Err(e) = trashed {
            j.staged = Some(staging.display().to_string());
            j.error = format!("Fridae's notes could not go to the Trash ({e}). They are kept in {}.", staging.display());
        }
    });
}

/// `GET /api/vault/mode`: `{mode: "fridae" | "own" | null, job: {state, to, done, total, failed: [paths], staged?,
/// error?}}`.
pub fn status() -> Value {
    status_of(paths::vault_mode())
}

fn status_of(mode: VaultMode) -> Value {
    let j = job_now();
    let mut job = Map::new();
    job.insert("state".into(), json!(j.state));
    job.insert("to".into(), json!(j.to));
    job.insert("done".into(), json!(j.done));
    job.insert("total".into(), json!(j.total));
    job.insert("failed".into(), json!(j.failed));
    if let Some(s) = &j.staged {
        job.insert("staged".into(), json!(s));
    }
    if !j.error.is_empty() {
        job.insert("error".into(), json!(j.error));
    }
    json!({"mode": mode.as_str(), "job": job})
}

/// `POST /api/vault/mode {mode: "fridae" | "own"}`: starts the switch, then answers as `status` does with `ok`.
pub fn api_post(body: &Value) -> Value {
    api_post_with(body, switch)
}

fn api_post_with(body: &Value, start: impl FnOnce(VaultMode) -> Result<(), String>) -> Value {
    let to = match body["mode"].as_str() {
        Some("fridae") => VaultMode::Fridae,
        Some("own") => VaultMode::Own,
        _ => return json!({"ok": false, "error": "Choose Fridae's vault or your own."}),
    };
    match start(to) {
        Ok(()) => {
            let mut out = status();
            out["ok"] = json!(true);
            out
        }
        Err(e) => json!({"ok": false, "error": e}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    /// The switch's job is one for the whole app: the tests that run it take turns.
    static TURN: Mutex<()> = Mutex::new(());
    static MODE: Mutex<Option<&'static str>> = Mutex::new(None);
    static COPIED: Mutex<usize> = Mutex::new(0);

    fn turn() -> MutexGuard<'static, ()> {
        let g = TURN.lock().unwrap_or_else(|e| e.into_inner());
        *JOB.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *MODE.lock().unwrap() = None;
        g
    }

    fn fake_mode(m: VaultMode) -> Result<(), String> {
        *MODE.lock().unwrap() = m.as_str();
        Ok(())
    }
    fn trash_ok(dir: &Path) -> Result<(), String> {
        fs::remove_dir_all(dir).map_err(|e| e.to_string()) // stands in for the Trash in a temp folder
    }
    fn trash_fails(_dir: &Path) -> Result<(), String> {
        Err("no Trash here".into())
    }
    fn nothing() {}
    fn count_copy() {
        *COPIED.lock().unwrap() += 1;
    }

    fn hooks(trash: fn(&Path) -> Result<(), String>) -> Hooks {
        Hooks { set_mode: fake_mode, trash, after_own: nothing, copy: count_copy }
    }

    fn sha(text: &str) -> String {
        paths::hex(&Sha256::digest(text.as_bytes()))
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A Knowledge folder with Fridae's copy recorded: an untouched guide, an edited guide, an untouched skill, and a
    /// note of the user's own.
    fn knowledge_with_copy(name: &str) -> PathBuf {
        let know = paths::test_dir(&format!("vault-mode-{name}")).join("Knowledge");
        let _ = fs::remove_dir_all(&know);
        put(&know.join("Roblox/04 Data/DataStore Fundamentals.md"), "save with care");
        put(&know.join("Roblox/04 Data/Session Locking.md"), "my own changes");
        put(&know.join("UI and UX/Skills/unslop/SKILL.md"), "unslop");
        put(&know.join("UI and UX/Skills/unslop/ref.md"), "ref");
        put(&know.join("Roblox/My trick.md"), "mine");
        let shipped = json!({"version": "1", "made": "x", "files": {
            "Roblox/04 Data/DataStore Fundamentals.md": sha("save with care"),
            "Roblox/04 Data/Session Locking.md": sha("the app's text"),
            "UI and UX/Skills/unslop/SKILL.md": sha("unslop"),
            "UI and UX/Skills/unslop/ref.md": sha("ref"),
        }, "skills": {"UI and UX/Skills/unslop": "h"}});
        put(&know.join(STATE).join("shipped.json"), &shipped.to_string());
        put(&know.join(STATE).join("sorted.json"), r#"{"shipped": true, "runs": [1]}"#);
        know
    }

    fn wait_done() -> Value {
        for _ in 0..500 {
            let s = status_of(VaultMode::Unset);
            if s["job"]["state"] != "running" {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the switch did not finish");
    }

    #[test]
    fn own_switch_moves_untouched_and_keeps_changed() {
        let _t = turn();
        let know = knowledge_with_copy("own");
        assert_eq!(preview_in(&know), json!({"notes": 1, "skills": 1, "changed": 1}));
        switch_with(VaultMode::Own, hooks(trash_ok), know.clone()).unwrap();
        let s = wait_done();
        assert_eq!(s["job"]["state"], "done", "{s}");
        assert_eq!(s["job"]["done"], 2);
        assert_eq!(s["job"]["failed"], json!([]));
        assert!(s["job"].get("staged").is_none(), "the Trash took it: {s}");
        assert!(!know.join("Roblox/04 Data/DataStore Fundamentals.md").exists(), "untouched: to the Trash");
        assert!(!know.join("UI and UX").exists(), "the empty category folder is removed");
        assert_eq!(fs::read_to_string(know.join("Roblox/04 Data/Session Locking.md")).unwrap(), "my own changes", "edited: stays");
        assert_eq!(fs::read_to_string(know.join("Roblox/My trick.md")).unwrap(), "mine", "the user's own note stays");
        assert_eq!(*MODE.lock().unwrap(), Some("own"));
        let sorted = read_record(&know, "sorted.json");
        assert_eq!((sorted["shipped"].clone(), sorted["mode"].clone(), sorted["runs"].clone()), (json!(true), json!("own"), json!([1])));
        assert_eq!(read_record(&know, "shipped.json")["files"], json!({}), "nothing in Knowledge is Fridae's now");
        assert_eq!(preview_in(&know), json!({"notes": 0, "skills": 0, "changed": 0}));
    }

    #[test]
    fn a_failed_trash_keeps_the_staging_folder_and_lists_it() {
        let _t = turn();
        let know = knowledge_with_copy("trash-fails");
        // and a downloaded vault's base record: its untouched file goes too, an edited one stays
        put(&know.join("Writing/Story.md"), "from the vault");
        put(&know.join("Writing/Edited.md"), "edited");
        put(&know.join(STATE).join("base.json"), &json!({"format": 1, "files": {"Writing/Story.md": sha("from the vault"), "Writing/Edited.md": sha("before")}}).to_string());
        switch_with(VaultMode::Own, hooks(trash_fails), know.clone()).unwrap();
        let s = wait_done();
        let staged = PathBuf::from(s["job"]["staged"].as_str().expect("the staging folder is named"));
        let name = staged.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("removed-") && staged.parent().unwrap() == know.join(STATE), "{}", staged.display());
        assert!(staged.join("Roblox/04 Data/DataStore Fundamentals.md").is_file(), "the files are there");
        assert!(staged.join("UI and UX/Skills/unslop/ref.md").is_file(), "skills keep their folders");
        assert!(staged.join("Writing/Story.md").is_file());
        assert!(staged.join(STATE).join("base.json").is_file(), "the vault's record goes with it");
        assert!(know.join("Writing/Edited.md").is_file());
        assert!(s["job"]["error"].as_str().unwrap().contains("Trash"), "{s}");
        assert_eq!(*MODE.lock().unwrap(), Some("own"), "the switch itself went through");
    }

    #[test]
    fn a_file_that_cannot_move_stays_and_is_listed() {
        let _t = turn();
        let know = knowledge_with_copy("cannot-move");
        // a read-only folder stands in for a move that fails part-way
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = know.join("Roblox/04 Data");
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
            switch_with(VaultMode::Own, hooks(trash_ok), know.clone()).unwrap();
            let s = wait_done();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(s["job"]["failed"], json!(["Roblox/04 Data/DataStore Fundamentals.md"]), "{s}");
            assert!(dir.join("DataStore Fundamentals.md").is_file(), "it stays where it was");
            assert!(!know.join("UI and UX/Skills/unslop").exists(), "the rest went on");
        }
    }

    #[test]
    fn switching_back_runs_the_copy_without_overwriting() {
        let _t = turn();
        let know = knowledge_with_copy("back");
        switch_with(VaultMode::Own, hooks(trash_ok), know.clone()).unwrap();
        wait_done();
        // a file of the user's at a path Fridae ships
        put(&know.join("Roblox/04 Data/DataStore Fundamentals.md"), "the user's own");
        let before = *COPIED.lock().unwrap();
        switch_with(VaultMode::Fridae, hooks(trash_ok), know.clone()).unwrap();
        let s = wait_done();
        assert_eq!(s["job"]["state"], "done");
        assert_eq!(*MODE.lock().unwrap(), Some("fridae"));
        assert_eq!(*COPIED.lock().unwrap(), before + 1, "the shipped copy runs (rbx skills sort)");
        assert_eq!(fs::read_to_string(know.join("Roblox/04 Data/DataStore Fundamentals.md")).unwrap(), "the user's own");
        // the record still says own until the copy has run, so the copy knows to run again (rbxsort `_copy_wanted`)
        assert_eq!(read_record(&know, "sorted.json")["mode"], "own");
    }

    #[test]
    fn a_second_switch_waits_for_the_first() {
        let _t = turn();
        *JOB.lock().unwrap() = Some(Job { state: "running", ..Job::default() });
        let know = knowledge_with_copy("busy");
        assert!(switch_with(VaultMode::Own, hooks(trash_ok), know.clone()).is_err());
        assert!(switch_with(VaultMode::Unset, hooks(trash_ok), know).is_err());
        *JOB.lock().unwrap() = None;
    }

    #[test]
    fn own_mode_kit_roots_are_fridae_only() {
        let kit = paths::test_dir("vault-mode-kit");
        let _ = fs::remove_dir_all(&kit);
        for c in ["Fridae", "Roblox", "UI and UX"] {
            fs::create_dir_all(kit.join("vault").join(c).join("Skills")).unwrap();
        }
        let names = |mode| -> Vec<String> {
            crate::skills::kit_roots_for(&kit, mode).iter().map(|p| p.parent().unwrap().file_name().unwrap().to_string_lossy().to_string()).collect()
        };
        assert_eq!(names(VaultMode::Own), vec!["Fridae"]);
        assert_eq!(names(VaultMode::Fridae), vec!["Fridae", "Roblox", "UI and UX"]);
        assert_eq!(names(VaultMode::Unset), vec!["Fridae", "Roblox", "UI and UX"]);
    }

    #[test]
    fn the_mode_route_round_trips() {
        let _t = turn();
        let know = knowledge_with_copy("route");
        let bad = api_post_with(&json!({"mode": "theirs"}), |m| switch_with(m, hooks(trash_ok), know.clone()));
        assert_eq!(bad["ok"], false);
        assert_eq!(status_of(VaultMode::Unset), json!({"mode": null, "job": {"state": "idle", "to": null, "done": 0, "total": 0, "failed": []}}));
        let ok = api_post_with(&json!({"mode": "own"}), |m| switch_with(m, hooks(trash_ok), know.clone()));
        assert_eq!(ok["ok"], true, "{ok}");
        assert!(ok["job"].is_object());
        wait_done();
        let s = status_of(VaultMode::Own);
        assert_eq!((s["mode"].clone(), s["job"]["state"].clone(), s["job"]["to"].clone()), (json!("own"), json!("done"), json!("own")));
        // the server's routes answer with these
        assert!(crate::server::vault_route_known("/api/vault/mode") && crate::server::vault_route_known("/api/vault/own-preview"));
        assert!(!crate::server::vault_route_known("/api/vault/other"));
    }
}
