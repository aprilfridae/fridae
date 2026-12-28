//! A chat's own git worktree and branch, as in T3 Code: a chat in a git project can work on a copy of it (a worktree on
//! a branch of its own) instead of in the project's folder, so several chats can change one project at once without
//! stepping on each other, and each chat's work can become a pull request (2026-12-12, the user: "look at t3 codes way
//! of having every chat have its own worktree inside a project, as that is something were lacking").
//!
//! As in T3 Code (`~/work/t3ref/t3code`, `GitVcsDriverCore.createWorktree`):
//! - the choice ("This folder" or "New worktree") is made before the chat's first message or an idle existing chat can move into a copy;
//! - the worktree is made on the first message, from the project's current branch, on a new branch named from the
//!   message's first words (`fridae/fix-the-shop-menu`, made unique with a number);
//! - it lives outside the project, in Fridae's work folder (`work/trees/<repository>-<id>/<leaf>`), so the project's
//!   own status, searches and file watchers never see a second copy of its files;
//! - new chats start clean. Moving an existing chat copies project edits without changing the source;
//! - a worktree whose folder is gone is made again from its branch when the chat goes on;
//! - deleting the chat removes the folder and keeps the branch. T3 Code drops uncommitted changes there; Fridae
//!   commits them on the branch first, so nothing a chat did is lost.

use std::path::Component;

use sha2::{Digest, Sha256};

use crate::prelude::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatTree {
    /// The worktree's folder: the whole repository's copy.
    pub path: String,
    /// The chat's own branch, checked out there.
    pub branch: String,
    /// The branch (or commit) it was made from, which a pull request goes into.
    pub base: String,
    /// The project's folder inside the copy when the project is a folder within its repository ("" at the top).
    pub sub: String,
}

impl ChatTree {
    pub fn is_jj(&self)->bool {self.branch.starts_with("jj/") && Path::new(&self.path).starts_with(root().join("jj"))}
    pub fn json(&self) -> Value {
        json!({"method": if self.is_jj(){"jj"}else{"git"}, "path": self.path, "branch": self.branch, "base": self.base, "sub": self.sub, "folder": self.folder().shown()})
    }

    /// A saved worktree, only where Fridae makes them: a chat file can never point a chat's AI at another folder.
    pub fn read(v: &Value) -> Option<ChatTree> {
        let s = |k: &str| v.str(k).map(str::trim).unwrap_or("").to_string();
        let t = ChatTree { path: s("path"), branch: s("branch"), base: s("base"), sub: s("sub") };
        let sub_ok = Path::new(&t.sub).components().all(|c| matches!(c, Component::Normal(_)));
        (!t.path.is_empty() && branch_ok(&t.branch) && branch_ok(&t.base) && sub_ok && under_root(Path::new(&t.path))).then_some(t)
    }

    /// Where the chat's AI works: the project's own folder inside the copy, or the copy's top when the chat's work
    /// removed or renamed that folder there (the AI stays in its copy, never the project's own folder).
    pub fn folder(&self) -> PathBuf {
        let (top, inner) = (PathBuf::from(&self.path), Path::new(&self.path).join(&self.sub));
        if self.sub.is_empty() || (!inner.is_dir() && top.is_dir()) { top } else { inner }
    }

    /// The worktree is there and checked out.
    pub fn present(&self) -> bool { if self.is_jj(){return crate::jj::valid(self)} Path::new(&self.path).join(".git").exists() }
}

/// Where chats' worktrees go.
pub fn root() -> PathBuf { paths::work("trees") }

pub(crate) fn canon(p: &Path) -> PathBuf { fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) }

/// Inside the worktrees folder (never the folder itself), with no way out of it.
pub(crate) fn under_root(path: &Path) -> bool {
    let root = root();
    if path.components().any(|c| matches!(c, Component::ParentDir)) || !path.starts_with(&root) || path == root {
        return false;
    }
    // a link along the way could lead anywhere: the real place must be inside too
    let real_root = canon(&root);
    let mut known = path.to_path_buf();
    while !known.exists() {
        match known.parent() {
            Some(up) => known = up.to_path_buf(),
            None => return false,
        }
    }
    canon(&known).starts_with(&real_root)
}

pub(crate) fn branch_ok(branch: &str) -> bool {
    !branch.is_empty() && !branch.starts_with('-') && !branch.contains("..") && branch.chars().all(|c| c.is_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '+'))
}

/// A branch name's words from a chat's first message: lowercase letters and digits joined by dashes, at most six
/// words and 40 characters; "chat" when there are none.
pub fn slug(words: &str) -> String {
    let mut out = String::new();
    for w in words.split(|c: char| !c.is_ascii_alphanumeric()).nonempty().take(6) {
        let w = w.to_ascii_lowercase();
        if !out.is_empty() && out.len() + 1 + w.len() > 40 { break; }
        if !out.is_empty() { out.push('-'); }
        out.push_str(&w[..w.len().min(40)]);
    }
    if out.is_empty() { "chat".into() } else { out }
}

/// The repository's top folder.
fn top_of(dir: &Path) -> Option<PathBuf> {
    let (ok, top) = projects::git_in(dir, &["rev-parse", "--show-toplevel"]);
    let top = top.trim();
    (ok && !top.is_empty()).then(|| PathBuf::from(top))
}

/// `<repository folder's name>-<6 hex of its path>`: one folder of worktrees for each repository.
pub(crate) fn repo_key(top: &Path) -> String {
    let name: String = top.file_name().map(|n| n.shown()).unwrap_or_default()
        .chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' }).collect();
    let name = clamp_chars(&name.trim_matches(['-', '.']), 40);
    format!("{}-{}", if name.is_empty() { "project" } else { &name }, &paths::sha256(canon(top).shown())[..6])
}

