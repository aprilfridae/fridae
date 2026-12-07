//! The code map: for every project on this computer, a map of its code (which file uses which, what each holds, and in
//! a Roblox game which script requires which module and who fires and answers each remote), built by Graphify from the
//! code alone (no AI, no tokens) by `rbx codemap build` (`rbxcodemap.py`). Every chat's tool server asks it
//! (`rbx_codemap`, through `FRIDAE_CODEMAP`) before searching files, and Overview > Chats draws it around the project
//! (`/api/codemap`).
//!
//! Each project's map lives in the app's own folder (`<app data>/codemap/<hash of the project's path>`), never in the
//! project. A map is brought up to date when a chat starts, after each chat turn, and when Overview asks for one that is
//! missing or old; one build runs at a time across the app, a project asked for again while its build runs gets one
//! more build after it, and a project built moments ago is not built again (`AGAIN_AFTER`). A build that fails says why
//! in the map's `state.json`, and a chat goes on without the map.

use crate::paths::{self, Start};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

/// A project built this recently is not built again for a turn's end (a chat that answers quickly, many chats at once).
const AGAIN_AFTER: Duration = Duration::from_secs(60);
/// Overview asks for a fresh map when the one it has is older than this.
const STALE_SECS: u64 = 10 * 60;
/// A build that takes longer is ended (a huge folder picked as a project); the map then says so.
const LIMIT: Duration = Duration::from_secs(5 * 60);
/// ... and Overview tries such a folder again only this long after (a chat's turns still bring it up to date).
const RETRY_TIMED_OUT_SECS: u64 = 6 * 60 * 60;

/// Where every project's map lives: beside the knowledge index's folder.
pub fn root() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("codemap");
    #[allow(unreachable_code)]
    crate::rag::dir().parent().map(Path::to_path_buf).unwrap_or_default().join("codemap")
}

/// A project's path as one key: no trailing separator; on a disk that ignores case, in one case.
fn key(project: &str) -> String {
    // on Windows "C:/Games/Obby" and "C:\Games\Obby" are one folder, and so one map
    let p = project.trim().trim_end_matches(['/', '\\']);
    let p = if cfg!(windows) { p.replace('/', "\\") } else { p.to_string() };
    if paths::case_blind() { p.to_lowercase() } else { p }
}

/// 64-bit FNV-1a: a short, stable folder name for a project's path.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The project's own map folder.
pub fn dir(project: &str) -> PathBuf {
    root().join(format!("{:016x}", fnv1a(&key(project))))
}

/// Only a folder on this computer gets a map (a project on another computer, or none, does not).
fn mappable(project: &str) -> bool {
    let p = project.trim();
    !p.is_empty() && paths::on_local_disk(p) && Path::new(p).is_dir()
}

#[derive(Default)]
struct Plan {
    /// projects waiting for a build, in the order they were asked for
    queue: Vec<String>,
    /// the project being built now
    running: Option<String>,
    /// asked for again while it was being built: built once more after
    again: Vec<String>,
    /// when each project's last build ended
    ended: HashMap<String, Instant>,
    /// a worker is on its way or building: no second one is started
    worker: bool,
}

impl Plan {
    /// Ask for a build. `soon`: a build that ended moments ago is enough. Returns whether a worker should start.
    fn ask(&mut self, project: &str, soon: bool, now: Instant) -> bool {
        let k = key(project);
        if self.running.as_deref().map(key).as_deref() == Some(k.as_str()) {
            if !self.again.iter().any(|p| key(p) == k) {
                self.again.push(project.to_string());
            }
            return false;
        }
        if self.queue.iter().any(|p| key(p) == k) {
            return false;
        }
        if soon && self.ended.get(&k).is_some_and(|t| now.duration_since(*t) < AGAIN_AFTER) {
            return false;
        }
        self.queue.push(project.to_string());
        !std::mem::replace(&mut self.worker, true)
    }

    /// The next project to build, marking it running; None when nothing is waiting (the worker then stops).
    fn next(&mut self) -> Option<String> {
        let p = if self.queue.is_empty() { None } else { Some(self.queue.remove(0)) };
        self.running = p.clone();
        self.worker = p.is_some();
        p
    }

