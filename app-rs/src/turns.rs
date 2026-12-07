//! What each turn changed in a chat's project folder: a picture of the folder's files is taken when a turn starts and
//! again when it ends, and the difference goes in the chat as a `changes` event, so the window can show which files
//! the AI touched and how, whether or not the project is a git repository.
//!
//! The pictures live in a git repository of the app's own, one per project folder: `<work>/turns/<key>.git`, where
//! the key is the first 16 hex digits of the SHA-256 of the folder's canonical path. Git is pointed at it with
//! `--git-dir` and at the project with `--work-tree`, and each chat has its own index file in it, so the user's own
//! `.git` (its HEAD, index, refs and branch) is never read or written, and nothing is ever written in the project.
//! The project's .gitignore files still count, as they do for the user's own commits.

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::paths::{self, Start};

/// A picture that takes longer than this is given up: the turn goes on without its changes.
const LIMIT: Duration = Duration::from_secs(15);
/// After a picture was given up, that project gets no more for this long: it is too big to take one on every turn.
const REST: Duration = Duration::from_secs(3600);
/// The most files a `changes` event lists; the rest are counted in its `more`.
const MAX_FILES: usize = 300;
/// One file's diff longer than this is not sent: the window says it is too big to show.
const BIG_LINES: usize = 3000;
const BIG_BYTES: usize = 400_000;
/// The most of a diff that is read at all (the whole chat's changes can be large).
const MOST_READ: u64 = 64 * 1024 * 1024;
/// `git gc --auto` runs after every this many pictures, so the loose objects of many turns are packed now and then.
const GC_EVERY: u32 = 50;
/// What a picture never takes, whatever the project's .gitignore says: the app's own notes, packages, a git folder.
const EXCLUDE: &str = ".fridae/\nnode_modules/\n.git/\n";

/// The "before" picture of each chat's turn under way, by chat id (tree-only until end sees edits).
struct Pending {
    repo: PathBuf,
    project: PathBuf,
    n: u64,
    before_tree: String,
}

static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static IN_FLIGHT: LazyLock<Mutex<HashMap<String, std::sync::Arc<(Mutex<bool>, std::sync::Condvar)>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Projects whose picture took too long, by their snapshot repository, and when that was.
static RESTING: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static TAKEN: AtomicU32 = AtomicU32::new(0);
/// One lock per chat's index: a chat's pictures are taken one at a time (a turn's "after" and the next turn's
/// "before" can meet), so one never takes away the other's git lock file or reads its index half written.
static INDEXES: LazyLock<Mutex<HashMap<PathBuf, std::sync::Weak<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn index_lock(index: &PathBuf) -> std::sync::Arc<Mutex<()>> {
    let mut map = INDEXES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(arc) = map.get(index).and_then(|w| w.upgrade()) {
        return arc;
    }
    map.retain(|_, w| w.strong_count() > 0);
    let arc = std::sync::Arc::new(Mutex::new(()));
    map.insert(index.clone(), std::sync::Arc::downgrade(&arc));
    arc
}

/// One picture: the commit in the snapshot repository and the tree it holds (two pictures with one tree are the same
/// files, whatever their commits).
#[derive(Clone, Debug)]
pub struct Snap {
    pub repo: PathBuf,
    pub commit: String,
    pub tree: String,
}

/// One file a turn changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub old: Option<String>,
    pub status: char,
    /// lines added and removed; None for a binary file
    pub add: Option<u64>,
    pub del: Option<u64>,
}

impl Change {
    fn json(&self) -> Value {
        let mut v = json!({"path": self.path, "status": self.status.to_string(), "add": self.add, "del": self.del});
        if let Some(old) = &self.old {
            v["old"] = json!(old);
        }
        v
    }
}

/// Where the snapshot repositories are.
fn root() -> PathBuf {
    paths::work("turns")
}

/// A name git takes in a ref and a file name: a chat id's letters, digits, `-` and `_` only.
fn safe_id(chat: &str) -> String {
    chat.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect()
}

/// The snapshot repository of a project folder, under `root`.
pub fn repo_for(root: &Path, project: &Path) -> PathBuf {
    let canon = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
    let hash = Sha256::digest(canon.to_string_lossy().as_bytes());
    let key: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    root.join(format!("{key}.git"))
}