pub(crate) fn branch_exists(top: &Path, branch: &str) -> bool {
    projects::git_in(top, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")]).0
}

/// A remote has a branch of that name, as far as the project knows.
fn branch_there(top: &Path, branch: &str) -> bool {
    let (ok, found) = projects::git_in(top, &["for-each-ref", "--count=1", "--format=%(refname)", &format!("refs/remotes/*/{branch}")]);
    ok && !found.trim().is_empty()
}

/// Gives the branch checked out in `dir` a free name of the same words: GitHub has another computer's branch of this one.
pub(crate) fn rename_branch(dir: &Path, branch: &str) -> Option<String> {
    let words = branch.rsplit_once('-').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(branch, |(w, _)| w);
    let name = (2..1000).map(|n| format!("{words}-{n}")).find(|b| b != branch && !branch_exists(dir, b) && !branch_there(dir, b))?;
    projects::git_in(dir, &["branch", "-m", branch, &name]).0.then_some(name)
}

/// Whether `project` can have chats in worktrees, and if not, why not (for the choice's note).
pub fn refusal(project: &Path) -> Option<String> {
    crate::jj::choose(project,&crate::extensions::method()).err()
}
pub fn git_refusal(project:&Path)->Option<String>{
    if !projects::git_installed() {
        return Some("Git is not installed on this computer.".into());
    }
    let Some(top) = top_of(project) else {
        return Some("The project is not a git repository.".into());
    };
    if !projects::git_in(project, &["rev-parse", "--verify", "-q", "HEAD"]).0 {
        return Some("The project has no commits yet, and a worktree starts from one. Commit its files once first.".into());
    }
    // a project inside a bigger repository: a worktree holds only what that repository's last commit has
    let sub = sub_of(project, &top);
    if !sub.is_empty() && projects::git_in(&top, &["cat-file", "-t", &format!("HEAD:{sub}")]).1.trim() != "tree" {
        return Some("The project's folder is not in its git repository's last commit, so a worktree would not have it. Commit the project's files first.".into());
    }
    None
}

/// The project's folder within its repository, `/`-separated ("" at the top).
fn sub_of(project: &Path, top: &Path) -> String {
    canon(project).strip_prefix(canon(top)).map(|r| r.components().map(|c| c.as_os_str().shown()).joined("/")).unwrap_or_default()
}

/// Make a chat's worktree: a new branch from the project's current branch, checked out in its own folder.
#[cfg(test)]
pub fn create(project: &Path, words: &str) -> Result<ChatTree, String> {
    create_using(project,words,&crate::extensions::method())
}
pub fn create_using(project:&Path,words:&str,method:&str)->Result<ChatTree>{
    if crate::jj::choose(project,method)?=="jj"{return crate::jj::make(project,words)}
    let base = base_of(project)?;
    let tip = tip_of(project, &base);
    // (by its commit: a branch started from a remote one would be set to push there)
    let start = projects::git_in(project, &["rev-parse", "--verify", "--quiet", &format!("{tip}^{{commit}}")]);
    make(project, words, if start.0 { start.1.trim() } else { &base }, &base)
}

/// The branch the project is on, or its commit when it is on none.
fn base_of(project: &Path) -> Result<String, String> {
    let (on_branch, name) = projects::git_in(project, &["symbolic-ref", "--short", "-q", "HEAD"]);
    let base = if on_branch && !name.trim().is_empty() {
        name.trim().to_string()
    } else {
        projects::git_in(project, &["rev-parse", "HEAD"]).1.trim().to_string()
    };
    if branch_ok(&base) { Ok(base) } else { Err("Fridae cannot save a worktree for this branch name. Rename the branch first.".into()) }
}

/// The commits `rev` has that `base` doesn't, here or in GitHub's copy of it: "- " and what each says, the newest first.
pub(crate) fn ahead_of(dir: &Path, base: &str, rev: &str) -> Option<Vec<String>> {
    let mut not = vec![format!("refs/heads/{base}")];
    not.extend(crate::github::remote_for(dir).map(|remote| format!("refs/remotes/{remote}/{base}")));
    not.retain(|r| projects::git_in(dir, &["show-ref", "--verify", "--quiet", r]).0);
    if not.is_empty() { not.push(base.to_string()); } // (made from a commit, not a branch)
    let mut args = vec!["log", "--format=- %s", rev, "--not"];
    args.extend(not.iter().map(String::as_str));
    let (ok, out) = projects::git_in(dir, &args);
    ok.then(|| out.lines().filter(|l| !l.is_empty()).map(str::to_string).collect())
}

/// The newest the project knows of a branch: GitHub's copy when the project's own is simply behind it (a request was
/// merged there while files in the project's folder were in the way), else the project's own.
pub(crate) fn tip_of(dir: &Path, base: &str) -> String {
    let own = format!("refs/heads/{base}");
    let here = projects::git_in(dir, &["show-ref", "--verify", "--quiet", &own]).0;
    let test: &[&str] = if here { &["merge-base", "--is-ancestor", &own] } else { &["show-ref", "--verify", "--quiet"] };
    crate::github::remote_for(dir).map(|remote| format!("refs/remotes/{remote}/{base}"))
        .filter(|there| projects::git_in(dir, &[test, &[there.as_str()]].concat()).0)
        .unwrap_or(if here { own } else { base.to_string() })
}

/// Only for an existing chat. Leave the source checkout and its index alone. Apply the two
/// layers separately so even a file edited again after staging keeps both versions.
pub fn copy_for_chat(project: &Path, name: &str) -> Result<(ChatTree, String)> {
    copy_for_worker(project, name).map(|(tree, head, _)| (tree, head))
}

/// Fingerprint the copied edits so the lead cannot change between workers unnoticed.
pub(crate) fn copy_for_worker(project: &Path, name: &str) -> Result<(ChatTree, String, [u8; 32])> {
    copy_using(project,name,&crate::extensions::method())
}
pub(crate) fn copy_using(project:&Path,name:&str,method:&str)->Result<(ChatTree,String,[u8;32])>{
    if crate::jj::choose(project,method)?=="jj"{let t=crate::jj::make(project,name)?;let base=t.base.clone();return Ok((t,base,[0;32]))}
    let top = top_of(project).ok_or("The project is not a Git repository.")?;
    let head = checked(&top, &["rev-parse", "--verify", "HEAD"])?;
    if !checked(project, &["ls-files", "--unmerged", "-z", "--", "."])?.is_empty() {
        bail!("Resolve the project's Git conflicts before moving this chat.");
    }
    // from the very commit the edits are on, however far GitHub's copy of the branch has gone since
    let tree = make(project, name, &head, &base_of(project)?)?;
    match copy_changes(project, &top, &tree, &head) {
        Ok(digest) => Ok((tree, head, digest)),
        Err(e) => {
            discard_copy(project, &tree, &head);
            Err(e)
        }
    }
}

fn checked(dir: &Path, args: &[&str]) -> Result<String> {
    let (ok, out) = projects::git_in(dir, args);
    if ok { Ok(out) } else { Err(format!("Git could not copy the project changes. {out}")) }
}

// Only called on a newly allocated worktree before it is exposed to a chat.
pub fn discard_copy(project: &Path, tree: &ChatTree, head: &str) {
    if tree.is_jj(){return crate::jj::discard(project,tree)}
    if tree.present() && under_root(Path::new(&tree.path)) && on_branch(tree)
        && projects::git_in(project, &["worktree", "remove", "--force", &tree.path]).0 {
        let _ = projects::git_in(project, &["update-ref", "-d", &format!("refs/heads/{}", tree.branch), head]);
    }
}

// The Git runner returns capped text. Never treat an incomplete list as all files.
fn names(project: &Path, args: &[&str]) -> Result<String> {
    let files = if args.first() == Some(&"diff") {
        let (ok, out) = projects::git_diff_names(project, args);
        if !ok { bail!("Git could not list the project changes. {out}"); }
        out
    } else {
        checked(project, args)?
    };
    if (!files.is_empty() && !files.ends_with('\0')) || files.contains('\u{fffd}') || files.len() >= 4 * 1024 * 1024 {
        bail!("Git could not list every changed file safely. Check the project before retrying.");
    }
    Ok(files)
}

// Stream the binary patch to the worktree's private Git directory, outside the checkout.
// Hash it so we can detect edits made in the original checkout while the transfer ran.
fn layer(project: &Path, dest: &Path, patch: &Path, head: &str, staged: bool, apply: bool) -> Result<Vec<u8>> {
    let file = patch.to_str().ok_or("Cannot read the worktree path.")?;
    let output = format!("--output={file}");
    let mut diff = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-relative"];
    if staged { diff.extend(["--cached", head]); }
    let mut listing = diff.clone();
    listing.extend(["--name-only", "-z", "--", "."]);
    let changed = names(project, &listing)?;
    // Nothing changed in this layer (the usual case for a clean lead): the patch would be empty, so skip the diff
    // process and the patch file. The digest is that of an empty patch, as before.
    if changed.is_empty() { return Ok(Sha256::digest([]).to_vec()); }
    let exclusions: Vec<_> = changed.split_terminator('\0')
        .filter(|name| looks_secret(&name.to_ascii_lowercase()))
        .map(|name| format!(":(top,exclude,literal){name}")).collect();
    diff.extend(["--binary", "--src-prefix=a/", "--dst-prefix=b/", &output, "--", "."]);
    diff.extend(exclusions.iter().map(String::as_str));
    checked(project, &diff)?;
    let mut digest = Sha256::new();
    let size = {
        let mut input = fs::File::open(patch).str_err()?;
        let mut buffer = [0u8; 16384];
        loop {
            let n = io::Read::read(&mut input, &mut buffer).str_err()?;
            if n == 0 { break; }
            digest.update(&buffer[..n]);
        }
        input.metadata().str_err()?.len()
    };
    if apply && size > 0 {
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if staged { args.push("--index"); }
        args.push(file);
        checked(dest, &args)?;
    }
    fs::remove_file(patch).str_err()?;
    Ok(digest.finalize().to_vec())
}

fn copy_changes(project: &Path, top: &Path, tree: &ChatTree, head: &str) -> Result<[u8; 32]> {
    let dest = Path::new(&tree.path);
    let changed = "The project changed during the copy. Try again when edits have stopped.";
    if checked(dest, &["rev-parse", "HEAD"])? != head { return Err(changed.into()); }
    let git_dir = PathBuf::from(checked(dest, &["rev-parse", "--absolute-git-dir"])?);
    let patch = git_dir.join("fridae-transfer.patch");
    let staged = layer(project, dest, &patch, head, true, true)?;
    let unstaged = layer(project, dest, &patch, head, false, true)?;
    // A package installation can contain thousands of generated links. Leave
    // it out of both snapshots. Tracked files still travel via the Git layers.
    let untracked = ["ls-files", "--others", "--exclude-standard", "-z", "--", ".", ":(exclude,glob)**/node_modules/**"];
    let files = names(project, &untracked)?;
    let mut digest = Sha256::new();
    digest.update(&staged);
    digest.update(&unstaged);
    let mut copied_files = Vec::new();
    let folder = tree.folder();
    let source = canon(project);
    let target = canon(&folder);
    if !target.starts_with(canon(dest)) { return Err(changed.into()); }
    for name in files.split_terminator('\0') {
        if looks_secret(&name.to_ascii_lowercase()) { continue; }
        let path = Path::new(name);
        if !path.components().all(|c| matches!(c, Component::Normal(_))) || name.split('/').any(|s| s.eq_ignore_ascii_case(".git")) {
            bail!("Git returned an unsafe project path.");
        }
        let src = project.join(path);
        let dst = folder.join(path);
        let meta = fs::symlink_metadata(&src).str_err()?;
        if !meta.is_file() || !canon(&src).starts_with(&source) {
            bail!("Cannot safely copy {name}. Check for untracked links or nested repositories.");
        }
        let parent = dst.parent().unwrap();
        let mut existing = parent;
        while !existing.exists() {
            if fs::symlink_metadata(existing).is_ok() { return Err(changed.into()); }
            existing = existing.parent().ok_or(changed)?;
        }
        if !canon(existing).starts_with(&target) || fs::symlink_metadata(&dst).is_ok() {
            bail!("Cannot safely copy {name} into the new worktree.");
        }
        fs::create_dir_all(parent).str_err()?;
        let mut input = fs::File::open(&src).str_err()?;
        let mut out = fs::File::create_new(&dst).str_err()?;
        digest.update(name.as_bytes());
        digest.update([0]);
        digest.update(meta.len().to_le_bytes());
        #[cfg(unix)]
        digest.update(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()).to_le_bytes());
        let mut buffer = [0u8; 16384];
        let mut copied = 0u64;
        loop {
            let n = io::Read::read(&mut input, &mut buffer).str_err()?;
            if n == 0 { break; }
            io::Write::write_all(&mut out, &buffer[..n]).map_err(|e| format!("Could not copy {name}: {e}"))?;
            digest.update(&buffer[..n]);
            copied += n as u64;
        }
        if copied != meta.len() { return Err(changed.into()); }
        out.set_permissions(meta.permissions()).str_err()?;
        copied_files.push((src, copied, meta.modified().ok()));
    }
    if checked(top, &["rev-parse", "HEAD"])? != head
        || staged != layer(project, dest, &patch, head, true, false)?
        || unstaged != layer(project, dest, &patch, head, false, false)?
        || files != names(project, &untracked)? {
        return Err(changed.into());
    }
    for (src, len, modified) in copied_files {
        let meta = fs::symlink_metadata(src).map_err(|_| changed)?;
        if !meta.is_file() || meta.len() != len || meta.modified().ok() != modified { return Err(changed.into()); }
    }
    Ok(digest.finalize().into())
}