    /// A build ended: note when, and queue it again if it was asked for meanwhile.
    fn done(&mut self, project: &str, now: Instant) {
        let k = key(project);
        self.ended.insert(k.clone(), now);
        self.running = None;
        if let Some(i) = self.again.iter().position(|p| key(p) == k) {
            let p = self.again.remove(i);
            if !self.queue.iter().any(|q| key(q) == k) {
                self.queue.push(p);
            }
        }
    }

    fn busy(&self, project: &str) -> bool {
        let k = key(project);
        self.running.as_deref().map(key).as_deref() == Some(k.as_str()) || self.queue.iter().any(|p| key(p) == k)
    }
}

static PLAN: LazyLock<Mutex<Plan>> = LazyLock::new(|| Mutex::new(Plan::default()));

/// Bring a project's map up to date in the background. `soon`: skip it when it was built moments ago.
pub fn refresh(project: &str, soon: bool) {
    if !mappable(project) || crate::agents::shutting() {
        return;
    }
    let start = PLAN.lock().unwrap_or_else(|e| e.into_inner()).ask(project.trim(), soon, Instant::now());
    #[cfg(test)]
    {
        let _ = start;
        return;
    }
    #[allow(unreachable_code)]
    if start {
        thread::spawn(work);
    }
}

/// After a chat's turn: the files it changed are in the map before the next one.
pub fn after_turn(project: Option<&str>) {
    if let Some(p) = project {
        refresh(p, true);
    }
}

/// Builds every waiting project, one after another.
fn work() {
    loop {
        let Some(project) = PLAN.lock().unwrap_or_else(|e| e.into_inner()).next() else { return };
        if !crate::agents::shutting() {
            build(&project);
        }
        PLAN.lock().unwrap_or_else(|e| e.into_inner()).done(&project, Instant::now());
        crate::agents::BUS.put("codemap", json!({"project": project}));
    }
}

/// One `rbx codemap build`, ended if it runs past `LIMIT`.
fn build(project: &str) {
    let out = dir(project);
    let (p, o) = (project.to_string(), out.display().to_string());
    let mut c = paths::cli(&["codemap", "build", "--project", &p, "--out", &o]);
    // the same map from the same code every time (Graphify groups files with a hash-ordered method)
    c.env("PYTHONHASHSEED", "0");
    paths::own_group(&mut c);
    paths::low_priority(&mut c);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = c.start() else { return };
    let pid = child.id();
    crate::procs::record("codemap", pid); // ended at the next start if the app stops meanwhile
    let until = Instant::now() + LIMIT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < until && !crate::agents::shutting() => thread::sleep(Duration::from_millis(200)),
            _ => {
                paths::end_trees(&[pid]);
                let _ = child.wait();
                // only a build that really ran out of time is marked so (and left for hours); one ended because the
                // app is closing is simply built again next time
                if Instant::now() >= until {
                    let _ = std::fs::create_dir_all(&out);
                    let _ = std::fs::write(out.join("state.json"), timed_out_state(project).to_string());
                }
                break;
            }
        }
    }
    crate::procs::forget(pid);
}

/// What a build stopped for time leaves: tried again only after `RETRY_TIMED_OUT_SECS`.
fn timed_out_state(project: &str) -> Value {
    json!({"project": project, "ok": false, "timed_out": true, "built": now_secs(),
        "error": "The map took more than five minutes to build, so it was stopped: the folder may hold far more than code."})
}

