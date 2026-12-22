//! Per-turn project file diffs via a dedicated bare git repository per project (`<work>/turns/<key>.git`),
//! leaving the user's `.git` untouched while honoring project `.gitignore` files.

use crate::paths::{self, Start};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, LazyLock, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(15);
const REST: Duration = Duration::from_secs(3600);
const MAX_FILES: usize = 300;
const BIG_LINES: usize = 3000;
const BIG_BYTES: usize = 400_000;
const MOST_READ: u64 = 64 * 1024 * 1024;
#[cfg(test)]
const GC_EVERY: u32 = 50;
const EXCLUDE: &str = ".fridae/\nnode_modules/\n.git/\n";
const UNDOS_KEPT: usize = 20;
const UNDOS_MAX_BYTES: usize = 128 * 1024 * 1024;
const MAX_NESTED_REPOS: usize = 8;
const MAX_LINKED_WORKTREES: usize = 4;
const WORKTREE_PREFIX: &str = "worktree/";
/// New files bigger than this stay out of the pictures: reading them makes every turn's picture slow, and they are
/// build output, media or archives far more often than something a chat edited.
const BIG_FILE: u64 = 8 * 1024 * 1024;
/// How long a first read of a big folder may go on in the background once a turn has stopped waiting for it.
const SETTLE: Duration = Duration::from_secs(600);

struct Pending { repo: PathBuf, project: PathBuf, n: u64, before_tree: String }

static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static IN_FLIGHT: LazyLock<Mutex<HashMap<String, Arc<(Mutex<bool>, Condvar)>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static RESTING: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Background reads going on per snapshot repo (see `run`): its pictures wait until they are done.
static READING: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Chats whose turn could not be pictured, with the turn and why: its end says so instead of "nothing changed".
static MISSED: LazyLock<Mutex<HashMap<String, (u64, String)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
#[cfg(test)]
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(test)]
static TAKEN: AtomicU32 = AtomicU32::new(0);
static INDEXES: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static UNDOS: LazyLock<Mutex<Vec<(String, Undo)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn index_lock(index: &PathBuf) -> Arc<Mutex<()>> {
    let mut map = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(arc) = map.get(index).and_then(Weak::upgrade) { return arc; }
    map.retain(|_, w| w.strong_count() > 0);
    let arc = Arc::new(Mutex::new(()));
    map.insert(index.clone(), Arc::downgrade(&arc));
    arc
}

/// Snapshot commit and tree hash inside a project's bare snapshot repository.
#[derive(Clone, Debug)]
pub struct Snap { pub repo: PathBuf, pub commit: String, pub tree: String }

/// One changed file between two snapshots.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub old: Option<String>,
    pub status: char,
    pub add: Option<u64>,
    pub del: Option<u64>,
}

impl Change {
    fn json(&self) -> Value {
        let mut v = json!({"path": self.path, "status": self.status.to_string(), "add": self.add, "del": self.del});
        if let Some(old) = &self.old { v["old"] = json!(old); }
        v
    }
}

fn root() -> PathBuf { paths::work("turns") }
fn safe_id(chat: &str) -> String { chat.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(64).collect() }
fn text(b: Vec<u8>) -> String { String::from_utf8_lossy(&b).trim().into() }
use crate::store_util::err_json;

/// Snapshot repository path for `project` under `root`.
pub fn repo_for(root: &Path, project: &Path) -> PathBuf {
    let canon = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
    let key: String = Sha256::digest(canon.to_string_lossy().as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    root.join(format!("{key}.git"))
}

fn too_wide(project: &Path) -> bool {
    let canon = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
    let home = paths::home_dir();
    let home = home.canonicalize().unwrap_or(home);
    canon.parent().is_none() || (!home.as_os_str().is_empty() && home.starts_with(&canon))
}

/// Whether `s` is a 40-char hexadecimal git SHA.
pub fn is_sha(s: &str) -> bool { s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) }

fn git(repo: &Path, work: Option<&Path>, index: Option<&Path>, args: &[&str], limit: Option<Duration>) -> Result<Vec<u8>, String> {
    run(git_cmd(repo, work, index, args), limit, None)
}