/// The worktree of a chat forked from a chat that has one: a branch of its own, started where `from`'s branch is now
/// (its last commit), whose pull request goes where `from`'s would.
pub fn fork(project: &Path, from: &ChatTree, words: &str) -> Result<ChatTree> {
    if from.is_jj(){if !from.present(){bail!("The jj workspace is unavailable.")} return crate::jj::make(&from.folder(),words)}
    if !branch_exists(&top_of(project).ok_or("The project is not a git repository.")?, &from.branch) {
        bail!("The chat's branch {} is gone.", from.branch);
    }
    make(project, words, &from.branch, &from.base)
}

/// A new branch `fridae/<words>` made at `start`, checked out in its own folder; `base` is what its pull request
/// goes into.
fn make(project: &Path, words: &str, start: &str, base: &str) -> Result<ChatTree> {
    let top = top_of(project).ok_or("The project is not a git repository.")?;
    let sub = sub_of(project, &top);
    let home = root().join(repo_key(&top));
    fs::create_dir_all(&home).context("Could not make the folder for chats' worktrees")?;
    if !under_root(&home.join("x")) {
        bail!("The folder for chats' worktrees leads outside Fridae's work folder.");
    }
    let words = slug(words);
    let _ = projects::git_in(&top, &["worktree", "prune"]);
    for n in 1..100 {
        let leaf = if n == 1 { words.clone() } else { format!("{words}-{n}") };
        let (branch, path) = (format!("fridae/{leaf}"), home.join(&leaf));
        if fs::symlink_metadata(&path).is_ok() || branch_exists(&top, &branch) || branch_there(&top, &branch) { continue; }
        let (ok, why) = projects::git_in(&top, &["worktree", "add", "-q", "-b", &branch, &path.shown(), start]);
        if !ok {
            // another chat took the name a moment ago: the next one
            if why.contains("already exists") { continue; }
            bail!("Git could not make the chat's worktree: {}", why.trim());
        }
        if !path.join(&sub).is_dir() {
            // the branch it starts from doesn't have the project's folder: no copy, so the AI never works elsewhere
            let _ = projects::git_in(&top, &["worktree", "remove", "--force", &path.shown()]);
            let _ = projects::git_in(&top, &["branch", "-D", &branch]);
            let from = if branch_exists(&top, start) { start } else { base };
            bail!("The project's folder is not in {from}, so a worktree would not have it. Commit the project's files first.");
        }
        // a branch of this name that was sent from here before is not this one
        for remote in ["origin", "github"] { let _ = projects::git_in(&top, &["update-ref", "-d", &crate::github::sent_ref(remote, &branch)]); }
        return Ok(ChatTree { path: path.shown(), branch, base: base.to_string(), sub });
    }
    Err("Every name for the chat's branch is taken. Rename the chat, then try again.".into())
}