/// A folder no picture is taken of: the home folder, a folder above it, or the top of a disk. Its files are the
/// user's whole life, not a project, and hashing them would fill the disk before the time limit stopped it.
fn too_wide(project: &Path) -> bool {
    let canon = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
    let home = paths::home_dir();
    let home = home.canonicalize().unwrap_or(home);
    canon.parent().is_none() || (!home.as_os_str().is_empty() && home.starts_with(&canon))
}

/// A 40-digit commit name, as the window sends them back.
pub fn is_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Git, on the snapshot repository `repo` (and the project as its work tree, with `index` as its index, when given).
/// Started in the project (git reads only there) or in the repository. None of the user's git settings count: no
/// global or system config (no filters, hooks, line-ending changes or other programs of theirs run), and no git
/// variables from the app's own environment. With `limit`, a git still running then is ended: Err("slow").
fn git(repo: &Path, work: Option<&Path>, index: Option<&Path>, args: &[&str], limit: Option<Duration>) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    cmd.args(crate::projects::GIT_SAFE)
        .args(["-c", "safe.directory=*", "-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "-c", "core.quotepath=false"])
        .arg(format!("--git-dir={}", repo.display()));
    if let Some(w) = work {
        cmd.arg(format!("--work-tree={}", w.display())).current_dir(w);
    } else {
        cmd.current_dir(repo);
    }
    cmd.args(args);
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_NAMESPACE", "GIT_INDEX_FILE", "GIT_CEILING_DIRECTORIES"] {
        cmd.env_remove(var);
    }
    if let Some(i) = index {
        cmd.env("GIT_INDEX_FILE", i);
    }
    // a file that is never made: no global settings of the user's (git 2.32 and newer)
    let none = repo.parent().unwrap_or(repo).join("no-global.gitconfig");
    cmd.env("GIT_CONFIG_GLOBAL", none)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GIT_AUTHOR_NAME", "Fridae")
        .env("GIT_AUTHOR_EMAIL", "fridae@localhost")
        .env("GIT_COMMITTER_NAME", "Fridae")
        .env("GIT_COMMITTER_EMAIL", "fridae@localhost");
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    let mut child = cmd.start().map_err(|e| format!("Could not run git: {e}"))?;
    let read = |r: Option<Box<dyn Read + Send>>| thread::spawn(move || r.map(|r| read_most(r, MOST_READ)).unwrap_or_default());
    let out = read(child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let until = limit.map(|l| Instant::now() + l);
    let mut polls: u8 = 0;
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if until.is_none_or(|u| Instant::now() < u) => {
                let step_ms = if polls < 5 {
                    polls += 1;
                    2
                } else {
                    5
                };
                thread::sleep(Duration::from_millis(step_ms));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("slow".into());
            }
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if ok { Ok(out) } else { Err(String::from_utf8_lossy(&err).trim().to_string()) }
}

/// Up to `cap` bytes of a git's output, the rest read and thrown away: a pipe closed early would end git by SIGPIPE,
/// as a failure, and a long diff would then show nothing at all instead of its first files.
fn read_most(mut r: impl Read, cap: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = (&mut r).take(cap).read_to_end(&mut out);
    let _ = std::io::copy(&mut r, &mut std::io::sink());
    out
}

fn text(b: Vec<u8>) -> String {
    String::from_utf8_lossy(&b).trim().to_string()
}

/// The snapshot repository, made the first time it is needed.
fn ensure(repo: &Path) -> Result<(), String> {
    if repo.join("HEAD").is_file() {
        return Ok(());
    }
    let parent = repo.parent().ok_or("no folder")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("git");
    cmd.args(crate::projects::GIT_SAFE).args(["init", "--bare", "-q"]).arg(repo).current_dir(parent).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", parent.join("no-global.gitconfig"));
    cmd.env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    paths::quiet(&mut cmd);
    let made = cmd.run_output().map_err(|e| e.to_string())?;
    if !made.status.success() {
        return Err(String::from_utf8_lossy(&made.stderr).trim().to_string());
    }
    let info = repo.join("info");
    let _ = fs::create_dir_all(&info);
    fs::write(info.join("exclude"), EXCLUDE).map_err(|e| e.to_string())?;
    Ok(())
}

fn capture_tree(root: &Path, project: &Path, chat: &str) -> Result<(PathBuf, String), String> {
    let repo = repo_for(root, project);
    {
        let mut resting = RESTING.lock().unwrap();
        match resting.get(&repo) {
            Some(at) if at.elapsed() < REST => return Err("resting".into()),
            Some(_) => {
                resting.remove(&repo);
            }
            None => {}
        }
    }
    ensure(&repo)?;
    let chat = safe_id(chat);
    let index = repo.join(format!("index-{chat}"));
    let lock = repo.join(format!("index-{chat}.lock"));
    let one_at_a_time = index_lock(&index);
    let _turn = one_at_a_time.lock().unwrap_or_else(|e| e.into_inner());
    // a git ended mid-picture leaves its lock behind; only this chat's pictures use this index, one at a time
    let _ = fs::remove_file(&lock);
    if !index.exists() {
        // a new chat on a project starts from another chat's index, so its first picture reads only what changed
        let newest = fs::read_dir(&repo).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("index-") && !e.file_name().to_string_lossy().ends_with(".lock")).max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
        if let Some(from) = newest {
            let _ = fs::copy(from.path(), &index);
        }
    }
    let started = Instant::now();
    match git(&repo, Some(project), Some(&index), &["add", "-A", "--ignore-errors"], Some(LIMIT)) {
        Err(why) if why == "slow" => {
            let _ = fs::remove_file(&lock);
            RESTING.lock().unwrap().insert(repo, Instant::now());
            return Err(why);
        }
        // git itself failed (a broken index, a full disk): no picture, rather than one of an index that may be
        // stale. A broken index is thrown away, so the next picture reads the project afresh
        Err(why) if why.lines().any(|l| l.starts_with("fatal:")) => {
            let _ = fs::remove_file(&lock);
            let _ = fs::remove_file(&index);
            return Err(why);
        }
        // (a file that could not be read is left out, and the rest still counts)
        _ => {}
    }
    let left = LIMIT.saturating_sub(started.elapsed()).max(Duration::from_secs(2));
    let tree = text(git(&repo, None, Some(&index), &["write-tree"], Some(left))?);
    Ok((repo, tree))
}