fn git_cmd(repo: &Path, work: Option<&Path>, index: Option<&Path>, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(crate::projects::GIT_SAFE)
        .args(["-c", "safe.directory=*", "-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "-c", "core.quotepath=false"])
        .arg(format!("--git-dir={}", repo.display()));
    if let Some(w) = work { cmd.arg(format!("--work-tree={}", w.display())).current_dir(w); }
    else { cmd.current_dir(repo); }
    cmd.args(args);
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_NAMESPACE", "GIT_INDEX_FILE", "GIT_CEILING_DIRECTORIES"] {
        cmd.env_remove(var);
    }
    if let Some(i) = index { cmd.env("GIT_INDEX_FILE", i); }
    cmd.env("GIT_CONFIG_GLOBAL", repo.parent().unwrap_or(repo).join("no-global.gitconfig"));
    for (k, v) in [
        ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never"),
        ("GIT_ASKPASS", ""), ("SSH_ASKPASS", ""), ("SSH_ASKPASS_REQUIRE", "never"),
        ("GIT_AUTHOR_NAME", "Fridae"), ("GIT_AUTHOR_EMAIL", "fridae@localhost"),
        ("GIT_COMMITTER_NAME", "Fridae"), ("GIT_COMMITTER_EMAIL", "fridae@localhost"),
    ] { cmd.env(k, v); }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    cmd
}

/// Run git, giving up after `limit` with "slow". With `read_on` (the snapshot repo), a run that outlives the wait is
/// not ended: it reads on in the background (up to `SETTLE`) and the repo's pictures wait for it (`READING`), so the
/// work of a big folder's first read is kept and the next picture only reads what changed since.
fn run(mut cmd: Command, limit: Option<Duration>, read_on: Option<&Path>) -> Result<Vec<u8>, String> {
    let mut child = cmd.start().map_err(|e| format!("Could not run git: {e}"))?;
    let read = |r: Option<Box<dyn Read + Send>>| thread::spawn(move || r.map(|r| read_most(r, MOST_READ)).unwrap_or_default());
    let out = read(child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let (until, mut polls) = (limit.map(|l| Instant::now() + l), 0u8);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if until.is_none_or(|u| Instant::now() < u) => {
                let step_ms = if polls < 5 { polls += 1; 2 } else { 5 };
                thread::sleep(Duration::from_millis(step_ms));
            }
            waited => {
                match (waited, read_on) {
                    (Ok(None), Some(repo)) => {
                        let repo = repo.to_path_buf();
                        *READING.lock().unwrap_or_else(|e| e.into_inner()).entry(repo.clone()).or_default() += 1;
                        thread::spawn(move || {
                            let end = Instant::now() + SETTLE;
                            let ok = loop {
                                match child.try_wait() {
                                    Ok(Some(s)) => break Some(s.success()),
                                    Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(100)),
                                    _ => { let _ = child.kill(); let _ = child.wait(); break None; }
                                }
                            };
                            let _ = out.join();
                            let why = String::from_utf8_lossy(&err.join().unwrap_or_default()).trim().to_string();
                            read_done(&repo, ok.is_none() || (ok == Some(false) && fatal(&why)));
                        });
                    }
                    _ => { let _ = child.kill(); let _ = child.wait(); }
                }
                return Err("slow".into());
            }
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if ok { Ok(out) } else { Err(String::from_utf8_lossy(&err).trim().into()) }
}

/// Whether git's error output says it stopped (rather than warned about a file it could not read).
fn fatal(why: &str) -> bool { why.lines().any(|l| l.starts_with("fatal:")) }

/// A background read of `repo`'s folder is over; one that failed or ran past `SETTLE` leaves the folder resting.
fn read_done(repo: &Path, failed: bool) {
    {
        let mut reading = READING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = reading.get_mut(repo) {
            *n = n.saturating_sub(1);
            if *n == 0 { reading.remove(repo); }
        }
    }
    if failed { RESTING.lock().unwrap_or_else(|e| e.into_inner()).insert(repo.to_path_buf(), Instant::now()); }
}

fn still_reading(repo: &Path) -> bool { READING.lock().unwrap_or_else(|e| e.into_inner()).get(repo).is_some_and(|n| *n > 0) }

/// `git add -A` of `dir` into `index`, leaving out new files bigger than `BIG_FILE`. A slow one reads on in the
/// background (see `run`) and the turn gets "slow".
fn add_all(repo: &Path, dir: &Path, index: &Path, limit: Duration) -> Result<Vec<u8>, String> {
    let started = Instant::now();
    let skip = big_new_files(repo, dir, index, limit);
    let rule = skip.map(|f| format!("core.excludesFile={}", f.display()));
    let mut args = Vec::new();
    if let Some(rule) = &rule { args.extend(["-c", rule.as_str()]); }
    args.extend(["add", "-A", "--ignore-errors"]);
    let left = limit.saturating_sub(started.elapsed()).max(Duration::from_secs(2));
    run(git_cmd(repo, Some(dir), Some(index), &args), Some(left), Some(repo))
}

/// Ignore rules for the new files in `dir` bigger than `BIG_FILE`, kept beside its index; `None` when there are none
/// or the folder could not be listed in time.
fn big_new_files(repo: &Path, dir: &Path, index: &Path, limit: Duration) -> Option<PathBuf> {
    let file = repo.join(format!("skip-{}", index.file_name()?.to_string_lossy()));
    let Ok(raw) = git(repo, Some(dir), Some(index), &["ls-files", "-z", "--others", "--exclude-standard"], Some(limit)) else {
        return fs::read_to_string(&file).is_ok().then_some(file);
    };
    let mut rules = String::new();
    for rel in fields(&raw) {
        if rel.contains(['\n', '\r']) || !fs::symlink_metadata(dir.join(&rel)).is_ok_and(|m| m.is_file() && m.len() > BIG_FILE) {
            continue;
        }
        rules.push('/');
        for c in rel.chars() {
            if matches!(c, '\\' | '*' | '?' | '[' | ' ') { rules.push('\\'); }
            rules.push(c);
        }
        rules.push('\n');
    }
    if rules.is_empty() {
        let _ = fs::remove_file(&file);
        return None;
    }
    if fs::read_to_string(&file).ok().as_deref() != Some(rules.as_str()) { fs::write(&file, &rules).ok()?; }
    Some(file)
}

fn read_most(mut r: impl Read, cap: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = (&mut r).take(cap).read_to_end(&mut out);
    let _ = std::io::copy(&mut r, &mut std::io::sink());
    out
}

fn ensure(repo: &Path) -> Result<(), String> {
    if repo.join("HEAD").is_file() { return Ok(()); }
    let parent = repo.parent().ok_or("no folder")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("git");
    cmd.args(crate::projects::GIT_SAFE).args(["init", "--bare", "-q"]).arg(repo).current_dir(parent)
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", parent.join("no-global.gitconfig"))
        .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    paths::quiet(&mut cmd);
    let made = cmd.run_output().map_err(|e| e.to_string())?;
    if !made.status.success() { return Err(String::from_utf8_lossy(&made.stderr).trim().into()); }
    let info = repo.join("info");
    let _ = fs::create_dir_all(&info);
    fs::write(info.join("exclude"), EXCLUDE).map_err(|e| e.to_string())
}

fn short_key(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// Embedded git repositories (`160000` gitlink entries) indexed by `git add -A` on `project`.
fn embedded_gitlinks(repo: &Path, index: &Path, limit: Duration) -> Vec<String> {
    let Ok(raw) = git(repo, None, Some(index), &["ls-files", "--stage", "-z"], Some(limit)) else { return Vec::new() };
    fields(&raw)
        .into_iter()
        .filter_map(|row| {
            let (meta, path) = row.split_once('\t')?;
            meta.starts_with("160000 ").then(|| path.to_string())
        })
        .take(MAX_NESTED_REPOS)
        .collect()
}

/// Live linked git worktrees attached to `git_root` (excluding `git_root` itself and anything inside `project`).
fn linked_worktrees_of(git_root: &Path, project: &Path) -> Vec<PathBuf> {
    if !git_root.join(".git").join("worktrees").is_dir() {
        return Vec::new();
    }
    let mut cmd = Command::new("git");
    cmd.args(crate::projects::GIT_SAFE)
        .args(["-c", "safe.directory=*", "worktree", "list", "--porcelain"])
        .current_dir(git_root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
    paths::quiet(&mut cmd);
    let Ok(out) = cmd.run_output() else { return Vec::new() };
    if !out.status.success() {
        return Vec::new();
    }
    let proj_canon = norm_dir(project);
    let root_canon = norm_dir(git_root);
    let text = String::from_utf8_lossy(&out.stdout);
    let mut found = Vec::new();
    for block in text.split("\n\n") {
        let mut wt: Option<PathBuf> = None;
        let mut skip = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                wt = Some(PathBuf::from(p.trim()));
            } else if line == "bare" || line.starts_with("prunable") {
                skip = true;
            }
        }
        if skip { continue; }
        let Some(p) = wt else { continue };
        if !p.is_dir() || too_wide(&p) { continue; }
        let canon = norm_dir(&p);
        if canon == root_canon || canon.starts_with(&proj_canon) { continue; }
        found.push(p);
    }
    found
}

/// Deterministic `(prefix_name, path)` pairs for live linked worktrees of `project` and its nested git repos.
fn project_linked_worktrees(project: &Path, embedded: &[String]) -> Vec<(String, PathBuf)> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if project.join(".git").join("worktrees").is_dir() {
        roots.push(project.to_path_buf());
    }
    for rel in embedded {
        let sub = project.join(rel);
        if sub.join(".git").join("worktrees").is_dir() {
            roots.push(sub);
        }
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut raw: Vec<PathBuf> = Vec::new();
    for r in roots {
        for wt in linked_worktrees_of(&r, project) {
            let c = norm_dir(&wt);
            if !seen.contains(&c) {
                seen.push(c);
                raw.push(wt);
                if raw.len() >= MAX_LINKED_WORKTREES { break; }
            }
        }
        if raw.len() >= MAX_LINKED_WORKTREES { break; }
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for wt in &raw {
        let base = wt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "wt".into());
        *counts.entry(base).or_default() += 1;
    }
    raw.into_iter()
        .map(|wt| {
            let base = wt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "wt".into());
            let clean: String = base.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect();
            let clean = if clean.is_empty() || clean == "." || clean == ".." { "wt".to_string() } else { clean };
            let name = if counts.get(&base).copied().unwrap_or(0) > 1 {
                format!("{clean}-{}", &short_key(&wt.to_string_lossy())[..6])
            } else {
                clean
            };
            (name, wt)
        })
        .collect()
}

/// The newest chat index in `repo` whose name (after `index-`) passes `keep`: a chat's first reading of a folder
/// starts from it, so only what changed since that reading is read again.
fn newest_index(repo: &Path, keep: impl Fn(&str) -> bool) -> Option<PathBuf> {
    fs::read_dir(repo).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_str().and_then(|n| n.strip_prefix("index-")).is_some_and(&keep))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// Start a chat's first index of a nested repo or worktree (`index-<chat>-sub-<key>`, `-wt-<key>`) from the newest
/// one another chat made of the same folder.
fn seed_part(repo: &Path, sub_index: &Path) {
    let name = sub_index.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let part = name.find("-sub-").or_else(|| name.find("-wt-")).map(|i| &name[i..]);
    if let Some(from) = part.and_then(|part| newest_index(repo, |n| n.ends_with(part))) { let _ = fs::copy(from, sub_index); }
}

fn index_worktree_to_tree(repo: &Path, dir: &Path, sub_index: &Path, limit: Duration) -> Result<String, String> {
    let lock = PathBuf::from(format!("{}.lock", sub_index.display()));
    let _ = fs::remove_file(&lock);
    if !sub_index.exists() { seed_part(repo, sub_index); }
    match add_all(repo, dir, sub_index, limit) {
        // still reading in the background, holding its lock: leave it be
        Err(why) if why == "slow" => return Err(why),
        Err(why) if fatal(&why) => {
            let _ = fs::remove_file(&lock);
            let _ = fs::remove_file(sub_index);
            return Err(why);
        }
        _ => {}
    }
    let write_lim = limit.max(Duration::from_secs(2));
    git(repo, None, Some(sub_index), &["write-tree"], Some(write_lim)).map(text)
}

