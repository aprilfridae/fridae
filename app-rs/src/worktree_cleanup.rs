//! Automatic cleanup of merged chat worktrees.
//!
//! A chat's own worktree (`chat_tree`) is removed automatically only when every safety rule holds:
//! - it is a managed linked worktree under Fridae's worktrees root (never a symlink or another folder);
//! - its branch is checked out in that worktree and still points at its HEAD;
//! - its commits are proven merged into a **local** base/default branch: an ancestor of the base branch, or
//!   patch-equivalent to commits already on it (cherry-pick / squash / rebase). A newly created, unchanged
//!   branch is kept, even when its tip is still an ancestor of the base;
//! - no open or closing chat is using it (busy, queued, moving, closing or a borrowed helper still working);
//! - its folder is clean, including untracked and ignored files, and no Git operation (merge, rebase, lock) is
//!   in progress;
//! - Git itself removes it **without `--force`**; the branch is retained and stale worktree registrations are
//!   pruned. The stale worktree pointer is cleared from open chats (with a `tree` event) and saved chats in SQLite.
//!
//! The sweep runs from a background watcher started by the app (desktop and headless), wakes after a chat turn
//! ends, and can also be called directly with [`sweep_merged`] (used by regression tests).

use std::path::Component;

use crate::prelude::*;
use crate::{
    chat_db::{ChatDb, ChatRecord},
    chat_tree::{self, ChatTree},
};

const DEFAULT_INTERVAL: Duration = secs(300);
const INITIAL_DELAY: Duration = secs(5);