/// The worktree again, from its branch, when its folder is gone (the chat was deleted and put back, or the folder
/// was removed by hand).
pub fn restore(project: &Path, tree: &ChatTree) -> Result {
    if tree.is_jj() && !tree.present(){bail!("Restore this jj workspace before continuing.")}
    if tree.present() { return Ok(()); }
    let path = Path::new(&tree.path);
    if !under_root(path) { bail!("The chat's worktree is outside Fridae's work folder."); }
    let top = top_of(project).ok_or("The project is not a git repository any more.")?;
    let _ = projects::git_in(&top, &["worktree", "prune"]);
    if !branch_exists(&top, &tree.branch) {
        bail!("The chat's branch {} is gone.", tree.branch);
    }
    if path.exists() && fs::read_dir(path).map_or(true, |mut d| d.next().is_some()) {
        bail!("Something else is in the chat's worktree folder ({}).", path.display());
    }
    if let Some(up) = path.parent() { let _ = fs::create_dir_all(up); }
    let (ok, why) = projects::git_in(&top, &["worktree", "add", "-q", &tree.path, &tree.branch]);
    if ok { Ok(()) } else { Err(format!("Git could not check the chat's branch out again: {}", why.trim())) }
}

/// Commit whatever is not committed in the worktree on whatever it has checked out (its branch, unless the chat's AI
/// left it elsewhere). Never the files Fridae writes there for the AI (`projects::stage_all`). True when there was
/// something.
pub fn commit_all(tree: &ChatTree, message: &str) -> Result<bool> { commit_in(Path::new(&tree.path), message) }

/// Git, with Fridae's stand-in name when the user has given git none.
pub(crate) fn git_as(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut all: Vec<&str> = Vec::new();
    if !projects::git_in(dir, &["config", "user.name"]).0 {
        all.extend(["-c", "user.name=Fridae", "-c", "user.email=fridae-studios@localhost"]);
    }
    all.extend(args);
    projects::git_in(dir, &all)
}

/// `commit_all` for any checkout.
pub(crate) fn commit_in(dir: &Path, message: &str) -> Result<bool> {
    let (ok, status) = projects::git_in(dir, &["status", "--porcelain"]);
    if !ok { bail!("Git could not read the chat's worktree: {}", status.trim()); }
    if status.trim().is_empty() { return Ok(false); }
    let (added, why) = projects::stage_all(dir);
    if !added { bail!("Git could not stage the chat's changes: {}", why.trim()); }
    if projects::git_in(dir, &["diff", "--cached", "--quiet"]).0 { return Ok(false); }
    let (done, why) = git_as(dir, &["commit", "--no-verify", "-q", "-m", message]);
    if done { Ok(true) } else { Err(format!("Git could not commit the chat's changes: {}", why.trim())) }
}