fn commit_tree(repo: &Path, chat: &str, n: u64, tree: &str, which: &str, parent: Option<&str>) -> Result<String, String> {
    let label = format!("{chat} turn {n} {which}");
    let mut args = vec!["commit-tree", tree, "-m", label.as_str()];
    if let Some(p) = parent {
        args.extend(["-p", p]);
    }
    let commit = text(git(repo, None, None, &args, Some(Duration::from_secs(10)))?);
    if !is_sha(&commit) {
        return Err("no commit".into());
    }
    let name = format!("refs/fridae/{chat}/{n}");
    git(repo, None, None, &["update-ref", &name, &commit], Some(Duration::from_secs(10)))?;
    Ok(commit)
}

/// Take a picture of `project` for chat `chat`'s turn `n`, in its snapshot repository under `root`; `parent` is the
/// turn's "before" picture when this is its "after". The chat's index keeps each file's size and time, so only files
/// that changed since its last picture are read again: after the first, a picture takes a moment.
pub fn snapshot(root: &Path, project: &Path, chat: &str, n: u64, parent: Option<&str>) -> Result<Snap, String> {
    let (repo, tree) = capture_tree(root, project, chat)?;
    let commit = commit_tree(&repo, chat, n, &tree, if parent.is_some() { "after" } else { "before" }, parent)?;
    if TAKEN.fetch_add(1, Ordering::Relaxed) % GC_EVERY == GC_EVERY - 1 {
        let repo = repo.clone();
        thread::spawn(move || {
            let _ = git(&repo, None, None, &["gc", "--auto", "--quiet"], Some(Duration::from_secs(600)));
        });
    }
    Ok(Snap { repo, commit, tree })
}

/// Splits git's `-z` output into its fields.
fn fields(raw: &[u8]) -> Vec<String> {
    raw.split(|b| *b == 0).filter(|f| !f.is_empty()).map(|f| String::from_utf8_lossy(f).into_owned()).collect()
}