fn capture_tree(root: &Path, project: &Path, chat: &str) -> Result<(PathBuf, String), String> {
    let repo = repo_for(root, project);
    {
        let mut resting = RESTING.lock().unwrap();
        if let Some(at) = resting.get(&repo) {
            if at.elapsed() < REST { return Err("resting".into()); }
            resting.remove(&repo);
        }
    }
    ensure(&repo)?;
    let chat = safe_id(chat);
    let (index, lock) = (repo.join(format!("index-{chat}")), repo.join(format!("index-{chat}.lock")));
    let one_at_a_time = index_lock(&index);
    let _turn = one_at_a_time.lock().unwrap_or_else(|e| e.into_inner());
    // checked under the chat's lock: a read that went on in the background still holds its index's lock file
    if still_reading(&repo) { return Err("resting".into()); }
    let _ = fs::remove_file(&lock);
    if !index.exists() {
        let newest = newest_index(&repo, |n| !n.contains("-sub-") && !n.contains("-wt-") && !n.ends_with(".lock") && !n.ends_with("-merged"));
        if let Some(from) = newest { let _ = fs::copy(from, &index); }
    }
    let started = Instant::now();
    match add_all(&repo, project, &index, LIMIT) {
        // still reading in the background, holding the index's lock; the folder rests until it is done
        Err(why) if why == "slow" => return Err(why),
        Err(why) if fatal(&why) => { let _ = fs::remove_file(&lock); let _ = fs::remove_file(&index); return Err(why); }
        _ => {}
    }
    let rem = || LIMIT.saturating_sub(started.elapsed()).max(Duration::from_secs(2));
    let embedded = embedded_gitlinks(&repo, &index, rem());
    let worktrees = project_linked_worktrees(project, &embedded);
    if embedded.is_empty() && worktrees.is_empty() {
        return Ok((repo.clone(), text(git(&repo, None, Some(&index), &["write-tree"], Some(rem()))?)));
    }

    // Splice nested git repos and linked worktrees into a transient merged index so `index-<chat>` stays pure.
    let merged = repo.join(format!("index-{chat}-merged"));
    let merged_lock = repo.join(format!("index-{chat}-merged.lock"));
    let _ = fs::remove_file(&merged_lock);
    let _ = fs::remove_file(&merged);
    if index.exists() {
        fs::copy(&index, &merged).map_err(|e| e.to_string())?;
    }
    let tree = (|| -> Result<String, String> {
        for sub_rel in &embedded {
            let sub_dir = project.join(sub_rel);
            if !sub_dir.is_dir() || fs::symlink_metadata(&sub_dir).is_ok_and(|m| m.file_type().is_symlink()) {
                continue;
            }
            let sub_idx = repo.join(format!("index-{chat}-sub-{}", short_key(sub_rel)));
            // a part still being read fails the whole picture: one without it would show its files gone
            let sub_tree = match index_worktree_to_tree(&repo, &sub_dir, &sub_idx, rem()) {
                Ok(t) => t,
                Err(why) if why == "slow" => return Err(why),
                Err(_) => continue,
            };
            if !is_sha(&sub_tree) { continue; }
            let _ = git(&repo, Some(project), Some(&merged), &["update-index", "--force-remove", "--", sub_rel], Some(rem()));
            let prefix = format!("--prefix={sub_rel}/");
            let _ = git(&repo, Some(project), Some(&merged), &["read-tree", &prefix, &sub_tree], Some(rem()));
        }
        for (wt_name, wt_dir) in &worktrees {
            let wt_idx = repo.join(format!("index-{chat}-wt-{}", short_key(&wt_dir.to_string_lossy())));
            let wt_tree = match index_worktree_to_tree(&repo, wt_dir, &wt_idx, rem()) {
                Ok(t) => t,
                Err(why) if why == "slow" => return Err(why),
                Err(_) => continue,
            };
            if !is_sha(&wt_tree) { continue; }
            let prefix = format!("--prefix={WORKTREE_PREFIX}{wt_name}/");
            let _ = git(&repo, Some(project), Some(&merged), &["read-tree", &prefix, &wt_tree], Some(rem()));
        }
        git(&repo, None, Some(&merged), &["write-tree"], Some(rem())).map(text)
    })();
    let _ = fs::remove_file(&merged);
    let _ = fs::remove_file(&merged_lock);
    Ok((repo, tree?))
}

fn commit_tree(repo: &Path, chat: &str, n: u64, tree: &str, which: &str, parent: Option<&str>) -> Result<String, String> {
    let label = format!("{chat} turn {n} {which}");
    let mut args = vec!["commit-tree", tree, "-m", label.as_str()];
    if let Some(p) = parent { args.extend(["-p", p]); }
    let commit = text(git(repo, None, None, &args, Some(Duration::from_secs(10)))?);
    if !is_sha(&commit) { return Err("no commit".into()); }
    git(repo, None, None, &["update-ref", &format!("refs/fridae/{chat}/{n}"), &commit], Some(Duration::from_secs(10)))?;
    Ok(commit)
}

/// Take a snapshot of `project` for chat `chat`'s turn `n` under `root`.
#[cfg(test)]
pub fn snapshot(root: &Path, project: &Path, chat: &str, n: u64, parent: Option<&str>) -> Result<Snap, String> {
    let (repo, tree) = capture_tree(root, project, chat)?;
    let commit = commit_tree(&repo, chat, n, &tree, if parent.is_some() { "after" } else { "before" }, parent)?;
    if TAKEN.fetch_add(1, Ordering::Relaxed) % GC_EVERY == GC_EVERY - 1 {
        let repo = repo.clone();
        thread::spawn(move || { let _ = git(&repo, None, None, &["gc", "--auto", "--quiet"], Some(Duration::from_secs(600))); });
    }
    Ok(Snap { repo, commit, tree })
}

fn fields(raw: &[u8]) -> Vec<String> {
    raw.split(|b| *b == 0).filter(|f| !f.is_empty()).map(|f| String::from_utf8_lossy(f).into_owned()).collect()
}

/// Files differing between two commits in `repo`, with added/deleted line counts.
pub fn changes(repo: &Path, before: &str, after: &str) -> Result<Vec<Change>, String> {
    let raw_out = git(repo, None, None, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", "--raw", "--numstat", "-z", before, after], Some(Duration::from_secs(30)))?;
    let raw_text = String::from_utf8_lossy(&raw_out);
    let (mut entries, mut counts) = (Vec::new(), HashMap::new());
    let mut iter = raw_text.split_terminator('\0');
    while let Some(row) = iter.next() {
        if row.is_empty() { continue; }
        if row.starts_with(':') {
            let code = row.rsplit(' ').next().unwrap_or("").chars().next().unwrap_or('M');
            let (old, path) = if matches!(code, 'R' | 'C') {
                (iter.next().map(str::to_string), iter.next().unwrap_or("").to_string())
            } else { (None, iter.next().unwrap_or("").to_string()) };
            let status = match code { 'A' | 'C' => 'A', 'D' => 'D', 'R' => 'R', _ => 'M' };
            entries.push((old.filter(|_| status == 'R'), path, status));
        } else {
            let mut parts = row.splitn(3, '\t');
            let (Some(a), Some(d), Some(p)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let path = if p.is_empty() { let _ = iter.next(); iter.next().unwrap_or("").to_string() } else { p.to_string() };
            counts.insert(path, (a.parse().ok(), d.parse().ok()));
        }
    }
    Ok(entries.into_iter().map(|(old, path, status)| {
        let (add, del) = counts.get(&path).copied().unwrap_or((None, None));
        Change { old, path, status, add, del }
    }).collect())
}

/// Build the `changes` event payload for a turn, or None when nothing changed.
pub fn event(n: u64, before: &Snap, after: &Snap) -> Option<Value> {
    if before.tree == after.tree { return None; }
    let files = changes(&after.repo, &before.commit, &after.commit).ok()?;
    if files.is_empty() { return None; }
    let more = files.len().saturating_sub(MAX_FILES);
    let mut ev = json!({"turn": n, "before": before.commit, "after": after.commit, "files": files.iter().take(MAX_FILES).map(Change::json).collect::<Vec<_>>()});
    if more > 0 { ev["more"] = json!(more); }
    Some(ev)
}

fn usable(project: Option<&str>) -> Option<PathBuf> {
    let p = PathBuf::from(project?.trim());
    (p.is_dir() && !too_wide(&p) && crate::projects::git_installed()).then_some(p)
}

fn wait_gate(pair: &(Mutex<bool>, Condvar)) {
    let mut done = pair.0.lock().unwrap();
    while !*done { done = pair.1.wait(done).unwrap(); }
}

fn await_in_flight(chat: &str) {
    let gate = IN_FLIGHT.lock().unwrap().get(chat).cloned();
    if let Some(pair) = gate { wait_gate(&pair); }
}

/// Capture the pre-turn tree into `PENDING`.
pub fn begin(chat: &str, project: Option<&str>, n: u64) {
    if !cfg!(test) { begin_in(&root(), chat, project, n); }
}

fn begin_in(root: &Path, chat: &str, project: Option<&str>, n: u64) {
    PENDING.lock().unwrap().remove(chat);
    MISSED.lock().unwrap().remove(chat);
    let Some(project) = usable(project) else { return };
    match capture_tree(root, &project, chat) {
        Ok((repo, before_tree)) => { PENDING.lock().unwrap().insert(chat.into(), Pending { repo, project, n, before_tree }); }
        Err(why) => { MISSED.lock().unwrap().insert(chat.into(), (n, why)); }
    }
}

/// The record of a turn whose files could not be pictured: no files, and why, so the Changes view can say so
/// rather than "nothing changed". (Older windows skip it: it has no files.)
fn missed(n: u64, why: &str) -> Value {
    json!({"turn": n, "files": [], "missed": if why == "slow" || why == "resting" { "slow" } else { "failed" }})
}

/// Run `EFFECTS.await_pending` + `begin` asynchronously so AI launch never blocks on git indexing.
pub fn begin_async(chat: &str, project: Option<&str>, n: u64) {
    if cfg!(test) { return; }
    let (chat_s, proj_s) = (chat.to_string(), project.map(str::to_string));
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let prev = IN_FLIGHT.lock().unwrap().insert(chat_s.clone(), pair.clone());
    thread::spawn(move || {
        if let Some(old) = prev { wait_gate(&old); }
        crate::orchestrator::EFFECTS.await_pending(&chat_s);
        begin(&chat_s, proj_s.as_deref(), n);
        let mut map = IN_FLIGHT.lock().unwrap();
        if map.get(&chat_s).is_some_and(|p| Arc::ptr_eq(p, &pair)) { map.remove(&chat_s); }
        drop(map);
        *pair.0.lock().unwrap() = true;
        pair.1.notify_all();
    });
}

/// Whether a chat currently has an in-flight turn snapshot waiting for `end()`.
pub fn has_pending(chat: &str) -> bool {
    PENDING.lock().unwrap().contains_key(chat) || IN_FLIGHT.lock().unwrap().contains_key(chat) || MISSED.lock().unwrap().contains_key(chat)
}

fn norm_dir(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| {
        let mut out = PathBuf::new();
        for c in p.components() {
            match c { Component::ParentDir => { out.pop(); } Component::CurDir => {} other => out.push(other) }
        }
        out
    })
}

/// Whether restoring files in `project` has no containment overlap with any directory in `active_dirs`.
pub fn is_restore_isolated(project: &Path, active_dirs: &[PathBuf]) -> bool {
    let target = norm_dir(project);
    !active_dirs.iter().any(|dir| { let active = norm_dir(dir); target.starts_with(&active) || active.starts_with(&target) })
}

/// Finish a turn's snapshot; commits before/after only if the tree changed.
pub fn end(chat: &str) -> Option<Value> {
    await_in_flight(chat);
    let Some(Pending { repo, project, n, before_tree }) = PENDING.lock().unwrap().remove(chat) else {
        return MISSED.lock().unwrap().remove(chat).map(|(n, why)| missed(n, &why));
    };
    end_in(&root(), repo, &project, chat, n, before_tree)
}

fn end_in(root: &Path, repo: PathBuf, project: &Path, chat: &str, n: u64, before_tree: String) -> Option<Value> {
    let (after_repo, after_tree) = match capture_tree(root, project, chat) {
        Ok(got) => got,
        Err(why) => return Some(missed(n, &why)),
    };
    if before_tree == after_tree { return None; }
    let before_commit = commit_tree(&repo, chat, n, &before_tree, "before", None).ok()?;
    let after_commit = commit_tree(&after_repo, chat, n, &after_tree, "after", Some(&before_commit)).ok()?;
    crate::projects::invalidate_git_state(project);
    event(n, &Snap { repo, commit: before_commit, tree: before_tree }, &Snap { repo: after_repo, commit: after_commit, tree: after_tree })
}

/// Drop a pending snapshot when a turn ends before running.
pub fn forget(chat: &str) { await_in_flight(chat); PENDING.lock().unwrap().remove(chat); MISSED.lock().unwrap().remove(chat); }

/// Next turn number for a chat's log.
pub fn next_turn<'a>(log: impl IntoIterator<Item = &'a Value>) -> u64 {
    log.into_iter().filter(|e| e["kind"] == "changes").filter_map(|e| e["turn"].as_u64()).max().unwrap_or(0) + 1
}