#[cfg(test)]
static SWEEP: Mutex<()> = Mutex::new(());
static WAKE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
static STARTED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CleanupReport {
    pub removed: Vec<RemovedTree>,
    pub kept: Vec<KeptTree>,
    pub cleared_open: usize,
    pub cleared_saved: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RemovedTree {
    pub path: String,
    pub branch: String,
    pub base: String,
    pub chat_ids: Vec<String>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KeptTree {
    pub path: String,
    pub branch: String,
    pub reason: String,
}

#[cfg(test)]
impl CleanupReport {
    pub(crate) fn json(&self) -> serde_json::Value {
        json!({
            "removed": self.removed.iter().map(|r| json!({
                "path": r.path, "branch": r.branch, "base": r.base, "chats": r.chat_ids, "reason": r.reason
            })).collect::<Vec<_>>(),
            "kept": self.kept.iter().map(|k| json!({"path": k.path, "branch": k.branch, "reason": k.reason})).collect::<Vec<_>>(),
            "cleared_open": self.cleared_open,
            "cleared_saved": self.cleared_saved,
        })
    }
}

/// Sweep every repository's managed chat worktrees.
pub(crate) fn sweep_merged() -> CleanupReport {
    sweep_in(&chat_tree::root(), None)
}

/// Let the background watcher sweep soon (for example just after a turn ends).
pub(crate) fn wake() {
    let (mutex, cv) = &WAKE;
    let mut n = lock(mutex);
    *n = n.wrapping_add(1);
    cv.notify_all();
}

/// Start the automatic cleanup watcher once (the app calls this at launch).
pub(crate) fn start_watcher() {
    if STARTED.replace(true) {
        return;
    }
    thread::spawn(|| {
        let (mutex, cv) = &WAKE;
        let mut seen = *lock(mutex);
        let mut wait = INITIAL_DELAY;
        loop {
            let deadline = Instant::now() + wait;
            loop {
                if agents::shutting() {
                    return;
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let g = lock(mutex);
                if *g != seen {
                    seen = *g;
                    break;
                }
                let remain = deadline
                    .saturating_duration_since(now)
                    .min(secs(1));
                let (g, _) = cv
                    .wait_timeout(g, remain)
                    .unwrap_or_else(|e| e.into_inner());
                if *g != seen {
                    seen = *g;
                    break;
                }
            }
            if agents::shutting() {
                return;
            }
            let report = sweep_merged();
            if !report.removed.is_empty() {
                eprintln!(
                    "[worktree_cleanup] cleaned {} merged worktree(s), cleared {} saved and {} open pointer(s)",
                    report.removed.len(),
                    report.cleared_saved,
                    report.cleared_open
                );
            }
            wait = sweep_interval();
        }
    });
}

fn sweep_interval() -> Duration {
    env::var("FRIDAE_WORKTREE_CLEANUP_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&n| n >= 5)
        .map(Duration::from_secs)
        .unwrap_or(DEFAULT_INTERVAL)
}

fn normalize(path: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(path) {
        return c;
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn path_matches(stored: &str, key: &Path, raw: &str) -> bool {
    stored == raw || normalize(Path::new(stored)) == key
}

struct Managed {
    repo_top: PathBuf,
    path_canon: PathBuf,
    path_actual: PathBuf,
    leaf: String,
}

enum ManagedCheck {
    Managed(Managed),
    Skip,
    Keep(String),
}

fn managed_worktree(path: &Path, root: &Path, only_repo: Option<&Path>) -> ManagedCheck {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return ManagedCheck::Keep("worktree path is not a safe absolute path".into());
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return ManagedCheck::Skip,
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return ManagedCheck::Keep("worktree path is not a plain folder".into());
    }
    let git_meta = match fs::symlink_metadata(path.join(".git")) {
        Ok(m) => m,
        Err(_) => return ManagedCheck::Keep("folder is not a linked Git worktree".into()),
    };
    if git_meta.file_type().is_symlink() || !git_meta.is_file() {
        return ManagedCheck::Keep("folder is not a linked Git worktree".into());
    }
    if !chat_tree::under_root(path) {
        return ManagedCheck::Keep("worktree is outside Fridae's managed worktrees folder".into());
    }
    let root_real = normalize(root);
    let path_real = normalize(path);
    let rel = match path_real.strip_prefix(&root_real) {
        Ok(r) => r,
        Err(_) => {
            return ManagedCheck::Keep(
                "worktree is outside Fridae's managed worktrees folder".into(),
            );
        }
    };
    let parts: Vec<_> = rel.components().collect();
    if parts.len() != 2 || !parts.iter().all(|c| matches!(c, Component::Normal(_))) {
        return ManagedCheck::Keep(
            "worktree is not directly under its repository's managed folder".into(),
        );
    }
    let leaf = path
        .name_text()
        .unwrap_or("")
        .to_string();
    if leaf.is_empty() {
        return ManagedCheck::Keep("worktree folder has no usable name".into());
    }
    let (ok, out) = projects::git_in(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    if !ok {
        return ManagedCheck::Keep("Git cannot read this worktree's repository".into());
    }
    let common_raw = out.lines().next().unwrap_or("").trim();
    if common_raw.is_empty() {
        return ManagedCheck::Keep("Git cannot read this worktree's repository".into());
    }
    let common = normalize(Path::new(common_raw));
    if common == normalize(&path.join(".git")) {
        return ManagedCheck::Keep("folder is a main checkout, not a linked worktree".into());
    }
    let repo_top = match common.name_text() {
        Some(".git") => common.parent().map(Path::to_path_buf),
        _ => None,
    };
    let Some(repo_top) = repo_top.filter(|p| p.is_dir()) else {
        return ManagedCheck::Keep("worktree is not attached to a standard Git repository".into());
    };
    let repo_top = normalize(&repo_top);
    if let Some(filter) = only_repo
        && normalize(filter) != repo_top
    {
        return ManagedCheck::Skip;
    }
    let expected_home = root.join(chat_tree::repo_key(&repo_top));
    if path.parent().map(normalize).as_deref() != Some(normalize(&expected_home).as_path()) {
        return ManagedCheck::Keep("worktree is not in its repository's managed folder".into());
    }
    let (ok_list, listing) = projects::git_in(&repo_top, &["worktree", "list", "--porcelain"]);
    if !ok_list {
        return ManagedCheck::Keep("Git cannot list this repository's worktrees".into());
    }
    let registered = listing
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .any(|p| normalize(Path::new(p)) == path_real);
    if !registered {
        return ManagedCheck::Keep(
            "folder is not registered as a worktree of its repository".into(),
        );
    }
    ManagedCheck::Managed(Managed {
        repo_top,
        path_canon: path_real,
        path_actual: path.to_path_buf(),
        leaf,
    })
}

fn branch_sha(repo_top: &Path, branch: &str) -> Option<String> {
    if !chat_tree::branch_exists(repo_top, branch) {
        return None;
    }
    let (ok, out) = projects::git_in(
        repo_top,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    );
    let sha = out.lines().next()?.trim().to_string();
    (ok && !sha.is_empty()).then_some(sha)
}

fn local_default_branch(repo_top: &Path) -> Option<String> {
    for b in ["main", "master"] {
        if chat_tree::branch_exists(repo_top, b) {
            return Some(b.to_string());
        }
    }
    None
}

fn proof_bases(metadata_base: Option<&str>, repo_top: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(b) = metadata_base.trimmed()
        && chat_tree::branch_ok(b)
        && chat_tree::branch_exists(repo_top, b)
    {
        out.push(b.to_string());
    }
    if metadata_base.is_none()
        && let Some(d) = local_default_branch(repo_top)
        && !out.iter().any(|b| b == &d)
    {
        out.push(d);
    }
    out
}

fn branch_moved(repo_top: &Path, branch: &str) -> bool {
    let (ok, out) = projects::git_in(
        repo_top,
        &[
            "reflog",
            "show",
            "--format=%H",
            &format!("refs/heads/{branch}"),
        ],
    );
    if !ok {
        return false;
    }
    let hashes: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|l| l.len() >= 7 && l.is_hex())
        .collect();
    match (hashes.first(), hashes.last()) {
        (Some(newest), Some(oldest)) => newest != oldest,
        _ => false,
    }
}

struct Proof {
    base: String,
    head: String,
    reason: String,
}

fn merge_proof(repo_top: &Path, tree: &ChatTree, bases: &[String]) -> Result<Proof> {
    let branch = &tree.branch;
    let head = branch_sha(repo_top, branch).ok_or_else(|| format!("branch {branch} is missing"))?;
    let (ok_head, head_now) = projects::git_in(
        Path::new(&tree.path),
        &["rev-parse", "--verify", "--quiet", "HEAD"],
    );
    let head_now = head_now.trim().to_string();
    if !ok_head || head_now != head {
        bail!("repository or branch changed");
    }
    if bases.is_empty() {
        bail!("no local base or default branch");
    }
    let moved = branch_moved(repo_top, branch);
    let mut unchanged = false;
    for base in bases {
        if base == branch {
            continue;
        }
        let Some(base_sha) = branch_sha(repo_top, base) else {
            continue;
        };
        if head == base_sha {
            if moved {
                return Ok(Proof {
                    base: base.clone(),
                    head,
                    reason: format!("merged into local {base}"),
                });
            }
            unchanged = true;
            continue;
        }
        let (ancestor, _) =
            projects::git_in(repo_top, &["merge-base", "--is-ancestor", &head, &base_sha]);
        if ancestor {
            if moved {
                return Ok(Proof {
                    base: base.clone(),
                    head,
                    reason: format!("merged into local {base}"),
                });
            }
            unchanged = true;
            continue;
        }
        if moved {
            // Remerge/rebase/cherry-pick land: all commits on the branch side have matching patches on base.
            let (ok, out) = projects::git_in(
                repo_top,
                &[
                    "rev-list",
                    "--cherry-pick",
                    "--right-only",
                    &format!("{base_sha}...{head}"),
                ],
            );
            if ok && out.trim().is_empty() {
                return Ok(Proof {
                    base: base.clone(),
                    head,
                    reason: format!("merged into local {base}"),
                });
            }
        }
    }
    if unchanged && !moved {
        Err("newly created or unchanged branch is kept".into())
    } else {
        Err(format!(
            "has commits not proven merged into local {}",
            bases.join("/")
        ))
    }
}

fn git_state_path(worktree: &Path, name: &str) -> Option<PathBuf> {
    let (ok, out) = projects::git_in(worktree, &["rev-parse", "--git-path", name]);
    let line = out.lines().next()?.trim();
    if !ok || line.is_empty() {
        return None;
    }
    let p = Path::new(line);
    Some(if p.is_absolute() {
        p.to_path_buf()
    } else {
        worktree.join(p)
    })
}

/// A worktree is clean only when tracked changes, untracked files **and ignored files** are all absent, and no Git
/// operation is paused in it. Fridae's own `.agents` tool files are excluded from the status check, as they are in
/// `projects::changed_count`.
fn is_clean(worktree: &Path) -> Result {
    if crate::project_scripts::running_under(worktree) {
        bail!("A project script is still running in the worktree");
    }
    for name in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "REBASE_HEAD",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ] {
        let Some(p) = git_state_path(worktree, name) else {
            bail!("Could not inspect the worktree's Git state");
        };
        if fs::symlink_metadata(&p).is_ok() {
            bail!("Git operation in progress ({name})");
        }
    }
    let lock = git_state_path(worktree, "index").map(|p| {
        let mut s = p.into_os_string();
        s.push(".lock");
        PathBuf::from(s)
    });
    let Some(lock) = lock else {
        bail!("Could not inspect the worktree's Git index");
    };
    if fs::symlink_metadata(&lock).is_ok()
        || git_state_path(worktree, "index.lock").is_some_and(|p| fs::symlink_metadata(p).is_ok())
    {
        bail!("Git operation in progress (index.lock)");
    }
    let args = [
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignored=matching",
        "--ignore-submodules=none",
    ];
    let (ok, out) = projects::git_in(worktree, &args);
    if !ok {
        bail!("Could not read worktree status: {}", out.trim());
    }
    if out.is_empty() {
        return Ok(());
    }
    let mut kind = "uncommitted changes";
    let mut first = String::new();
    for rec in out.split('\0').nonempty() {
        if rec.len() < 3 {
            continue;
        }
        let Some(code) = rec.get(..2) else {
            bail!("Local changes");
        };
        let name = rec
            .get(3..)
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n']);
        if first.is_empty() {
            first = name.to_string();
        }
        if code.starts_with('!') {
            kind = "ignored files";
            break;
        }
        if code.starts_with('?') && kind != "ignored files" {
            kind = "untracked files";
        }
    }
    if first.is_empty() {
        Err("has local changes".into())
    } else {
        Err(format!("has {kind} ({first})"))
    }
}

/// Windows refuses to delete a folder a program that just ended still had open: Git has then emptied the worktree and
/// left its folder. That goes a moment later. A folder with anything in it stays.
fn remove_emptied(folder: &Path) -> bool {
    let until = Instant::now() + secs(3);
    while fs::read_dir(folder).is_ok_and(|mut left| left.next().is_none()) {
        if fs::remove_dir(folder).is_ok() { return true; }
        if Instant::now() >= until { break; }
        sleep(millis(100));
    }
    false
}

/// Remove through Git without `--force`, prune stale registrations and keep the branch.
fn remove_worktree_nonforce(managed: &Managed) -> Result {
    let path_str = managed.path_canon.shown();
    let (ok, why) = projects::git_in(&managed.repo_top, &["worktree", "remove", &path_str]);
    if !ok && !remove_emptied(&managed.path_canon) {
        bail!(
            "Git refused to remove the worktree: {}",
            why.trim()
        );
    }

    if managed.path_canon.exists() || managed.path_actual.exists() {
        bail!("The worktree folder was not removed");
    }
    let (list_ok, listing) =
        projects::git_in(&managed.repo_top, &["worktree", "list", "--porcelain"]);
    if list_ok {
        let still = listing
            .lines()
            .filter_map(|l| l.strip_prefix("worktree "))
            .any(|p| normalize(Path::new(p)) == managed.path_canon);
        if still {
            bail!("The worktree registration is still present");
        }
    }
    Ok(())
}

fn branch_label(path: &Path) -> String {
    projects::git_in(path, &["symbolic-ref", "--short", "-q", "HEAD"])
        .1
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

struct Prepared {
    managed: Managed,
    tree: ChatTree,
    bases: Vec<String>,
    head: String,
}

enum CandidateAction {
    Skip,
    Keep(String, String),
    Remove(Prepared),
}

fn inspect_candidate(
    raw: &Path,
    key: &Path,
    root: &Path,
    only_repo: Option<&Path>,
    open: &[agents::OpenTreeSnapshot],
    saved: &[(ChatRecord, ChatTree)],
) -> CandidateAction {
    let managed = match managed_worktree(raw, root, only_repo) {
        ManagedCheck::Managed(m) => m,
        ManagedCheck::Skip => return CandidateAction::Skip,
        ManagedCheck::Keep(reason) => return CandidateAction::Keep(reason, branch_label(raw)),
    };
    let raw_str = raw.shown();
    let owner_tree = open
        .iter()
        .filter(|s| !s.borrowed)
        .find_map(|s| {
            s.tree
                .as_ref()
                .filter(|t| path_matches(&t.path, key, &raw_str))
                .cloned()
        })
        .or_else(|| {
            saved
                .iter()
                .filter(|(r, _)| r.state == "active" && !r.tree_borrowed)
                .find_map(|(_, t)| path_matches(&t.path, key, &raw_str).then(|| t.clone()))
        });
    let tree = if let Some(t) = owner_tree {
        let effective = ChatTree {
            path: raw_str.clone(),
            branch: t.branch,
            base: t.base,
            sub: t.sub,
        };
        if !chat_tree::valid_worker(&effective) {
            return CandidateAction::Keep("repository or branch changed".into(), branch_label(raw));
        }
        effective
    } else {
        let branch = branch_label(raw);
        if branch.is_empty()
            || !branch.starts_with("fridae/")
            || !chat_tree::branch_ok(&branch)
            || branch != format!("fridae/{}", managed.leaf)
        {
            return CandidateAction::Keep("repository or branch changed".into(), branch);
        }
        if !chat_tree::branch_exists(&managed.repo_top, &branch) {
            return CandidateAction::Keep("branch is missing".into(), branch);
        }
        let effective = ChatTree {
            path: raw_str.clone(),
            branch: branch.clone(),
            base: branch.clone(),
            sub: String::new(),
        };
        if !chat_tree::valid_worker(&effective) {
            return CandidateAction::Keep("repository or branch changed".into(), branch);
        }
        effective
    };
    let branch = tree.branch.clone();
    if branch != format!("fridae/{}", managed.leaf) {
        return CandidateAction::Keep("unexpected worktree branch".into(), branch);
    }
    for snap in open.iter().filter(|s| {
        s.tree
            .as_ref()
            .is_some_and(|t| path_matches(&t.path, key, &raw_str))
    }) {
        if snap.in_use || snap.closing || crate::manager::keeps_tree(&snap.id) {
            return CandidateAction::Keep(
                format!("chat {} is still active in this worktree", snap.id),
                branch,
            );
        }
    }
    if saved.iter().any(|(rec, t)| {
        path_matches(&t.path, key, &raw_str) && crate::manager::keeps_tree(&rec.id)
    }) {
        return CandidateAction::Keep("a Bot job still owns this worktree".into(), branch);
    }
    let metadata_base = owner_base(&tree, open, saved, key, &raw_str);
    let bases = proof_bases(metadata_base.as_deref(), &managed.repo_top);
    if bases.is_empty() {
        return CandidateAction::Keep("no local base or default branch".into(), branch);
    }
    let proof = match merge_proof(&managed.repo_top, &tree, &bases) {
        Ok(p) => p,
        Err(reason) => return CandidateAction::Keep(reason, branch),
    };
    if let Err(reason) = is_clean(&managed.path_actual) {
        return CandidateAction::Keep(reason, branch);
    }
    CandidateAction::Remove(Prepared {
        managed,
        tree,
        bases,
        head: proof.head,
    })
}

fn owner_base(
    tree: &ChatTree,
    open: &[agents::OpenTreeSnapshot],
    saved: &[(ChatRecord, ChatTree)],
    key: &Path,
    raw: &str,
) -> Option<String> {
    // For an orphan worktree scanned from disk, recover the saved base from any matching chat record.
    if tree.base == tree.branch {
        return saved.iter().find_map(|(_, t)| {
            (t.branch == tree.branch && path_matches(&t.path, key, raw)).then(|| t.base.clone())
        });
    }
    let _ = open;
    Some(tree.base.clone())
}

fn sweep_in(root: &Path, only_repo: Option<&Path>) -> CleanupReport {
    let mut report = CleanupReport::default();
    let open = agents::open_tree_snapshots();
    let db = ChatDb::shared();
    let records = db.tree_records();
    let mut saved: Vec<(ChatRecord, ChatTree)> = Vec::new();
    for rec in records {
        let Some(tv) = rec
            .tree_json
            .as_deref()
            .and_then(|s| parse_json(s))
        else {
            continue;
        };
        let Some(tree) = ChatTree::read(&tv) else {
            continue;
        };
        saved.push((rec, tree));
    }
    let mut seeds: Vec<PathBuf> = Vec::new();
    if let Ok(repo_entries) = fs::read_dir(root) {
        for e in repo_entries.flatten() {
            let Ok(meta) = fs::symlink_metadata(e.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            let Ok(leaf_entries) = fs::read_dir(e.path()) else {
                continue;
            };
            for le in leaf_entries.flatten() {
                let Ok(meta) = fs::symlink_metadata(le.path()) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    continue;
                }
                seeds.push(le.path());
            }
        }
    }
    for snap in open.iter().filter(|s| !s.borrowed) {
        if let Some(t) = &snap.tree {
            seeds.push(PathBuf::from(&t.path));
        }
    }
    for (rec, tree) in &saved {
        if rec.state == "active" && !rec.tree_borrowed {
            seeds.push(PathBuf::from(&tree.path));
        }
    }
    let mut seen = HashSet::new();
    for raw in seeds {
        let key = normalize(&raw);
        if !seen.insert(key.clone()) {
            continue;
        }
        let raw_str = raw.shown();
        match inspect_candidate(&raw, &key, root, only_repo, &open, &saved) {
            CandidateAction::Skip => {}
            CandidateAction::Keep(reason, branch) => report.kept.push(KeptTree {
                path: raw_str,
                branch,
                reason,
            }),
            CandidateAction::Remove(prepared) => {
                let path_str = raw_str.clone();
                let branch = prepared.tree.branch.clone();
                let key = key.clone();
                let saved_ids: Vec<String> = saved
                    .iter()
                    .filter(|(_, t)| t.branch == branch && path_matches(&t.path, &key, &raw_str))
                    .map(|(rec, _)| rec.id.clone())
                    .collect();
                let Prepared {
                    managed,
                    tree,
                    bases,
                    head,
                    ..
                } = prepared;
                let removal = agents::with_idle_open_trees(&path_str, || {
                    if !chat_tree::valid_worker(&tree) {
                        bail!("repository or branch changed");
                    }
                    let (ok_head, head_now) = projects::git_in(
                        Path::new(&tree.path),
                        &["rev-parse", "--verify", "--quiet", "HEAD"],
                    );
                    if !ok_head || head_now.trim() != head {
                        bail!("commit changed since check");
                    }
                    let proof_now = merge_proof(&managed.repo_top, &tree, &bases)?;
                    if proof_now.head != head {
                        bail!("branch changed since check");
                    }
                    is_clean(&managed.path_actual)?;
                    remove_worktree_nonforce(&managed)?;
                    Ok(proof_now)
                });
                match removal {
                    Ok((proof_now, cleared_open)) => {
                        report.cleared_open += cleared_open;
                        // A chat may have been opened during the Git call; clear any new idle pointer too.
                        if let Ok((_, more)) = agents::with_idle_open_trees(&path_str, || Ok(())) {
                            report.cleared_open += more;
                        }
                        let mut cleared_saved = 0;
                        for rec in db.tree_records() {
                            let Some(tv) = rec
                                .tree_json
                                .as_deref()
                                .and_then(|s| parse_json(s))
                            else {
                                continue;
                            };
                            if let Some(t) = ChatTree::read(&tv)
                                && path_matches(&t.path, &key, &raw_str)
                                && t.branch == branch
                                && db.clear_tree_pointer(
                                    &rec.id,
                                    rec.tree_json.as_deref().unwrap_or_default(),
                                    crate::pulls::on(),
                                )
                            {
                                cleared_saved += 1;
                            }
                        }
                        report.cleared_saved += cleared_saved;
                        report.removed.push(RemovedTree {
                            path: path_str,
                            branch,
                            base: proof_now.base,
                            chat_ids: saved_ids,
                            reason: proof_now.reason,
                        });
                    }
                    Err(why) => report.kept.push(KeptTree {
                        path: path_str,
                        branch,
                        reason: why,
                    }),
                }
            }
        }
    }
    if report.cleared_saved > 0 {
        agents::BUS.put("history_changed", json!({}));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths;

    fn git(dir: &Path, args: &[&str]) -> String {
        let (ok, out) = projects::git_in(dir, args);
        assert!(ok, "git {args:?} in {}: {out}", dir.display());
        out
    }

    fn repo(name: &str) -> PathBuf {
        let dir = paths::test_dir(&format!("wt-cleanup-{name}-{}", paths::random_hex(2)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "core.autocrlf", "false"]);
        git(&dir, &["config", "user.name", "Test"]);
        git(&dir, &["config", "user.email", "test@localhost"]);
        fs::write(dir.join(".gitignore"), "dist/\n.env\n").unwrap();
        fs::write(dir.join("shop.luau"), "local price = 10\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "First"]);
        dir
    }

    fn commit_in(tree: &ChatTree, file: &str, text: &str, msg: &str) {
        fs::write(tree.folder().join(file), text).unwrap();
        git(Path::new(&tree.path), &["add", "-A"]);
        git(Path::new(&tree.path), &["commit", "-q", "-m", msg]);
    }

    fn merge(dir: &Path, branch: &str) {
        git(
            dir,
            &[
                "merge",
                "--no-ff",
                "-q",
                "-m",
                &format!("Merge {branch}"),
                branch,
            ],
        );
    }

    fn save_chat(id: &str, project: &Path, tree: &ChatTree) {
        ChatDb::shared()
            .save_chat_json(
                id,
                "active",
                &json!({
                    "id": id,
                    "name": "Worktree chat",
                    "project": project.display().to_string(),
                    "tree": tree.json(),
                    "updated": 10.0,
                    "events": [{"kind": "user", "text": "Do the work"}]
                }),
            )
            .unwrap();
    }

    fn dispose_repo(dir: &Path) {
        if let (true, listing) = projects::git_in(dir, &["worktree", "list", "--porcelain"]) {
            for p in listing.lines().filter_map(|l| l.strip_prefix("worktree ")) {
                let p = Path::new(p);
                if normalize(p) != normalize(dir) {
                    let _ = projects::git_in(
                        dir,
                        &["worktree", "remove", "--force", &p.display().to_string()],
                    );
                }
            }
        }
        let _ = projects::git_in(dir, &["worktree", "prune"]);
        let _ = fs::remove_dir_all(dir);
        let key = chat_tree::repo_key(dir);
        let _ = fs::remove_dir(chat_tree::root().join(key));
    }

    fn kept_reason<'a>(report: &'a CleanupReport, path: &Path) -> Option<&'a str> {
        report
            .kept
            .iter()
            .find(|k| normalize(Path::new(&k.path)) == normalize(path))
            .map(|k| k.reason.as_str())
    }

    #[test]
    fn merged_worktrees_are_removed_nonforce_branches_kept_and_pointers_cleared() {
        let dir = repo("merged");
        let project = dir.join(".");
        let tree = chat_tree::create(&project, "Shop feature").unwrap();
        commit_in(&tree, "shop.luau", "local price = 5\n", "Cheaper");
        let id = format!("c-wt-merged-{}", paths::random_hex(2));
        save_chat(&id, &dir, &tree);
        merge(&dir, &tree.branch);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert_eq!(report.removed.len(), 1, "{report:?}");
        assert!(
            !Path::new(&tree.path).exists(),
            "the clean merged worktree is removed"
        );
        assert!(
            chat_tree::branch_exists(&dir, &tree.branch),
            "its branch is retained"
        );
        let listing = git(&dir, &["worktree", "list", "--porcelain"]);
        assert!(
            !listing.contains(&tree.path),
            "no stale worktree registration remains: {listing}"
        );
        let worktrees_meta =
            PathBuf::from(git(&dir, &["rev-parse", "--git-path", "worktrees"]).trim());
        assert!(
            !worktrees_meta.exists() || fs::read_dir(&worktrees_meta).unwrap().next().is_none(),
            "no stale admin entries"
        );
        let meta = ChatDb::shared().read_meta(&id).unwrap();
        assert!(
            meta.tree_json.is_none() && !meta.tree_borrowed,
            "stale saved pointer is cleared"
        );
        assert!(
            meta.tree_wanted,
            "the chat's next message gets a fresh worktree, not the project's folder"
        );
        assert!(report.cleared_saved >= 1);
        ChatDb::shared().purge_chat(&id);
        dispose_repo(&dir);
    }

    #[test]
    fn fast_forward_and_cherry_picked_merges_are_proven_but_unmerged_and_non_base_branches_are_kept()
     {
        let dir = repo("proofs");
        // fast-forward merge into main
        let ff = chat_tree::create(&dir, "Fast forward").unwrap();
        commit_in(&ff, "ff.txt", "one\n", "FF work");
        git(&dir, &["merge", "--ff-only", "-q", &ff.branch]);
        // cherry-picked/squash-equivalent commit on main
        let picked = chat_tree::create(&dir, "Cherry picked").unwrap();
        commit_in(&picked, "picked.txt", "two\n", "Picked work");
        let picked_sha = git(&dir, &["rev-parse", &picked.branch]).trim().to_string();
        git(&dir, &["cherry-pick", &picked_sha]);
        // unmerged branch
        let open = chat_tree::create(&dir, "Unmerged").unwrap();
        commit_in(&open, "open.txt", "three\n", "Open work");
        // merged into a different local branch, not into base/default
        let other = chat_tree::create(&dir, "Other base").unwrap();
        commit_in(&other, "other.txt", "four\n", "Other work");
        git(&dir, &["branch", "scratch"]);
        git(&dir, &["checkout", "-q", "scratch"]);
        git(
            &dir,
            &[
                "merge",
                "--no-ff",
                "-q",
                "-m",
                "Scratch merge",
                &other.branch,
            ],
        );
        git(&dir, &["checkout", "-q", "main"]);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.iter().any(|r| r.path == ff.path),
            "ff merge removed: {report:?}"
        );
        assert!(
            report.removed.iter().any(|r| r.path == picked.path),
            "cherry-pick equivalent removed: {report:?}"
        );
        assert!(
            Path::new(&open.path).exists() && kept_reason(&report, Path::new(&open.path)).is_some(),
            "unmerged kept"
        );
        assert!(
            Path::new(&other.path).exists()
                && kept_reason(&report, Path::new(&other.path)).is_some(),
            "merge into scratch is not base/default"
        );
        dispose_repo(&dir);
    }

    #[test]
    fn newly_unchanged_worktrees_are_kept_even_when_main_moves_ahead() {
        let dir = repo("unchanged");
        let fresh = chat_tree::create(&dir, "Fresh").unwrap();
        let behind = chat_tree::create(&dir, "Behind").unwrap();
        let id = format!("c-wt-unchanged-{}", paths::random_hex(2));
        save_chat(&id, &dir, &fresh);
        // main moves ahead after the fresh branch was created: still only a behind/unchanged branch
        fs::write(dir.join("later.txt"), "later\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "Later main"]);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.is_empty(),
            "no newly unchanged worktree is removed: {report:?}"
        );
        assert!(Path::new(&fresh.path).exists() && Path::new(&behind.path).exists());
        assert!(kept_reason(&report, Path::new(&fresh.path)).is_some());
        assert!(
            ChatDb::shared().read_meta(&id).unwrap().tree_json.is_some(),
            "pointer stays for kept worktree"
        );
        ChatDb::shared().purge_chat(&id);
        dispose_repo(&dir);
    }

    #[test]
    fn dirty_untracked_and_ignored_files_keep_a_merged_worktree() {
        let dir = repo("dirty");
        let dirty = chat_tree::create(&dir, "Dirty").unwrap();
        commit_in(&dirty, "a.txt", "a\n", "A");
        merge(&dir, &dirty.branch);
        fs::write(dirty.folder().join("changed.txt"), "untracked\n").unwrap();
        let ignored = chat_tree::create(&dir, "Ignored").unwrap();
        commit_in(&ignored, "b.txt", "b\n", "B");
        merge(&dir, &ignored.branch);
        fs::create_dir_all(ignored.folder().join("dist")).unwrap();
        fs::write(ignored.folder().join(".env"), "SECRET=1\n").unwrap();
        fs::write(ignored.folder().join("dist/out.js"), "x\n").unwrap();
        let modified = chat_tree::create(&dir, "Modified").unwrap();
        commit_in(&modified, "c.txt", "c\n", "C");
        merge(&dir, &modified.branch);
        fs::write(
            modified.folder().join("shop.luau"),
            "edited but uncommitted\n",
        )
        .unwrap();
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.is_empty(),
            "nothing dirty or ignored is removed: {report:?}"
        );
        for t in [&dirty, &ignored, &modified] {
            assert!(Path::new(&t.path).exists(), "kept {}", t.path);
            assert!(kept_reason(&report, Path::new(&t.path)).is_some());
        }
        assert!(
            kept_reason(&report, Path::new(&ignored.path))
                .unwrap()
                .contains("ignored")
        );
        dispose_repo(&dir);
    }

    #[test]
    fn only_a_folder_git_has_emptied_is_removed_after_it_refused() {
        let dir = paths::test_dir("emptied").join(paths::random_hex(4));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("work.txt"), "x").unwrap();
        assert!(!remove_emptied(&dir) && dir.join("work.txt").exists(), "one with work in it stays");
        fs::remove_file(dir.join("work.txt")).unwrap();
        assert!(remove_emptied(&dir) && !dir.exists());
        assert!(!remove_emptied(&dir), "nothing there");
    }

    #[test]
    fn open_chats_block_cleanup_and_an_idle_open_chat_is_cleared_safely() {
        let dir = repo("open");
        let tree = chat_tree::create(&dir, "Open").unwrap();
        commit_in(&tree, "open.txt", "x\n", "Open work");
        merge(&dir, &tree.branch);
        let id = format!("c-wt-open-{}", paths::random_hex(2));
        let agent = agents::Agent::detached_for_test(&id, Some(&dir.display().to_string()));
        agent.set_tree_for_test(Some(tree.clone()), false);
        agent.set_idle_state_for_test(false);
        agents::register_open_for_test(&agent);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.is_empty() && Path::new(&tree.path).exists(),
            "busy open chat keeps its worktree"
        );
        assert!(
            kept_reason(&report, Path::new(&tree.path))
                .unwrap()
                .contains("active")
        );
        assert_eq!(agent.tree(), Some(tree.clone()));
        // idle: now cleanup clears the open agent's pointer, saves its record and keeps the branch
        agent.set_idle_state_for_test(true);
        agent.add_user_event_for_test("Keep going");
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.iter().any(|r| r.path == tree.path),
            "idle open chat's merged worktree removed: {report:?}"
        );
        assert!(!Path::new(&tree.path).exists());
        assert!(agent.tree().is_none(), "open chat has no stale pointer");
        assert_eq!(report.cleared_open, 1);
        assert!(ChatDb::shared().read_meta(&id).unwrap().tree_json.is_none());
        assert!(chat_tree::branch_exists(&dir, &tree.branch));
        agents::unregister_open_for_test(&id);
        ChatDb::shared().purge_chat(&id);
        dispose_repo(&dir);
    }

    #[test]
    fn saved_base_branch_is_honoured_and_remote_only_merges_are_not_proof() {
        let dir = repo("base");
        git(&dir, &["branch", "release"]);
        git(&dir, &["checkout", "-q", "release"]);
        let tree = chat_tree::create(&dir, "Release fix").unwrap();
        save_chat("c-wt-release-fix", &dir, &tree);
        commit_in(&tree, "fix.txt", "fix\n", "Fix");
        merge(&dir, &tree.branch);
        git(&dir, &["checkout", "-q", "main"]);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report
                .removed
                .iter()
                .any(|r| r.path == tree.path && r.base == "release"),
            "merged into saved local base release: {report:?}"
        );
        dispose_repo(&dir);
    }

    #[test]
    fn fresh_worktree_without_chat_record_is_not_deleted_but_a_merged_orphan_is() {
        let dir = repo("orphan");
        let tree = chat_tree::create(&dir, "Orphan").unwrap();
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.is_empty() && Path::new(&tree.path).exists(),
            "no chat record, unchanged: kept"
        );
        commit_in(&tree, "orphan.txt", "x\n", "Orphan work");
        merge(&dir, &tree.branch);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.iter().any(|r| r.path == tree.path),
            "merged orphan managed worktree is cleaned: {report:?}"
        );
        assert!(!Path::new(&tree.path).exists() && chat_tree::branch_exists(&dir, &tree.branch));
        dispose_repo(&dir);
    }

    #[test]
    fn a_remote_only_merge_is_not_local_proof_and_a_locked_worktree_is_kept_without_force() {
        let dir = repo("local-proof");
        let remote_only = chat_tree::create(&dir, "Remote only").unwrap();
        commit_in(&remote_only, "remote.txt", "r\n", "Remote work");
        let tip = git(&dir, &["rev-parse", &remote_only.branch])
            .trim()
            .to_string();
        git(&dir, &["update-ref", "refs/remotes/origin/main", &tip]);
        let locked = chat_tree::create(&dir, "Locked").unwrap();
        commit_in(&locked, "locked.txt", "l\n", "Locked work");
        merge(&dir, &locked.branch);
        git(&dir, &["worktree", "lock", &locked.path]);
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(
            report.removed.is_empty(),
            "remote-tracking-only and locked worktrees are kept: {report:?}"
        );
        assert!(Path::new(&remote_only.path).exists() && Path::new(&locked.path).exists());
        assert!(kept_reason(&report, Path::new(&remote_only.path)).is_some());
        assert!(kept_reason(&report, Path::new(&locked.path)).is_some());
        assert!(
            chat_tree::branch_exists(&dir, &locked.branch),
            "failed non-force removal still retains branch"
        );
        git(&dir, &["worktree", "unlock", &locked.path]);
        dispose_repo(&dir);
    }

    #[test]
    fn symlinks_under_the_managed_root_are_never_removed() {
        let dir = repo("symlink");
        let tree = chat_tree::create(&dir, "Real").unwrap();
        commit_in(&tree, "a.txt", "a\n", "A");
        merge(&dir, &tree.branch);
        let key = chat_tree::repo_key(&dir);
        let outside = paths::test_dir(&format!("wt-cleanup-outside-{}", paths::random_hex(2)));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        let link = chat_tree::root().join(&key).join("fridae-link");
        let _ = fs::remove_file(&link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let report = sweep_in(&chat_tree::root(), Some(&dir));
        assert!(report.removed.iter().any(|r| r.path == tree.path));
        assert!(Path::new(&tree.path).exists() == false);
        #[cfg(unix)]
        assert!(
            fs::symlink_metadata(&link).is_ok() && outside.exists(),
            "symlinks are skipped untouched"
        );
        let _ = fs::remove_file(&link);
        let _ = fs::remove_dir_all(&outside);
        dispose_repo(&dir);
    }
}