/// The files that differ between two pictures, with their lines added and removed, in git's order.
/// Uses a single `git diff -M --raw --numstat -z` invocation instead of two separate diffs.
pub fn changes(repo: &Path, before: &str, after: &str) -> Result<Vec<Change>, String> {
    let limit = Some(Duration::from_secs(30));
    let raw_out = git(repo, None, None, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", "--raw", "--numstat", "-z", before, after], limit)?;
    let raw_text = String::from_utf8_lossy(&raw_out);
    let mut entries: Vec<(Option<String>, String, char)> = Vec::new();
    let mut counts: HashMap<String, (Option<u64>, Option<u64>)> = HashMap::new();
    let mut iter = raw_text.split_terminator('\0');
    while let Some(row) = iter.next() {
        if row.is_empty() {
            continue;
        }
        if row.starts_with(':') {
            // `--raw -z`: ":<old_mode> <new_mode> <old_sha> <new_sha> <status>\0<path>\0" (or \0<old>\0<new>\0 for R/C)
            let raw_status = row.rsplit(' ').next().unwrap_or("");
            let code = raw_status.chars().next().unwrap_or('M');
            let (old, path) = if matches!(code, 'R' | 'C') {
                let old = iter.next().map(str::to_string);
                let new = iter.next().unwrap_or("").to_string();
                (old, new)
            } else {
                (None, iter.next().unwrap_or("").to_string())
            };
            // a copy is shown as a new file; a type change as a change
            let status = match code {
                'A' | 'C' => 'A',
                'D' => 'D',
                'R' => 'R',
                _ => 'M',
            };
            entries.push((old.filter(|_| status == 'R'), path, status));
        } else {
            // `--numstat -z`: "add\tdel\tpath", or for a rename/copy "add\tdel\t" followed by \0old\0new
            let mut parts = row.splitn(3, '\t');
            let (Some(a), Some(d), Some(p)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let path = if p.is_empty() {
                let _old = iter.next();
                iter.next().unwrap_or("").to_string()
            } else {
                p.to_string()
            };
            counts.insert(path, (a.parse().ok(), d.parse().ok()));
        }
    }
    let out = entries
        .into_iter()
        .map(|(old, path, status)| {
            let (add, del) = counts.get(&path).cloned().unwrap_or((None, None));
            Change { old, path, status, add, del }
        })
        .collect();
    Ok(out)
}

/// The `changes` event for a turn: its files (at most `MAX_FILES`, with `more` for the rest), or None when the turn
/// changed nothing.
pub fn event(n: u64, before: &Snap, after: &Snap) -> Option<Value> {
    if before.tree == after.tree {
        return None;
    }
    let files = changes(&after.repo, &before.commit, &after.commit).ok()?;
    if files.is_empty() {
        return None;
    }
    let more = files.len().saturating_sub(MAX_FILES);
    let mut ev = json!({"turn": n, "before": before.commit, "after": after.commit, "files": files.iter().take(MAX_FILES).map(Change::json).collect::<Vec<_>>()});
    if more > 0 {
        ev["more"] = json!(more);
    }
    Some(ev)
}

/// The project a picture can be taken of: a folder that is there, not too wide, with git installed.
fn usable(project: Option<&str>) -> Option<PathBuf> {
    let p = PathBuf::from(project?.trim());
    (p.is_dir() && !too_wide(&p) && crate::projects::git_installed()).then_some(p)
}

fn await_in_flight(chat: &str) {
    let gate = IN_FLIGHT.lock().unwrap().get(chat).cloned();
    if let Some(pair) = gate {
        let (lock, cvar) = &*pair;
        let mut done = lock.lock().unwrap();
        while !*done {
            done = cvar.wait(done).unwrap();
        }
    }
}

/// Captures only the pre-turn tree (2 git commands, no commit-tree/update-ref) into `PENDING`.
pub fn begin(chat: &str, project: Option<&str>, n: u64) {
    // tests' chats run no AI and change no files: no pictures of whatever folder a test names
    if cfg!(test) {
        return;
    }
    begin_in(&root(), chat, project, n);
}

fn begin_in(root: &Path, chat: &str, project: Option<&str>, n: u64) {
    PENDING.lock().unwrap().remove(chat);
    let Some(project) = usable(project) else { return };
    if let Ok((repo, before_tree)) = capture_tree(root, &project, chat) {
        PENDING.lock().unwrap().insert(chat.to_string(), Pending { repo, project, n, before_tree });
    }
}

/// Spawns `EFFECTS.await_pending` + `begin` asynchronously so AI launch never blocks on git indexing.
pub fn begin_async(chat: &str, project: Option<&str>, n: u64) {
    if cfg!(test) {
        return;
    }
    let chat_s = chat.to_string();
    let proj_s = project.map(str::to_string);
    let pair = std::sync::Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let prev = IN_FLIGHT.lock().unwrap().insert(chat_s.clone(), pair.clone());
    thread::spawn(move || {
        if let Some(old) = prev {
            let (lock, cvar) = &*old;
            let mut done = lock.lock().unwrap();
            while !*done {
                done = cvar.wait(done).unwrap();
            }
        }
        crate::orchestrator::EFFECTS.await_pending(&chat_s);
        begin(&chat_s, proj_s.as_deref(), n);
        let mut map = IN_FLIGHT.lock().unwrap();
        if map.get(&chat_s).is_some_and(|p| std::sync::Arc::ptr_eq(p, &pair)) {
            map.remove(&chat_s);
        }
        let (lock, cvar) = &*pair;
        *lock.lock().unwrap() = true;
        cvar.notify_all();
    });
}

/// Whether a chat currently has an in-flight turn snapshot waiting for `end()`.
pub fn has_pending(chat: &str) -> bool {
    PENDING.lock().unwrap().contains_key(chat) || IN_FLIGHT.lock().unwrap().contains_key(chat)
}

/// Canonicalize `p` if possible, falling back to normalized components when the folder does not yet exist.
fn norm_dir(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| {
        let mut out = PathBuf::new();
        for c in p.components() {
            match c {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                other => out.push(other),
            }
        }
        out
    })
}

/// Whether restoring files in `project` is isolated from every directory in `active_dirs` (no containment overlap
/// in either direction, preventing restore operations from clobbering active sibling/child worktrees or vice versa).
pub fn is_restore_isolated(project: &Path, active_dirs: &[PathBuf]) -> bool {
    let target = norm_dir(project);
    !active_dirs.iter().any(|dir| {
        let active = norm_dir(dir);
        target.starts_with(&active) || active.starts_with(&target)
    })
}

/// A turn of chat `chat` ended: skips commits completely on read-only turns; commits before/after only on diff.
pub fn end(chat: &str) -> Option<Value> {
    await_in_flight(chat);
    let Pending { repo, project, n, before_tree } = PENDING.lock().unwrap().remove(chat)?;
    end_in(&root(), repo, &project, chat, n, before_tree)
}

fn end_in(root: &Path, repo: PathBuf, project: &Path, chat: &str, n: u64, before_tree: String) -> Option<Value> {
    let (after_repo, after_tree) = capture_tree(root, project, chat).ok()?;
    if before_tree == after_tree {
        return None;
    }
    let before_commit = commit_tree(&repo, chat, n, &before_tree, "before", None).ok()?;
    let after_commit = commit_tree(&after_repo, chat, n, &after_tree, "after", Some(&before_commit)).ok()?;
    let before = Snap { repo, commit: before_commit, tree: before_tree };
    let after = Snap { repo: after_repo, commit: after_commit, tree: after_tree };
    crate::projects::invalidate_git_state(project);
    event(n, &before, &after)
}

/// A turn ended before its AI ran: waits briefly if begin_async is finishing, then drops its pending entry.
pub fn forget(chat: &str) {
    await_in_flight(chat);
    PENDING.lock().unwrap().remove(chat);
}

/// The turn number for a chat's next turn: one after the newest `changes` event in its log.
pub fn next_turn(log: &[Value]) -> u64 {
    log.iter().filter(|e| e["kind"] == "changes").filter_map(|e| e["turn"].as_u64()).max().unwrap_or(0) + 1
}

/// One file's diff from `git diff`'s output for it: from its first `@@` line on (no `diff --git`, index, ---, +++).
fn hunks(chunk: &[&str]) -> String {
    match chunk.iter().position(|l| l.starts_with("@@")) {
        Some(at) => chunk[at..].join("\n"),
        None => String::new(),
    }
}

/// GET /api/changes: each file that differs between two pictures of a chat's project, with its diff. The two may
/// be several turns apart (the window's "whole chat").
pub fn api(project: Option<&str>, before: &str, after: &str) -> Value {
    if !is_sha(before) || !is_sha(after) {
        return json!({"ok": false, "error": "Those changes could not be found."});
    }
    let (before, after) = (before.to_ascii_lowercase(), after.to_ascii_lowercase());
    match find_repo(&root(), project, &before, &after) {
        Some(repo) => diff_files(&repo, &before, &after),
        None => json!({"ok": false, "error": "The changes from this chat are no longer kept on this computer."}),
    }
}

/// The snapshot repository that holds both pictures: the project's first, then any other (a project folder that was
/// moved or renamed since). None when no repository has them.
fn find_repo(root: &Path, project: Option<&str>, before: &str, after: &str) -> Option<PathBuf> {
    let first = project.map(|p| repo_for(root, Path::new(p)));
    let mut all: Vec<PathBuf> = fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "git") && p.join("HEAD").is_file()).collect();
    if let Some(f) = &first {
        all.retain(|p| p != f);
        all.insert(0, f.clone());
    }
    let has = |repo: &Path, sha: &str| git(repo, None, None, &["cat-file", "-e", &format!("{sha}^{{commit}}")], Some(Duration::from_secs(10))).is_ok();
    all.into_iter().filter(|r| r.join("HEAD").is_file()).find(|r| has(r, before) && has(r, after))
}

