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

/// The "before" picture of each chat's turn under way, by chat id.
struct Pending {
    project: PathBuf,
    n: u64,
    before: Snap,
}

static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Projects whose picture took too long, by their snapshot repository, and when that was.
static RESTING: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static TAKEN: AtomicU32 = AtomicU32::new(0);
/// One lock per chat's index: a chat's pictures are taken one at a time (a turn's "after" and the next turn's
/// "before" can meet), so one never takes away the other's git lock file or reads its index half written.
static INDEXES: LazyLock<Mutex<HashMap<PathBuf, std::sync::Arc<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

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
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if until.is_none_or(|u| Instant::now() < u) => thread::sleep(Duration::from_millis(20)),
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

/// Take a picture of `project` for chat `chat`'s turn `n`, in its snapshot repository under `root`; `parent` is the
/// turn's "before" picture when this is its "after". The chat's index keeps each file's size and time, so only files
/// that changed since its last picture are read again: after the first, a picture takes a moment.
pub fn snapshot(root: &Path, project: &Path, chat: &str, n: u64, parent: Option<&str>) -> Result<Snap, String> {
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
    let one_at_a_time = INDEXES.lock().unwrap_or_else(|e| e.into_inner()).entry(index.clone()).or_default().clone();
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
    let label = format!("{chat} turn {n} {}", if parent.is_some() { "after" } else { "before" });
    let mut args = vec!["commit-tree", tree.as_str(), "-m", label.as_str()];
    if let Some(p) = parent {
        args.extend(["-p", p]);
    }
    let commit = text(git(&repo, None, None, &args, Some(Duration::from_secs(10)))?);
    if !is_sha(&commit) {
        return Err("no commit".into());
    }
    // a ref keeps the pictures from being thrown away: the "after" has the "before" as its parent
    let name = format!("refs/fridae/{chat}/{n}");
    git(&repo, None, None, &["update-ref", &name, &commit], Some(Duration::from_secs(10)))?;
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
pub fn changes(repo: &Path, before: &str, after: &str) -> Result<Vec<Change>, String> {
    let limit = Some(Duration::from_secs(30));
    let names = fields(&git(repo, None, None, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", "--name-status", "-z", before, after], limit)?);
    let nums = fields(&git(repo, None, None, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", "--numstat", "-z", before, after], limit)?);
    // --numstat -z: "add\tdel\tpath", or for a rename "add\tdel\t" then the old path and the new as fields of their own
    let mut counts: HashMap<String, (Option<u64>, Option<u64>)> = HashMap::new();
    let mut i = 0;
    while i < nums.len() {
        let mut parts = nums[i].splitn(3, '\t');
        let (a, d, p) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let path = if p.is_empty() {
            i += 2;
            nums.get(i).cloned().unwrap_or_default()
        } else {
            p.to_string()
        };
        counts.insert(path, (a.parse().ok(), d.parse().ok()));
        i += 1;
    }
    // --name-status -z: the status, then the path; a rename or copy ("R087") has the old path and the new
    let mut out = Vec::new();
    let mut i = 0;
    while i < names.len() {
        let status = names[i].chars().next().unwrap_or('M');
        let (old, path) = if matches!(status, 'R' | 'C') {
            i += 2;
            (names.get(i - 1).cloned(), names.get(i).cloned().unwrap_or_default())
        } else {
            i += 1;
            (None, names.get(i).cloned().unwrap_or_default())
        };
        i += 1;
        let (add, del) = counts.get(&path).cloned().unwrap_or((None, None));
        // a copy is shown as a new file; a type change as a change
        let status = match status {
            'A' | 'C' => 'A',
            'D' => 'D',
            'R' => 'R',
            _ => 'M',
        };
        out.push(Change { old: old.filter(|_| status == 'R'), path, status, add, del });
    }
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

/// A turn of chat `chat` begins: its "before" picture. Says nothing when it cannot be taken (no project folder, no
/// git, a folder too big): that turn simply shows no changes.
pub fn begin(chat: &str, project: Option<&str>, n: u64) {
    // tests' chats run no AI and change no files: no pictures of whatever folder a test names
    if cfg!(test) {
        return;
    }
    PENDING.lock().unwrap().remove(chat);
    let Some(project) = usable(project) else { return };
    if let Ok(before) = snapshot(&root(), &project, chat, n, None) {
        PENDING.lock().unwrap().insert(chat.to_string(), Pending { project, n, before });
    }
}

/// A turn of chat `chat` ended: its "after" picture, and the `changes` event when files changed.
pub fn end(chat: &str) -> Option<Value> {
    let Pending { project, n, before } = PENDING.lock().unwrap().remove(chat)?;
    let after = snapshot(&root(), &project, chat, n, Some(&before.commit)).ok()?;
    event(n, &before, &after)
}

/// A turn ended before its AI ran: its "before" picture is dropped.
pub fn forget(chat: &str) {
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
}