fn hunks(chunk: &[&str]) -> String {
    chunk.iter().position(|l| l.starts_with("@@")).map_or_else(String::new, |at| chunk[at..].join("\n"))
}

/// GET /api/changes: changed files and diffs between two snapshot commits.
pub fn api(project: Option<&str>, before: &str, after: &str) -> Value {
    if !is_sha(before) || !is_sha(after) { return err_json("Those changes could not be found."); }
    let (before, after) = (before.to_ascii_lowercase(), after.to_ascii_lowercase());
    match find_repo(&root(), project, &before, &after) {
        Some(repo) => diff_files(&repo, &before, &after),
        None => err_json("The changes from this chat are no longer kept on this computer."),
    }
}

fn find_repo(root: &Path, project: Option<&str>, before: &str, after: &str) -> Option<PathBuf> {
    let first = project.map(|p| repo_for(root, Path::new(p)));
    let mut all: Vec<_> = fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "git") && p.join("HEAD").is_file()).collect();
    if let Some(f) = &first { all.retain(|p| p != f); all.insert(0, f.clone()); }
    let has = |repo: &Path, sha: &str| git(repo, None, None, &["cat-file", "-e", &format!("{sha}^{{commit}}")], Some(Duration::from_secs(10))).is_ok();
    all.into_iter().filter(|r| r.join("HEAD").is_file()).find(|r| has(r, before) && has(r, after))
}

/// Changed files with unified diffs between two commits of `repo`.
pub fn diff_files(repo: &Path, before: &str, after: &str) -> Value {
    let Ok(files) = changes(repo, before, after) else { return err_json("The changes could not be read."); };
    let patch_bytes = git(repo, None, None, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", "-U3", before, after], Some(Duration::from_secs(60))).unwrap_or_default();
    let patch = String::from_utf8_lossy(&patch_bytes);
    let mut chunks: Vec<Vec<&str>> = Vec::new();
    for line in patch.split('\n') {
        if line.starts_with("diff --git ") { chunks.push(vec![line]); }
        else if let Some(c) = chunks.last_mut() { c.push(line); }
    }
    if chunks.last().is_some_and(|c| c.last() == Some(&"")) { chunks.last_mut().unwrap().pop(); }
    let ends_with = |c: &Vec<&str>, path: &str| c.first().is_some_and(|h| h.ends_with(&format!(" b/{path}")));
    let out: Vec<_> = files.iter().enumerate().map(|(i, f)| {
        let chunk = chunks.get(i).filter(|c| ends_with(c, &f.path) || !chunks.iter().any(|c| ends_with(c, &f.path)))
            .or_else(|| chunks.iter().find(|c| ends_with(c, &f.path)));
        let binary = f.add.is_none() && f.del.is_none();
        let diff = if binary { String::new() } else { chunk.map(|c| hunks(c)).unwrap_or_default() };
        let lines = f.add.unwrap_or(0) + f.del.unwrap_or(0);
        let big = !binary && (lines as usize > BIG_LINES || diff.len() > BIG_BYTES || diff.lines().count() > BIG_LINES || (chunk.is_none() && lines > 0));
        let mut v = f.json();
        (v["binary"], v["big"], v["diff"]) = (json!(binary), json!(big), json!(if big { "" } else { &diff }));
        v
    }).collect();
    json!({"ok": true, "files": out})
}

/// The folder a saved chat works in, from SQLite metadata: its project's, or the copy in its own worktree.
pub fn saved_project(chat: &str) -> Option<String> {
    let rec = crate::chat_db::ChatDb::shared().read_meta(chat)?;
    if let Some(tv) = rec.tree_json.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok())
        && let Some(t) = crate::chat_tree::ChatTree::read(&tv)
    {
        return Some(t.folder().display().to_string());
    }
    rec.project
}

#[derive(Clone, Debug, PartialEq)]
struct Kept { bytes: Vec<u8>, exec: bool }
struct Undo { project: PathBuf, files: Vec<(String, Option<Kept>)> }

fn undo_bytes(u: &Undo) -> usize { u.files.iter().map(|(_, k)| k.as_ref().map_or(0, |x| x.bytes.len())).sum() }

fn plain_rel(rel: &str) -> bool {
    !rel.is_empty() && rel.len() < 4096 && !rel.contains('\0') && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

fn nested_git_dirs(project: &Path) -> Vec<String> {
    fs::read_dir(project)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.is_dir() && p.join(".git").exists() && !fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                e.file_name().into_string().ok()
            } else {
                None
            }
        })
        .take(MAX_NESTED_REPOS)
        .collect()
}

fn inside(project: &Path, rel: &str) -> Result<PathBuf, String> {
    if !plain_rel(rel) { return Err("That file is outside the project.".into()); }
    if let Some(rest) = rel.strip_prefix(WORKTREE_PREFIX)
        && let Some((wt_name, inner)) = rest.split_once('/')
        && !project.join(WORKTREE_PREFIX).exists()
    {
        let embedded = nested_git_dirs(project);
        if let Some((_, wt_dir)) = project_linked_worktrees(project, &embedded).into_iter().find(|(n, _)| n == wt_name) {
            return inside_root(&wt_dir, inner);
        }
    }
    inside_root(project, rel)
}

fn inside_root(base: &Path, rel: &str) -> Result<PathBuf, String> {
    if !plain_rel(rel) { return Err("That file is outside the project.".into()); }
    let root = base.canonicalize().map_err(|_| "The project's folder isn't there any more.".to_string())?;
    let mut at = root.clone();
    let parts: Vec<_> = Path::new(rel).components().collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part.as_os_str());
        let Ok(meta) = fs::symlink_metadata(&at) else { continue };
        if meta.file_type().is_symlink() { return Err("That file is reached through a link, so it isn't changed here.".into()); }
        if i + 1 < parts.len() && !meta.is_dir() { return Err("That file's folder is a file now.".into()); }
        if i + 1 == parts.len() && meta.is_dir() { return Err("That is a folder now, not a file.".into()); }
    }
    if !at.starts_with(&root) { return Err("That file is outside the project.".into()); }
    Ok(at)
}

fn kept_now(at: &Path) -> Result<Option<Kept>, String> {
    match fs::symlink_metadata(at) {
        Err(_) => Ok(None),
        Ok(m) if !m.is_file() => Err("That isn't a plain file, so it isn't changed here.".into()),
        Ok(m) => {
            #[cfg(unix)]
            let exec = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let exec = false;
            if m.len() > MOST_READ { return Err("That file is too big to put back from here.".into()); }
            Ok(Some(Kept { bytes: fs::read(at).map_err(|e| format!("The file couldn't be read: {e}"))?, exec }))
        }
    }
}