fn read(path: &Path) -> Value {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What Overview draws for a project: `{state, building, files, links}`. Asks for a build when there is no map yet or
/// it is old; a project not on this computer gets `{none: true}`.
pub fn view(project: &str) -> Value {
    if !mappable(project) {
        return json!({"none": true, "files": [], "links": []});
    }
    let d = dir(project);
    let state = read(&d.join("state.json"));
    let built = state["built"].as_u64().unwrap_or(0);
    let stale = if state["timed_out"] == true { RETRY_TIMED_OUT_SECS } else { STALE_SECS };
    // a poll while its build waits or runs asks for nothing more (the build under way is the fresh map)
    if !PLAN.lock().unwrap_or_else(|e| e.into_inner()).busy(project.trim()) && (state.is_null() || now_secs().saturating_sub(built) > stale) {
        refresh(project, false);
    }
    let files = read(&d.join("files.json"));
    let busy = PLAN.lock().unwrap_or_else(|e| e.into_inner()).busy(project.trim());
    json!({
        "state": state, "building": busy,
        "files": files.get("files").cloned().unwrap_or(json!([])),
        "links": files.get("links").cloned().unwrap_or(json!([])),
        "total_files": files["total_files"],
    })
}

/// Folders a file list never goes into: version control, installed packages, build output, caches and editors' own.
const SKIP_DIRS: &[&str] = &[
    ".git", ".hg", ".svn", "node_modules", "target", ".venv", "venv", "__pycache__", ".mypy_cache", ".pytest_cache",
    ".ruff_cache", "dist", "build", ".next", ".nuxt", ".cache", ".parcel-cache", ".turbo", ".gradle", ".idea", ".vscode",
    "Pods", "DerivedData", ".fridae", ".claude", ".DS_Store", "vendor", "obj", "bin", "Library", "Intermediate", "Saved",
    "coverage", "out", "build-out", "_internal",
];

fn is_secret_file(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == ".env"
        || low.starts_with(".env.")
        || matches!(low.as_str(), ".npmrc" | ".netrc" | ".pypirc")
        || low.ends_with(".pem")
        || low.ends_with(".key")
}
/// How far down a file list goes, how many entries it looks at, and how many files it gives at most.
const LIST_DEPTH: usize = 12;
const LIST_LOOKED: usize = 40_000;
pub const LIST_MOST: usize = 5000;

/// The message box's `@` list (`/api/mentions`): the project's files as paths inside it ("src/main.rs", always with
/// "/"), shallow ones first, each folder's in name order. Folders in `SKIP_DIRS`, hidden folders and links are left
/// out; at most `most` files, and the walk stops after `LIST_LOOKED` entries, so a huge folder still answers at once.
pub fn files(project: &str, most: usize) -> Vec<String> {
    let root = Path::new(project.trim());
    if !mappable(project) {
        return Vec::new();
    }
    let (mut out, mut looked) = (Vec::new(), 0usize);
    // breadth first: a capped list keeps the files near the top of the project
    let mut level: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    for _ in 0..=LIST_DEPTH {
        let mut next = Vec::new();
        for (dir, rel) in level {
            let Ok(read) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<_> = read.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                looked += 1;
                if looked > LIST_LOOKED || out.len() >= most {
                    return out;
                }
                let name = e.file_name().to_string_lossy().to_string();
                let Ok(kind) = e.file_type() else { continue };
                let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                if kind.is_symlink() || SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                if kind.is_dir() {
                    if !name.starts_with('.') {
                        next.push((e.path(), path));
                    }
                } else if kind.is_file() && !is_secret_file(&name) {
                    out.push(path);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_list_skips_packages_and_build_output_and_stops_at_its_cap() {
        let project = paths::test_dir("codemap-files");
        let _ = std::fs::remove_dir_all(&project);
        for d in ["src/ui", "node_modules/pkg", ".git/objects", "target/debug", ".hidden"] {
            std::fs::create_dir_all(project.join(d)).unwrap();
        }
        for f in ["README.md", "src/main.rs", "src/ui/menu.tsx", "node_modules/pkg/index.js", ".git/HEAD", "target/debug/app", ".hidden/x", ".env", ".env.local", "cert.pem"] {
            std::fs::write(project.join(f), "x").unwrap();
        }
        let p = project.display().to_string();
        let all = files(&p, LIST_MOST);
        assert_eq!(all, vec!["README.md", "src/main.rs", "src/ui/menu.tsx"], "shallow first, packages, build output, hidden folders and secret files left out");
        assert_eq!(files(&p, 2).len(), 2, "capped");
        assert!(files("", 10).is_empty() && files("/no/such/folder/anywhere", 10).is_empty());
    }

    #[test]
    fn one_folder_per_project_outside_it() {
        let a = dir("/games/Skip Stone Lake");
        assert_eq!(a, dir("/games/Skip Stone Lake/"));
        assert_ne!(a, dir("/games/Other"));
        assert!(a.starts_with(root()));
        assert_eq!(a.file_name().unwrap().len(), 16);
        if paths::case_blind() {
            assert_eq!(a, dir("/GAMES/skip stone lake"));
        }
    }

    #[test]
    fn plan_builds_once_and_again_when_asked_meanwhile() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert!(p.ask("/a", false, t0), "the first ask starts a worker");
        assert!(!p.ask("/a", false, t0), "already waiting");
        assert!(!p.ask("/b", false, t0), "a worker is already coming");
        assert_eq!(p.next().as_deref(), Some("/a"));
        assert!(p.busy("/a") && p.busy("/b"));
        assert!(!p.ask("/a", false, t0), "running: noted for once more");
        assert!(!p.ask("/a", false, t0));
        p.done("/a", t0);
        assert_eq!(p.queue, vec!["/b".to_string(), "/a".to_string()], "asked again while running: built once more, once");
        assert_eq!(p.next().as_deref(), Some("/b"));
        p.done("/b", t0);
        // a turn's end right after a build does not build again; Overview's own ask does
        assert!(!p.ask("/b", true, t0 + Duration::from_secs(5)));
        assert!(!p.busy("/b"));
        assert!(!p.ask("/b", true, t0 + Duration::from_secs(5)));
        assert_eq!(p.next().as_deref(), Some("/a"));
        p.done("/a", t0);
        assert_eq!(p.next(), None, "nothing left: the worker stops");
        assert!(p.ask("/b", false, t0 + Duration::from_secs(5)), "the next ask starts a worker again");
        assert_eq!(p.next().as_deref(), Some("/b"));
        p.done("/b", t0);
        assert_eq!(p.next(), None);
        assert!(p.ask("/b", true, t0 + AGAIN_AFTER + Duration::from_secs(1)), "built a while ago: built again");
    }

    #[test]
    fn view_of_a_map_and_of_no_project() {
        assert_eq!(view("")["none"], true);
        assert_eq!(view("/no/such/folder/anywhere")["none"], true);
        let project = paths::test_dir("codemap-project");
        std::fs::create_dir_all(&project).unwrap();
        let p = project.display().to_string();
        let d = dir(&p);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("state.json"), json!({"ok": true, "built": now_secs()}).to_string()).unwrap();
        std::fs::write(d.join("files.json"), json!({"files": [{"id": "a.luau", "label": "a.luau"}], "links": [["a.luau", "b.luau", 2, "uses"]], "total_files": 2}).to_string()).unwrap();
        let v = view(&p);
        assert_eq!(v["state"]["ok"], true);
        assert_eq!(v["files"][0]["id"], "a.luau");
        assert_eq!(v["links"][0][3], "uses");
        assert_eq!(v["total_files"], 2);
        assert_eq!(v["building"], false, "a fresh map is not built again");
        // an old map is brought up to date (tests never start the build itself)
        std::fs::write(d.join("state.json"), json!({"ok": true, "built": 1}).to_string()).unwrap();
        assert_eq!(view(&p)["building"], true);
        // asked again while its build is waiting or running: no second build is queued for after it
        view(&p);
        view(&p);
        let plan = PLAN.lock().unwrap();
        assert!(!plan.again.iter().any(|x| key(x) == key(&p)), "a poll during a build never asks for another");
        assert_eq!(plan.queue.iter().filter(|x| key(x) == key(&p)).count(), 1);
    }

    #[test]
    fn a_build_stopped_for_time_is_not_tried_again_at_once() {
        let project = paths::test_dir("codemap-huge");
        std::fs::create_dir_all(&project).unwrap();
        let p = project.display().to_string();
        let d = dir(&p);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("state.json"), timed_out_state(&p).to_string()).unwrap();
        let v = view(&p);
        assert_eq!(v["state"]["ok"], false);
        assert_eq!(v["building"], false, "stopped for time minutes ago: not built again");
        assert!(v["state"]["built"].as_u64().unwrap() > 0);
    }
}