/// Each changed file between two commits of `repo`, with its diff (empty and `big` when too long to show).
pub fn diff_files(repo: &Path, before: &str, after: &str) -> Value {
    let files = match changes(repo, before, after) {
        Ok(f) => f,
        Err(_) => return json!({"ok": false, "error": "The changes could not be read."}),
    };
    let patch = git(repo, None, None, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", "-U3", before, after], Some(Duration::from_secs(60))).unwrap_or_default();
    let patch = String::from_utf8_lossy(&patch);
    // the patch, one piece per file, in the order git lists the files
    let mut chunks: Vec<Vec<&str>> = Vec::new();
    for line in patch.split('\n') {
        if line.starts_with("diff --git ") {
            chunks.push(vec![line]);
        } else if let Some(c) = chunks.last_mut() {
            c.push(line);
        }
    }
    if chunks.last().is_some_and(|c| c.last() == Some(&"")) {
        chunks.last_mut().unwrap().pop();
    }
    let ends_with = |c: &Vec<&str>, path: &str| c.first().is_some_and(|h| h.ends_with(&format!(" b/{path}")));
    let out: Vec<Value> = files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            // the piece in the same place, unless its header names another file (then the one that names this one)
            let chunk = chunks.get(i).filter(|c| ends_with(c, &f.path) || !chunks.iter().any(|c| ends_with(c, &f.path))).or_else(|| chunks.iter().find(|c| ends_with(c, &f.path)));
            let binary = f.add.is_none() && f.del.is_none();
            let diff = if binary { String::new() } else { chunk.map(|c| hunks(c)).unwrap_or_default() };
            let lines = f.add.unwrap_or(0) + f.del.unwrap_or(0);
            let big = !binary && (lines as usize > BIG_LINES || diff.len() > BIG_BYTES || diff.lines().count() > BIG_LINES || (chunk.is_none() && lines > 0));
            let mut v = f.json();
            v["binary"] = json!(binary);
            v["big"] = json!(big);
            v["diff"] = json!(if big { String::new() } else { diff });
            v
        })
        .collect();
    json!({"ok": true, "files": out})
}