/// The folder goes, the branch stays: leftovers are committed on it first.
/// Whether a worktree holds files that Git was told to leave out and that nobody can make again: not a build's, or packages
/// that are fetched. `release` would delete them without a trace.
pub fn holds_own_files(tree: &ChatTree) -> bool {
    const MADE: [&str; 22] = ["node_modules", "target", "dist", "build", "build-out", "out", ".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".next", ".turbo", ".cache", ".parcel-cache", ".gradle", ".DS_Store", ".claude", ".agents", "coverage", ".fridae"];
    if !tree.present() || tree.is_jj() { return false; }
    let (ok, list) = projects::git_in(Path::new(&tree.path), &["status", "--porcelain", "--ignored=matching", "-z"]);
    !ok || list.split('\0').filter_map(|l| l.strip_prefix("!! ")).any(|p| !p.split('/').any(|part| MADE.contains(&part) || part.ends_with(".pyc") || part.ends_with(".log")))
}

pub fn release(project: &Path, tree: &ChatTree, chat_name: &str) -> Result {
    // Preserve jj workspaces and unsnapshotted files for review after a chat closes.
    if tree.is_jj(){return Ok(())}
    let path = Path::new(&tree.path);
    if !under_root(path) { bail!("The chat's worktree is outside Fridae's work folder."); }
    if !tree.present() { return Ok(()); }
    let name: String = chat_name.chars().filter(|c| !c.is_control()).take(80).collect();
    commit_all(tree, &format!("Work left in the chat \u{201c}{}\u{201d} (Fridae)", name.trim()))?;
    keep_loose_head(tree)?;
    let top = top_of(project).or_else(|| top_of(path)).ok_or("The chat's worktree is not in a repository.")?;
    let (ok, why) = projects::git_in(&top, &["worktree", "remove", "--force", &tree.path]);
    let _ = projects::git_in(&top, &["worktree", "prune"]);
    if ok || !path.exists() { Ok(()) } else { Err(format!("Git could not remove the chat's worktree: {}", why.trim())) }
}

/// What is left of a worktree whose project is deleted (`release` keeps one it could not commit, or whose repository is
/// gone) goes where the project's files go.
pub(crate) fn throw_away(tree: &ChatTree) {
    let path = Path::new(&tree.path);
    if !under_root(path) { return; }
    if path.is_dir() && let Err(e) = projects::throw_away(path) { eprintln!("[chat_tree] a deleted project's worktree stays: {e}"); }
    // (the folder of the repository's worktrees, once it is empty)
    if let Some(all) = path.parent().filter(|p| under_root(p)) { let _ = fs::remove_dir(all); }
}

/// The worktree has the chat's own branch checked out (not a detached HEAD a stopped rebase or a checkout left, nor
/// another branch): what is committed there is what its pull request sends.
pub(crate) fn valid_worker(tree: &ChatTree) -> bool {
    if tree.is_jj(){return crate::jj::valid(tree)}
    let root = Path::new(&tree.path);
    let folder = tree.folder();
    tree.present() && under_root(root) && folder.is_dir() && canon(&folder).starts_with(canon(root))
        && top_of(&folder).is_some_and(|top| canon(&top) == canon(root)) && on_branch(tree)
}

pub fn on_branch(tree: &ChatTree) -> bool {
    if tree.is_jj(){return false}
    let (ok, head) = projects::git_in(Path::new(&tree.path), &["symbolic-ref", "-q", "HEAD"]);
    ok && head.trim() == format!("refs/heads/{}", tree.branch)
}

/// The branch's work was merged (`merged`: the commit that was): it and its files go on to `tip`, a commit of the base that
/// has the merge in it, unless there is something here that wasn't in the request. Files git ignores (installed packages,
/// builds) stay.
pub(crate) fn move_on(tree: &ChatTree, merged: &str, tip: &str) -> bool {
    let dir = Path::new(&tree.path);
    if !tree.present() || !on_branch(tree) || projects::changed_count(dir) > 0 { return false; }
    let head = projects::git_in(dir, &["rev-parse", "HEAD"]).1.trim().to_string();
    if head == tip { return true; }
    (head == merged || projects::git_in(dir, &["merge-base", "--is-ancestor", "HEAD", tip]).0)
        && covered(dir, "HEAD", tip).is_empty()
        && projects::git_in(dir, &["reset", "--keep", "-q", tip]).0
}

/// Files on disk in the checkout `at` that going from commit `from` to `to` would write over although git keeps no copy
/// of them. Git itself refuses only for files it doesn't ignore; an ignored one it replaces without a word.
pub(crate) fn covered(at: &Path, from: &str, to: &str) -> Vec<String> {
    let (ok, added) = projects::git_diff_names(at, &["diff", "--name-only", "-z", "--no-renames", "--diff-filter=A", from, to]);
    let there = |name: &&str| {
        let mut path = at.join(name);
        if fs::symlink_metadata(&path).is_ok() { return true; }
        // a file where one of its folders has to go
        while path.pop() && path != at {
            if let Ok(m) = fs::symlink_metadata(&path) { return !m.is_dir(); }
        }
        false
    };
    let mut found: Vec<String> = added.split('\0').filter(|n| ok && !n.is_empty()).filter(there).map(str::to_string).collect();
    if !found.is_empty() && (cfg!(windows) || paths::case_blind()) {
        // (a file renamed only in its capitals is the one git keeps)
        let kept = projects::git_in(at, &["ls-tree", "-r", "--name-only", "-z", from]).1.to_lowercase();
        let kept: std::collections::HashSet<&str> = kept.split('\0').collect();
        found.retain(|n| !kept.contains(n.to_lowercase().as_str()));
    }
    found
}

/// Commits made on a detached HEAD (a rebase or checkout the chat's AI left half done) are on no branch and would go
/// with the folder: a branch next to the chat's (`<branch>-left`) keeps them.
fn keep_loose_head(tree: &ChatTree) -> Result {
    let dir = Path::new(&tree.path);
    if projects::git_in(dir, &["symbolic-ref", "-q", "HEAD"]).0 {
        return Ok(()); // on a branch, which keeps its commits
    }
    let (ok, sha) = projects::git_in(dir, &["rev-parse", "--verify", "-q", "HEAD"]);
    let sha = sha.trim();
    if !ok || sha.is_empty() || projects::git_in(dir, &["merge-base", "--is-ancestor", sha, &format!("refs/heads/{}", tree.branch)]).0 {
        return Ok(());
    }
    for n in 1..100 {
        let name = if n == 1 { format!("{}-left", tree.branch) } else { format!("{}-left-{n}", tree.branch) };
        let (made, why) = projects::git_in(dir, &["branch", &name, sha]);
        if made {
            eprintln!("[chat_tree] commits on a detached HEAD were kept on {name}");
            return Ok(());
        }
        if !why.contains("already exists") {
            bail!("Git could not keep the chat's last commits on a branch: {}", why.trim());
        }
    }
    Err("Git could not keep the chat's last commits on a branch.".into())
}

/// Names that say a file holds secrets (besides `.env` and `.env.*`): keys, saved sign-ins, and the endings of keys
/// and certificates.
pub(crate) const SECRET_NAMES: [&str; 14] = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", ".npmrc", ".pypirc", ".netrc", ".git-credentials", "credentials.json", "site-credentials.json", "secrets.json", "secrets.yml", "secrets.yaml", "service-account.json"];
pub(crate) const SECRET_ENDS: [&str; 7] = [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks", ".ppk"];

/// Files whose names say they hold secrets (`.env` files, keys and certificates, saved sign-ins, and the tool lists
/// Fridae writes for an AI) in any commit the branch would send to GitHub: every commit on it no remote has yet,
/// the unsent ones of the branch it was made from too. Pushed, they would stay in the repository's history even once
/// deleted. An error when git cannot tell, and then nothing is sent.
pub fn secret_files(tree: &ChatTree) -> Result<Vec<String>> { secret_files_on(Path::new(&tree.path), &tree.branch) }

pub(crate) fn secret_files_on(dir: &Path, branch: &str) -> Result<Vec<String>> {
    let head = format!("refs/heads/{branch}");
    let mut specs: Vec<String> = [":(top,glob,icase)**/.env", ":(top,glob,icase)**/.env.*"].map(String::from).to_vec();
    specs.extend(SECRET_NAMES.iter().map(|n| format!(":(top,glob,icase)**/{n}")));
    specs.extend(SECRET_ENDS.iter().map(|e| format!(":(top,glob,icase)**/*{e}")));
    specs.extend(crate::antigravity::OWN_FILES.iter().map(|f| format!(":(top,glob)**/.agents/{f}")));
    // every commit, side branches merged in included, names as they are (`-z`: no quoting of unusual letters)
    let mut args = vec!["log", "-z", "--no-renames", "--full-history", "--name-only", "--format=", "--diff-filter=ACMR", head.as_str(), "--not", "--remotes", "--"];
    args.extend(specs.iter().map(String::as_str));
    let (ok, out) = projects::git_in(dir, &args);
    if !ok {
        let said = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        bail!("Nothing was sent: Fridae could not look through the branch's commits for files that hold secrets. Git said: {said}");
    }
    let mut found: Vec<String> = out.split('\0').map(str::trim).filter(|f| !f.is_empty() && looks_secret(f)).owned().collect();
    found.sort();
    found.dedup();
    Ok(found)
}

pub(crate) fn looks_secret(path: &str) -> bool {
    let mut parts = path.rsplit('/');
    let (last, folder) = (parts.next().unwrap_or(path), parts.next());
    if folder == Some(".agents") && crate::antigravity::OWN_FILES.contains(&last) {
        return true;
    }
    let name = last.to_ascii_lowercase();
    let example = [".example", ".sample", ".template", ".dist"].iter().any(|e| name.ends_with(e));
    if name == ".env" || (name.starts_with(".env.") && !example) {
        return true;
    }
    SECRET_NAMES.contains(&name.as_str()) || SECRET_ENDS.iter().any(|e| name.ends_with(e))
}

/// What the chat's worktree chip shows: its branch, how many commits it has that its base doesn't, and how many
/// files have changes not committed yet.
pub fn status(tree: &ChatTree) -> Value {
    if tree.is_jj(){return crate::jj::status(tree)}
    let dir = Path::new(&tree.path);
    let present = tree.present();
    let changes = if present { projects::changed_count(dir) } else { 0 };
    let ahead = if present {
        ahead_of(dir, &tree.base, "HEAD").map_or(0, |c| c.len() as u64)
    } else {
        0
    };
    let mut v = tree.json();
    v["present"] = json!(present);
    v["changes"] = json!(changes);
    v["ahead"] = json!(ahead);
    v["head"] = json!(present.then(|| projects::git_in(dir, &["rev-parse", "HEAD"]).1.trim().to_string()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let (ok, out) = projects::git_in(dir, args);
        assert!(ok, "git {args:?}: {out}");
        out
    }

    /// A repository with one commit on main, and a project folder inside it.
    fn repo(name: &str) -> PathBuf {
        let dir = paths::test_dir(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("game")).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "core.autocrlf", "false"]);
        fs::write(dir.join("game/shop.luau"), "local price = 10\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["-c", "user.name=Test", "-c", "user.email=test@localhost", "commit", "-q", "-m", "First"]);
        dir
    }

    #[test]
    fn workers_skip_untracked_installations_but_keep_real_source_files() {
        let dir = repo("swarm-installed-deps");
        let bin = dir.join("web/node_modules/.bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(dir.join("web/index.html"), "draft").unwrap();
        fs::write(bin.join("shim.js"), "generated").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("shim.js", bin.join("shim")).unwrap();
        let (tree, head, _) = copy_for_worker(&dir, "site").unwrap();
        assert!(tree.folder().join("web/index.html").is_file());
        assert!(!tree.folder().join("web/node_modules").exists());
        discard_copy(&dir, &tree, &head);
    }

    #[test]
    fn moving_a_subproject_copies_only_its_own_edits_and_skips_private_files() {
        let dir = repo("move-subproject");
        let game = dir.join("game");
        git(&dir, &["checkout", "-qb", "feature+mix"]);
        fs::write(game.join(".env.example"), "PUBLIC=1").unwrap();
        fs::write(dir.join("outside"), "unrelated").unwrap();
        fs::write(game.join("shop.luau"), "changed").unwrap();
        fs::write(game.join("another song"), "draft").unwrap();
        fs::create_dir_all(game.join(".agents")).unwrap();
        fs::write(game.join(".agents/mcp_config.json"), "private").unwrap();
        fs::write(game.join(".env"), "private").unwrap();
        git(&dir, &["add", "-A"]);
        fs::write(game.join("untracked"), "extra").unwrap();
        let (tree, head) = copy_for_chat(&game, "another chat").unwrap();
        assert_eq!(fs::read_to_string(tree.folder().join("shop.luau")).unwrap(), "changed");
        assert_eq!(fs::read_to_string(tree.folder().join("another song")).unwrap(), "draft");
        assert_eq!(fs::read_to_string(tree.folder().join("untracked")).unwrap(), "extra");
        assert_eq!(ChatTree::read(&tree.json()), Some(tree.clone()));
        assert_eq!(fs::read_to_string(tree.folder().join(".env.example")).unwrap(), "PUBLIC=1");
        assert!(!tree.folder().join(".agents/mcp_config.json").exists());
        assert!(!tree.folder().join(".env").exists());
        assert!(!Path::new(&tree.path).join("outside").exists());
        discard_copy(&game, &tree, &head);
        assert!(!tree.present() && !branch_exists(&dir, &tree.branch));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_move_leaves_the_project_and_no_extra_branch() {
        let dir = repo("move-bad-link");
        std::os::unix::fs::symlink("../outside", dir.join("link")).unwrap();
        let before = git(&dir, &["status", "--porcelain"]);
        assert!(copy_for_chat(&dir, "failed move").is_err());
        assert!(!branch_exists(&dir, "fridae/failed-move"));
        assert_eq!(git(&dir, &["status", "--porcelain"]), before);
    }

    #[test]
    fn a_clean_checkout_copies_with_a_stable_digest_and_no_patch_left() {
        let dir = repo("clean-digest");
        let (a, head, da) = copy_for_worker(&dir, "one").unwrap();
        let (b, _, db) = copy_for_worker(&dir, "two").unwrap();
        assert_eq!(da, db);
        assert_eq!(da.to_vec(), {
            let mut d = Sha256::new();
            d.update(Sha256::digest([]));
            d.update(Sha256::digest([]));
            d.finalize().to_vec()
        });
        for tree in [&a, &b] {
            let dest = Path::new(&tree.path);
            let git_dir = PathBuf::from(git(dest, &["rev-parse", "--absolute-git-dir"]));
            assert!(git_dir.is_dir());
            assert!(!git_dir.join("fridae-transfer.patch").exists());
            // A clean layer succeeds even when the patch file cannot be created.
            let unavailable = git_dir.join("absent").join("test.patch");
            assert_eq!(layer(&dir, dest, &unavailable, &head, true, true).unwrap(), Sha256::digest([]).to_vec());
        }
        discard_copy(&dir, &a, &head);
        discard_copy(&dir, &b, &head);
    }

    #[test]
    fn a_branch_is_named_from_the_first_words() {
        assert_eq!(slug("Fix the shop menu, it's broken on phones!"), "fix-the-shop-menu-it-s");
        assert_eq!(slug("¿Qué? 🙂"), "qu");
        assert_eq!(slug("   "), "chat");
        assert!(slug(&"word ".repeat(30)).len() <= 40);
        assert!(branch_ok("fridae/fix-the-menu") && !branch_ok("-x") && !branch_ok("a..b") && !branch_ok("a b"));
    }

    #[test]
    fn a_chat_gets_its_own_branch_and_copy_and_keeps_the_branch_when_it_goes() {
        let dir = repo("chat-tree");
        let project = dir.join("game");
        let tree = create(&project, "Fix the shop").unwrap();
        assert_eq!((tree.branch.as_str(), tree.base.as_str(), tree.sub.as_str()), ("fridae/fix-the-shop", "main", "game"));
        assert!(tree.present() && Path::new(&tree.path).starts_with(root()), "{tree:?}");
        assert!(!Path::new(&tree.path).starts_with(&dir), "never inside the project");
        assert_eq!(fs::read_to_string(tree.folder().join("shop.luau")).unwrap().replace("\r\n", "\n"), "local price = 10\n", "the AI's folder is the project's, in the copy");
        assert_eq!(ChatTree::read(&tree.json()), Some(tree.clone()), "saved and read back");
        // a second chat with the same words gets a branch of its own
        let other = create(&project, "fix the shop").unwrap();
        assert_eq!(other.branch, "fridae/fix-the-shop-2");
        // the chat's work, the chip's numbers, and the main folder untouched
        fs::write(tree.folder().join("shop.luau"), "local price = 5\n").unwrap();
        assert_eq!((status(&tree)["changes"].as_u64(), status(&tree)["ahead"].as_u64()), (Some(1), Some(0)));
        assert!(commit_all(&tree, "Cheaper").unwrap());
        assert_eq!((status(&tree)["changes"].as_u64(), status(&tree)["ahead"].as_u64()), (Some(0), Some(1)));
        assert_eq!(fs::read_to_string(project.join("shop.luau")).unwrap(), "local price = 10\n");
        // leftovers are committed when the chat goes, the folder goes and the branch stays
        fs::write(tree.folder().join("left.txt"), "unsaved").unwrap();
        release(&project, &tree, "Fix the shop").unwrap();
        assert!(!Path::new(&tree.path).exists());
        let log = git(&dir, &["log", "--format=%s", &tree.branch]);
        assert!(log.starts_with("Work left in the chat \u{201c}Fix the shop\u{201d} (Fridae)\nCheaper\n"), "{log}");
        // and it comes back from its branch when the chat goes on
        restore(&project, &tree).unwrap();
        assert_eq!(fs::read_to_string(tree.folder().join("left.txt")).unwrap(), "unsaved");
        for t in [&tree, &other] { release(&project, t, "x").unwrap(); }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fork_starts_from_the_chats_branch_and_secrets_are_found_in_any_commit() {
        let dir = repo("chat-tree-fork");
        let project = dir.join("game");
        let tree = create(&project, "Sword").unwrap();
        fs::write(tree.folder().join("sword.luau"), "shine = true\n").unwrap();
        fs::write(tree.folder().join(".env"), "KEY=1\n").unwrap();
        fs::write(tree.folder().join(".env.example"), "KEY=\n").unwrap();
        commit_all(&tree, "Sword and keys").unwrap();
        // gone in a later commit, still in the branch's history
        fs::remove_file(tree.folder().join(".env")).unwrap();
        fs::write(tree.folder().join("deploy.pem"), "x").unwrap();
        commit_all(&tree, "No env").unwrap();
        assert_eq!(secret_files(&tree).unwrap(), vec!["game/.env".to_string(), "game/deploy.pem".to_string()]);
        assert!(looks_secret("a/id_ed25519") && looks_secret("cfg/.env.local") && !looks_secret(".env.sample") && !looks_secret("keys.lua"));
        let forked = fork(&project, &tree, "Sword (fork)").unwrap();
        assert_eq!((forked.branch.as_str(), forked.base.as_str()), ("fridae/sword-fork", "main"), "its own branch, its request into the same place");
        assert_eq!(fs::read_to_string(forked.folder().join("sword.luau")).unwrap().replace("\r\n", "\n"), "shine = true\n", "it starts where the chat's branch is");
        for t in [&tree, &forked] { release(&project, t, "x").unwrap(); }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fridae_files_stay_out_and_secrets_are_found_in_everything_a_push_would_send() {
        let dir = repo("chat-tree-secrets");
        let project = dir.join("game");
        let commit = |at: &Path, m: &str| git(at, &["-c", "user.name=Test", "-c", "user.email=test@localhost", "commit", "-q", "-m", m]);
        // a key committed on main and never sent anywhere would go with the branch
        fs::write(project.join(".env.production"), "KEY=1\n").unwrap();
        git(&dir, &["add", "-A"]);
        commit(&dir, "Keys");
        let tree = create(&project, "Keys").unwrap();
        let top = Path::new(&tree.path);
        assert_eq!(secret_files(&tree).unwrap(), vec!["game/.env.production".to_string()]);
        // once main is on a remote, only what the remote doesn't have counts
        git(&dir, &["update-ref", "refs/remotes/origin/main", "main"]);
        assert_eq!(secret_files(&tree).unwrap(), Vec::<String>::new());
        // Gemini's tool list and hook (Fridae's files) are never committed; a key in an unusually named folder is found
        fs::create_dir_all(tree.folder().join(".agents")).unwrap();
        fs::write(tree.folder().join(".agents/mcp_config.json"), "{\"env\":{\"GEMINI_API_KEY\":\"x\"}}").unwrap();
        fs::write(tree.folder().join(".agents/hooks.json"), "{}").unwrap();
        fs::create_dir_all(tree.folder().join("café")).unwrap();
        fs::write(tree.folder().join("café/.env"), "KEY=2\n").unwrap();
        fs::write(tree.folder().join("menu.luau"), "x\n").unwrap();
        assert_eq!(status(&tree)["changes"].as_u64(), Some(2), "Fridae's files are not the chat's changes");
        assert!(commit_all(&tree, "Menu").unwrap());
        let sent = git(top, &["ls-tree", "-r", "--name-only", "HEAD"]);
        assert!(!sent.contains(".agents/") && sent.contains("game/menu.luau"), "{sent}");
        assert_eq!(secret_files(&tree).unwrap(), vec!["game/café/.env".to_string()]);
        assert!(!commit_all(&tree, "Nothing").unwrap(), "only Fridae's files are left: nothing to commit");
        // the chat's AI committing one itself: found, so never sent
        git(top, &["add", "-f", "game/.agents/mcp_config.json"]);
        commit(top, "Tools");
        assert_eq!(secret_files(&tree).unwrap(), vec!["game/.agents/mcp_config.json".to_string(), "game/café/.env".to_string()]);
        // git that cannot tell sends nothing
        let gone = ChatTree { branch: "fridae/gone".into(), ..tree.clone() };
        assert!(secret_files(&gone).is_err());
        assert!(on_branch(&tree) && !on_branch(&gone));
        // commits on a detached HEAD the chat's AI left are kept on a branch when the folder goes
        git(top, &["checkout", "-q", "--detach"]);
        assert!(!on_branch(&tree));
        fs::write(tree.folder().join("loose.luau"), "y\n").unwrap();
        release(&project, &tree, "Keys").unwrap();
        assert!(!top.exists());
        let kept = git(&dir, &["log", "--format=%s", "fridae/keys-left"]);
        assert!(kept.starts_with("Work left in the chat \u{201c}Keys\u{201d} (Fridae)\nTools\n"), "{kept}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_folder_not_in_the_last_commit_gets_no_worktree_and_the_ai_stays_in_its_copy() {
        let dir = repo("chat-tree-sub");
        fs::create_dir_all(dir.join("new-game")).unwrap();
        fs::write(dir.join("new-game/a.luau"), "x\n").unwrap();
        assert!(refusal(&dir.join("new-game")).unwrap().contains("not in its git repository's last commit"));
        assert!(create(&dir.join("new-game"), "x").is_err());
        assert!(refusal(&dir.join("game")).is_none());
        // the chat's work takes the project's folder out of its copy: the AI goes on in the copy, never the project
        let tree = create(&dir.join("game"), "Move").unwrap();
        fs::rename(tree.folder(), Path::new(&tree.path).join("src")).unwrap();
        assert_eq!(tree.folder(), PathBuf::from(&tree.path));
        // a saved worktree whose base could be read as an option is not read at all
        let mut v = tree.json();
        v["base"] = json!("--output=/tmp/x");
        assert_eq!(ChatTree::read(&v), None);
        release(&dir.join("game"), &tree, "x").unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_with_files_that_are_in_no_branch_is_known() {
        let project = repo("own-files");
        fs::write(project.join(".gitignore"), "node_modules/\ntarget/\nstems/\n*.log\n").unwrap();
        assert!(projects::git_in(&project, &["add", "."]).0 && projects::git_in(&project, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "ignore"]).0);
        let tree = create(&project, "Stems").unwrap();
        let dir = PathBuf::from(&tree.path);
        for (d, f) in [("node_modules/a", "index.js"), ("app/target", "x.o"), (".", "run.log")] { fs::create_dir_all(dir.join(d)).unwrap(); fs::write(dir.join(d).join(f), "x").unwrap(); }
        fs::write(dir.join("new.txt"), "not ignored: it is committed when the folder goes").unwrap();
        assert!(!holds_own_files(&tree), "what a build made or npm fetched is no loss");
        fs::create_dir_all(dir.join("stems")).unwrap();
        fs::write(dir.join("stems/vocal.wav"), "x").unwrap();
        assert!(holds_own_files(&tree));
        let _ = release(&project, &tree, "Stems");
    }

    #[test]
    fn no_worktree_without_a_commit_or_a_repository_and_none_read_from_elsewhere() {
        let dir = paths::test_dir("chat-tree-empty");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(refusal(&dir).unwrap().contains("not a git repository"));
        git(&dir, &["init", "-q"]);
        assert!(create(&dir, "x").unwrap_err().contains("no commits yet"));
        let outside = json!({"path": dir.display().to_string(), "branch": "fridae/x", "base": "main"});
        assert_eq!(ChatTree::read(&outside), None, "a chat file cannot point a chat anywhere");
        let escape = json!({"path": root().join("a").display().to_string(), "branch": "fridae/x", "base": "main", "sub": "../../etc"});
        assert_eq!(ChatTree::read(&escape), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