fn kept_in(repo: &Path, commit: &str, rel: &str) -> Result<Option<Kept>, String> {
    let limit = Some(Duration::from_secs(20));
    let row = git(repo, None, None, &["--literal-pathspecs", "ls-tree", "-z", commit, "--", rel], limit).map_err(|_| "The changes from this chat are no longer kept on this computer.".to_string())?;
    let Some(row) = fields(&row).into_iter().find(|r| r.split_once('\t').is_some_and(|(_, p)| p == rel)) else { return Ok(None) };
    let mut head = row.split('\t').next().unwrap_or("").split(' ');
    let (mode, kind, sha) = (head.next().unwrap_or(""), head.next().unwrap_or(""), head.next().unwrap_or(""));
    if kind != "blob" || !matches!(mode, "100644" | "100755") || !is_sha(sha) {
        return Err("That file was a link or another project, so it isn't put back.".into());
    }
    if text(git(repo, None, None, &["cat-file", "-s", sha], limit)?).parse().unwrap_or(u64::MAX) > MOST_READ {
        return Err("That file is too big to put back from here.".into());
    }
    Ok(Some(Kept { bytes: git(repo, None, None, &["cat-file", "blob", sha], limit)?, exec: mode == "100755" }))
}

fn write_kept(at: &Path, what: Option<&Kept>) -> Result<(), String> {
    let Some(k) = what else {
        return match fs::remove_file(at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("The file couldn't be removed: {e}")),
            _ => Ok(()),
        };
    };
    if let Ok(meta) = fs::symlink_metadata(at) && meta.file_type().is_symlink() {
        return Err("Refusing to follow a link inside the project.".into());
    }
    let dir = at.parent().ok_or("no folder")?;
    fs::create_dir_all(dir).map_err(|e| format!("The file's folder couldn't be made: {e}"))?;
    let name = at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.fridae-{}", crate::remote_common::random_hex(4)));
    let wrote = (|| {
        fs::write(&tmp, &k.bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::symlink_metadata(at).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o644);
            fs::set_permissions(&tmp, fs::Permissions::from_mode(if k.exec { mode | 0o111 } else { mode & !0o111 }))?;
        }
        fs::rename(&tmp, at)
    })();
    if let Err(e) = wrote { let _ = fs::remove_file(&tmp); return Err(format!("The file couldn't be written: {e}")); }
    Ok(())
}

fn write_all(project: &Path, files: &[(String, Option<Kept>)], was: &[(String, Option<Kept>)]) -> Result<(), String> {
    for (i, (rel, what)) in files.iter().enumerate() {
        if let Err(why) = inside(project, rel).and_then(|at| write_kept(&at, what.as_ref())) {
            for (rel, old) in was.iter().take(i) {
                if let Ok(at) = inside(project, rel) { let _ = write_kept(&at, old.as_ref()); }
            }
            return Err(why);
        }
    }
    Ok(())
}

/// POST /api/changes/revert: revert changed file(s) to their state in `before`, returning an undo token.
pub fn revert(project: Option<&str>, before: &str, after: &str, paths: &[String]) -> Value {
    revert_in(&root(), project, before, after, paths)
}