/// The project a chat belongs to, from its saved file (for a chat that is not open).
pub fn saved_project(chat: &str) -> Option<String> {
    let file = paths::work("chats").join(format!("{}.json", paths::base_name(chat)));
    let d: Value = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    d["project"].as_str().map(str::to_string)
}

/// One file's bytes as a revert found or left it, and whether it could be run (git's 100755).
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    bytes: Vec<u8>,
    exec: bool,
}

/// What a revert replaced, so "Put it back" can write it again: the project, and each file it wrote with what was
/// there before (None: there was no such file).
struct Undo {
    project: PathBuf,
    files: Vec<(String, Option<Kept>)>,
}

/// The newest reverts' undos, by their token. Only kept while the app runs: "Put it back" is offered right after,
/// bounded both by entry count and total retained bytes so large reverted files cannot pin gigabytes of RAM.
static UNDOS: LazyLock<Mutex<Vec<(String, Undo)>>> = LazyLock::new(|| Mutex::new(Vec::new()));
const UNDOS_KEPT: usize = 20;
const UNDOS_MAX_BYTES: usize = 128 * 1024 * 1024;

fn undo_bytes(u: &Undo) -> usize {
    u.files.iter().map(|(_, k)| k.as_ref().map_or(0, |x| x.bytes.len())).sum()
}

/// A path as the changes name it: relative to the project, each part a plain name (no `..`, no root, no drive).
fn plain_rel(rel: &str) -> bool {
    !rel.is_empty() && rel.len() < 4096 && !rel.contains('\0') && Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Where `rel` is inside `project`, refused when it climbs out, passes through a link, or is a link or a folder itself.
/// The folders above it that are not there yet are fine: a revert may bring back a file in a folder that was deleted.
fn inside(project: &Path, rel: &str) -> Result<PathBuf, String> {
    if !plain_rel(rel) {
        return Err("That file is outside the project.".into());
    }
    let root = project.canonicalize().map_err(|_| "The project's folder isn't there any more.".to_string())?;
    let mut at = root.clone();
    let parts: Vec<_> = Path::new(rel).components().collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part.as_os_str());
        let Ok(meta) = fs::symlink_metadata(&at) else { continue };
        if meta.file_type().is_symlink() {
            return Err("That file is reached through a link, so it isn't changed here.".into());
        }
        if i + 1 < parts.len() && !meta.is_dir() {
            return Err("That file's folder is a file now.".into());
        }
        if i + 1 == parts.len() && meta.is_dir() {
            return Err("That is a folder now, not a file.".into());
        }
    }
    if !at.starts_with(&root) {
        return Err("That file is outside the project.".into());
    }
    Ok(at)
}

/// The file at `at` as it is now (None when it isn't there).
fn kept_now(at: &Path) -> Result<Option<Kept>, String> {
    match fs::symlink_metadata(at) {
        Err(_) => Ok(None),
        Ok(m) if !m.is_file() => Err("That isn't a plain file, so it isn't changed here.".into()),
        Ok(m) => {
            #[cfg(unix)]
            let exec = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let exec = { let _ = &m; false };
            if m.len() > MOST_READ {
                return Err("That file is too big to put back from here.".into());
            }
            Ok(Some(Kept { bytes: fs::read(at).map_err(|e| format!("The file couldn't be read: {e}"))?, exec }))
        }
    }
}

/// The file `rel` in a picture (None when the picture has no such file). A link or a submodule in it is refused.
fn kept_in(repo: &Path, commit: &str, rel: &str) -> Result<Option<Kept>, String> {
    let limit = Some(Duration::from_secs(20));
    let row = git(repo, None, None, &["--literal-pathspecs", "ls-tree", "-z", commit, "--", rel], limit).map_err(|_| "The changes from this chat are no longer kept on this computer.".to_string())?;
    // "mode type sha\tpath"
    let Some(row) = fields(&row).into_iter().find(|r| r.split_once('\t').is_some_and(|(_, p)| p == rel)) else { return Ok(None) };
    let mut head = row.split('\t').next().unwrap_or("").split(' ');
    let (mode, kind, sha) = (head.next().unwrap_or(""), head.next().unwrap_or(""), head.next().unwrap_or(""));
    if kind != "blob" || !matches!(mode, "100644" | "100755") || !is_sha(sha) {
        return Err("That file was a link or another project, so it isn't put back.".into());
    }
    let size: u64 = text(git(repo, None, None, &["cat-file", "-s", sha], limit)?).parse().unwrap_or(u64::MAX);
    if size > MOST_READ {
        return Err("That file is too big to put back from here.".into());
    }
    let bytes = git(repo, None, None, &["cat-file", "blob", sha], limit)?;
    Ok(Some(Kept { bytes, exec: mode == "100755" }))
}

/// Writes `what` at `at` (or deletes the file, for None): through a new file beside it that then takes its place, so
/// a link put there meanwhile is replaced, never followed.
fn write_kept(at: &Path, what: Option<&Kept>) -> Result<(), String> {
    let Some(k) = what else {
        return match fs::remove_file(at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("The file couldn't be removed: {e}")),
            _ => Ok(()),
        };
    };
    if let Ok(meta) = fs::symlink_metadata(at) {
        if meta.file_type().is_symlink() {
            return Err("Refusing to follow a link inside the project.".into());
        }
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
            let mode = if k.exec { mode | 0o111 } else { mode & !0o111 };
            fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
        }
        fs::rename(&tmp, at)
    })();
    if let Err(e) = wrote {
        let _ = fs::remove_file(&tmp);
        return Err(format!("The file couldn't be written: {e}"));
    }
    Ok(())
}

/// Writes each file, and when one fails, puts the ones already written back as they were.
fn write_all(project: &Path, files: &[(String, Option<Kept>)], was: &[(String, Option<Kept>)]) -> Result<(), String> {
    for (i, (rel, what)) in files.iter().enumerate() {
        let done = inside(project, rel).and_then(|at| write_kept(&at, what.as_ref()));
        if let Err(why) = done {
            for (rel, old) in was.iter().take(i) {
                if let Ok(at) = inside(project, rel) {
                    let _ = write_kept(&at, old.as_ref());
                }
            }
            return Err(why);
        }
    }
    Ok(())
}