fn revert_in(root: &Path, project: Option<&str>, before: &str, after: &str, paths: &[String]) -> Value {
    if !is_sha(before) || !is_sha(after) || paths.is_empty() || paths.len() > 2 { return err_json("Those changes could not be found."); }
    let Some(project) = project.map(PathBuf::from).filter(|p| p.is_dir()) else { return err_json("This chat's project folder isn't there any more.") };
    if paths.iter().any(|p| !plain_rel(p)) { return err_json("That file is outside the project."); }
    let (before, after) = (before.to_ascii_lowercase(), after.to_ascii_lowercase());
    let Some(repo) = find_repo(root, project.to_str(), &before, &after) else { return err_json("The changes from this chat are no longer kept on this computer.") };
    let mut args = vec!["--literal-pathspecs", "diff", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--name-only", "-z", &before, &after, "--"];
    args.extend(paths.iter().map(String::as_str));
    let Ok(out) = git(&repo, None, None, &args, Some(Duration::from_secs(30))) else { return err_json("The changes could not be read."); };
    let changed = fields(&out);
    if let Some(p) = paths.iter().find(|p| !changed.contains(p)) { return err_json(&format!("{p} wasn't changed here, so there is nothing to put back.")); }
    let (mut was, mut then) = (Vec::new(), Vec::new());
    for rel in paths {
        let now = match inside(&project, rel).and_then(|at| kept_now(&at)) { Ok(k) => k, Err(why) => return err_json(&why) };
        let old = match kept_in(&repo, &before, rel) { Ok(k) => k, Err(why) => return err_json(&why) };
        was.push((rel.clone(), now));
        then.push((rel.clone(), old));
    }
    if let Err(why) = write_all(&project, &then, &was) { return err_json(&why); }
    let token = crate::remote_common::random_hex(12);
    let mut undos = UNDOS.lock().unwrap_or_else(|e| e.into_inner());
    undos.push((token.clone(), Undo { project, files: was }));
    let over = undos.len().saturating_sub(UNDOS_KEPT);
    undos.drain(..over);
    let mut total: usize = undos.iter().map(|(_, u)| undo_bytes(u)).sum();
    while undos.len() > 1 && total > UNDOS_MAX_BYTES { total -= undo_bytes(&undos.remove(0).1); }
    json!({"ok": true, "undo": token})
}

/// POST /api/changes/put-back: undo a previous revert by token.
pub fn put_back(project: Option<&str>, token: &str) -> Value {
    let taken = {
        let mut undos = UNDOS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = undos.iter().position(|(t, _)| !token.is_empty() && t == token) else { return err_json("That can't be put back any more.") };
        let same = |a: &Path, b: &str| a.canonicalize().ok().is_some_and(|a| Path::new(b).canonicalize().ok().is_some_and(|b| a == b));
        if !project.is_some_and(|p| same(&undos[at].1.project, p)) { return err_json("That can't be put back any more."); }
        undos.remove(at)
    };
    let mut now = Vec::new();
    for (rel, _) in &taken.1.files {
        match inside(&taken.1.project, rel).and_then(|at| kept_now(&at)) {
            Ok(k) => now.push((rel.clone(), k)),
            Err(why) => { UNDOS.lock().unwrap_or_else(|e| e.into_inner()).push(taken); return err_json(&why); }
        }
    }
    if let Err(why) = write_all(&taken.1.project, &taken.1.files, &now) {
        UNDOS.lock().unwrap_or_else(|e| e.into_inner()).push(taken);
        return err_json(&why);
    }
    json!({"ok": true})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(name: &str) -> PathBuf {
        let d = paths::test_dir(&format!("turns-{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn plain_git(dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.args(crate::projects::GIT_SAFE).args(args).current_dir(dir).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_NAME", "T").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "T").env("GIT_COMMITTER_EMAIL", "t@t");
        let o = cmd.run_output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    /// Every file under a folder with its bytes, so a test can tell nothing in it changed.
    fn contents(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push((p.clone(), fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    #[cfg(unix)]
    #[test]
    fn a_long_output_is_cut_but_read_to_its_end_so_git_never_fails_on_it() {
        let mut child = Command::new("sh").args(["-c", "head -c 2000000 /dev/zero"]).stdout(Stdio::piped()).spawn().unwrap();
        let out = read_most(child.stdout.take().unwrap(), 1000);
        assert_eq!(out.len(), 1000);
        assert!(child.wait().unwrap().success(), "the writer was not ended by a closed pipe");
    }

    #[test]
    fn a_broken_index_gives_no_picture_and_the_next_one_reads_the_project_afresh() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("broken-index");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("a.lua"), "one\n").unwrap();
        let first = snapshot(&root, &proj, "c", 1, None).unwrap();
        fs::write(repo_for(&root, &proj).join("index-c"), "garbage").unwrap();
        assert!(snapshot(&root, &proj, "c", 1, Some(&first.commit)).is_err(), "no picture from a broken index");
        let again = snapshot(&root, &proj, "c", 2, None).unwrap();
        assert_eq!(again.tree, first.tree, "the project read afresh");
    }

    #[test]
    fn a_chats_pictures_taken_at_once_all_come_out_whole() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("at-once");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        for i in 0..40 {
            fs::write(proj.join(format!("f{i}.lua")), format!("return {i}\n")).unwrap();
        }
        let first = snapshot(&root, &proj, "c", 1, None).unwrap();
        let takes: Vec<_> = (0..4).map(|n| {
            let (root, proj) = (root.clone(), proj.clone());
            thread::spawn(move || snapshot(&root, &proj, "c", 2 + n, None))
        }).collect();
        for t in takes {
            assert_eq!(t.join().unwrap().unwrap().tree, first.tree);
        }
    }

    #[test]
    fn a_folder_that_is_no_repository_shows_its_changes() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("plain");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(proj.join("src")).unwrap();
        fs::write(proj.join("src/a.lua"), "one\ntwo\nthree\n").unwrap();
        fs::write(proj.join("gone.txt"), "bye\n").unwrap();
        fs::write(proj.join("old_name.lua"), "local x = 1\nlocal y = 2\nlocal z = 3\nreturn x + y + z\n").unwrap();
        fs::write(proj.join("pic.png"), [0u8, 1, 2, 0, 255, 0]).unwrap();
        let before = snapshot(&root, &proj, "chat1", 1, None).unwrap();
        fs::write(proj.join("src/a.lua"), "one\n2\nthree\nfour\n").unwrap();
        fs::remove_file(proj.join("gone.txt")).unwrap();
        fs::write(proj.join("new.txt"), "hello\n").unwrap();
        fs::rename(proj.join("old_name.lua"), proj.join("new_name.lua")).unwrap();
        fs::write(proj.join("pic.png"), [9u8, 0, 0, 7]).unwrap();
        let after = snapshot(&root, &proj, "chat1", 1, Some(&before.commit)).unwrap();
        let ev = event(1, &before, &after).unwrap();
        assert_eq!(ev["turn"], 1);
        assert_eq!(ev["before"], before.commit.as_str());
        let files = ev["files"].as_array().unwrap();
        let find = |p: &str| files.iter().find(|f| f["path"] == p).unwrap_or_else(|| panic!("{p} in {files:?}")).clone();
        let a = find("src/a.lua");
        assert_eq!((a["status"].as_str(), a["add"].as_u64(), a["del"].as_u64()), (Some("M"), Some(2), Some(1)));
        assert!(a.get("old").is_none());
        assert_eq!(find("gone.txt")["status"], "D");
        assert_eq!(find("new.txt")["status"], "A");
        let r = find("new_name.lua");
        assert_eq!((r["status"].as_str(), r["old"].as_str()), (Some("R"), Some("old_name.lua")));
        let pic = find("pic.png");
        assert!(pic["add"].is_null() && pic["del"].is_null(), "a binary file has no line counts: {pic}");
        assert!(ev.get("more").is_none());

        // the diff the window asks for: from the first hunk on, and none for the binary file
        let got = diff_files(&before.repo, &before.commit, &after.commit);
        assert_eq!(got["ok"], true);
        let files = got["files"].as_array().unwrap();
        let a = files.iter().find(|f| f["path"] == "src/a.lua").unwrap();
        let diff = a["diff"].as_str().unwrap();
        assert!(diff.starts_with("@@ "), "{diff}");
        assert!(diff.contains("-two") && diff.contains("+2") && diff.contains("+four"), "{diff}");
        assert!(!diff.contains("diff --git") && !diff.contains("+++") && !diff.contains("index "), "{diff}");
        assert_eq!((a["binary"].as_bool(), a["big"].as_bool()), (Some(false), Some(false)));
        let pic = files.iter().find(|f| f["path"] == "pic.png").unwrap();
        assert_eq!((pic["binary"].as_bool(), pic["diff"].as_str()), (Some(true), Some("")));
        let n = files.iter().find(|f| f["path"] == "new.txt").unwrap();
        assert_eq!(n["diff"], "@@ -0,0 +1 @@\n+hello");

        // nothing changed: no event
        let again = snapshot(&root, &proj, "chat1", 2, None).unwrap();
        let same = snapshot(&root, &proj, "chat1", 2, Some(&again.commit)).unwrap();
        assert!(event(2, &again, &same).is_none());
        // the pictures are in the app's folder, never in the project
        assert!(before.repo.starts_with(&root));
        assert!(!proj.join(".git").exists());
    }

    #[test]
    fn the_users_own_git_is_never_touched() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("own-git");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        plain_git(&proj, &["init", "-q", "-b", "main"]);
        fs::write(proj.join("a.txt"), "a\n").unwrap();
        plain_git(&proj, &["add", "-A"]);
        plain_git(&proj, &["commit", "-q", "-m", "first"]);
        fs::write(proj.join("a.txt"), "a changed, not staged\n").unwrap();
        fs::write(proj.join("b.txt"), "untracked\n").unwrap();
        let head = plain_git(&proj, &["rev-parse", "HEAD"]);
        let refs = plain_git(&proj, &["for-each-ref"]);
        let status = plain_git(&proj, &["status", "--porcelain"]);
        let index_time = fs::metadata(proj.join(".git/index")).unwrap().modified().unwrap();
        let before_all = contents(&proj);
        thread::sleep(Duration::from_millis(1100)); // a second, so a rewritten index would show a newer time

        let before = snapshot(&root, &proj, "c", 1, None).unwrap();
        fs::write(proj.join("b.txt"), "untracked, changed by the turn\n").unwrap();
        let after = snapshot(&root, &proj, "c", 1, Some(&before.commit)).unwrap();
        let ev = event(1, &before, &after).unwrap();
        let files = ev["files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0]["path"], "b.txt");
        fs::write(proj.join("b.txt"), "untracked\n").unwrap();

        assert_eq!(plain_git(&proj, &["rev-parse", "HEAD"]), head);
        assert_eq!(plain_git(&proj, &["for-each-ref"]), refs);
        assert_eq!(fs::metadata(proj.join(".git/index")).unwrap().modified().unwrap(), index_time);
        assert_eq!(plain_git(&proj, &["status", "--porcelain"]), status);
        assert_eq!(plain_git(&proj, &["symbolic-ref", "HEAD"]), "refs/heads/main");
        // nothing was written in the project, its .git included (b.txt was put back above)
        assert_eq!(contents(&proj).into_iter().filter(|(p, _)| !p.ends_with("index")).collect::<Vec<_>>(), before_all.into_iter().filter(|(p, _)| !p.ends_with("index")).collect::<Vec<_>>());
    }

    #[test]
    fn gitignore_and_the_apps_own_folders_are_left_out() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("ignore");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(proj.join("build")).unwrap();
        fs::create_dir_all(proj.join("node_modules/x")).unwrap();
        fs::create_dir_all(proj.join(".fridae")).unwrap();
        fs::write(proj.join(".gitignore"), "build/\n*.log\n").unwrap();
        fs::write(proj.join("keep.txt"), "1\n").unwrap();
        let before = snapshot(&root, &proj, "c", 1, None).unwrap();
        fs::write(proj.join("build/out.bin"), "x").unwrap();
        fs::write(proj.join("debug.log"), "x").unwrap();
        fs::write(proj.join("node_modules/x/i.js"), "x").unwrap();
        fs::write(proj.join(".fridae/notes.md"), "x").unwrap();
        fs::write(proj.join("keep.txt"), "2\n").unwrap();
        let after = snapshot(&root, &proj, "c", 1, Some(&before.commit)).unwrap();
        let ev = event(1, &before, &after).unwrap();
        let paths: Vec<&str> = ev["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(paths, vec!["keep.txt"]);
    }

    #[test]
    fn a_huge_diff_is_marked_big_and_not_sent() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("big");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("small.txt"), "a\n").unwrap();
        let before = snapshot(&root, &proj, "c", 1, None).unwrap();
        let long: String = (0..4000).map(|i| format!("line {i}\n")).collect();
        fs::write(proj.join("long.txt"), long).unwrap();
        fs::write(proj.join("small.txt"), "b\n").unwrap();
        let after = snapshot(&root, &proj, "c", 1, Some(&before.commit)).unwrap();
        let got = diff_files(&before.repo, &before.commit, &after.commit);
        let files = got["files"].as_array().unwrap();
        let long = files.iter().find(|f| f["path"] == "long.txt").unwrap();
        assert_eq!((long["big"].as_bool(), long["diff"].as_str(), long["add"].as_u64()), (Some(true), Some(""), Some(4000)));
        let small = files.iter().find(|f| f["path"] == "small.txt").unwrap();
        assert_eq!((small["big"].as_bool(), small["diff"].as_str()), (Some(false), Some("@@ -1 +1 @@\n-a\n+b")));
    }

    #[test]
    fn the_changes_route_checks_what_it_is_given() {
        assert_eq!(api(None, "abc", &"0".repeat(40))["ok"], false);
        assert_eq!(api(None, &"0".repeat(40), "../../etc")["ok"], false);
        let missing = api(Some("/nowhere/at/all"), &"a".repeat(40), &"b".repeat(40));
        assert_eq!(missing["ok"], false);
        assert!(missing["error"].as_str().unwrap().contains("no longer kept"));
        assert!(is_sha(&"aB".repeat(20)) && !is_sha("abc"));
    }

    /// A project with a turn's two pictures: a.lua changed, new.txt added, gone.txt deleted, old.lua renamed.
    fn reverted_project(name: &str) -> (PathBuf, PathBuf, Snap, Snap) {
        let base = fresh(name);
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(proj.join("src")).unwrap();
        fs::write(proj.join("src/a.lua"), "one\ntwo\n").unwrap();
        fs::write(proj.join("gone.txt"), "bye\n").unwrap();
        fs::write(proj.join("old.lua"), "local x = 1\nlocal y = 2\nreturn x + y\n").unwrap();
        fs::write(proj.join("same.txt"), "untouched\n").unwrap();
        let before = snapshot(&root, &proj, "c", 1, None).unwrap();
        fs::write(proj.join("src/a.lua"), "one\n2\nthree\n").unwrap();
        fs::write(proj.join("new.txt"), "hello\n").unwrap();
        fs::remove_file(proj.join("gone.txt")).unwrap();
        fs::rename(proj.join("old.lua"), proj.join("new.lua")).unwrap();
        let after = snapshot(&root, &proj, "c", 1, Some(&before.commit)).unwrap();
        (root, proj, before, after)
    }

    fn rv(root: &Path, proj: &Path, b: &Snap, a: &Snap, paths: &[&str]) -> Value {
        revert_in(root, proj.to_str(), &b.commit, &a.commit, &paths.iter().map(|p| p.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_file_is_reverted_to_its_turns_before_and_put_back() {
        if !crate::projects::git_installed() {
            return;
        }
        let (root, proj, b, a) = reverted_project("revert");
        let p = proj.to_str();
        // a changed file: as it was before the turn, and put back as the turn left it
        fs::write(proj.join("src/a.lua"), "one\n2\nthree\nand the user's own line\n").unwrap();
        let got = rv(&root, &proj, &b, &a, &["src/a.lua"]);
        assert_eq!(got["ok"], true, "{got}");
        assert_eq!(fs::read_to_string(proj.join("src/a.lua")).unwrap(), "one\ntwo\n");
        assert_eq!(put_back(p, got["undo"].as_str().unwrap())["ok"], true);
        assert_eq!(fs::read_to_string(proj.join("src/a.lua")).unwrap(), "one\n2\nthree\nand the user's own line\n");
        assert_eq!(put_back(p, got["undo"].as_str().unwrap())["ok"], false, "an undo is used once");

        // a new file is removed, and put back
        let got = rv(&root, &proj, &b, &a, &["new.txt"]);
        assert_eq!(got["ok"], true, "{got}");
        assert!(!proj.join("new.txt").exists());
        assert_eq!(put_back(p, got["undo"].as_str().unwrap())["ok"], true);
        assert_eq!(fs::read_to_string(proj.join("new.txt")).unwrap(), "hello\n");

        // a deleted file comes back; a renamed one gets its old name back
        assert_eq!(rv(&root, &proj, &b, &a, &["gone.txt"])["ok"], true);
        assert_eq!(fs::read_to_string(proj.join("gone.txt")).unwrap(), "bye\n");
        let got = rv(&root, &proj, &b, &a, &["old.lua", "new.lua"]);
        assert_eq!(got["ok"], true, "{got}");
        assert!(proj.join("old.lua").is_file() && !proj.join("new.lua").exists());
        assert_eq!(put_back(p, got["undo"].as_str().unwrap())["ok"], true);
        assert!(!proj.join("old.lua").exists() && proj.join("new.lua").is_file());

        // an undo is for its own project only
        let got = rv(&root, &proj, &b, &a, &["src/a.lua"]);
        assert_eq!(put_back(Some("/somewhere/else"), got["undo"].as_str().unwrap())["ok"], false);
        assert_eq!(put_back(p, "")["ok"], false);
    }

    #[test]
    fn a_revert_never_reaches_outside_the_project_or_through_a_link() {
        if !crate::projects::git_installed() {
            return;
        }
        let (root, proj, b, a) = reverted_project("revert-escape");
        let outside = proj.parent().unwrap().join("outside.txt");
        fs::write(&outside, "keep me\n").unwrap();
        for bad in ["../outside.txt", "/etc/hosts", "src/../../outside.txt", "", "./src/a.lua"] {
            let got = rv(&root, &proj, &b, &a, &[bad]);
            assert_eq!(got["ok"], false, "{bad}: {got}");
        }
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep me\n");
        // a file the turn didn't change is never written, even inside the project
        assert_eq!(rv(&root, &proj, &b, &a, &["same.txt"])["ok"], false);
        // nor one in a picture of another project's
        let other = fresh("revert-other").join("proj");
        fs::create_dir_all(&other).unwrap();
        assert_eq!(revert_in(&root, other.to_str(), &b.commit, &a.commit, &["src/a.lua".into()])["ok"], true, "a moved project still finds its pictures");
        assert!(other.join("src/a.lua").is_file(), "written in the project it was asked for, never in another");
        #[cfg(unix)]
        {
            // the file, or a folder above it, swapped for a link out of the project
            fs::remove_file(proj.join("src/a.lua")).unwrap();
            std::os::unix::fs::symlink(&outside, proj.join("src/a.lua")).unwrap();
            assert_eq!(rv(&root, &proj, &b, &a, &["src/a.lua"])["ok"], false);
            fs::remove_file(proj.join("src/a.lua")).unwrap();
            fs::rename(proj.join("src"), proj.join("src-real")).unwrap();
            std::os::unix::fs::symlink(proj.parent().unwrap(), proj.join("src")).unwrap();
            assert_eq!(rv(&root, &proj, &b, &a, &["src/a.lua"])["ok"], false);
            assert!(!proj.parent().unwrap().join("a.lua").exists(), "nothing written through the link");
            assert_eq!(fs::read_to_string(&outside).unwrap(), "keep me\n");
        }
    }

    #[test]
    fn a_changes_event_is_capped_at_300_files() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("many");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("seed.txt"), "s").unwrap();
        let before = snapshot(&root, &proj, "c", 1, None).unwrap();
        for i in 0..305 {
            fs::write(proj.join(format!("f{i:03}.txt")), format!("{i}\n")).unwrap();
        }
        let after = snapshot(&root, &proj, "c", 1, Some(&before.commit)).unwrap();
        let ev = event(1, &before, &after).unwrap();
        assert_eq!(ev["files"].as_array().unwrap().len(), 300);
        assert_eq!(ev["more"], 5);
    }

    #[test]
    fn turn_numbers_follow_the_log_and_wide_folders_are_refused() {
        let log = vec![json!({"kind": "user"}), json!({"kind": "changes", "turn": 4}), json!({"kind": "changes", "turn": 2})];
        assert_eq!(next_turn(&log), 5);
        assert_eq!(next_turn(&[]), 1);
        assert!(too_wide(&paths::home_dir()));
        assert!(too_wide(Path::new("/")));
        assert!(!too_wide(&paths::test_dir("turns-narrow")));
        assert_eq!(safe_id("ab/../c d"), "abcd");
    }

    #[test]
    fn restore_isolation_blocks_overlaps_and_allows_siblings() {
        let base = fresh("restore-iso");
        let (root, child, sibling) = (base.join("proj"), base.join("proj").join("sub"), base.join("proj-two"));
        fs::create_dir_all(&child).unwrap();
        fs::create_dir_all(&sibling).unwrap();

        assert!(is_restore_isolated(&root, &[]));
        assert!(is_restore_isolated(&root, std::slice::from_ref(&sibling)));
        assert!(!is_restore_isolated(&root, std::slice::from_ref(&root)), "exact match is not isolated");
        assert!(!is_restore_isolated(&root, std::slice::from_ref(&child)), "active child blocks parent restore");
        assert!(!is_restore_isolated(&child, std::slice::from_ref(&root)), "active parent blocks child restore");
    }

    #[test]
    fn read_only_turn_skips_commits_and_dirty_turn_commits_before_and_after() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("readonly-fast");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("note.txt"), "before\n").unwrap();

        let p = proj.to_str().unwrap();
        begin_in(&root, "c1", Some(p), 1);
        let pending = PENDING.lock().unwrap().remove("c1").expect("pending captured");
        assert!(end_in(&root, pending.repo, &pending.project, "c1", pending.n, pending.before_tree).is_none(), "read-only turn returns None");
        let repo = repo_for(&root, &proj);
        assert!(!repo.join("refs/fridae").exists(), "read-only turn creates no commit refs");

        begin_in(&root, "c1", Some(p), 1);
        fs::write(proj.join("note.txt"), "after\n").unwrap();
        let pending = PENDING.lock().unwrap().remove("c1").expect("pending captured");
        let ev = end_in(&root, pending.repo, &pending.project, "c1", pending.n, pending.before_tree).expect("dirty turn emits changes");
        assert_eq!(ev["turn"], 1);
        assert!(!ev["files"].as_array().unwrap().is_empty());
        assert!(repo.join("refs/fridae").exists(), "dirty turn creates commit refs");
        let reverted = revert_in(&root, Some(p), ev["before"].as_str().unwrap(), ev["after"].as_str().unwrap(), &["note.txt".into()]);
        assert_eq!(reverted["ok"], true, "{reverted}");
        assert_eq!(fs::read_to_string(proj.join("note.txt")).unwrap(), "before\n");
    }

    #[test]
    fn nested_git_repo_and_linked_worktree_code_changes_are_captured_and_reverted() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("nested-and-worktree");
        let (root, proj, wt) = (base.join("turns"), base.join("proj"), base.join("wt-feature"));
        let sub = proj.join("app");
        fs::create_dir_all(&sub).unwrap();
        fs::write(proj.join("PROJECT.md"), "# Notes\n").unwrap();
        plain_git(&sub, &["init", "-q", "-b", "main"]);
        fs::write(sub.join(".gitignore"), "ignored.log\n").unwrap();
        fs::write(sub.join("main.rs"), "fn main() { println!(\"v1\"); }\n").unwrap();
        plain_git(&sub, &["add", "-A"]);
        plain_git(&sub, &["commit", "-q", "-m", "init"]);
        plain_git(&sub, &["worktree", "add", "-q", "-b", "feat", wt.to_str().unwrap()]);

        let before = snapshot(&root, &proj, "chat-nested", 1, None).unwrap();
        fs::write(proj.join("PROJECT.md"), "# Notes\n- updated\n").unwrap();
        fs::write(sub.join("main.rs"), "fn main() { println!(\"v2\"); }\n").unwrap();
        fs::write(sub.join("ignored.log"), "skip me\n").unwrap();
        fs::write(wt.join("main.rs"), "fn main() { println!(\"wt-v2\"); }\n").unwrap();
        let after = snapshot(&root, &proj, "chat-nested", 1, Some(&before.commit)).unwrap();

        let ev = event(1, &before, &after).expect("turn emitted changes");
        let paths: Vec<&str> = ev["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert!(paths.contains(&"PROJECT.md"), "missing PROJECT.md in {paths:?}");
        assert!(paths.contains(&"app/main.rs"), "missing nested repo code edit in {paths:?}");
        assert!(paths.contains(&"worktree/wt-feature/main.rs"), "missing linked worktree code edit in {paths:?}");
        assert!(!paths.iter().any(|p| p.ends_with("ignored.log")), "nested .gitignore must be honored: {paths:?}");

        let diffs = diff_files(&before.repo, &before.commit, &after.commit);
        let sub_diff = diffs["files"].as_array().unwrap().iter().find(|f| f["path"] == "app/main.rs").unwrap();
        assert!(sub_diff["diff"].as_str().unwrap().contains("+fn main() { println!(\"v2\"); }"), "{sub_diff}");
        let wt_diff = diffs["files"].as_array().unwrap().iter().find(|f| f["path"] == "worktree/wt-feature/main.rs").unwrap();
        assert!(wt_diff["diff"].as_str().unwrap().contains("+fn main() { println!(\"wt-v2\"); }"), "{wt_diff}");

        // Both nested repo and linked worktree files revert cleanly and put back cleanly
        let rv_sub = rv(&root, &proj, &before, &after, &["app/main.rs"]);
        assert_eq!(rv_sub["ok"], true, "{rv_sub}");
        assert_eq!(fs::read_to_string(sub.join("main.rs")).unwrap(), "fn main() { println!(\"v1\"); }\n");
        let rv_wt = rv(&root, &proj, &before, &after, &["worktree/wt-feature/main.rs"]);
        assert_eq!(rv_wt["ok"], true, "{rv_wt}");
        assert_eq!(fs::read_to_string(wt.join("main.rs")).unwrap(), "fn main() { println!(\"v1\"); }\n");
        assert_eq!(put_back(proj.to_str(), rv_wt["undo"].as_str().unwrap())["ok"], true);
        assert_eq!(fs::read_to_string(wt.join("main.rs")).unwrap(), "fn main() { println!(\"wt-v2\"); }\n");
    }

    #[test]
    fn new_files_bigger_than_the_cap_stay_out_of_the_pictures() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("big-files");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(proj.join("art")).unwrap();
        fs::write(proj.join("small.txt"), "hi\n").unwrap();
        let big = vec![7u8; (BIG_FILE + 1) as usize];
        let (big_odd, small_odd) = if cfg!(windows) {
            ("big [1] x.bin", "small [1] x.bin")
        } else {
            ("big [1] *x?.bin", "small [1] *x?.bin")
        };
        fs::write(proj.join("art").join(big_odd), &big).unwrap();
        fs::write(proj.join("art").join("big two .wav"), &big).unwrap();
        fs::write(proj.join("art").join(small_odd), b"tiny").unwrap();
        let snap = snapshot(&root, &proj, "c", 1, None).unwrap();
        let repo = repo_for(&root, &proj);
        let names = text(git(&repo, None, None, &["ls-tree", "-r", "--name-only", &snap.tree], None).unwrap());
        assert!(names.contains("small.txt") && names.contains(&format!("art/{small_odd}")), "{names}");
        assert!(!names.contains("big"), "big new files are left out: {names}");
        fs::write(proj.join("small.txt"), "changed\n").unwrap();
        let after = snapshot(&root, &proj, "c", 1, Some(&snap.commit)).unwrap();
        let files = changes(&repo, &snap.commit, &after.commit).unwrap();
        assert_eq!(files.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["small.txt"], "only the edit shows");
    }

    #[test]
    fn a_slow_first_read_goes_on_in_the_background_and_is_kept() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("slow-read");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        for i in 0..200 {
            fs::write(proj.join(format!("f{i}.txt")), format!("{i}\n")).unwrap();
        }
        let repo = repo_for(&root, &proj);
        ensure(&repo).unwrap();
        let index = repo.join("index-c");
        let got = run(git_cmd(&repo, Some(&proj), Some(&index), &["add", "-A", "--ignore-errors"]), Some(Duration::ZERO), Some(&repo));
        assert_eq!(got.unwrap_err(), "slow", "no time to wait: the read goes on in the background");
        let until = Instant::now() + Duration::from_secs(60);
        while still_reading(&repo) {
            assert!(Instant::now() < until, "the background read never finished");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!RESTING.lock().unwrap().contains_key(&repo), "a finished read leaves the folder free");
        let listed = text(git(&repo, None, Some(&index), &["ls-files"], None).unwrap());
        assert_eq!(listed.lines().count(), 200, "the background read was kept: {listed}");

        *READING.lock().unwrap().entry(repo.clone()).or_default() += 1;
        assert_eq!(capture_tree(&root, &proj, "c").unwrap_err(), "resting", "pictures wait while a read goes on");
        read_done(&repo, false);
        assert!(capture_tree(&root, &proj, "c").is_ok());
        *READING.lock().unwrap().entry(repo.clone()).or_default() += 1;
        read_done(&repo, true);
        assert_eq!(capture_tree(&root, &proj, "c").unwrap_err(), "resting", "a failed read leaves the folder resting");
        RESTING.lock().unwrap().remove(&repo);
    }

    #[test]
    fn a_turn_whose_folder_could_not_be_read_says_so() {
        if !crate::projects::git_installed() {
            return;
        }
        let base = fresh("missed");
        let (root, proj) = (base.join("turns"), base.join("proj"));
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("a.txt"), "a\n").unwrap();
        let (repo, p) = (repo_for(&root, &proj), proj.to_str().unwrap());

        RESTING.lock().unwrap().insert(repo.clone(), Instant::now());
        begin_in(&root, "m1", Some(p), 3);
        assert!(has_pending("m1"), "the turn's end still runs, to say it was missed");
        let ev = end("m1").expect("a missed turn is reported");
        assert_eq!((ev["turn"].as_u64(), ev["missed"].as_str(), ev["files"].as_array().map(Vec::len)), (Some(3), Some("slow"), Some(0)), "{ev}");
        assert!(!has_pending("m1"));
        RESTING.lock().unwrap().remove(&repo);

        begin_in(&root, "m1", Some(p), 4);
        let pending = PENDING.lock().unwrap().remove("m1").expect("pending captured");
        RESTING.lock().unwrap().insert(repo.clone(), Instant::now());
        let ev = end_in(&root, pending.repo, &pending.project, "m1", pending.n, pending.before_tree).expect("reported");
        assert_eq!(ev["missed"], "slow", "{ev}");
        RESTING.lock().unwrap().remove(&repo);

        begin_in(&root, "m1", Some(p), 5);
        forget("m1");
        assert!(!has_pending("m1"), "a stopped turn reports nothing");
    }

    #[test]
    fn a_chats_first_reading_starts_from_the_newest_one_of_the_same_folder() {
        let repo = fresh("seed-parts");
        let put = |name: &str, body: &str| { fs::write(repo.join(name), body).unwrap(); thread::sleep(Duration::from_millis(20)); };
        put("index-a-sub-k1", "old sub");
        put("index-b-sub-k1", "new sub");
        put("index-b-wt-k1", "a worktree");
        put("index-b-sub-k2", "another sub");
        put("index-b-sub-k1.lock", "busy");
        put("index-c-merged", "merged");
        put("index-b", "main");
        seed_part(&repo, &repo.join("index-z-sub-k1"));
        assert_eq!(fs::read_to_string(repo.join("index-z-sub-k1")).unwrap(), "new sub");
        seed_part(&repo, &repo.join("index-z-wt-k1"));
        assert_eq!(fs::read_to_string(repo.join("index-z-wt-k1")).unwrap(), "a worktree");
        seed_part(&repo, &repo.join("index-z-wt-k9"));
        assert!(!repo.join("index-z-wt-k9").exists(), "no reading of that folder yet: it starts empty");
        let main = newest_index(&repo, |n| !n.contains("-sub-") && !n.contains("-wt-") && !n.ends_with(".lock") && !n.ends_with("-merged"));
        assert_eq!(main, Some(repo.join("index-b")));
    }
}