/// POST /api/changes/revert: the file `paths` (one, or a renamed file's old name and new) put back as it was in the
/// picture `before`, in the chat's project folder only. The file must be one that differs between `before` and
/// `after`, so only a file the chat changed is ever written or removed. What was there is kept: the answer's `undo`
/// is the token "Put it back" sends.
pub fn revert(project: Option<&str>, before: &str, after: &str, paths: &[String]) -> Value {
    revert_in(&root(), project, before, after, paths)
}

fn revert_in(root: &Path, project: Option<&str>, before: &str, after: &str, paths: &[String]) -> Value {
    let fail = |why: &str| json!({"ok": false, "error": why});
    if !is_sha(before) || !is_sha(after) || paths.is_empty() || paths.len() > 2 {
        return fail("Those changes could not be found.");
    }
    let Some(project) = project.map(PathBuf::from).filter(|p| p.is_dir()) else { return fail("This chat's project folder isn't there any more.") };
    if paths.iter().any(|p| !plain_rel(p)) {
        return fail("That file is outside the project.");
    }
    let (before, after) = (before.to_ascii_lowercase(), after.to_ascii_lowercase());
    let Some(repo) = find_repo(root, project.to_str(), &before, &after) else { return fail("The changes from this chat are no longer kept on this computer.") };
    // only a file that differs between the two pictures (renames as a removed file and an added one)
    let mut args = vec!["--literal-pathspecs", "diff", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--name-only", "-z", &before, &after, "--"];
    args.extend(paths.iter().map(String::as_str));
    let changed = match git(&repo, None, None, &args, Some(Duration::from_secs(30))) {
        Ok(out) => fields(&out),
        Err(_) => return fail("The changes could not be read."),
    };
    if let Some(p) = paths.iter().find(|p| !changed.contains(p)) {
        return fail(&format!("{p} wasn't changed here, so there is nothing to put back."));
    }
    let mut was = Vec::new();
    let mut then = Vec::new();
    for rel in paths {
        let now = match inside(&project, rel).and_then(|at| kept_now(&at)) {
            Ok(k) => k,
            Err(why) => return fail(&why),
        };
        let old = match kept_in(&repo, &before, rel) {
            Ok(k) => k,
            Err(why) => return fail(&why),
        };
        was.push((rel.clone(), now));
        then.push((rel.clone(), old));
    }
    if let Err(why) = write_all(&project, &then, &was) {
        return fail(&why);
    }
    let token = crate::remote_common::random_hex(12);
    let mut undos = UNDOS.lock().unwrap_or_else(|e| e.into_inner());
    undos.push((token.clone(), Undo { project, files: was }));
    let over = undos.len().saturating_sub(UNDOS_KEPT);
    undos.drain(..over);
    let mut total: usize = undos.iter().map(|(_, u)| undo_bytes(u)).sum();
    while undos.len() > 1 && total > UNDOS_MAX_BYTES {
        total -= undo_bytes(&undos.remove(0).1);
    }
    json!({"ok": true, "undo": token})
}

/// POST /api/changes/put-back: undoes the revert with that token, writing back what it replaced. Only in the chat's
/// own project folder (`project`), and with the same checks as the revert.
pub fn put_back(project: Option<&str>, token: &str) -> Value {
    let fail = |why: &str| json!({"ok": false, "error": why});
    let taken = {
        let mut undos = UNDOS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = undos.iter().position(|(t, _)| !token.is_empty() && t == token) else { return fail("That can't be put back any more.") };
        let same = |a: &Path, b: &str| a.canonicalize().ok().is_some_and(|a| Path::new(b).canonicalize().ok().is_some_and(|b| a == b));
        if !project.is_some_and(|p| same(&undos[at].1.project, p)) {
            return fail("That can't be put back any more.");
        }
        undos.remove(at)
    };
    let mut now = Vec::new();
    for (rel, _) in &taken.1.files {
        match inside(&taken.1.project, rel).and_then(|at| kept_now(&at)) {
            Ok(k) => now.push((rel.clone(), k)),
            Err(why) => {
                UNDOS.lock().unwrap_or_else(|e| e.into_inner()).push(taken);
                return fail(&why);
            }
        }
    }
    if let Err(why) = write_all(&taken.1.project, &taken.1.files, &now) {
        UNDOS.lock().unwrap_or_else(|e| e.into_inner()).push(taken);
        return fail(&why);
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
}
